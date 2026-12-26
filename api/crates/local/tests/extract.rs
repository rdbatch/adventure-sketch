//! `POST /extractions/{form}` through the real router: auth, limits, headers.
use adventure_sketch_domain::store::MemStore;
use adventure_sketch_lambda::wiring::build_app;
use adventure_sketch_local::dev_router;
use axum::{body::Body, http::Request, Router};
use http_body_util::BodyExt;
use serde_json::Value;
use std::sync::Arc;
use tower::ServiceExt;

fn router() -> Router {
    dev_router(Arc::new(build_app(Arc::new(MemStore::new()))))
}

fn png(n: usize) -> Vec<u8> {
    let mut b = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    b.resize(n, 0);
    b
}

async fn post(
    form: &str,
    user: Option<&str>,
    ct: Option<&str>,
    body: Vec<u8>,
) -> (u16, Option<String>, Value) {
    let mut rb = Request::builder()
        .method("POST")
        .uri(format!("/extractions/{form}"));
    if let Some(u) = user {
        rb = rb.header("authorization", format!("Bearer {u}"));
    }
    if let Some(c) = ct {
        rb = rb.header("content-type", c);
    }
    let res = router()
        .oneshot(rb.body(Body::from(body)).unwrap())
        .await
        .unwrap();
    let status = res.status().as_u16();
    let cc = res
        .headers()
        .get("cache-control")
        .map(|v| v.to_str().unwrap().to_string());
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        cc,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test]
async fn needs_a_signed_in_user() {
    let (s, _, _) = post("lodging", None, Some("image/png"), png(32)).await;
    assert_eq!(s, 401);
}

#[tokio::test]
async fn returns_stub_fields_with_no_store() {
    let (s, cc, b) = post("lodging", Some("dev:ann"), Some("image/png"), png(32)).await;
    assert_eq!(s, 200);
    assert!(cc.unwrap().contains("no-store"));
    assert_eq!(b["form"], "lodging");
    assert_eq!(b["fields"]["checkInDate"], "2026-04-02");
}

#[tokio::test]
async fn rejects_wrong_type_unknown_form_and_oversize() {
    let u = Some("dev:ann");
    let (s, _, b) = post("lodging", u, Some("text/plain"), png(32)).await;
    assert_eq!((s, b["code"].as_str()), (400, Some("bad_request")));
    let (s, _, _) = post("lodging", u, None, png(32)).await;
    assert_eq!(s, 400);
    let (s, _, _) = post("nope", u, Some("image/png"), png(32)).await;
    assert_eq!(s, 404);
    // over the service cap but under the route limit
    let (s, _, b) = post("lodging", u, Some("image/png"), png(3_600_000)).await;
    assert_eq!((s, b["code"].as_str()), (413, Some("payload_too_large")));
    // over the route limit: the error keeps the contract shape
    let (s, _, b) = post("lodging", u, Some("image/png"), png(4 * 1024 * 1024 + 1)).await;
    assert_eq!((s, b["code"].as_str()), (413, Some("payload_too_large")));
}

#[tokio::test]
async fn other_routes_keep_the_small_body_limit() {
    let body = vec![b' '; 300 * 1024];
    let req = Request::builder()
        .method("PUT")
        .uri("/me")
        .header("authorization", "Bearer dev:ann")
        .header("content-type", "application/json")
        .body(Body::from(body))
        .unwrap();
    let res = router().oneshot(req).await.unwrap();
    assert_eq!(res.status().as_u16(), 400);
}
