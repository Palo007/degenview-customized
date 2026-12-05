//! The stream-json messages: what the CLI writes (read leniently, an unknown kind is ignored,
//! never an error) and the lines the app writes back, one JSON object per line.

use super::{helpers, web};
use crate::model::copilot::{Question, Reply, question};
use serde::Deserialize;
use serde_json::{Value, json};

/// What a deny says to the model when it asks for a tool the app has not offered.
const NO_TOOL: &str = "This tool is not available.";
/// The tool the model asks the user with.
pub const ASK: &str = "AskUserQuestion";
/// What a deny says to the model when the user did not answer.
const SKIPPED: &str = "The user skipped these questions. Continue without assuming any answers.";

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Inbound {
    System {
        #[serde(default)]
        subtype: String,
        /// The model of an `init` message.
        #[serde(default)]
        model: Value,
        /// The call a task message belongs to.
        #[serde(default)]
        tool_use_id: Option<String>,
        /// A task's `summary` (its final report) and `usage` (`total_tokens`, `tool_uses`).
        #[serde(default)]
        summary: Value,
        #[serde(default)]
        usage: Value,
        /// The CLI's id for this conversation (an `init` message): what `--resume` takes.
        #[serde(default)]
        session_id: Option<String>,
    },
    StreamEvent {
        #[serde(default)]
        parent_tool_use_id: Option<String>,
        #[serde(default)]
        event: Value,
    },
    Assistant {
        #[serde(default)]
        parent_tool_use_id: Option<String>,
        message: Message,
    },
    User {
        #[serde(default)]
        parent_tool_use_id: Option<String>,
        message: Message,
    },
    Result(ResultMsg),
    ControlRequest {
        request_id: String,
        #[serde(default)]
        request: Value,
    },
    ControlResponse {
        response: ControlResponse,
    },
    RateLimitEvent {
        #[serde(default)]
        rate_limit_info: RateLimitInfo,
    },
    #[serde(other)]
    Other,
}

#[derive(Debug, Default, Deserialize)]
pub struct Message {
    /// The content blocks. A message whose content is plain text has none.
    #[serde(default, deserialize_with = "blocks_or_none")]
    content: Vec<Block>,
    /// The tokens the model read and wrote for this message.
    #[serde(default)]
    usage: Value,
    /// The model that wrote it.
    #[serde(default)]
    model: Option<String>,
}

impl Message {
    pub fn blocks(&self) -> &[Block] {
        &self.content
    }

    /// The model that wrote this message (`claude-haiku-5-5`), when the CLI said.
    pub fn model(&self) -> Option<&str> {
        self.model.as_deref().filter(|model| !model.is_empty())
    }

    /// What the model read for this message: input plus cache, in tokens. None when the message
    /// carries no usage.
    pub fn context_tokens(&self) -> Option<u64> {
        let field = |name: &str| self.usage.get(name).and_then(Value::as_u64);
        let total = field("input_tokens").unwrap_or(0)
            + field("cache_read_input_tokens").unwrap_or(0)
            + field("cache_creation_input_tokens").unwrap_or(0);
        (total > 0).then_some(total)
    }
}

