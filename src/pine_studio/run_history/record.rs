//! Building history entries: the run key, the effective inputs, and the backtest and optimizer
//! entries. Pure; ids are 0 until `RunHistory::add`.

use super::{
    Entry, InputRow, MAX_HEATMAP_CELLS, MAX_ROWS_KEPT, OptimizerRecord, Origin, StoredAxis,
    StoredCell, StoredFigures, StoredHeatmap, StoredRow, StoredSearch,
};
use crate::host::pine::optimize::{Request, Summary};
use crate::model::pine::instance::StoredInput;
use crate::pine::compiler::program::InputSchema;
use crate::pine::inputs::values::InputValues;
use crate::pine::strategy::StrategyReport;
use crate::pine::strategy::optimizer::{Figures, Search, heatmap, is_eligible, rank};
use crate::store::scripts::hash_source;
use degenview_market_core::DataSource;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};

/// Every declared input in schema order, with the override or the default, and its title.
pub fn effective_inputs(schema: &InputSchema, overrides: &InputValues) -> Vec<InputRow> {
    schema
        .inputs
        .iter()
        .map(|def| {
            let value = overrides.get(&def.id).unwrap_or(&def.default_value);
            InputRow {
                id: def.id.clone(),
                title: def.title.clone().unwrap_or_else(|| def.id.clone()),
                value: StoredInput::from(value),
            }
        })
        .collect()
}

/// The Properties values as stored (sorted by name).
pub fn properties_map(values: &InputValues) -> BTreeMap<String, StoredInput> {
    values
        .iter()
        .map(|(id, value)| (id.clone(), StoredInput::from(value)))
        .collect()
}

