//! Saved co-pilot conversations: what a [Library] keeps, how it is capped, and how a conversation
//! that was cut short by the app closing is repaired when it is read back. Pure: the host reads
//! and writes the one setting that holds a library.

use super::{Effort, Message, Part, Pick, Reply, Role, Status, ToolState, UsageTotals};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The local setting that holds every saved conversation. It never syncs.
pub const KEY: &str = "copilot.history";
/// What a conversation is called until it has a better name.
pub const DEFAULT_TITLE: &str = "New chat";
/// Said of a reply that was still being written when the app closed.
pub const INTERRUPTED: &str = "Interrupted: degenview closed before the reply finished.";
/// Said of a tool call that was still running when the app closed.
pub const RESTART_TOOL: &str = "Execution interrupted by restart";

const MAX_SESSIONS: usize = 50;
const MAX_MESSAGES: usize = 200;
const MAX_TEXT_CHARS: usize = 60_000;
const MAX_TOOL_CHARS: usize = 4_000;
const MAX_TOTAL_CHARS: usize = 2_000_000;
/// The longest name a person can give a conversation.
pub const MAX_TITLE_CHARS: usize = 80;

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Session {
    pub id: String,
    pub title: String,
    pub created_ms: i64,
    pub updated_ms: i64,
    pub archived: bool,
    pub messages: Vec<Message>,
    /// What the conversation has used. Old saves have none.
    pub usage: UsageTotals,
    /// The model the person picked for this chat, as the CLI names it. Old saves have none, and
    /// then the default of Settings applies.
    pub model: Option<String>,
    /// The effort the person picked, as `--effort` names it. None is the CLI's own default.
    pub effort: Option<String>,
    /// The chart range this conversation explains, for a chat started by "Explain range". Old
    /// saves and ordinary chats have none.
    pub range: Option<RangeBinding>,
    /// The CLI conversation that holds the messages up to `cli.covers`, to continue with
    /// `--resume`. Old saves and chats never run have none.
    pub cli: Option<CliSession>,
}

/// A CLI conversation of a chat (see `host::copilot::resume`): what it covers, to tell whether
/// it can still be continued.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct CliSession {
    /// The CLI's session id.
    pub id: String,
    /// The model the turn was asked with; another model starts a fresh session.
    pub model: String,
    /// How many messages of the chat the session holds, replies included.
    pub covers: usize,
    /// A hash of what the model is told of those messages.
    pub fingerprint: u64,
    /// When the turn that made it ended (ms): a compaction after it is not in the session.
    pub at_ms: i64,
}

/// The chart range an "Explain range" conversation is bound to: the chart it was drawn on and the
/// open times of the first and last bar it holds.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct RangeBinding {
    pub chart_id: String,
    pub from_ms: i64,
    pub to_ms: i64,
}

impl Session {
    /// What this chat is asked with. An effort this version does not know is dropped.
    pub fn pick(&self) -> Pick {
        Pick {
            model: self.model.clone().filter(|model| !model.trim().is_empty()),
            effort: self.effort.as_deref().and_then(Effort::parse),
        }
    }

    pub fn has_default_title(&self) -> bool {
        self.title == DEFAULT_TITLE
    }

    fn chars(&self) -> usize {
        self.messages
            .iter()
            .flat_map(|message| &message.parts)
            .map(|part| match part {
                Part::Text { text, .. } | Part::Reasoning { text, .. } => text.chars().count(),
                Part::Compaction { summary, .. } => summary.chars().count(),
                Part::Ask { questions, .. } => questions
                    .iter()
                    .map(|question| question.question.chars().count())
                    .sum(),
                Part::Helper { task, report, .. } => task.chars().count() + report.chars().count(),
                Part::Tool { input, state, .. } => {
                    input.to_string().len()
                        + match state {
                            ToolState::Completed { preview } => preview.chars().count(),
                            ToolState::Failed { error } => error.chars().count(),
                            _ => 0,
                        }
                }
            })
            .sum()
    }
}

/// One row of the session menu.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SessionSummary {
    pub id: String,
    pub title: String,
    pub updated_ms: i64,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Library {
    sessions: Vec<Session>,
}

impl Library {
    pub fn is_empty(&self) -> bool {
        self.sessions.is_empty()
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.sessions.len()
    }

