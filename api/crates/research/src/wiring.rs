//! Build the real researcher from environment. Shared by the `research` Lambda and local `bedrock` mode.
use crate::agent::Usage;
use crate::agent::{AgentConfig, AgentResearcher};
use crate::briefing::{AgentSections, JobKey, SectionResearcher};
use crate::llm::BedrockLlm;
use crate::search::AgentCoreSearcher;
use crate::sections::{Job, JobResult};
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
    match build_agent(conf, AgentConfig::default()) {
        Ok((a, _)) => Arc::new(a),
        Err(e) => Arc::new(Unconfigured(e)),
    }
}

/// Caps of one briefing job: 3 to 4 tool calls (DESIGN 8a), a smaller token budget than payments.
pub fn briefing_agent_config() -> AgentConfig {
    // Ergo counts reasoning as output: 8192 per call ran out on the 12-month weather table (dev,
    // 2026-12-08, "model stopped without a result (MaxTokens)"), so a call may use 16k.
    AgentConfig {
        max_tool_calls: 4,
        max_output_tokens: 32_000,
        max_input_tokens: 80_000,
        max_page_chars: 30_000,
        max_turns: 8,
        per_call_tokens: 16_384,
    }
}

/// `DAILY_SEARCH_CAP`: AgentCore searches per day for briefing jobs (default 300, about 2 USD).
pub fn daily_search_cap_from_env() -> u32 {
    std::env::var("DAILY_SEARCH_CAP")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(300)
}

/// The agent over Bedrock (`BEDROCK_MODEL_ID`) and the AgentCore gateway (`AGENTCORE_GATEWAY_URL`), and the model id.
pub fn build_agent(
    conf: &aws_config::SdkConfig,
    cfg: AgentConfig,
) -> Result<(AgentResearcher, String), String> {
    let model =
        std::env::var("BEDROCK_MODEL_ID").map_err(|_| "BEDROCK_MODEL_ID is not set".to_string())?;
    let url = std::env::var("AGENTCORE_GATEWAY_URL")
        .map_err(|_| "AGENTCORE_GATEWAY_URL is not set".to_string())?;
    // The gateway's MCP endpoint is `<gateway url>/mcp`; accept either form.
    let url = if url.trim_end_matches('/').ends_with("/mcp") {
        url
    } else {
        format!("{}/mcp", url.trim_end_matches('/'))
    };
    let creds = conf
        .credentials_provider()
        .ok_or_else(|| "no AWS credentials provider".to_string())?;
    let region = std::env::var("AGENTCORE_REGION")
        .ok()
        .or_else(|| conf.region().map(|r| r.to_string()))
        .unwrap_or_else(|| "us-east-2".into());
    let searcher = AgentCoreSearcher::new(url, region, creds).map_err(|e| e.to_string())?;
    Ok((
        AgentResearcher::new(
            Arc::new(BedrockLlm::new(
                aws_sdk_bedrockruntime::Client::new(conf),
                model.clone(),
            )),
            Arc::new(searcher),
            Arc::new(SafeFetcher::system()),
            cfg,
        ),
        model,
    ))
}

/// Fails every briefing job (fail soft) when Bedrock or the gateway is not configured.
pub struct UnconfiguredSections(pub String);

#[async_trait::async_trait]
impl SectionResearcher for UnconfiguredSections {
    async fn run(
        &self,
        _: &JobKey,
        _: Job,
        _: &str,
        _: Option<&str>,
    ) -> (Result<JobResult, ResearchError>, Usage) {
        (
            Err(ResearchError::NotConfigured(self.0.clone())),
            Usage::default(),
        )
    }
    fn model(&self, _: Job) -> String {
        "none".into()
    }
}

/// The AI side of briefing jobs.
pub fn build_sections(conf: &aws_config::SdkConfig) -> Arc<dyn SectionResearcher> {
    match build_agent(conf, briefing_agent_config()) {
        Ok((agent, model)) => Arc::new(AgentSections { agent, model }),
        Err(e) => Arc::new(UnconfiguredSections(e)),
    }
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
