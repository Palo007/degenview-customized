//! The co-pilot's saved conversations in the one local setting [HISTORY_KEY]. Every write reads
//! the setting again first, under the store's lock, so what Settings cleared meanwhile is not
//! brought back by a copy a pane kept in memory.

use crate::model::copilot::{
    CliSession, HISTORY_KEY, Library, Message, Pick, RangeBinding, Session, SessionSummary,
    UsageTotals,
};
use crate::store::{SharedStore, Store};
use degenview_market_core::lock::lock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// The most conversations the session menu lists.
pub const MENU_LIMIT: usize = 30;

/// Counts the writes made in this process, so a pane notices a change another pane or Settings
/// made without reading the store every frame.
static EPOCH: AtomicU64 = AtomicU64::new(1);
/// Whether the conversations the last run of the app left open have been repaired.
static RECOVERED: AtomicBool = AtomicBool::new(false);

pub fn epoch() -> u64 {
    EPOCH.load(Ordering::Relaxed)
}

/// What a pane shows of the library: the menu rows, and the conversation it has open.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Listing {
    pub sessions: Vec<SessionSummary>,
    /// The open conversation; none when there is none or it no longer exists.
    pub current: Option<SessionSummary>,
}

impl Listing {
    fn of(library: &Library, current: Option<&str>) -> Self {
        let current = current.and_then(|id| {
            library.get(id).map(|session| SessionSummary {
                id: session.id.clone(),
                title: session.title.clone(),
                updated_ms: session.updated_ms,
            })
        });
        Self {
            sessions: library.summaries(MENU_LIMIT),
            current,
        }
    }
}

/// A fresh id: 128 random bits in hex.
pub fn new_id() -> String {
    let mut bytes = [0u8; 16];
    if getrandom::fill(&mut bytes).is_err() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        bytes = now.to_le_bytes();
    }
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Whatever is saved, capped; an unreadable value is no history.
fn read(store: &Store) -> Library {
    let mut library: Library = store.setting(HISTORY_KEY).unwrap_or_default();
    library.trim();
    library
}

fn write(store: &Store, library: &Library) -> bool {
    let saved = if library.is_empty() {
        store.remove_setting(HISTORY_KEY)
    } else {
        store.set_setting(HISTORY_KEY, library)
    };
    EPOCH.fetch_add(1, Ordering::Relaxed);
    saved.is_ok()
}

/// Repairs what the previous run of the app left open, once per process.
fn recover_once(store: &Store) {
    if !RECOVERED.swap(true, Ordering::Relaxed) {
        recover_stored(store);
    }
}

/// Marks every reply and tool call the store still has open as interrupted.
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

/// The menu rows, and `current` if it is still saved.
pub fn listing(store: &SharedStore, current: Option<&str>) -> Listing {
    let guard = lock(store);
    recover_once(&guard);
    Listing::of(&read(&guard), current)
}

pub fn load_session(store: &SharedStore, id: &str) -> Option<Session> {
    let guard = lock(store);
    recover_once(&guard);
    read(&guard).get(id).cloned()
}

/// Saves a new conversation holding `messages`, under `id`.
pub fn create(store: &SharedStore, id: &str, messages: &[Message], now_ms: i64) -> Listing {
    update(store, |library| {
        library.create(id, messages, now_ms);
        (Listing::of(library, Some(id)), true)
    })
}

/// [create] for a conversation bound to a chart range, named `title` from the start.
pub fn create_bound(
    store: &SharedStore,
    id: &str,
    messages: &[Message],
    title: &str,
    binding: &RangeBinding,
    now_ms: i64,
) -> Listing {
    update(store, |library| {
        library.create_bound(id, messages, title, binding, now_ms);
        (Listing::of(library, Some(id)), true)
    })
}

/// Replaces the messages of `id`. None when it is no longer saved: it is not brought back.
#[cfg(test)]
pub fn save(store: &SharedStore, id: &str, messages: &[Message], now_ms: i64) -> Option<Listing> {
    update(store, |library| {
        let saved = library.save_messages(id, messages, now_ms);
        (saved.then(|| Listing::of(library, Some(id))), saved)
    })
}

/// [save], with the usage the conversation has accumulated.
pub fn save_transcript(
    store: &SharedStore,
    id: &str,
    messages: &[Message],
    usage: &UsageTotals,
    now_ms: i64,
) -> Option<Listing> {
    update(store, |library| {
        let saved = library.save_transcript(id, messages, usage, now_ms);
        (saved.then(|| Listing::of(library, Some(id))), saved)
    })
}

