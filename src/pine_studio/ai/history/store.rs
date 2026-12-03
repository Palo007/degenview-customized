//! The only code that reads or writes the Pine Studio assistant's saved chats (the local setting
//! [KEY]). Every write reads the setting again first, under the store's lock, so what Settings
//! cleared meanwhile is not brought back by a copy the panel kept in memory.

use super::{Chat, KEY, Library, Pending};
use crate::model::copilot::{Pick, SessionSummary, UsageTotals};
use crate::pine_studio::ai::prompt::Turn;
use crate::store::{SharedStore, Store};
use degenview_market_core::lock::lock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// The most chats the menu lists.
pub const MENU_LIMIT: usize = 30;

/// Counts the writes made in this process, so the panel notices a change Settings or another
/// window made without reading the store every frame.
static EPOCH: AtomicU64 = AtomicU64::new(1);
/// Whether the chats the last run of the app left unanswered have been repaired.
static RECOVERED: AtomicBool = AtomicBool::new(false);

pub fn epoch() -> u64 {
    EPOCH.load(Ordering::Relaxed)
}

/// What the panel shows of the library: the menu rows of the open script, and the open chat.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Listing {
    pub chats: Vec<SessionSummary>,
    /// The open chat; none when there is none or it no longer exists.
    pub current: Option<SessionSummary>,
}

/// Whatever is saved, migrated and capped; an unreadable value is no history.
fn read(store: &Store) -> Library {
    let mut library: Library = store.setting(KEY).unwrap_or_default();
    library.settle();
    library
}

fn write(store: &Store, library: &Library) -> bool {
    let saved = if library.is_empty() {
        store.remove_setting(KEY)
    } else {
        store.set_setting(KEY, library)
    };
    EPOCH.fetch_add(1, Ordering::Relaxed);
    saved.is_ok()
}

#[cfg(test)]
pub(super) fn read_for_tests(store: &Store) -> Library {
    read(store)
}

/// Repairs what the previous run of the app left unanswered, once per process.
fn recover_once(store: &Store) {
    if !RECOVERED.swap(true, Ordering::Relaxed) {
        recover_stored(store);
    }
}

/// Turns every request still marked pending into an interrupted exchange.
pub fn recover_stored(store: &Store) -> bool {
    let mut library = read(store);
    library.recover() && write(store, &library)
}

/// Reads, changes and writes the library under one lock. `change` says whether to write.
fn update<R>(store: &SharedStore, change: impl FnOnce(&mut Library) -> (R, bool)) -> R {
    let guard = lock(store);
    recover_once(&guard);
    let mut library = read(&guard);
    let (result, changed) = change(&mut library);
    if changed {
        write(&guard, &library);
    }
    result
}

/// The menu rows of `script_id`, and `current` if it is still saved.
pub fn listing(store: &SharedStore, script_id: &str, current: Option<&str>) -> Listing {
    let guard = lock(store);
    recover_once(&guard);
    let library = read(&guard);
    Listing {
        chats: library.summaries(script_id, MENU_LIMIT),
        current: current.and_then(|id| library.chat(id)).map(Chat::summary),
    }
}

/// The chat of `script_id` that was opened last.
pub fn latest(store: &SharedStore, script_id: &str) -> Option<Chat> {
    let guard = lock(store);
    recover_once(&guard);
    read(&guard).latest(script_id).cloned()
}

pub fn load(store: &SharedStore, id: &str) -> Option<Chat> {
    let guard = lock(store);
    recover_once(&guard);
    read(&guard).chat(id).cloned()
}

/// Saves a new chat whose first request `pending` is on its way.
pub fn create(
    store: &SharedStore,
    id: &str,
    script_id: &str,
    pending: Pending,
    now_ms: i64,
    pick: &Pick,
) -> bool {
    update(store, |library| {
        let made = library.create(id, script_id, pending, now_ms, pick);
        (made, made)
    })
}

/// Saves the model and effort chat `id` is asked with.
pub fn set_pick(store: &SharedStore, id: &str, pick: &Pick) -> bool {
    update(store, |library| {
        let done = library.set_pick(id, pick);
        (done, done)
    })
}

/// Notes a request on its way in chat `id`.
pub fn begin(store: &SharedStore, id: &str, pending: Pending, now_ms: i64) -> bool {
    update(store, |library| {
        let done = library.begin(id, pending, now_ms);
        (done, done)
    })
}

/// Replaces the turns and usage of chat `id`. False when it is no longer saved: it is not
/// brought back.
pub fn save(
    store: &SharedStore,
    id: &str,
    turns: &[Turn],
    usage: &UsageTotals,
    now_ms: i64,
) -> bool {
    update(store, |library| {
        let done = library.save(id, turns, usage, now_ms);
        (done, done)
    })
}

pub fn opened(store: &SharedStore, id: &str, now_ms: i64) -> bool {
    update(store, |library| {
        let done = library.opened(id, now_ms);
        (done, done)
    })
}

pub fn rename(store: &SharedStore, id: &str, title: &str) -> bool {
    update(store, |library| {
        let done = library.rename(id, title);
        (done, done)
    })
}

/// A generated title; refused once the chat has a title of its own.
pub fn set_generated_title(store: &SharedStore, id: &str, title: &str) -> bool {
    update(store, |library| {
        let done = library.set_generated_title(id, title);
        (done, done)
    })
}

pub fn delete(store: &SharedStore, id: &str) -> bool {
    update(store, |library| {
        let done = library.remove(id);
        (done, done)
    })
}

/// A deleted script's chats go with it.
pub fn delete_script(store: &SharedStore, script_id: &str) {
    update(store, |library| {
        let before = library.chats.len();
        library.remove_script(script_id);
        ((), library.chats.len() != before)
    });
}

/// Forgets the chats of scripts that are not in `known`.
pub fn retain_scripts(store: &SharedStore, known: &[String]) {
    update(store, |library| {
        let before = library.chats.len();
        library.retain_scripts(&|script| known.iter().any(|k| k == script));
        ((), library.chats.len() != before)
    });
}

/// Forgets every saved chat (Settings ▸ AI ▸ Clear saved conversations).
pub fn clear(store: &Store) -> Result<(), String> {
    let saved = store.remove_setting(KEY).map_err(|error| error.to_string());
    EPOCH.fetch_add(1, Ordering::Relaxed);
    saved
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clear_removes_the_key_and_moves_the_epoch() {
        let store = Store::open_in_memory().unwrap();
        let mut library = Library::default();
        library.create(
            "a",
            "s",
            Pending {
                text: "q".to_owned(),
                mode: crate::pine_studio::ai::prompt::Mode::Ask,
                started_ms: 1,
            },
            1,
            &Pick::default(),
        );
        assert!(write(&store, &library));
        assert!(store.setting::<serde_json::Value>(KEY).is_some());
        let before = epoch();
        clear(&store).unwrap();
        assert!(store.setting::<serde_json::Value>(KEY).is_none());
        assert!(epoch() > before);
    }

    #[test]
    fn recover_stored_marks_pending_requests_once() {
        let store = Store::open_in_memory().unwrap();
        let mut library = Library::default();
        library.create(
            "a",
            "s",
            Pending {
                text: "why".to_owned(),
                mode: crate::pine_studio::ai::prompt::Mode::Edit,
                started_ms: 5,
            },
            5,
            &Pick::default(),
        );
        write(&store, &library);
        assert!(recover_stored(&store));
        assert!(!recover_stored(&store));
        let chat = read(&store).chat("a").cloned().unwrap();
        assert!(chat.pending.is_none());
        assert_eq!(chat.turns.len(), 2);
    }
}
