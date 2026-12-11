//! Background retry of failed research sections (DESIGN 8a). A scheduled Lambda (`research-retry`) scans
//! the failed status rows and starts the jobs whose back-off has passed, through the same
//! `BriefingRequester` the API uses: the same per-key lock (no duplicate in flight), the same daily search
//! cap check, the same SQS queue and so the same per-job caps in the worker.
//!
//! Only lock rows are looked at (the first section of a job). A job whose rows failed once is retried
//! once per run, never more often than `pool::cooldown` says (30 min doubling to 24 h, 7 days for
//! `no_data`). Rows of the old key scheme (`money`, `customs`, `laws` without `@home`) are not lock rows
//! of any job and are skipped.
use crate::pool::{home_name, subject_for_scope};
use adventure_sketch_domain::pool::cooldown;
use adventure_sketch_metrics::{Emf, Unit};
use adventure_sketch_research::briefing::{BriefingRequester, JobKey, StartOutcome, StatusStore};
use adventure_sketch_research::sections::Job;
use chrono::Duration;

/// Jobs started per run at most. A run is every 30 minutes, so at most 240 a day, in practice a few.
pub const DEFAULT_MAX_PER_RUN: usize = 5;

/// One failed job.
#[derive(Debug, Clone, PartialEq)]
pub struct Failed {
    pub key: JobKey,
    pub failed_at: i64,
    pub failures: u32,
    pub reason: String,
    /// When the section started failing without a success in between.
    pub since: i64,
}

impl Failed {
    pub fn due(&self, now: i64) -> bool {
        now - self.failed_at >= cooldown(self.failures.max(1), &self.reason).num_seconds()
    }
    pub fn no_data(&self) -> bool {
        self.reason == "no_data"
    }
}

/// The job whose lock row is `(scope, sk)`, if it is one.
pub fn job_of_lock_row(scope: &str, sk: &str) -> Option<JobKey> {
    let key = if let Some(year) = sk.strip_prefix("holidays#") {
        JobKey::new(Job::Holidays, scope, year.parse().ok())
    } else {
        let (section, home) = match sk.split_once('@') {
            Some((s, "neutral")) => (s, None),
            Some((s, h)) => (s, Some(h)),
            None => (sk, None),
        };
        let job = Job::for_section(section)?;
        JobKey::new(job, scope, None).with_home(home)
    };
    (key.is_valid() && key.lock_sk() == sk).then_some(key)
}

#[derive(Debug, Default, PartialEq)]
pub struct Report {
    /// Failed jobs found.
    pub failed: usize,
    /// Started in this run, with their job name.
    pub started: Vec<(String, JobKey)>,
    pub already_running: usize,
    /// The daily search cap stopped the run.
    pub capped: bool,
    /// Longest continuous failure in days, not counting `no_data` (a dataset gap is expected).
    pub oldest_failure_days: f64,
}

/// Starts due failed jobs, oldest failure first, at most `max`.
pub async fn run(
    status: &dyn StatusStore,
    requester: &BriefingRequester,
    now: i64,
    max: usize,
) -> Result<Report, String> {
    let mut failed: Vec<Failed> = status
        .failed_rows()
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter_map(|(scope, r)| {
            Some(Failed {
                key: job_of_lock_row(&scope, &r.sk)?,
                failed_at: r.failed_at.unwrap_or(0),
                failures: r.failures,
                reason: r.reason.unwrap_or_default(),
                since: r.failing_since.or(r.failed_at).unwrap_or(now),
            })
        })
        .collect();
    failed.sort_by_key(|f| f.failed_at);
    let mut rep = Report {
        failed: failed.len(),
        oldest_failure_days: failed
            .iter()
            .filter(|f| !f.no_data())
            .map(|f| (now - f.since).max(0) as f64 / 86400.0)
            .fold(0.0, f64::max),
        ..Default::default()
    };
    for f in failed.iter().filter(|f| f.due(now)) {
        if rep.started.len() >= max {
            break;
        }
        let subject = subject_for_scope(&f.key.scope);
        let home = home_name(f.key.home.as_deref());
        match requester
            .start(&f.key, &subject, home.as_deref(), now)
            .await
            .map_err(|e| e.to_string())?
        {
            StartOutcome::Queued => rep.started.push((f.key.job.clone(), f.key.clone())),
            StartOutcome::AlreadyRunning => rep.already_running += 1,
            // Only AI jobs are capped; holidays further down the list still run.
            StartOutcome::Capped => rep.capped = true,
        }
    }
    Ok(rep)
}

