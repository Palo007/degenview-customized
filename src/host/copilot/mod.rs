//! Runs the co-pilot's backend on a worker thread and folds what it streams into a
//! [Transcript]. The pane starts a [Run], polls it once a frame, and drops it to stop it; the
//! thread ends at its next piece of text and its late events go nowhere.

use crate::mcp::session::SessionOptions;
use crate::mcp::state::McpShared;
use crate::model::attachment::{Attachment, AttachmentRef};
use crate::model::copilot::{
    AgentEvent, Message, Part, Reply, Role, SUMMARY_PREFIX, Status, Transcript,
};
use crate::service::llm::backend::{AgentBackend, AgentTurn, Replies};
use crate::service::llm::report::ErrorReport;
use crate::service::llm::{ChatMessage, LlmError};
use eframe::egui;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};

pub mod compact;
pub mod history;
mod prompt;
pub mod range;
pub mod resume;
#[cfg(test)]
mod resume_tests;
pub mod rules;
#[cfg(test)]
mod tests;
pub mod title;
pub mod tools;
mod view;

pub use prompt::{with_helpers, with_web};
pub use view::{ChartContext, FocusedChart, VisibleRange};

/// What a run needs to use the chart tools: the app's MCP state, the pane it answers to and the
/// tools the user already allowed for this chat.
#[derive(Clone)]
pub struct ToolAccess {
    pub shared: Arc<McpShared>,
    pub owner: u64,
    pub allowed: Vec<String>,
}

/// How a run ended.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Ended {
    Finished,
    Stopped,
    Failed(ErrorReport),
    /// Claude Code is missing or signed out: Settings is where that is fixed.
    SetUp(ErrorReport),
}

enum Event {
    Agent(AgentEvent),
    Done(Result<(), LlmError>),
}

/// A turn in flight. Dropping it asks the worker to stop, and its credential for the chart tools
/// is revoked as the worker ends.
pub struct Run {
    rx: Receiver<Event>,
    cancel: Arc<AtomicBool>,
    /// A part has finished since the pane last saved the conversation.
    checkpoint: bool,
    /// Where the answers to the model's questions go; none when it cannot ask.
    replies: Option<Replies>,
}

