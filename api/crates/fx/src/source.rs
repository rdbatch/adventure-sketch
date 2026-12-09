//! open.er-api.com client: `GET {base_url}/latest/USD`, one call per refresh.
use crate::{FxError, RatesSource, Snapshot};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::time::Duration;

const MAX_BODY: usize = 1024 * 1024;

pub struct ErApiSource {
    client: reqwest::Client,
    url: String,
}

#[derive(Deserialize)]
struct ErApiResponse {
    result: String,
    base_code: Option<String>,
    time_last_update_unix: Option<i64>,
    rates: Option<BTreeMap<String, f64>>,
}

impl ErApiSource {
    pub fn new(base_url: &str) -> Result<Self, FxError> {
        let client = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("adventure-sketch-fx/0.1")
            .build()
            .map_err(|e| FxError::Source(e.to_string()))?;
        Ok(Self {
            client,
            url: format!("{}/latest/USD", base_url.trim_end_matches('/')),
        })
    }
}

pub fn parse(body: &[u8]) -> Result<Snapshot, FxError> {
    let r: ErApiResponse =
        serde_json::from_slice(body).map_err(|e| FxError::Source(format!("bad json: {e}")))?;
    if r.result != "success" {
        return Err(FxError::Source(format!("result={}", r.result)));
    }
    let base = r.base_code.unwrap_or_else(|| "USD".into());
    let ts = r
        .time_last_update_unix
        .ok_or_else(|| FxError::Source("no update time".into()))?;
    let as_of = chrono::DateTime::from_timestamp(ts, 0)
        .ok_or_else(|| FxError::Source("bad update time".into()))?
        .format("%Y-%m-%d")
        .to_string();
    let rates: BTreeMap<String, f64> = r
        .rates
        .unwrap_or_default()
        .into_iter()
        .filter(|(k, v)| k.len() == 3 && v.is_finite() && *v > 0.0)
        .collect();
    if !rates.contains_key(&base) || rates.len() < 2 {
        return Err(FxError::Source("rates missing base or too few".into()));
    }
    Ok(Snapshot {
        base,
        as_of,
        rates,
        fetched_at: 0,
    })
}

#[async_trait::async_trait]
impl RatesSource for ErApiSource {
    async fn fetch(&self) -> Result<Snapshot, FxError> {
        let mut resp = self
            .client
            .get(&self.url)
            .send()
            .await
            .map_err(|e| FxError::Source(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(FxError::Source(format!("http {}", resp.status())));
        }
        let mut body = Vec::new();
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| FxError::Source(e.to_string()))?
        {
            body.extend_from_slice(&chunk);
            if body.len() > MAX_BODY {
                return Err(FxError::Source("response too large".into()));
            }
        }
        parse(&body)
    }
}
