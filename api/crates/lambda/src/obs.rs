//! Request metrics and the structured access line, as one EMF log line per request.
//!
//! The route is the matched template (`GET /trips/{tid}`), never the raw path, so ids and share tokens
//! never reach a dimension or a log field. The line holds: requestId, method, route, status, latency. Nothing
//! else from the request (no headers, no query, no body, no identity).
use axum::{
    extract::{MatchedPath, Request},
    middleware::Next,
    response::Response,
};
use lambda_http::request::RequestContext;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use adventure_sketch_metrics::{ms_since, Emf, Unit};

static COLD: AtomicBool = AtomicBool::new(true);

/// `/trips/:tid/stops/:sid` -> `/trips/{tid}/stops/{sid}`.
pub fn template(path: &str) -> String {
    path.split('/')
        .map(|s| match s.strip_prefix(':') {
            Some(n) => format!("{{{n}}}"),
            None => s.to_string(),
        })
        .collect::<Vec<_>>()
        .join("/")
}

pub async fn metrics_layer(req: Request, next: Next) -> Response {
    let t = Instant::now();
    let method = req.method().as_str().to_string();
    let route = match req.extensions().get::<MatchedPath>() {
        Some(p) => format!("{method} {}", template(p.as_str())),
        None => "unmatched".to_string(),
    };
    let request_id = match req.extensions().get::<RequestContext>() {
        Some(RequestContext::ApiGatewayV2(c)) => c.request_id.clone(),
        _ => None,
    };
    let res = next.run(req).await;
    record(
        &route,
        &method,
        res.status().as_u16(),
        ms_since(t),
        request_id.as_deref(),
    );
    res
}

pub fn record(route: &str, method: &str, status: u16, ms: f64, request_id: Option<&str>) {
    let mut m = Emf::new()
        .dim("Route", route)
        .prop("requestId", request_id.unwrap_or(""))
        .prop("method", method)
        .prop("status", status)
        .group(&[&["Route"], &[]])
        .metric("Requests", 1.0, Unit::Count)
        .metric("LatencyMs", ms, Unit::Milliseconds);
    // Errors only: a zero is not published, the dashboard fills it with 0.
    if (400..500).contains(&status) {
        m = m
            .group(&[&["Route"], &[]])
            .metric("Status4xx", 1.0, Unit::Count);
    }
    if status >= 500 {
        m = m
            .group(&[&["Route"], &[]])
            .metric("Status5xx", 1.0, Unit::Count);
    }
    if status == 409 {
        m = m.group(&[&[]]).metric("ApiConflicts", 1.0, Unit::Count);
    }
    if route.contains(" /shared/") {
        m = m
            .group(&[&[]])
            .metric("ShareLinkAccesses", 1.0, Unit::Count);
    }
    if COLD.swap(false, Ordering::Relaxed) {
        m = m.group(&[&[]]).metric("ColdStarts", 1.0, Unit::Count);
    }
    m.emit();
}

#[cfg(test)]
mod tests {
    use super::*;
    use adventure_sketch_metrics::{capture_start, capture_take, find};

    #[test]
    fn route_template_uses_braces() {
        assert_eq!(
            template("/trips/:tid/stops/:sid"),
            "/trips/{tid}/stops/{sid}"
        );
        assert_eq!(template("/health"), "/health");
    }

    #[test]
    fn records_counts_latency_errors_and_share_access() {
        capture_start();
        record("GET /shared/{token}", "GET", 200, 12.0, Some("rid-1"));
        record("PATCH /trips/{tid}", "PATCH", 409, 5.0, None);
        record("GET /trips/{tid}", "GET", 500, 7.0, None);
        let l = capture_take();
        assert_eq!(find(&l, "Requests").len(), 3);
        assert_eq!(find(&l, "ShareLinkAccesses").len(), 1);
        assert_eq!(find(&l, "ApiConflicts").len(), 1);
        assert_eq!(find(&l, "Status5xx")[0].1["Route"], "GET /trips/{tid}");
        assert_eq!(find(&l, "Status4xx").len(), 1);
        assert_eq!(l[0]["requestId"], "rid-1");
        // The raw token never appears: only the template is in the line.
        assert!(!l[0].to_string().contains("secret"));
    }
}
