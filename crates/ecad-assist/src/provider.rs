//! The minimal provider interface (architecture 11.6): find out what the provider is and which
//! models it has, then send a conversation with a tool catalogue and receive text (streamed) and
//! tool calls. Nothing here knows about Electric Studio's model or registry; providers know
//! nothing about engineering.

use crate::error::Result;
use crate::http::Cancel;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Instant;

/// What answers at the endpoint.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProviderStatus {
    pub provider: String,
    pub version: String,
    pub endpoint: String,
}

/// A model the provider has installed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelInfo {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parameters: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quantization: Option<String>,
}

/// What a model can do, as the provider reports it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Capabilities {
    /// It can call tools (required: the assistant reads the project only through tool calls).
    pub tools: bool,
    /// Its context window in tokens, when reported.
    pub context: Option<u64>,
    /// Every capability the provider listed, verbatim.
    pub reported: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

/// A tool call the model asked for: a name and arguments, both untrusted.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    pub name: String,
    pub arguments: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Message {
    pub role: Role,
    pub content: String,
    /// The assistant's tool calls (assistant messages).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    /// The tool this message answers (tool messages).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
}

impl Message {
    pub fn new(role: Role, content: impl Into<String>) -> Message {
        Message { role, content: content.into(), tool_calls: Vec::new(), tool_name: None }
    }
}

/// A tool the model may call: its name, purpose and JSON-schema parameters.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ChatRequest {
    pub model: String,
    pub messages: Vec<Message>,
    pub tools: Vec<ToolSpec>,
    /// Context window to ask for, in tokens.
    pub context: Option<u64>,
    /// Upper bound on generated tokens.
    pub max_tokens: Option<u64>,
}

/// One complete model turn.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChatReply {
    pub content: String,
    pub tool_calls: Vec<ToolCall>,
    /// Why generation ended, as reported (`stop`, `length` …).
    pub done_reason: Option<String>,
}

/// A local inference provider. Implementations are blocking and run on the assistant's worker
/// thread; every call honours the deadline and the cancel token.
pub trait Provider: Send + Sync {
    /// The provider's name (`ollama`, `mock`).
    fn name(&self) -> &str;
    /// The endpoint, for display.
    fn endpoint(&self) -> String;
    /// Whether it answers, and its version.
    fn status(&self, deadline: Instant, cancel: &Cancel) -> Result<ProviderStatus>;
    /// Installed models.
    fn models(&self, deadline: Instant, cancel: &Cancel) -> Result<Vec<ModelInfo>>;
    /// A model's capabilities.
    fn capabilities(&self, model: &str, deadline: Instant, cancel: &Cancel) -> Result<Capabilities>;
    /// Run one turn, streaming text to `on_text`.
    fn chat(
        &self,
        request: &ChatRequest,
        deadline: Instant,
        cancel: &Cancel,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<ChatReply>;
}
