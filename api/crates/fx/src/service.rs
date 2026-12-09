use crate::{FxError, FxRate, FxStore, RatesSource, Snapshot, LOCK_SECS, SOURCE_TEXT, STALE_SECS};
use adventure_sketch_metrics::{ms_since, Emf, Unit};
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

    /// One source call, one write. Used by `fx-refresh` (scheduled).
    pub async fn refresh(&self, now: i64) -> Result<RefreshOutcome, FxError> {
        self.refresh_as(now, false).await
    }

    async fn refresh_as(&self, now: i64, on_demand: bool) -> Result<RefreshOutcome, FxError> {
        let t = std::time::Instant::now();
        let r = self.refresh_inner(now).await;
        let result = match &r {
            Ok(RefreshOutcome::Updated(_)) => "updated",
            Ok(RefreshOutcome::Skipped) => "unchanged",
            Err(_) => "error",
        };
        let mut m = Emf::new()
            .dim("Result", result)
            .group(&[&["Result"]])
            .metric("FxRefresh", 1.0, Unit::Count)
            .group(&[&[]])
            .metric("FxRefreshDurationMs", ms_since(t), Unit::Milliseconds);
        if on_demand {
            m = m.metric("FxOnDemandFetches", 1.0, Unit::Count);
        }
        if let Err(e) = &r {
            tracing::warn!(error = %e, "fx refresh error");
        }
        m.emit();
        // Age is emitted after every refresh, even a failed one, so a stale gauge shows up without API traffic.
        if let Ok(Some(s)) = self.store.get_latest().await {
            age(&s, now).emit();
        }
        r
    }

    async fn refresh_inner(&self, now: i64) -> Result<RefreshOutcome, FxError> {
        if !self.store.try_lock(now, now + LOCK_SECS).await? {
            return Ok(RefreshOutcome::Skipped);
        }
        let t = std::time::Instant::now();
        let fetched = self.source.fetch().await;
        Emf::new()
            .group(&[&[]])
            .metric("FxSourceLatencyMs", ms_since(t), Unit::Milliseconds)
            .emit();
        let mut snap = fetched?;
        snap.fetched_at = now;
        Ok(if self.store.put_latest(&snap).await? {
            RefreshOutcome::Updated(snap.as_of)
        } else {
            RefreshOutcome::Skipped
        })
    }

    fn read(&self, how: &str, s: &Snapshot, now: i64) {
        age(s, now)
            .dim("Result", how)
            .group(&[&["Result"]])
            .metric("FxReads", 1.0, Unit::Count)
            .emit();
    }

    /// Latest snapshot for the read path. Fail soft: a stale item is served if refresh fails.
    pub async fn snapshot(&self, now: i64) -> Result<Snapshot, FxError> {
        match self.store.get_latest().await? {
            Some(s) if now - s.fetched_at <= STALE_SECS => {
                self.read("cache", &s, now);
                Ok(s)
            }
            Some(s) => {
                let refreshed = self.refresh_as(now, true).await;
                if let Err(e) = &refreshed {
                    tracing::warn!(error = %e, "fx refresh failed, serving last known rates");
                }
                let out = self.store.get_latest().await.ok().flatten().unwrap_or(s);
                self.read(
                    if refreshed.is_err() {
                        "stale_fallback"
                    } else {
                        "refreshed"
                    },
                    &out,
                    now,
                );
                Ok(out)
            }
            None => {
                self.refresh_as(now, true)
                    .await
                    .map_err(|e| FxError::Unavailable(e.to_string()))?;
                let s = self
                    .store
                    .get_latest()
                    .await?
                    .ok_or_else(|| FxError::Unavailable("no rates yet".into()))?;
                self.read("refreshed", &s, now);
                Ok(s)
            }
        }
    }

    /// 1 `base` = rate `quote`, cross-computed: `rates[quote] / rates[base]`.
    pub async fn rate(&self, base: &str, quote: &str, now: i64) -> Result<FxRate, FxError> {
        let s = self.snapshot(now).await?;
        cross(&s, base, quote)
    }
}

/// Gauge: hours since the stored rates were fetched. Returned as a builder so callers can add a group.
fn age(s: &Snapshot, now: i64) -> Emf {
    Emf::new().group(&[&[]]).metric(
        "FxRateAgeHours",
        ((now - s.fetched_at).max(0) as f64) / 3600.0,
        Unit::None,
    )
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

    fn results(lines: &[serde_json::Value], name: &str) -> Vec<String> {
        adventure_sketch_metrics::find(lines, name)
            .iter()
            .map(|(_, l)| l["Result"].as_str().unwrap_or("").to_string())
            .collect()
    }

    #[tokio::test]
    async fn emits_metrics_for_refresh_and_reads() {
        adventure_sketch_metrics::capture_start();
        let s = server(
            ResponseTemplate::new(200).set_body_json(body(1_800_000_000)),
            1,
        )
        .await;
        let f = svc(&s.uri(), Arc::default());
        f.rate("USD", "EUR", 1_800_000_100).await.unwrap(); // miss: on-demand fetch
        f.rate("USD", "EUR", 1_800_000_100 + 7200).await.unwrap(); // cache hit, 2 h old
        let lines = adventure_sketch_metrics::capture_take();
        assert_eq!(results(&lines, "FxRefresh"), ["updated"]);
        assert_eq!(
            adventure_sketch_metrics::find(&lines, "FxOnDemandFetches").len(),
            1
        );
        assert_eq!(
            adventure_sketch_metrics::find(&lines, "FxSourceLatencyMs").len(),
            1
        );
        assert_eq!(results(&lines, "FxReads"), ["refreshed", "cache"]);
        let ages: Vec<f64> = adventure_sketch_metrics::find(&lines, "FxRateAgeHours")
            .iter()
            .map(|x| x.0)
            .collect();
        assert!((ages.last().unwrap() - 2.0).abs() < 0.01, "{ages:?}");
    }

    #[tokio::test]
    async fn emits_error_and_stale_fallback() {
        let old = Snapshot {
            base: "USD".into(),
            as_of: "2027-01-10".into(),
            rates: [("USD".into(), 1.0), ("EUR".into(), 0.8)].into(),
            fetched_at: 1000,
        };
        let s = server(ResponseTemplate::new(503), 1).await;
        let f = svc(&s.uri(), Arc::new(MemoryFxStore::with(old)));
        adventure_sketch_metrics::capture_start();
        f.rate("USD", "EUR", 1000 + STALE_SECS + 10).await.unwrap();
        let lines = adventure_sketch_metrics::capture_take();
        assert_eq!(results(&lines, "FxRefresh"), ["error"]);
        assert_eq!(results(&lines, "FxReads"), ["stale_fallback"]);
        assert!(adventure_sketch_metrics::find(&lines, "FxRateAgeHours")[0].0 > 24.0);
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
