//! The domain `ResearchPool` over the research crate's status rows (DynamoDB), result files
//! (S3, or a directory locally) and the job queue. The API only reads files; jobs write them.
use adventure_sketch_domain::models::PaymentSource;
use adventure_sketch_domain::pool::{
    CachedResult, JobState, KeyState, ResearchKey, ResearchPool, StartOutcome,
};
use adventure_sketch_domain::{cities, countries};
use adventure_sketch_research::briefing::{
    self as rb, BriefingRequester, JobKey, ObjectStore, ResultFile, StatusRow, StatusStore,
};
use adventure_sketch_research::sections::Job;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use std::collections::HashMap;
use std::sync::Arc;

pub struct PoolAdapter {
    pub status: Arc<dyn StatusStore>,
    pub objects: Arc<dyn ObjectStore>,
    pub requester: BriefingRequester,
}

fn job_key(k: &ResearchKey) -> Option<(JobKey, &'static str)> {
    let section = k.section.as_str();
    let job = Job::for_section(section)?;
    Some((
        JobKey::new(job, &k.scope, k.year).with_home(k.home.as_deref()),
        section,
    ))
}

/// Home country name for the prompt, from the app's own table.
pub fn home_name(home: Option<&str>) -> Option<String> {
    countries::get(home?).map(|c| c.name)
}

/// Display name for the prompt, from the app's own tables (never user text).
fn subject(k: &ResearchKey) -> String {
    subject_for_scope(&k.scope)
}

pub fn subject_for_scope(scope: &str) -> String {
    let country = |cc: &str| {
        countries::get(cc)
            .map(|c| c.name)
            .unwrap_or_else(|| cc.to_string())
    };
    match cities::by_id(scope) {
        Some(c) => format!("{}, {}", c.name, country(c.country)),
        None => format!("{} ({})", country(scope), scope),
    }
}

fn time(t: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(t, 0).unwrap_or_default()
}

fn job_state(lock: Option<&StatusRow>) -> JobState {
    match lock {
        Some(r) if r.status == "running" => JobState::Running {
            lock_until: time(r.lock_until.unwrap_or(0)),
        },
        Some(r) if r.status == "failed" => JobState::Failed {
            at: time(r.failed_at.unwrap_or(0)),
            reason: r.reason.clone().unwrap_or_else(|| "failed".into()),
            failures: r.failures.max(1),
        },
        _ => JobState::Idle,
    }
}

fn parse_file(body: &[u8]) -> Option<CachedResult> {
    let f: ResultFile = serde_json::from_slice(body).ok()?;
    Some(CachedResult {
        data: f.data,
        researched_at: DateTime::parse_from_rfc3339(&f.researched_at)
            .ok()?
            .with_timezone(&Utc),
        sources: f
            .sources
            .into_iter()
            .map(|s| PaymentSource {
                url: s.url,
                title: s.title,
            })
            .collect(),
    })
}

#[async_trait]
impl ResearchPool for PoolAdapter {
    async fn get(&self, keys: &[ResearchKey]) -> Vec<KeyState> {
        let mut rows: HashMap<String, Vec<StatusRow>> = HashMap::new();
        for k in keys {
            if !rows.contains_key(&k.scope) {
                let r = self.status.rows(&k.scope).await.unwrap_or_default();
                rows.insert(k.scope.clone(), r);
            }
        }
        // Result files are read in parallel, only for rows that say a file was written.
        let mut set = tokio::task::JoinSet::new();
        let mut out: Vec<KeyState> = vec![KeyState::default(); keys.len()];
        for (i, k) in keys.iter().enumerate() {
            let Some((jk, section)) = job_key(k) else {
                continue;
            };
            let rs = &rows[&k.scope];
            let find = |sk: &str| rs.iter().find(|r| r.sk == sk);
            out[i].job = job_state(find(&jk.lock_sk()));
            if find(&jk.row_sk(section)).is_some_and(|r| r.researched_at.is_some() && !r.invalid) {
                let (objects, key) = (self.objects.clone(), jk.object_key(section));
                set.spawn(async move { (i, objects.get(&key).await) });
            }
        }
        while let Some(Ok((i, got))) = set.join_next().await {
            match got {
                Ok(Some(b)) => out[i].result = parse_file(&b),
                Ok(None) => {}
                Err(e) => eprintln!(
                    "{}",
                    serde_json::json!({"level": "WARN", "msg": "research file read failed", "error": e.to_string()})
                ),
            }
        }
        out
    }

