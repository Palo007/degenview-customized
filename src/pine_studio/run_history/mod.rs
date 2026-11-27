//! Run history: the backtests and optimizer runs of one script, kept on disk so a result can be
//! found, pinned, labelled and compared later. This file holds the entry types; `store` the
//! per-script file. See docs/plans/pine-strategy-lab/phase4-run-history.md.

// Remove once the later packets (R2 onward) use these.

pub mod compare;
pub mod panel;
pub mod record;
pub mod store;

use crate::model::DataSource;
use crate::model::pine::instance::StoredInput;
use crate::pine::compiler::program::InputValue;
use crate::pine::strategy::optimizer::space::{Axis, Range};
use crate::pine::strategy::optimizer::{Cell, Figures, Heatmap, Metric, Row};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::Duration;

// R8 reads these through the assistant tool.
#[allow(unused_imports)]
pub use panel::{HistoryLink, RunHistoryPanel};
#[allow(unused_imports)]
pub use store::RunHistory;

/// What the History view asks for. The panel handles most itself; `Apply` and `ApplyRow` come
/// back as an [`panel::Apply`] for the preview.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Select(u64),
    ToggleCompare(u64),
    Pin(u64, bool),
    StartRename(u64),
    EditRename(String),
    CommitRename,
    CancelRename,
    Delete(u64),
    Apply(u64),
    /// A row of the selected optimizer entry's table, by position in its stored rows.
    SelectRow(usize),
    ApplyRow(u64, usize),
}

/// Everything the History view draws, borrowed from the panel.
pub struct View<'a> {
    pub entries: &'a [Entry],
    pub selected: &'a [u64],
    /// The key of the run on screen now.
    pub now_key: Option<&'a str>,
    /// The hash of the script in the editor.
    pub current_hash: Option<&'a str>,
    pub renaming: Option<(u64, &'a str)>,
    pub opt_selected: Option<usize>,
    pub note: Option<&'a str>,
    pub pinned_full: bool,
}

/// The file format version. A file with a higher version is read-only.
pub const VERSION: u32 = 1;
/// Unpinned Preview and Assistant entries kept.
pub const MAX_RUNS: usize = 30;
/// Unpinned Optimizer and AssistantOptimizer entries kept.
pub const MAX_OPTIMIZER_RUNS: usize = 10;
pub const MAX_PINNED: usize = 20;
pub const MAX_LABEL_CHARS: usize = 60;
pub const MAX_ROWS_KEPT: usize = 100;
pub const MAX_HEATMAP_CELLS: usize = 2_500;
/// How long a result must stay unchanged before it is recorded.
pub const SETTLE: Duration = Duration::from_secs(3);
pub const DIR_NAME: &str = "script_preview_history";

/// What produced an entry.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Preview,
    Assistant,
    Optimizer,
    AssistantOptimizer,
}

impl Origin {
    pub fn is_optimizer(self) -> bool {
        matches!(self, Origin::Optimizer | Origin::AssistantOptimizer)
    }

    pub fn title(self) -> &'static str {
        match self {
            Origin::Preview => "Preview",
            Origin::Assistant => "Assistant",
            Origin::Optimizer => "Optimizer",
            Origin::AssistantOptimizer => "Assistant optimizer",
        }
    }
}

/// One input as it was in effect, with the title it had then.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct InputRow {
    pub id: String,
    pub title: String,
    pub value: StoredInput,
}

/// The optimizer's figures of one run, as stored.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct StoredFigures {
    pub trades: usize,
    pub net_profit: f64,
    pub net_percent: f64,
    #[serde(default)]
    pub profit_factor: Option<f64>,
    pub max_drawdown: f64,
    pub max_drawdown_fraction: f64,
    #[serde(default)]
    pub win_rate: Option<f64>,
    #[serde(default)]
    pub sharpe: Option<f64>,
    #[serde(default)]
    pub sortino: Option<f64>,
}

impl From<&Figures> for StoredFigures {
    fn from(f: &Figures) -> Self {
        Self {
            trades: f.trades,
            net_profit: f.net_profit,
            net_percent: f.net_percent,
            profit_factor: f.profit_factor,
            max_drawdown: f.max_drawdown,
            max_drawdown_fraction: f.max_drawdown_fraction,
            win_rate: f.win_rate,
            sharpe: f.sharpe,
            sortino: f.sortino,
        }
    }
}

