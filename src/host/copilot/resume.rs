//! Continuing a chat's CLI conversation with `--resume`, or replaying the chat as text. The app's
//! history is authoritative: the CLI conversation is used only while it holds exactly what the
//! chat says up to the new message, and never otherwise.

use super::replay;
use crate::model::copilot::{CliSession, Message, Role};

/// Why a turn starts a fresh CLI conversation and replays the chat as text.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Fallback {
    /// The chat has no CLI conversation yet (or its id is not one the CLI makes).
    NoSession,
    /// The turn is asked of another model than the conversation was.
    ModelChanged,
    /// A compaction came after the conversation: it still holds what the summary replaced.
    Compacted,
    /// The messages the conversation covers are not the ones the chat has now.
    Edited,
    /// What follows the covered messages is not exactly one new user message.
    NotNext,
}

/// The session to continue for the turn that answers the last message of `all` with `model`,
/// or why there is none.
pub fn plan(cli: Option<&CliSession>, all: &[Message], model: &str) -> Result<String, Fallback> {
    let cli = cli
        .filter(|cli| is_id(&cli.id))
        .ok_or(Fallback::NoSession)?;
    if cli.model.trim() != model.trim() {
        return Err(Fallback::ModelChanged);
    }
    if all
        .iter()
        .any(|message| message.compaction().is_some() && message.created_ms > cli.at_ms)
    {
        return Err(Fallback::Compacted);
    }
    let covered = all.get(..cli.covers).ok_or(Fallback::Edited)?;
    if fingerprint(covered) != cli.fingerprint {
        return Err(Fallback::Edited);
    }
    match &all[cli.covers..] {
        [last] if last.role == Role::User => Ok(cli.id.clone()),
        _ => Err(Fallback::NotNext),
    }
}

/// What a turn that ended well leaves: the conversation `id` holds all of `all`.
pub fn remember(id: String, model: &str, all: &[Message], now_ms: i64) -> CliSession {
    CliSession {
        id,
        model: model.trim().to_owned(),
        covers: all.len(),
        fingerprint: fingerprint(all),
        at_ms: now_ms,
    }
}

/// A hash of what the model is told of `messages` (FNV-1a: stable across versions, and not a
/// secret).
pub fn fingerprint(messages: &[Message]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |bytes: &[u8]| {
        for byte in bytes {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    };
    for message in replay(messages) {
        feed(&[message.role as u8]);
        feed(message.content.as_bytes());
        feed(&[0xff]);
    }
    // The text names an image by its file name only; the picture itself counts too.
    for image in messages.iter().flat_map(Message::images) {
        feed(image.id.as_bytes());
        feed(&[0xfe]);
    }
    hash
}

/// A session id as the CLI writes it: letters, digits and hyphens.
fn is_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}
