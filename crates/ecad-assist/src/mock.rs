//! A deterministic, scripted provider for tests (feature `mock`): no network, no model. A script
//! decides each turn from the request (the questions and the tool results it carries), so tests
//! can drive the assistant like a model would — call queries, answer from their results, follow
//! an injected instruction, misbehave — and inspect every request that would have been sent.
//!
//! Passing tests with it proves the assistant's plumbing, bounds and enforcement, **not** the
//! quality of any real model's answers.

use crate::error::{AssistError, Result};
use crate::http::Cancel;
use crate::provider::{Capabilities, ChatReply, ChatRequest, ModelInfo, Provider, ProviderStatus, ToolCall};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// What the scripted model does in one turn.
#[derive(Clone, Debug, Default)]
pub struct MockTurn {
    /// Text, streamed chunk by chunk.
    pub text: Vec<String>,
    pub tool_calls: Vec<ToolCall>,
    /// Pause before each chunk (and before the end).
    pub delay: Duration,
    /// Fail this turn instead.
    pub fail: Option<AssistError>,
}

impl MockTurn {
    pub fn say(text: &str) -> MockTurn {
        MockTurn { text: vec![text.to_owned()], ..MockTurn::default() }
    }

    pub fn call(name: &str, arguments: serde_json::Value) -> MockTurn {
        MockTurn { tool_calls: vec![ToolCall { name: name.into(), arguments }], ..MockTurn::default() }
    }

    pub fn calls(calls: Vec<(&str, serde_json::Value)>) -> MockTurn {
        MockTurn {
            tool_calls: calls.into_iter().map(|(n, a)| ToolCall { name: n.into(), arguments: a }).collect(),
            ..MockTurn::default()
        }
    }
}

pub type Script = Box<dyn Fn(&ChatRequest, usize) -> MockTurn + Send + Sync>;

pub struct Mock {
    pub models: Vec<ModelInfo>,
    pub tools: bool,
    available: AtomicBool,
    calls: AtomicUsize,
    script: Script,
    requests: Mutex<Vec<ChatRequest>>,
}

impl Mock {
    pub fn new(script: impl Fn(&ChatRequest, usize) -> MockTurn + Send + Sync + 'static) -> Mock {
        Mock {
            models: vec![ModelInfo {
                name: "mock:latest".into(),
                size: None,
                family: Some("mock".into()),
                parameters: None,
                quantization: None,
            }],
            tools: true,
            available: AtomicBool::new(true),
            calls: AtomicUsize::new(0),
            script: Box::new(script),
            requests: Mutex::new(Vec::new()),
        }
    }

    /// Simulate the provider stopping or coming back.
    pub fn set_available(&self, up: bool) {
        self.available.store(up, Ordering::SeqCst);
    }

    /// Every chat request received so far.
    pub fn requests(&self) -> Vec<ChatRequest> {
        self.requests.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn up(&self) -> Result<()> {
        if self.available.load(Ordering::SeqCst) {
            Ok(())
        } else {
            Err(AssistError::Unavailable { endpoint: "mock".into(), reason: "connection refused".into() })
        }
    }
}

fn wait(d: Duration, deadline: Instant, cancel: &Cancel) -> Result<()> {
    let end = Instant::now() + d;
    while Instant::now() < end {
        cancel.check()?;
        if Instant::now() >= deadline {
            return Err(AssistError::Timeout("the answer took too long".into()));
        }
        std::thread::sleep(Duration::from_millis(2).min(end.saturating_duration_since(Instant::now())));
    }
    cancel.check()
}

impl Provider for Mock {
    fn name(&self) -> &str {
        "mock"
    }

    fn endpoint(&self) -> String {
        "mock".into()
    }

    fn status(&self, _deadline: Instant, cancel: &Cancel) -> Result<ProviderStatus> {
        cancel.check()?;
        self.up()?;
        Ok(ProviderStatus { provider: "Mock".into(), version: "1".into(), endpoint: "mock".into() })
    }

    fn models(&self, _deadline: Instant, cancel: &Cancel) -> Result<Vec<ModelInfo>> {
        cancel.check()?;
        self.up()?;
        Ok(self.models.clone())
    }

    fn capabilities(&self, model: &str, _deadline: Instant, cancel: &Cancel) -> Result<Capabilities> {
        cancel.check()?;
        self.up()?;
        if !self.models.iter().any(|m| m.name == model) {
            return Err(AssistError::ModelNotFound(model.into()));
        }
        Ok(Capabilities {
            tools: self.tools,
            context: Some(32768),
            reported: vec!["completion".into(), "tools".into()],
        })
    }

    fn chat(
        &self,
        request: &ChatRequest,
        deadline: Instant,
        cancel: &Cancel,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<ChatReply> {
        cancel.check()?;
        self.up()?;
        self.requests.lock().unwrap_or_else(|e| e.into_inner()).push(request.clone());
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        let turn = (self.script)(request, n);
        if let Some(e) = turn.fail {
            wait(turn.delay, deadline, cancel)?;
            return Err(e);
        }
        let mut reply = ChatReply { done_reason: Some("stop".into()), ..ChatReply::default() };
        for chunk in &turn.text {
            wait(turn.delay, deadline, cancel)?;
            // The provider may stop between chunks: a dropped connection mid-answer.
            self.up().map_err(|_| AssistError::Disconnected("the provider stopped".into()))?;
            reply.content.push_str(chunk);
            on_text(chunk);
        }
        wait(turn.delay, deadline, cancel)?;
        reply.tool_calls = turn.tool_calls;
        Ok(reply)
    }
}