/// SHA-256 hex of the run's identity: script, effective inputs, properties and market. The
/// order inputs or properties were filled in does not matter.
pub fn key(
    source_hash: &str,
    inputs: &[InputRow],
    properties: &BTreeMap<String, StoredInput>,
    symbol: &str,
    data_source: DataSource,
    timeframe: &str,
) -> String {
    let values: BTreeMap<&str, &StoredInput> =
        inputs.iter().map(|r| (r.id.as_str(), &r.value)).collect();
    let json = serde_json::to_string(&(
        source_hash,
        values,
        properties,
        symbol,
        data_source,
        timeframe,
    ))
    .unwrap_or_default();
    let digest = Sha256::digest(json.as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// What the caller knows about a run besides its result.
#[derive(Clone, Debug)]
pub struct RunParts {
    pub origin: Origin,
    pub source_hash: String,
    pub symbol: String,
    pub data_source: DataSource,
    pub timeframe: String,
    pub bars: usize,
    pub first_bar_ms: i64,
    pub last_bar_ms: i64,
    pub inputs: Vec<InputRow>,
    pub properties: BTreeMap<String, StoredInput>,
    pub now_ms: i64,
}

fn base_entry(parts: RunParts) -> Entry {
    let key = key(
        &parts.source_hash,
        &parts.inputs,
        &parts.properties,
        &parts.symbol,
        parts.data_source,
        &parts.timeframe,
    );
    Entry {
        id: 0,
        at_ms: parts.now_ms,
        origin: parts.origin,
        label: None,
        pinned: false,
        key,
        source_hash: parts.source_hash,
        symbol: parts.symbol,
        data_source: parts.data_source,
        timeframe: parts.timeframe,
        bars: parts.bars,
        first_bar_ms: parts.first_bar_ms,
        last_bar_ms: parts.last_bar_ms,
        inputs: parts.inputs,
        properties: parts.properties,
        figures: None,
        optimizer: None,
    }
}

/// A backtest's entry; None when the strategy made no trades.
pub fn backtest_entry(parts: RunParts, report: &StrategyReport) -> Option<Entry> {
    if report.trades.is_empty() {
        return None;
    }
    let mut entry = base_entry(parts);
    entry.figures = Some(StoredFigures::from(&Figures::of(report)));
    Some(entry)
}

/// An optimizer run's entry: the best `MAX_ROWS_KEPT` rows in rank order and the heatmap when it
/// is small enough. None when no combination ran.
pub fn optimizer_entry(parts: RunParts, request: &Request, summary: &Summary) -> Option<Entry> {
    if summary.rows.is_empty() {
        return None;
    }
    let (metric, min_trades) = (request.metric, request.min_trades);
    let order = rank(&summary.rows, metric, min_trades);
    let kept_order = &order[..order.len().min(MAX_ROWS_KEPT)];
    // Position in summary.rows -> position among the kept rows.
    let kept_at: HashMap<usize, usize> = kept_order
        .iter()
        .enumerate()
        .map(|(kept, &position)| (position, kept))
        .collect();
    let rows: Vec<StoredRow> = kept_order
        .iter()
        .map(|&p| StoredRow::from(&summary.rows[p]))
        .collect();
    let figures = kept_order
        .iter()
        .map(|&p| &summary.rows[p])
        .find(|row| is_eligible(row, metric, min_trades))
        .and_then(|row| row.in_sample.as_ref().ok())
        .map(StoredFigures::from);
    let map = heatmap(&summary.rows, &request.axes, metric, min_trades)
        .filter(|h| h.xs.len() * h.ys.len() <= MAX_HEATMAP_CELLS)
        .map(|h| StoredHeatmap {
            xs: h.xs.iter().map(StoredInput::from).collect(),
            ys: h.ys.iter().map(StoredInput::from).collect(),
            cells: h
                .cells
                .iter()
                .map(|cell| {
                    cell.as_ref().map(|c| StoredCell {
                        score: c.score,
                        net_profit: c.net_profit,
                        kept: kept_at.get(&c.row).copied(),
                    })
                })
                .collect(),
        });
    let axes = request
        .axes
        .iter()
        .map(|axis| StoredAxis {
            id: axis.id.clone(),
            title: axis.title.clone(),
            values: axis
                .values()
                .unwrap_or_default()
                .iter()
                .map(StoredInput::from)
                .collect(),
        })
        .collect();
    let record = OptimizerRecord {
        metric: metric.key().to_owned(),
        search: match request.search {
            Search::Grid => StoredSearch::Grid,
            Search::Random { samples } => StoredSearch::Random { samples },
        },
        min_trades,
        in_sample: request.in_sample,
        axes,
        total: summary.total,
        runs: summary.runs,
        failed: summary.failed,
        elapsed_ms: summary.elapsed.as_millis() as u64,
        cut_time: summary.cut_time,
        cancelled: summary.cancelled,
        rows,
        heatmap: map,
    };
    let mut entry = base_entry(parts);
    entry.figures = figures;
    entry.optimizer = Some(record);
    Some(entry)
}

/// The hash of a script's source, as stored in `Entry::source_hash`.
pub fn source_hash(source: &str) -> String {
    hash_source(source)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::pine::optimize::Request;
    use crate::pine::compiler;
    use crate::pine::compiler::program::{InputValue, SymbolInfo};
    use crate::pine::strategy::optimizer::space::Axis;
    use crate::pine::strategy::optimizer::{Metric, Range, Row};
    use crate::pine::strategy::{StrategySettings, Trade};
    use crate::pine::syntax::token::Limits;
    use crate::pine_studio::run_history::StoredResult;
    use crate::store::scripts::registry::LibraryRegistry;
    use std::sync::Arc;

    const SRC: &str = "//@version=6\nstrategy(\"t\")\na = input.int(5, \"Alpha\")\nb = input.float(2.5)\nc = input.bool(true, \"Gamma\")\nplot(close + a + b)\n";

    fn schema() -> InputSchema {
        compiler::compile(SRC, Limits::default(), &LibraryRegistry).input_schema
    }

    fn report(profits: &[f64]) -> StrategyReport {
        let trades = profits
            .iter()
            .map(|&profit| Trade {
                is_long: true,
                profit,
                ..Trade::default()
            })
            .collect();
        StrategyReport {
            declared: Default::default(),
            settings: StrategySettings {
                initial_capital: 100.0,
                ..StrategySettings::default()
            },
            trades,
            open_trades: Vec::new(),
            closes: vec![1.0; 4],
            equity: vec![100.0, 120.0, 110.0, 140.0],
            times: vec![0, 1, 2, 3],
            open_profit: 0.0,
            chart: Default::default(),
        }
    }

    fn parts(inputs: Vec<InputRow>, properties: BTreeMap<String, StoredInput>) -> RunParts {
        RunParts {
            origin: Origin::Preview,
            source_hash: "h".into(),
            symbol: "BTCUSDT".into(),
            data_source: DataSource::Binance,
            timeframe: "1h".into(),
            bars: 100,
            first_bar_ms: 1,
            last_bar_ms: 2,
            inputs,
            properties,
            now_ms: 5,
        }
    }

    fn row_of(id: &str, value: StoredInput) -> InputRow {
        InputRow {
            id: id.into(),
            title: id.into(),
            value,
        }
    }

    #[test]
    fn effective_inputs_keep_schema_order_and_defaults() {
        let mut over = InputValues::new();
        over.insert("c".into(), InputValue::Bool(false));
        over.insert("a".into(), InputValue::Int(9));
        over.insert("gone".into(), InputValue::Int(1));
        let rows = effective_inputs(&schema(), &over);
        let ids: Vec<&str> = rows.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["a", "b", "c"]);
        assert_eq!(rows[0].value, StoredInput::Int(9));
        assert_eq!(rows[0].title, "Alpha");
        assert_eq!(rows[1].value, StoredInput::Float(2.5));
        assert_eq!(rows[1].title, "b");
        assert_eq!(rows[2].value, StoredInput::Bool(false));
    }

    #[test]
    fn key_ignores_fill_order_and_sees_every_part() {
        let mut p1 = InputValues::new();
        let mut p2 = InputValues::new();
        for (k, v) in [("x", 1.0), ("y", 2.0), ("z", 3.0)] {
            p1.insert(k.into(), InputValue::Float(v));
        }
        for (k, v) in [("z", 3.0), ("y", 2.0), ("x", 1.0)] {
            p2.insert(k.into(), InputValue::Float(v));
        }
        let rows = vec![
            row_of("a", StoredInput::Int(1)),
            row_of("b", StoredInput::Int(2)),
        ];
        let rows_rev: Vec<InputRow> = rows.iter().cloned().rev().collect();
        let k = |rows: &[InputRow], props: &InputValues, sym: &str, ds, tf: &str, h: &str| {
            key(h, rows, &properties_map(props), sym, ds, tf)
        };
        let base = k(&rows, &p1, "BTCUSDT", DataSource::Binance, "1h", "h");
        assert_eq!(base.len(), 64);
        assert_eq!(
            base,
            k(&rows_rev, &p2, "BTCUSDT", DataSource::Binance, "1h", "h")
        );
        let mut other_rows = rows.clone();
        other_rows[0].value = StoredInput::Int(7);
        let mut other_props = p1.clone();
        other_props.insert("x".into(), InputValue::Float(1.5));
        let variants = [
            k(&other_rows, &p1, "BTCUSDT", DataSource::Binance, "1h", "h"),
            k(
                &rows,
                &other_props,
                "BTCUSDT",
                DataSource::Binance,
                "1h",
                "h",
            ),
            k(&rows, &p1, "ETHUSDT", DataSource::Binance, "1h", "h"),
            k(&rows, &p1, "BTCUSDT", DataSource::Bybit, "1h", "h"),
            k(&rows, &p1, "BTCUSDT", DataSource::Binance, "4h", "h"),
            k(&rows, &p1, "BTCUSDT", DataSource::Binance, "1h", "g"),
        ];
        for v in &variants {
            assert_ne!(*v, base);
        }
    }

    #[test]
    fn backtest_entry_needs_trades_and_stores_figures() {
        assert!(backtest_entry(parts(vec![], BTreeMap::new()), &report(&[])).is_none());
        let r = report(&[20.0, -10.0, 30.0]);
        let e = backtest_entry(parts(vec![], BTreeMap::new()), &r).unwrap();
        assert_eq!(e.id, 0);
        assert_eq!(e.figures, Some(StoredFigures::from(&Figures::of(&r))));
        assert!(e.optimizer.is_none());
        assert_eq!(e.at_ms, 5);
    }

    fn figs(net: f64) -> Figures {
        Figures {
            trades: 10,
            net_profit: net,
            net_percent: net,
            ..Figures::default()
        }
    }

    fn axis(id: &str, n: i64) -> Axis {
        Axis {
            id: id.into(),
            title: id.to_uppercase(),
            range: Range::List((0..n).map(InputValue::Int).collect()),
        }
    }

    fn request(axes: Vec<Axis>) -> Request {
        Request {
            source: String::new(),
            bars: Arc::new(Vec::new()),
            symbol: SymbolInfo::default(),
            base_inputs: HashMap::new(),
            properties: Default::default(),
            axes,
            search: Search::Grid,
            metric: Metric::NetProfit,
            min_trades: 1,
            in_sample: 0,
        }
    }

    fn summary(rows: Vec<Row>) -> Summary {
        Summary {
            total: rows.len(),
            runs: rows.len(),
            rows,
            failed: 0,
            elapsed: std::time::Duration::from_millis(1500),
            cut_time: None,
            cancelled: false,
        }
    }

    /// Rows over a grid of `nx` x `ny`; net profit is the combination index.
    fn grid_rows(nx: i64, ny: i64) -> Vec<Row> {
        let mut rows = Vec::new();
        for y in 0..ny {
            for x in 0..nx {
                let index = rows.len();
                rows.push(Row {
                    index,
                    values: vec![InputValue::Int(x), InputValue::Int(y)],
                    in_sample: Ok(figs(index as f64)),
                    out_of_sample: None,
                });
            }
        }
        rows
    }

    #[test]
    fn optimizer_entry_keeps_the_top_hundred_in_rank_order() {
        // 15 x 10 = 150 rows; the best is the highest index.
        let req = request(vec![axis("a", 15), axis("b", 10)]);
        let sum = summary(grid_rows(15, 10));
        let e = optimizer_entry(parts(vec![], BTreeMap::new()), &req, &sum).unwrap();
        let rec = e.optimizer.as_ref().unwrap();
        assert_eq!(rec.rows.len(), 100);
        assert_eq!(rec.rows[0].index, 149);
        assert_eq!(rec.rows[99].index, 50);
        assert_eq!(rec.elapsed_ms, 1500);
        assert_eq!(rec.metric, "net_profit");
        assert_eq!(e.figures.as_ref().unwrap().net_profit, 149.0);
        // Cells of dropped rows point at nothing.
        let h = rec.heatmap.as_ref().unwrap();
        let dropped = h
            .cells
            .iter()
            .flatten()
            .filter(|c| c.kept.is_none())
            .count();
        assert_eq!(dropped, 50);
    }

    #[test]
    fn heatmap_cells_point_at_kept_positions() {
        let req = request(vec![axis("a", 3), axis("b", 2)]);
        let sum = summary(grid_rows(3, 2));
        let e = optimizer_entry(parts(vec![], BTreeMap::new()), &req, &sum).unwrap();
        let rec = e.optimizer.as_ref().unwrap();
        let h = rec.heatmap.as_ref().unwrap();
        assert_eq!(h.cells.len(), 6);
        for cell in h.cells.iter().flatten() {
            let kept = cell.kept.unwrap();
            assert_eq!(
                rec.rows[kept].in_sample,
                StoredResult::Ok(StoredFigures::from(&figs(cell.net_profit)))
            );
        }
        // Best row (index 5) is kept position 0, in the last cell.
        assert_eq!(h.cells[5].as_ref().unwrap().kept, Some(0));
    }

    #[test]
    fn a_huge_heatmap_is_not_kept() {
        let req = request(vec![axis("a", 51), axis("b", 50)]);
        let sum = summary(grid_rows(51, 50));
        let e = optimizer_entry(parts(vec![], BTreeMap::new()), &req, &sum).unwrap();
        assert!(e.optimizer.as_ref().unwrap().heatmap.is_none());
        assert_eq!(e.optimizer.as_ref().unwrap().rows.len(), 100);
    }

    #[test]
    fn record_round_trips_and_empty_summary_is_none() {
        let req = request(vec![axis("a", 3), axis("b", 2)]);
        let sum = summary(grid_rows(3, 2));
        let e = optimizer_entry(parts(vec![], BTreeMap::new()), &req, &sum).unwrap();
        let rec = e.optimizer.as_ref().unwrap();
        assert_eq!(rec.rows().len(), 6);
        assert_eq!(rec.rows()[0].index, 5);
        assert_eq!(rec.metric(), Metric::NetProfit);
        let axes = rec.axes();
        assert_eq!(axes.len(), 2);
        assert_eq!(axes[0].values().unwrap(), req.axes[0].values().unwrap());
        assert_eq!(axes[1].id, "b");
        let h = rec.heatmap().unwrap();
        assert_eq!(h.xs.len(), 3);
        assert_eq!(h.cells[5].as_ref().unwrap().row, 0);
        let json = serde_json::to_string(&e).unwrap();
        assert_eq!(serde_json::from_str::<Entry>(&json).unwrap(), e);
        assert!(optimizer_entry(parts(vec![], BTreeMap::new()), &req, &summary(vec![])).is_none());
    }
}
