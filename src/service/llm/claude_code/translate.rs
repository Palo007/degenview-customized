//! Turns what the CLI writes into [AgentEvent]s.
//!
//! Text and reasoning of the main conversation stream from `stream_event` partials, per block
//! index. Tool calls come from the complete `assistant` messages and their answers from the
//! `user` messages that follow. A call of the `Agent` tool is a helper: its task, model and
//! progress come from the call, the helper's own messages (`parent_tool_use_id` set) and the
//! `task_*` system messages, and the tool calls the helper makes are told with their parent. What
//! a helper says in words is its report and nothing else of it is shown. Every kind of message not
//! named here is ignored.

use super::helpers;
use super::protocol::{Block, Inbound, ResultMsg, content_text};
use crate::model::copilot::{AgentEvent, LimitNotice, LimitWindow, ModelUsage, TurnUsage};
use crate::service::llm::LlmError;
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Open {
    Text,
    Thinking,
    /// A block that is not shown (a tool call's streamed arguments).
    Other,
}

#[derive(Default)]
pub struct Translator {
    open: BTreeMap<u64, Open>,
    tools: HashSet<String>,
    /// The call ids of the helpers started, and those whose model is told.
    helpers: HashSet<String>,
    helper_models: HashSet<String>,
    rate_limited: bool,
    /// What the model read for the latest message of the main conversation.
    context: Option<u64>,
    /// The app asked the CLI to stop, so an aborted result is a cancel and not a failure.
    pub interrupted: bool,
}

impl Translator {
    /// Handles one message. `Some` once the run is over: how it ended.
    pub fn handle(
        &mut self,
        message: Inbound,
        emit: &mut dyn FnMut(AgentEvent),
    ) -> Option<Result<(), LlmError>> {
        match message {
            Inbound::StreamEvent {
                parent_tool_use_id: None,
                event,
            } => self.stream(&event, emit),
            Inbound::Assistant {
                parent_tool_use_id: None,
                message,
            } => {
                self.context = message.context_tokens().or(self.context);
                for block in message.blocks() {
                    // The question has its own card, and its answer is the user's.
                    if let Block::ToolUse { name, .. } = block
                        && name == super::protocol::ASK
                    {
                        continue;
                    }
                    if let Block::ToolUse { id, name, input } = block
                        && self.tools.insert(id.clone())
                    {
                        if matches!(name.as_str(), helpers::AGENT | helpers::AGENT_OLD) {
                            self.helpers.insert(id.clone());
                            emit(helper_start(id, input));
                        } else {
                            emit(AgentEvent::ToolStart {
                                call_id: id.clone(),
                                name: host_tool_name(name).to_owned(),
                                input: input.clone(),
                            });
                        }
                    }
                }
            }
            // What a helper does: its model, and its tool calls under its task.
            Inbound::Assistant {
                parent_tool_use_id: Some(parent),
                message,
            } if self.helpers.contains(&parent) => {
                if let Some(model) = message.model()
                    && self.helper_models.insert(parent.clone())
                {
                    emit(AgentEvent::HelperModel {
                        call_id: parent.clone(),
                        model: model.to_owned(),
                    });
                }
                for block in message.blocks() {
                    if let Block::ToolUse { id, name, input } = block
                        && self.tools.insert(id.clone())
                    {
                        emit(AgentEvent::SubToolStart {
                            parent: parent.clone(),
                            call_id: id.clone(),
                            name: host_tool_name(name).to_owned(),
                            input: input.clone(),
                        });
                    }
                }
            }
            Inbound::User {
                parent_tool_use_id,
                message,
            } if parent_tool_use_id.is_none()
                || parent_tool_use_id
                    .as_ref()
                    .is_some_and(|parent| self.helpers.contains(parent)) =>
            {
                for block in message.blocks() {
                    if let Block::ToolResult {
                        tool_use_id,
                        content,
                        is_error,
                    } = block
                        && self.tools.contains(tool_use_id)
                    {
                        let mut text = content_text(content);
                        if self.helpers.contains(tool_use_id) {
                            text = helper_report(&text);
                        }
                        if *is_error && asks_for_approval(&text) {
                            emit(AgentEvent::ToolAwaitsApproval {
                                call_id: tool_use_id.clone(),
                            });
                            continue;
                        }
                        emit(AgentEvent::ToolResult {
                            call_id: tool_use_id.clone(),
                            error: is_error.then(|| text.clone()),
                            preview: text,
                        });
                    }
                }
            }
            Inbound::System {
                subtype,
                model,
                tool_use_id,
                summary,
                usage,
                session_id,
            } => match subtype.as_str() {
                "init" => {
                    if let Some(model) = model.as_str().filter(|model| !model.is_empty()) {
                        emit(AgentEvent::Model(model.to_owned()));
                    }
                    if let Some(id) = session_id.filter(|id| !id.is_empty()) {
                        emit(AgentEvent::Session(id));
                    }
                }
                "task_progress" | "task_notification" => {
                    let call_id = tool_use_id.filter(|id| self.helpers.contains(id))?;
                    let count = |name: &str| usage.get(name).and_then(Value::as_u64).unwrap_or(0);
                    let (tokens, tool_uses) = (count("total_tokens"), count("tool_uses") as u32);
                    emit(if subtype == "task_progress" {
                        AgentEvent::HelperProgress {
                            call_id,
                            tokens,
                            tool_uses,
                        }
                    } else {
                        AgentEvent::HelperDone {
                            call_id,
                            report: summary.as_str().map(helper_report).unwrap_or_default(),
                            tokens,
                            tool_uses,
                        }
                    });
                }
                _ => {}
            },
            Inbound::RateLimitEvent { rate_limit_info } => {
                self.rate_limited |= rate_limit_info.status == "rejected";
                let resets = rate_limit_info.resets_at.map(|secs| secs as i64);
                let window = LimitWindow::from_type(&rate_limit_info.rate_limit_type);
                let used = rate_limit_info.utilization();
                if let Some(notice) =
                    LimitNotice::from_status(&rate_limit_info.status, resets, window, used)
                {
                    emit(AgentEvent::RateLimit(notice));
                }
            }
            Inbound::Result(result) => {
                self.close_all(emit);
                if let Some(usage) = turn_usage(&result, self.context) {
                    emit(AgentEvent::Usage(usage));
                }
                return Some(self.outcome(result));
            }
            _ => {}
        }
        None
    }

