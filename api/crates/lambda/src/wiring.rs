//! Builds the `App` from environment variables, shared by the Lambda and local binaries.
//!
//! Adapters connect the domain ports (`FxProvider`, `ResearchQueue`, `PaymentInfoStore`) to the `adventure-sketch-fx`
//! and `adventure-sketch-research` crates. `build_app` is the offline variant (stubs only), used by the contract test.
use crate::dynamo::DynamoStore;
use adventure_sketch_domain::extract::{to_json_schema, FormSchema, ImageType};
use adventure_sketch_domain::models::{FxRate, PaymentInfo};
use adventure_sketch_domain::ports::*;
use adventure_sketch_domain::store::{Cond, Row, Store, StoreError};
use adventure_sketch_domain::App;
use adventure_sketch_fx::{
    ddb::DynamoFxStore, memory::MemoryFxStore, source::ErApiSource, FxService,
};
use adventure_sketch_metrics::{Emf, Unit};
use adventure_sketch_research::briefing::{
    start_local, BriefingRequester, BriefingWorker, DirObjects, DynamoStatus, HolidayApi,
    MemoryStatus, ObjectStore, S3Objects, SqsMessages, StatusStore,
};
use adventure_sketch_research::extract::{BedrockExtractor, TextractReader, OCR_COST_MICROS};
use adventure_sketch_research::service::{RefreshGate, RequestOutcome, ResearchRequester};
use adventure_sketch_research::store::{DynamoPaymentStore, MemoryPaymentStore, PaymentStore};
use adventure_sketch_research::{now_secs, wiring::SqsQueue, ResearchError};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use std::sync::Arc;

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
    let pool: Arc<dyn adventure_sketch_domain::pool::ResearchPool> = if stub_research {
        Arc::new(adventure_sketch_domain::pool::StubPool::new())
    } else {
        Arc::new(adventure_sketch_domain::pool::NoopPool)
    };
    App {
        store,
        fx,
        research,
        payments,
        pool,
        clock: Arc::new(SystemClock),
        extractor: Arc::new(StubExtractor),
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

const REFRESH_EVERY_SECS: i64 = 24 * 3600;

/// The refresh marker `RESEARCHREFRESH#<CC>/LAST` (`at` = epoch seconds), written with one conditional put.
struct RefreshMarker(Arc<dyn Store>);

#[async_trait]
impl RefreshGate for RefreshMarker {
    async fn allow(&self, country: &str, now: i64) -> Result<bool, ResearchError> {
        let mut row = Row::new();
        for (k, v) in [
            ("PK", format!("RESEARCHREFRESH#{country}").into()),
            ("SK", "LAST".into()),
            ("at", now.into()),
            ("ttl", (now + 2 * REFRESH_EVERY_SECS).into()),
        ] {
            row.insert(k.to_string(), v);
        }
        match self
            .0
            .put(row, Cond::AtBefore(now - REFRESH_EVERY_SECS + 1))
            .await
        {
            Ok(()) => Ok(true),
            Err(StoreError::ConditionFailed) => Ok(false),
            Err(e) => Err(ResearchError::Store(e.to_string())),
        }
    }
}

#[async_trait]
impl ResearchQueue for ResearchAdapter {
    /// `force` (a refresh) is limited to one per country per 24 h, globally. Order: cheap read of the marker, the
    /// research lock, then an atomic conditional put of the marker. A request that finds the country locked or
    /// fresh never touches the marker, and two racing refreshes cannot both pass (lock first, marker second).
    async fn enqueue(&self, country: &str, force: bool) -> Result<EnqueueOutcome, String> {
        let now = now_secs();
        let marker = RefreshMarker(self.store.clone());
        if force {
            let last = self
                .store
                .get(&format!("RESEARCHREFRESH#{country}"), "LAST")
                .await
                .map_err(|e| e.to_string())?;
            if last
                .and_then(|r| r.get("at").and_then(|a| a.as_i64()))
                .is_some_and(|at| now - at < REFRESH_EVERY_SECS)
            {
                return Ok(EnqueueOutcome::RateLimited);
            }
        }
        let gate: Option<&dyn RefreshGate> = if force { Some(&marker) } else { None };
        let out = self
            .requester
            .request_gated(country, now, force, gate)
            .await;
        let label = match &out {
            Ok(RequestOutcome::Queued) => "queued",
            Ok(RequestOutcome::NotNeeded) => "already_fresh",
            Ok(RequestOutcome::RateLimited) => "rate_limited",
            Err(_) => "error",
        };
        Emf::new()
            .dim("Outcome", label)
            .group(&[&["Outcome"]])
            .metric("ResearchRequests", 1.0, Unit::Count)
            .emit();
        match out.map_err(|e| e.to_string())? {
            RequestOutcome::Queued => Ok(EnqueueOutcome::Queued),
            RequestOutcome::NotNeeded => Ok(EnqueueOutcome::AlreadyFresh),
            RequestOutcome::RateLimited => Ok(EnqueueOutcome::RateLimited),
        }
    }
}

/// `PaymentInfoStore` over the research crate's `PaymentStore`. A stale row reads as no row.
pub struct PaymentAdapter(pub Arc<dyn PaymentStore>);

#[async_trait]
impl PaymentInfoStore for PaymentAdapter {
    async fn get(&self, country: &str, now: DateTime<Utc>) -> Option<PaymentInfo> {
        let rec = self.0.get(country).await;
        let (res, rec) = match rec {
            Ok(Some(r)) if r.is_fresh(now.timestamp()) => ("hit", Some(r)),
            Ok(Some(_)) => ("stale", None),
            Ok(None) => ("miss", None),
            Err(_) => ("error", None),
        };
        Emf::new()
            .dim("Result", res)
            .group(&[&["Result"]])
            .metric("ResearchCacheReads", 1.0, Unit::Count)
            .emit();
        let rec = rec?;
        serde_json::from_value(serde_json::to_value(rec.to_info()).ok()?).ok()
    }
}

/// `ImageExtractor` over Textract (the printed text, read first) and Bedrock Converse (the fields, with that text).
/// Emits `ExtractionRequests` by outcome. Neither the image, the text nor the model output is logged; a failure
/// is reported by its category only.
pub struct ExtractAdapter(pub BedrockExtractor, pub TextractReader);

#[async_trait]
impl ImageExtractor for ExtractAdapter {
    fn max_cost_micros(&self) -> u64 {
        self.0.max_cost_micros() + OCR_COST_MICROS
    }

    async fn extract(
        &self,
        schema: &FormSchema,
        image: &[u8],
        media_type: ImageType,
    ) -> Result<Extracted, ExtractFailed> {
        let metric = |outcome: &str| {
            Emf::new()
                .dim("Outcome", outcome)
                .group(&[&["Outcome"]])
                .metric("ExtractionRequests", 1.0, Unit::Count)
                .emit();
        };
        // Without the printed text nothing could be checked, so the model is not called.
        let seen = match self.1.read(image).await {
            Ok(t) => t,
            Err((e, cost_micros)) => {
                metric("ocr_error");
                return Err(ExtractFailed {
                    code: e.code().to_string(),
                    cost_micros,
                });
            }
        };
        let model = self
            .0
            .extract(
                schema.description,
                &to_json_schema(schema),
                image,
                media_type.media_type(),
                &seen,
            )
            .await;
        metric(if model.is_ok() { "ok" } else { "model_error" });
        // Both are billed separately: the cost of the whole is the sum, unknown when the model's is unknown.
        match model {
            Ok((value, cost)) => Ok(Extracted {
                value,
                seen,
                cost_micros: cost + OCR_COST_MICROS,
            }),
            Err((e, cost)) => Err(ExtractFailed {
                code: e.code().to_string(),
                cost_micros: cost.map(|c| c + OCR_COST_MICROS),
            }),
        }
    }
}

fn price_env(name: &str, default: f64) -> f64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v >= 0.0)
        .unwrap_or(default)
}

