//! Tool-use conversation types, the `Llm` trait, and the Amazon Bedrock Converse implementation.
use crate::ResearchError;
use aws_sdk_bedrockruntime::types as b;
use aws_smithy_types::Document;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub enum Role {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Text(String),
    ToolUse {
        id: String,
        name: String,
        input: Value,
    },
    ToolResult {
        id: String,
        text: String,
        is_error: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub role: Role,
    pub content: Vec<Block>,
}

#[derive(Debug, Clone)]
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub schema: Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    ToolUse,
    EndTurn,
    MaxTokens,
    Other,
}

#[derive(Debug, Clone)]
pub struct LlmResponse {
    pub content: Vec<Block>,
    pub stop: Stop,
    pub input_tokens: u32,
    pub output_tokens: u32,
}

#[async_trait::async_trait]
pub trait Llm: Send + Sync {
    async fn converse(
        &self,
        system: &str,
        messages: &[Message],
        tools: &[ToolSpec],
        max_tokens: i32,
    ) -> Result<LlmResponse, ResearchError>;
}

pub struct BedrockLlm {
    client: aws_sdk_bedrockruntime::Client,
    model_id: String,
}

impl BedrockLlm {
    /// `model_id`: an inference profile id or ARN (for example a `us.` profile), not a bare model id.
    pub fn new(client: aws_sdk_bedrockruntime::Client, model_id: String) -> Self {
        Self { client, model_id }
    }
}

pub fn to_doc(v: &Value) -> Document {
    match v {
        Value::Null => Document::Null,
        Value::Bool(x) => Document::Bool(*x),
        Value::Number(n) => {
            if let Some(i) = n.as_u64() {
                Document::Number(aws_smithy_types::Number::PosInt(i))
            } else if let Some(i) = n.as_i64() {
                Document::Number(aws_smithy_types::Number::NegInt(i))
            } else {
                Document::Number(aws_smithy_types::Number::Float(n.as_f64().unwrap_or(0.0)))
            }
        }
        Value::String(s) => Document::String(s.clone()),
        Value::Array(a) => Document::Array(a.iter().map(to_doc).collect()),
        Value::Object(o) => {
            Document::Object(o.iter().map(|(k, v)| (k.clone(), to_doc(v))).collect())
        }
    }
}

pub fn from_doc(d: &Document) -> Value {
    use aws_smithy_types::Number;
    match d {
        Document::Null => Value::Null,
        Document::Bool(x) => Value::Bool(*x),
        Document::Number(Number::PosInt(i)) => Value::from(*i),
        Document::Number(Number::NegInt(i)) => Value::from(*i),
        Document::Number(Number::Float(f)) => {
            serde_json::Number::from_f64(*f).map_or(Value::Null, Value::Number)
        }
        Document::String(s) => Value::String(s.clone()),
        Document::Array(a) => Value::Array(a.iter().map(from_doc).collect()),
        Document::Object(o) => {
            Value::Object(o.iter().map(|(k, v)| (k.clone(), from_doc(v))).collect())
        }
    }
}

fn err(e: impl std::fmt::Display) -> ResearchError {
    ResearchError::Model(e.to_string())
}

fn to_block(bl: &Block) -> Result<b::ContentBlock, ResearchError> {
    Ok(match bl {
        Block::Text(t) => b::ContentBlock::Text(t.clone()),
        Block::ToolUse { id, name, input } => b::ContentBlock::ToolUse(
            b::ToolUseBlock::builder()
                .tool_use_id(id)
                .name(name)
                .input(to_doc(input))
                .build()
                .map_err(err)?,
        ),
        Block::ToolResult { id, text, is_error } => b::ContentBlock::ToolResult(
            b::ToolResultBlock::builder()
                .tool_use_id(id)
                .content(b::ToolResultContentBlock::Text(text.clone()))
                .status(if *is_error {
                    b::ToolResultStatus::Error
                } else {
                    b::ToolResultStatus::Success
                })
                .build()
                .map_err(err)?,
        ),
    })
}

/// Keeps text and toolUse blocks. Reasoning blocks (Amazon Ergo-1.0 is a reasoning model) and anything else are dropped.
fn from_blocks(blocks: &[b::ContentBlock]) -> Vec<Block> {
    blocks
        .iter()
        .filter_map(|c| match c {
            b::ContentBlock::Text(t) => Some(Block::Text(t.clone())),
            b::ContentBlock::ToolUse(u) => Some(Block::ToolUse {
                id: u.tool_use_id().into(),
                name: u.name().into(),
                input: from_doc(u.input()),
            }),
            _ => None,
        })
        .collect()
}