/// Metrics of one run: `BackgroundRetries` by job (only when something started), and always the
/// dimensionless `FailedSections` and `OldestFailureDays` that the alarm reads.
pub fn emit(rep: &Report) {
    let mut by_job: Vec<(&str, f64)> = vec![];
    for (job, _) in &rep.started {
        match by_job.iter_mut().find(|(j, _)| j == job) {
            Some((_, n)) => *n += 1.0,
            None => by_job.push((job, 1.0)),
        }
    }
    for (job, n) in by_job {
        Emf::new()
            .dim("Job", job)
            .group(&[&["Job"]])
            .metric("BackgroundRetries", n, Unit::Count)
            .emit();
    }
    Emf::new()
        .group(&[&[]])
        .metric("FailedSections", rep.failed as f64, Unit::Count)
        .metric("OldestFailureDays", rep.oldest_failure_days, Unit::None)
        .metric(
            "BackgroundRetryCapped",
            if rep.capped { 1.0 } else { 0.0 },
            Unit::Count,
        )
        .emit();
}

/// For tests and logs.
pub fn backoff_of(f: &Failed) -> Duration {
    cooldown(f.failures.max(1), &f.reason)
}

#[cfg(test)]
mod tests {
    use super::*;
    use adventure_sketch_research::briefing::{
        Finish, JobMessage, MemoryStatus, MessageQueue, JOB_LOCK_SECS,
    };
    use adventure_sketch_research::ResearchError;
    use std::sync::{Arc, Mutex};

    struct Q(Mutex<Vec<String>>);
    #[async_trait::async_trait]
    impl MessageQueue for Q {
        async fn send(&self, b: String) -> Result<(), ResearchError> {
            self.0.lock().unwrap().push(b);
            Ok(())
        }
    }

    /// Fails the job of `key` at `at`, as the worker does (all its section rows, lock row first).
    async fn fail(st: &MemoryStatus, key: &JobKey, reason: &str, at: i64, times: u32) {
        let job = key.kind().unwrap();
        let sks: Vec<String> = job.sections().iter().map(|s| key.row_sk(s)).collect();
        for i in 0..times {
            let id = format!("j{i}");
            assert!(st
                .try_lock(&key.scope, &key.lock_sk(), &id, at, at + JOB_LOCK_SECS)
                .await
                .unwrap());
            st.finish(&key.scope, &sks, &id, Finish::Failed { reason, at })
                .await
                .unwrap();
        }
    }

    fn setup(cap: u32) -> (Arc<MemoryStatus>, Arc<Q>, BriefingRequester) {
        let st = Arc::new(MemoryStatus::default());
        let q = Arc::new(Q(Mutex::new(vec![])));
        let r = BriefingRequester {
            status: st.clone(),
            queue: q.clone(),
            daily_search_cap: cap,
        };
        (st, q, r)
    }

    const T0: i64 = 1_800_000_000;

    #[test]
    fn lock_rows_map_to_jobs_and_old_rows_are_skipped() {
        let k = job_of_lock_row("JP", "customs@US").unwrap();
        assert_eq!(
            (k.job.as_str(), k.home.as_deref()),
            ("customs_laws", Some("US"))
        );
        assert_eq!(job_of_lock_row("JP", "customs@neutral").unwrap().home, None);
        assert!(
            job_of_lock_row("JP", "laws@US").is_none(),
            "not the lock row"
        );
        assert!(job_of_lock_row("JP", "customs").is_none(), "old key scheme");
        assert!(job_of_lock_row("JP", "money").is_none(), "old key scheme");
        assert!(job_of_lock_row("JP", "money@us").is_none(), "bad home");
        assert_eq!(
            job_of_lock_row("JP-1850147", "transit").unwrap().job,
            "getting_around"
        );
        assert!(job_of_lock_row("JP-1850147", "airport").is_none());
        assert_eq!(
            job_of_lock_row("TW", "holidays#2027").unwrap().year,
            Some(2027)
        );
        assert!(job_of_lock_row("JP", "holidays#x").is_none());
    }

