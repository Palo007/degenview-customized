//! Saved chats about the user's scripts: what was asked and what the assistant answered, kept
//! across restarts, several per script. One local `setting` (`ai.history`) holds them all; it names
//! the user's own scripts and prompts, so it never syncs. This file is the pure part (shapes, caps,
//! migration, recovery); [store] is the only code that reads or writes the setting.
//!
//! Everything is capped so it cannot grow without bound: turns per chat, characters per turn and
//! per chat, chats kept (the most recently updated), and a total. Trimming drops the oldest turns
//! first and never leaves a chat starting with a reply.
//!
//! The first version kept one conversation per script under `conversations`. That shape is read
//! and turned into chats (`legacy-<script id>`), and never written again.

pub mod store;
#[cfg(test)]
mod tests;

use super::prompt::{Mode, Turn};
use crate::model::copilot::{
    DEFAULT_TITLE, Effort, Pick, SessionSummary, UsageTotals, clean_title, normalize_title,
};
use serde::{Deserialize, Serialize};

pub const KEY: &str = "ai.history";

const MAX_CHATS: usize = 60;
const MAX_TURNS: usize = 40;
const MAX_TURN_CHARS: usize = 40_000;
const MAX_CHAT_CHARS: usize = 120_000;
const MAX_TOTAL_CHARS: usize = 1_000_000;

/// A turn as it is saved.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "role", rename_all = "lowercase")]
pub enum Stored {
    User {
        text: String,
        /// Pictures sent with it; the bytes are files on disk. Old chats have none.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        images: Vec<crate::model::attachment::AttachmentRef>,
    },
    Assistant {
        text: String,
        mode: Mode,
    },
    /// The app closed before the reply finished.
    Interrupted {
        mode: Mode,
    },
    /// Where the chat was compacted.
    Summary {
        text: String,
    },
}

impl Stored {
    fn text(&self) -> &str {
        match self {
            Self::User { text, .. } | Self::Assistant { text, .. } | Self::Summary { text } => text,
            Self::Interrupted { .. } => "",
        }
    }

    fn text_mut(&mut self) -> Option<&mut String> {
        match self {
            Self::User { text, .. } | Self::Assistant { text, .. } | Self::Summary { text } => {
                Some(text)
            }
            Self::Interrupted { .. } => None,
        }
    }
}

impl From<&Turn> for Stored {
    fn from(turn: &Turn) -> Self {
        match turn {
            Turn::User(text) => Self::User {
                text: text.clone(),
                images: Vec::new(),
            },
            Turn::UserWith { text, images } => Self::User {
                text: text.clone(),
                images: images.clone(),
            },
            Turn::Assistant { text, mode } => Self::Assistant {
                text: text.clone(),
                mode: *mode,
            },
            Turn::Interrupted { mode } => Self::Interrupted { mode: *mode },
            Turn::Summary(text) => Self::Summary { text: text.clone() },
        }
    }
}

impl From<Stored> for Turn {
    fn from(stored: Stored) -> Self {
        match stored {
            Stored::User { text, images } if images.is_empty() => Self::User(text),
            Stored::User { text, images } => Self::UserWith { text, images },
            Stored::Assistant { text, mode } => Self::Assistant { text, mode },
            Stored::Interrupted { mode } => Self::Interrupted { mode },
            Stored::Summary { text } => Self::Summary(text),
        }
    }
}

/// The request that was sent and had no answer yet when the chat was last written.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Pending {
    pub text: String,
    pub mode: Mode,
    pub started_ms: i64,
}

/// The first version's shape: one conversation per script.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Legacy {
    script_id: String,
    used_ms: i64,
    turns: Vec<Stored>,
}

/// One saved chat about one script.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Chat {
    pub id: String,
    pub script_id: String,
    pub title: String,
    pub created_ms: i64,
    pub updated_ms: i64,
    /// When the chat was last opened: a script reopens the one opened last.
    pub opened_ms: i64,
    pub turns: Vec<Stored>,
    /// What Claude Code used for this chat.
    pub usage: UsageTotals,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending: Option<Pending>,
    /// The model this chat was asked with, when the person chose one; else the default of the day.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// How hard it was asked to think, as the CLI names it, when the person chose.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

impl Chat {
    fn chars(&self) -> usize {
        self.turns.iter().map(|t| t.text().chars().count()).sum()
    }

