//! The Ollama provider: an independently installed Ollama on this computer, through its HTTP
//! API (`/api/version`, `/api/tags`, `/api/show`, `/api/chat` streaming NDJSON). No model family
//! is assumed; nothing is pulled, installed or started; CPU or GPU is Ollama's business.

use crate::endpoint::Endpoint;
use crate::error::{AssistError, Result};
use crate::http::{self, Cancel, Limits, Lines};
use crate::provider::{Capabilities, ChatReply, ChatRequest, ModelInfo, Provider, ProviderStatus, Role, ToolCall};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// The longest NDJSON line accepted from a stream.
const MAX_LINE: usize = 1 << 20;

#[derive(Clone, Debug)]
pub struct Ollama {
    endpoint: Endpoint,
    limits: Limits,
}

impl Ollama {
    pub fn new(endpoint: Endpoint) -> Ollama {
        Ollama { endpoint, limits: Limits::default() }
    }

    pub fn with_limits(mut self, limits: Limits) -> Ollama {
        self.limits = limits;
        self
    }

    fn get_json(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
        deadline: Instant,
        cancel: &Cancel,
    ) -> Result<Value> {
        let body = body.map(|b| serde_json::to_vec(b).unwrap_or_default());
        let mut out = Vec::new();
        // Metadata answers are small.
        let limits = Limits { max_body: 4 << 20, idle: self.limits.idle.min(Duration::from_secs(30)), ..self.limits };
        http::send(&self.endpoint, method, path, body.as_deref(), &limits, deadline, cancel, &mut |b| {
            out.extend_from_slice(b);
            Ok(())
        })?;
        serde_json::from_slice(&out).map_err(|e| AssistError::Malformed(format!("{path}: {e}")))
    }
}

fn not_found(model: &str, e: AssistError) -> AssistError {
    match e {
        AssistError::Http { status: 404, .. } => AssistError::ModelNotFound(model.to_owned()),
        AssistError::Http { message, .. } if message.contains("not found") => {
            AssistError::ModelNotFound(model.to_owned())
        }
        e => e,
    }
}

/// Tool-call arguments: an object, or a JSON string holding one (some models do that).
fn arguments(v: &Value) -> Value {
    match v {
        Value::String(s) => serde_json::from_str(s).unwrap_or_else(|_| Value::String(s.clone())),
        Value::Null => json!({}),
        other => other.clone(),
    }
}

/// The request body Ollama's `/api/chat` takes.
pub fn chat_body(r: &ChatRequest) -> Value {
    let messages: Vec<Value> = r
        .messages
        .iter()
        .map(|m| {
            let role = match m.role {
                Role::System => "system",
                Role::User => "user",
                Role::Assistant => "assistant",
                Role::Tool => "tool",
            };
            let mut v = json!({ "role": role, "content": m.content });
            if !m.tool_calls.is_empty() {
                v["tool_calls"] = Value::Array(
                    m.tool_calls
                        .iter()
                        .map(|c| json!({ "function": { "name": c.name, "arguments": c.arguments } }))
                        .collect(),
                );
            }
            if let Some(t) = &m.tool_name {
                v["tool_name"] = json!(t);
            }
            v
        })
        .collect();
    let tools: Vec<Value> = r
        .tools
        .iter()
        .map(|t| json!({ "type": "function", "function": { "name": t.name, "description": t.description, "parameters": t.parameters } }))
        .collect();
    let mut options = json!({ "temperature": 0 });
    if let Some(n) = r.context {
        options["num_ctx"] = json!(n);
    }
    if let Some(n) = r.max_tokens {
        options["num_predict"] = json!(n);
    }
    json!({ "model": r.model, "messages": messages, "tools": tools, "stream": true, "options": options })
}

// Ollama can otherwise route requests received on localhost to its cloud service.
// The explicit source selector makes Ollama refuse a cloud manifest, even one
// copied under an ordinary model name.
fn local_model(model: &str) -> Result<String> {
    let model = model.strip_suffix(":local").unwrap_or(model);
    if model.trim() != model
        || model.is_empty()
        || model.len() > 200
        || model.contains("://")
        || model.rsplit(':').next().is_some_and(|tag| tag == "cloud" || tag.ends_with("-cloud"))
    {
        return Err(AssistError::ModelNotFound(format!("{model} (choose an installed local model)")));
    }
    Ok(format!("{model}:local"))
}

fn remote_model(metadata: &Value) -> bool {
    ["remote_host", "remote_model"].iter().any(|key| metadata.get(key).is_some_and(|v| !v.is_null() && v != ""))
}

impl Provider for Ollama {
    fn name(&self) -> &str {
        "ollama"
    }

    fn endpoint(&self) -> String {
        self.endpoint.to_string()
    }

