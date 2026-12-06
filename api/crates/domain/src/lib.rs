//! Shared domain models. Shapes must match docs/openapi.yaml.
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct Health {
    pub status: String,
    pub version: String,
}

impl Health {
    pub fn ok() -> Self {
        Self { status: "ok".into(), version: env!("CARGO_PKG_VERSION").into() }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn health_ok() {
        assert_eq!(super::Health::ok().status, "ok");
    }
}
