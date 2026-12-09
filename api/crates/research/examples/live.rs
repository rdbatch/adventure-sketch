//! Live agent loop against real Bedrock + the real AgentCore gateway (in-memory store, no DynamoDB).
//!
//! ```text
//! AWS_PROFILE=<dev profile> AWS_REGION=us-east-2 BEDROCK_MODEL_ID=us.amazon.ergo-1.0 \
//! AGENTCORE_GATEWAY_URL=<gateway url from the stack> \
//!   cargo run -p adventure-sketch-research --example live -- JP AU
//! ```
//! Prints every model turn, tool call and search hit count (`TRACE=0` to silence), then the result.
use adventure_sketch_research::agent::{AgentConfig, AgentResearcher};
use adventure_sketch_research::llm::{BedrockLlm, Llm, LlmResponse, Message, ToolSpec};
use adventure_sketch_research::search::{AgentCoreSearcher, Hit, Searcher};
use adventure_sketch_research::ssrf::{FetchError, Fetcher, Page, SafeFetcher};
use adventure_sketch_research::{ResearchError, Researcher};
use std::sync::Arc;

struct TraceLlm(BedrockLlm);
#[async_trait::async_trait]
impl Llm for TraceLlm {
    async fn converse(
        &self,
        system: &str,
        messages: &[Message],
        tools: &[ToolSpec],
        max_tokens: i32,
    ) -> Result<LlmResponse, ResearchError> {
        let r = self.0.converse(system, messages, tools, max_tokens).await;
        match &r {
            Ok(x) => eprintln!(
                "[llm] stop={:?} in={} out={} blocks={:?}",
                x.stop, x.input_tokens, x.output_tokens, x.content
            ),
            Err(e) => eprintln!("[llm] error: {e}"),
        }
        r
    }
}

struct TraceSearch(AgentCoreSearcher);
#[async_trait::async_trait]
impl Searcher for TraceSearch {
    async fn search(&self, q: &str) -> Result<Vec<Hit>, ResearchError> {
        let r = self.0.search(q).await;
        match &r {
            Ok(h) => eprintln!(
                "[search] {q:?} -> {} hits {:?}",
                h.len(),
                h.iter().map(|x| x.url.as_str()).collect::<Vec<_>>()
            ),
            Err(e) => eprintln!("[search] {q:?} -> error: {e}"),
        }
        r
    }
}

struct TraceFetch(SafeFetcher);
#[async_trait::async_trait]
impl Fetcher for TraceFetch {
    async fn fetch(&self, u: &str) -> Result<Page, FetchError> {
        let r = self.0.fetch(u).await;
        match &r {
            Ok(p) => eprintln!(
                "[fetch] {u} -> ok final={} chars={}",
                p.final_url,
                p.text.chars().count()
            ),
            Err(e) => eprintln!("[fetch] {u} -> error: {e}"),
        }
        r
    }
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_max_level(tracing::Level::WARN)
        .init();
    let conf = aws_config::load_defaults(aws_config::BehaviorVersion::latest()).await;
    let model = std::env::var("BEDROCK_MODEL_ID").expect("BEDROCK_MODEL_ID");
    let url = std::env::var("AGENTCORE_GATEWAY_URL").expect("AGENTCORE_GATEWAY_URL");
    let url = if url.trim_end_matches('/').ends_with("/mcp") {
        url
    } else {
        format!("{}/mcp", url.trim_end_matches('/'))
    };
    let region = std::env::var("AGENTCORE_REGION").unwrap_or_else(|_| "us-east-2".into());
    let search = AgentCoreSearcher::new(url, region, conf.credentials_provider().unwrap()).unwrap();
    let llm = BedrockLlm::new(aws_sdk_bedrockruntime::Client::new(&conf), model);
    let r = AgentResearcher::new(
        Arc::new(TraceLlm(llm)),
        Arc::new(TraceSearch(search)),
        Arc::new(TraceFetch(SafeFetcher::system())),
        AgentConfig::default(),
    );
    let mut failed = false;
    for c in std::env::args().skip(1) {
        match r.research(&c).await {
            Ok(d) => println!("== {c} OK\n{}", serde_json::to_string_pretty(&d).unwrap()),
            Err(e) => {
                failed = true;
                println!("== {c} FAILED: {e}")
            }
        }
    }
    if failed {
        std::process::exit(1);
    }
}
