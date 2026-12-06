//! FX rates: one daily fetch from open.er-api.com, one DynamoDB item `FX/LATEST`,
//! cross-computed pairs. Logic never depends on DynamoDB TTL; the stampede guard is `lockUntil`.
//!
//! Boundary: [`FxStore`] and [`RatesSource`] are small traits. `FxService` is what the API calls.
pub mod ddb;
pub mod memory;
pub mod service;
pub mod source;

pub use service::{FxService, RefreshOutcome};

use serde::Serialize;
use std::collections::BTreeMap;

/// Attribution text required by open.er-api.com terms. Goes into `FxRate.source`.
pub const SOURCE_TEXT: &str = "Rates By Exchange Rate API (https://www.exchangerate-api.com)";
pub const DEFAULT_BASE_URL: &str = "https://open.er-api.com/v6";
/// Stampede guard length. Also acts as back-off after a failed refresh.
pub const LOCK_SECS: i64 = 60;
/// Past this age the read path tries one refresh (and still serves the old rate on failure).
pub const STALE_SECS: i64 = 48 * 3600;

#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    /// Currency all rates are quoted against (USD).
    pub base: String,
    /// `YYYY-MM-DD`, from the source's last-update time.
    pub as_of: String,
    pub rates: BTreeMap<String, f64>,
    /// Epoch seconds when we stored it.
    pub fetched_at: i64,
}

/// Shape of `FxRate` in docs/openapi.yaml. `rate`: 1 `base` = `rate` `quote`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FxRate {
    pub base: String,
    pub quote: String,
    pub rate: f64,
    pub as_of: String,
    pub source: String,
}

#[derive(Debug, thiserror::Error)]
pub enum FxError {
    #[error("unknown currency {0}")]
    UnknownCurrency(String),
    #[error("no rates available: {0}")]
    Unavailable(String),
    #[error("source error: {0}")]
    Source(String),
    #[error("store error: {0}")]
    Store(String),
}

#[async_trait::async_trait]
pub trait FxStore: Send + Sync {
    async fn get_latest(&self) -> Result<Option<Snapshot>, FxError>;
    /// Take the refresh lock until `until` if free or expired (`lockUntil < now`).
    async fn try_lock(&self, now: i64, until: i64) -> Result<bool, FxError>;
    /// Overwrite `FX/LATEST` (clears the lock). Conditional: skipped when the stored `asOf` is newer.
    /// Returns whether it wrote.
    async fn put_latest(&self, snap: &Snapshot) -> Result<bool, FxError>;
}

#[async_trait::async_trait]
pub trait RatesSource: Send + Sync {
    /// One HTTP call. `fetched_at` is filled in by the caller.
    async fn fetch(&self) -> Result<Snapshot, FxError>;
}
