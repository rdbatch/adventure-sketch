//! Builds the `App` from environment variables, shared by the Lambda and local binaries.
//!
//! Adapters connect the domain ports (`FxProvider`, `ResearchQueue`, `PaymentInfoStore`) to the `triplan-fx`
//! and `triplan-research` crates. `build_app` is the offline variant (stubs only), used by the contract test.
use crate::dynamo::DynamoStore;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use std::sync::Arc;
use triplan_domain::models::{FxRate, PaymentInfo};
use triplan_domain::ports::*;
use triplan_domain::store::{Cond, Row, Store};
use triplan_domain::App;
use triplan_fx::{ddb::DynamoFxStore, memory::MemoryFxStore, source::ErApiSource, FxService};
use triplan_research::service::{RequestOutcome, ResearchRequester};
use triplan_research::store::{DynamoPaymentStore, MemoryPaymentStore, PaymentStore};
use triplan_research::{now_secs, wiring::SqsQueue};

fn web_base_url() -> Option<String> {
    std::env::var("WEB_BASE_URL").ok().filter(|v| !v.is_empty())
}

/// Env: `RESEARCH_MODE` = `stub` (canned data, no queue) or anything else (read real cache rows, no enqueue),
/// `FX_MODE` = `stub` or `store` (default: stub when RESEARCH_MODE=stub, else store), `WEB_BASE_URL`.
/// Offline: no SQS, no HTTP, no research crate. Used by tests.
pub fn build_app(store: Arc<dyn Store>) -> App {
    let stub_research = std::env::var("RESEARCH_MODE").is_ok_and(|m| m == "stub");
    let fx_stub = std::env::var("FX_MODE")
        .map(|m| m == "stub")
        .unwrap_or(stub_research);
    let fx: Arc<dyn FxProvider> = if fx_stub {
        Arc::new(StubFx::new())
    } else {
        Arc::new(StoreFx(store.clone()))
    };
    let (research, payments): (Arc<dyn ResearchQueue>, Arc<dyn PaymentInfoStore>) = if stub_research
    {
        let r = Arc::new(StubResearch::new());
        (r.clone(), r)
    } else {
        (
            Arc::new(NoopResearch),
            Arc::new(StorePaymentInfo(store.clone())),
        )
    };
    App {
        store,
        fx,
        research,
        payments,
        clock: Arc::new(SystemClock),
        web_base_url: web_base_url(),
    }
}

// ---- adapters ---------------------------------------------------------------------------------

/// `FxProvider` over `FxService` (one daily snapshot, cross-computed pairs, refresh when missing).
pub struct FxAdapter(pub FxService);

#[async_trait]
impl FxProvider for FxAdapter {
    async fn rate(&self, base: &str, quote: &str) -> Option<FxRate> {
        let r = self.0.rate(base, quote, now_secs()).await.ok()?;
        Some(FxRate {
            base: r.base,
            quote: r.quote,
            rate: r.rate,
            as_of: r.as_of,
            source: Some(r.source),
        })
    }
}

/// `ResearchQueue` over `ResearchRequester`. Adds the 1-per-24h rule for `force` (kept in a table row).
pub struct ResearchAdapter {
    pub requester: ResearchRequester,
    pub store: Arc<dyn Store>,
}

#[async_trait]
impl ResearchQueue for ResearchAdapter {
    async fn enqueue(&self, country: &str, force: bool) -> Result<EnqueueOutcome, String> {
        let now = now_secs();
        if force {
            let pk = format!("RESEARCHREFRESH#{country}");
            let last = self
                .store
                .get(&pk, "LAST")
                .await
                .map_err(|e| e.to_string())?;
            if last
                .and_then(|r| r.get("at").and_then(|a| a.as_i64()))
                .is_some_and(|at| now - at < 24 * 3600)
            {
                return Ok(EnqueueOutcome::RateLimited);
            }
            let mut row = Row::new();
            for (k, v) in [
                ("PK", pk.into()),
                ("SK", "LAST".into()),
                ("at", now.into()),
                ("ttl", (now + 2 * 24 * 3600).into()),
            ] {
                row.insert(k.to_string(), v);
            }
            self.store
                .put(row, Cond::None)
                .await
                .map_err(|e| e.to_string())?;
        }
        match self
            .requester
            .request(country, now, force)
            .await
            .map_err(|e| e.to_string())?
        {
            RequestOutcome::Queued => Ok(EnqueueOutcome::Queued),
            RequestOutcome::NotNeeded => Ok(EnqueueOutcome::AlreadyFresh),
        }
    }
}

/// `PaymentInfoStore` over the research crate's `PaymentStore`. A stale row reads as no row.
pub struct PaymentAdapter(pub Arc<dyn PaymentStore>);