/// Model from `EXTRACT_MODEL_ID` (a vision-capable inference profile), default `us.amazon.nova-2-lite-v1:0`.
/// `EXTRACT_INPUT_USD_PER_MTOK` and `EXTRACT_OUTPUT_USD_PER_MTOK` are that model's prices; they drive the daily spend cap.
fn bedrock_extractor(conf: &aws_config::SdkConfig) -> ExtractAdapter {
    let model = std::env::var("EXTRACT_MODEL_ID")
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| adventure_sketch_research::extract::DEFAULT_MODEL_ID.to_string());
    // OCR runs before the model call and both fit in the 29 s API timeout.
    let textract = aws_sdk_textract::Client::from_conf(
        aws_sdk_textract::config::Builder::from(conf)
            .timeout_config(
                aws_config::timeout::TimeoutConfig::builder()
                    .operation_timeout(std::time::Duration::from_secs(6))
                    .build(),
            )
            .build(),
    );
    let bedrock = BedrockExtractor::new(
        // The API function times out at 29 s: stop waiting (and retrying throttled calls) before that, so the
        // caller gets the clean 503 and the daily slot is refunded.
        aws_sdk_bedrockruntime::Client::from_conf(
            aws_sdk_bedrockruntime::config::Builder::from(conf)
                .timeout_config(
                    aws_config::timeout::TimeoutConfig::builder()
                        .operation_timeout(std::time::Duration::from_secs(20))
                        .build(),
                )
                .build(),
        ),
        model,
        price_env(
            "EXTRACT_INPUT_USD_PER_MTOK",
            adventure_sketch_research::extract::DEFAULT_INPUT_USD_PER_MTOK,
        ),
        price_env(
            "EXTRACT_OUTPUT_USD_PER_MTOK",
            adventure_sketch_research::extract::DEFAULT_OUTPUT_USD_PER_MTOK,
        ),
    );
    ExtractAdapter(bedrock, TextractReader::new(textract))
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