#[async_trait::async_trait]
impl Llm for BedrockLlm {
    async fn converse(
        &self,
        system: &str,
        messages: &[Message],
        tools: &[ToolSpec],
        max_tokens: i32,
    ) -> Result<LlmResponse, ResearchError> {
        let mut msgs = Vec::new();
        for m in messages {
            let role = if m.role == Role::User {
                b::ConversationRole::User
            } else {
                b::ConversationRole::Assistant
            };
            let blocks = m
                .content
                .iter()
                .map(to_block)
                .collect::<Result<Vec<_>, _>>()?;
            msgs.push(
                b::Message::builder()
                    .role(role)
                    .set_content(Some(blocks))
                    .build()
                    .map_err(err)?,
            );
        }
        let mut tc = b::ToolConfiguration::builder();
        for t in tools {
            let spec = b::ToolSpecification::builder()
                .name(t.name)
                .description(t.description)
                .input_schema(b::ToolInputSchema::Json(to_doc(&t.schema)))
                .build()
                .map_err(err)?;
            tc = tc.tools(b::Tool::ToolSpec(spec));
        }
        let out = self
            .client
            .converse()
            .model_id(&self.model_id)
            .system(b::SystemContentBlock::Text(system.to_string()))
            .set_messages(Some(msgs))
            .tool_config(tc.build().map_err(err)?)
            .inference_config(
                b::InferenceConfiguration::builder()
                    .max_tokens(max_tokens)
                    .build(),
            )
            .send()
            .await
            .map_err(|e| err(aws_smithy_types::error::display::DisplayErrorContext(e)))?;
        let content = match out.output() {
            Some(b::ConverseOutput::Message(m)) => from_blocks(m.content()),
            _ => Vec::new(),
        };
        let stop = match out.stop_reason() {
            b::StopReason::ToolUse => Stop::ToolUse,
            b::StopReason::EndTurn => Stop::EndTurn,
            b::StopReason::MaxTokens => Stop::MaxTokens,
            _ => Stop::Other,
        };
        let (i, o) = out.usage().map_or((0, 0), |u| {
            // Some models report cached prompt tokens apart from `inputTokens` (live Ergo runs showed
            // `inputTokens` of 16-24 for long conversations). Count the larger reading so budgets hold.
            let cached = u.cache_read_input_tokens().unwrap_or(0)
                + u.cache_write_input_tokens().unwrap_or(0);
            let input = (u.input_tokens() + cached).max(u.total_tokens() - u.output_tokens());
            (input.max(0) as u32, u.output_tokens().max(0) as u32)
        });
        Ok(LlmResponse {
            content,
            stop,
            input_tokens: i,
            output_tokens: o,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reasoning_blocks_are_skipped() {
        let reasoning = b::ContentBlock::ReasoningContent(b::ReasoningContentBlock::ReasoningText(
            b::ReasoningTextBlock::builder()
                .text("thinking about payments")
                .build()
                .unwrap(),
        ));
        let redacted = b::ContentBlock::ReasoningContent(
            b::ReasoningContentBlock::RedactedContent(aws_smithy_types::Blob::new(b"x".to_vec())),
        );
        let tool = b::ContentBlock::ToolUse(
            b::ToolUseBlock::builder()
                .tool_use_id("t1")
                .name("search")
                .input(to_doc(&serde_json::json!({"query": "cash in Japan"})))
                .build()
                .unwrap(),
        );
        let got = from_blocks(&[
            reasoning,
            b::ContentBlock::Text("hello".into()),
            redacted,
            tool,
        ]);
        assert_eq!(
            got,
            vec![
                Block::Text("hello".into()),
                Block::ToolUse {
                    id: "t1".into(),
                    name: "search".into(),
                    input: serde_json::json!({"query": "cash in Japan"}),
                },
            ]
        );
    }
    #[test]
    fn document_roundtrip() {
        let v = serde_json::json!({"a":[1,-2,1.5,"x",null,true],"b":{"c":"d"}});
        assert_eq!(from_doc(&to_doc(&v)), v);
    }
}