#[async_trait]
impl PaymentInfoStore for PaymentAdapter {
    async fn get(&self, country: &str, now: DateTime<Utc>) -> Option<PaymentInfo> {
        let rec = self.0.get(country).await.ok()??;
        if !rec.is_fresh(now.timestamp()) {
            return None;
        }
        serde_json::from_value(serde_json::to_value(rec.to_info()).ok()?).ok()
    }
}

// ---- real wiring ------------------------------------------------------------------------------

fn fx_service(client: Option<(&aws_sdk_dynamodb::Client, &str)>) -> Result<FxService, String> {
    let base = std::env::var("FX_BASE_URL").unwrap_or_else(|_| "https://open.er-api.com/v6".into());
    let source = ErApiSource::new(&base).map_err(|e| e.to_string())?;
    Ok(match client {
        Some((c, table)) => FxService::new(
            Arc::new(DynamoFxStore::new(c.clone(), table)),
            Arc::new(source),
        ),
        None => FxService::new(Arc::new(MemoryFxStore::default()), Arc::new(source)),
    })
}

/// The Lambda app: DynamoDB, live FX, research through SQS (`QUEUE_URL`; without it research is not started).
pub async fn lambda_app(table: &str) -> Result<App, String> {
    let conf = aws_config::load_defaults(aws_config::BehaviorVersion::latest()).await;
    let ddb = aws_sdk_dynamodb::Client::new(&conf);
    let store: Arc<dyn Store> = Arc::new(DynamoStore::new(ddb.clone(), table));
    let pay: Arc<dyn PaymentStore> = Arc::new(DynamoPaymentStore::new(ddb.clone(), table));
    let research: Arc<dyn ResearchQueue> =
        match std::env::var("QUEUE_URL").ok().filter(|u| !u.is_empty()) {
            Some(url) => {
                let queue = Arc::new(SqsQueue::new(aws_sdk_sqs::Client::new(&conf), url));
                Arc::new(ResearchAdapter {
                    requester: ResearchRequester::new(pay.clone(), queue),
                    store: store.clone(),
                })
            }
            None => Arc::new(NoopResearch),
        };
    Ok(App {
        fx: Arc::new(FxAdapter(fx_service(Some((&ddb, table)))?)),
        research,
        payments: Arc::new(PaymentAdapter(pay)),
        clock: Arc::new(SystemClock),
        web_base_url: web_base_url(),
        store,
    })
}

/// The local app. `ddb` = DynamoDB Local client and table, or `None` for in-memory state.
/// `RESEARCH_MODE=stub` (default) or `bedrock`; `FX_MODE=live` fetches rates, anything else uses fixed stub rates.
pub async fn local_app(
    store: Arc<dyn Store>,
    ddb: Option<(aws_sdk_dynamodb::Client, String)>,
) -> Result<App, String> {
    let pay: Arc<dyn PaymentStore> = match &ddb {
        Some((c, t)) => Arc::new(DynamoPaymentStore::new(c.clone(), t)),
        None => Arc::new(MemoryPaymentStore::default()),
    };
    let requester = triplan_research::local::start_from_env(pay.clone()).await;
    let fx: Arc<dyn FxProvider> = if std::env::var("FX_MODE").is_ok_and(|m| m == "live") {
        Arc::new(FxAdapter(fx_service(
            ddb.as_ref().map(|(c, t)| (c, t.as_str())),
        )?))
    } else {
        Arc::new(StubFx::new())
    };
    Ok(App {
        fx,
        research: Arc::new(ResearchAdapter {
            requester,
            store: store.clone(),
        }),
        payments: Arc::new(PaymentAdapter(pay)),
        clock: Arc::new(SystemClock),
        web_base_url: web_base_url(),
        store,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use triplan_domain::store::MemStore;
    use triplan_research::{service::StubResearcher, store::MemoryPaymentStore};

    #[tokio::test]
    async fn research_adapter_queues_once_and_limits_refresh() {
        let pay = Arc::new(MemoryPaymentStore::default());
        let requester = triplan_research::local::start(pay.clone(), Arc::new(StubResearcher), 10);
        let a = ResearchAdapter {
            requester,
            store: Arc::new(MemStore::new()),
        };
        assert_eq!(
            a.enqueue("JP", false).await.unwrap(),
            EnqueueOutcome::Queued
        );
        assert_eq!(
            a.enqueue("JP", false).await.unwrap(),
            EnqueueOutcome::AlreadyFresh
        ); // pending row holds the lock
           // one forced refresh is allowed per day (queued, or blocked by a lock that is still held)
        assert!(matches!(
            a.enqueue("JP", true).await.unwrap(),
            EnqueueOutcome::Queued | EnqueueOutcome::AlreadyFresh
        ));
        assert_eq!(
            a.enqueue("JP", true).await.unwrap(),
            EnqueueOutcome::RateLimited
        );
        // the in-process worker finishes the job and the read path sees a ready row
        let p = PaymentAdapter(pay);
        for _ in 0..50 {
            if p.get("JP", Utc::now())
                .await
                .is_some_and(|i| i.status == "ready")
            {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("research job did not finish");
    }
}
