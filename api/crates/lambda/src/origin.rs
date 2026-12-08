//! Origin check for the Lambda build. The execute-api URL is public and skips the CloudFront WAF, and an HTTP API has
//! no resource policy that could name one distribution. So the API answers only requests that carry the
//! `x-origin-verify` value. CloudFront adds that header from the origin secret (infra stack, `OriginVerifySecret`).
//! CloudFront overwrites a viewer header of the same name, so a visitor cannot send it. The local server does not use
//! this check.
use axum::{
    extract::Request,
    http::StatusCode,
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;
use std::sync::Arc;

pub const HEADER: &str = "x-origin-verify";

/// True when both values are equal. Every byte is compared, so the timing does not show how long a prefix matched.
pub fn same_secret(presented: &[u8], expected: &[u8]) -> bool {
    presented.len() == expected.len()
        && presented
            .iter()
            .zip(expected)
            .fold(0u8, |diff, (a, b)| diff | (a ^ b))
            == 0
}

/// Middleware: passes the request on only when it carries the origin secret. Otherwise answers 403.
pub async fn guard(expected: Arc<str>, req: Request, next: Next) -> Response {
    let ok = req
        .headers()
        .get(HEADER)
        .is_some_and(|v| same_secret(v.as_bytes(), expected.as_bytes()));
    if ok {
        next.run(req).await
    } else {
        (
            StatusCode::FORBIDDEN,
            Json(json!({"code": "forbidden", "message": "forbidden"})),
        )
            .into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request as HttpRequest, middleware, routing::get, Router};
    use tower::ServiceExt;

    #[test]
    fn compares_the_whole_secret() {
        assert!(same_secret(b"abc", b"abc"));
        assert!(!same_secret(b"abc", b"abd"));
        assert!(!same_secret(b"ab", b"abc"));
        assert!(!same_secret(b"abcd", b"abc"));
        assert!(!same_secret(b"", b"abc"));
    }

    #[tokio::test]
    async fn refuses_every_request_without_the_secret() {
        let expected: Arc<str> = Arc::from("s3cret");
        let app = Router::new()
            .route("/health", get(|| async { "ok" }))
            .layer(middleware::from_fn(move |req: Request, next: Next| {
                guard(expected.clone(), req, next)
            }));

        let none = HttpRequest::get("/health").body(Body::empty()).unwrap();
        let res = app.clone().oneshot(none).await.unwrap();
        assert_eq!(res.status(), StatusCode::FORBIDDEN);

        let wrong = HttpRequest::get("/health")
            .header(HEADER, "guess")
            .body(Body::empty())
            .unwrap();
        let res = app.clone().oneshot(wrong).await.unwrap();
        assert_eq!(res.status(), StatusCode::FORBIDDEN);

        let right = HttpRequest::get("/health")
            .header(HEADER, "s3cret")
            .body(Body::empty())
            .unwrap();
        let res = app.oneshot(right).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
    }
}
