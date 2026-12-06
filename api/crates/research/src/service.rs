//! API side ([`ResearchRequester`]: take the lock, enqueue) and consumer side ([`Worker`]).
use crate::store::{day_of, PaymentStore};
use crate::{
    valid_country_code, Acceptance, CardAcceptance, JobQueue, PaymentData, ResearchError,
    Researcher, Source, Status, LOCK_SECS,
};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestOutcome {
    /// Lock taken and a message sent.
    Queued,
    /// A fresh ready/failed row exists, or another job holds the lock. Nothing sent.
    NotNeeded,
}

/// What the API calls on trip create, stop country change and `refresh`.
/// Callers check the country table and the trip/stop match first (that data is in the domain crate).
#[derive(Clone)]
pub struct ResearchRequester {
    store: Arc<dyn PaymentStore>,
    queue: Arc<dyn JobQueue>,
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
        if !valid_country_code(country) {
            return Err(ResearchError::Invalid(format!(
                "bad country code {country:?}"
            )));
        }
        if !self
            .store
            .try_lock(country, now, now + LOCK_SECS, force)
            .await?
        {
            return Ok(RequestOutcome::NotNeeded);
        }
        if let Err(e) = self.queue.send(country).await {
            // Do not leave the country locked for 15 minutes behind a message that was never sent.
            let _ = self.store.put_failed(country, now).await;
            return Err(e);
        }
        Ok(RequestOutcome::Queued)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobOutcome {
    Ready,
    Failed,
    /// Duplicate message, or the country is fresh/locked by someone else.
    Skipped,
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
    pub async fn process(&self, country: &str, now: i64) -> Result<JobOutcome, ResearchError> {
        if !valid_country_code(country) {
            return Ok(JobOutcome::Skipped);
        }
        let row = self.store.get(country).await?;
        match row {
            Some(r) if r.status == Status::Ready && r.is_fresh(now) => {
                return Ok(JobOutcome::Skipped)
            }
            // The API already took the lock for this job: go on.
            Some(r) if r.status == Status::Pending && r.lock_until.is_some_and(|l| l > now) => {}
            // Message without a lock (retry after expiry, manual enqueue): take it ourselves.
            _ => {
                if !self
                    .store
                    .try_lock(country, now, now + LOCK_SECS, false)
                    .await?
                {
                    return Ok(JobOutcome::Skipped);
                }
            }
        }
        if !self
            .store
            .take_daily_slot(&day_of(now), self.daily_cap, now)
            .await?
        {
            tracing::warn!(country, "daily research cap reached");
            self.store.put_failed(country, now).await?;
            return Ok(JobOutcome::Failed);
        }
        match self.researcher.research(country).await {
            Ok(data) => {
                self.store.put_ready(country, &data, now).await?;
                Ok(JobOutcome::Ready)
            }
            Err(e) => {
                tracing::warn!(country, error = %e, "research failed");
                self.store.put_failed(country, now).await?;
                Ok(JobOutcome::Failed)
            }
        }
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
    use std::sync::Mutex;

    #[derive(Default)]
    pub struct VecQueue(pub Mutex<Vec<String>>, pub bool);
    #[async_trait::async_trait]
    impl JobQueue for VecQueue {
        async fn send(&self, c: &str) -> Result<(), ResearchError> {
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
        assert_eq!(s.get("AU").await.unwrap().unwrap().status, Status::Pending);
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
    async fn worker_stores_ready_with_year_expiry() {
        let s = Arc::new(MemoryPaymentStore::default());
        ResearchRequester::new(s.clone(), Arc::new(VecQueue::default()))
            .request("AU", 100, false)
            .await
            .unwrap();
        let w = Worker::new(s.clone(), Arc::new(StubResearcher), 10);
        assert_eq!(w.process("AU", 110).await.unwrap(), JobOutcome::Ready);
        let r = s.get("AU").await.unwrap().unwrap();
        assert_eq!(
            (r.status, r.researched_at, r.expires_at),
            (Status::Ready, Some(110), 110 + crate::READY_TTL_SECS)
        );
        assert_eq!(
            w.process("AU", 120).await.unwrap(),
            JobOutcome::Skipped,
            "duplicate message"
        );
        let info = serde_json::to_value(r.to_info()).unwrap();
        assert_eq!(info["status"], "ready");
        assert!(info["cardAcceptance"]["visa"] == "widespread" && info["researchedAt"].is_string());
    }

    #[tokio::test]
    async fn failed_research_is_stored_with_short_expiry() {
        let s = Arc::new(MemoryPaymentStore::default());
        let w = Worker::new(s.clone(), Arc::new(Failing), 10);
        assert_eq!(w.process("AU", 100).await.unwrap(), JobOutcome::Failed);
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
    async fn daily_cap_fails_the_job_without_researching() {
        let s = Arc::new(MemoryPaymentStore::default());
        let w = Worker::new(s.clone(), Arc::new(StubResearcher), 1);
        assert_eq!(w.process("AU", 100).await.unwrap(), JobOutcome::Ready);
        assert_eq!(w.process("JP", 101).await.unwrap(), JobOutcome::Failed);
        assert_eq!(s.get("JP").await.unwrap().unwrap().status, Status::Failed);
        assert_eq!(
            w.process("FR", 100 + 86_400).await.unwrap(),
            JobOutcome::Ready,
            "next day, new budget"
        );
    }

    #[tokio::test]
    async fn worker_respects_someone_elses_live_lock() {
        let s = Arc::new(MemoryPaymentStore::default());
        s.try_lock("AU", 100, 100 + LOCK_SECS, false).await.unwrap();
        // Worker sees a pending row with a live lock: that is the API's lock for this very job, so it runs.
        let w = Worker::new(s.clone(), Arc::new(StubResearcher), 10);
        assert_eq!(w.process("AU", 105).await.unwrap(), JobOutcome::Ready);
        // A fresh failed row is not retried by a stray message.
        s.put_failed("JP", 200).await.unwrap();
        assert_eq!(w.process("JP", 210).await.unwrap(), JobOutcome::Skipped);
    }

    #[tokio::test]
    async fn invalid_country_in_message_is_skipped() {
        let w = Worker::new(
            Arc::new(MemoryPaymentStore::default()),
            Arc::new(StubResearcher),
            10,
        );
        assert_eq!(w.process("<script>", 1).await.unwrap(), JobOutcome::Skipped);
    }
}
