//! Lambda entrypoint (`api`). Auth comes only from API Gateway JWT claims.
//! Env: TABLE_NAME (required), QUEUE_URL (research queue; unset = research is not started), FX_BASE_URL, STAGE, WEB_BASE_URL.
use axum::middleware;
use std::sync::Arc;
use triplan_lambda::{auth::claims_layer, router, wiring::lambda_app};

#[tokio::main]
async fn main() -> Result<(), lambda_http::Error> {
    let table = std::env::var("TABLE_NAME").map_err(|_| "TABLE_NAME is required")?;
    let app = Arc::new(lambda_app(&table).await?);
    lambda_http::run(router(app).layer(middleware::from_fn(claims_layer))).await
}
