//! API side ([`ResearchRequester`]: take the lock, enqueue) and consumer side ([`Worker`]).
use crate::store::{day_of, PaymentStore, Start};
use crate::{
    valid_country_code, Acceptance, CardAcceptance, JobQueue, PaymentData, ResearchError,
    Researcher, Source, LOCK_SECS,
};
use adventure_sketch_metrics::{ms_since, Emf, Unit};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestOutcome {
    /// Lock taken and a message sent.
    Queued,
    /// A fresh ready/failed row exists, or another job holds the lock. Nothing sent.
    NotNeeded,
    /// The [`RefreshGate`] said no after the lock was taken. The row is back as it was. Nothing sent.
    RateLimited,
}

/// Runs after the lock is taken and before the message is sent. Used for the "1 refresh per country per 24 h" rule:
/// the marker is written only for a request that really holds the lock, and with a conditional put.
#[async_trait::async_trait]
pub trait RefreshGate: Send + Sync {
    async fn allow(&self, country: &str, now: i64) -> Result<bool, ResearchError>;
}

/// What the API calls on trip create, stop country change and `refresh`.
/// Callers check the country table and the trip/stop match first (that data is in the domain crate).
#[derive(Clone)]
pub struct ResearchRequester {
    store: Arc<dyn PaymentStore>,
    queue: Arc<dyn JobQueue>,
}

/// A fresh random job id (128 bits, hex). It is the lock owner in the row and travels in the queue message.
pub fn new_job_id() -> String {
    use rand::RngCore;
    let mut b = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut b);
    hex::encode(b)
}

impl ResearchRequester {
    pub fn new(store: Arc<dyn PaymentStore>, queue: Arc<dyn JobQueue>) -> Self {
        Self { store, queue }
    }

    /// `force`: refresh a fresh row (the caller enforces its own 1-per-24h rule).
    pub async fn request(
        &self,
        country: &str,
        now: i64,
        force: bool,
    ) -> Result<RequestOutcome, ResearchError> {
        self.request_gated(country, now, force, None).await
    }