    async fn start(&self, key: &ResearchKey) -> Result<StartOutcome, String> {
        let (jk, _) = job_key(key).ok_or("no job for section")?;
        match self
            .requester
            .start(
                &jk,
                &subject(key),
                home_name(key.home.as_deref()).as_deref(),
                Utc::now().timestamp(),
            )
            .await
            .map_err(|e| e.to_string())?
        {
            rb::StartOutcome::Queued => Ok(StartOutcome::Queued),
            rb::StartOutcome::AlreadyRunning => Ok(StartOutcome::AlreadyRunning),
            rb::StartOutcome::Capped => Ok(StartOutcome::Capped),
        }
    }

    async fn invalidate(&self, key: &ResearchKey) -> Result<(), String> {
        let (jk, section) = job_key(key).ok_or("no job for section")?;
        // Operator action. For a section that depends on home country it clears every variant
        // (one per home country, plus the neutral one) so a bad result cannot stay served.
        let sks: Vec<String> = if key.section.depends_on_origin() {
            let prefix = format!("{section}@");
            self.status
                .rows(&jk.scope)
                .await
                .map_err(|e| e.to_string())?
                .into_iter()
                .filter(|r| r.sk.starts_with(&prefix))
                .map(|r| r.sk)
                .collect()
        } else {
            vec![jk.row_sk(section)]
        };
        for sk in sks {
            self.status
                .invalidate(&jk.scope, &sk)
                .await
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use adventure_sketch_domain::pool::SectionKey;
    use adventure_sketch_research::briefing::{Finish, MemoryObjects, MemoryStatus, MessageQueue};
    use adventure_sketch_research::ResearchError;
    use serde_json::json;
    use std::sync::Mutex;

    struct Q(Mutex<Vec<String>>);
    #[async_trait]
    impl MessageQueue for Q {
        async fn send(&self, b: String) -> Result<(), ResearchError> {
            self.0.lock().unwrap().push(b);
            Ok(())
        }
    }

    #[tokio::test]
    async fn reads_files_through_status_rows_and_maps_sections_to_jobs() {
        let status = Arc::new(MemoryStatus::default());
        let objects = Arc::new(MemoryObjects::default());
        let q = Arc::new(Q(Mutex::new(vec![])));
        let a = PoolAdapter {
            status: status.clone(),
            objects: objects.clone(),
            requester: BriefingRequester {
                status: status.clone(),
                queue: q.clone(),
                daily_search_cap: 100,
            },
        };
        let tokyo = "JP-1850147";
        let airport = ResearchKey::new(SectionKey::Airport, tokyo, None);
        let transit = ResearchKey::new(SectionKey::Transit, tokyo, None);
        assert_eq!(a.start(&airport).await.unwrap(), StartOutcome::Queued);
        // transit shares the job with airport: one job only
        assert_eq!(
            a.start(&transit).await.unwrap(),
            StartOutcome::AlreadyRunning
        );
        let msg: rb::JobMessage = serde_json::from_str(&q.0.lock().unwrap()[0]).unwrap();
        assert_eq!(
            (msg.briefing_job.job.as_str(), msg.subject.as_str()),
            ("getting_around", "Tokyo, Japan")
        );
        let st = a.get(&[transit.clone(), airport.clone()]).await;
        assert!(matches!(st[1].job, JobState::Running { .. }) && st[1].result.is_none());
        // the worker writes the file, then flips the rows
        let file = ResultFile {
            schema_version: 1,
            key: "research/city/JP-1850147/airport.json".into(),
            data: json!({"hasInternationalAirport": true, "options": []}),
            researched_at: "2027-01-01T00:00:00Z".into(),
            model: "m".into(),
            sources: vec![],
        };
        objects
            .put(&file.key, serde_json::to_vec(&file).unwrap())
            .await
            .unwrap();
        status
            .finish(
                tokyo,
                &["transit".into(), "airport".into()],
                &msg.job_id,
                Finish::Ready {
                    researched_at: 1798761600,
                },
            )
            .await
            .unwrap();
        let st = a.get(&[transit.clone(), airport.clone()]).await;
        assert_eq!(
            st[1].result.as_ref().unwrap().data["hasInternationalAirport"],
            true
        );
        assert!(st[0].result.is_none(), "transit file was never written");
        a.invalidate(&airport).await.unwrap();
        assert!(a.get(&[airport]).await[0].result.is_none());
    }
}