    /// The model and effort saved with the chat. A blank model and an effort this version does not
    /// know are dropped: the chat then uses the defaults.
    pub fn pick(&self) -> Pick {
        Pick {
            model: self
                .model
                .as_deref()
                .map(str::trim)
                .filter(|model| !model.is_empty())
                .map(str::to_owned),
            effort: self.effort.as_deref().and_then(Effort::parse),
        }
    }

    /// The saved turns, oldest first.
    pub fn turns(&self) -> Vec<Turn> {
        self.turns.iter().cloned().map(Turn::from).collect()
    }

    fn summary(&self) -> SessionSummary {
        SessionSummary {
            id: self.id.clone(),
            title: self.title.clone(),
            updated_ms: self.updated_ms,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Library {
    pub chats: Vec<Chat>,
    #[serde(skip_serializing)]
    conversations: Vec<Legacy>,
}

/// `text` cut to at most `max` characters, on a character boundary.
fn clip(text: &mut String, max: usize) {
    if let Some((index, _)) = text.char_indices().nth(max) {
        text.truncate(index);
        text.push('…');
    }
}

/// A chat's title from its first question, when one can be made of it: the first non-empty line,
/// cleaned like a title the model wrote.
pub fn local_title(question: &str) -> Option<String> {
    let line = question
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?;
    normalize_title(line)
}

impl Library {
    pub fn is_empty(&self) -> bool {
        self.chats.is_empty() && self.conversations.is_empty()
    }

    /// Turns the old shape into chats, then applies the caps. Reading twice before a write gives the
    /// same chats, since a migrated chat's id is made from its script's.
    pub fn settle(&mut self) {
        for legacy in std::mem::take(&mut self.conversations) {
            let id = format!("legacy-{}", legacy.script_id);
            if legacy.turns.is_empty() || self.chats.iter().any(|chat| chat.id == id) {
                continue;
            }
            let title = legacy
                .turns
                .iter()
                .find_map(|turn| match turn {
                    Stored::User { text, .. } => local_title(text),
                    _ => None,
                })
                .unwrap_or_else(|| DEFAULT_TITLE.to_owned());
            self.chats.push(Chat {
                id,
                script_id: legacy.script_id,
                title,
                created_ms: legacy.used_ms,
                updated_ms: legacy.used_ms,
                opened_ms: legacy.used_ms,
                turns: legacy.turns,
                ..Chat::default()
            });
        }
        self.trim();
    }

    pub fn chat(&self, id: &str) -> Option<&Chat> {
        self.chats.iter().find(|chat| chat.id == id)
    }

    fn chat_mut(&mut self, id: &str) -> Option<&mut Chat> {
        self.chats.iter_mut().find(|chat| chat.id == id)
    }

    /// The chat of `script_id` that was opened last.
    pub fn latest(&self, script_id: &str) -> Option<&Chat> {
        self.chats
            .iter()
            .filter(|chat| chat.script_id == script_id)
            .max_by(|a, b| {
                (a.opened_ms, a.updated_ms, &a.id).cmp(&(b.opened_ms, b.updated_ms, &b.id))
            })
    }

    /// The menu rows for `script_id`: its chats, the most recently updated first.
    pub fn summaries(&self, script_id: &str, limit: usize) -> Vec<SessionSummary> {
        let mut chats: Vec<&Chat> = self
            .chats
            .iter()
            .filter(|chat| chat.script_id == script_id)
            .collect();
        chats.sort_by(|a, b| (b.updated_ms, &b.id).cmp(&(a.updated_ms, &a.id)));
        chats.into_iter().take(limit).map(Chat::summary).collect()
    }

    /// A chat whose first request is on its way. Nothing happens when the id exists.
    pub fn create(
        &mut self,
        id: &str,
        script_id: &str,
        pending: Pending,
        now_ms: i64,
        pick: &Pick,
    ) -> bool {
        if self.chat(id).is_some() {
            return false;
        }
        self.chats.push(Chat {
            id: id.to_owned(),
            script_id: script_id.to_owned(),
            title: DEFAULT_TITLE.to_owned(),
            created_ms: now_ms,
            updated_ms: now_ms,
            opened_ms: now_ms,
            pending: Some(pending),
            model: pick.model.clone(),
            effort: pick.effort.map(|effort| effort.value().to_owned()),
            ..Chat::default()
        });
        self.trim();
        true
    }

    /// Saves the model and effort chat `id` is asked with.
    pub fn set_pick(&mut self, id: &str, pick: &Pick) -> bool {
        let Some(chat) = self.chat_mut(id) else {
            return false;
        };
        chat.model = pick.model.clone();
        chat.effort = pick.effort.map(|effort| effort.value().to_owned());
        true
    }

    /// Notes that a request of chat `id` is on its way.
    pub fn begin(&mut self, id: &str, pending: Pending, now_ms: i64) -> bool {
        let Some(chat) = self.chat_mut(id) else {
            return false;
        };
        chat.pending = Some(pending);
        chat.opened_ms = now_ms;
        true
    }

    /// Replaces the turns and usage of chat `id`; its request is answered. False, and nothing
    /// written, when the chat is gone: it is not brought back.
    pub fn save(&mut self, id: &str, turns: &[Turn], usage: &UsageTotals, now_ms: i64) -> bool {
        let Some(chat) = self.chat_mut(id) else {
            return false;
        };
        chat.turns = turns.iter().map(Stored::from).collect();
        chat.usage = usage.clone();
        chat.pending = None;
        chat.updated_ms = now_ms;
        self.trim();
        true
    }

    pub fn opened(&mut self, id: &str, now_ms: i64) -> bool {
        let Some(chat) = self.chat_mut(id) else {
            return false;
        };
        chat.opened_ms = now_ms;
        true
    }

    /// A name the person chose. Always wins over a generated one; an empty one is refused.
    pub fn rename(&mut self, id: &str, title: &str) -> bool {
        let title = clean_title(title);
        match self.chat_mut(id) {
            Some(chat) if !title.is_empty() => {
                chat.title = title;
                true
            }
            _ => false,
        }
    }

    /// A generated title, kept only while the chat still has the default one.
    pub fn set_generated_title(&mut self, id: &str, title: &str) -> bool {
        let title = clean_title(title);
        match self.chat_mut(id) {
            Some(chat) if chat.title == DEFAULT_TITLE && !title.is_empty() => {
                chat.title = title;
                true
            }
            _ => false,
        }
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.chats.len();
        self.chats.retain(|chat| chat.id != id);
        self.chats.len() != before
    }

    pub fn remove_script(&mut self, script_id: &str) {
        self.chats.retain(|chat| chat.script_id != script_id);
    }

    /// Forgets chats about scripts that are gone.
    pub fn retain_scripts(&mut self, exists: &dyn Fn(&str) -> bool) {
        self.chats.retain(|chat| exists(&chat.script_id));
    }

    /// Turns every request the last run of the app left unanswered into an interrupted exchange.
    /// True when anything changed.
    pub fn recover(&mut self) -> bool {
        let mut changed = false;
        for chat in &mut self.chats {
            let Some(pending) = chat.pending.take() else {
                continue;
            };
            chat.turns.push(Stored::User {
                text: pending.text,
                images: Vec::new(),
            });
            chat.turns.push(Stored::Interrupted { mode: pending.mode });
            chat.updated_ms = chat.updated_ms.max(pending.started_ms);
            changed = true;
        }
        if changed {
            self.trim();
        }
        changed
    }

    fn trim(&mut self) {
        for chat in &mut self.chats {
            for turn in &mut chat.turns {
                if let Some(text) = turn.text_mut() {
                    clip(text, MAX_TURN_CHARS);
                }
            }
            while chat.turns.len() > MAX_TURNS || chat.chars() > MAX_CHAT_CHARS {
                if chat.turns.is_empty() {
                    break;
                }
                chat.turns.remove(0);
            }
            // A chat opens with the user, as a request to a provider must.
            while matches!(
                chat.turns.first(),
                Some(Stored::Assistant { .. } | Stored::Interrupted { .. })
            ) {
                chat.turns.remove(0);
            }
        }
        self.chats
            .retain(|chat| !chat.turns.is_empty() || chat.pending.is_some());
        // Most recently updated first; the least recent go when there are too many or too much.
        self.chats
            .sort_by(|a, b| (b.updated_ms, &b.id).cmp(&(a.updated_ms, &a.id)));
        self.chats.truncate(MAX_CHATS);
        let mut total = 0;
        let mut keep = 0;
        for chat in &self.chats {
            total += chat.chars();
            if total > MAX_TOTAL_CHARS {
                break;
            }
            keep += 1;
        }
        self.chats.truncate(keep);
    }
}
