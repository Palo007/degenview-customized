//! The history file of one script: load, add, prune, save.

use super::{
    DIR_NAME, Entry, HistoryFile, MAX_LABEL_CHARS, MAX_OPTIMIZER_RUNS, MAX_PINNED, MAX_RUNS,
    VERSION,
};
use crate::store::data_dir;
use crate::store::scripts::hash_source;
use serde::Deserialize;
use std::path::{Path, PathBuf};

/// The directory of history files; None under test, so tests never touch the real one.
pub fn dir() -> Option<PathBuf> {
    if cfg!(test) {
        None
    } else {
        data_dir().map(|d| d.join(DIR_NAME))
    }
}

/// The file stem for a script id: the id itself when it is 1..=64 of `[A-Za-z0-9_-]`, else `h-`
/// plus the first 32 hex digits of its hash.
pub fn file_name(script_id: &str) -> String {
    let plain = !script_id.is_empty()
        && script_id.chars().count() <= 64
        && script_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if plain {
        script_id.to_string()
    } else {
        format!("h-{}", &hash_source(script_id)[..32])
    }
}

#[derive(Deserialize)]
struct VersionOnly {
    version: u32,
}

pub struct RunHistory {
    path: Option<PathBuf>,
    file: HistoryFile,
    writable: bool,
    /// Counts changes, so a view cache knows when to rebuild.
    revision: u64,
    /// Changed since the last write.
    dirty: bool,
}

impl RunHistory {
    fn empty(script_id: &str) -> HistoryFile {
        HistoryFile {
            version: VERSION,
            script_id: script_id.to_string(),
            next_id: 1,
            entries: Vec::new(),
        }
    }

    /// Opens (or starts) the history of a script. A file of a newer version is read-only and never
    /// moved; a file of a known version that does not parse is copied to `.json.bad` and replaced.
    pub fn open(dir: Option<&Path>, script_id: &str) -> Self {
        let path = dir.map(|d| d.join(format!("{}.json", file_name(script_id))));
        let mut history = Self {
            path: path.clone(),
            file: Self::empty(script_id),
            writable: true,
            revision: 0,
            dirty: false,
        };
        let Some(path) = path else {
            return history;
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            return history;
        };
        match serde_json::from_str::<VersionOnly>(&text) {
            Ok(v) if v.version > VERSION => {
                history.writable = false;
                if let Ok(file) = serde_json::from_str::<HistoryFile>(&text) {
                    history.file = file;
                }
            }
            Ok(_) => match serde_json::from_str::<HistoryFile>(&text) {
                Ok(file) => history.file = file,
                Err(_) => history.set_aside(&path),
            },
            Err(_) => history.set_aside(&path),
        }
        history
    }

    fn set_aside(&self, path: &Path) {
        let mut bad = path.as_os_str().to_owned();
        bad.push(".bad");
        let _ = std::fs::copy(path, PathBuf::from(bad));
    }

    pub fn entries(&self) -> &[Entry] {
        &self.file.entries
    }

    pub fn get(&self, id: u64) -> Option<&Entry> {
        self.file.entries.iter().find(|e| e.id == id)
    }

    /// The id of the non-optimizer entry with this key.
    pub fn find_key(&self, key: &str) -> Option<u64> {
        self.file
            .entries
            .iter()
            .find(|e| !e.origin.is_optimizer() && e.key == key)
            .map(|e| e.id)
    }

    #[allow(dead_code)] // R8
    pub fn writable(&self) -> bool {
        self.writable
    }

    /// Changes whenever an entry is added, changed or removed.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    fn touch(&mut self) {
        self.revision += 1;
        self.dirty = true;
    }

    /// Adds an entry at the front. None, and nothing changes, when a non-optimizer entry with the
    /// same key exists. The id is assigned here.
    pub fn add(&mut self, mut entry: Entry) -> Option<u64> {
        if !entry.origin.is_optimizer() && self.find_key(&entry.key).is_some() {
            return None;
        }
        let id = self.file.next_id;
        self.file.next_id += 1;
        entry.id = id;
        self.file.entries.insert(0, entry);
        self.prune();
        self.touch();
        Some(id)
    }

    /// False, with no change, when pinning would exceed `MAX_PINNED`.
    pub fn set_pinned(&mut self, id: u64, pinned: bool) -> bool {
        let count = self.file.entries.iter().filter(|e| e.pinned).count();
        let Some(entry) = self.file.entries.iter_mut().find(|e| e.id == id) else {
            return false;
        };
        if pinned && !entry.pinned && count >= MAX_PINNED {
            return false;
        }
        entry.pinned = pinned;
        self.prune();
        self.touch();
        true
    }

    pub fn rename(&mut self, id: u64, label: &str) {
        let label = label.trim();
        let label = (!label.is_empty()).then(|| label.chars().take(MAX_LABEL_CHARS).collect());
        if let Some(entry) = self.file.entries.iter_mut().find(|e| e.id == id) {
            entry.label = label;
            self.touch();
        }
    }

    pub fn delete(&mut self, id: u64) {
        let before = self.file.entries.len();
        self.file.entries.retain(|e| e.id != id);
        if self.file.entries.len() != before {
            self.touch();
        }
    }

    /// Drops the oldest unpinned entries beyond the limits; the two kinds are counted apart.
    pub fn prune(&mut self) {
        let (mut runs, mut optimizer) = (0, 0);
        self.file.entries.retain(|e| {
            if e.pinned {
                return true;
            }
            let (count, max) = if e.origin.is_optimizer() {
                (&mut optimizer, MAX_OPTIMIZER_RUNS)
            } else {
                (&mut runs, MAX_RUNS)
            };
            *count += 1;
            *count <= max
        });
    }

    /// Writes the file when allowed: a temporary file, then a rename over the real one. Errors are
    /// ignored, like the inputs store.
    #[allow(dead_code)] // tests; the app writes through pending_write
    pub fn save(&mut self) {
        if let Some((path, text)) = self.pending_write() {
            write_file(&path, &text);
        }
    }

    /// The file and text to write when something changed since the last write. The caller writes
    /// it with [`write_file`] after letting go of the lock.
    pub fn pending_write(&mut self) -> Option<(PathBuf, String)> {
        let (true, true, Some(path)) = (self.writable, self.dirty, &self.path) else {
            return None;
        };
        let text = serde_json::to_string_pretty(&self.file).ok()?;
        let path = path.clone();
        self.dirty = false;
        Some((path, text))
    }
}

