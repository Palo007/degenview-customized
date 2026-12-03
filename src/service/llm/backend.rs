//! The co-pilot's backend seam. A backend runs one user turn to completion and reports it as
//! [AgentEvent]s, so the pane does not care whether the model answers in one call or runs a loop
//! of tools behind it. The backend is `claude_code::ClaudeCodeBackend`.

use super::{ChatMessage, LlmError};
use crate::model::copilot::{AgentEvent, Reply};
use degenview_market_core::lock::lock;
use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

/// Where the model finds the app's chart tools, and which of them it may call. The token is a
/// credential for this one run: it is not printed, and nothing keeps it after the run.
#[derive(Clone)]
pub struct McpLink {
    /// The MCP endpoint, `http://127.0.0.1:<port>/mcp`.
    pub url: String,
    pub token: String,
    /// The tool names the model may call, as the server names them (`degenview_get_candles`).
    pub allowed_tools: Vec<String>,
    /// The tools among `allowed_tools` that only read (no drawing, no deleting); the helper that
    /// reads chart data gets exactly these.
    pub read_tools: Vec<String>,
}

impl std::fmt::Debug for McpLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpLink")
            .field("url", &self.url)
            .field("allowed_tools", &self.allowed_tools)
            .field("read_tools", &self.read_tools)
            .finish_non_exhaustive()
    }
}

/// Where the user's replies to the model's questions wait for the run that asked: the pane puts
/// one in under the request's id, the backend takes it on its next look. Both hold a clone.
#[derive(Clone, Debug, Default)]
pub struct Replies(Arc<Mutex<HashMap<String, Reply>>>);

impl Replies {
    pub fn give(&self, request_id: &str, reply: Reply) {
        lock(&self.0).insert(request_id.to_owned(), reply);
    }

    pub fn take(&self, request_id: &str) -> Option<Reply> {
        lock(&self.0).remove(request_id)
    }
}

/// What one turn asks of the model.
#[derive(Clone, Debug)]
pub struct AgentTurn {
    pub model: String,
    pub system: String,
    /// The conversation so far, ending with what the user just sent.
    pub messages: Vec<ChatMessage>,
    /// The app's chart tools for this turn; without it the model has none.
    pub mcp: Option<McpLink>,
    /// The CLI session of this chat to continue (`--resume`): the backend then sends only the
    /// last message, and the CLI replays its own transcript. If it cannot, the backend starts
    /// again from the whole of `messages`, in the same turn. None starts a fresh session.
    pub resume: Option<String>,
}

pub trait AgentBackend: Send {
    /// Runs one turn, emitting events as they happen, and blocks until it ends. Honours `cancel`
    /// by returning [LlmError::Cancelled]. A failure is returned, not emitted: the caller decides
    /// how it is shown.
    fn run_turn(
        &self,
        turn: AgentTurn,
        cancel: &AtomicBool,
        emit: &mut dyn FnMut(AgentEvent),
    ) -> Result<(), LlmError>;
}

/// A backend that plays a fixed run: reasoning, two tool calls that run and come back, then the
/// answer. For the tests and the gallery of the pane.
#[cfg(test)]
pub mod scripted {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::Ordering;

    /// The events of the scripted run, in order.
    pub fn events() -> Vec<AgentEvent> {
        let tool = |call_id: &str, name: &str, input| AgentEvent::ToolStart {
            call_id: call_id.to_owned(),
            name: name.to_owned(),
            input,
        };
        let result = |call_id: &str, preview: &str| AgentEvent::ToolResult {
            call_id: call_id.to_owned(),
            preview: preview.to_owned(),
            error: None,
        };
        vec![
            AgentEvent::RunStarted,
            AgentEvent::ReasoningStart,
            AgentEvent::ReasoningDelta(
                "The question is about the trend.\n\n**Checking** the recent candles first.".into(),
            ),
            AgentEvent::ReasoningEnd,
            tool(
                "call-1",
                "get_candles",
                json!({"symbol": "BTCUSDT", "limit": 48}),
            ),
            result(
                "call-1",
                "48 candles, 2024-05-01 to 2024-05-03, close 61,420 to 63,880.",
            ),
            tool(
                "call-2",
                "get_indicator",
                json!({"name": "RSI", "length": 14}),
            ),
            result("call-2", "RSI(14) = 61.4, rising for 6 bars."),
            AgentEvent::TextStart,
            AgentEvent::TextDelta("Momentum is **moderately bullish**.\n\n".into()),
            AgentEvent::TextDelta(
                "- Price made a higher high\n- RSI is rising but not overbought".into(),
            ),
            AgentEvent::TextEnd,
            AgentEvent::RunFinished,
        ]
    }

    pub struct ScriptedBackend;

    impl AgentBackend for ScriptedBackend {
        fn run_turn(
            &self,
            _turn: AgentTurn,
            cancel: &AtomicBool,
            emit: &mut dyn FnMut(AgentEvent),
        ) -> Result<(), LlmError> {
            for event in events() {
                if cancel.load(Ordering::Relaxed) {
                    return Err(LlmError::Cancelled);
                }
                emit(event);
            }
            Ok(())
        }
    }
}
