use crate::{FxError, FxRate, FxStore, RatesSource, Snapshot, LOCK_SECS, SOURCE_TEXT, STALE_SECS};
use std::sync::Arc;

#[derive(Debug, PartialEq)]
pub enum RefreshOutcome {
    /// New snapshot stored; carries its `asOf`.
    Updated(String),
    /// Another writer holds the lock, or a newer item already exists.
    Skipped,
}

#[derive(Clone)]
pub struct FxService {
    store: Arc<dyn FxStore>,
    source: Arc<dyn RatesSource>,
}

pub fn now_secs() -> i64 {
    chrono::Utc::now().timestamp()
}

impl FxService {
    pub fn new(store: Arc<dyn FxStore>, source: Arc<dyn RatesSource>) -> Self {
        Self { store, source }
    }

    /// One source call, one write. Used by `fx-refresh` and by the read path when the item is missing.
    pub async fn refresh(&self, now: i64) -> Result<RefreshOutcome, FxError> {
        if !self.store.try_lock(now, now + LOCK_SECS).await? {
            return Ok(RefreshOutcome::Skipped);
        }
        let mut snap = self.source.fetch().await?;
        snap.fetched_at = now;
        Ok(if self.store.put_latest(&snap).await? {
            RefreshOutcome::Updated(snap.as_of)
        } else {
            RefreshOutcome::Skipped
        })
    }

    /// Latest snapshot for the read path. Fail soft: a stale item is served if refresh fails.
    pub async fn snapshot(&self, now: i64) -> Result<Snapshot, FxError> {
        match self.store.get_latest().await? {
            Some(s) if now - s.fetched_at <= STALE_SECS => Ok(s),
            Some(s) => {
                if let Err(e) = self.refresh(now).await {
                    tracing::warn!(error = %e, "fx refresh failed, serving last known rates");
                }
                Ok(self.store.get_latest().await.ok().flatten().unwrap_or(s))
            }
            None => {
                self.refresh(now)
                    .await
                    .map_err(|e| FxError::Unavailable(e.to_string()))?;
                self.store
                    .get_latest()
                    .await?
                    .ok_or_else(|| FxError::Unavailable("no rates yet".into()))
            }
        }
    }

    /// 1 `base` = rate `quote`, cross-computed: `rates[quote] / rates[base]`.
    pub async fn rate(&self, base: &str, quote: &str, now: i64) -> Result<FxRate, FxError> {
        let s = self.snapshot(now).await?;
        cross(&s, base, quote)
    }
}

pub fn cross(s: &Snapshot, base: &str, quote: &str) -> Result<FxRate, FxError> {
    let get = |c: &str| {
        s.rates
            .get(c)
            .copied()
            .ok_or_else(|| FxError::UnknownCurrency(c.to_string()))
    };
    let rate = get(quote)? / get(base)?;
    Ok(FxRate {
        base: base.into(),
        quote: quote.into(),
        rate,
        as_of: s.as_of.clone(),
        source: SOURCE_TEXT.into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{memory::MemoryFxStore, source::ErApiSource, DEFAULT_BASE_URL};
    use wiremock::{matchers::path, Mock, MockServer, ResponseTemplate};

    fn body(ts: i64) -> serde_json::Value {
        serde_json::json!({"result":"success","base_code":"USD","time_last_update_unix":ts,
            "rates":{"USD":1.0,"EUR":0.9,"AUD":1.5,"JPY":150.0}})
    }
    async fn server(resp: ResponseTemplate, expect: u64) -> MockServer {
        let s = MockServer::start().await;
        Mock::given(path("/latest/USD"))
            .respond_with(resp)
            .expect(expect)
            .mount(&s)
            .await;
        s
    }
    fn svc(url: &str, store: Arc<MemoryFxStore>) -> FxService {
        FxService::new(store, Arc::new(ErApiSource::new(url).unwrap()))
    }

    #[test]
    fn default_url_is_er_api() {
        assert!(DEFAULT_BASE_URL.contains("open.er-api.com"));
    }

    #[tokio::test]
    async fn missing_item_fetches_once_and_cross_computes() {
        let s = server(
            ResponseTemplate::new(200).set_body_json(body(1_800_000_000)),
            1,
        )
        .await;
        let f = svc(&s.uri(), Arc::default());
        let r = f.rate("AUD", "EUR", 1_800_000_100).await.unwrap();
        assert!((r.rate - 0.9 / 1.5).abs() < 1e-9);
        assert_eq!(r.as_of, "2027-01-15");
        assert!(r.source.contains("exchangerate-api.com"));
        // Second read is served from the store: the mock expects exactly one call.
        f.rate("USD", "JPY", 1_800_000_200).await.unwrap();
        assert!(matches!(
            f.rate("USD", "XXX", 1_800_000_200).await,
            Err(FxError::UnknownCurrency(_))
        ));
    }

    #[tokio::test]
    async fn source_down_serves_last_known_rate() {
        let old = Snapshot {
            base: "USD".into(),
            as_of: "2027-01-10".into(),
            rates: [("USD".into(), 1.0), ("EUR".into(), 0.8)].into(),
            fetched_at: 1000,
        };
        let s = server(ResponseTemplate::new(503), 1).await;
        let f = svc(&s.uri(), Arc::new(MemoryFxStore::with(old)));
        let r = f.rate("USD", "EUR", 1000 + STALE_SECS + 10).await.unwrap();
        assert_eq!((r.rate, r.as_of.as_str()), (0.8, "2027-01-10"));
    }

    #[tokio::test]
    async fn no_item_and_source_down_is_unavailable() {
        let s = server(ResponseTemplate::new(500), 1).await;
        let f = svc(&s.uri(), Arc::default());
        assert!(matches!(
            f.rate("USD", "EUR", 5).await,
            Err(FxError::Unavailable(_))
        ));
    }

    #[tokio::test]
    async fn lock_stops_second_refresh_until_it_expires() {
        let s = server(
            ResponseTemplate::new(200).set_body_json(body(1_800_000_000)),
            1,
        )
        .await;
        let store: Arc<MemoryFxStore> = Arc::default();
        assert!(store.try_lock(100, 160).await.unwrap());
        let f = svc(&s.uri(), store);
        assert_eq!(f.refresh(120).await.unwrap(), RefreshOutcome::Skipped);
        assert_eq!(
            f.refresh(161).await.unwrap(),
            RefreshOutcome::Updated("2027-01-15".into())
        );
    }

    #[tokio::test]
    async fn older_asof_does_not_overwrite_newer() {
        let s = server(
            ResponseTemplate::new(200).set_body_json(body(1_700_000_000)),
            1,
        )
        .await;
        let newer = Snapshot {
            base: "USD".into(),
            as_of: "2027-02-01".into(),
            rates: [("USD".into(), 1.0)].into(),
            fetched_at: 1,
        };
        let f = svc(&s.uri(), Arc::new(MemoryFxStore::with(newer)));
        assert_eq!(f.refresh(10).await.unwrap(), RefreshOutcome::Skipped);
    }

    #[test]
    fn parse_rejects_bad_payloads() {
        assert!(crate::source::parse(br#"{"result":"error"}"#).is_err());
        assert!(crate::source::parse(b"nope").is_err());
        assert!(crate::source::parse(
            br#"{"result":"success","time_last_update_unix":1,"rates":{"USD":1}}"#
        )
        .is_err());
    }
}
