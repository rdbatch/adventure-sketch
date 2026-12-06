//! SQS-triggered Lambda. Batch size 1, message body `{"country":"AU"}`.
//! Env: TABLE_NAME, BEDROCK_MODEL_ID, AGENTCORE_GATEWAY_URL, DAILY_JOB_CAP (default 20), RESEARCH_MODE (default bedrock).
use aws_lambda_events::event::sqs::SqsEvent;
use lambda_runtime::{service_fn, Error, LambdaEvent};
use std::sync::Arc;
use triplan_research::now_secs;
use triplan_research::service::{JobOutcome, Worker};
use triplan_research::store::DynamoPaymentStore;
use triplan_research::wiring::{build_researcher, daily_cap_from_env, mode_from_env, Mode};

#[tokio::main]
async fn main() -> Result<(), Error> {
    tracing_subscriber::fmt()
        .json()
        .with_ansi(false)
        .without_time()
        .init();
    let table = std::env::var("TABLE_NAME")?;
    let conf = aws_config::load_defaults(aws_config::BehaviorVersion::latest()).await;
    let researcher = build_researcher(mode_from_env(Mode::Bedrock), &conf).await;
    let store = Arc::new(DynamoPaymentStore::new(
        aws_sdk_dynamodb::Client::new(&conf),
        table,
    ));
    let worker = Arc::new(Worker::new(store, researcher, daily_cap_from_env()));
    lambda_runtime::run(service_fn(move |ev: LambdaEvent<SqsEvent>| {
        let worker = worker.clone();
        async move {
            for rec in ev.payload.records {
                let body = rec.body.unwrap_or_default();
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
                // Err (store failure) makes SQS retry; research failures are stored as `failed` and return Ok.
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
