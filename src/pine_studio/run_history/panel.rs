//! The run history of the script in the Script Preview: the open stores (one per script, shared
//! with the assistant), the settle rule that decides when a result is recorded, and the actions of
//! the History view. Nothing here starts a thread; files are written after the lock is let go.
use super::store::{self, RunHistory};
use super::{Action, Entry, InputRow, MAX_PINNED, SETTLE, View, record};
use crate::model::DataSource;
use crate::model::pine::instance::StoredInput;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

/// What the assistant needs to read and record runs of the script on screen.
// R8: the assistant tool reads the fields.
#[allow(dead_code)]
#[derive(Clone)]
pub struct HistoryLink {
    pub store: Arc<Mutex<RunHistory>>,
    pub current_hash: Option<String>,
    pub data_source: DataSource,
    pub timeframe: String,
    pub base_properties: BTreeMap<String, StoredInput>,
}

/// What the preview must apply to the inputs.
#[derive(Clone, Debug, PartialEq)]
pub enum Apply {
    /// The inputs of a run.
    Inputs(Vec<InputRow>),
    /// The inputs of an optimizer entry, then the values of one row over its axes.
    Row(Vec<InputRow>, Vec<(String, StoredInput)>),
}

/// Locks a store, ignoring poisoning (a panic elsewhere must not hide the history).
pub fn lock(store: &Mutex<RunHistory>) -> MutexGuard<'_, RunHistory> {
    store.lock().unwrap_or_else(|e| e.into_inner())
}

/// Writes what changed, after the lock is let go.
pub fn flush(store: &Mutex<RunHistory>) {
    let pending = lock(store).pending_write();
    if let Some((path, text)) = pending {
        store::write_file(&path, &text);
    }
}

pub struct RunHistoryPanel {
    dir: Option<PathBuf>,
    stores: HashMap<String, Arc<Mutex<RunHistory>>>,
    script_id: Option<String>,
    current_hash: Option<String>,
    now_key: Option<String>,
    pending: Option<(String, Instant)>,
    pub selected: Vec<u64>,
    pub renaming: Option<(u64, String)>,
    pub opt_selected: Option<usize>,
    pub note: Option<String>,
    /// The entries as of a revision of the shown script's store.
    snapshot: Option<(u64, Vec<Entry>)>,
}

impl RunHistoryPanel {
    /// `dir` is where the files go (None: memory only, for tests).
    pub fn new(dir: Option<PathBuf>) -> Self {
        Self {
            dir,
            stores: HashMap::new(),
            script_id: None,
            current_hash: None,
            now_key: None,
            pending: None,
            selected: Vec::new(),
            renaming: None,
            opt_selected: None,
            note: None,
            snapshot: None,
        }
    }

    /// Shows the history of another script. One store per script id, so the view and the
    /// assistant never hold two copies of one file.
    pub fn switch_script(&mut self, id: &str) {
        let dir = self.dir.clone();
        self.stores
            .entry(id.to_string())
            .or_insert_with(|| Arc::new(Mutex::new(RunHistory::open(dir.as_deref(), id))));
        self.script_id = Some(id.to_string());
        self.selected.clear();
        self.renaming = None;
        self.opt_selected = None;
        self.note = None;
        self.pending = None;
        self.now_key = None;
        self.current_hash = None;
        self.snapshot = None;
    }

    /// Forgets the script (none open).
    #[allow(dead_code)] // R8
    pub fn clear_script(&mut self) {
        self.script_id = None;
        self.reset_candidate();
        self.selected.clear();
        self.renaming = None;
        self.opt_selected = None;
        self.snapshot = None;
    }

    pub fn source_changed(&mut self, source: &str) {
        self.current_hash = Some(record::source_hash(source));
    }

    pub fn store(&self) -> Option<Arc<Mutex<RunHistory>>> {
        self.stores.get(self.script_id.as_deref()?).cloned()
    }

    pub fn hash(&self) -> Option<&str> {
        self.current_hash.as_deref()
    }

    /// True while a result waits to settle (the caller keeps repainting).
    pub fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// Drops the waiting result: the script changed, failed to compile or is no strategy.
    pub fn reset_candidate(&mut self) {
        self.pending = None;
        self.now_key = None;
    }

