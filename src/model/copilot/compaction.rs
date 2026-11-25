//! Conversation compaction: what the "/compact" command and the automatic trigger do to a
//! [Transcript]. Pure. The whole transcript stays visible; a marker message holds a summary, and
//! the model is replayed that summary in place of everything before the marker.

use super::{Message, Part, Role, Status, Transcript};

/// The context (tokens) above which a new message is preceded by an automatic compaction.
pub const AUTO_COMPACT_TOKENS: u64 = 150_000;

/// Heads the summary when it is replayed to the model.
pub const SUMMARY_PREFIX: &str = "Summary of the earlier conversation (from degenview):";

/// Messages kept out of the summary: this many of the latest user turns, when the conversation
/// has more than [KEEP_ABOVE] messages after the previous marker.
const KEEP_TURNS: usize = 2;
const KEEP_ABOVE: usize = 4;

/// What the summary job is told to be.
pub const COMPACT_SYSTEM: &str = "You write a compact, factual summary of a conversation between a trader and a chart assistant, so that the conversation can continue from the summary alone. Output only the summary, as short plain paragraphs or bullets, no preamble. Keep every symbol, timeframe, price, level, drawing id (and what the drawing marks), indicator setting, decision and constraint the user stated, and the questions still open. Say what was done, what is in progress and what comes next. Do not invent anything and do not call tools.";

/// The request of the summary job: `conversation` is the earlier messages as text.
pub fn summary_request(conversation: &str) -> String {
    format!(
        "Here is the conversation so far:\n\n<conversation>\n{conversation}\n</conversation>\n\nWrite the summary now."
    )
}

/// A "/" command typed in the composer.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Command {
    Compact,
    /// Start a new chat, as the header's New chat does.
    New,
    /// A command the composer does not know, as typed (without the slash).
    Unknown(String),
}

/// The command `text` is, if it is one: a leading "/" and a word. "/compact" alone (trimmed) is
/// [Command::Compact] and "/new" alone [Command::New]; anything else that looks like a command is [Command::Unknown]. A slash
/// followed by something else (a path, a fraction) is an ordinary message.
pub fn parse_command(text: &str) -> Option<Command> {
    let text = text.trim();
    let word = text.strip_prefix('/')?.split_whitespace().next()?;
    if !word
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return None;
    }
    if text == "/compact" {
        Some(Command::Compact)
    } else if text == "/new" {
        Some(Command::New)
    } else {
        Some(Command::Unknown(word.to_owned()))
    }
}

/// What a turn of a conversation is, for [compaction_point].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TurnKind {
    User,
    Reply,
    /// A compaction marker.
    Marker,
}

/// Where a compaction marker would go in a conversation of `kinds`: the turns before it are
/// summarised, those after it are replayed as they are. The latest two user turns stay out of the
/// summary when more than four turns follow the previous marker, else everything is summarised.
/// `None` when nothing new is left to summarise.
pub fn compaction_point(kinds: &[TurnKind]) -> Option<usize> {
    let from = kinds
        .iter()
        .rposition(|kind| *kind == TurnKind::Marker)
        .map_or(0, |marker| marker + 1);
    let fresh = kinds.len() - from;
    if fresh == 0 {
        return None;
    }
    if fresh > KEEP_ABOVE {
        let users: Vec<usize> = (from..kinds.len())
            .filter(|&i| kinds[i] == TurnKind::User)
            .collect();
        if users.len() >= KEEP_TURNS {
            let keep_from = users[users.len() - KEEP_TURNS];
            if keep_from > from {
                return Some(keep_from);
            }
        }
    }
    Some(kinds.len())
}

impl Transcript {
    /// Where a compaction marker would go: see [compaction_point]. `None` while a reply is running.
    pub fn compaction_point(&self) -> Option<usize> {
        if self.is_running() {
            return None;
        }
        let kinds: Vec<TurnKind> = self
            .messages
            .iter()
            .map(|message| {
                if message.compaction().is_some() {
                    TurnKind::Marker
                } else if message.role == Role::User {
                    TurnKind::User
                } else {
                    TurnKind::Reply
                }
            })
            .collect();
        compaction_point(&kinds)
    }

    /// Whether the next message should be preceded by a compaction: the context of the latest
    /// turn is over [AUTO_COMPACT_TOKENS] and there is something to summarise.
    pub fn wants_compaction(&self) -> bool {
        self.usage.context() > AUTO_COMPACT_TOKENS && self.compaction_point().is_some()
    }

    /// Puts a marker holding `summary` at `point` (from [Self::compaction_point]) and forgets the
    /// measured context. False, and nothing changed, when the point no longer fits or a reply is
    /// running.
    pub fn insert_compaction(&mut self, point: usize, summary: &str, now_ms: i64) -> bool {
        let summary = summary.trim();
        if self.is_running() || point > self.messages.len() || summary.is_empty() {
            return false;
        }
        let id = self.mint();
        let part = Part::Compaction {
            id: self.mint(),
            summary: summary.to_owned(),
        };
        self.messages.insert(
            point,
            Message {
                id,
                role: Role::Assistant,
                parts: vec![part],
                created_ms: now_ms,
                completed_ms: Some(now_ms),
                status: Status::Done,
                model: None,
                hidden: None,
            },
        );
        self.open = None;
        self.usage.reset_context();
        true
    }
}
