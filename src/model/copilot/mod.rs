//! The co-pilot's conversation: what was said, what the assistant did, and the events a run
//! streams into it. Pure: no I/O and no drawing, so the reducer is tested without a window.
//!
//! A run is a stream of [AgentEvent]s that [Transcript::apply] folds into [Message]s. Text and
//! reasoning stream as deltas, a tool call arrives whole, and its result is matched to it by
//! call id, never by position, so parallel calls cannot swap results.

use crate::model::attachment::AttachmentRef;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub mod commands;
mod compaction;
#[cfg(test)]
mod compaction_tests;
mod composer;
pub mod pine;
#[cfg(test)]
mod pine_tests;
pub mod question;
#[cfg(test)]
mod question_tests;
pub mod rules;
#[cfg(test)]
mod rules_tests;
pub mod session;
#[cfg(test)]
mod session_tests;
#[cfg(test)]
mod tests;
mod title;
pub mod usage;
#[cfg(test)]
mod usage_tests;

pub use compaction::{
    AUTO_COMPACT_TOKENS, COMPACT_SYSTEM, Command, SUMMARY_PREFIX, TurnKind, compaction_point,
    parse_command, summary_request,
};
pub use composer::{
    COMPACT_COMMAND, Effort, ModelOption, NEW_COMMAND, Pick, SLASH_COMMANDS, SlashCommand,
    completion, is_exact_command, main_models, model_label, slash_matches,
};
pub use question::{Draft, Question, Reply};
pub use rules::AllowRules;
pub use session::{
    CliSession, DEFAULT_TITLE, KEY as HISTORY_KEY, Library, RangeBinding, Session, SessionSummary,
};
pub use title::{TITLE_SYSTEM, clean_title, normalize_title, title_request};
pub use usage::{LimitNotice, LimitWindow, ModelUsage, TurnUsage, UsageTotals, model_title};

/// The most characters of a tool result the transcript keeps; the model gets the whole text.
pub const PREVIEW_LIMIT: usize = 500;
/// The most characters of a helper's report the transcript keeps.
pub const HELPER_REPORT_LIMIT: usize = 4000;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Role {
    User,
    Assistant,
}

/// What a tool call came to.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub enum ToolState {
    Running,
    Completed {
        preview: String,
    },
    Failed {
        error: String,
    },
    /// The call changed nothing: the user has to approve it in the app first. Not a failure.
    AwaitingApproval,
    /// Stopped by the user before it answered. Not a failure.
    Cancelled,
}

impl ToolState {
    pub fn is_running(&self) -> bool {
        matches!(self, Self::Running)
    }
}

/// One piece of a message, in the order it happened. Each `id` is unique within the transcript,
/// so a view can key its state by it.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub enum Part {
    Text {
        id: u64,
        text: String,
    },
    Reasoning {
        id: u64,
        text: String,
    },
    Tool {
        id: u64,
        call_id: String,
        name: String,
        input: Value,
        state: ToolState,
        /// The call id of the helper this call ran inside; none for the co-pilot's own calls.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent: Option<String>,
    },
    /// A helper agent the co-pilot handed a task to: its own model, its tool calls (the `Tool`
    /// parts whose `parent` is `call_id`) and its report.
    Helper {
        id: u64,
        call_id: String,
        /// The helper's name (`chart-reader`).
        agent: String,
        /// The model the helper ran on, as the CLI names it; none until it has said something.
        #[serde(default)]
        model: Option<String>,
        /// What it was asked, in the co-pilot's words.
        task: String,
        /// The short title the co-pilot gave the task.
        #[serde(default)]
        title: String,
        state: ToolState,
        /// The helper's final report.
        #[serde(default)]
        report: String,
        /// Tokens the helper used so far, when the CLI said.
        #[serde(default)]
        tokens: u64,
        #[serde(default)]
        tool_uses: u32,
        #[serde(default)]
        started_ms: i64,
        #[serde(default)]
        ended_ms: Option<i64>,
    },
    /// An image the user attached to a message. The bytes live in a file on disk (never synced),
    /// named by the reference; a chat from another machine shows "Image not found".
    Image {
        id: u64,
        image: AttachmentRef,
    },
    /// A compaction marker: everything before it is replaced, for the model, by `summary`. Only
    /// in a message of its own ([Message::compaction]).
    Compaction {
        id: u64,
        summary: String,
    },
    /// Questions the model put to the user, and what they said. While `reply` is none the run
    /// waits for it.
    Ask {
        id: u64,
        /// The CLI's id of the request, which the answer goes back under.
        request_id: String,
        questions: Vec<Question>,
        reply: Option<Reply>,
    },
}