    pub fn link(
        &self,
        data_source: DataSource,
        timeframe: &str,
        base_properties: BTreeMap<String, StoredInput>,
    ) -> Option<HistoryLink> {
        Some(HistoryLink {
            store: self.store()?,
            current_hash: self.current_hash.clone(),
            data_source,
            timeframe: timeframe.to_string(),
            base_properties,
        })
    }

    /// Offers the result on screen. It is recorded once its key held still for `SETTLE` and is
    /// not stored yet. `None` (nothing to judge this frame) keeps the wait; only another key
    /// restarts it. True when an entry was added.
    pub fn offer(&mut self, candidate: Option<(String, Entry)>, now: Instant) -> bool {
        let Some((key, entry)) = candidate else {
            return false;
        };
        self.now_key = Some(key.clone());
        let Some(store) = self.store() else {
            return false;
        };
        if lock(&store).find_key(&key).is_some() {
            self.pending = None;
            return false;
        }
        match &self.pending {
            Some((k, since)) if *k == key => {
                if now.saturating_duration_since(*since) < SETTLE {
                    return false;
                }
                self.pending = None;
                let added = lock(&store).add(entry).is_some();
                flush(&store);
                added
            }
            _ => {
                self.pending = Some((key, now));
                false
            }
        }
    }

    /// Handles an action; selection, pin, rename and delete are done here.
    pub fn apply(&mut self, action: Action) -> Option<Apply> {
        let store = self.store()?;
        match action {
            Action::Select(id) => {
                self.selected = vec![id];
                self.opt_selected = None;
            }
            Action::ToggleCompare(id) => {
                if let Some(pos) = self.selected.iter().position(|&s| s == id) {
                    self.selected.remove(pos);
                } else {
                    if self.selected.len() >= 2 {
                        self.selected.remove(0);
                    }
                    self.selected.push(id);
                }
                self.opt_selected = None;
            }
            Action::Pin(id, pinned) => {
                let done = lock(&store).set_pinned(id, pinned);
                flush(&store);
                self.note = (!done).then(|| format!("{MAX_PINNED} runs are pinned already"));
            }
            Action::StartRename(id) => {
                let label = lock(&store)
                    .get(id)
                    .map(|e| e.label.clone().unwrap_or_default())?;
                self.renaming = Some((id, label));
            }
            Action::EditRename(text) => {
                if let Some((_, label)) = &mut self.renaming {
                    *label = text;
                }
            }
            Action::CommitRename => {
                if let Some((id, label)) = self.renaming.take() {
                    lock(&store).rename(id, &label);
                    flush(&store);
                }
            }
            Action::CancelRename => self.renaming = None,
            Action::Delete(id) => {
                lock(&store).delete(id);
                flush(&store);
                self.selected.retain(|&s| s != id);
                if self.renaming.as_ref().is_some_and(|(r, _)| *r == id) {
                    self.renaming = None;
                }
                self.opt_selected = None;
            }
            Action::Apply(id) => {
                let inputs = lock(&store).get(id)?.inputs.clone();
                return Some(Apply::Inputs(inputs));
            }
            Action::SelectRow(pos) => self.opt_selected = Some(pos),
            Action::ApplyRow(id, pos) => {
                let guard = lock(&store);
                let entry = guard.get(id)?;
                let record = entry.optimizer.as_ref()?;
                let row = record.rows.get(pos)?;
                let values = record
                    .axes
                    .iter()
                    .zip(&row.values)
                    .map(|(axis, value)| (axis.id.clone(), value.clone()))
                    .collect();
                return Some(Apply::Row(entry.inputs.clone(), values));
            }
        }
        None
    }

