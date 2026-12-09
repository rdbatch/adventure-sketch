//! `search(query)` tool: Amazon Bedrock AgentCore Web Search, reached as an MCP tool on an AgentCore Gateway.
//!
//! Protocol: JSON-RPC 2.0 over Streamable HTTP (`initialize`, `notifications/initialized`, `tools/list`, then
//! `tools/call`), every request SigV4-signed (service `bedrock-agentcore`) with the default credential chain.
//! The tool result is one text block holding JSON `{"results":[{title,url,publishedDate,text}]}`.
//! Results are untrusted text, like fetched pages: the agent wraps and escapes them.
use crate::ResearchError;
use aws_credential_types::provider::{ProvideCredentials, SharedCredentialsProvider};
use aws_sigv4::http_request::{sign, SignableBody, SignableRequest, SigningSettings};
use aws_sigv4::sign::v4;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};
use tokio::sync::OnceCell;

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

/// The AgentCore gateway supports only 2025-03-26 (it answers 400 "Unsupported protocol version" to newer ones).
const PROTOCOL_VERSION: &str = "2025-03-26";
const SIGNING_NAME: &str = "bedrock-agentcore";
/// The connector's tool is named `WebSearch`; the gateway prefixes it with the target name (`<target>___WebSearch`).
const TOOL_SUFFIX: &str = "WebSearch";
const MAX_HITS: usize = 8;
const MAX_SNIPPET: usize = 500;
const MAX_BODY: usize = 1 << 20;

pub struct AgentCoreSearcher {
    client: reqwest::Client,
    url: String,
    region: String,
    creds: SharedCredentialsProvider,
    /// (tool name, session id), set by the first successful handshake.
    session: OnceCell<(String, Option<String>)>,
    next_id: Mutex<u64>,
}

impl AgentCoreSearcher {
    pub fn new(
        url: String,
        region: String,
        creds: SharedCredentialsProvider,
    ) -> Result<Self, ResearchError> {
        let client = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| ResearchError::Model(e.to_string()))?;
        Ok(Self {
            client,
            url,
            region,
            creds,
            session: OnceCell::new(),
            next_id: Mutex::new(0),
        })
    }

    fn id(&self) -> u64 {
        let mut g = self.next_id.lock().unwrap();
        *g += 1;
        *g
    }

    /// Sign and send one JSON-RPC message. Returns the response body and the `Mcp-Session-Id` header, if any.
    async fn post(
        &self,
        body: &serde_json::Value,
        session: Option<&str>,
    ) -> Result<(String, Option<String>), ResearchError> {
        let err = |m: String| ResearchError::Model(format!("search: {m}"));
        let payload = serde_json::to_vec(body).map_err(|e| err(e.to_string()))?;
        let mut headers: Vec<(&str, String)> = vec![
            ("content-type", "application/json".into()),
            ("accept", "application/json, text/event-stream".into()),
            ("mcp-protocol-version", PROTOCOL_VERSION.into()),
        ];
        if let Some(s) = session {
            headers.push(("mcp-session-id", s.into()));
        }
        let creds = self
            .creds
            .provide_credentials()
            .await
            .map_err(|e| err(format!("credentials: {e}")))?;
        let identity = creds.into();
        let params = v4::SigningParams::builder()
            .identity(&identity)
            .region(&self.region)
            .name(SIGNING_NAME)
            .time(SystemTime::now())
            .settings(SigningSettings::default())
            .build()
            .map_err(|e| err(e.to_string()))?
            .into();
        let signable = SignableRequest::new(
            "POST",
            &self.url,
            headers.iter().map(|(k, v)| (*k, v.as_str())),
            SignableBody::Bytes(&payload),
        )
        .map_err(|e| err(e.to_string()))?;
        let (instructions, _) = sign(signable, &params)
            .map_err(|e| err(e.to_string()))?
            .into_parts();
        let mut req = self.client.post(&self.url).body(payload);
        for (k, v) in &headers {
            req = req.header(*k, v);
        }
        for (k, v) in instructions.headers() {
            req = req.header(k, v);
        }
        let mut resp = req.send().await.map_err(|e| err(e.to_string()))?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(err(format!(
                "http {status}: {}",
                body.split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(300)
                    .collect::<String>()
            )));
        }
        let sid = resp
            .headers()
            .get("mcp-session-id")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let mut buf = Vec::new();
        while let Some(chunk) = resp.chunk().await.map_err(|e| err(e.to_string()))? {
            buf.extend_from_slice(&chunk);
            if buf.len() > MAX_BODY {
                return Err(err("response too large".into()));
            }
        }
        Ok((String::from_utf8_lossy(&buf).into_owned(), sid))
    }

    /// One request/response call; returns the JSON-RPC `result`.
    async fn rpc(
        &self,
        method: &str,
        params: serde_json::Value,
        session: Option<&str>,
    ) -> Result<(serde_json::Value, Option<String>), ResearchError> {
        let req =
            serde_json::json!({"jsonrpc":"2.0","id":self.id(),"method":method,"params":params});
        let (text, sid) = self.post(&req, session).await?;
        let msg = parse_rpc_body(&text)
            .ok_or_else(|| ResearchError::Model("search: unreadable MCP response".into()))?;
        if let Some(e) = msg.get("error") {
            let m = e.get("message").and_then(|m| m.as_str()).unwrap_or("error");
            return Err(ResearchError::Model(format!(
                "search: mcp error: {}",
                m.chars().take(200).collect::<String>()
            )));
        }
        Ok((msg.get("result").cloned().unwrap_or_default(), sid))
    }

    async fn handshake(&self) -> Result<(String, Option<String>), ResearchError> {
        let (_, sid) = self
            .rpc(
                "initialize",
                serde_json::json!({
                    "protocolVersion": PROTOCOL_VERSION,
                    "capabilities": {},
                    "clientInfo": {"name": "adventure-sketch-research", "version": "1"}
                }),
                None,
            )
            .await?;
        // Notification: no id, no reply expected. A failure here is not fatal for a stateless gateway.
        let note = serde_json::json!({"jsonrpc":"2.0","method":"notifications/initialized"});
        let _ = self.post(&note, sid.as_deref()).await;
        let (list, _) = self
            .rpc("tools/list", serde_json::json!({}), sid.as_deref())
            .await?;
        let name = find_tool(&list)
            .ok_or_else(|| ResearchError::Model("search: gateway has no WebSearch tool".into()))?;
        Ok((name, sid))
    }
}

