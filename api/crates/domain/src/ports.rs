//! Interfaces for the pieces other workers implement (crates `fx` and `research`), plus simple
//! implementations that work now: read paths over the `Store`, and in-memory stubs.
use crate::models::{CardAcceptance, FxRate, PaymentInfo, PaymentSource};
use crate::store::{s, Store};
use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub trait Clock: Send + Sync {
    fn now(&self) -> DateTime<Utc>;
}

pub struct SystemClock;
impl Clock for SystemClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}

/// Test clock.
pub struct FixedClock(pub Mutex<DateTime<Utc>>);
impl FixedClock {
    pub fn at(rfc3339: &str) -> Self {
        Self(Mutex::new(
            DateTime::parse_from_rfc3339(rfc3339)
                .unwrap()
                .with_timezone(&Utc),
        ))
    }
    pub fn set(&self, rfc3339: &str) {
        *self.0.lock().unwrap() = DateTime::parse_from_rfc3339(rfc3339)
            .unwrap()
            .with_timezone(&Utc);
    }
}
impl Clock for FixedClock {
    fn now(&self) -> DateTime<Utc> {
        *self.0.lock().unwrap()
    }
}

/// Exchange rates. `rate(base, quote)` means 1 `base` = x `quote`. `None` when no rate is known.
/// The `fx` crate implements fetching and the daily refresh behind this trait.
#[async_trait]
pub trait FxProvider: Send + Sync {
    async fn rate(&self, base: &str, quote: &str) -> Option<FxRate>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnqueueOutcome {
    Queued,
    AlreadyFresh,
    AlreadyPending,
    RateLimited,
}

/// Starts country payment research. Implementations own the lock (one job per country), the
/// 1-per-24h limit on `force`, and the SQS send. Callers ignore failures (research is best effort).
#[async_trait]
pub trait ResearchQueue: Send + Sync {
    async fn enqueue(&self, country: &str, force: bool) -> Result<EnqueueOutcome, String>;
}

/// Read path of the payment cache. Returns `None` when there is no usable row: missing, `ready` past
/// `expiresAt`, `failed` past `expiresAt`, or `pending` past `lockUntil`. The caller then enqueues research.
#[async_trait]
pub trait PaymentInfoStore: Send + Sync {
    async fn get(&self, country: &str, now: DateTime<Utc>) -> Option<PaymentInfo>;
}

pub const FX_SOURCE: &str = "Rates By Exchange Rate API (https://www.exchangerate-api.com)";

// ---------------------------------------------------------------------------------------------
// Read paths over the table (rows written by the fx and research crates)

pub struct StoreFx(pub Arc<dyn Store>);

#[async_trait]
impl FxProvider for StoreFx {
    async fn rate(&self, base: &str, quote: &str) -> Option<FxRate> {
        let row = self.0.get("FX", "LATEST").await.ok()??;
        let rates = row.get("rates")?.as_object()?;
        let get = |c: &str| rates.get(c).and_then(Value::as_f64).filter(|v| *v > 0.0);
        let (b, q) = (get(base)?, get(quote)?);
        Some(FxRate {
            base: base.into(),
            quote: quote.into(),
            rate: q / b,
            as_of: s(&row, "asOf")?.chars().take(10).collect(),
            source: Some(FX_SOURCE.into()),
        })
    }
}

/// Reads `PAY#<country>/INFO` as written by the `research` crate: `status`, `data` (JSON string or object of
/// PaymentInfo fields), `researchedAt`, `expiresAt`, `lockUntil` (epoch seconds; RFC 3339 strings also accepted).
pub struct StorePaymentInfo(pub Arc<dyn Store>);

fn time_of(v: Option<&Value>) -> Option<DateTime<Utc>> {
    match v? {
        Value::Number(n) => DateTime::from_timestamp(n.as_i64()?, 0),
        Value::String(x) => DateTime::parse_from_rfc3339(x)
            .ok()
            .map(|d| d.with_timezone(&Utc)),
        _ => None,
    }
}

#[async_trait]
impl PaymentInfoStore for StorePaymentInfo {
    async fn get(&self, country: &str, now: DateTime<Utc>) -> Option<PaymentInfo> {
        let row = self.0.get(&format!("PAY#{country}"), "INFO").await.ok()??;
        let at = |k: &str| time_of(row.get(k));
        let status = s(&row, "status")?;
        match status {
            "pending" if at("lockUntil").is_none_or(|t| t < now) => return None,
            "ready" | "failed" if at("expiresAt").is_none_or(|t| t < now) => return None,
            "pending" | "ready" | "failed" => {}
            _ => return None,
        }
        let mut info: PaymentInfo = match row.get("data") {
            Some(Value::String(j)) => serde_json::from_str(j).ok(),
            Some(o @ Value::Object(_)) => serde_json::from_value(o.clone()).ok(),
            _ => None,
        }
        .unwrap_or_default();
        info.status = status.to_string();
        if status != "ready" {
            info = PaymentInfo {
                status: info.status,
                ..Default::default()
            };
        }
        info.researched_at =
            at("researchedAt").map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true));
        Some(info)
    }
}

