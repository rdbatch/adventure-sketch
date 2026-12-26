//! Payment-method research for one country, cached globally in `PAY#<country>/INFO`.
//!
//! Layout (every outside system is behind a trait so tests run offline):
//! - [`validate`]: strict schema for model output (enums, length caps, unknown fields dropped).
//! - [`ssrf`]: URL/IP blocklist, DNS-pinned `fetch` tool with redirect re-checks and size/time caps.
//! - [`search`]: AgentCore Web Search MCP client (`Searcher`).
//! - [`llm`]: tool-use conversation types, `Llm` trait, Bedrock Converse implementation.
//! - [`agent`]: the bounded agent loop, prompt hardening, one retry.
//! - [`store`]: `PaymentStore` (DynamoDB + in-memory), lock via `lockUntil`, daily job cap.
//! - [`service`]: `ResearchRequester` (API side: lock + enqueue) and `Worker` (consumer side).
//! - [`local`]: in-process queue + worker for the local server.
//! - [`wiring`]: builds the real researcher from env (used by the Lambda and by local `bedrock` mode).
pub mod agent;
pub mod briefing;
pub mod extract;
pub mod llm;
pub mod local;
pub mod search;
pub mod sections;
pub mod service;
pub mod shape;
pub mod ssrf;
pub mod store;
pub mod validate;
pub mod wiring;

use serde::{Deserialize, Serialize};

/// Ready rows live 90 days (one poisoned page must not steer advice for a year); failed rows block the country
/// for one hour; pending and running rows hold the lock 15 min.
pub const READY_TTL_SECS: i64 = 90 * 24 * 3600;
pub const FAILED_TTL_SECS: i64 = 3600;
pub const LOCK_SECS: i64 = 15 * 60;
/// Extra time DynamoDB TTL waits before cleanup. Never used for logic.
pub const CLEANUP_GRACE_SECS: i64 = 30 * 24 * 3600;

pub fn now_secs() -> i64 {
    chrono::Utc::now().timestamp()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Acceptance {
    Widespread,
    Common,
    Limited,
    Rare,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CardAcceptance {
    pub visa: Acceptance,
    pub mastercard: Acceptance,
    pub amex: Acceptance,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Source {
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub title: Option<String>,
}

/// The researched content, in the shape of `PaymentInfo` minus status/researchedAt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaymentData {
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub cash_usage: Option<String>,
    pub card_acceptance: CardAcceptance,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub tips: Option<String>,
    pub sources: Vec<Source>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Pending,
    /// A worker took the job (see `PaymentStore::start_job`). The API reports it as `pending`.
    Running,
    Ready,
    Failed,
}

impl Status {
    pub fn as_str(&self) -> &'static str {
        match self {
            Status::Pending => "pending",
            Status::Running => "running",
            Status::Ready => "ready",
            Status::Failed => "failed",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "pending" => Some(Status::Pending),
            "running" => Some(Status::Running),
            "ready" => Some(Status::Ready),
            "failed" => Some(Status::Failed),
            _ => None,
        }
    }
}

/// One `PAY#<country>/INFO` row. All times are epoch seconds.
#[derive(Debug, Clone, PartialEq)]
pub struct PaymentRecord {
    pub country: String,
    pub status: Status,
    pub data: Option<PaymentData>,
    pub researched_at: Option<i64>,
    pub expires_at: i64,
    pub lock_until: Option<i64>,
    /// Owner of the lock: the id the API put in the queue message. Only this job may start or finish the row.
    pub job_id: Option<String>,
}

/// API shape (`PaymentInfo` in docs/openapi.yaml).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PaymentInfo {
    pub status: Status,
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    pub data: Option<PaymentData>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub researched_at: Option<String>,
}

impl PaymentRecord {
    /// A row past `expiresAt` is stale: readers treat it as "no row" (never rely on DynamoDB TTL).
    pub fn is_fresh(&self, now: i64) -> bool {
        self.expires_at > now
    }

    pub fn to_info(&self) -> PaymentInfo {
        PaymentInfo {
            status: if self.status == Status::Running {
                Status::Pending
            } else {
                self.status
            },
            data: if self.status == Status::Ready {
                self.data.clone()
            } else {
                None
            },
            researched_at: self
                .researched_at
                .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
                .map(|d| d.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ResearchError {
    #[error("invalid output: {0}")]
    Invalid(String),
    #[error("budget exceeded: {0}")]
    Budget(String),
    #[error("search not configured: {0}")]
    NotConfigured(String),
    #[error("model error: {0}")]
    Model(String),
    #[error("store error: {0}")]
    Store(String),
}

impl ResearchError {
    /// Short reason code for logs (no secrets, no model text).
    pub fn code(&self) -> &'static str {
        match self {
            Self::Invalid(m) => validate::reason_code(m),
            Self::Budget(_) => "budget",
            Self::NotConfigured(_) => "not_configured",
            Self::Model(_) => "model",
            Self::Store(_) => "store",
        }
    }
}

/// Produces research for a country. Implementations: [`agent::AgentResearcher`], [`service::StubResearcher`].
#[async_trait::async_trait]
pub trait Researcher: Send + Sync {
    async fn research(&self, country: &str) -> Result<PaymentData, ResearchError>;
}

/// SQS (or local channel) boundary: one message per job, `{country, jobId}`.
#[async_trait::async_trait]
pub trait JobQueue: Send + Sync {
    async fn send(&self, country: &str, job_id: &str) -> Result<(), ResearchError>;
}

pub fn valid_country_code(c: &str) -> bool {
    c.len() == 2 && c.bytes().all(|b| b.is_ascii_uppercase())
}
