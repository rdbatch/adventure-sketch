//! In-process replacement for SQS + the research Lambda, for the local server.
//!
//! ```ignore
//! let requester = adventure_sketch_research::local::start_from_env(store /* Arc<dyn PaymentStore> */).await;
//! requester.request("AU", now_secs(), false).await?;
//! ```
use crate::service::{ResearchRequester, Worker};
use crate::store::PaymentStore;
use crate::wiring::{build_researcher, daily_cap_from_env, mode_from_env, Mode};
use crate::{now_secs, JobQueue, ResearchError, Researcher};
use std::sync::Arc;
use tokio::sync::mpsc;

pub struct LocalQueue(mpsc::UnboundedSender<(String, String)>);

#[async_trait::async_trait]
impl JobQueue for LocalQueue {
    async fn send(&self, country: &str, job_id: &str) -> Result<(), ResearchError> {
        self.0
            .send((country.to_string(), job_id.to_string()))
            .map_err(|_| ResearchError::Store("local worker stopped".into()))
    }
}

/// Spawn the worker task (needs a running tokio runtime) and return the API-side requester.
/// Jobs run one at a time, like SQS batch size 1.
pub fn start(
    store: Arc<dyn PaymentStore>,
    researcher: Arc<dyn Researcher>,
    daily_cap: u32,
) -> ResearchRequester {
    let (tx, mut rx) = mpsc::unbounded_channel::<(String, String)>();
    let worker = Worker::new(store.clone(), researcher, daily_cap);
    tokio::spawn(async move {
        while let Some((country, job_id)) = rx.recv().await {
            if let Err(e) = worker.process(&country, Some(&job_id), now_secs()).await {
                tracing::error!(%country, error = %e, "local research job failed");
            }
        }
    });
    ResearchRequester::new(store, Arc::new(LocalQueue(tx)))
}

/// `RESEARCH_MODE=stub` (default) or `bedrock` (uses real AWS credentials, `BEDROCK_MODEL_ID`, `AGENTCORE_GATEWAY_URL`).
pub async fn start_from_env(store: Arc<dyn PaymentStore>) -> ResearchRequester {
    let mode = mode_from_env(Mode::Stub);
    let conf = if mode == Mode::Bedrock {
        aws_config::load_defaults(aws_config::BehaviorVersion::latest()).await
    } else {
        aws_config::SdkConfig::builder().build()
    };
    start(
        store,
        build_researcher(mode, &conf).await,
        daily_cap_from_env(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::{RequestOutcome, StubResearcher};
    use crate::store::MemoryPaymentStore;
    use crate::Status;

    #[tokio::test]
    async fn local_queue_runs_stub_job_to_ready() {
        let store = Arc::new(MemoryPaymentStore::default());
        let req = start(store.clone(), Arc::new(StubResearcher), 10);
        assert_eq!(
            req.request("AU", now_secs(), false).await.unwrap(),
            RequestOutcome::Queued
        );
        for _ in 0..50 {
            if store
                .get("AU")
                .await
                .unwrap()
                .is_some_and(|r| r.status == Status::Ready)
            {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("job did not finish");
    }
}
