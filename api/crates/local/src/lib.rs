//! Dev auth for the local server. This crate is the only place the `Bearer dev:<userId>` bypass exists.
//! `Authorization: Bearer dev:<userId>` signs in as that user (email `<userId>@dev.local`, verified).
//! `dev:<userId>:<email>` sets the email. The first request creates the user.
use adventure_sketch_domain::Identity;
use adventure_sketch_lambda::router;
use axum::{
    extract::Request,
    http::header::AUTHORIZATION,
    middleware::{self, Next},
    response::Response,
    Router,
};
use std::sync::Arc;

/// `Bearer dev:<userId>[:<email>]` to an identity. Anything else: no identity (the router answers 401).
pub fn dev_identity(header: &str) -> Option<Identity> {
    let rest = header.strip_prefix("Bearer dev:")?;
    let (sub, email) = match rest.split_once(':') {
        Some((s, e)) => (s, e.to_string()),
        None => (rest, format!("{rest}@dev.local")),
    };
    let ok = |s: &str| {
        !s.is_empty()
            && s.len() <= 64
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    if !ok(sub) {
        return None;
    }
    Some(Identity {
        sub: sub.into(),
        email: Some(email.to_lowercase()),
        email_verified: true,
        name: Some(sub.into()),
        picture: None,
        // dev only: user ids starting with `operator` act as members of the `operators` group
        operator: sub.starts_with("operator"),
    })
}

async fn dev_auth(mut req: Request, next: Next) -> Response {
    let id = req
        .headers()
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(dev_identity);
    if let Some(id) = id {
        req.extensions_mut().insert(id);
    }
    next.run(req).await
}

/// The local app: shared router plus the dev auth layer.
pub fn dev_router(app: Arc<adventure_sketch_domain::App>) -> Router {
    router(app).layer(middleware::from_fn(dev_auth))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dev_tokens() {
        let id = dev_identity("Bearer dev:alice").unwrap();
        assert_eq!(
            (id.sub.as_str(), id.email.as_deref(), id.email_verified),
            ("alice", Some("alice@dev.local"), true)
        );
        assert_eq!(
            dev_identity("Bearer dev:bob:Bob@X.com")
                .unwrap()
                .email
                .as_deref(),
            Some("bob@x.com")
        );
        assert!(dev_identity("Bearer dev:").is_none());
        assert!(dev_identity("Bearer abc").is_none());
        assert!(dev_identity("Bearer dev:a b").is_none());
    }
}
