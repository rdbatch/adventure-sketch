//! `search(query)` tool: Brave Search API. Key comes from Secrets Manager (`SEARCH_SECRET_ARN`),
//! as a plain string or JSON `{"apiKey": "..."}` (also accepts `key`, `api_key`).
use crate::ssrf::html_to_text;
use crate::ResearchError;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub title: String,
    pub url: String,
    pub snippet: String,
}

#[async_trait::async_trait]
pub trait Searcher: Send + Sync {
    async fn search(&self, query: &str) -> Result<Vec<Hit>, ResearchError>;
}

pub struct BraveSearcher {
    client: reqwest::Client,
    key: String,
    endpoint: String,
}

pub const BRAVE_ENDPOINT: &str = "https://api.search.brave.com/res/v1/web/search";

impl BraveSearcher {
    pub fn new(key: String) -> Result<Self, ResearchError> {
        Self::with_endpoint(key, BRAVE_ENDPOINT.into())
    }
    pub fn with_endpoint(key: String, endpoint: String) -> Result<Self, ResearchError> {
        let client = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| ResearchError::Model(e.to_string()))?;
        Ok(Self {
            client,
            key,
            endpoint,
        })
    }
}

pub fn parse_key(secret: &str) -> Option<String> {
    let s = secret.trim();
    let key = match serde_json::from_str::<serde_json::Value>(s) {
        Ok(v) if v.is_object() => ["apiKey", "key", "api_key"]
            .iter()
            .find_map(|k| v.get(k).and_then(|x| x.as_str()))
            .map(str::to_string),
        _ => Some(s.to_string()),
    };
    key.filter(|k| !k.is_empty())
}

pub fn parse_hits(v: &serde_json::Value) -> Vec<Hit> {
    v.pointer("/web/results")
        .and_then(|r| r.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|r| {
                    let url = r.get("url")?.as_str()?.to_string();
                    let f = |k: &str| html_to_text(r.get(k).and_then(|x| x.as_str()).unwrap_or(""));
                    Some(Hit {
                        title: f("title"),
                        url,
                        snippet: f("description").chars().take(500).collect(),
                    })
                })
                .take(8)
                .collect()
        })
        .unwrap_or_default()
}

#[async_trait::async_trait]
impl Searcher for BraveSearcher {
    async fn search(&self, query: &str) -> Result<Vec<Hit>, ResearchError> {
        let q: String = query.chars().take(200).collect();
        let resp = self
            .client
            .get(&self.endpoint)
            .query(&[("q", q.as_str()), ("count", "8")])
            .header("X-Subscription-Token", &self.key)
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|e| ResearchError::Model(format!("search: {e}")))?;
        if !resp.status().is_success() {
            return Err(ResearchError::Model(format!(
                "search: http {}",
                resp.status()
            )));
        }
        let v: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| ResearchError::Model(format!("search: {e}")))?;
        Ok(parse_hits(&v))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::{
        matchers::{header, query_param},
        Mock, MockServer, ResponseTemplate,
    };

    #[test]
    fn key_formats() {
        assert_eq!(parse_key(" abc\n").as_deref(), Some("abc"));
        assert_eq!(parse_key(r#"{"apiKey":"k1"}"#).as_deref(), Some("k1"));
        assert_eq!(parse_key(r#"{"other":"k1"}"#), None);
        assert_eq!(parse_key(""), None);
    }

    #[tokio::test]
    async fn parses_brave_results() {
        let s = MockServer::start().await;
        let body = serde_json::json!({"web":{"results":[{"title":"Tipping in <b>Japan</b>","url":"https://a.example/j","description":"No <strong>tips</strong> needed"}]}});
        Mock::given(header("X-Subscription-Token", "k"))
            .and(query_param("q", "japan tipping"))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&s)
            .await;
        let b = BraveSearcher::with_endpoint("k".into(), s.uri()).unwrap();
        let hits = b.search("japan tipping").await.unwrap();
        assert_eq!(
            hits,
            vec![Hit {
                title: "Tipping in Japan".into(),
                url: "https://a.example/j".into(),
                snippet: "No tips needed".into()
            }]
        );
    }

    #[tokio::test]
    async fn http_error_is_an_error() {
        let s = MockServer::start().await;
        Mock::given(wiremock::matchers::any())
            .respond_with(ResponseTemplate::new(429))
            .mount(&s)
            .await;
        assert!(BraveSearcher::with_endpoint("k".into(), s.uri())
            .unwrap()
            .search("x")
            .await
            .is_err());
    }
}
