//! Lambda entrypoint (`api`). Auth comes only from API Gateway JWT claims. Every request must also carry the origin
//! secret that CloudFront adds (see `origin`).
//! Env: TABLE_NAME (required), ORIGIN_VERIFY_SECRET (required, the value CloudFront sends), QUEUE_URL (research queue; unset = research is not started), FX_BASE_URL, STAGE, WEB_BASE_URL.
use adventure_sketch_lambda::{auth::claims_layer, origin, router, wiring::lambda_app};
use axum::{
    extract::Request,
    middleware::{self, Next},
};
use std::sync::Arc;

#[tokio::main]
async fn main() -> Result<(), lambda_http::Error> {
    let table = std::env::var("TABLE_NAME").map_err(|_| "TABLE_NAME is required")?;
    // Fails closed: without the secret the function does not start, so it never serves an unchecked request.
    let origin_secret: Arc<str> = std::env::var("ORIGIN_VERIFY_SECRET")
        .ok()
        .filter(|s| !s.is_empty())
        .ok_or("ORIGIN_VERIFY_SECRET is required")?
        .into();
    let app = Arc::new(lambda_app(&table).await?);
    // Outermost layer: a request without the secret is refused before the claims or the routes run.
    let guard = middleware::from_fn(move |req: Request, next: Next| {
        origin::guard(origin_secret.clone(), req, next)
    });
    lambda_http::run(
        router(app)
            .layer(middleware::from_fn(claims_layer))
            .layer(guard),
    )
    .await
}
