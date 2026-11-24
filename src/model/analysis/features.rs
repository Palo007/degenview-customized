//! The whole analysis: `chart_features` (what the chart says) and `elliott_check` (does a proposed
//! count obey the rules). The output serializes to the compact JSON the tools return.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Serialize;
use serde_json::{Value, json};

use super::atr::{atr, last_atr};
use super::candles::{self, MAX_PATTERNS, PATTERN_BARS};
use super::divergence::{
    DivergenceOptions, DivergenceReport, MAX_DIVERGENCES, SeriesRef, divergences,
};
use super::drawing_checks::{DrawingInput, MAX_DRAWINGS, bar_at, bar_step_ms, check_drawing};
use super::elliott::{CountPoint, ElliottResult, Pattern, validate_elliott};
use super::fib::{FIB_LEGS, MAX_CONFLUENCES, fib_confluence, fib_levels};
use super::levels::{MAX_ZONES, support_resistance};
use super::pivots::{PivotMode, ZigZag, zigzag_pivots};
use super::report::{Table, TimeFormat, drawing_json, num};
use super::structure::{LabeledPivot, Structure, market_structure_with};
use super::{FeatureBar, drop_non_finite};

/// The version of the detector rules. It changes whenever a rule or a default changes what a
/// given input reports, so a reading can be tied to the rules that made it.
pub const DETECTOR_VERSION: &str = "1";
/// Structure labels equal within this many ATRs (of the ATR when the later pivot was confirmed).
const STRUCTURE_TOLERANCE_ATR: f64 = 0.05;
/// Labels listed in `structure.lastLabels`.
const LAST_LABELS: usize = 6;
const PRICE_DIGITS: usize = 6;
const INDICATOR_DIGITS: usize = 4;

/// One indicator output aligned to the input bars.
#[derive(Debug, Clone, PartialEq)]
pub struct OutputSeries {
    /// `"<indicator title>.<output name>"`, for example `RSI.rsi`.
    pub id: String,
    pub values: Vec<Option<f64>>,
}