fn noop_pool() -> Arc<dyn adventure_sketch_domain::pool::ResearchPool> {
    Arc::new(adventure_sketch_domain::pool::NoopPool)
}

/// The Lambda app: DynamoDB, live FX, research through SQS (`QUEUE_URL`; without it research is not started).
/// The briefing pool needs `QUEUE_URL` and `RESEARCH_BUCKET` (read only: the API never writes the bucket).
pub async fn lambda_app(table: &str) -> Result<App, String> {
    let conf = aws_config::load_defaults(aws_config::BehaviorVersion::latest()).await;
    let ddb = aws_sdk_dynamodb::Client::new(&conf);
    let store: Arc<dyn Store> = Arc::new(DynamoStore::new(ddb.clone(), table));
    let pay: Arc<dyn PaymentStore> = Arc::new(DynamoPaymentStore::new(ddb.clone(), table));
    let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let pool = match (env("QUEUE_URL"), env("RESEARCH_BUCKET")) {
        (Some(url), Some(bucket)) => {
            let status: Arc<dyn StatusStore> = Arc::new(DynamoStatus::new(ddb.clone(), table));
            Arc::new(crate::pool::PoolAdapter {
                status: status.clone(),
                objects: Arc::new(S3Objects::from_conf(&conf, bucket)),
                requester: BriefingRequester {
                    status,
                    queue: Arc::new(SqsMessages {
                        client: aws_sdk_sqs::Client::new(&conf),
                        url,
                    }),
                    daily_search_cap: adventure_sketch_research::wiring::daily_search_cap_from_env(
                    ),
                },
            }) as Arc<dyn adventure_sketch_domain::pool::ResearchPool>
        }
        _ => noop_pool(),
    };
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
        pool,
        clock: Arc::new(SystemClock),
        extractor: Arc::new(bedrock_extractor(&conf)),
        web_base_url: web_base_url(),
        store,
    })
}

/// Local briefing pool with real Bedrock and AgentCore: status rows in DynamoDB Local (or memory), files in
/// `RESEARCH_DIR` (default `.research`, the stand-in for the bucket), jobs on an in-process queue.
async fn local_pool(
    ddb: &Option<(aws_sdk_dynamodb::Client, String)>,
) -> Arc<dyn adventure_sketch_domain::pool::ResearchPool> {
    let conf = aws_config::load_defaults(aws_config::BehaviorVersion::latest()).await;
    let status: Arc<dyn StatusStore> = match ddb {
        Some((c, t)) => Arc::new(DynamoStatus::new(c.clone(), t)),
        None => Arc::new(MemoryStatus::default()),
    };
    let dir = std::env::var("RESEARCH_DIR").unwrap_or_else(|_| ".research".into());
    let objects: Arc<dyn ObjectStore> = Arc::new(DirObjects(dir.into()));
    let worker = Arc::new(BriefingWorker {
        status: status.clone(),
        objects: objects.clone(),
        ai: adventure_sketch_research::wiring::build_sections(&conf),
        holidays: Arc::new(HolidayApi::new()),
    });
    Arc::new(crate::pool::PoolAdapter {
        status: status.clone(),
        objects,
        requester: BriefingRequester {
            status,
            queue: Arc::new(start_local(worker)),
            daily_search_cap: adventure_sketch_research::wiring::daily_search_cap_from_env(),
        },
    })
}