    /// The CLI closed its output with no result.
    pub fn ended_without_result(&self, stderr_tail: &str) -> LlmError {
        if self.interrupted {
            return LlmError::Cancelled;
        }
        let mut message = "Claude Code stopped without a result".to_owned();
        if !stderr_tail.is_empty() {
            message.push_str(":\n");
            message.push_str(stderr_tail);
        }
        LlmError::Protocol(message)
    }

    fn stream(&mut self, event: &Value, emit: &mut dyn FnMut(AgentEvent)) {
        let index = event.get("index").and_then(Value::as_u64).unwrap_or(0);
        match event.get("type").and_then(Value::as_str) {
            Some("message_start") => self.close_all(emit),
            Some("content_block_start") => {
                let block = &event["content_block"];
                match block.get("type").and_then(Value::as_str) {
                    Some("text") => {
                        self.start(index, Open::Text, emit);
                        self.delta(index, Open::Text, block["text"].as_str(), emit);
                    }
                    Some("thinking") => {
                        self.start(index, Open::Thinking, emit);
                        self.delta(index, Open::Thinking, block["thinking"].as_str(), emit);
                    }
                    _ => {
                        self.open.insert(index, Open::Other);
                    }
                }
            }
            Some("content_block_delta") => {
                let delta = &event["delta"];
                match delta.get("type").and_then(Value::as_str) {
                    Some("text_delta") => {
                        self.delta(index, Open::Text, delta["text"].as_str(), emit);
                    }
                    Some("thinking_delta") => {
                        self.delta(index, Open::Thinking, delta["thinking"].as_str(), emit);
                    }
                    _ => {}
                }
            }
            Some("content_block_stop") => {
                if let Some(open) = self.open.remove(&index) {
                    end(open, emit);
                }
            }
            _ => {}
        }
    }

    fn start(&mut self, index: u64, kind: Open, emit: &mut dyn FnMut(AgentEvent)) {
        self.open.insert(index, kind);
        emit(match kind {
            Open::Thinking => AgentEvent::ReasoningStart,
            _ => AgentEvent::TextStart,
        });
    }

    /// Appends `piece` to the block at `index`, opening it if its start was not seen.
    fn delta(
        &mut self,
        index: u64,
        kind: Open,
        piece: Option<&str>,
        emit: &mut dyn FnMut(AgentEvent),
    ) {
        let Some(piece) = piece.filter(|piece| !piece.is_empty()) else {
            return;
        };
        match self.open.get(&index) {
            None => self.start(index, kind, emit),
            Some(open) if *open != kind => return,
            Some(_) => {}
        }
        emit(match kind {
            Open::Thinking => AgentEvent::ReasoningDelta(piece.to_owned()),
            _ => AgentEvent::TextDelta(piece.to_owned()),
        });
    }

    fn close_all(&mut self, emit: &mut dyn FnMut(AgentEvent)) {
        for (_, open) in std::mem::take(&mut self.open) {
            end(open, emit);
        }
    }

