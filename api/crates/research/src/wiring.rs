//! Build the real researcher from environment. Shared by the `research` Lambda and local `bedrock` mode.
use crate::agent::{AgentConfig, AgentResearcher};
use crate::llm::BedrockLlm;
use crate::search::AgentCoreSearcher;
use crate::service::StubResearcher;
use crate::ssrf::SafeFetcher;
use crate::{PaymentData, ResearchError, Researcher};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Stub,
    Bedrock,
}

/// `RESEARCH_MODE`: `stub` or `bedrock`. Unset means `default`.
pub fn mode_from_env(default: Mode) -> Mode {
    match std::env::var("RESEARCH_MODE").ok().as_deref() {
        Some("stub") => Mode::Stub,
        Some("bedrock") => Mode::Bedrock,
        _ => default,
    }
}

pub fn daily_cap_from_env() -> u32 {
    std::env::var("DAILY_JOB_CAP")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(20)
}

/// Fails every job with `NotConfigured`, so the row becomes `failed` (fail soft) instead of the Lambda crashing.
pub struct Unconfigured(pub String);

#[async_trait::async_trait]
impl Researcher for Unconfigured {
    async fn research(&self, _: &str) -> Result<PaymentData, ResearchError> {
        Err(ResearchError::NotConfigured(self.0.clone()))
    }
}

pub async fn build_researcher(mode: Mode, conf: &aws_config::SdkConfig) -> Arc<dyn Researcher> {
    if mode == Mode::Stub {
        return Arc::new(StubResearcher);
    }
    let Ok(model) = std::env::var("BEDROCK_MODEL_ID") else {
        return Arc::new(Unconfigured("BEDROCK_MODEL_ID is not set".into()));
    };
    let Ok(url) = std::env::var("AGENTCORE_GATEWAY_URL") else {
        return Arc::new(Unconfigured("AGENTCORE_GATEWAY_URL is not set".into()));
    };
    // The gateway's MCP endpoint is `<gateway url>/mcp`; accept either form.
    let url = if url.trim_end_matches('/').ends_with("/mcp") {
        url
    } else {
        format!("{}/mcp", url.trim_end_matches('/'))
    };
    let Some(creds) = conf.credentials_provider() else {
        return Arc::new(Unconfigured("no AWS credentials provider".into()));
    };
    let region = std::env::var("AGENTCORE_REGION")
        .ok()
        .or_else(|| conf.region().map(|r| r.to_string()))
        .unwrap_or_else(|| "us-east-2".into());
    let searcher = match AgentCoreSearcher::new(url, region, creds) {
        Ok(s) => s,
        Err(e) => return Arc::new(Unconfigured(e.to_string())),
    };
    Arc::new(AgentResearcher::new(
        Arc::new(BedrockLlm::new(
            aws_sdk_bedrockruntime::Client::new(conf),
            model,
        )),
        Arc::new(searcher),
        Arc::new(SafeFetcher::system()),
        AgentConfig::default(),
    ))
}

/// SQS sender for the API Lambda (`QUEUE_URL`).
pub struct SqsQueue {
    client: aws_sdk_sqs::Client,
    url: String,
}

impl SqsQueue {
    pub fn new(client: aws_sdk_sqs::Client, url: impl Into<String>) -> Self {
        Self {
            client,
            url: url.into(),
        }
    }
}

#[async_trait::async_trait]
impl crate::JobQueue for SqsQueue {
    async fn send(&self, country: &str, job_id: &str) -> Result<(), ResearchError> {
        self.client
            .send_message()
            .queue_url(&self.url)
            .message_body(serde_json::json!({ "country": country, "jobId": job_id }).to_string())
            .send()
            .await
            .map_err(|e| ResearchError::Store(format!("sqs: {e}")))?;
        Ok(())
    }
}