    pub fn get(&self, id: &str) -> Option<&Session> {
        self.sessions.iter().find(|session| session.id == id)
    }

    pub fn contains(&self, id: &str) -> bool {
        self.get(id).is_some()
    }

    /// The saved conversations, newest first, at most `limit`.
    pub fn summaries(&self, limit: usize) -> Vec<SessionSummary> {
        let mut shown: Vec<&Session> = self.sessions.iter().filter(|s| !s.archived).collect();
        shown.sort_by(|a, b| (b.updated_ms, &b.id).cmp(&(a.updated_ms, &a.id)));
        shown
            .into_iter()
            .take(limit)
            .map(|session| SessionSummary {
                id: session.id.clone(),
                title: session.title.clone(),
                updated_ms: session.updated_ms,
            })
            .collect()
    }

    /// Starts a conversation with what has been said so far. Does nothing for an id in use.
    pub fn create(&mut self, id: &str, messages: &[Message], now_ms: i64) {
        if self.contains(id) {
            return;
        }
        self.sessions.push(Session {
            id: id.to_owned(),
            title: DEFAULT_TITLE.to_owned(),
            created_ms: now_ms,
            updated_ms: now_ms,
            archived: false,
            messages: messages.to_vec(),
            usage: UsageTotals::default(),
            model: None,
            effort: None,
            range: None,
            cli: None,
        });
        self.trim();
    }

    /// [Library::create] for a conversation that explains a chart range, named `title` from the
    /// start (a chosen name, so no generated one replaces it).
    pub fn create_bound(
        &mut self,
        id: &str,
        messages: &[Message],
        title: &str,
        binding: &RangeBinding,
        now_ms: i64,
    ) {
        self.create(id, messages, now_ms);
        if let Some(session) = self.sessions.iter_mut().find(|s| s.id == id) {
            session.range = Some(binding.clone());
        }
        self.rename(id, title);
    }

    /// Remembers the model and effort a chat is asked with. False when it is no longer saved.
    pub fn set_pick(&mut self, id: &str, pick: &Pick) -> bool {
        let Some(session) = self.sessions.iter_mut().find(|s| s.id == id) else {
            return false;
        };
        session.model = pick.model.clone();
        session.effort = pick.effort.map(|effort| effort.value().to_owned());
        true
    }

    /// [Library::save_messages] and the usage the conversation has accumulated.
    pub fn save_transcript(
        &mut self,
        id: &str,
        messages: &[Message],
        usage: &UsageTotals,
        now_ms: i64,
    ) -> bool {
        if let Some(session) = self.sessions.iter_mut().find(|s| s.id == id) {
            session.usage = usage.clone();
        }
        self.save_messages(id, messages, now_ms)
    }

    /// Replaces a conversation's messages. A conversation that is gone (cleared in Settings) is
    /// not brought back: returns false.
    pub fn save_messages(&mut self, id: &str, messages: &[Message], now_ms: i64) -> bool {
        let Some(session) = self.sessions.iter_mut().find(|s| s.id == id) else {
            return false;
        };
        session.messages = messages.to_vec();
        session.updated_ms = now_ms;
        self.trim();
        self.contains(id)
    }

    /// Remembers the CLI conversation of a chat (none forgets it). False when it is no longer saved.
    pub fn set_cli(&mut self, id: &str, cli: Option<CliSession>) -> bool {
        let Some(session) = self.sessions.iter_mut().find(|s| s.id == id) else {
            return false;
        };
        session.cli = cli;
        true
    }

    /// A name the person chose. Always wins over a generated one.
    pub fn rename(&mut self, id: &str, title: &str) -> bool {
        let title: String = title
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(MAX_TITLE_CHARS)
            .collect();
        match self.sessions.iter_mut().find(|s| s.id == id) {
            Some(session) if !title.is_empty() => {
                session.title = title;
                true
            }
            _ => false,
        }
    }

    /// A generated title, kept only while the conversation still has the default one.
    pub fn set_generated_title(&mut self, id: &str, title: &str) -> bool {
        match self.sessions.iter_mut().find(|s| s.id == id) {
            Some(session) if session.has_default_title() && !title.trim().is_empty() => {
                session.title = title.trim().to_owned();
                true
            }
            _ => false,
        }
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.sessions.len();
        self.sessions.retain(|session| session.id != id);
        self.sessions.len() != before
    }