    /// Like [`request`](Self::request), with a gate between the lock and the send.
    pub async fn request_gated(
        &self,
        country: &str,
        now: i64,
        force: bool,
        gate: Option<&dyn RefreshGate>,
    ) -> Result<RequestOutcome, ResearchError> {
        if !valid_country_code(country) {
            return Err(ResearchError::Invalid(format!(
                "bad country code {country:?}"
            )));
        }
        let job_id = new_job_id();
        let prev = if gate.is_some() {
            self.store.get(country).await?
        } else {
            None
        };
        if !self
            .store
            .try_lock(country, now, now + LOCK_SECS, force, &job_id)
            .await?
        {
            return Ok(RequestOutcome::NotNeeded);
        }
        if let Some(g) = gate {
            let allowed = g.allow(country, now).await;
            if !matches!(allowed, Ok(true)) {
                let _ = self
                    .store
                    .restore(country, prev.as_ref(), now, &job_id)
                    .await;
                return allowed.map(|_| RequestOutcome::RateLimited);
            }
        }
        if let Err(e) = self.queue.send(country, &job_id).await {
            // Do not leave the country locked for 15 minutes behind a message that was never sent.
            let _ = self.store.put_failed(country, now, &job_id).await;
            return Err(e);
        }
        Ok(RequestOutcome::Queued)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobOutcome {
    Ready,
    Failed,
    /// Duplicate or stale message, or the country is fresh/locked by another job.
    Skipped,
}

#[derive(Default)]
struct Info {
    skip: &'static str,
    code: Option<&'static str>,
    started: bool,
    cap_hit: bool,
    ran: bool,
}

pub struct Worker {
    store: Arc<dyn PaymentStore>,
    researcher: Arc<dyn Researcher>,
    daily_cap: u32,
}

impl Worker {
    pub fn new(
        store: Arc<dyn PaymentStore>,
        researcher: Arc<dyn Researcher>,
        daily_cap: u32,
    ) -> Self {
        Self {
            store,
            researcher,
            daily_cap,
        }
    }

    /// Err only for store failures (SQS then retries). A failed research is stored as `failed` and returns Ok.
    ///
    /// `job_id` is the id the API wrote into the lock. The worker claims the row with a conditional update on it, so
    /// a duplicate delivery, or a message for a job that a refresh has since replaced, is skipped. The daily slot is
    /// taken once per job (when the claim is the first), not per retry. A message without an id (manual enqueue) takes
    /// the lock itself under a new id.
    pub async fn process(
        &self,
        country: &str,
        job_id: Option<&str>,
        now: i64,
    ) -> Result<JobOutcome, ResearchError> {
        let t = std::time::Instant::now();
        let mut info = Info::default();
        let out = self.process_inner(country, job_id, now, &mut info).await;
        let outcome = match (&out, info.ran) {
            (Ok(JobOutcome::Ready), _) => "ok",
            (Ok(JobOutcome::Failed), _) => "failed",
            (Ok(JobOutcome::Skipped), _) => info.skip,
            (Err(_), _) => "failed",
        };
        let mut m = Emf::new()
            .dim("Outcome", outcome)
            .dim(
                "Country",
                if valid_country_code(country) {
                    country
                } else {
                    "none"
                },
            )
            .group(&[&["Outcome"], &["Outcome", "Country"]])
            .metric("ResearchJobs", 1.0, Unit::Count);
        if info.started {
            m = m.group(&[&[]]).metric("ResearchStarted", 1.0, Unit::Count);
        }
        if info.cap_hit {
            m = m.group(&[&[]]).metric("DailyCapHit", 1.0, Unit::Count);
        }
        if info.ran {
            m = m
                .group(&[&[]])
                .metric("ResearchDurationMs", ms_since(t), Unit::Milliseconds);
        }
        m.emit();
        // `failed` only: skipped jobs have no failure code. A store error (SQS retries it) is code `store`.
        let code = match (&out, info.code) {
            (Err(e), _) => Some(e.code()),
            (Ok(JobOutcome::Failed), c) => Some(c.unwrap_or("other")),
            _ => None,
        };
        if let Some(code) = code {
            Emf::new()
                .dim("Code", code)
                .group(&[&["Code"]])
                .metric("ResearchFailures", 1.0, Unit::Count)
                .emit();
        }
        out
    }

    async fn process_inner(
        &self,
        country: &str,
        job_id: Option<&str>,
        now: i64,
        info: &mut Info,
    ) -> Result<JobOutcome, ResearchError> {
        info.skip = "duplicate";
        if !valid_country_code(country) {
            return Ok(JobOutcome::Skipped);
        }
        let own;
        let job_id = match job_id {
            Some(j) if !j.is_empty() && j.len() <= 64 => j,
            Some(_) => return Ok(JobOutcome::Skipped),
            None => {
                own = new_job_id();
                if !self
                    .store
                    .try_lock(country, now, now + LOCK_SECS, false, &own)
                    .await?
                {
                    info.skip = "skipped_cached";
                    return Ok(JobOutcome::Skipped);
                }
                &own
            }
        };
        let start = self
            .store
            .start_job(country, job_id, now, now + LOCK_SECS)
            .await?;
        if start == Start::Skip {
            return Ok(JobOutcome::Skipped);
        }
        info.started = start == Start::First;
        if start == Start::First
            && !self
                .store
                .take_daily_slot(&day_of(now), self.daily_cap, now)
                .await?
        {
            tracing::warn!(country, "daily research cap reached");
            info.cap_hit = true;
            info.code = Some("daily_cap");
            self.store.put_failed(country, now, job_id).await?;
            return Ok(JobOutcome::Failed);
        }
        info.ran = true;
        let (ok, out) = match self.researcher.research(country).await {
            Ok(data) => (
                self.store.put_ready(country, &data, now, job_id).await?,
                JobOutcome::Ready,
            ),
            Err(e) => {
                tracing::warn!(country, error = %e, code = e.code(), "research failed");
                info.code = Some(e.code());
                (
                    self.store.put_failed(country, now, job_id).await?,
                    JobOutcome::Failed,
                )
            }
        };
        // The row now belongs to another job (a refresh replaced the lock): nothing was written.
        Ok(if ok { out } else { JobOutcome::Skipped })
    }
}

/// `RESEARCH_MODE=stub`: canned data, no network.
pub struct StubResearcher;

#[async_trait::async_trait]
impl Researcher for StubResearcher {
    async fn research(&self, country: &str) -> Result<PaymentData, ResearchError> {
        Ok(PaymentData {
            cash_usage: Some(format!(
                "Stub data for {country}: carry some cash for small shops and markets."
            )),
            card_acceptance: CardAcceptance {
                visa: Acceptance::Widespread,
                mastercard: Acceptance::Widespread,
                amex: Acceptance::Limited,
                notes: Some("Stub data, not researched.".into()),
            },
            tips: Some(
                "Stub data: tipping is optional. Contactless cards and phones work in most places."
                    .into(),
            ),
            sources: vec![Source {
                url: "https://example.com/stub".into(),
                title: Some("Stub source".into()),
            }],
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::store::MemoryPaymentStore;
    use crate::{PaymentRecord, Status};
    use std::sync::Mutex;

    #[derive(Default)]
    pub struct VecQueue(pub Mutex<Vec<String>>, pub bool);
    #[async_trait::async_trait]
    impl JobQueue for VecQueue {
        async fn send(&self, c: &str, _job_id: &str) -> Result<(), ResearchError> {
            if self.1 {
                return Err(ResearchError::Store("sqs down".into()));
            }
            self.0.lock().unwrap().push(c.into());
            Ok(())
        }
    }

    struct Failing;
    #[async_trait::async_trait]
    impl Researcher for Failing {
        async fn research(&self, _: &str) -> Result<PaymentData, ResearchError> {
            Err(ResearchError::Invalid("no sources".into()))
        }
    }

    /// Locks `c` through the requester and returns the job id the API wrote into the row.
    async fn enqueue(s: &Arc<MemoryPaymentStore>, c: &str, now: i64) -> String {
        ResearchRequester::new(s.clone(), Arc::new(VecQueue::default()))
            .request(c, now, false)
            .await
            .unwrap();
        s.get(c).await.unwrap().unwrap().job_id.unwrap()
    }

    #[tokio::test]
    async fn request_locks_and_enqueues_once() {
        let (s, q) = (
            Arc::new(MemoryPaymentStore::default()),
            Arc::new(VecQueue::default()),
        );
        let r = ResearchRequester::new(s.clone(), q.clone());
        assert_eq!(
            r.request("AU", 100, false).await.unwrap(),
            RequestOutcome::Queued
        );
        assert_eq!(
            r.request("AU", 101, false).await.unwrap(),
            RequestOutcome::NotNeeded
        );
        assert_eq!(q.0.lock().unwrap().len(), 1);
        let row = s.get("AU").await.unwrap().unwrap();
        assert_eq!(row.status, Status::Pending);
        assert_eq!(row.job_id.unwrap().len(), 32);
        assert!(r.request("../x", 100, false).await.is_err());
    }

    #[tokio::test]
    async fn enqueue_failure_does_not_hold_the_lock() {
        let (s, q) = (
            Arc::new(MemoryPaymentStore::default()),
            Arc::new(VecQueue(Mutex::default(), true)),
        );
        let r = ResearchRequester::new(s.clone(), q);
        assert!(r.request("AU", 100, false).await.is_err());
        assert_eq!(s.get("AU").await.unwrap().unwrap().status, Status::Failed);
    }

    #[tokio::test]
    async fn worker_stores_ready_with_ttl_and_ignores_the_duplicate() {
        let s = Arc::new(MemoryPaymentStore::default());
        let j = enqueue(&s, "AU", 100).await;
        let w = Worker::new(s.clone(), Arc::new(StubResearcher), 10);
        assert_eq!(
            w.process("AU", Some(&j), 110).await.unwrap(),
            JobOutcome::Ready
        );
        let r = s.get("AU").await.unwrap().unwrap();
        assert_eq!(
            (r.status, r.researched_at, r.expires_at),
            (Status::Ready, Some(110), 110 + crate::READY_TTL_SECS)
        );
        assert_eq!(crate::READY_TTL_SECS, 90 * 24 * 3600);
        assert_eq!(
            w.process("AU", Some(&j), 120).await.unwrap(),
            JobOutcome::Skipped,
            "duplicate message"
        );
        let info = serde_json::to_value(r.to_info()).unwrap();
        assert_eq!(info["status"], "ready");
        assert!(info["cardAcceptance"]["visa"] == "widespread" && info["researchedAt"].is_string());
    }

    /// Counts calls so a test can prove a duplicate did not run a second job.
    struct Counting(std::sync::atomic::AtomicUsize);
    #[async_trait::async_trait]
    impl Researcher for Counting {
        async fn research(&self, c: &str) -> Result<PaymentData, ResearchError> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            StubResearcher.research(c).await
        }
    }

    #[tokio::test]
    async fn duplicate_delivery_while_running_does_not_run_twice() {
        let s = Arc::new(MemoryPaymentStore::default());
        let j = enqueue(&s, "AU", 100).await;
        // First delivery claims the job (and would be mid-research).
        assert_eq!(
            s.start_job("AU", &j, 101, 101 + LOCK_SECS).await.unwrap(),
            Start::First
        );
        let r = Arc::new(Counting(Default::default()));
        let w = Worker::new(s.clone(), r.clone(), 10);
        assert_eq!(
            w.process("AU", Some(&j), 102).await.unwrap(),
            JobOutcome::Skipped
        );
        assert_eq!(r.0.load(std::sync::atomic::Ordering::SeqCst), 0);
        assert_eq!(s.get("AU").await.unwrap().unwrap().status, Status::Running);
        assert_eq!(
            serde_json::to_value(s.get("AU").await.unwrap().unwrap().to_info()).unwrap()["status"],
            "pending",
            "the API still says pending"
        );
    }

    #[tokio::test]
    async fn a_replaced_job_cannot_overwrite_the_new_one() {
        let s = Arc::new(MemoryPaymentStore::default());
        let old = enqueue(&s, "AU", 100).await;
        s.start_job("AU", &old, 101, 101 + LOCK_SECS).await.unwrap();
        // Lock expires, a forced refresh takes the country under a new job id.
        let later = 100 + 2 * LOCK_SECS;
        assert!(s
            .try_lock("AU", later, later + LOCK_SECS, true, "new")
            .await
            .unwrap());
        assert!(!s
            .put_ready(
                "AU",
                &StubResearcher.research("AU").await.unwrap(),
                later,
                &old
            )
            .await
            .unwrap());
        assert!(!s.put_failed("AU", later, &old).await.unwrap());
        assert_eq!(s.get("AU").await.unwrap().unwrap().status, Status::Pending);
        let w = Worker::new(s.clone(), Arc::new(StubResearcher), 10);
        assert_eq!(
            w.process("AU", Some(&old), later + 1).await.unwrap(),
            JobOutcome::Skipped,
            "stale message for the old job"
        );
        assert_eq!(
            w.process("AU", Some("new"), later + 1).await.unwrap(),
            JobOutcome::Ready
        );
    }

    #[tokio::test]
    async fn failed_research_is_stored_with_short_expiry() {
        let s = Arc::new(MemoryPaymentStore::default());
        let w = Worker::new(s.clone(), Arc::new(Failing), 10);
        assert_eq!(
            w.process("AU", None, 100).await.unwrap(),
            JobOutcome::Failed
        );
        let r = s.get("AU").await.unwrap().unwrap();
        assert_eq!(
            (r.status, r.expires_at),
            (Status::Failed, 100 + crate::FAILED_TTL_SECS)
        );
        assert_eq!(
            serde_json::to_value(r.to_info()).unwrap()["status"],
            "failed"
        );
    }

    #[tokio::test]
    async fn daily_slot_is_taken_once_per_job_not_per_retry() {
        let s = Arc::new(MemoryPaymentStore::default());
        let j = enqueue(&s, "AU", 100).await;
        // Crashed run: claimed (slot taken), never finished. SQS redelivers after the lock expired.
        assert_eq!(
            s.start_job("AU", &j, 101, 101 + LOCK_SECS).await.unwrap(),
            Start::First
        );
        assert!(s.take_daily_slot(&day_of(101), 1, 101).await.unwrap());
        let retry = 101 + LOCK_SECS + 1;
        let w = Worker::new(s.clone(), Arc::new(StubResearcher), 1);
        assert_eq!(
            w.process("AU", Some(&j), retry).await.unwrap(),
            JobOutcome::Ready,
            "cap of 1 is already used by this very job, the retry must not need a second slot"
        );
    }

    fn dim(lines: &[serde_json::Value], metric: &str, d: &str) -> Vec<String> {
        adventure_sketch_metrics::find(lines, metric)
            .iter()
            .map(|(_, l)| l[d].as_str().unwrap_or("").to_string())
            .collect()
    }

    #[tokio::test]
    async fn worker_emits_outcome_failure_code_and_duration() {
        let s = Arc::new(MemoryPaymentStore::default());
        adventure_sketch_metrics::capture_start();
        let w = Worker::new(s.clone(), Arc::new(Failing), 1);
        w.process("AU", None, 100).await.unwrap();
        w.process("AU", None, 101).await.unwrap(); // locked/failed row: skipped_cached
        let w2 = Worker::new(s.clone(), Arc::new(StubResearcher), 0);
        w2.process("JP", None, 102).await.unwrap(); // cap 0: daily cap hit
        let l = adventure_sketch_metrics::capture_take();
        assert_eq!(
            dim(&l, "ResearchJobs", "Outcome"),
            ["failed", "skipped_cached", "failed"]
        );
        assert_eq!(dim(&l, "ResearchFailures", "Code"), ["other", "daily_cap"]);
        assert_eq!(
            adventure_sketch_metrics::find(&l, "ResearchDurationMs").len(),
            1
        );
        assert_eq!(
            adventure_sketch_metrics::find(&l, "ResearchStarted").len(),
            2
        );
        assert_eq!(adventure_sketch_metrics::find(&l, "DailyCapHit").len(), 1);
    }

    #[tokio::test]
    async fn daily_cap_fails_the_job_without_researching() {
        let s = Arc::new(MemoryPaymentStore::default());
        let w = Worker::new(s.clone(), Arc::new(StubResearcher), 1);
        assert_eq!(w.process("AU", None, 100).await.unwrap(), JobOutcome::Ready);
        assert_eq!(
            w.process("JP", None, 101).await.unwrap(),
            JobOutcome::Failed
        );
        assert_eq!(s.get("JP").await.unwrap().unwrap().status, Status::Failed);
        assert_eq!(
            w.process("FR", None, 100 + 86_400).await.unwrap(),
            JobOutcome::Ready,
            "next day, new budget"
        );
    }

    #[tokio::test]
    async fn worker_respects_someone_elses_live_lock_and_fresh_rows() {
        let s = Arc::new(MemoryPaymentStore::default());
        let j = enqueue(&s, "AU", 100).await;
        let w = Worker::new(s.clone(), Arc::new(StubResearcher), 10);
        // A message without an id (manual enqueue) must not break the API's live lock.
        assert_eq!(
            w.process("AU", None, 105).await.unwrap(),
            JobOutcome::Skipped
        );
        // A message with a wrong id is a stranger too.
        assert_eq!(
            w.process("AU", Some("other"), 105).await.unwrap(),
            JobOutcome::Skipped
        );
        assert_eq!(
            w.process("AU", Some(&j), 105).await.unwrap(),
            JobOutcome::Ready
        );
        // A fresh failed row is not retried by a stray message.
        s.insert(PaymentRecord {
            country: "JP".into(),
            status: Status::Failed,
            data: None,
            researched_at: Some(200),
            expires_at: 200 + crate::FAILED_TTL_SECS,
            lock_until: None,
            job_id: None,
        });
        assert_eq!(
            w.process("JP", None, 210).await.unwrap(),
            JobOutcome::Skipped
        );
    }

    #[tokio::test]
    async fn invalid_country_in_message_is_skipped() {
        let w = Worker::new(
            Arc::new(MemoryPaymentStore::default()),
            Arc::new(StubResearcher),
            10,
        );
        assert_eq!(
            w.process("<script>", None, 1).await.unwrap(),
            JobOutcome::Skipped
        );
    }
}
