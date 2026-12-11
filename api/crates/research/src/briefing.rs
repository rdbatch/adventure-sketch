//! Storage and job flow of the briefing research pool (DESIGN 8a).
//!
//! Content lives only in the research bucket, one JSON file per result:
//! `research/country/<ISO2>/<section>.json`, `research/city/<ISO2>-<geonameId>/<section>.json`,
//! `research/country/<ISO2>/holidays-<year>.json`. A file holds `data`, `researchedAt`, `model`,
//! `sources`, `schemaVersion`. An S3 PUT replaces the object atomically, so a reader never sees a
//! half-written file; with two writers the last one wins.
//!
//! Status lives in small DynamoDB rows, one per (scope, section): PK=`RESEARCH#<scope>`,
//! SK=`<section>` or `holidays#<year>`; `status` (running|ready|failed), `jobId`, `lockUntil`,
//! `attempts`, `failedAt`, `reason`, `researchedAt` (of the stored file), `invalid` (operator).
//! A job's lock is on the row of its first section. Order of a job: claim the lock (jobId), write
//! the files, then flip the rows to ready. Only the research Lambda writes the bucket; the API reads.
//! Daily budget: PK=`RESEARCHCAP#<day>`, SK=`SEARCHES`, counted in searches, not jobs.
use crate::agent::{AgentResearcher, Usage};
use crate::sections::{self, failure_code, Job, JobResult};
use crate::{ResearchError, Source};
use adventure_sketch_metrics::{Emf, Unit};
use aws_sdk_dynamodb::types::AttributeValue as A;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub const SCHEMA_VERSION: u32 = 1;
pub const JOB_LOCK_SECS: i64 = 15 * 60;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct JobKey {
    pub job: String,
    /// ISO2 or city id.
    pub scope: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<i32>,
    /// ISO2 of the viewer's home country, only for jobs that depend on origin (money, customs and
    /// laws). `None` is the neutral, home-less variant. Other jobs never carry one, so their result
    /// is shared by every traveller.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<String>,
}

impl JobKey {
    pub fn new(job: Job, scope: &str, year: Option<i32>) -> Self {
        Self {
            job: job.name().into(),
            scope: scope.into(),
            year: if job == Job::Holidays { year } else { None },
            home: None,
        }
    }
    /// Sets the home country; ignored for jobs that do not depend on origin.
    pub fn with_home(mut self, home: Option<&str>) -> Self {
        if self.kind().is_some_and(Job::depends_on_origin) {
            self.home = home.map(str::to_string);
        }
        self
    }
    /// Section name as stored: origin jobs carry the variant (`laws@US`, `laws@neutral`). The old
    /// unsuffixed rows and files of these sections are never read again; they are re-researched.
    fn stored(&self, section: &str) -> String {
        if self.kind().is_some_and(Job::depends_on_origin) {
            format!("{section}@{}", self.home.as_deref().unwrap_or("neutral"))
        } else {
            section.to_string()
        }
    }
    pub fn kind(&self) -> Option<Job> {
        Job::parse(&self.job)
    }
    /// Valid scope for the job level: ISO2 for country jobs, `<ISO2>-<digits>` for city jobs.
    pub fn is_valid(&self) -> bool {
        let Some(j) = self.kind() else { return false };
        let cc = |s: &str| s.len() == 2 && s.bytes().all(|b| b.is_ascii_uppercase());
        let scope_ok = match self.scope.split_once('-') {
            Some((c, id)) => {
                j.is_city()
                    && cc(c)
                    && !id.is_empty()
                    && id.len() <= 9
                    && id.bytes().all(|b| b.is_ascii_digit())
            }
            None => !j.is_city() && cc(&self.scope),
        };
        let home_ok = match &self.home {
            None => true,
            Some(h) => j.depends_on_origin() && cc(h),
        };
        scope_ok
            && home_ok
            && (j == Job::Holidays) == self.year.is_some_and(|y| (2000..=2100).contains(&y))
    }
    pub fn row_sk(&self, section: &str) -> String {
        match self.year {
            Some(y) => format!("holidays#{y}"),
            None => self.stored(section),
        }
    }
    pub fn lock_sk(&self) -> String {
        let first = self.kind().map(|j| j.sections()[0]).unwrap_or("");
        self.row_sk(first)
    }
    pub fn object_key(&self, section: &str) -> String {
        let level = if self.kind().is_some_and(Job::is_city) {
            "city"
        } else {
            "country"
        };
        match self.year {
            Some(y) => format!("research/{level}/{}/holidays-{y}.json", self.scope),
            None => format!(
                "research/{level}/{}/{}.json",
                self.scope,
                self.stored(section)
            ),
        }
    }
}

pub fn row_pk(scope: &str) -> String {
    format!("RESEARCH#{scope}")
}

/// One stored file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResultFile {
    pub schema_version: u32,
    pub key: String,
    pub data: Value,
    /// RFC 3339
    pub researched_at: String,
    pub model: String,
    pub sources: Vec<Source>,
}

/// One status row.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StatusRow {
    pub sk: String,
    pub status: String,
    pub job_id: Option<String>,
    pub lock_until: Option<i64>,
    pub attempts: u32,
    pub failed_at: Option<i64>,
    pub reason: Option<String>,
    pub researched_at: Option<i64>,
    pub invalid: bool,
    /// Failures in a row; reset to 0 when the job succeeds.
    pub failures: u32,
    /// When the first of those failures happened (epoch seconds); cleared on success.
    pub failing_since: Option<i64>,
}

pub enum Finish<'a> {
    Ready { researched_at: i64 },
    Failed { reason: &'a str, at: i64 },
}