/// The local app. `ddb` = DynamoDB Local client and table, or `None` for in-memory state.
/// `RESEARCH_MODE=stub` (default) or `bedrock`; `FX_MODE=live` fetches rates, anything else uses fixed stub rates.
pub async fn local_app(
    store: Arc<dyn Store>,
    ddb: Option<(aws_sdk_dynamodb::Client, String)>,
) -> Result<App, String> {
    let bedrock = std::env::var("RESEARCH_MODE").is_ok_and(|m| m == "bedrock");
    let pool: Arc<dyn adventure_sketch_domain::pool::ResearchPool> = if bedrock {
        local_pool(&ddb).await
    } else {
        Arc::new(adventure_sketch_domain::pool::StubPool::new())
    };
    let extractor: Arc<dyn ImageExtractor> = if bedrock {
        let conf = aws_config::load_defaults(aws_config::BehaviorVersion::latest()).await;
        Arc::new(bedrock_extractor(&conf))
    } else {
        Arc::new(StubExtractor)
    };
    let pay: Arc<dyn PaymentStore> = match &ddb {
        Some((c, t)) => Arc::new(DynamoPaymentStore::new(c.clone(), t)),
        None => Arc::new(MemoryPaymentStore::default()),
    };
    let requester = adventure_sketch_research::local::start_from_env(pay.clone()).await;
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
        pool,
        clock: Arc::new(SystemClock),
        extractor,
        web_base_url: web_base_url(),
        store,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use adventure_sketch_domain::store::MemStore;
    use adventure_sketch_research::{service::StubResearcher, store::MemoryPaymentStore};

    #[tokio::test]
    async fn research_adapter_queues_once_and_limits_refresh() {
        let pay = Arc::new(MemoryPaymentStore::default());
        let requester =
            adventure_sketch_research::local::start(pay.clone(), Arc::new(StubResearcher), 10);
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
        let p = PaymentAdapter(pay.clone());
        wait_ready(&p).await;
        // a refresh that finds a fresh row is allowed once, then limited for 24 h
        assert_eq!(a.enqueue("JP", true).await.unwrap(), EnqueueOutcome::Queued);
        assert_eq!(
            a.enqueue("JP", true).await.unwrap(),
            EnqueueOutcome::RateLimited
        );
        wait_ready(&p).await;
    }

    async fn wait_ready(p: &PaymentAdapter) {
        for _ in 0..100 {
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

    #[tokio::test]
    async fn locked_refresh_does_not_burn_the_daily_marker() {
        let pay = Arc::new(MemoryPaymentStore::default());
        // A queue that never runs the job keeps the country locked.
        let requester = ResearchRequester::new(pay.clone(), Arc::new(NullQueue));
        let store = Arc::new(MemStore::new());
        let a = ResearchAdapter {
            requester,
            store: store.clone(),
        };
        assert_eq!(
            a.enqueue("JP", false).await.unwrap(),
            EnqueueOutcome::Queued
        );
        // locked by the first job: the refresh finds no free lock and leaves the marker alone
        assert_eq!(
            a.enqueue("JP", true).await.unwrap(),
            EnqueueOutcome::AlreadyFresh
        );
        assert!(store
            .get("RESEARCHREFRESH#JP", "LAST")
            .await
            .unwrap()
            .is_none());
    }

    struct NullQueue;
    #[async_trait]
    impl adventure_sketch_research::JobQueue for NullQueue {
        async fn send(&self, _: &str, _: &str) -> Result<(), ResearchError> {
            Ok(())
        }
    }

    struct DenyAll;
    #[async_trait]
    impl RefreshGate for DenyAll {
        async fn allow(&self, _: &str, _: i64) -> Result<bool, ResearchError> {
            Ok(false)
        }
    }

    #[tokio::test]
    async fn marker_put_is_atomic_and_denial_restores_the_row() {
        let store = Arc::new(MemStore::new());
        let g = RefreshMarker(store.clone());
        assert!(g.allow("JP", 1_000_000).await.unwrap());
        assert!(
            !g.allow("JP", 1_000_100).await.unwrap(),
            "second put loses the condition"
        );
        assert!(g.allow("JP", 1_000_000 + REFRESH_EVERY_SECS).await.unwrap());
        // denial after the lock: the ready row comes back
        let pay = Arc::new(MemoryPaymentStore::default());
        let rec = adventure_sketch_research::PaymentRecord {
            country: "JP".into(),
            status: adventure_sketch_research::Status::Ready,
            data: None,
            researched_at: Some(5),
            expires_at: i64::MAX / 2,
            lock_until: None,
            job_id: None,
        };
        pay.insert(rec.clone());
        let requester = ResearchRequester::new(pay.clone(), Arc::new(NullQueue));
        let out = requester
            .request_gated("JP", 100, true, Some(&DenyAll))
            .await
            .unwrap();
        assert_eq!(out, RequestOutcome::RateLimited);
        assert_eq!(pay.get("JP").await.unwrap(), Some(rec));
    }
}
