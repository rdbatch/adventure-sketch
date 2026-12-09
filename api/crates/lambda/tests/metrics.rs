//! The router emits one EMF line per request, keyed by the route template and never by the raw path.
use adventure_sketch_domain::store::MemStore;
use adventure_sketch_lambda::{router, wiring::build_app};
use adventure_sketch_metrics::{capture_start, capture_take, find};
use axum::{body::Body, http::Request};
use std::sync::Arc;
use tower::ServiceExt;

#[tokio::test]
async fn requests_are_counted_by_route_template_without_tokens() {
    let app = router(Arc::new(build_app(Arc::new(MemStore::new()))));
    capture_start();
    for uri in ["/health", "/shared/SECRET-TOKEN-123", "/nope"] {
        let req = Request::get(uri).body(Body::empty()).unwrap();
        app.clone().oneshot(req).await.unwrap();
    }
    let lines = capture_take();
    let routes: Vec<String> = find(&lines, "Requests")
        .iter()
        .map(|(_, l)| l["Route"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(routes, ["GET /health", "GET /shared/{token}", "unmatched"]);
    assert_eq!(find(&lines, "ShareLinkAccesses").len(), 1);
    assert_eq!(find(&lines, "LatencyMs").len(), 3);
    assert!(!lines.iter().any(|l| l.to_string().contains("SECRET-TOKEN")));
}