#[async_trait::async_trait]
pub trait StatusStore: Send + Sync {
    async fn rows(&self, scope: &str) -> Result<Vec<StatusRow>, ResearchError>;
    /// Conditional: no row, or not running, or the lock expired. Sets running, jobId, lockUntil, attempts+1.
    async fn try_lock(
        &self,
        scope: &str,
        sk: &str,
        job_id: &str,
        now: i64,
        until: i64,
    ) -> Result<bool, ResearchError>;
    /// Worker check: the lock row still belongs to `job_id` and is running.
    async fn owns(&self, scope: &str, sk: &str, job_id: &str) -> Result<bool, ResearchError>;
    /// Flips `sks` (lock row first, conditional on `job_id`). False when another job owns the lock.
    async fn finish(
        &self,
        scope: &str,
        sks: &[String],
        job_id: &str,
        f: Finish<'_>,
    ) -> Result<bool, ResearchError>;
    async fn invalidate(&self, scope: &str, sk: &str) -> Result<(), ResearchError>;
    /// Every row in status `failed`, with its scope. Used by the background retry (a scan; see `retry.rs`).
    async fn failed_rows(&self) -> Result<Vec<(String, StatusRow)>, ResearchError>;
    async fn searches_today(&self, day: &str) -> Result<u32, ResearchError>;
    async fn add_searches(&self, day: &str, n: u32, now: i64) -> Result<(), ResearchError>;
}

#[async_trait::async_trait]
pub trait ObjectStore: Send + Sync {
    async fn put(&self, key: &str, body: Vec<u8>) -> Result<(), ResearchError>;
    async fn get(&self, key: &str) -> Result<Option<Vec<u8>>, ResearchError>;
}

