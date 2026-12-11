//! Scheduled Lambda (`research-retry`, EventBridge every 30 minutes): retries failed research sections whose
//! back-off has passed (see `retry.rs`). Env: TABLE_NAME, QUEUE_URL, DAILY_SEARCH_CAP (default 300; retries use
//! half of it so they never use up the day), RETRY_MAX_PER_RUN (default 5), STAGE (metrics namespace).
use adventure_sketch_lambda::retry::{emit, run, DEFAULT_MAX_PER_RUN};
use adventure_sketch_research::briefing::{BriefingRequester, DynamoStatus, SqsMessages};
use adventure_sketch_research::now_secs;
use adventure_sketch_research::wiring::daily_search_cap_from_env;
use lambda_runtime::{service_fn, Error, LambdaEvent};
use std::sync::Arc;

#[tokio::main]
async fn main() -> Result<(), Error> {
    let table = std::env::var("TABLE_NAME")?;
    let queue_url = std::env::var("QUEUE_URL")?;
    let max = std::env::var("RETRY_MAX_PER_RUN")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(DEFAULT_MAX_PER_RUN);
    let conf = aws_config::load_defaults(aws_config::BehaviorVersion::latest()).await;
    let status = Arc::new(DynamoStatus::new(
        aws_sdk_dynamodb::Client::new(&conf),
        table,
    ));
    let requester = Arc::new(BriefingRequester {
        status: status.clone(),
        queue: Arc::new(SqsMessages {
            client: aws_sdk_sqs::Client::new(&conf),
            url: queue_url,
        }),
        daily_search_cap: daily_search_cap_from_env() / 2,
    });
    lambda_runtime::run(service_fn(move |_: LambdaEvent<serde_json::Value>| {
        let (status, requester) = (status.clone(), requester.clone());
        async move {
            let rep = run(&*status, &requester, now_secs(), max)
                .await
                .map_err(Error::from)?;
            emit(&rep);
            println!(
                "{}",
                serde_json::json!({"msg": "research retry", "failed": rep.failed, "started": rep.started.len(),
                    "alreadyRunning": rep.already_running, "capped": rep.capped,
                    "oldestFailureDays": rep.oldest_failure_days,
                    "jobs": rep.started.iter().map(|(j, k)| format!("{j} {} {}", k.scope, k.home.as_deref().unwrap_or(""))).collect::<Vec<_>>()})
            );
            Ok::<_, Error>(())
        }
    }))
    .await
}
