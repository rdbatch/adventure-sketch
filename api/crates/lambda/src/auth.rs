//! Lambda auth: identity from the API Gateway JWT authorizer claims. There is no dev bypass here.
use adventure_sketch_domain::Identity;
use axum::{extract::Request, middleware::Next, response::Response};
use lambda_http::request::RequestContext;
use std::collections::HashMap;

/// Claims of a Cognito ID token (`sub`, `email`, `email_verified`, `name`). `None` without a `sub`.
pub fn identity_from_claims(c: &HashMap<String, String>) -> Option<Identity> {
    let sub = c.get("sub").filter(|s| !s.is_empty())?.clone();
    Some(Identity {
        sub,
        email: c.get("email").filter(|e| !e.is_empty()).cloned(),
        email_verified: c.get("email_verified").is_some_and(|v| v == "true"),
        name: c.get("name").filter(|n| !n.is_empty()).cloned(),
        picture: c.get("picture").filter(|n| !n.is_empty()).cloned(),
        operator: c
            .get("cognito:groups")
            .is_some_and(|g| in_group(g, "operators")),
    })
}

/// API Gateway HTTP APIs pass a list claim as text, for example `[operators admins]` or `["operators"]`.
fn in_group(claim: &str, group: &str) -> bool {
    claim
        .split(|c: char| c == '[' || c == ']' || c == ',' || c == '"' || c.is_whitespace())
        .any(|g| g == group)
}

/// Middleware: copies the authorizer claims of the API Gateway request into an `Identity` extension.
pub async fn claims_layer(mut req: Request, next: Next) -> Response {
    let id = match req.extensions().get::<RequestContext>() {
        Some(RequestContext::ApiGatewayV2(ctx)) => ctx
            .authorizer
            .as_ref()
            .and_then(|a| a.jwt.as_ref())
            .and_then(|j| identity_from_claims(&j.claims)),
        _ => None,
    };
    if let Some(id) = id {
        req.extensions_mut().insert(id);
    }
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claims_map_to_identity() {
        let c: HashMap<String, String> = [
            ("sub", "u1"),
            ("email", "a@b.c"),
            ("email_verified", "true"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        let id = identity_from_claims(&c).unwrap();
        assert!(id.email_verified && id.sub == "u1");
        let mut c2 = c.clone();
        c2.insert("email_verified".into(), "false".into());
        assert!(!identity_from_claims(&c2).unwrap().email_verified);
        assert!(!identity_from_claims(&c2).unwrap().operator);
        for g in [
            "[operators]",
            "[admins operators]",
            "[\"operators\"]",
            "operators",
        ] {
            c2.insert("cognito:groups".into(), g.into());
            assert!(identity_from_claims(&c2).unwrap().operator, "{g}");
        }
        c2.insert("cognito:groups".into(), "[operators-x notoperators]".into());
        assert!(!identity_from_claims(&c2).unwrap().operator);
        c2.remove("sub");
        assert!(identity_from_claims(&c2).is_none());
    }
}