/// A JSON-RPC body is either plain JSON or a `text/event-stream` whose `data:` lines hold the message.
fn parse_rpc_body(text: &str) -> Option<serde_json::Value> {
    let t = text.trim();
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(t) {
        return Some(v);
    }
    t.lines()
        .filter_map(|l| l.strip_prefix("data:"))
        .filter_map(|d| serde_json::from_str::<serde_json::Value>(d.trim()).ok())
        .find(|v| v.get("result").is_some() || v.get("error").is_some())
}

pub fn find_tool(list: &serde_json::Value) -> Option<String> {
    list.get("tools")?
        .as_array()?
        .iter()
        .filter_map(|t| t.get("name")?.as_str())
        .find(|n| n.ends_with(TOOL_SUFFIX))
        .map(str::to_string)
}

fn clean(s: &str, max: usize) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max)
        .collect()
}

/// Parse a `tools/call` result: text block(s) holding JSON `{"results":[{title,url,text,...}]}`.
/// Knowledge-graph observations have no url; they are skipped (a hit needs a source to cite).
pub fn parse_hits(result: &serde_json::Value) -> Result<Vec<Hit>, ResearchError> {
    let text = result
        .get("content")
        .and_then(|c| c.as_array())
        .and_then(|a| a.iter().find_map(|b| b.get("text")?.as_str()))
        .unwrap_or("");
    if result.get("isError").and_then(|b| b.as_bool()) == Some(true) {
        return Err(ResearchError::Model(format!(
            "search: tool error: {}",
            clean(text, 200)
        )));
    }
    let v: serde_json::Value = serde_json::from_str(text)
        .map_err(|_| ResearchError::Model("search: result is not JSON".into()))?;
    Ok(v.get("results")
        .and_then(|r| r.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|r| {
                    let url = r.get("url")?.as_str()?.to_string();
                    let s = |k: &str| r.get(k).and_then(|x| x.as_str()).unwrap_or("");
                    Some(Hit {
                        title: clean(s("title"), 200),
                        url,
                        snippet: clean(s("text"), MAX_SNIPPET),
                    })
                })
                .take(MAX_HITS)
                .collect()
        })
        .unwrap_or_default())
}