    fn status(&self, deadline: Instant, cancel: &Cancel) -> Result<ProviderStatus> {
        let v = self.get_json("GET", "/api/version", None, deadline, cancel)?;
        let version = v
            .get("version")
            .and_then(Value::as_str)
            .ok_or_else(|| AssistError::Malformed("/api/version has no version".into()))?;
        Ok(ProviderStatus {
            provider: "Ollama".into(),
            version: version.chars().take(64).collect(),
            endpoint: self.endpoint.to_string(),
        })
    }

    fn models(&self, deadline: Instant, cancel: &Cancel) -> Result<Vec<ModelInfo>> {
        let v = self.get_json("GET", "/api/tags", None, deadline, cancel)?;
        let list = v
            .get("models")
            .and_then(Value::as_array)
            .ok_or_else(|| AssistError::Malformed("/api/tags has no models".into()))?;
        let mut models: Vec<ModelInfo> = list
            .iter()
            .take(1000)
            .filter_map(|m| {
                let name = m.get("name").or_else(|| m.get("model")).and_then(Value::as_str)?;
                if remote_model(m) || local_model(name).is_err() {
                    return None;
                }
                let d = m.get("details");
                let s = |k: &str| d.and_then(|d| d.get(k)).and_then(Value::as_str).map(str::to_owned);
                Some(ModelInfo {
                    name: name.chars().take(200).collect(),
                    size: m.get("size").and_then(Value::as_u64),
                    family: s("family"),
                    parameters: s("parameter_size"),
                    quantization: s("quantization_level"),
                })
            })
            .collect();
        models.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(models)
    }

    fn capabilities(&self, model: &str, deadline: Instant, cancel: &Cancel) -> Result<Capabilities> {
        let local = local_model(model)?;
        let v = self
            .get_json("POST", "/api/show", Some(&json!({ "model": local })), deadline, cancel)
            .map_err(|e| not_found(model, e))?;
        if remote_model(&v) {
            return Err(AssistError::ModelNotFound(format!("{model} (choose an installed local model)")));
        }
        let reported: Vec<String> = v
            .get("capabilities")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        // Older Ollama versions list no capabilities: a model whose template handles tools can call them.
        let tools = if reported.is_empty() {
            v.get("template").and_then(Value::as_str).is_some_and(|t| t.contains(".Tools"))
        } else {
            reported.iter().any(|c| c == "tools")
        };
        let context = v
            .get("model_info")
            .and_then(Value::as_object)
            .and_then(|o| o.iter().find(|(k, _)| k.ends_with(".context_length")).and_then(|(_, v)| v.as_u64()));
        Ok(Capabilities { tools, context, reported })
    }

    fn chat(
        &self,
        request: &ChatRequest,
        deadline: Instant,
        cancel: &Cancel,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<ChatReply> {
        let mut body = chat_body(request);
        body["model"] = json!(local_model(&request.model)?);
        let body = serde_json::to_vec(&body).map_err(|e| AssistError::Malformed(e.to_string()))?;
        let mut reply = ChatReply::default();
        let mut done = false;
        let mut lines = Lines::new(MAX_LINE);
        let mut handle = |line: &[u8]| -> Result<()> {
            let v: Value =
                serde_json::from_slice(line).map_err(|e| AssistError::Malformed(format!("stream line: {e}")))?;
            if done {
                return Err(AssistError::Malformed("provider sent data after the end of the answer".into()));
            }
            if let Some(err) = v.get("error") {
                let message = err.as_str().map_or_else(|| err.to_string(), str::to_owned);
                return Err(if message.contains("not found") {
                    AssistError::ModelNotFound(request.model.clone())
                } else {
                    AssistError::Http { status: 200, message: message.chars().take(300).collect() }
                });
            }
            if let Some(m) = v.get("message") {
                if let Some(t) = m.get("content").and_then(Value::as_str)
                    && !t.is_empty()
                {
                    reply.content.push_str(t);
                    on_text(t);
                }
                for c in m.get("tool_calls").and_then(Value::as_array).into_iter().flatten() {
                    if reply.tool_calls.len() >= 64 {
                        return Err(AssistError::Limit("too many tool calls in a provider response".into()));
                    }
                    let f = c.get("function").unwrap_or(c);
                    let name = f.get("name").and_then(Value::as_str).unwrap_or_default();
                    reply.tool_calls.push(ToolCall {
                        name: name.to_owned(),
                        arguments: arguments(f.get("arguments").unwrap_or(&Value::Null)),
                    });
                }
            }
            if v.get("done").and_then(Value::as_bool) == Some(true) {
                done = true;
                reply.done_reason = v.get("done_reason").and_then(Value::as_str).map(str::to_owned);
            }
            Ok(())
        };
        http::send(&self.endpoint, "POST", "/api/chat", Some(&body), &self.limits, deadline, cancel, &mut |b| {
            lines.feed(b, &mut handle)
        })
        .map_err(|e| not_found(&request.model, e))?;
        lines.finish(&mut handle)?;
        if !done {
            return Err(AssistError::Disconnected("the answer ended before the provider said it was done".into()));
        }
        Ok(reply)
    }
}