    /// Repairs what the app's closing cut short: a reply still running is marked interrupted, a
    /// tool call still running failed. Nothing is replayed. Returns whether anything changed.
    pub fn recover(&mut self) -> bool {
        let mut changed = false;
        for message in self
            .sessions
            .iter_mut()
            .flat_map(|session| session.messages.iter_mut())
            .filter(|message| message.role == Role::Assistant)
        {
            for part in &mut message.parts {
                if let Part::Tool { state, .. } | Part::Helper { state, .. } = part
                    && state.is_running()
                {
                    *state = ToolState::Failed {
                        error: RESTART_TOOL.to_owned(),
                    };
                    changed = true;
                }
                if let Part::Ask {
                    reply: reply @ None,
                    ..
                } = part
                {
                    *reply = Some(Reply::Skipped);
                    changed = true;
                }
            }
            if message.is_running() {
                message.status = Status::Failed(INTERRUPTED.to_owned());
                message.completed_ms.get_or_insert(message.created_ms);
                changed = true;
            }
        }
        changed
    }

    /// Applies every cap: part sizes, messages per conversation, conversations, total size.
    /// Drops the oldest first, and never leaves a conversation starting with a reply.
    pub fn trim(&mut self) {
        for session in &mut self.sessions {
            for message in &mut session.messages {
                for part in &mut message.parts {
                    cap_part(part);
                }
            }
            if session.messages.len() > MAX_MESSAGES {
                let extra = session.messages.len() - MAX_MESSAGES;
                session.messages.drain(..extra);
            }
            let lead = session
                .messages
                .iter()
                .take_while(|message| {
                    message.role == Role::Assistant && message.compaction().is_none()
                })
                .count();
            session.messages.drain(..lead);
        }
        self.sessions
            .sort_by(|a, b| (b.updated_ms, &b.id).cmp(&(a.updated_ms, &a.id)));
        self.sessions.truncate(MAX_SESSIONS);
        let mut total: usize = self.sessions.iter().map(Session::chars).sum();
        while total > MAX_TOTAL_CHARS && self.sessions.len() > 1 {
            if let Some(oldest) = self.sessions.pop() {
                total -= oldest.chars();
            }
        }
        // One conversation alone over the cap: its oldest messages go.
        let alone = self.sessions.len() == 1;
        if let Some(only) = self.sessions.first_mut().filter(|_| alone) {
            while only.chars() > MAX_TOTAL_CHARS && only.messages.len() > 1 {
                only.messages.remove(0);
                let lead = only
                    .messages
                    .iter()
                    .take_while(|message| {
                        message.role == Role::Assistant && message.compaction().is_none()
                    })
                    .count();
                only.messages.drain(..lead);
            }
        }
    }
}

fn cut(text: &mut String, max: usize) {
    if let Some((index, _)) = text.char_indices().nth(max) {
        text.truncate(index);
        text.push('\u{2026}');
    }
}

fn cap_part(part: &mut Part) {
    match part {
        Part::Text { text, .. } | Part::Reasoning { text, .. } => cut(text, MAX_TEXT_CHARS),
        Part::Compaction { summary, .. } => cut(summary, MAX_TEXT_CHARS),
        Part::Ask { .. } => {}
        Part::Helper {
            task,
            report,
            state,
            ..
        } => {
            cut(task, MAX_TOOL_CHARS);
            cut(report, MAX_TOOL_CHARS);
            match state {
                ToolState::Completed { preview } => cut(preview, MAX_TOOL_CHARS),
                ToolState::Failed { error } => cut(error, MAX_TOOL_CHARS),
                _ => {}
            }
        }
        Part::Tool { input, state, .. } => {
            let json = input.to_string();
            if json.chars().count() > MAX_TOOL_CHARS {
                let mut short = json;
                cut(&mut short, MAX_TOOL_CHARS);
                *input = Value::String(short);
            }
            match state {
                ToolState::Completed { preview } => cut(preview, MAX_TOOL_CHARS),
                ToolState::Failed { error } => cut(error, MAX_TOOL_CHARS),
                _ => {}
            }
        }
    }
}