    /// The view of the shown script. The entries are copied only when the store changed.
    #[allow(dead_code)] // the History tab uses refresh + view_ref; R8 and tests use this
    pub fn view(&mut self) -> View<'_> {
        self.refresh();
        self.view_ref()
    }

    /// Copies the entries when the store changed since the last call.
    pub fn refresh(&mut self) {
        let revision = self.store().map(|s| {
            let guard = lock(&s);
            let revision = guard.revision();
            let stale = self.snapshot.as_ref().is_none_or(|(r, _)| *r != revision);
            if stale {
                self.snapshot = Some((revision, guard.entries().to_vec()));
            }
            revision
        });
        if revision.is_none() {
            self.snapshot = None;
        }
    }

    /// The view as of the last [`refresh`](Self::refresh).
    pub fn view_ref(&self) -> View<'_> {
        let entries: &[Entry] = self.snapshot.as_ref().map_or(&[], |(_, e)| e);
        View {
            entries,
            selected: &self.selected,
            now_key: self.now_key.as_deref(),
            current_hash: self.current_hash.as_deref(),
            renaming: self.renaming.as_ref().map(|(id, s)| (*id, s.as_str())),
            opt_selected: self.opt_selected,
            note: self.note.as_deref(),
            pinned_full: entries.iter().filter(|e| e.pinned).count() >= MAX_PINNED,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pine_studio::run_history::StoredResult;
    use crate::pine_studio::run_history::{
        OptimizerRecord, Origin, StoredAxis, StoredRow, StoredSearch,
    };
    use std::time::Duration;

    fn entry(key: &str) -> Entry {
        Entry {
            id: 0,
            at_ms: 1,
            origin: Origin::Preview,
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

    fn panel() -> RunHistoryPanel {
        let mut p = RunHistoryPanel::new(None);
        p.switch_script("s1");
        p
    }

    fn count(p: &RunHistoryPanel) -> usize {
        lock(&p.store().unwrap()).entries().len()
    }

    fn offer(p: &mut RunHistoryPanel, key: &str, at: Instant) -> bool {
        p.offer(Some((key.to_string(), entry(key))), at)
    }

    fn add(p: &mut RunHistoryPanel, key: &str) -> u64 {
        lock(&p.store().unwrap()).add(entry(key)).unwrap()
    }

    #[test]
    fn a_result_is_recorded_once_it_held_still() {
        let mut p = panel();
        let t = Instant::now();
        assert!(!offer(&mut p, "a", t));
        assert!(!offer(&mut p, "a", t + Duration::from_secs(1)));
        assert!(offer(&mut p, "a", t + Duration::from_secs(3)));
        assert_eq!(count(&p), 1);
        assert!(!offer(&mut p, "a", t + Duration::from_secs(4)));
        assert_eq!(count(&p), 1);
    }

    #[test]
    fn another_key_restarts_the_wait() {
        let mut p = panel();
        let t = Instant::now();
        offer(&mut p, "a", t);
        assert!(!offer(&mut p, "b", t + Duration::from_secs(2)));
        assert!(!offer(&mut p, "b", t + Duration::from_secs(4)));
        assert!(offer(&mut p, "b", t + Duration::from_secs(5)));
        assert_eq!(count(&p), 1);
    }

    #[test]
    fn nothing_to_judge_keeps_the_wait() {
        let mut p = panel();
        let t = Instant::now();
        offer(&mut p, "a", t);
        assert!(!p.offer(None, t + Duration::from_secs(1)));
        assert!(p.is_pending());
        assert!(offer(&mut p, "a", t + Duration::from_secs(3)));
    }

    #[test]
    fn a_stored_key_is_never_added_again() {
        let mut p = panel();
        add(&mut p, "a");
        let t = Instant::now();
        assert!(!offer(&mut p, "a", t));
        assert!(!offer(&mut p, "a", t + Duration::from_secs(9)));
        assert_eq!(count(&p), 1);
        assert!(!p.is_pending());
        assert_eq!(p.view().now_key, Some("a"));
    }

    #[test]
    fn switching_script_resets_and_shares_the_store() {
        let mut p = panel();
        let first = p.store().unwrap();
        offer(&mut p, "a", Instant::now());
        p.switch_script("s2");
        assert!(!p.is_pending());
        assert!(!Arc::ptr_eq(&first, &p.store().unwrap()));
        p.switch_script("s1");
        assert!(Arc::ptr_eq(&first, &p.store().unwrap()));
    }

    #[test]
    fn select_and_compare() {
        let mut p = panel();
        let ids: Vec<u64> = ["a", "b", "c"].iter().map(|k| add(&mut p, k)).collect();
        p.apply(Action::Select(ids[0]));
        assert_eq!(p.selected, vec![ids[0]]);
        p.apply(Action::ToggleCompare(ids[1]));
        assert_eq!(p.selected, vec![ids[0], ids[1]]);
        p.apply(Action::ToggleCompare(ids[2]));
        assert_eq!(p.selected, vec![ids[1], ids[2]]);
        p.apply(Action::ToggleCompare(ids[1]));
        assert_eq!(p.selected, vec![ids[2]]);
    }

    #[test]
    fn pinning_is_refused_at_the_limit() {
        let mut p = panel();
        for i in 0..MAX_PINNED {
            let id = add(&mut p, &format!("k{i}"));
            p.apply(Action::Pin(id, true));
        }
        assert!(p.view().pinned_full);
        let extra = add(&mut p, "extra");
        p.apply(Action::Pin(extra, true));
        assert!(p.note.is_some());
        assert!(!lock(&p.store().unwrap()).get(extra).unwrap().pinned);
        p.apply(Action::Pin(1, false));
        assert!(!p.view().pinned_full);
    }

    #[test]
    fn renaming() {
        let mut p = panel();
        let id = add(&mut p, "a");
        p.apply(Action::StartRename(id));
        assert_eq!(p.renaming, Some((id, String::new())));
        p.apply(Action::EditRename("best".into()));
        p.apply(Action::CommitRename);
        assert!(p.renaming.is_none());
        assert_eq!(p.view().entries[0].label.as_deref(), Some("best"));
        p.apply(Action::StartRename(id));
        p.apply(Action::CancelRename);
        assert!(p.renaming.is_none());
    }

    #[test]
    fn delete_clears_the_selection_and_takes_pinned_ones_too() {
        let mut p = panel();
        let a = add(&mut p, "a");
        let b = add(&mut p, "b");
        p.apply(Action::Pin(b, true));
        p.apply(Action::Select(a));
        p.apply(Action::Delete(a));
        assert!(p.selected.is_empty());
        p.apply(Action::Delete(b));
        assert_eq!(count(&p), 0);
        assert_eq!(p.view().entries.len(), 0);
    }

    #[test]
    fn apply_returns_the_inputs() {
        let mut p = panel();
        let id = add(&mut p, "a");
        let out = p.apply(Action::Apply(id));
        assert_eq!(out, Some(Apply::Inputs(entry("a").inputs)));
    }

    #[test]
    fn apply_row_returns_the_axis_values() {
        let mut p = panel();
        let mut e = entry("o");
        e.origin = Origin::Optimizer;
        e.optimizer = Some(OptimizerRecord {
            metric: "net_profit".into(),
            search: StoredSearch::Grid,
            min_trades: 1,
            in_sample: 0,
            axes: vec![StoredAxis {
                id: "len".into(),
                title: "Length".into(),
                values: vec![StoredInput::Int(5), StoredInput::Int(9)],
            }],
            total: 2,
            runs: 2,
            failed: 0,
            elapsed_ms: 1,
            cut_time: None,
            cancelled: false,
            rows: vec![StoredRow {
                index: 1,
                values: vec![StoredInput::Int(9)],
                in_sample: StoredResult::Err("x".into()),
                out_of_sample: None,
            }],
            heatmap: None,
        });
        let id = lock(&p.store().unwrap()).add(e).unwrap();
        let out = p.apply(Action::ApplyRow(id, 0));
        assert_eq!(
            out,
            Some(Apply::Row(
                entry("o").inputs,
                vec![("len".to_string(), StoredInput::Int(9))]
            ))
        );
        assert_eq!(p.apply(Action::ApplyRow(id, 5)), None);
    }

    #[test]
    fn the_view_follows_the_store() {
        let mut p = panel();
        assert_eq!(p.view().entries.len(), 0);
        add(&mut p, "a");
        assert_eq!(p.view().entries.len(), 1);
        add(&mut p, "b");
        assert_eq!(p.view().entries.len(), 2);
    }
}