impl StoredFigures {
    pub fn to_figures(&self) -> Figures {
        Figures {
            trades: self.trades,
            net_profit: self.net_profit,
            net_percent: self.net_percent,
            profit_factor: self.profit_factor,
            max_drawdown: self.max_drawdown,
            max_drawdown_fraction: self.max_drawdown_fraction,
            win_rate: self.win_rate,
            sharpe: self.sharpe,
            sortino: self.sortino,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub enum StoredResult {
    Ok(StoredFigures),
    Err(String),
}

impl From<&Result<Figures, String>> for StoredResult {
    fn from(r: &Result<Figures, String>) -> Self {
        match r {
            Ok(f) => StoredResult::Ok(f.into()),
            Err(e) => StoredResult::Err(e.clone()),
        }
    }
}

impl StoredResult {
    pub fn to_result(&self) -> Result<Figures, String> {
        match self {
            StoredResult::Ok(f) => Ok(f.to_figures()),
            StoredResult::Err(e) => Err(e.clone()),
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct StoredRow {
    pub index: usize,
    pub values: Vec<StoredInput>,
    pub in_sample: StoredResult,
    #[serde(default)]
    pub out_of_sample: Option<StoredResult>,
}

impl From<&Row> for StoredRow {
    fn from(row: &Row) -> Self {
        Self {
            index: row.index,
            values: row.values.iter().map(StoredInput::from).collect(),
            in_sample: (&row.in_sample).into(),
            out_of_sample: row.out_of_sample.as_ref().map(StoredResult::from),
        }
    }
}

impl StoredRow {
    pub fn to_row(&self) -> Row {
        Row {
            index: self.index,
            values: self.values.iter().cloned().map(InputValue::from).collect(),
            in_sample: self.in_sample.to_result(),
            out_of_sample: self.out_of_sample.as_ref().map(StoredResult::to_result),
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct StoredAxis {
    pub id: String,
    pub title: String,
    pub values: Vec<StoredInput>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StoredSearch {
    Grid,
    Random { samples: usize },
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct StoredCell {
    pub score: f64,
    pub net_profit: f64,
    /// Position in `OptimizerRecord::rows`; None when that row was not kept.
    #[serde(default)]
    pub kept: Option<usize>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct StoredHeatmap {
    pub xs: Vec<StoredInput>,
    pub ys: Vec<StoredInput>,
    pub cells: Vec<Option<StoredCell>>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct OptimizerRecord {
    /// `Metric::key()`.
    pub metric: String,
    pub search: StoredSearch,
    pub min_trades: usize,
    pub in_sample: u8,
    pub axes: Vec<StoredAxis>,
    pub total: usize,
    pub runs: usize,
    pub failed: usize,
    pub elapsed_ms: u64,
    #[serde(default)]
    pub cut_time: Option<i64>,
    #[serde(default)]
    pub cancelled: bool,
    /// Rank order, at most `MAX_ROWS_KEPT`.
    pub rows: Vec<StoredRow>,
    #[serde(default)]
    pub heatmap: Option<StoredHeatmap>,
}

impl OptimizerRecord {
    pub fn rows(&self) -> Vec<Row> {
        self.rows.iter().map(StoredRow::to_row).collect()
    }

    pub fn axes(&self) -> Vec<Axis> {
        self.axes
            .iter()
            .map(|a| Axis {
                id: a.id.clone(),
                title: a.title.clone(),
                range: Range::List(a.values.iter().cloned().map(InputValue::from).collect()),
            })
            .collect()
    }

    pub fn metric(&self) -> Metric {
        Metric::from_key(&self.metric).unwrap_or_default()
    }

    /// A cell whose row was not kept gets `row = usize::MAX`, which selects nothing.
    pub fn heatmap(&self) -> Option<Heatmap> {
        let h = self.heatmap.as_ref()?;
        Some(Heatmap {
            xs: h.xs.iter().cloned().map(InputValue::from).collect(),
            ys: h.ys.iter().cloned().map(InputValue::from).collect(),
            cells: h
                .cells
                .iter()
                .map(|c| {
                    c.as_ref().map(|c| Cell {
                        score: c.score,
                        row: c.kept.unwrap_or(usize::MAX),
                        net_profit: c.net_profit,
                    })
                })
                .collect(),
        })
    }
}

/// One recorded run.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Entry {
    pub id: u64,
    pub at_ms: i64,
    pub origin: Origin,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub pinned: bool,
    pub key: String,
    pub source_hash: String,
    pub symbol: String,
    pub data_source: DataSource,
    pub timeframe: String,
    pub bars: usize,
    pub first_bar_ms: i64,
    pub last_bar_ms: i64,
    /// Effective values, in schema order.
    pub inputs: Vec<InputRow>,
    /// The Properties values, including bars, from and to.
    #[serde(default)]
    pub properties: BTreeMap<String, StoredInput>,
    /// Optimizer: the best kept eligible row, in-sample.
    #[serde(default)]
    pub figures: Option<StoredFigures>,
    #[serde(default)]
    pub optimizer: Option<OptimizerRecord>,
}

/// The file of one script. Entries are newest first.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct HistoryFile {
    pub version: u32,
    pub script_id: String,
    pub next_id: u64,
    pub entries: Vec<Entry>,
}