fn blocks_or_none<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<Block>, D::Error> {
    match Value::deserialize(deserializer)? {
        array @ Value::Array(_) => serde_json::from_value(array).map_err(serde::de::Error::custom),
        _ => Ok(Vec::new()),
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Block {
    ToolUse {
        id: String,
        name: String,
        #[serde(default)]
        input: Value,
    },
    ToolResult {
        tool_use_id: String,
        /// A string, or a list of blocks.
        #[serde(default)]
        content: Value,
        #[serde(default)]
        is_error: bool,
    },
    #[serde(other)]
    Other,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct ResultMsg {
    pub subtype: String,
    pub is_error: bool,
    pub result: Option<String>,
    pub errors: Vec<String>,
    pub terminal_reason: Option<String>,
    /// The turn's tokens, summed over every model.
    pub usage: Value,
    pub total_cost_usd: Option<f64>,
    /// Per model id: `inputTokens`, `outputTokens`, `cacheReadInputTokens`,
    /// `cacheCreationInputTokens` and `costUSD`.
    #[serde(rename = "modelUsage")]
    pub model_usage: Value,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct RateLimitInfo {
    pub status: String,
    /// When the window resets, in epoch seconds.
    #[serde(rename = "resetsAt")]
    pub resets_at: Option<f64>,
    /// Which limit this is: `five_hour`, `seven_day`, `seven_day_opus` ...
    #[serde(rename = "rateLimitType")]
    pub rate_limit_type: String,
    /// The share of the window used, 0 to 1, when the CLI said.
    #[serde(rename = "surpassedThreshold")]
    pub surpassed_threshold: Option<f64>,
    #[serde(rename = "unifiedWindows")]
    pub unified_windows: Value,
}

impl RateLimitInfo {
    /// The share of this limit's window used (0 to 1): its entry in `unifiedWindows` first, else
    /// the threshold the CLI says it passed.
    pub fn utilization(&self) -> Option<f64> {
        self.unified_windows
            .get(&self.rate_limit_type)
            .and_then(|window| window.get("utilization"))
            .and_then(Value::as_f64)
            .or(self.surpassed_threshold)
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct ControlResponse {
    pub subtype: String,
    pub request_id: String,
    pub error: Option<String>,
    /// What a successful request answered with.
    #[serde(rename = "response")]
    pub payload: Value,
}

/// The text of a tool result's content: the string itself, or the text blocks joined by a
/// newline.
pub fn content_text(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|block| block.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

// MARK: Lines to write

fn line(value: &Value) -> String {
    value.to_string()
}

/// The first line: it hands the CLI the app's system prompt, to append to its own.
pub fn initialize(request_id: &str, system: &str) -> String {
    line(&json!({
        "type": "control_request",
        "request_id": request_id,
        "request": {"subtype": "initialize", "hooks": {}, "appendSystemPrompt": system},
    }))
}

/// One block of the user message the CLI is sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UserBlock {
    Text(String),
    Image(crate::model::attachment::Attachment),
}

/// One user message made of text and image blocks.
pub fn user_message(blocks: &[UserBlock]) -> String {
    let content: Vec<Value> = blocks
        .iter()
        .map(|block| match block {
            UserBlock::Text(text) => json!({"type": "text", "text": text}),
            UserBlock::Image(image) => super::super::anthropic::image_block(image),
        })
        .collect();
    line(&json!({
        "type": "user",
        "message": {"role": "user", "content": content},
        "parent_tool_use_id": null,
        "session_id": "",
    }))
}

/// Asks for the plan's usage. `skip_behaviors` leaves out the scan of local transcripts, which
/// is slow and not needed.
pub fn get_usage(request_id: &str) -> String {
    line(&json!({
        "type": "control_request",
        "request_id": request_id,
        "request": {"subtype": "get_usage", "skip_behaviors": true},
    }))
}

pub fn interrupt(request_id: &str) -> String {
    line(&json!({
        "type": "control_request",
        "request_id": request_id,
        "request": {"subtype": "interrupt"},
    }))
}

fn control_success(request_id: &str, response: Value) -> String {
    line(&json!({
        "type": "control_response",
        "response": {"subtype": "success", "request_id": request_id, "response": response},
    }))
}

fn control_error(request_id: &str, error: &str) -> String {
    line(&json!({
        "type": "control_response",
        "response": {"subtype": "error", "request_id": request_id, "error": error},
    }))
}

/// The answer to a request the CLI sent. A permission question is an allow for a tool the turn
/// offered (`allowed`, by the name the CLI uses) and a deny for any other; hooks, elicitations and
/// anything unknown are an error.
pub fn answer(request_id: &str, request: &Value, allowed: &[String]) -> String {
    answer_with(request_id, request, allowed, false)
}

/// [answer] for a turn that may also have the CLI's web tools (`web`): a search is allowed, a
/// fetch only for an address [web::check_fetch_url] passes.
pub fn answer_with(request_id: &str, request: &Value, allowed: &[String], web: bool) -> String {
    match request.get("subtype").and_then(Value::as_str) {
        Some("can_use_tool") => {
            let name = request.get("tool_name").and_then(Value::as_str);
            if web && let Some(verdict) = web_verdict(name, request) {
                return control_success(request_id, verdict);
            }
            if matches!(name, Some(helpers::AGENT | helpers::AGENT_OLD)) {
                let kind = request
                    .get("input")
                    .and_then(|input| input.get("subagent_type"))
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let verdict = if allowed.contains(&helpers::rule(kind)) {
                    json!({"behavior": "allow", "updatedInput": request.get("input").cloned().unwrap_or_else(|| json!({}))})
                } else {
                    json!({"behavior": "deny", "message": NO_TOOL})
                };
                return control_success(request_id, verdict);
            }
            let offered = name.is_some_and(|name| allowed.iter().any(|tool| tool == name));
            let verdict = if offered {
                json!({"behavior": "allow", "updatedInput": request.get("input").cloned().unwrap_or_else(|| json!({}))})
            } else {
                json!({"behavior": "deny", "message": NO_TOOL})
            };
            control_success(request_id, verdict)
        }
        _ => control_error(request_id, "Unsupported request"),
    }
}

/// The questions of a permission question that is the model asking the user; none for any other
/// request, or when there is nothing to ask.
pub fn asked(request: &Value) -> Option<Vec<Question>> {
    let is_ask = request.get("subtype").and_then(Value::as_str) == Some("can_use_tool")
        && request.get("tool_name").and_then(Value::as_str) == Some(ASK);
    question::parse(request.get("input").filter(|_| is_ask)?)
}

/// The answer to [asked]: the same input with the user's words under `answers`, each question's
/// text giving its chosen labels (several joined by a comma), or a deny when they skipped.
pub fn answer_questions(request_id: &str, request: &Value, reply: &Reply) -> String {
    let verdict = match reply {
        Reply::Answered(answers) => {
            let mut input = request.get("input").cloned().unwrap_or_else(|| json!({}));
            let given: serde_json::Map<String, Value> = answers
                .iter()
                .map(|answer| (answer.question.clone(), json!(answer.value)))
                .collect();
            input["answers"] = Value::Object(given);
            json!({"behavior": "allow", "updatedInput": input})
        }
        Reply::Skipped => json!({"behavior": "deny", "message": SKIPPED}),
    };
    control_success(request_id, verdict)
}

/// The verdict on a web tool, none for any other tool.
fn web_verdict(name: Option<&str>, request: &Value) -> Option<Value> {
    let input = request.get("input").cloned().unwrap_or_else(|| json!({}));
    match name? {
        web::WEB_SEARCH => Some(json!({"behavior": "allow", "updatedInput": input})),
        web::WEB_FETCH => {
            let url = input.get("url").and_then(Value::as_str).unwrap_or_default();
            Some(match web::check_fetch_url(url) {
                Ok(()) => json!({"behavior": "allow", "updatedInput": input}),
                Err(message) => json!({"behavior": "deny", "message": message}),
            })
        }
        _ => None,
    }
}