/// An indicator on the chart. One that failed carries `error` and no outputs.
#[derive(Debug, Clone, PartialEq)]
pub struct IndicatorInput {
    pub name: String,
    /// An oscillator in its own pane (divergences are checked) rather than drawn over the price.
    pub own_pane: bool,
    pub outputs: Vec<OutputSeries>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FeaturesOptions {
    pub pivot: PivotMode,
    /// Bars around a pivot searched for an indicator's extreme (0 to 10).
    pub align_window: usize,
    /// Pivots in the table (5 to 100).
    pub max_pivots: usize,
    pub include_levels: bool,
    pub include_fib: bool,
    /// Candlestick candidates on the newest bars; needs bars with an open.
    pub include_patterns: bool,
}

impl Default for FeaturesOptions {
    fn default() -> Self {
        Self {
            pivot: PivotMode::default(),
            align_window: 2,
            max_pivots: 40,
            include_levels: true,
            include_fib: true,
            include_patterns: false,
        }
    }
}

/// What the report says about where the bars came from.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FeaturesMeta {
    pub workspace_id: String,
    pub chart_id: String,
    pub provider: String,
    pub symbol: String,
    /// Decides how times print: a date for `1d`, `1W`, `1M`, else date and minute.
    pub resolution: String,
    pub has_more_before: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FeaturesInput {
    pub bars: Vec<FeatureBar>,
    /// Empty to leave indicators out.
    pub indicators: Vec<IndicatorInput>,
    /// Empty to leave drawings out.
    pub drawings: Vec<DrawingInput>,
    pub options: FeaturesOptions,
    pub meta: FeaturesMeta,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputMeta {
    #[serde(rename = "workspace_id")]
    pub workspace_id: String,
    #[serde(rename = "chart_id")]
    pub chart_id: String,
    pub provider: String,
    pub symbol: String,
    pub resolution: String,
    pub bar_count: usize,
    pub first: Option<String>,
    pub last: Option<String>,
    pub has_more_before: bool,
    /// The rules and parameters that made this output: the same input and `detector` give the
    /// same JSON.
    pub detector: Value,
    /// No price step is known.
    pub price_step: Option<f64>,
    pub atr_last: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProvisionalOut {
    pub i: usize,
    pub t: String,
    pub kind: &'static str,
    pub price: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StructureOut {
    pub trend: &'static str,
    pub invalidation: Option<f64>,
    pub last_labels: Vec<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SkippedOut {
    pub series: String,
    pub reason: &'static str,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct IndicatorOut {
    pub name: String,
    pub pane: &'static str,
    pub outputs: BTreeMap<String, Option<f64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeaturesOutput {
    pub meta: OutputMeta,
    pub pivots: Table,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub levels: Option<Table>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fib_confluence: Option<Table>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub patterns: Option<Table>,
    pub provisional: Option<ProvisionalOut>,
    pub structure: StructureOut,
    pub divergences: Table,
    pub pairs: Table,
    pub divergence_skipped: Vec<SkippedOut>,
    pub indicators: Vec<IndicatorOut>,
    pub drawings: Vec<Value>,
    pub drawings_omitted: usize,
}

/// An indicator output kept for the analysis.
struct Series {
    id: String,
    own_pane: bool,
    values: Vec<Option<f64>>,
}

/// Evaluates a chart numerically. See the module docs of [`super`] for what the numbers mean.
pub fn chart_features(input: FeaturesInput) -> FeaturesOutput {
    let (bars, keep) = drop_non_finite(&input.bars);
    let options = input.options;
    let time = TimeFormat::for_resolution(&input.meta.resolution);
    let (series, indicators) = prepare_indicators(&input.indicators, &keep);

    let atr_values = atr(&bars, options.pivot.atr_period());
    let atr_last = last_atr(&atr_values);
    let ZigZag {
        pivots,
        provisional,
    } = zigzag_pivots(&bars, &atr_values, options.pivot);
    let structure = market_structure_with(&pivots, |p| {
        let known = p
            .confirmed_at
            .and_then(|j| atr_values.get(j).copied().flatten());
        STRUCTURE_TOLERANCE_ATR * known.unwrap_or(0.0)
    });
    let max_pivots = options.max_pivots.max(1);
    let reported: Vec<&LabeledPivot> = structure
        .pivots
        .iter()
        .skip(structure.pivots.len().saturating_sub(max_pivots))
        .collect();

    let mut out = FeaturesOutput {
        meta: meta(&input, &bars, atr_last, time),
        pivots: pivot_table(&reported, &series, options.align_window, time),
        levels: None,
        fib_confluence: None,
        patterns: None,
        provisional: provisional.map(|p| ProvisionalOut {
            i: p.index,
            t: time.format(p.time_ms),
            kind: p.kind.letter(),
            price: super::report::sig(p.price, PRICE_DIGITS),
        }),
        structure: structure_out(&structure),
        divergences: Table::new(&[
            "series",
            "kind",
            "side",
            "p1i",
            "p2i",
            "priceDelta",
            "indDelta",
            "confirmedI",
            "stillValid",
        ]),
        pairs: Table::new(&[
            "kind",
            "p1i",
            "p2i",
            "confirmedI",
            "checked",
            "skipped",
            "regular",
            "hidden",
            "none",
        ]),
        divergence_skipped: series
            .iter()
            .filter(|s| !s.own_pane)
            .map(|s| SkippedOut {
                series: s.id.clone(),
                reason: "overlay",
            })
            .collect(),
        indicators,
        drawings: Vec::new(),
        drawings_omitted: input.drawings.len().saturating_sub(MAX_DRAWINGS),
    };

    let reported_index: HashSet<usize> = reported.iter().map(|l| l.pivot.index).collect();
    let own: Vec<SeriesRef> = series
        .iter()
        .filter(|s| s.own_pane)
        .map(|s| SeriesRef {
            id: &s.id,
            values: &s.values,
        })
        .collect();
    // Without an oscillator there is nothing to compare, and pair rows would only say so.
    if !own.is_empty() {
        let report = divergences(
            &bars,
            &pivots,
            &own,
            DivergenceOptions {
                align_window: options.align_window,
                max_pairs: Some(max_pivots),
            },
        );
        fill_divergences(&mut out, report, &reported_index);
    }

    if options.include_levels || options.include_fib {
        let zones = support_resistance(&bars, &pivots, &atr_values, MAX_ZONES);
        if options.include_fib {
            let levels = fib_levels(&pivots, FIB_LEGS);
            let found = fib_confluence(&levels, &zones, atr_last.unwrap_or(0.0), MAX_CONFLUENCES);
            out.fib_confluence = Some(confluence_table(&found));
        }
        if options.include_levels {
            out.levels = Some(zone_table(&zones));
        }
    }

    if options.include_patterns {
        out.patterns = Some(pattern_table(&bars, time));
    }

    out.drawings = input
        .drawings
        .iter()
        .take(MAX_DRAWINGS)
        .map(|d| drawing_json(&check_drawing(d, &bars, &atr_values, &pivots), time))
        .collect();
    out
}

/// Cuts every output like the bars, drops constant ones, numbers duplicate names and summarises
/// each indicator by its last values.
fn prepare_indicators(
    inputs: &[IndicatorInput],
    keep: &[bool],
) -> (Vec<Series>, Vec<IndicatorOut>) {
    let mut series = Vec::new();
    let mut summaries = Vec::new();
    let mut seen: HashMap<String, usize> = HashMap::new();
    for indicator in inputs {
        let mut outputs = BTreeMap::new();
        for output in &indicator.outputs {
            let values: Vec<Option<f64>> = keep
                .iter()
                .enumerate()
                .filter(|(_, keep)| **keep)
                .map(|(i, _)| {
                    output
                        .values
                        .get(i)
                        .copied()
                        .flatten()
                        .filter(|v| v.is_finite())
                })
                .collect();
            if is_constant(&values) {
                continue;
            }
            let count = seen.entry(output.id.clone()).or_insert(0);
            *count += 1;
            let id = if *count == 1 {
                output.id.clone()
            } else {
                format!("{} #{count}", output.id)
            };
            outputs.insert(
                id.clone(),
                values
                    .iter()
                    .rev()
                    .find_map(|v| *v)
                    .and_then(|v| super::report::sig(v, INDICATOR_DIGITS)),
            );
            series.push(Series {
                id,
                own_pane: indicator.own_pane,
                values,
            });
        }
        summaries.push(IndicatorOut {
            name: indicator.name.clone(),
            pane: if indicator.own_pane { "own" } else { "overlay" },
            outputs,
            error: indicator.error.clone(),
        });
    }
    (series, summaries)
}

/// True when the finite values are all equal, or there are none.
fn is_constant(values: &[Option<f64>]) -> bool {
    let mut finite = values.iter().flatten();
    match finite.next() {
        None => true,
        Some(first) => finite.all(|v| v == first),
    }
}

fn meta(
    input: &FeaturesInput,
    bars: &[FeatureBar],
    atr_last: Option<f64>,
    time: TimeFormat,
) -> OutputMeta {
    let options = &input.options;
    let pivot = match options.pivot {
        PivotMode::Atr { multiple, period } => {
            json!({"mode": "atr", "multiple": multiple, "period": period})
        }
        PivotMode::Percent { percent } => json!({"mode": "percent", "percent": percent}),
    };
    let mut detector = json!({
        "version": DETECTOR_VERSION,
        "pivot": pivot,
        "alignWindow": options.align_window,
        "maxPivots": options.max_pivots,
        "structureToleranceAtr": STRUCTURE_TOLERANCE_ATR,
    });
    if options.include_patterns {
        detector["patternBars"] = json!(PATTERN_BARS);
    }
    let m = &input.meta;
    OutputMeta {
        workspace_id: m.workspace_id.clone(),
        chart_id: m.chart_id.clone(),
        provider: m.provider.clone(),
        symbol: m.symbol.clone(),
        resolution: m.resolution.clone(),
        bar_count: bars.len(),
        first: bars.first().map(|b| time.format(b.time_ms)),
        last: bars.last().map(|b| time.format(b.time_ms)),
        has_more_before: m.has_more_before,
        detector,
        price_step: None,
        atr_last: atr_last.and_then(|a| super::report::sig(a, PRICE_DIGITS)),
    }
}

fn structure_out(structure: &Structure) -> StructureOut {
    let labels: Vec<&'static str> = structure
        .pivots
        .iter()
        .filter_map(|l| l.label.map(|label| label.as_str()))
        .collect();
    StructureOut {
        trend: structure.trend.as_str(),
        invalidation: structure
            .invalidation
            .and_then(|v| super::report::sig(v, PRICE_DIGITS)),
        last_labels: labels[labels.len().saturating_sub(LAST_LABELS)..].to_vec(),
    }
}

fn pivot_table(
    reported: &[&LabeledPivot],
    series: &[Series],
    align_window: usize,
    time: TimeFormat,
) -> Table {
    let mut columns: Vec<String> = ["i", "t", "kind", "price", "label", "confirmedI"]
        .map(String::from)
        .to_vec();
    columns.extend(series.iter().map(|s| s.id.clone()));
    let mut table = Table::new(&columns);
    for labeled in reported {
        let p = &labeled.pivot;
        let mut row = vec![
            json!(p.index),
            json!(time.format(p.time_ms)),
            json!(p.kind.letter()),
            num(Some(p.price), PRICE_DIGITS),
            labeled.label.map_or(Value::Null, |l| json!(l.as_str())),
            p.confirmed_at.map_or(Value::Null, |c| json!(c)),
        ];
        row.extend(series.iter().map(|s| {
            num(
                super::divergence::value_at(&s.values, p, align_window),
                INDICATOR_DIGITS,
            )
        }));
        table.rows.push(row);
    }
    table
}

/// Fills the divergence and pair tables with the pairs whose second pivot is in the pivot table,
/// newest confirmation first.
fn fill_divergences(
    out: &mut FeaturesOutput,
    mut report: DivergenceReport,
    reported: &HashSet<usize>,
) {
    report
        .divergences
        .retain(|d| reported.contains(&d.p2.index));
    report
        .divergences
        .sort_by_key(|d| std::cmp::Reverse((d.confirmed_at, d.p2.index)));
    report.divergences.truncate(MAX_DIVERGENCES);
    for d in &report.divergences {
        out.divergences.rows.push(vec![
            json!(d.series),
            json!(d.kind.as_str()),
            json!(d.side.as_str()),
            json!(d.p1.index),
            json!(d.p2.index),
            num(Some(d.price_delta), PRICE_DIGITS),
            num(Some(d.indicator_delta), INDICATOR_DIGITS),
            json!(d.confirmed_at),
            json!(d.still_valid),
        ]);
    }
    report.pairs.retain(|p| reported.contains(&p.p2_index));
    report
        .pairs
        .sort_by_key(|p| std::cmp::Reverse((p.confirmed_at, p.p2_index)));
    for p in &report.pairs {
        out.pairs.rows.push(vec![
            json!(p.kind.letter()),
            json!(p.p1_index),
            json!(p.p2_index),
            json!(p.confirmed_at),
            json!(p.checked),
            json!(p.skipped),
            json!(p.regular),
            json!(p.hidden),
            json!(p.none),
        ]);
    }
}

/// The newest [`MAX_PATTERNS`] candlestick candidates, oldest first.
fn pattern_table(bars: &[FeatureBar], time: TimeFormat) -> Table {
    let found = candles::detect(bars);
    let mut table = Table::new(&["i", "t", "name", "side", "note"]);
    for c in &found[found.len().saturating_sub(MAX_PATTERNS)..] {
        table.rows.push(vec![
            json!(c.index),
            json!(time.format(bars[c.index].time_ms)),
            json!(c.pattern.name()),
            json!(c.pattern.side().as_str()),
            json!("candidate"),
        ]);
    }
    table
}

fn zone_table(zones: &[super::levels::Zone]) -> Table {
    let mut table = Table::new(&[
        "low", "high", "mid", "role", "pivots", "touches", "firstI", "lastI", "distAtr", "score",
    ]);
    for z in zones {
        table.rows.push(vec![
            num(Some(z.low), PRICE_DIGITS),
            num(Some(z.high), PRICE_DIGITS),
            num(Some(z.mid), PRICE_DIGITS),
            json!(z.role.as_str()),
            json!(z.pivots),
            json!(z.bar_touches),
            json!(z.first_index),
            json!(z.last_index),
            num(Some(z.distance_atr), 3),
            num(Some(z.score), 4),
        ]);
    }
    table
}

fn confluence_table(found: &[super::fib::Confluence]) -> Table {
    let mut table = Table::new(&["price", "low", "high", "legs", "zone", "sources"]);
    for c in found {
        let sources: Vec<String> = c.sources.iter().map(|s| s.label()).collect();
        table.rows.push(vec![
            num(Some(c.price), PRICE_DIGITS),
            num(Some(c.low), PRICE_DIGITS),
            num(Some(c.high), PRICE_DIGITS),
            json!(c.leg_count),
            json!(c.zone_hit),
            json!(sources.join(",")),
        ]);
    }
    table
}

/// A proposed count point: a time and the price the wave ends at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimedPoint {
    pub time_ms: i64,
    pub price: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ElliottCheckInput {
    pub bars: Vec<FeatureBar>,
    pub symbol: String,
    pub resolution: String,
    pub pattern: Pattern,
    pub points: Vec<TimedPoint>,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ElliottCheckError {
    #[error("No bars to check the count against. Widen the window or change the resolution.")]
    NoBars,
    #[error("{0}")]
    PointOutsideBars(Box<PointOutside>),
}

/// A count point whose time no loaded bar covers.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error(
    "Point {point} time {time} is outside the loaded bars of {symbol} {resolution} \
     ({first} to {last}); widen from/to or countBack."
)]
pub struct PointOutside {
    pub point: usize,
    pub time: String,
    pub symbol: String,
    pub resolution: String,
    pub first: String,
    pub last: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElliottMeta {
    pub symbol: String,
    pub resolution: String,
    pub bar_count: usize,
    pub atr_last: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MappedPoint {
    pub point: usize,
    pub i: usize,
    pub t: String,
    pub price: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ElliottCheckOutput {
    pub meta: ElliottMeta,
    pub mapped: Vec<MappedPoint>,
    pub result: ElliottResult,
}

/// Maps each point to the bar at or before its time and validates the count. Points are numbered
/// from 0 (the start of wave 1).
pub fn elliott_check(input: ElliottCheckInput) -> Result<ElliottCheckOutput, ElliottCheckError> {
    let (bars, _) = drop_non_finite(&input.bars);
    if bars.is_empty() {
        return Err(ElliottCheckError::NoBars);
    }
    let time = TimeFormat::for_resolution(&input.resolution);
    let mapped = map_count_points(&bars, &input, time)?;
    let atr_last = last_atr(&atr(&bars, 14));
    let mut result = validate_elliott(&bars, atr_last.unwrap_or(0.0), input.pattern, &mapped);
    round_result(&mut result);
    Ok(ElliottCheckOutput {
        meta: ElliottMeta {
            symbol: input.symbol,
            resolution: input.resolution,
            bar_count: bars.len(),
            atr_last: atr_last.and_then(|a| super::report::sig(a, PRICE_DIGITS)),
        },
        mapped: mapped
            .iter()
            .enumerate()
            .map(|(point, p)| MappedPoint {
                point,
                i: p.index,
                t: time.format(bars[p.index].time_ms),
                price: super::report::sig(p.price, PRICE_DIGITS),
            })
            .collect(),
        result,
    })
}

/// Maps each point of a count to the bar at or before its time.
pub(super) fn map_count_points(
    bars: &[FeatureBar],
    input: &ElliottCheckInput,
    time: TimeFormat,
) -> Result<Vec<CountPoint>, ElliottCheckError> {
    let (Some(first), Some(last)) = (bars.first(), bars.last()) else {
        return Err(ElliottCheckError::NoBars);
    };
    let step = bar_step_ms(bars);
    let mut mapped = Vec::with_capacity(input.points.len());
    for (point, p) in input.points.iter().enumerate() {
        let index = bar_at(bars, p.time_ms, step).ok_or_else(|| {
            ElliottCheckError::PointOutsideBars(Box::new(PointOutside {
                point,
                time: time.format(p.time_ms),
                symbol: input.symbol.clone(),
                resolution: input.resolution.clone(),
                first: time.format(first.time_ms),
                last: time.format(last.time_ms),
            }))
        })?;
        mapped.push(CountPoint {
            index,
            price: p.price,
        });
    }
    Ok(mapped)
}

fn round_result(result: &mut ElliottResult) {
    for g in &mut result.guidelines {
        g.value = g
            .value
            .and_then(|v| super::report::sig(v, INDICATOR_DIGITS));
    }
    for issue in &mut result.anchor_issues {
        issue.price = super::report::sig(issue.price, PRICE_DIGITS).unwrap_or(issue.price);
        issue.bar_price =
            super::report::sig(issue.bar_price, PRICE_DIGITS).unwrap_or(issue.bar_price);
        issue.off_atr = issue.off_atr.and_then(|v| super::report::sig(v, 3));
    }
}