/// Writes a history file: a temporary file, then a rename over the real one.
pub fn write_file(path: &Path, text: &str) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::DataSource;
    use crate::model::pine::instance::StoredInput;
    use crate::pine_studio::run_history::{InputRow, Origin};
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Tmp(PathBuf);

    impl Tmp {
        fn new() -> Self {
            static N: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "dv_run_history_{}_{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = std::fs::remove_dir_all(&dir);
            Self(dir)
        }
    }

    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn entry(key: &str, origin: Origin) -> Entry {
        Entry {
            id: 0,
            at_ms: 1,
            origin,
            label: None,
            pinned: false,
            key: key.to_string(),
            source_hash: "h".into(),
            symbol: "BTCUSDT".into(),
            data_source: DataSource::Binance,
            timeframe: "1h".into(),
            bars: 10,
            first_bar_ms: 0,
            last_bar_ms: 10,
            inputs: vec![InputRow {
                id: "len".into(),
                title: "Length".into(),
                value: StoredInput::Int(20),
            }],
            properties: Default::default(),
            figures: None,
            optimizer: None,
        }
    }

    fn file_of(t: &Tmp) -> PathBuf {
        t.0.join("s1.json")
    }

    #[test]
    fn missing_file_is_empty() {
        let t = Tmp::new();
        let h = RunHistory::open(Some(&t.0), "s1");
        assert!(h.entries().is_empty());
        assert!(h.writable());
    }

    #[test]
    fn ids_count_up_newest_first() {
        let mut h = RunHistory::open(None, "s1");
        for k in ["a", "b", "c"] {
            h.add(entry(k, Origin::Preview));
        }
        let ids: Vec<u64> = h.entries().iter().map(|e| e.id).collect();
        assert_eq!(ids, [3, 2, 1]);
        assert_eq!(h.find_key("b"), Some(2));
        assert!(h.get(3).is_some());
    }

    #[test]
    fn duplicate_key_refused_except_optimizer() {
        let mut h = RunHistory::open(None, "s1");
        assert_eq!(h.add(entry("a", Origin::Preview)), Some(1));
        assert_eq!(h.add(entry("a", Origin::Assistant)), None);
        assert_eq!(h.entries().len(), 1);
        assert!(h.add(entry("a", Origin::Optimizer)).is_some());
        assert_eq!(h.entries().len(), 2);
        assert_eq!(h.find_key("a"), Some(1));
    }

    #[test]
    fn limit_drops_oldest() {
        let mut h = RunHistory::open(None, "s1");
        for i in 0..31 {
            h.add(entry(&format!("k{i}"), Origin::Preview));
        }
        assert_eq!(h.entries().len(), 30);
        assert!(h.get(1).is_none());
        assert!(h.get(2).is_some());
    }

    #[test]
    fn pinned_are_never_dropped() {
        let mut h = RunHistory::open(None, "s1");
        for i in 0..3 {
            let id = h.add(entry(&format!("p{i}"), Origin::Preview)).unwrap();
            assert!(h.set_pinned(id, true));
        }
        for i in 0..31 {
            h.add(entry(&format!("k{i}"), Origin::Preview));
        }
        assert_eq!(h.entries().len(), 33);
        assert!(h.get(1).is_some());
    }

    #[test]
    fn optimizer_entries_count_apart() {
        let mut h = RunHistory::open(None, "s1");
        for i in 0..11 {
            h.add(entry(&format!("o{i}"), Origin::Optimizer));
        }
        assert_eq!(h.entries().len(), 10);
        h.add(entry("p", Origin::Preview));
        assert_eq!(h.entries().len(), 11);
    }

    #[test]
    fn pin_limit() {
        let mut h = RunHistory::open(None, "s1");
        let ids: Vec<u64> = (0..21)
            .map(|i| h.add(entry(&format!("k{i}"), Origin::Preview)).unwrap())
            .collect();
        for id in &ids[..20] {
            assert!(h.set_pinned(*id, true));
        }
        assert!(!h.set_pinned(ids[20], true));
        assert!(!h.get(ids[20]).unwrap().pinned);
        assert!(h.set_pinned(ids[0], false));
        assert!(h.set_pinned(ids[20], true));
    }

    #[test]
    fn rename_trims_and_cuts() {
        let mut h = RunHistory::open(None, "s1");
        let id = h.add(entry("a", Origin::Preview)).unwrap();
        h.rename(id, "  best  ");
        assert_eq!(h.get(id).unwrap().label.as_deref(), Some("best"));
        h.rename(id, &"x".repeat(100));
        assert_eq!(
            h.get(id).unwrap().label.as_ref().unwrap().chars().count(),
            60
        );
        h.rename(id, "   ");
        assert_eq!(h.get(id).unwrap().label, None);
    }

    #[test]
    fn delete_removes() {
        let mut h = RunHistory::open(None, "s1");
        let id = h.add(entry("a", Origin::Preview)).unwrap();
        h.delete(id);
        assert!(h.entries().is_empty());
    }

    #[test]
    fn save_and_reopen() {
        let t = Tmp::new();
        let mut h = RunHistory::open(Some(&t.0), "s1");
        h.add(entry("a", Origin::Preview));
        let id = h.add(entry("b", Origin::Optimizer)).unwrap();
        h.rename(id, "mine");
        h.save();
        let again = RunHistory::open(Some(&t.0), "s1");
        assert_eq!(again.entries(), h.entries());
        assert_eq!(again.file.next_id, 3);
        assert!(!t.0.join("s1.json.tmp").exists());
    }

    #[test]
    fn bad_json_is_set_aside() {
        let t = Tmp::new();
        std::fs::create_dir_all(&t.0).unwrap();
        std::fs::write(file_of(&t), "{ nope").unwrap();
        let h = RunHistory::open(Some(&t.0), "s1");
        assert!(h.entries().is_empty());
        assert!(t.0.join("s1.json.bad").exists());
    }

    #[test]
    fn known_version_that_does_not_parse_is_set_aside() {
        let t = Tmp::new();
        std::fs::create_dir_all(&t.0).unwrap();
        std::fs::write(file_of(&t), r#"{"version":1,"entries":3}"#).unwrap();
        let h = RunHistory::open(Some(&t.0), "s1");
        assert!(h.entries().is_empty());
        assert!(t.0.join("s1.json.bad").exists());
    }

    #[test]
    fn newer_version_is_read_only() {
        let t = Tmp::new();
        let mut seed = RunHistory::open(Some(&t.0), "s1");
        seed.add(entry("a", Origin::Preview));
        seed.save();
        let text = std::fs::read_to_string(file_of(&t))
            .unwrap()
            .replace("\"version\": 1", "\"version\": 2");
        assert!(text.contains("\"version\": 2"));
        std::fs::write(file_of(&t), &text).unwrap();
        let mut h = RunHistory::open(Some(&t.0), "s1");
        assert!(!h.writable());
        assert_eq!(h.entries().len(), 1);
        h.add(entry("b", Origin::Preview));
        assert_eq!(h.entries().len(), 2);
        assert_eq!(std::fs::read_to_string(file_of(&t)).unwrap(), text);
        assert!(!t.0.join("s1.json.bad").exists());
    }

    #[test]
    fn newer_version_with_unknown_origin_stays_untouched() {
        let t = Tmp::new();
        std::fs::create_dir_all(&t.0).unwrap();
        let text = r#"{"version":2,"script_id":"s1","next_id":2,"entries":[{"id":1,"origin":"hologram"}]}"#;
        std::fs::write(file_of(&t), text).unwrap();
        let mut h = RunHistory::open(Some(&t.0), "s1");
        assert!(!h.writable());
        h.add(entry("a", Origin::Preview));
        assert_eq!(std::fs::read_to_string(file_of(&t)).unwrap(), text);
        assert!(!t.0.join("s1.json.bad").exists());
    }

    #[test]
    fn file_names() {
        assert_eq!(file_name("abc-1_X"), "abc-1_X");
        let hashed = file_name("a/b c");
        assert!(hashed.starts_with("h-"));
        assert_eq!(hashed.len(), 34);
        assert!(hashed[2..].chars().all(|c| c.is_ascii_hexdigit()));
        assert!(file_name("").starts_with("h-"));
        assert!(file_name(&"a".repeat(65)).starts_with("h-"));
        assert_eq!(file_name(&"a".repeat(64)).len(), 64);
    }

    #[test]
    fn entry_serializes_as_planned() {
        let text = serde_json::to_string(&entry("a", Origin::Preview)).unwrap();
        assert!(text.contains("\"origin\":\"preview\""));
        assert!(text.contains(r#"{"kind":"int","value":20}"#));
    }

    #[test]
    fn dir_is_none_under_test() {
        assert!(dir().is_none());
    }
}