// ---------------------------------------------------------------------------------------------
// Stubs

/// Fixed USD-based rates for local work without internet.
pub struct StubFx {
    pub as_of: String,
}

impl StubFx {
    pub fn new() -> Self {
        Self {
            as_of: Utc::now().format("%Y-%m-%d").to_string(),
        }
    }
}
impl Default for StubFx {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl FxProvider for StubFx {
    async fn rate(&self, base: &str, quote: &str) -> Option<FxRate> {
        let usd = |c: &str| -> Option<f64> {
            Some(match c {
                "USD" => 1.0,
                "EUR" => 0.92,
                "GBP" => 0.79,
                "JPY" => 150.0,
                "AUD" => 1.5,
                "CAD" => 1.36,
                "CHF" => 0.88,
                "MXN" => 17.0,
                "THB" => 35.0,
                "VND" => 25000.0,
                _ => return None,
            })
        };
        Some(FxRate {
            base: base.into(),
            quote: quote.into(),
            rate: usd(quote)? / usd(base)?,
            as_of: self.as_of.clone(),
            source: Some("stub rates".into()),
        })
    }
}

/// `RESEARCH_MODE=stub`: enqueue writes canned data at once. Also the in-memory payment cache.
#[derive(Default)]
pub struct StubResearch {
    state: Mutex<HashMap<String, (PaymentInfo, DateTime<Utc>)>>,
    last_force: Mutex<HashMap<String, DateTime<Utc>>>,
}

impl StubResearch {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn canned(now: DateTime<Utc>) -> PaymentInfo {
        PaymentInfo {
            status: "ready".into(),
            cash_usage: Some("Cash is useful for small shops and markets (stub data).".into()),
            card_acceptance: Some(CardAcceptance {
                visa: Some("widespread".into()),
                mastercard: Some("widespread".into()),
                amex: Some("limited".into()),
                notes: Some("Stub data for local development.".into()),
            }),
            tips: Some("Tipping is appreciated but not required (stub data).".into()),
            sources: Some(vec![PaymentSource {
                url: "https://example.com/stub".into(),
                title: Some("Stub source".into()),
            }]),
            researched_at: Some(now.to_rfc3339()),
        }
    }
}

#[async_trait]
impl ResearchQueue for StubResearch {
    async fn enqueue(&self, country: &str, force: bool) -> Result<EnqueueOutcome, String> {
        let now = Utc::now();
        if force {
            let mut lf = self.last_force.lock().unwrap();
            if lf
                .get(country)
                .is_some_and(|t| now - *t < Duration::hours(24))
            {
                return Ok(EnqueueOutcome::RateLimited);
            }
            lf.insert(country.to_string(), now);
        } else if self.state.lock().unwrap().contains_key(country) {
            return Ok(EnqueueOutcome::AlreadyFresh);
        }
        self.state.lock().unwrap().insert(
            country.to_string(),
            (Self::canned(now), now + Duration::days(365)),
        );
        Ok(EnqueueOutcome::Queued)
    }
}

#[async_trait]
impl PaymentInfoStore for StubResearch {
    async fn get(&self, country: &str, now: DateTime<Utc>) -> Option<PaymentInfo> {
        self.state
            .lock()
            .unwrap()
            .get(country)
            .filter(|(_, exp)| *exp > now)
            .map(|(i, _)| i.clone())
    }
}

/// Does nothing. Used when no research backend is configured (payments stay `pending`).
pub struct NoopResearch;

#[async_trait]
impl ResearchQueue for NoopResearch {
    async fn enqueue(&self, _country: &str, _force: bool) -> Result<EnqueueOutcome, String> {
        Ok(EnqueueOutcome::AlreadyPending)
    }
}

// ---------------------------------------------------------------------------------------------
// Image extraction

/// What one model call returned: the raw JSON and what the call cost, in millionths of a US dollar.
pub struct Extracted {
    pub value: Value,
    /// The text printed in the image, as read by OCR. Only values found in it are kept (see `ground`).
    pub seen: String,
    pub cost_micros: u64,
}

/// A failed model call. `cost_micros` is what it was billed (0 when Bedrock refused it before running the model),
/// or `None` when that is not known (no reply, such as a timeout). `code` is for metrics only.
#[derive(Debug)]
pub struct ExtractFailed {
    pub code: String,
    pub cost_micros: Option<u64>,
}

/// Fills a form schema from one image with a vision model. The image is only held in memory for the call.
/// Returns the model's raw JSON and the image's OCR text, which the caller must run through `ground::ground`
/// and `extract::sanitize`. The error text is
/// for the caller's metrics only and never reaches a client.
#[async_trait]
pub trait ImageExtractor: Send + Sync {
    /// The most one call can cost, in millionths of a dollar. Reserved against the daily budget before the call.
    fn max_cost_micros(&self) -> u64 {
        0
    }
    async fn extract(
        &self,
        schema: &crate::extract::FormSchema,
        image: &[u8],
        media_type: crate::extract::ImageType,
    ) -> Result<Extracted, ExtractFailed>;
}

/// Canned values for local work and tests. Ignores the image.
pub struct StubExtractor;

#[async_trait]
impl ImageExtractor for StubExtractor {
    async fn extract(
        &self,
        schema: &crate::extract::FormSchema,
        _image: &[u8],
        _media_type: crate::extract::ImageType,
    ) -> Result<Extracted, ExtractFailed> {
        let value = match schema.id {
            "lodging" => serde_json::json!({
                "name": "Hotel Sakura",
                "address": "1-2-3 Shinjuku, Tokyo",
                "checkInDate": "2026-04-02",
                "checkOutDate": "2026-04-06",
                "checkInTime": "15:00",
                "checkOutTime": "11:00",
                "confirmation": "SK-48213",
                "url": "https://example.com/booking/SK-48213",
                "notes": "Double room, 2 guests",
            }),
            _ => serde_json::json!({}),
        };
        // What a booking page with these values would show.
        let seen = "Hotel Sakura\n1-2-3 Shinjuku, Tokyo\nCheck-in Thu 2 April 2026 from 3:00 PM\n\
Check-out Mon 6 April 2026 by 11:00 AM\nConfirmation SK-48213\nexample.com/booking/SK-48213\nDouble room, 2 guests";
        Ok(Extracted {
            value,
            seen: seen.into(),
            cost_micros: 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{Cond, MemStore};
    use serde_json::json;

    #[tokio::test]
    async fn store_fx_cross_computes() {
        let st = Arc::new(MemStore::new());
        let row = json!({"PK":"FX","SK":"LATEST","base":"USD","asOf":"2026-01-02T00:00:00Z","rates":{"USD":1.0,"EUR":0.5,"JPY":150.0}});
        st.put(row.as_object().unwrap().clone(), Cond::None)
            .await
            .unwrap();
        let r = StoreFx(st).rate("EUR", "JPY").await.unwrap();
        assert!((r.rate - 300.0).abs() < 1e-9);
        assert_eq!(r.as_of, "2026-01-02");
    }

    #[tokio::test]
    async fn payment_rows_expire() {
        let st = Arc::new(MemStore::new());
        let row = json!({"PK":"PAY#JP","SK":"INFO","status":"ready","data":"{\"tips\":\"none\"}","researchedAt":1767225600,"expiresAt":1780272000});
        st.put(row.as_object().unwrap().clone(), Cond::None)
            .await
            .unwrap();
        let p = StorePaymentInfo(st);
        let t = |x: &str| DateTime::parse_from_rfc3339(x).unwrap().with_timezone(&Utc);
        assert_eq!(
            p.get("JP", t("2026-02-01T00:00:00Z"))
                .await
                .unwrap()
                .tips
                .as_deref(),
            Some("none")
        );
        assert!(p.get("JP", t("2026-07-01T00:00:00Z")).await.is_none());
    }
}