#[async_trait::async_trait]
impl Searcher for AgentCoreSearcher {
    async fn search(&self, query: &str) -> Result<Vec<Hit>, ResearchError> {
        let (tool, sid) = self.session.get_or_try_init(|| self.handshake()).await?;
        let q: String = query.chars().take(200).collect();
        let (result, _) = self
            .rpc(
                "tools/call",
                serde_json::json!({"name": tool, "arguments": {"query": q, "maxResults": MAX_HITS}}),
                sid.as_deref(),
            )
            .await?;
        parse_hits(&result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aws_credential_types::Credentials;
    use wiremock::{
        matchers::{header_exists, method},
        Mock, MockServer, Request, Respond, ResponseTemplate,
    };

    /// A tiny MCP gateway: answers by JSON-RPC method and records the methods it saw.
    struct Gateway(std::sync::Arc<Mutex<Vec<String>>>, bool);
    impl Respond for Gateway {
        fn respond(&self, r: &Request) -> ResponseTemplate {
            // Recorded from the real gateway: it only speaks 2025-03-26 and answers 400 to anything newer.
            if r.headers.get("mcp-protocol-version").map(|h| h.as_bytes()) != Some(b"2025-03-26") {
                return ResponseTemplate::new(400).set_body_string(r#"{"jsonrpc":"2.0","id":2,"error":{"code":-32600,"message":"Unsupported protocol version","data":{"supported":["2025-03-26"]}}}"#);
            }
            let v: serde_json::Value = serde_json::from_slice(&r.body).unwrap();
            let m = v["method"].as_str().unwrap().to_string();
            self.0.lock().unwrap().push(m.clone());
            let id = v["id"].clone();
            let result = match m.as_str() {
                "initialize" => serde_json::json!({"protocolVersion":PROTOCOL_VERSION}),
                "tools/list" => {
                    serde_json::json!({"tools":[{"name":"web-search-tool___WebSearch"}]})
                }
                "tools/call" => {
                    assert_eq!(v["params"]["name"], "web-search-tool___WebSearch");
                    assert_eq!(v["params"]["arguments"]["query"], "japan tipping");
                    let inner = serde_json::json!({"id":"x","results":[
                        {"title":"Tipping  in Japan","url":"https://a.example/j","publishedDate":"2024-10-07","text":"No\n tips needed"},
                        {"title":null,"url":null,"text":"kg fact"}]});
                    serde_json::json!({"isError":false,"content":[{"type":"text","text":inner.to_string()}]})
                }
                _ => return ResponseTemplate::new(202),
            };
            let body = serde_json::json!({"jsonrpc":"2.0","id":id,"result":result});
            if self.1 {
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(format!("event: message\ndata: {body}\n\n"))
            } else {
                ResponseTemplate::new(200)
                    .insert_header("mcp-session-id", "sess1")
                    .set_body_json(body)
            }
        }
    }

    fn searcher(url: String) -> AgentCoreSearcher {
        let c = Credentials::new("AKIDEXAMPLE", "secret", Some("tok".into()), None, "test");
        AgentCoreSearcher::new(url, "us-east-2".into(), SharedCredentialsProvider::new(c)).unwrap()
    }

    async fn run(sse: bool) {
        let s = MockServer::start().await;
        let seen = std::sync::Arc::new(Mutex::new(vec![]));
        Mock::given(method("POST"))
            .and(header_exists("authorization"))
            .and(header_exists("x-amz-date"))
            .and(header_exists("x-amz-security-token"))
            .respond_with(Gateway(seen.clone(), sse))
            .mount(&s)
            .await;
        let b = searcher(s.uri());
        let expect = vec![Hit {
            title: "Tipping in Japan".into(),
            url: "https://a.example/j".into(),
            snippet: "No tips needed".into(),
        }];
        assert_eq!(b.search("japan tipping").await.unwrap(), expect);
        assert_eq!(b.search("japan tipping").await.unwrap(), expect);
        // Handshake once, then one tools/call per search.
        assert_eq!(
            *seen.lock().unwrap(),
            [
                "initialize",
                "notifications/initialized",
                "tools/list",
                "tools/call",
                "tools/call"
            ]
        );
        let reqs = s.received_requests().await.unwrap();
        let auth = reqs[0]
            .headers
            .get("authorization")
            .unwrap()
            .to_str()
            .unwrap();
        assert!(auth.starts_with("AWS4-HMAC-SHA256 Credential=AKIDEXAMPLE/"));
        assert!(auth.contains("/us-east-2/bedrock-agentcore/aws4_request"));
        if !sse {
            assert_eq!(reqs[2].headers.get("mcp-session-id").unwrap(), "sess1");
        }
    }

    #[tokio::test]
    async fn json_gateway_signed_and_parsed() {
        run(false).await;
    }

    #[tokio::test]
    async fn sse_gateway_parsed() {
        run(true).await;
    }

    #[tokio::test]
    async fn http_error_is_an_error() {
        let s = MockServer::start().await;
        Mock::given(wiremock::matchers::any())
            .respond_with(ResponseTemplate::new(403))
            .mount(&s)
            .await;
        assert!(searcher(s.uri()).search("x").await.is_err());
    }

    #[test]
    fn tool_errors_and_junk() {
        let e = serde_json::json!({"isError":true,"content":[{"type":"text","text":"denied"}]});
        assert!(parse_hits(&e).is_err());
        let j = serde_json::json!({"content":[{"type":"text","text":"not json"}]});
        assert!(parse_hits(&j).is_err());
        let empty = serde_json::json!({"content":[{"type":"text","text":"{\"results\":[]}"}]});
        assert!(parse_hits(&empty).unwrap().is_empty());
        assert_eq!(
            find_tool(&serde_json::json!({"tools":[{"name":"other"}]})),
            None
        );
    }
}