    /// Back-off is respected: 30 min, doubling, and a week for no_data.
    #[tokio::test]
    async fn retries_only_after_the_backoff_and_never_twice_in_flight() {
        let (st, q, req) = setup(100);
        let weather = JobKey::new(Job::Weather, "CN-1795565", None);
        let hol = JobKey::new(Job::Holidays, "TW", Some(2028));
        let laws = JobKey::new(Job::CustomsLaws, "TW", None).with_home(Some("US"));
        let crime = JobKey::new(Job::Crime, "TW-1668341", None);
        fail(&st, &weather, "sources_not_seen", T0, 1).await; // due after 30 min
        fail(&st, &laws, "sources_not_seen", T0, 3).await; // due after 2 h
        fail(&st, &hol, "no_data", T0, 1).await; // due after 7 days
        fail(&st, &crime, "model", T0, 7).await; // 24 h cap
                                                 // 20 minutes: nothing
        let r = run(&*st, &req, T0 + 20 * 60, 5).await.unwrap();
        assert_eq!((r.failed, r.started.len()), (4, 0));
        // 40 minutes: weather only
        let r = run(&*st, &req, T0 + 40 * 60, 5).await.unwrap();
        assert_eq!(
            r.started.iter().map(|s| s.0.as_str()).collect::<Vec<_>>(),
            ["weather"]
        );
        // the job is in flight: a second run does not queue it again
        let r = run(&*st, &req, T0 + 41 * 60, 5).await.unwrap();
        assert!(r.started.is_empty());
        assert_eq!(q.0.lock().unwrap().len(), 1);
        // 3 h: the laws job (2 h back-off), carrying the home
        let r = run(&*st, &req, T0 + 3 * 3600, 5).await.unwrap();
        assert_eq!(r.started.len(), 1);
        let last: JobMessage = serde_json::from_str(q.0.lock().unwrap().last().unwrap()).unwrap();
        assert_eq!(
            (
                last.briefing_job.home.as_deref(),
                last.home_name.as_deref(),
                last.subject.as_str()
            ),
            (Some("US"), Some("United States"), "Taiwan (TW)")
        );
        // 25 h: crime (24 h cap); holidays no_data still waits for its week
        let r = run(&*st, &req, T0 + 25 * 3600, 5).await.unwrap();
        assert!(r.started.iter().any(|s| s.0 == "crime"));
        assert!(!r.started.iter().any(|s| s.0 == "holidays"));
        // 8 days: holidays
        let r = run(&*st, &req, T0 + 8 * 86400, 5).await.unwrap();
        assert!(r.started.iter().any(|s| s.0 == "holidays"));
    }

    #[tokio::test]
    async fn max_per_run_and_daily_cap_and_oldest_first() {
        let (st, q, req) = setup(100);
        for (i, scope) in ["JP-1850147", "FR-2988507", "BR-3448439"]
            .iter()
            .enumerate()
        {
            fail(
                &st,
                &JobKey::new(Job::Dish, scope, None),
                "model",
                T0 + i as i64,
                1,
            )
            .await;
        }
        let now = T0 + 3600;
        let r = run(&*st, &req, now, 2).await.unwrap();
        assert_eq!(r.started.len(), 2);
        let first: JobMessage = serde_json::from_str(&q.0.lock().unwrap()[0]).unwrap();
        assert_eq!(
            first.briefing_job.scope, "JP-1850147",
            "oldest failure first"
        );
        // the daily search cap stops the run before any job starts
        let (st2, q2, req2) = setup(10);
        st2.add_searches(&adventure_sketch_research::briefing::day_of(now), 10, now)
            .await
            .unwrap();
        fail(
            &st2,
            &JobKey::new(Job::Dish, "JP-1850147", None),
            "model",
            T0,
            1,
        )
        .await;
        let r = run(&*st2, &req2, now, 5).await.unwrap();
        assert!(r.capped && r.started.is_empty());
        assert!(q2.0.lock().unwrap().is_empty());
        // holidays use no search, so they still run when the cap is used up
        fail(
            &st2,
            &JobKey::new(Job::Holidays, "TW", Some(2028)),
            "model",
            T0,
            1,
        )
        .await;
        let r = run(&*st2, &req2, now, 5).await.unwrap();
        assert_eq!(r.started.len(), 1);
    }

    #[tokio::test]
    async fn failure_age_ignores_no_data_and_survives_repeat_failures() {
        let (st, _q, req) = setup(100);
        let k = JobKey::new(Job::Dish, "JP-1850147", None);
        fail(&st, &k, "model", T0, 1).await;
        fail(&st, &k, "model", T0 + 2 * 86400, 1).await; // failed again 2 days later
        fail(
            &st,
            &JobKey::new(Job::Holidays, "TW", Some(2028)),
            "no_data",
            T0 - 30 * 86400,
            1,
        )
        .await;
        let r = run(&*st, &req, T0 + 3 * 86400, 0).await.unwrap();
        // counted from the first failure, not the last; the 33-day-old no_data row is ignored
        assert!(
            (r.oldest_failure_days - 3.0).abs() < 0.01,
            "{}",
            r.oldest_failure_days
        );
        assert_eq!(r.failed, 2);
    }
}
