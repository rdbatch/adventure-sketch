//! SQS-triggered Lambda. Batch size 1. Two message kinds on one queue:
//! payment research `{"country":"AU","jobId":...}` (old Money tab) and briefing jobs
//! `{"briefingJob":{job,scope,year?},"subject":...,"jobId":...}` (DESIGN 8a).
//! Env: TABLE_NAME, RESEARCH_BUCKET, BEDROCK_MODEL_ID, AGENTCORE_GATEWAY_URL, DAILY_JOB_CAP (default 20),
//! DAILY_SEARCH_CAP (default 300), RESEARCH_MODE (default bedrock).
use adventure_sketch_research::briefing::{
    BriefingWorker, DynamoStatus, HolidayApi, JobMessage, S3Objects,
};
use adventure_sketch_research::now_secs;
use adventure_sketch_research::service::{JobOutcome, Worker};
use adventure_sketch_research::store::DynamoPaymentStore;
use adventure_sketch_research::wiring::{
    build_researcher, build_sections, daily_cap_from_env, mode_from_env, Mode,
};
use aws_lambda_events::event::sqs::SqsEvent;
use lambda_runtime::{service_fn, Error, LambdaEvent};
use std::sync::Arc;

#[tokio::main]
async fn main() -> Result<(), Error> {
    tracing_subscriber::fmt()
        .json()
        .with_ansi(false)
        .without_time()
        .init();
    let table = std::env::var("TABLE_NAME")?;
    let bucket = std::env::var("RESEARCH_BUCKET")?;
    let conf = aws_config::load_defaults(aws_config::BehaviorVersion::latest()).await;
    let researcher = build_researcher(mode_from_env(Mode::Bedrock), &conf).await;
    let ddb = aws_sdk_dynamodb::Client::new(&conf);
    let store = Arc::new(DynamoPaymentStore::new(ddb.clone(), table.clone()));
    let worker = Arc::new(Worker::new(store, researcher, daily_cap_from_env()));
    let briefing = Arc::new(BriefingWorker {
        status: Arc::new(DynamoStatus::new(ddb, table)),
        objects: Arc::new(S3Objects {
            client: aws_sdk_s3::Client::new(&conf),
            bucket,
        }),
        ai: build_sections(&conf),
        holidays: Arc::new(HolidayApi::new()),
    });
    lambda_runtime::run(service_fn(move |ev: LambdaEvent<SqsEvent>| {
        let (worker, briefing) = (worker.clone(), briefing.clone());
        async move {
            for rec in ev.payload.records {
                let body = rec.body.unwrap_or_default();
                if let Ok(m) = serde_json::from_str::<JobMessage>(&body) {
                    // Err (store failure) makes SQS retry; research failures are stored as failed.
                    let out = briefing.process(&m, now_secs()).await.map_err(|e| Error::from(e.to_string()))?;
                    tracing::info!(job = %m.briefing_job.job, scope = %m.briefing_job.scope, ?out, "briefing job");
                    continue;
                }
                let msg = serde_json::from_str::<serde_json::Value>(&body).ok();
                let field = |k: &str| {
                    msg.as_ref()
                        .and_then(|v| v.get(k)?.as_str().map(str::to_string))
                };
                let (country, job_id) = (field("country"), field("jobId"));
                let Some(country) = country else {
                    tracing::error!("dropping malformed message");
                    continue;
                };
                let out: JobOutcome = worker
                    .process(&country, job_id.as_deref(), now_secs())
                    .await
                    .map_err(|e| Error::from(e.to_string()))?;
                tracing::info!(%country, ?out, "research job");
            }
            Ok::<_, Error>(())
        }
    }))
    .await
}