impl Drop for Run {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Run {
    /// Starts `turn` on its own thread. `ctx` is repainted whenever something arrives. With
    /// `tools`, the worker first takes a credential for the app's MCP server (held until the run
    /// ends) and gives the turn the chart tools; without it the turn has none.
    pub fn start(
        ctx: &egui::Context,
        backend: Box<dyn AgentBackend>,
        turn: AgentTurn,
        tools: Option<ToolAccess>,
    ) -> Result<Self, ErrorReport> {
        let (sender, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let repaint = ctx.clone();
        std::thread::Builder::new()
            .name("copilot-agent".to_owned())
            .spawn(move || {
                let events = sender.clone();
                let wake = repaint.clone();
                let result = run(
                    backend.as_ref(),
                    turn,
                    tools,
                    &flag,
                    &repaint,
                    &mut |event| {
                        let _ = events.send(Event::Agent(event));
                        wake.request_repaint();
                    },
                );
                let _ = sender.send(Event::Done(result));
                repaint.request_repaint();
            })
            .map_err(|_| ErrorReport::message("Could not start the request."))?;
        Ok(Self {
            rx,
            cancel,
            checkpoint: false,
            replies: None,
        })
    }

    /// Lets the user answer the model's questions: `replies` is the one the backend reads.
    pub fn with_replies(mut self, replies: Replies) -> Self {
        self.replies = Some(replies);
        self
    }

    /// Answers the question `request_id` the model asked, in `transcript` and to the run.
    pub fn answer(&self, transcript: &mut Transcript, request_id: &str, reply: Reply) {
        if transcript.answer_ask(request_id, reply.clone())
            && let Some(replies) = &self.replies
        {
            replies.give(request_id, reply);
        }
    }

    /// Folds what has arrived into `transcript`. Returns how the run ended once it has.
    pub fn poll(&mut self, transcript: &mut Transcript, now_ms: i64) -> Option<Ended> {
        loop {
            match self.rx.try_recv() {
                Ok(Event::Agent(event)) => {
                    self.checkpoint |= matches!(
                        event,
                        AgentEvent::TextEnd
                            | AgentEvent::ReasoningEnd
                            | AgentEvent::ToolResult { .. }
                            | AgentEvent::ToolAwaitsApproval { .. }
                            | AgentEvent::Ask { .. }
                    );
                    transcript.apply(event, now_ms);
                }
                Ok(Event::Done(Ok(()))) => {
                    transcript.apply(AgentEvent::RunFinished, now_ms);
                    return Some(Ended::Finished);
                }
                Ok(Event::Done(Err(LlmError::Cancelled))) => {
                    transcript.finish_cancelled(now_ms);
                    return Some(Ended::Stopped);
                }
                Ok(Event::Done(Err(error))) => {
                    let needs_setup = matches!(error, LlmError::NotInstalled | LlmError::SignedOut);
                    return Some(match fail(transcript, error.report(), now_ms) {
                        Ended::Failed(report) if needs_setup => Ended::SetUp(report),
                        ended => ended,
                    });
                }
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => {
                    let report = ErrorReport::message("The assistant stopped unexpectedly.");
                    return Some(fail(transcript, report, now_ms));
                }
            }
        }
    }

    /// Whether a part has finished since the last call, so the conversation is worth saving.
    pub fn take_checkpoint(&mut self) -> bool {
        std::mem::take(&mut self.checkpoint)
    }

    /// Stops the run at once: what had streamed stays, and the thread follows when it next
    /// yields.
    pub fn stop(self, transcript: &mut Transcript, now_ms: i64) {
        self.cancel.store(true, Ordering::Relaxed);
        transcript.finish_cancelled(now_ms);
    }
}

fn fail(transcript: &mut Transcript, report: ErrorReport, now_ms: i64) -> Ended {
    transcript.apply(
        AgentEvent::RunError {
            message: report.headline.clone(),
        },
        now_ms,
    );
    Ended::Failed(report)
}

/// One run: the chart tools when asked for, then the backend's turn. The credential for the tools
/// lives until this returns.
fn run(
    backend: &dyn AgentBackend,
    mut turn: AgentTurn,
    tools: Option<ToolAccess>,
    cancel: &AtomicBool,
    repaint: &egui::Context,
    emit: &mut dyn FnMut(AgentEvent),
) -> Result<(), LlmError> {
    let _tools = match tools {
        Some(access) => {
            let options = SessionOptions {
                owner: access.owner,
                allowed: access.allowed,
                run_tools: None,
            };
            let connected = tools::connect(&access.shared, options, cancel, &|| {
                repaint.request_repaint()
            })?;
            turn.mcp = Some(connected.link.clone());
            Some(connected)
        }
        None => None,
    };
    backend.run_turn(turn, cancel, emit)
}

/// The turn to ask for: the conversation so far, ending with what the user just sent. `context`
/// is the chart in front of the user when the turn will have the chart tools, `None` when it has
/// none.
pub fn turn(transcript: &Transcript, model: String, context: Option<&ChartContext>) -> AgentTurn {
    let mut messages = chat_messages(transcript);
    if let Some(context) = context
        && let Some(last) = messages
            .last_mut()
            .filter(|message| message.role == crate::service::llm::Role::User)
    {
        last.content.push_str(&context.block());
    }
    AgentTurn {
        model,
        system: prompt::system_prompt(context.is_some()),
        messages,
        mcp: None,
        resume: None,
    }
}

/// The conversation as the model reads it: what each side said, in words. Work, reasoning and
/// failed answers are left out, and neighbours of one role are joined, as providers want turns to
/// alternate.
pub fn chat_messages(transcript: &Transcript) -> Vec<ChatMessage> {
    replay_with(transcript.messages(), Some(&load_from_disk))
}

/// Reads a saved image back from the images folder.
fn load_from_disk(image: &AttachmentRef) -> std::io::Result<Attachment> {
    let dir = crate::service::attachment::dir()
        .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))?;
    crate::service::attachment::load(&dir, image)
}