    fn outcome(&self, result: ResultMsg) -> Result<(), LlmError> {
        if result.subtype == "success" && !result.is_error {
            return Ok(());
        }
        let aborted = result.subtype == "error_during_execution"
            || result.terminal_reason.as_deref() == Some("aborted_streaming");
        if self.interrupted && aborted {
            return Err(LlmError::Cancelled);
        }
        let message = if !result.errors.is_empty() {
            result.errors.join("\n")
        } else {
            result
                .result
                .filter(|text| !text.trim().is_empty())
                .unwrap_or_else(|| "Claude Code request failed".to_owned())
        };
        Err(if self.rate_limited {
            LlmError::rate_limited(message)
        } else {
            LlmError::Protocol(message)
        })
    }
}

/// What the turn used, from a result message: a row per model of `modelUsage`, or one row from
/// the summed `usage` when the CLI lists no models. `last_context` is what the model read for its
/// last message; without it the summed usage stands in. None when nothing was used.
pub(super) fn turn_usage(result: &ResultMsg, last_context: Option<u64>) -> Option<TurnUsage> {
    let count = |value: &Value, name: &str| value.get(name).and_then(Value::as_u64).unwrap_or(0);
    let mut models: Vec<ModelUsage> = result
        .model_usage
        .as_object()
        .into_iter()
        .flatten()
        .map(|(model, row)| ModelUsage {
            model: model.clone(),
            input: count(row, "inputTokens"),
            output: count(row, "outputTokens"),
            cache_read: count(row, "cacheReadInputTokens"),
            cache_write: count(row, "cacheCreationInputTokens"),
            cost_usd: row.get("costUSD").and_then(Value::as_f64).unwrap_or(0.0),
        })
        .collect();
    let summed = ModelUsage {
        model: String::new(),
        input: count(&result.usage, "input_tokens"),
        output: count(&result.usage, "output_tokens"),
        cache_read: count(&result.usage, "cache_read_input_tokens"),
        cache_write: count(&result.usage, "cache_creation_input_tokens"),
        cost_usd: result.total_cost_usd.unwrap_or(0.0),
    };
    if models.is_empty() {
        models.push(summed.clone());
    }
    models.retain(|row| row.tokens() > 0 || row.cost_usd > 0.0);
    if models.is_empty() {
        return None;
    }
    let context = last_context.unwrap_or(summed.input + summed.cache());
    // The window of the model that read and wrote the most.
    let window = result
        .model_usage
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(model, row)| {
            let size = count(row, "contextWindow");
            let tokens = models.iter().find(|m| &m.model == model)?.tokens();
            (size > 0).then_some((tokens, size))
        })
        .max_by_key(|(tokens, _)| *tokens)
        .map_or(0, |(_, size)| size);
    Some(TurnUsage {
        models,
        context,
        window,
    })
}

fn end(open: Open, emit: &mut dyn FnMut(AgentEvent)) {
    match open {
        Open::Text => emit(AgentEvent::TextEnd),
        Open::Thinking => emit(AgentEvent::ReasoningEnd),
        Open::Other => {}
    }
}

/// The code the app's MCP server answers a call with when the user has to approve it first.
const CONFIRMATION_REQUIRED: &str = "CONFIRMATION_REQUIRED";

/// Whether a tool's error is the app saying "ask the user first": decided on the `error` code of
/// its JSON answer, never on the wording of its message.
pub(super) fn asks_for_approval(text: &str) -> bool {
    serde_json::from_str::<Value>(text)
        .ok()
        .and_then(|answer| {
            answer
                .get("error")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .is_some_and(|code| code == CONFIRMATION_REQUIRED)
}

/// The start of a helper from its call: the agent's name, the task's title and the task.
fn helper_start(call_id: &str, input: &Value) -> AgentEvent {
    let text = |key: &str| {
        input
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    AgentEvent::HelperStart {
        call_id: call_id.to_owned(),
        agent: Some(text("subagent_type"))
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "agent".to_owned()),
        title: text("description"),
        task: text("prompt"),
    }
}

/// A helper's report as the CLI hands it back: without the frame it wraps the report in (a note
/// that the text is model output, the report indented by two spaces, a trailer with the agent's
/// id and usage) and without the list of tools it used.
pub(super) fn helper_report(text: &str) -> String {
    let body = text
        .split_once("The report follows:")
        .map_or(text, |(_, rest)| rest);
    let body = body.split("\nagentId:").next().unwrap_or(body);
    let body = match body.split_once("</tools-used-before-summary>") {
        Some((_, rest)) => rest,
        None => body,
    };
    body.lines()
        .map(|line| line.strip_prefix("  ").unwrap_or(line))
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned()
}

/// A host tool arrives as `mcp__<server>__<tool>`: shown by the tool's own name.
fn host_tool_name(name: &str) -> &str {
    name.strip_prefix("mcp__")
        .and_then(|rest| rest.split_once("__"))
        .map_or(name, |(_, tool)| tool)
}