/// Queue boundary for briefing jobs: one JSON message per job.
#[async_trait::async_trait]
pub trait MessageQueue: Send + Sync {
    async fn send(&self, body: String) -> Result<(), ResearchError>;
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobMessage {
    pub briefing_job: JobKey,
    /// Display name for the prompt, for example "Tokyo, Japan". From the API's own tables.
    pub subject: String,
    /// Display name of the home country for the prompt, for example "the United States". Set exactly
    /// when `briefing_job.home` is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home_name: Option<String>,
    pub job_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartOutcome {
    Queued,
    AlreadyRunning,
    Capped,
}

pub fn day_of(now: i64) -> String {
    crate::store::day_of(now)
}

// ---------------------------------------------------------------------------------------------
// API side

pub struct BriefingRequester {
    pub status: Arc<dyn StatusStore>,
    pub queue: Arc<dyn MessageQueue>,
    pub daily_search_cap: u32,
}

impl BriefingRequester {
    pub async fn start(
        &self,
        key: &JobKey,
        subject: &str,
        home_name: Option<&str>,
        now: i64,
    ) -> Result<StartOutcome, ResearchError> {
        let job = key
            .kind()
            .filter(|_| key.is_valid())
            .ok_or_else(|| ResearchError::Invalid("bad job key".into()))?;
        if job.uses_ai() && self.status.searches_today(&day_of(now)).await? >= self.daily_search_cap
        {
            emit_request(job, "capped");
            return Ok(StartOutcome::Capped);
        }
        let job_id = crate::service::new_job_id();
        if !self
            .status
            .try_lock(
                &key.scope,
                &key.lock_sk(),
                &job_id,
                now,
                now + JOB_LOCK_SECS,
            )
            .await?
        {
            return Ok(StartOutcome::AlreadyRunning);
        }
        let msg = JobMessage {
            briefing_job: key.clone(),
            subject: subject.into(),
            home_name: key.home.as_ref().and(home_name).map(str::to_string),
            job_id: job_id.clone(),
        };
        let body = serde_json::to_string(&msg).map_err(|e| ResearchError::Store(e.to_string()))?;
        if let Err(e) = self.queue.send(body).await {
            let sks = section_sks(key, job);
            let _ = self
                .status
                .finish(
                    &key.scope,
                    &sks,
                    &job_id,
                    Finish::Failed {
                        reason: "queue",
                        at: now,
                    },
                )
                .await;
            return Err(e);
        }
        emit_request(job, "queued");
        Ok(StartOutcome::Queued)
    }
}

fn emit_request(job: Job, outcome: &str) {
    Emf::new()
        .dim("Outcome", outcome)
        .group(&[&["Outcome"]])
        .metric("BriefingRequests", 1.0, Unit::Count)
        .prop("job", job.name())
        .emit();
}

fn section_sks(key: &JobKey, job: Job) -> Vec<String> {
    job.sections().iter().map(|s| key.row_sk(s)).collect()
}

// ---------------------------------------------------------------------------------------------
// Worker side

/// Produces the data of one job. Implementations: [`AgentSections`] (AI), [`HolidayApi`] for holidays,
/// and test fakes.
#[async_trait::async_trait]
pub trait SectionResearcher: Send + Sync {
    async fn run(
        &self,
        key: &JobKey,
        job: Job,
        subject: &str,
        home: Option<&str>,
    ) -> (Result<JobResult, ResearchError>, Usage);
    fn model(&self, job: Job) -> String;
}

pub struct AgentSections {
    pub agent: AgentResearcher,
    pub model: String,
}

#[async_trait::async_trait]
impl SectionResearcher for AgentSections {
    async fn run(
        &self,
        key: &JobKey,
        job: Job,
        subject: &str,
        home_name: Option<&str>,
    ) -> (Result<JobResult, ResearchError>, Usage) {
        let home = key.home.as_deref().zip(home_name);
        sections::run(&self.agent, job, subject, home, &key.scope).await
    }
    fn model(&self, _: Job) -> String {
        self.model.clone()
    }
}

/// Nager.Date public holidays (https://date.nager.at, free, no key, MIT-licensed data).
pub struct HolidayApi {
    pub http: reqwest::Client,
    pub base: String,
}

impl HolidayApi {
    pub fn new() -> Self {
        Self {
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .user_agent("Adventure Sketch/1.0 (https://github.com/rdbatch/adventure-sketch)")
                .build()
                .unwrap_or_default(),
            base: "https://date.nager.at/api/v3".into(),
        }
    }

    pub async fn year(&self, cc: &str, year: i32) -> Result<JobResult, ResearchError> {
        if let Some(r) = static_holidays(cc, year) {
            return Ok(r);
        }
        let url = format!("{}/PublicHolidays/{year}/{cc}", self.base);
        let r = self
            .http
            .get(&url)
            .send()
            .await
            .map_err(|e| ResearchError::Model(format!("holidays: {e}")))?;
        if r.status().as_u16() == 404 || r.status().as_u16() == 204 {
            return Err(ResearchError::Invalid(format!(
                "no holiday data for {cc} {year}"
            )));
        }
        if !r.status().is_success() {
            return Err(ResearchError::Model(format!(
                "holidays http {}",
                r.status()
            )));
        }
        let raw: Value = r
            .json()
            .await
            .map_err(|e| ResearchError::Model(format!("holidays json: {e}")))?;
        let items: Vec<Value> = raw
            .as_array()
            .into_iter()
            .flatten()
            .map(|h| {
                json!({"date": h["date"], "name": h["name"], "localName": h["localName"],
                    "scope": if h["global"].as_bool().unwrap_or(true) { "national" } else { "regional" }})
            })
            .collect();
        let data = crate::shape::conform(
            &sections::data_schema("holidays"),
            &json!({ "items": items }),
            "holidays",
        )
        .map_err(|e| ResearchError::Invalid(e.message()))?;
        Ok(JobResult {
            sections: vec![("holidays".into(), data)],
            sources: vec![Source {
                url: format!("https://date.nager.at/PublicHoliday/Country/{cc}/{year}"),
                title: Some("Nager.Date public holidays".into()),
            }],
        })
    }
}

const STATIC_HOLIDAYS: &str = include_str!("holidays.tsv");

/// Holidays from the static table (`holidays.tsv`) for countries Nager.Date lacks. `None` when the table
/// has no row for that country and year.
pub fn static_holidays(cc: &str, year: i32) -> Option<JobResult> {
    let prefix = format!("{cc}|{year}-");
    let items: Vec<Value> = STATIC_HOLIDAYS
        .lines()
        .filter(|l| l.starts_with(&prefix))
        .filter_map(|l| {
            let p: Vec<&str> = l.split('|').collect();
            (p.len() == 4).then(
                || json!({"date": p[1], "name": p[2], "localName": p[3], "scope": "national"}),
            )
        })
        .collect();
    if items.is_empty() {
        return None;
    }
    let source = match cc {
        "TW" => Source {
            url: "https://data.gov.tw/dataset/14718".into(),
            title: Some("DGPA government office calendar (data.gov.tw)".into()),
        },
        _ => Source {
            url: "https://date.nager.at".into(),
            title: None,
        },
    };
    Some(JobResult {
        sections: vec![("holidays".into(), json!({ "items": items }))],
        sources: vec![source],
    })
}

impl Default for HolidayApi {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobOutcome {
    Ready,
    Failed,
    Skipped,
}

pub struct BriefingWorker {
    pub status: Arc<dyn StatusStore>,
    pub objects: Arc<dyn ObjectStore>,
    pub ai: Arc<dyn SectionResearcher>,
    pub holidays: Arc<dyn SectionResearcher>,
}

#[async_trait::async_trait]
impl SectionResearcher for HolidayApi {
    async fn run(
        &self,
        key: &JobKey,
        _: Job,
        _: &str,
        _: Option<&str>,
    ) -> (Result<JobResult, ResearchError>, Usage) {
        (
            self.year(&key.scope, key.year.unwrap_or(0)).await,
            Usage::default(),
        )
    }
    fn model(&self, _: Job) -> String {
        "dataset:nager.date".into()
    }
}

impl BriefingWorker {
    /// Err only for store errors (the queue then retries); research failures are stored as failed.
    pub async fn process(&self, msg: &JobMessage, now: i64) -> Result<JobOutcome, ResearchError> {
        let key = &msg.briefing_job;
        let Some(job) = key.kind().filter(|_| key.is_valid()) else {
            tracing::error!(job = %key.job, "dropping invalid briefing job");
            return Ok(JobOutcome::Skipped);
        };
        if !self
            .status
            .owns(&key.scope, &key.lock_sk(), &msg.job_id)
            .await?
        {
            return Ok(JobOutcome::Skipped);
        }
        let src: &dyn SectionResearcher = if job.uses_ai() {
            &*self.ai
        } else {
            &*self.holidays
        };
        let t = std::time::Instant::now();
        let (res, usage) = src
            .run(key, job, &msg.subject, msg.home_name.as_deref())
            .await;
        if usage.searches > 0 {
            self.status
                .add_searches(&day_of(now), usage.searches, now)
                .await?;
        }
        let sks = section_sks(key, job);
        let (outcome, code) = match res {
            Ok(r) => {
                let at = chrono::Utc::now();
                for (section, data) in &r.sections {
                    let file = ResultFile {
                        schema_version: SCHEMA_VERSION,
                        key: key.object_key(section),
                        data: data.clone(),
                        researched_at: at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
                        model: src.model(job),
                        sources: r.sources.clone(),
                    };
                    let body = serde_json::to_vec(&file)
                        .map_err(|e| ResearchError::Store(e.to_string()))?;
                    self.objects.put(&file.key, body).await?;
                }
                self.status
                    .finish(
                        &key.scope,
                        &sks,
                        &msg.job_id,
                        Finish::Ready {
                            researched_at: at.timestamp(),
                        },
                    )
                    .await?;
                (JobOutcome::Ready, "ok".to_string())
            }
            Err(e) => {
                let code = failure_code(&e);
                tracing::warn!(job = job.name(), scope = %key.scope, code, "briefing job failed");
                Emf::new()
                    .dim("Code", &code)
                    .group(&[&["Code"]])
                    .metric("BriefingFailures", 1.0, Unit::Count)
                    .prop("job", job.name())
                    .emit();
                self.status
                    .finish(
                        &key.scope,
                        &sks,
                        &msg.job_id,
                        Finish::Failed {
                            reason: &code,
                            at: now,
                        },
                    )
                    .await?;
                (JobOutcome::Failed, code)
            }
        };
        // Tokens and tool calls are in the per-job ResearchInputTokens/ResearchToolCalls lines (agent.rs).
        Emf::new()
            .dim("Job", job.name())
            .dim(
                "Outcome",
                if outcome == JobOutcome::Ready {
                    "ready"
                } else {
                    "failed"
                },
            )
            .group(&[&["Job"], &["Outcome"]])
            .metric("BriefingJobs", 1.0, Unit::Count)
            .group(&[&[]])
            .metric(
                "BriefingJobMs",
                t.elapsed().as_secs_f64() * 1000.0,
                Unit::Milliseconds,
            )
            .prop("reason", code)
            .prop("scope", key.scope.clone())
            .prop("searches", usage.searches)
            .prop("fetches", usage.fetches)
            .prop("inputTokens", usage.input_tokens)
            .prop("outputTokens", usage.output_tokens)
            .emit();
        Ok(outcome)
    }
}

// ---------------------------------------------------------------------------------------------
// Stores: in memory, DynamoDB; objects: in memory, directory, S3

#[derive(Default)]
pub struct MemoryStatus {
    rows: Mutex<HashMap<(String, String), StatusRow>>,
    searches: Mutex<HashMap<String, u32>>,
}

#[async_trait::async_trait]
impl StatusStore for MemoryStatus {
    async fn rows(&self, scope: &str) -> Result<Vec<StatusRow>, ResearchError> {
        let m = self.rows.lock().unwrap();
        Ok(m.iter()
            .filter(|((s, _), _)| s == scope)
            .map(|(_, r)| r.clone())
            .collect())
    }
    async fn try_lock(
        &self,
        scope: &str,
        sk: &str,
        job_id: &str,
        now: i64,
        until: i64,
    ) -> Result<bool, ResearchError> {
        let mut m = self.rows.lock().unwrap();
        let r = m
            .entry((scope.into(), sk.into()))
            .or_insert_with(|| StatusRow {
                sk: sk.into(),
                ..Default::default()
            });
        if r.status == "running" && r.lock_until.is_some_and(|l| l >= now) {
            return Ok(false);
        }
        r.status = "running".into();
        r.job_id = Some(job_id.into());
        r.lock_until = Some(until);
        r.attempts += 1;
        Ok(true)
    }
    async fn owns(&self, scope: &str, sk: &str, job_id: &str) -> Result<bool, ResearchError> {
        let m = self.rows.lock().unwrap();
        Ok(m.get(&(scope.into(), sk.into()))
            .is_some_and(|r| r.status == "running" && r.job_id.as_deref() == Some(job_id)))
    }
    async fn finish(
        &self,
        scope: &str,
        sks: &[String],
        job_id: &str,
        f: Finish<'_>,
    ) -> Result<bool, ResearchError> {
        let mut m = self.rows.lock().unwrap();
        if !m
            .get(&(scope.into(), sks[0].clone()))
            .is_some_and(|r| r.job_id.as_deref() == Some(job_id))
        {
            return Ok(false);
        }
        for sk in sks {
            let r = m
                .entry((scope.into(), sk.clone()))
                .or_insert_with(|| StatusRow {
                    sk: sk.clone(),
                    ..Default::default()
                });
            r.lock_until = None;
            match f {
                Finish::Ready { researched_at } => {
                    r.status = "ready".into();
                    r.researched_at = Some(researched_at);
                    r.invalid = false;
                    r.reason = None;
                    r.failures = 0;
                    r.failing_since = None;
                }
                Finish::Failed { reason, at } => {
                    r.status = "failed".into();
                    r.reason = Some(reason.into());
                    r.failed_at = Some(at);
                    r.failures += 1;
                    r.failing_since.get_or_insert(at);
                }
            }
        }
        Ok(true)
    }
    async fn invalidate(&self, scope: &str, sk: &str) -> Result<(), ResearchError> {
        if let Some(r) = self
            .rows
            .lock()
            .unwrap()
            .get_mut(&(scope.into(), sk.into()))
        {
            r.invalid = true;
        }
        Ok(())
    }
    async fn failed_rows(&self) -> Result<Vec<(String, StatusRow)>, ResearchError> {
        let m = self.rows.lock().unwrap();
        Ok(m.iter()
            .filter(|(_, r)| r.status == "failed")
            .map(|((s, _), r)| (s.clone(), r.clone()))
            .collect())
    }
    async fn searches_today(&self, day: &str) -> Result<u32, ResearchError> {
        Ok(*self.searches.lock().unwrap().get(day).unwrap_or(&0))
    }
    async fn add_searches(&self, day: &str, n: u32, _: i64) -> Result<(), ResearchError> {
        *self.searches.lock().unwrap().entry(day.into()).or_default() += n;
        Ok(())
    }
}

pub struct DynamoStatus {
    client: aws_sdk_dynamodb::Client,
    table: String,
}

impl DynamoStatus {
    pub fn new(client: aws_sdk_dynamodb::Client, table: impl Into<String>) -> Self {
        Self {
            client,
            table: table.into(),
        }
    }
}

fn st_err(e: impl std::fmt::Display) -> ResearchError {
    ResearchError::Store(e.to_string())
}

fn n(v: Option<&A>) -> Option<i64> {
    v.and_then(|a| a.as_n().ok()).and_then(|s| s.parse().ok())
}
fn s_(v: Option<&A>) -> Option<String> {
    v.and_then(|a| a.as_s().ok()).cloned()
}

fn status_row(i: &HashMap<String, A>) -> StatusRow {
    StatusRow {
        sk: s_(i.get("SK")).unwrap_or_default(),
        status: s_(i.get("status")).unwrap_or_default(),
        job_id: s_(i.get("jobId")),
        lock_until: n(i.get("lockUntil")),
        attempts: n(i.get("attempts")).unwrap_or(0) as u32,
        failed_at: n(i.get("failedAt")),
        reason: s_(i.get("reason")),
        researched_at: n(i.get("researchedAt")),
        invalid: i
            .get("invalid")
            .and_then(|a| a.as_bool().ok())
            .copied()
            .unwrap_or(false),
        failures: n(i.get("failures")).unwrap_or(0) as u32,
        failing_since: n(i.get("failingSince")),
    }
}

#[async_trait::async_trait]
impl StatusStore for DynamoStatus {
    async fn rows(&self, scope: &str) -> Result<Vec<StatusRow>, ResearchError> {
        let out = self
            .client
            .query()
            .table_name(&self.table)
            .key_condition_expression("PK = :pk")
            .expression_attribute_values(":pk", A::S(row_pk(scope)))
            .consistent_read(true)
            .send()
            .await
            .map_err(st_err)?;
        Ok(out.items().iter().map(status_row).collect())
    }

    async fn try_lock(
        &self,
        scope: &str,
        sk: &str,
        job_id: &str,
        now: i64,
        until: i64,
    ) -> Result<bool, ResearchError> {
        let r = self
            .client
            .update_item()
            .table_name(&self.table)
            .key("PK", A::S(row_pk(scope)))
            .key("SK", A::S(sk.into()))
            .update_expression("SET #s = :run, jobId = :j, lockUntil = :u ADD attempts :one")
            .condition_expression("attribute_not_exists(PK) OR #s <> :run OR lockUntil < :now")
            .expression_attribute_names("#s", "status")
            .expression_attribute_values(":run", A::S("running".into()))
            .expression_attribute_values(":j", A::S(job_id.into()))
            .expression_attribute_values(":u", A::N(until.to_string()))
            .expression_attribute_values(":now", A::N(now.to_string()))
            .expression_attribute_values(":one", A::N("1".into()))
            .send()
            .await;
        match r {
            Ok(_) => Ok(true),
            Err(e)
                if e.as_service_error()
                    .is_some_and(|x| x.is_conditional_check_failed_exception()) =>
            {
                Ok(false)
            }
            Err(e) => Err(st_err(e)),
        }
    }

    async fn owns(&self, scope: &str, sk: &str, job_id: &str) -> Result<bool, ResearchError> {
        let out = self
            .client
            .get_item()
            .table_name(&self.table)
            .key("PK", A::S(row_pk(scope)))
            .key("SK", A::S(sk.into()))
            .consistent_read(true)
            .send()
            .await
            .map_err(st_err)?;
        Ok(out.item().is_some_and(|i| {
            s_(i.get("status")).as_deref() == Some("running")
                && s_(i.get("jobId")).as_deref() == Some(job_id)
        }))
    }

    async fn finish(
        &self,
        scope: &str,
        sks: &[String],
        job_id: &str,
        f: Finish<'_>,
    ) -> Result<bool, ResearchError> {
        for (i, sk) in sks.iter().enumerate() {
            let mut u = self
                .client
                .update_item()
                .table_name(&self.table)
                .key("PK", A::S(row_pk(scope)))
                .key("SK", A::S(sk.clone()))
                .expression_attribute_names("#s", "status");
            u = match f {
                Finish::Ready { researched_at } => u
                    .update_expression("SET #s = :st, researchedAt = :t, failures = :z REMOVE lockUntil, invalid, reason, failingSince")
                    .expression_attribute_values(":z", A::N("0".into()))
                    .expression_attribute_values(":st", A::S("ready".into()))
                    .expression_attribute_values(":t", A::N(researched_at.to_string())),
                Finish::Failed { reason, at } => u
                    .update_expression("SET #s = :st, reason = :r, failedAt = :t, failingSince = if_not_exists(failingSince, :t) REMOVE lockUntil ADD failures :one")
                    .expression_attribute_values(":one", A::N("1".into()))
                    .expression_attribute_values(":st", A::S("failed".into()))
                    .expression_attribute_values(":r", A::S(reason.chars().take(64).collect()))
                    .expression_attribute_values(":t", A::N(at.to_string())),
            };
            if i == 0 {
                u = u
                    .condition_expression("jobId = :j")
                    .expression_attribute_values(":j", A::S(job_id.into()));
            }
            match u.send().await {
                Ok(_) => {}
                Err(e)
                    if i == 0
                        && e.as_service_error()
                            .is_some_and(|x| x.is_conditional_check_failed_exception()) =>
                {
                    return Ok(false)
                }
                Err(e) => return Err(st_err(e)),
            }
        }
        Ok(true)
    }

    async fn invalidate(&self, scope: &str, sk: &str) -> Result<(), ResearchError> {
        self.client
            .update_item()
            .table_name(&self.table)
            .key("PK", A::S(row_pk(scope)))
            .key("SK", A::S(sk.into()))
            .update_expression("SET invalid = :t")
            .expression_attribute_values(":t", A::Bool(true))
            .send()
            .await
            .map_err(st_err)?;
        Ok(())
    }

    /// A scan of the whole table with a filter, so it reads every item once. Fine while the table is
    /// small (shortcut: a few MB, run every 30 minutes); use a sparse index on failed rows when it grows.
    async fn failed_rows(&self) -> Result<Vec<(String, StatusRow)>, ResearchError> {
        let mut out = vec![];
        let mut start = None;
        loop {
            let r = self
                .client
                .scan()
                .table_name(&self.table)
                .filter_expression("begins_with(PK, :p) AND #s = :f")
                .expression_attribute_names("#s", "status")
                .expression_attribute_values(":p", A::S("RESEARCH#".into()))
                .expression_attribute_values(":f", A::S("failed".into()))
                .set_exclusive_start_key(start)
                .send()
                .await
                .map_err(st_err)?;
            for i in r.items() {
                if let Some(scope) =
                    s_(i.get("PK")).and_then(|p| p.strip_prefix("RESEARCH#").map(String::from))
                {
                    out.push((scope, status_row(i)));
                }
            }
            start = r.last_evaluated_key().cloned();
            if start.is_none() {
                return Ok(out);
            }
        }
    }

    async fn searches_today(&self, day: &str) -> Result<u32, ResearchError> {
        let out = self
            .client
            .get_item()
            .table_name(&self.table)
            .key("PK", A::S(format!("RESEARCHCAP#{day}")))
            .key("SK", A::S("SEARCHES".into()))
            .send()
            .await
            .map_err(st_err)?;
        Ok(out.item().and_then(|i| n(i.get("n"))).unwrap_or(0) as u32)
    }

    async fn add_searches(&self, day: &str, k: u32, now: i64) -> Result<(), ResearchError> {
        self.client
            .update_item()
            .table_name(&self.table)
            .key("PK", A::S(format!("RESEARCHCAP#{day}")))
            .key("SK", A::S("SEARCHES".into()))
            .update_expression("ADD n :k SET #ttl = :ttl")
            .expression_attribute_names("#ttl", "ttl")
            .expression_attribute_values(":k", A::N(k.to_string()))
            .expression_attribute_values(":ttl", A::N((now + 3 * 24 * 3600).to_string()))
            .send()
            .await
            .map_err(st_err)?;
        Ok(())
    }
}

#[derive(Default)]
pub struct MemoryObjects(pub Mutex<HashMap<String, Vec<u8>>>);

#[async_trait::async_trait]
impl ObjectStore for MemoryObjects {
    async fn put(&self, key: &str, body: Vec<u8>) -> Result<(), ResearchError> {
        self.0.lock().unwrap().insert(key.into(), body);
        Ok(())
    }
    async fn get(&self, key: &str) -> Result<Option<Vec<u8>>, ResearchError> {
        Ok(self.0.lock().unwrap().get(key).cloned())
    }
}

/// Local stand-in for the bucket: files under a directory. Writes go to a temp file, then a
/// rename, so a reader never sees a half-written file (like an S3 PUT).
pub struct DirObjects(pub std::path::PathBuf);

impl DirObjects {
    fn path(&self, key: &str) -> Result<std::path::PathBuf, ResearchError> {
        if key.split('/').any(|p| p.is_empty() || p == "..") {
            return Err(ResearchError::Store("bad object key".into()));
        }
        Ok(self.0.join(key))
    }
}

#[async_trait::async_trait]
impl ObjectStore for DirObjects {
    async fn put(&self, key: &str, body: Vec<u8>) -> Result<(), ResearchError> {
        let p = self.path(key)?;
        if let Some(d) = p.parent() {
            tokio::fs::create_dir_all(d).await.map_err(st_err)?;
        }
        let tmp = p.with_extension(format!("tmp-{}", crate::service::new_job_id()));
        tokio::fs::write(&tmp, body).await.map_err(st_err)?;
        tokio::fs::rename(&tmp, &p).await.map_err(st_err)
    }
    async fn get(&self, key: &str) -> Result<Option<Vec<u8>>, ResearchError> {
        match tokio::fs::read(self.path(key)?).await {
            Ok(b) => Ok(Some(b)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(st_err(e)),
        }
    }
}

pub struct S3Objects {
    pub client: aws_sdk_s3::Client,
    pub bucket: String,
}

impl S3Objects {
    pub fn from_conf(conf: &aws_config::SdkConfig, bucket: impl Into<String>) -> Self {
        Self {
            client: aws_sdk_s3::Client::new(conf),
            bucket: bucket.into(),
        }
    }
}

#[async_trait::async_trait]
impl ObjectStore for S3Objects {
    async fn put(&self, key: &str, body: Vec<u8>) -> Result<(), ResearchError> {
        self.client
            .put_object()
            .bucket(&self.bucket)
            .key(key)
            .content_type("application/json")
            .body(body.into())
            .send()
            .await
            .map_err(|e| {
                ResearchError::Store(format!(
                    "s3 put: {}",
                    aws_sdk_s3::error::DisplayErrorContext(e)
                ))
            })?;
        Ok(())
    }
    async fn get(&self, key: &str) -> Result<Option<Vec<u8>>, ResearchError> {
        match self
            .client
            .get_object()
            .bucket(&self.bucket)
            .key(key)
            .send()
            .await
        {
            Ok(o) => {
                let b = o.body.collect().await.map_err(st_err)?;
                Ok(Some(b.into_bytes().to_vec()))
            }
            Err(e) if e.as_service_error().is_some_and(|x| x.is_no_such_key()) => Ok(None),
            Err(e) => Err(ResearchError::Store(format!(
                "s3 get: {}",
                aws_sdk_s3::error::DisplayErrorContext(e)
            ))),
        }
    }
}

/// Briefing jobs on the research SQS queue (same queue as payment jobs; the body tells them apart).
pub struct SqsMessages {
    pub client: aws_sdk_sqs::Client,
    pub url: String,
}

#[async_trait::async_trait]
impl MessageQueue for SqsMessages {
    async fn send(&self, body: String) -> Result<(), ResearchError> {
        self.client
            .send_message()
            .queue_url(&self.url)
            .message_body(body)
            .send()
            .await
            .map_err(|e| ResearchError::Store(format!("sqs: {e}")))?;
        Ok(())
    }
}

/// In-process queue for the local server: jobs run one at a time, like SQS batch size 1.
pub struct LocalMessages(tokio::sync::mpsc::UnboundedSender<String>);

#[async_trait::async_trait]
impl MessageQueue for LocalMessages {
    async fn send(&self, body: String) -> Result<(), ResearchError> {
        self.0
            .send(body)
            .map_err(|_| ResearchError::Store("local worker stopped".into()))
    }
}

pub fn start_local(worker: Arc<BriefingWorker>) -> LocalMessages {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    tokio::spawn(async move {
        while let Some(body) = rx.recv().await {
            match serde_json::from_str::<JobMessage>(&body) {
                Ok(m) => {
                    if let Err(e) = worker.process(&m, crate::now_secs()).await {
                        tracing::error!(error = %e, "local briefing job failed");
                    }
                }
                Err(_) => tracing::error!("bad local briefing message"),
            }
        }
    });
    LocalMessages(tx)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake(Mutex<u32>, bool);
    #[async_trait::async_trait]
    impl SectionResearcher for Fake {
        async fn run(
            &self,
            _: &JobKey,
            job: Job,
            _: &str,
            _: Option<&str>,
        ) -> (Result<JobResult, ResearchError>, Usage) {
            *self.0.lock().unwrap() += 1;
            let r = if self.1 {
                Ok(JobResult {
                    sections: job
                        .sections()
                        .iter()
                        .map(|s| ((*s).to_string(), json!({"ok": s})))
                        .collect(),
                    sources: vec![Source {
                        url: "https://a.example/".into(),
                        title: None,
                    }],
                })
            } else {
                Err(ResearchError::Invalid("no content: x".into()))
            };
            (
                r,
                Usage {
                    searches: 2,
                    ..Default::default()
                },
            )
        }
        fn model(&self, _: Job) -> String {
            "fake".into()
        }
    }

    struct Q(Mutex<Vec<String>>);
    #[async_trait::async_trait]
    impl MessageQueue for Q {
        async fn send(&self, b: String) -> Result<(), ResearchError> {
            self.0.lock().unwrap().push(b);
            Ok(())
        }
    }

    #[test]
    fn static_holidays_cover_taiwan_and_match_the_schema() {
        for y in [2026, 2027] {
            let r = static_holidays("TW", y).unwrap();
            let d = &r.sections[0].1;
            let n = d["items"].as_array().unwrap().len();
            assert!(n >= 14, "{y}: {n}");
            let c =
                crate::shape::conform(&sections::data_schema("holidays"), d, "holidays").unwrap();
            assert_eq!(&c, d, "already in schema shape");
            assert!(d["items"]
                .as_array()
                .unwrap()
                .iter()
                .all(|h| h["date"].as_str().unwrap().starts_with(&y.to_string())));
        }
        assert!(static_holidays("TW", 2031).is_none());
        assert!(static_holidays("JP", 2027).is_none());
        assert_eq!(
            crate::validate::reason_code("no holiday data for TW 2031"),
            "no_data"
        );
    }

    #[test]
    fn keys_and_layout() {
        let k = JobKey::new(Job::GettingAround, "JP-1850147", Some(2027));
        assert!(k.is_valid() && k.year.is_none());
        assert_eq!(k.lock_sk(), "transit");
        assert_eq!(
            k.object_key("airport"),
            "research/city/JP-1850147/airport.json"
        );
        let h = JobKey::new(Job::Holidays, "JP", Some(2027));
        assert_eq!(
            (h.lock_sk(), h.object_key("holidays")),
            (
                "holidays#2027".into(),
                "research/country/JP/holidays-2027.json".into()
            )
        );
        assert!(!JobKey::new(Job::Holidays, "JP", None).is_valid());
        assert!(!JobKey::new(Job::Crime, "JP", None).is_valid());
        assert!(!JobKey::new(Job::Money, "JP-1", None).is_valid());
        assert!(!JobKey {
            job: "crime".into(),
            scope: "JP-../x".into(),
            year: None,
            home: None,
        }
        .is_valid());
    }

    /// Origin-dependent jobs are keyed by (country, home); the rest ignore the home country.
    #[test]
    fn home_country_is_part_of_the_key_only_for_origin_jobs() {
        let us = JobKey::new(Job::CustomsLaws, "JP", None).with_home(Some("US"));
        let uk = JobKey::new(Job::CustomsLaws, "JP", None).with_home(Some("GB"));
        let none = JobKey::new(Job::CustomsLaws, "JP", None);
        assert_eq!(
            (us.lock_sk(), us.row_sk("laws"), us.object_key("laws")),
            (
                "customs@US".into(),
                "laws@US".into(),
                "research/country/JP/laws@US.json".into()
            )
        );
        assert_eq!(uk.object_key("laws"), "research/country/JP/laws@GB.json");
        assert_eq!(
            none.object_key("customs"),
            "research/country/JP/customs@neutral.json"
        );
        assert_eq!(
            JobKey::new(Job::Money, "JP", None)
                .with_home(Some("US"))
                .object_key("money"),
            "research/country/JP/money@US.json"
        );
        assert!(us.is_valid() && uk.is_valid() && none.is_valid());
        // place-only jobs never take a home, so a Boston and a London user share one row and one file
        for j in [Job::GettingAround, Job::Crime, Job::Weather, Job::Dish] {
            let a = JobKey::new(j, "JP-1850147", None).with_home(Some("US"));
            assert_eq!(a, JobKey::new(j, "JP-1850147", None));
        }
        let h = JobKey::new(Job::Holidays, "JP", Some(2027)).with_home(Some("US"));
        assert_eq!(h.lock_sk(), "holidays#2027");
        assert_eq!(h.home, None);
        // a hand-built home on a place-only job, or a bad code, is refused
        let mut bad = JobKey::new(Job::Crime, "JP-1850147", None);
        bad.home = Some("US".into());
        assert!(!bad.is_valid());
        let mut bad = JobKey::new(Job::Money, "JP", None);
        bad.home = Some("us".into());
        assert!(!bad.is_valid());
    }

    #[tokio::test]
    async fn each_home_country_gets_its_own_job_and_the_message_carries_the_home() {
        let status = Arc::new(MemoryStatus::default());
        let q = Arc::new(Q(Mutex::new(vec![])));
        let req = BriefingRequester {
            status: status.clone(),
            queue: q.clone(),
            daily_search_cap: 100,
        };
        let key = |h: Option<&str>| JobKey::new(Job::CustomsLaws, "JP", None).with_home(h);
        let us = Some("the United States");
        assert_eq!(
            req.start(&key(Some("US")), "Japan (JP)", us, 1000)
                .await
                .unwrap(),
            StartOutcome::Queued
        );
        // same home again: one job in flight. Another home or none: separate jobs.
        assert_eq!(
            req.start(&key(Some("US")), "Japan (JP)", us, 1001)
                .await
                .unwrap(),
            StartOutcome::AlreadyRunning
        );
        for h in [Some("GB"), None] {
            assert_eq!(
                req.start(&key(h), "Japan (JP)", Some("the United Kingdom"), 1002)
                    .await
                    .unwrap(),
                StartOutcome::Queued
            );
        }
        let msgs: Vec<JobMessage> =
            q.0.lock()
                .unwrap()
                .iter()
                .map(|b| serde_json::from_str(b).unwrap())
                .collect();
        assert_eq!(msgs.len(), 3);
        assert_eq!(
            (
                msgs[0].briefing_job.home.as_deref(),
                msgs[0].home_name.as_deref()
            ),
            (Some("US"), us)
        );
        // no home: the name is dropped even when the caller passed one
        assert_eq!(
            (
                msgs[2].briefing_job.home.as_deref(),
                msgs[2].home_name.as_deref()
            ),
            (None, None)
        );
        // an old message without the field still parses
        let old = r#"{"briefingJob":{"job":"money","scope":"JP"},"subject":"Japan","jobId":"x"}"#;
        assert!(serde_json::from_str::<JobMessage>(old).is_ok());
    }

    #[tokio::test]
    async fn one_job_per_key_files_first_then_status_and_search_cap() {
        let status = Arc::new(MemoryStatus::default());
        let objects = Arc::new(MemoryObjects::default());
        let q = Arc::new(Q(Mutex::new(vec![])));
        let req = BriefingRequester {
            status: status.clone(),
            queue: q.clone(),
            daily_search_cap: 3,
        };
        let k = JobKey::new(Job::GettingAround, "JP-1850147", None);
        assert_eq!(
            req.start(&k, "Tokyo, Japan", None, 1000).await.unwrap(),
            StartOutcome::Queued
        );
        assert_eq!(
            req.start(&k, "Tokyo, Japan", None, 1001).await.unwrap(),
            StartOutcome::AlreadyRunning
        );
        let ai = Arc::new(Fake(Mutex::new(0), true));
        let w = BriefingWorker {
            status: status.clone(),
            objects: objects.clone(),
            ai: ai.clone(),
            holidays: ai.clone(),
        };
        let msg: JobMessage = serde_json::from_str(&q.0.lock().unwrap()[0]).unwrap();
        assert_eq!(w.process(&msg, 1002).await.unwrap(), JobOutcome::Ready);
        // a duplicate delivery does nothing
        assert_eq!(w.process(&msg, 1003).await.unwrap(), JobOutcome::Skipped);
        assert_eq!(*ai.0.lock().unwrap(), 1);
        let rows = status.rows("JP-1850147").await.unwrap();
        assert!(rows
            .iter()
            .all(|r| r.status == "ready" && r.researched_at.is_some()));
        let f: ResultFile = serde_json::from_slice(
            &objects
                .get("research/city/JP-1850147/airport.json")
                .await
                .unwrap()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(
            (f.schema_version, f.model.as_str(), f.data["ok"].as_str()),
            (1, "fake", Some("airport"))
        );
        // a lock that expired can be taken again (crashed job)
        let k2 = JobKey::new(Job::Dish, "JP-1850147", None);
        assert_eq!(
            req.start(&k2, "Tokyo", None, 1000).await.unwrap(),
            StartOutcome::Queued
        );
        assert_eq!(
            req.start(&k2, "Tokyo", None, 1000 + JOB_LOCK_SECS + 1)
                .await
                .unwrap(),
            StartOutcome::Queued
        );
        // 2 searches used, cap 3: one more AI job may start, then the cap holds; holidays are not capped
        status.add_searches(&day_of(1000), 1, 1000).await.unwrap();
        let k3 = JobKey::new(Job::Crime, "JP-1850147", None);
        assert_eq!(
            req.start(&k3, "Tokyo", None, 1000).await.unwrap(),
            StartOutcome::Capped
        );
        assert_eq!(
            req.start(
                &JobKey::new(Job::Holidays, "JP", Some(2027)),
                "Japan",
                None,
                1000
            )
            .await
            .unwrap(),
            StartOutcome::Queued
        );
    }

    #[tokio::test]
    async fn failure_marks_every_section_and_keeps_old_data() {
        let status = Arc::new(MemoryStatus::default());
        let q = Arc::new(Q(Mutex::new(vec![])));
        let req = BriefingRequester {
            status: status.clone(),
            queue: q.clone(),
            daily_search_cap: 100,
        };
        let k = JobKey::new(Job::CustomsLaws, "JP", None);
        req.start(&k, "Japan", None, 10).await.unwrap();
        status
            .finish(
                "JP",
                &[k.row_sk("customs"), k.row_sk("laws")],
                &status.rows("JP").await.unwrap()[0].job_id.clone().unwrap(),
                Finish::Ready { researched_at: 5 },
            )
            .await
            .unwrap();
        req.start(&k, "Japan", None, 20).await.unwrap();
        let bad = Arc::new(Fake(Mutex::new(0), false));
        let w = BriefingWorker {
            status: status.clone(),
            objects: Arc::new(MemoryObjects::default()),
            ai: bad.clone(),
            holidays: bad,
        };
        let msg: JobMessage = serde_json::from_str(q.0.lock().unwrap().last().unwrap()).unwrap();
        assert_eq!(w.process(&msg, 30).await.unwrap(), JobOutcome::Failed);
        for r in status.rows("JP").await.unwrap() {
            assert_eq!(
                (r.status.as_str(), r.reason.as_deref(), r.researched_at),
                ("failed", Some("no_content"), Some(5))
            );
        }
    }

    #[tokio::test]
    async fn dir_objects_write_atomically_and_refuse_bad_keys() {
        let dir = std::env::temp_dir().join(format!(
            "adventure-sketch-objects-{}",
            crate::service::new_job_id()
        ));
        let o = DirObjects(dir.clone());
        o.put("research/country/JP/money.json", b"{}".to_vec())
            .await
            .unwrap();
        assert_eq!(
            o.get("research/country/JP/money.json")
                .await
                .unwrap()
                .unwrap(),
            b"{}"
        );
        assert!(o
            .get("research/country/JP/none.json")
            .await
            .unwrap()
            .is_none());
        assert!(o.put("research/../x", vec![]).await.is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