/// How many of the latest user messages with images still send the pictures; older ones are
/// named in words.
pub const IMAGE_MESSAGES: usize = 2;

/// Loads the bytes of a saved image.
pub type ImageLoader<'a> = &'a dyn Fn(&AttachmentRef) -> std::io::Result<Attachment>;

/// What the model is told of `all`. Everything up to the latest compaction marker is replaced by
/// its summary, a message of its own; the rest is replayed as it was said.
pub fn replay(all: &[Message]) -> Vec<ChatMessage> {
    replay_with(all, None)
}

/// [replay], with the images of the last [IMAGE_MESSAGES] user messages that have any loaded by
/// `load`. Every other image, and one that cannot be read, is a line of text: `[image: name]`
/// (`[image: name — file missing]` for a missing file). Without `load` all are text, which is
/// what the summary, the title and the resume check read.
pub fn replay_with(all: &[Message], load: Option<ImageLoader<'_>>) -> Vec<ChatMessage> {
    let mut messages: Vec<ChatMessage> = Vec::new();
    let mut fixed = 0;
    let mut rest = all;
    if let Some(marker) = all
        .iter()
        .rposition(|message| message.compaction().is_some())
    {
        if let Some(summary) = all[marker].compaction() {
            messages.push(ChatMessage::user(format!(
                "{SUMMARY_PREFIX}\n\n{}",
                summary.trim()
            )));
            fixed = 1;
        }
        rest = &all[marker + 1..];
    }
    // The positions in `all` of the user messages whose images are sent as pictures.
    let carries: Vec<usize> = all
        .iter()
        .enumerate()
        .skip(all.len() - rest.len())
        .filter(|(_, message)| message.role == Role::User && !message.images().is_empty())
        .map(|(at, _)| at)
        .rev()
        .take(IMAGE_MESSAGES)
        .collect();
    for (at, message) in all.iter().enumerate().skip(all.len() - rest.len()) {
        if matches!(message.status, Status::Failed(_) | Status::Running)
            && message.role == Role::Assistant
        {
            continue;
        }
        let mut text = said(message.parts.as_slice());
        let mut images = Vec::new();
        for image in message.images() {
            let sent = load
                .filter(|_| carries.contains(&at))
                .map(|load| load(image));
            match sent {
                Some(Ok(found)) => images.push(found),
                Some(Err(error)) if error.kind() == std::io::ErrorKind::NotFound => {
                    let name = image.placeholder();
                    let name = name.trim_end_matches(']');
                    push_line(&mut text, &format!("{name} \u{2014} file missing]"));
                }
                _ => push_line(&mut text, &image.placeholder()),
            }
        }
        if text.is_empty() && images.is_empty() {
            continue;
        }
        if let Some(hidden) = message
            .hidden
            .as_deref()
            .filter(|_| message.role == Role::User)
        {
            text.push_str("\n\n");
            text.push_str(hidden.trim());
        }
        let role = match message.role {
            Role::User => crate::service::llm::Role::User,
            Role::Assistant => crate::service::llm::Role::Assistant,
        };
        let mergeable = messages.len() > fixed;
        match messages.last_mut() {
            Some(last) if last.role == role && mergeable => {
                if !last.content.is_empty() && !text.is_empty() {
                    last.content.push_str("\n\n");
                }
                last.content.push_str(&text);
                last.images.extend(images);
            }
            _ => messages.push(match role {
                crate::service::llm::Role::User => ChatMessage::user_with(text, images),
                crate::service::llm::Role::Assistant => ChatMessage::assistant(text),
            }),
        }
    }
    messages
}

/// Adds `line` to `text` as a paragraph of its own.
fn push_line(text: &mut String, line: &str) {
    if !text.is_empty() {
        text.push_str("\n\n");
    }
    text.push_str(line);
}

fn said(parts: &[Part]) -> String {
    parts
        .iter()
        .filter_map(|part| match part {
            Part::Text { text, .. } if !text.trim().is_empty() => Some(text.trim()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}
