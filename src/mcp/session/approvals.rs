//! What the co-pilot's pane and the app say to each other about a question the model raised.
//!
//! The question itself lives in the app's [`ConfirmationBook`](crate::mcp::confirm::ConfirmationBook)
//! (the global dialog shows it too). This is the part the pane can reach with only the shared MCP
//! state: a board of the open questions of session credentials, the answers the pane gives, and a
//! signal that wakes a call that waits for an answer. The app publishes the board and takes the
//! answers once a frame (`ConfirmationHost::tick`); nothing here blocks.

use crate::mcp::confirm::PendingView;
use crate::mcp::state::McpShared;
use degenview_market_core::lock::lock;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tokio::sync::watch;

/// How long a pane that drew a question keeps the global dialog from showing it too.
const SHOWN_FOR: Duration = Duration::from_secs(2);

/// What the user chose for a question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Deny,
    /// Yes, this once.
    Once,
    /// Yes, and no more questions about this tool for the rest of the chat.
    ForChat,
    /// Yes, and no more questions about this tool in any chat: the pane saves a rule for it.
    Always,
}

/// An answer the pane gave, waiting for the app to take it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Question {
        id: u64,
        choice: Choice,
    },
    /// Every open question of a pane is declined (Stop).
    Owner(u64),
}

/// An open question of a session credential, as the pane shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionQuestion {
    pub owner: u64,
    pub tool: String,
    /// "Allow for this chat" is offered: false for the commands that always ask.
    pub reusable: bool,
    pub view: PendingView,
    pub published: Instant,
}

impl SessionQuestion {
    /// The time left to answer, from when the board was published.
    pub fn expires_in(&self, now: Instant) -> Duration {
        self.view
            .expires_in
            .saturating_sub(now.saturating_duration_since(self.published))
    }
}

pub(in crate::mcp) struct Approvals {
    settled: watch::Sender<u64>,
    board: Mutex<Vec<SessionQuestion>>,
    answers: Mutex<Vec<Answer>>,
    shown: Mutex<Vec<(u64, Instant)>>,
    /// The latest questions nobody answered in time (the ids are never reused).
    expired: Mutex<Vec<u64>>,
}

/// How many expired questions are remembered; a call looks for its own right after it wakes.
const EXPIRED_KEPT: usize = 64;

impl Default for Approvals {
    fn default() -> Self {
        Self {
            settled: watch::channel(0).0,
            board: Mutex::new(Vec::new()),
            answers: Mutex::new(Vec::new()),
            shown: Mutex::new(Vec::new()),
            expired: Mutex::new(Vec::new()),
        }
    }
}

impl McpShared {
    /// A receiver that sees every later [`Self::notify_settled`].
    pub fn settlement_watch(&self) -> watch::Receiver<u64> {
        self.approvals.settled.subscribe()
    }

    /// Something was answered, expired or revoked: calls that wait for an answer look again.
    pub fn notify_settled(&self) {
        self.approvals.settled.send_modify(|count| *count += 1);
    }

    /// Question `id` ran out of time unanswered. Call [`Self::notify_settled`] after.
    pub fn note_expired(&self, id: u64) {
        let mut expired = lock(&self.approvals.expired);
        expired.push(id);
        if expired.len() > EXPIRED_KEPT {
            expired.remove(0);
        }
    }

    /// Whether question `id` ran out of time unanswered.
    pub fn was_expired(&self, id: u64) -> bool {
        lock(&self.approvals.expired).contains(&id)
    }

    /// Replaces the board with the open questions of session credentials (the app, once a frame).
    pub fn publish_questions(&self, questions: Vec<SessionQuestion>) {
        *lock(&self.approvals.board) = questions;
    }

    /// The open questions of `owner`'s pane, oldest first. Asking marks the pane as showing
    /// them, so the global dialog leaves them to it for a moment.
    pub fn session_questions(&self, owner: u64, now: Instant) -> Vec<SessionQuestion> {
        let found: Vec<SessionQuestion> = lock(&self.approvals.board)
            .iter()
            .filter(|question| question.owner == owner)
            .cloned()
            .collect();
        if !found.is_empty() {
            let mut shown = lock(&self.approvals.shown);
            shown.retain(|(id, at)| *id != owner && now.saturating_duration_since(*at) < SHOWN_FOR);
            shown.push((owner, now));
        }
        found
    }

    /// Whether `owner`'s pane drew its questions a moment ago.
    pub fn pane_shows_questions(&self, owner: u64, now: Instant) -> bool {
        owner != 0
            && lock(&self.approvals.shown)
                .iter()
                .any(|(id, at)| *id == owner && now.saturating_duration_since(*at) < SHOWN_FOR)
    }

    /// The pane's answer to question `id`; the app applies it on its next frame.
    pub fn answer_question(&self, id: u64, choice: Choice) {
        lock(&self.approvals.answers).push(Answer::Question { id, choice });
    }

    /// Declines every open question of `owner`'s pane (it was stopped).
    pub fn deny_owner(&self, owner: u64) {
        lock(&self.approvals.answers).push(Answer::Owner(owner));
    }

    /// The answers given since the last call.
    pub fn take_answers(&self) -> Vec<Answer> {
        std::mem::take(&mut *lock(&self.approvals.answers))
    }
}
