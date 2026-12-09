//! Daily Lambda (EventBridge). Env: TABLE_NAME, FX_BASE_URL (default open.er-api.com/v6).
use lambda_runtime::{service_fn, Error, LambdaEvent};
use serde_json::{json, Value};
use std::sync::Arc;
use adventure_sketch_fx::{
    ddb::DynamoFxStore, service::now_secs, source::ErApiSource, FxService, RefreshOutcome,
    DEFAULT_BASE_URL,
};

#[tokio::main]
async fn main() -> Result<(), Error> {
    tracing_subscriber::fmt()
        .json()
        .with_ansi(false)
        .without_time()
        .init();
    let table = std::env::var("TABLE_NAME")?;
    let base = std::env::var("FX_BASE_URL").unwrap_or_else(|_| DEFAULT_BASE_URL.into());
    let conf = aws_config::load_defaults(aws_config::BehaviorVersion::latest()).await;
    let svc = Arc::new(FxService::new(
        Arc::new(DynamoFxStore::new(
            aws_sdk_dynamodb::Client::new(&conf),
            table,
        )),
        Arc::new(ErApiSource::new(&base)?),
    ));
    lambda_runtime::run(service_fn(move |_: LambdaEvent<Value>| {
        let svc = svc.clone();
        async move {
            let out = svc
                .refresh(now_secs())
                .await
                .map_err(|e| Error::from(e.to_string()))?;
            tracing::info!(?out, "fx refresh");
            Ok::<_, Error>(match out {
                RefreshOutcome::Updated(a) => json!({"updated": a}),
                RefreshOutcome::Skipped => json!({"skipped": true}),
            })
        }
    }))
    .await
}