impl Part {
    /// Reasoning and tool calls are the work; text is what was said.
    fn is_work(&self) -> bool {
        matches!(
            self,
            Self::Reasoning { .. } | Self::Tool { .. } | Self::Helper { .. }
        )
    }
}

/// One thing a running reply has done, for a progress readout.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Step {
    /// The last line of a piece of text it wrote.
    Said(String),
    /// A tool it called, or a helper it handed a task to, by name.
    Used(String),
}

/// How an assistant message ended. A user message is always [Status::Done].
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum Status {
    Running,
    Done,
    /// The user pressed Stop. Never an error.
    Stopped,
    Failed(String),
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Message {
    pub id: u64,
    pub role: Role,
    pub parts: Vec<Part>,
    pub created_ms: i64,
    pub completed_ms: Option<i64>,
    pub status: Status,
    /// The model that answered, as the CLI names it (`claude-sonnet-5-5`); none when unknown.
    #[serde(default)]
    pub model: Option<String>,
    /// What the app told the model with this user message and never shows: the facts and the task
    /// of an "Explain range" chat. Replayed to the model with the message, kept out of the bubble,
    /// the title and the compaction summary's source text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden: Option<String>,
}

impl Message {
    pub fn is_running(&self) -> bool {
        self.status == Status::Running
    }

    /// The summary this message stands for, when it is a compaction marker.
    pub fn compaction(&self) -> Option<&str> {
        self.parts.iter().find_map(|part| match part {
            Part::Compaction { summary, .. } => Some(summary.as_str()),
            _ => None,
        })
    }

    /// Where the final answer starts: the first part after the last reasoning or tool part. What
    /// comes before is the working trace, what comes after is the reply.
    pub fn answer_start(&self) -> usize {
        self.parts
            .iter()
            .rposition(Part::is_work)
            .map_or(0, |last| last + 1)
    }

    /// The working trace: everything before the final answer.
    pub fn trace(&self) -> &[Part] {
        &self.parts[..self.answer_start()]
    }

    /// The final answer: the text after the last piece of work.
    pub fn answer(&self) -> &[Part] {
        &self.parts[self.answer_start()..]
    }

    /// Milliseconds spent working: up to now while running, else up to the end.
    pub fn worked_ms(&self, now_ms: i64) -> i64 {
        let end = self.completed_ms.unwrap_or(now_ms);
        (end - self.created_ms).max(0)
    }

    /// The text of every text part, joined by blank lines.
    pub fn text(&self) -> String {
        let texts: Vec<&str> = self
            .parts
            .iter()
            .filter_map(|part| match part {
                Part::Text { text, .. } if !text.trim().is_empty() => Some(text.as_str()),
                _ => None,
            })
            .collect();
        texts.join("\n\n")
    }

    /// The images attached to this message, in order.
    pub fn images(&self) -> Vec<&AttachmentRef> {
        self.parts
            .iter()
            .filter_map(|part| match part {
                Part::Image { image, .. } => Some(image),
                _ => None,
            })
            .collect()
    }

    /// [Self::text] with each image named as `[image: name]` after it: for the title and the
    /// summary, which never get bytes.
    pub fn text_with_images(&self) -> String {
        let mut pieces = Vec::new();
        let text = self.text();
        if !text.is_empty() {
            pieces.push(text);
        }
        pieces.extend(self.images().iter().map(|image| image.placeholder()));
        pieces.join("\n\n")
    }

    /// What a running message is doing when it has nothing else to show: the last paragraph of
    /// its reasoning, or "Thinking". Only while the newest part is reasoning, or there is none.
    pub fn thinking_hint(&self) -> Option<String> {
        if !self.is_running() {
            return None;
        }
        match self.parts.last() {
            None => Some("Thinking".to_owned()),
            Some(Part::Reasoning { text, .. }) => {
                Some(last_paragraph(text).unwrap_or_else(|| "Thinking".to_owned()))
            }
            Some(_) => None,
        }
    }
}

/// The last paragraph of a reasoning text without markdown heading or bold marks, on one line.
fn last_paragraph(text: &str) -> Option<String> {
    let paragraph = text
        .rsplit("\n\n")
        .map(|paragraph| {
            paragraph
                .trim()
                .trim_start_matches('#')
                .replace("**", "")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .find(|paragraph| !paragraph.is_empty())?;
    Some(paragraph)
}

/// What a run streams. The Claude Code backend emits all of them: text, reasoning, and the tool
/// calls the CLI makes (none yet while no tools are offered).
#[derive(Clone, Debug, PartialEq)]
pub enum AgentEvent {
    RunStarted,
    ReasoningStart,
    ReasoningDelta(String),
    ReasoningEnd,
    TextStart,
    TextDelta(String),
    TextEnd,
    /// A tool call, with its arguments complete.
    ToolStart {
        call_id: String,
        name: String,
        input: Value,
    },
    /// The answer to a call. `preview` is cut to [PREVIEW_LIMIT]; `error` set means it failed.
    ToolResult {
        call_id: String,
        preview: String,
        error: Option<String>,
    },
    /// The answer to a call was "ask the user first": nothing ran, and it waits for the user's
    /// approval in the app.
    ToolAwaitsApproval {
        call_id: String,
    },
    /// The model asks the user, and the run waits for the reply.
    Ask {
        request_id: String,
        questions: Vec<Question>,
    },
    /// The model the run's main conversation is answered by (from the CLI's init message).
    Model(String),
    /// The CLI's id of the run's conversation, kept to continue it with `--resume`.
    Session(String),
    /// A tool call a helper agent made inside its task `parent` (the helper's call id).
    SubToolStart {
        parent: String,
        call_id: String,
        name: String,
        input: Value,
    },
    /// The co-pilot handed a task to a helper agent. Its answer is the `ToolResult` of `call_id`.
    HelperStart {
        call_id: String,
        agent: String,
        title: String,
        task: String,
    },
    /// The model a helper runs on, seen on its first message.
    HelperModel {
        call_id: String,
        model: String,
    },
    /// What a helper has used so far.
    HelperProgress {
        call_id: String,
        tokens: u64,
        tool_uses: u32,
    },
    /// A helper's final report and totals.
    HelperDone {
        call_id: String,
        report: String,
        tokens: u64,
        tool_uses: u32,
    },
    /// What the turn used, once, from the result message.
    Usage(TurnUsage),
    /// The account is close to, or at, its usage limit.
    RateLimit(LimitNotice),
    RunFinished,
    RunError {
        message: String,
    },
}

/// The open part a delta appends to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Open {
    Text(usize),
    Reasoning(usize),
}

#[derive(Clone, Debug, Default)]
pub struct Transcript {
    messages: Vec<Message>,
    next_id: u64,
    open: Option<Open>,
    usage: UsageTotals,
    limit: Option<LimitNotice>,
    /// The current run raised `limit` itself.
    limit_fresh: bool,
    /// The CLI's id of the conversation the current (or last) run reported.
    cli_session: Option<String>,
}

impl Transcript {
    pub fn messages(&self) -> &[Message] {
        &self.messages
    }

    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }

    /// The CLI's id of the conversation the run that just ended reported, once.
    pub fn take_cli_session(&mut self) -> Option<String> {
        self.cli_session.take()
    }

    /// What the conversation has used so far.
    pub fn usage(&self) -> &UsageTotals {
        &self.usage
    }

    /// The usage warning of the latest turn, cleared by the next one that finishes well.
    pub fn limit(&self) -> Option<LimitNotice> {
        self.limit
    }

    /// Gives a conversation read back from storage the usage it was saved with.
    pub fn with_usage(mut self, usage: UsageTotals) -> Self {
        self.usage = usage;
        self
    }

    /// Whether an assistant message is still being written.
    pub fn is_running(&self) -> bool {
        self.messages.last().is_some_and(Message::is_running)
    }

    /// A conversation read back from storage. A reply still running in it has no run behind it
    /// in this process, so it is closed as stopped, and the ids continue after the largest.
    pub fn restore(mut messages: Vec<Message>, now_ms: i64) -> Self {
        let mut next_id = 0;
        for message in &mut messages {
            next_id = next_id.max(message.id);
            for part in &message.parts {
                let (Part::Text { id, .. }
                | Part::Reasoning { id, .. }
                | Part::Tool { id, .. }
                | Part::Helper { id, .. }
                | Part::Compaction { id, .. }
                | Part::Image { id, .. }
                | Part::Ask { id, .. }) = part;
                next_id = next_id.max(*id);
            }
            if message.role == Role::Assistant && message.is_running() {
                for part in &mut message.parts {
                    if let Part::Tool { state, .. } | Part::Helper { state, .. } = part
                        && state.is_running()
                    {
                        *state = ToolState::Cancelled;
                    }
                    skip_unanswered(part);
                }
                message.status = Status::Stopped;
                message.completed_ms.get_or_insert(now_ms);
            }
        }
        Self {
            messages,
            next_id,
            open: None,
            usage: UsageTotals::default(),
            limit: None,
            limit_fresh: false,
            cli_session: None,
        }
    }

    /// What the user has said so far.
    pub fn user_messages(&self) -> usize {
        self.messages
            .iter()
            .filter(|message| message.role == Role::User)
            .count()
    }

    pub fn clear(&mut self) {
        self.messages.clear();
        self.open = None;
        self.usage = UsageTotals::default();
        self.limit = None;
        self.limit_fresh = false;
        self.cli_session = None;
    }

    fn mint(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// Adds what the user sent.
    #[cfg(test)]
    pub fn push_user(&mut self, text: &str, now_ms: i64) {
        self.push_user_with(text, None, now_ms);
    }

    /// Adds what the user sent, with what the app adds for the model alone.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn push_user_with(&mut self, text: &str, hidden: Option<String>, now_ms: i64) {
        self.push_user_images(text, hidden, Vec::new(), now_ms);
    }

    /// [Self::push_user_with], with images: their parts come before the text, which is left out
    /// when it is empty and there are images.
    pub fn push_user_images(
        &mut self,
        text: &str,
        hidden: Option<String>,
        images: Vec<AttachmentRef>,
        now_ms: i64,
    ) {
        let id = self.mint();
        let mut parts = Vec::new();
        for image in images {
            parts.push(Part::Image {
                id: self.mint(),
                image,
            });
        }
        if !text.trim().is_empty() || parts.is_empty() {
            parts.push(Part::Text {
                id: self.mint(),
                text: text.to_owned(),
            });
        }
        self.messages.push(Message {
            id,
            role: Role::User,
            parts,
            created_ms: now_ms,
            completed_ms: Some(now_ms),
            status: Status::Done,
            model: None,
            hidden,
        });
    }

    /// The images of the user's latest message.
    pub fn last_user_images(&self) -> Vec<AttachmentRef> {
        self.messages
            .iter()
            .rfind(|message| message.role == Role::User)
            .map(|message| message.images().into_iter().cloned().collect())
            .unwrap_or_default()
    }

    /// What the app added for the model to the user's latest message, if anything.
    pub fn last_user_hidden(&self) -> Option<String> {
        self.messages
            .iter()
            .rfind(|message| message.role == Role::User)?
            .hidden
            .clone()
    }

    /// Takes back the last exchange (the user's message and any answer to it) and returns what
    /// the user had typed, so it can be sent again.
    pub fn retract_last_turn(&mut self) -> Option<String> {
        if self.is_running() {
            return None;
        }
        let user = self
            .messages
            .iter()
            .rposition(|message| message.role == Role::User)?;
        let text = self.messages[user].text();
        self.messages.truncate(user);
        self.open = None;
        Some(text)
    }

    /// What the running reply has been doing, oldest first: the last line of each text part and
    /// the tool calls, at most `max` of them. Empty while nothing was said or called yet.
    pub fn steps(&self, max: usize) -> Vec<Step> {
        let Some(message) = self.messages.last().filter(|message| message.is_running()) else {
            return Vec::new();
        };
        let mut steps: Vec<Step> = message
            .parts
            .iter()
            .rev()
            .filter_map(|part| match part {
                Part::Text { text, .. } => text
                    .lines()
                    .rev()
                    .map(str::trim)
                    .find(|line| !line.is_empty())
                    .map(|line| Step::Said(line.to_owned())),
                Part::Tool {
                    name, parent: None, ..
                } => Some(Step::Used(name.clone())),
                Part::Helper { agent, .. } => Some(Step::Used(agent.clone())),
                Part::Reasoning { .. }
                | Part::Compaction { .. }
                | Part::Ask { .. }
                | Part::Image { .. }
                | Part::Tool { .. } => None,
            })
            .take(max)
            .collect();
        steps.reverse();
        steps
    }

    /// Folds one event of a run into the conversation. Events outside a run are ignored.
    pub fn apply(&mut self, event: AgentEvent, now_ms: i64) {
        if event == AgentEvent::RunStarted {
            let id = self.mint();
            self.open = None;
            self.cli_session = None;
            self.limit_fresh = false;
            self.messages.push(Message {
                id,
                role: Role::Assistant,
                parts: Vec::new(),
                created_ms: now_ms,
                completed_ms: None,
                status: Status::Running,
                model: None,
                hidden: None,
            });
            return;
        }
        if !self.is_running() {
            return;
        }
        match event {
            AgentEvent::RunStarted => {}
            AgentEvent::ReasoningStart => self.begin(true),
            AgentEvent::TextStart => self.begin(false),
            AgentEvent::ReasoningDelta(delta) => self.append(true, &delta),
            AgentEvent::TextDelta(delta) => self.append(false, &delta),
            AgentEvent::ReasoningEnd | AgentEvent::TextEnd => self.open = None,
            AgentEvent::ToolStart {
                call_id,
                name,
                input,
            } => {
                self.open = None;
                let id = self.mint();
                self.current().parts.push(Part::Tool {
                    id,
                    call_id,
                    name,
                    input,
                    state: ToolState::Running,
                    parent: None,
                });
            }
            AgentEvent::SubToolStart {
                parent,
                call_id,
                name,
                input,
            } => {
                self.open = None;
                let id = self.mint();
                self.current().parts.push(Part::Tool {
                    id,
                    call_id,
                    name,
                    input,
                    state: ToolState::Running,
                    parent: Some(parent),
                });
            }
            AgentEvent::Model(model) => self.current().model = Some(model),
            AgentEvent::Session(id) => self.cli_session = Some(id),
            AgentEvent::HelperStart {
                call_id,
                agent,
                title,
                task,
            } => {
                self.open = None;
                let id = self.mint();
                self.current().parts.push(Part::Helper {
                    id,
                    call_id,
                    agent,
                    model: None,
                    task,
                    title,
                    state: ToolState::Running,
                    report: String::new(),
                    tokens: 0,
                    tool_uses: 0,
                    started_ms: now_ms,
                    ended_ms: None,
                });
            }
            AgentEvent::HelperModel { call_id, model } => {
                if let Some(Part::Helper { model: slot, .. }) = self.helper(&call_id) {
                    slot.get_or_insert(model);
                }
            }
            AgentEvent::HelperProgress {
                call_id,
                tokens,
                tool_uses,
            } => {
                if let Some(Part::Helper {
                    tokens: used,
                    tool_uses: calls,
                    ..
                }) = self.helper(&call_id)
                {
                    *used = tokens;
                    *calls = tool_uses;
                }
            }
            AgentEvent::HelperDone {
                call_id,
                report: text,
                tokens,
                tool_uses,
            } => {
                if let Some(Part::Helper {
                    report,
                    tokens: used,
                    tool_uses: calls,
                    ..
                }) = self.helper(&call_id)
                {
                    *report = text.chars().take(HELPER_REPORT_LIMIT).collect();
                    *used = tokens;
                    *calls = tool_uses;
                }
            }
            AgentEvent::ToolResult {
                call_id,
                preview,
                error,
            } => {
                if !self.settle_helper(&call_id, &preview, &error, now_ms) {
                    self.settle(&call_id, preview, error);
                }
            }
            AgentEvent::Ask {
                request_id,
                questions,
            } => {
                let id = self.mint();
                self.open = None;
                self.current().parts.push(Part::Ask {
                    id,
                    request_id,
                    questions,
                    reply: None,
                });
            }
            AgentEvent::ToolAwaitsApproval { call_id } => {
                self.settle_with(&call_id, |_| ToolState::AwaitingApproval);
            }
            AgentEvent::Usage(turn) => self.usage.add(&turn),
            AgentEvent::RateLimit(notice) => {
                // Of two warnings in one run, the more severe stays.
                let keep = self.limit_fresh && self.limit.is_some_and(|old| old.outranks(&notice));
                if !keep {
                    self.limit = Some(notice);
                }
                self.limit_fresh = true;
            }
            AgentEvent::RunFinished => {
                if !self.limit_fresh {
                    self.limit = None;
                }
                self.end(Status::Done, ToolState::Cancelled, now_ms);
            }
            AgentEvent::RunError { message } => self.end(
                Status::Failed(message),
                ToolState::Failed {
                    error: "Tool execution interrupted".to_owned(),
                },
                now_ms,
            ),
        }
    }

    /// The user stopped the run: open parts close, tools still running are cancelled, and the
    /// message is marked stopped. Whatever had streamed stays. Does nothing when nothing runs.
    pub fn finish_cancelled(&mut self, now_ms: i64) {
        if self.is_running() {
            self.end(Status::Stopped, ToolState::Cancelled, now_ms);
        }
    }

    /// Records what the user answered to the question `request_id`. False when no such question
    /// waits.
    pub fn answer_ask(&mut self, request_id: &str, answer: Reply) -> bool {
        let found = self
            .messages
            .iter_mut()
            .rev()
            .flat_map(|message| message.parts.iter_mut())
            .find_map(|part| match part {
                Part::Ask {
                    request_id: id,
                    reply: reply @ None,
                    ..
                } if id == request_id => Some(reply),
                _ => None,
            });
        match found {
            Some(reply) => {
                *reply = Some(answer);
                true
            }
            None => false,
        }
    }

    /// The helper part of `call_id`.
    fn helper(&mut self, call_id: &str) -> Option<&mut Part> {
        self.current()
            .parts
            .iter_mut()
            .find(|part| matches!(part, Part::Helper { call_id: id, .. } if id == call_id))
    }

    /// Ends the helper running under `call_id` with its answer. False when there is none.
    fn settle_helper(
        &mut self,
        call_id: &str,
        preview: &str,
        error: &Option<String>,
        now_ms: i64,
    ) -> bool {
        let Some(Part::Helper {
            state,
            report,
            ended_ms,
            ..
        }) = self.helper(call_id)
        else {
            return false;
        };
        if !state.is_running() {
            return true;
        }
        match error {
            Some(error) => {
                *state = ToolState::Failed {
                    error: error.clone(),
                }
            }
            None => {
                *state = ToolState::Completed {
                    preview: preview.chars().take(PREVIEW_LIMIT).collect(),
                };
                if report.is_empty() {
                    *report = preview.chars().take(HELPER_REPORT_LIMIT).collect();
                }
            }
        }
        *ended_ms = Some(now_ms);
        true
    }

    fn current(&mut self) -> &mut Message {
        self.messages
            .last_mut()
            .expect("a running message was checked")
    }

    fn begin(&mut self, reasoning: bool) {
        let id = self.mint();
        let message = self.current();
        let index = message.parts.len();
        message.parts.push(if reasoning {
            Part::Reasoning {
                id,
                text: String::new(),
            }
        } else {
            Part::Text {
                id,
                text: String::new(),
            }
        });
        self.open = Some(if reasoning {
            Open::Reasoning(index)
        } else {
            Open::Text(index)
        });
    }

    /// Appends to the open part of that kind, starting one when a delta comes without a start.
    fn append(&mut self, reasoning: bool, delta: &str) {
        let wanted = |open: Option<Open>| match open {
            Some(Open::Reasoning(index)) if reasoning => Some(index),
            Some(Open::Text(index)) if !reasoning => Some(index),
            _ => None,
        };
        if wanted(self.open).is_none() {
            self.begin(reasoning);
        }
        let Some(index) = wanted(self.open) else {
            return;
        };
        if let Some(Part::Text { text, .. } | Part::Reasoning { text, .. }) =
            self.current().parts.get_mut(index)
        {
            text.push_str(delta);
        }
    }

    fn settle(&mut self, call_id: &str, preview: String, error: Option<String>) {
        let tool = self.current().parts.iter().find_map(|part| match part {
            Part::Tool {
                call_id: id, name, ..
            } if id == call_id => Some(name.clone()),
            _ => None,
        });
        // A Pine tool's answer is kept as the short card the pane draws from it, cut out of the
        // whole text (the transcript would keep only its start).
        let card = tool.and_then(|tool| pine::digest(&tool, &preview));
        self.settle_with(call_id, |_| match error {
            Some(error) => ToolState::Failed { error },
            None => ToolState::Completed {
                preview: card.unwrap_or_else(|| preview.chars().take(PREVIEW_LIMIT).collect()),
            },
        });
    }

    /// Gives the call still running under `call_id` the state `next` makes.
    fn settle_with(&mut self, call_id: &str, next: impl FnOnce(&ToolState) -> ToolState) {
        let found = self.current().parts.iter_mut().find_map(|part| match part {
            Part::Tool {
                call_id: id, state, ..
            } if id == call_id && state.is_running() => Some(state),
            _ => None,
        });
        if let Some(state) = found {
            *state = next(state);
        }
    }

    /// Closes the running message: no part stays open, a tool still running becomes `unfinished`.
    fn end(&mut self, status: Status, unfinished: ToolState, now_ms: i64) {
        self.open = None;
        let message = self.current();
        for part in &mut message.parts {
            match part {
                Part::Tool { state, .. } if state.is_running() => *state = unfinished.clone(),
                Part::Helper {
                    state, ended_ms, ..
                } if state.is_running() => {
                    *state = unfinished.clone();
                    *ended_ms = Some(now_ms);
                }
                part => skip_unanswered(part),
            }
        }
        message.status = status;
        message.completed_ms = Some(now_ms);
    }
}

/// A question nobody answered before its run ended is skipped.
fn skip_unanswered(part: &mut Part) {
    if let Part::Ask {
        reply: reply @ None,
        ..
    } = part
    {
        *reply = Some(Reply::Skipped);
    }
}