/// Remembers the CLI conversation of `id`, or forgets it. Whether the chat is still saved.
pub fn set_cli(store: &SharedStore, id: &str, cli: Option<&CliSession>) -> bool {
    update(store, |library| {
        let saved = library.set_cli(id, cli.cloned());
        (saved, saved)
    })
}

/// Remembers the model and effort `id` is asked with. Whether it is still saved.
pub fn set_pick(store: &SharedStore, id: &str, pick: &Pick) -> bool {
    update(store, |library| {
        let saved = library.set_pick(id, pick);
        (saved, saved)
    })
}

pub fn rename(store: &SharedStore, id: &str, title: &str) -> Listing {
    update(store, |library| {
        let changed = library.rename(id, title);
        (Listing::of(library, Some(id)), changed)
    })
}

/// Gives `id` the generated `title` if it still has the default one. Whether it did.
pub fn set_generated_title(store: &SharedStore, id: &str, title: &str) -> bool {
    update(store, |library| {
        let changed = library.set_generated_title(id, title);
        (changed, changed)
    })
}

pub fn delete(store: &SharedStore, id: &str) -> Listing {
    update(store, |library| {
        let changed = library.remove(id);
        (Listing::of(library, None), changed)
    })
}

/// Forgets every saved conversation (Settings).
pub fn clear(store: &Store) -> Result<(), String> {
    let result = store
        .remove_setting(HISTORY_KEY)
        .map_err(|error| error.to_string());
    EPOCH.fetch_add(1, Ordering::Relaxed);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::copilot::{AgentEvent, DEFAULT_TITLE, Status, Transcript};
    use std::sync::{Arc, Mutex};

    fn store() -> SharedStore {
        Arc::new(Mutex::new(Store::open_in_memory().expect("store")))
    }

    fn messages(question: &str) -> Vec<Message> {
        let mut transcript = Transcript::default();
        transcript.push_user(question, 1);
        transcript.messages().to_vec()
    }

    #[test]
    fn a_conversation_is_saved_listed_renamed_and_deleted() {
        let store = store();
        assert!(listing(&store, None).sessions.is_empty());
        let id = new_id();
        assert_eq!(id.len(), 32);
        assert_ne!(id, new_id());
        let made = create(&store, &id, &messages("hi"), 5);
        assert_eq!(
            made.current.as_ref().map(|s| s.title.as_str()),
            Some(DEFAULT_TITLE)
        );
        assert!(save(&store, &id, &messages("hi again"), 9).is_some());
        let renamed = rename(&store, &id, "My chat");
        assert_eq!(renamed.sessions[0].title, "My chat");
        assert_eq!(load_session(&store, &id).unwrap().messages.len(), 1);
        assert!(!set_generated_title(&store, &id, "Generated"));
        let gone = delete(&store, &id);
        assert!(gone.sessions.is_empty() && gone.current.is_none());
        assert!(save(&store, &id, &messages("x"), 10).is_none());
    }

    #[test]
    fn nothing_is_saved_until_a_conversation_is_created() {
        let store = store();
        let epoch_before = epoch();
        let _ = listing(&store, None);
        assert_eq!(epoch(), epoch_before, "reading changes nothing");
        assert!(lock(&store).setting::<Library>(HISTORY_KEY).is_none());
    }

    #[test]
    fn clearing_removes_the_key_and_is_not_undone_by_a_late_save() {
        let store = store();
        let id = new_id();
        create(&store, &id, &messages("hi"), 1);
        assert!(lock(&store).setting::<Library>(HISTORY_KEY).is_some());
        let before = epoch();
        clear(&lock(&store)).unwrap();
        assert!(lock(&store).setting::<Library>(HISTORY_KEY).is_none());
        assert_ne!(epoch(), before);
        // A pane still holding the conversation saves it: it does not come back.
        assert!(save(&store, &id, &messages("late"), 2).is_none());
        assert!(lock(&store).setting::<Library>(HISTORY_KEY).is_none());
    }

    #[test]
    fn what_the_last_run_left_open_is_repaired_in_the_store() {
        let store = store();
        let mut transcript = Transcript::default();
        transcript.push_user("q", 1);
        transcript.apply(AgentEvent::RunStarted, 2);
        transcript.apply(
            AgentEvent::ToolStart {
                call_id: "c".into(),
                name: "t".into(),
                input: serde_json::json!({}),
            },
            2,
        );
        create(&store, "a", transcript.messages(), 3);
        assert!(recover_stored(&lock(&store)));
        let saved = load_session(&store, "a").unwrap();
        assert!(matches!(saved.messages[1].status, Status::Failed(_)));
        assert!(!recover_stored(&lock(&store)));
    }
}
