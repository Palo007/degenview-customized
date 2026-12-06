//! `degenview_chart_features` and `degenview_elliott_check`: the numeric reading of a chart
//! (pivots, structure, levels, divergences, saved drawings checked against the bars) and the rule
//! check of an Elliott count. Both read the market's own candles like `degenview_get_candles`
//! and need the candles permission; the analysis itself is pure (`model::analysis`) and runs on the
//! tool thread over plain values the app thread planned.

use crate::mcp::bridge::{McpError, McpReply, REQUEST_TIMEOUT};
use crate::mcp::chart::ChartCommand;
use crate::mcp::chart::control::parse_timeframe;
use crate::mcp::chart::drawings::{TimeArg, parse_time};
use crate::mcp::chart::elliott_plan::{PlanElliottParams, plan_result};
use crate::mcp::tools::{
    Caller, DegenViewMcp, failure, invalid, parse_chart_id, parse_workspace_id, unexpected,
};
use crate::model::analysis::drawing_checks::DrawingInput;
use crate::model::analysis::elliott::Pattern;
use crate::model::analysis::elliott::forecast::elliott_projections;
use crate::model::analysis::pivots::PivotMode;
use crate::model::analysis::{
    ElliottCheckInput, FeatureBar, FeaturesInput, FeaturesMeta, FeaturesOptions, IndicatorInput,
    TimedPoint, chart_features, elliott_check,
};
use crate::model::mcp::Permission;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::{tool, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;

pub const CHART_FEATURES: &str = "degenview_chart_features";
pub const ELLIOTT_CHECK: &str = "degenview_elliott_check";
pub const ELLIOTT_PROJECTIONS: &str = "degenview_elliott_projections";

/// Bars one analysis reads at most, and the default when no window is given.
pub const MAX_ANALYSIS_BARS: usize = 2000;
pub const DEFAULT_ANALYSIS_BARS: usize = 300;
/// Points of an Elliott count (an impulse has 6).
const MAX_COUNT_POINTS: usize = 6;

/// Which bars an analysis reads: the loaded candles up to the replay position, cut here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnalysisWindow {
    /// Epoch ms, inclusive.
    pub from: Option<i64>,
    /// Epoch ms, exclusive.
    pub to: Option<i64>,
    /// The newest this many bars when no `from` is given.
    pub count_back: usize,
}

/// What the app thread hands the tool: plain values to analyse, never a reference into the app.
#[derive(Debug, Clone, PartialEq)]
pub struct AnalysisData {
    pub bars: Vec<FeatureBar>,
    pub indicators: Vec<IndicatorInput>,
    pub drawings: Vec<DrawingInput>,
    pub meta: FeaturesMeta,
    /// Things worth telling the model (replay on, indicators unavailable, ...).
    pub notes: Vec<String>,
}

/// What the app thread tells the tool about a chart when the analysis reads another timeframe of
/// its market: nothing of the chart's series, only where to fetch and where replay cuts.
#[derive(Debug, Clone, PartialEq)]
pub struct AnalysisTarget {
    pub instrument: degenview_market_core::InstrumentId,
    /// The workspace's timeframe, named in the notes.
    pub chart_timeframe: degenview_market_core::Timeframe,
    /// The replay position, when replay hides the bars after it.
    pub replay_ms: Option<i64>,
}

/// How long a read-only candle fetch may take before the call gives up.
const FETCH_DEADLINE: std::time::Duration = std::time::Duration::from_secs(30);

/// The bars of `candles` (ascending) a window selects, cut at the replay position, as the
/// analysis input of another timeframe of the chart's market. No indicators and no drawings:
/// those belong to the chart's own bars.
pub fn fetched_data(
    target: &AnalysisTarget,
    timeframe: degenview_market_core::Timeframe,
    candles: &[degenview_market_core::Kline],
    window: &AnalysisWindow,
    ids: (u64, u64),
) -> Result<AnalysisData, McpError> {
    let label = timeframe.label();
    let symbol = target.instrument.symbol.clone();
    let kept: Vec<&degenview_market_core::Kline> = candles
        .iter()
        .filter(|bar| {
            target
                .replay_ms
                .is_none_or(|replay| bar.open_time <= replay)
        })
        .collect();
    let times: Vec<i64> = kept.iter().map(|bar| bar.open_time).collect();
    let Some((start, end)) = window_range(&times, window) else {
        return Err(McpError::InvalidArgument(format!(
            "No {label} bars of {symbol} in the requested window. Widen the window or try another timeframe."
        )));
    };
    let mut notes = vec![format!(
        "Read from the provider at {label}; the chart ({}) was not changed. Indicators and saved \
         drawings belong to the chart's own bars and are left out.",
        target.chart_timeframe.label()
    )];
    if let Some(replay) = target.replay_ms {
        notes.push(format!(
            "Replay is on: bars after {} are hidden, as on the chart.",
            crate::mcp::chart::data::iso(replay)
        ));
    }
    Ok(AnalysisData {
        bars: kept[start..end]
            .iter()
            .map(|bar| {
                FeatureBar::new(bar.open_time, bar.high, bar.low, bar.close).with_open(bar.open)
            })
            .collect(),
        indicators: Vec::new(),
        drawings: Vec::new(),
        meta: FeaturesMeta {
            workspace_id: ids.0.to_string(),
            chart_id: ids.1.to_string(),
            provider: target.instrument.source.watchlist_slug().to_owned(),
            symbol,
            resolution: label,
            has_more_before: start > 0,
        },
        notes,
    })
}

/// The index range of the loaded bars (sorted by open time) a window selects, or `None` when it
/// holds no bar. `from` is inclusive and `to` exclusive; when `from` leaves fewer than two bars the
/// newest `count_back` before `to` are used instead. At most [`MAX_ANALYSIS_BARS`] (the newest).
pub fn window_range(open_times: &[i64], window: &AnalysisWindow) -> Option<(usize, usize)> {
    let end = window.to.map_or(open_times.len(), |to| {
        open_times.partition_point(|time| *time < to)
    });
    let count_back = window.count_back.clamp(1, MAX_ANALYSIS_BARS);
    let by_count = end.saturating_sub(count_back);
    let start = match window.from {
        Some(from) => {
            let start = open_times[..end].partition_point(|time| *time < from);
            if end - start < 2 { by_count } else { start }
        }
        None => by_count,
    };
    let start = start.max(end.saturating_sub(MAX_ANALYSIS_BARS));
    (end > start).then_some((start, end))
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum PivotArg {
    /// A reversal of `multiple` times the ATR of `period` bars.
    Atr {
        /// Default 3.
        #[schemars(range(min = 0.1, max = 50.0))]
        multiple: Option<f64>,
        /// Default 14.
        #[schemars(range(min = 1, max = 100))]
        period: Option<u32>,
    },
    /// A reversal of `percent` of the extreme's price.
    Percent {
        #[schemars(range(min = 0.01, max = 100.0))]
        percent: f64,
    },
}

impl PivotArg {
    fn mode(&self) -> Result<PivotMode, CallToolResult> {
        match self {
            Self::Atr { multiple, period } => {
                let multiple = multiple.unwrap_or(3.0);
                let period = period.unwrap_or(14);
                if !(multiple.is_finite() && multiple > 0.0 && multiple <= 50.0) {
                    return Err(invalid("pivot.multiple must be above 0 and at most 50"));
                }
                if !(1..=100).contains(&period) {
                    return Err(invalid("pivot.period must be between 1 and 100"));
                }
                Ok(PivotMode::Atr {
                    multiple,
                    period: period as usize,
                })
            }
            Self::Percent { percent } => {
                if !(percent.is_finite() && *percent > 0.0 && *percent <= 100.0) {
                    return Err(invalid("pivot.percent must be above 0 and at most 100"));
                }
                Ok(PivotMode::Percent { percent: *percent })
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum IncludeKind {
    /// Support and resistance zones.
    Levels,
    /// Fibonacci confluence.
    Fib,
    /// Candlestick candidates on the newest 20 bars. Off unless asked for.
    Patterns,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ChartFeaturesParams {
    /// A `workspace_id` from `degenview_list_workspaces`.
    #[schemars(length(max = 20))]
    pub workspace_id: String,
    /// A `chart_id` from `degenview_list_charts`.
    #[schemars(length(max = 20))]
    pub chart_id: String,
    /// First bar time to read, inclusive (ISO-8601 UTC or epoch milliseconds).
    pub from: Option<TimeArg>,
    /// Bar time to stop before, exclusive (ISO-8601 UTC or epoch milliseconds). Default: the newest bar.
    pub to: Option<TimeArg>,
    /// The newest bars to read when no `from` is given, 1 to 2000. Default 300.
    #[schemars(range(min = 1, max = 2000))]
    pub count_back: Option<u32>,
    /// Check the chart's saved drawings against the data. Default true.
    pub include_drawings: Option<bool>,
    /// Read the chart's scripts' plots at the pivots. Default true.
    pub include_indicators: Option<bool>,
    /// The swing size. Default {"mode":"atr","multiple":3,"period":14}.
    pub pivot: Option<PivotArg>,
    /// Bars around a pivot searched for an indicator's extreme, 0 to 10. Default 2.
    #[schemars(range(min = 0, max = 10))]
    pub align_window: Option<u32>,
    /// Pivots listed, 5 to 100. Default 40.
    #[schemars(range(min = 5, max = 100))]
    pub max_pivots: Option<u32>,
    /// Which extras to compute: `levels`, `fib` and `patterns`. Default `levels` and `fib`.
    #[schemars(length(max = 3))]
    pub include: Option<Vec<IncludeKind>>,
    /// Read this timeframe of the chart's market instead of the chart's own bars (a count and a
    /// unit: 15m, 4h, 1D, 1W, 1M), fetched read-only: the chart keeps its timeframe and bars.
    /// Indicators and drawings are then left out. Default: the chart's own bars.
    #[schemars(length(max = 8))]
    pub timeframe: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PatternArg {
    Impulse,
    Diagonal,
    Zigzag,
    Flat,
}

impl PatternArg {
    fn pattern(self) -> Pattern {
        match self {
            Self::Impulse => Pattern::Impulse,
            Self::Diagonal => Pattern::Diagonal,
            Self::Zigzag => Pattern::Zigzag,
            Self::Flat => Pattern::Flat,
        }
    }
}

/// One end of a wave of a proposed count.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CountPointArg {
    /// ISO-8601 UTC or epoch milliseconds; mapped to the bar at or before it.
    pub time: TimeArg,
    /// The price the wave ends at.
    pub price: f64,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ElliottCheckParams {
    /// A `workspace_id` from `degenview_list_workspaces`.
    #[schemars(length(max = 20))]
    pub workspace_id: String,
    /// A `chart_id` from `degenview_list_charts`.
    #[schemars(length(max = 20))]
    pub chart_id: String,
    /// `impulse` and `diagonal` need 6 points, `zigzag` and `flat` 4.
    pub pattern: PatternArg,
    /// The start of wave 1 (or A), then the end of each wave. At most 6.
    #[schemars(length(min = 1, max = 6))]
    pub points: Vec<CountPointArg>,
    /// First bar time to read, inclusive. Default: the newest `count_back` bars.
    pub from: Option<TimeArg>,
    /// Bar time to stop before, exclusive. Default: the newest bar.
    pub to: Option<TimeArg>,
    /// The newest bars to read when no `from` is given, 1 to 2000. Default 300.
    #[schemars(range(min = 1, max = 2000))]
    pub count_back: Option<u32>,
}

/// The bar window the arguments name, or the tool error that says what is wrong.
fn window(
    from: Option<&TimeArg>,
    to: Option<&TimeArg>,
    count_back: Option<u32>,
) -> Result<AnalysisWindow, CallToolResult> {
    let count_back = count_back.map_or(DEFAULT_ANALYSIS_BARS, |count| count as usize);
    if !(1..=MAX_ANALYSIS_BARS).contains(&count_back) {
        return Err(invalid(format!(
            "count_back must be between 1 and {MAX_ANALYSIS_BARS}"
        )));
    }
    let parse = |arg: Option<&TimeArg>| {
        arg.map(parse_time)
            .transpose()
            .map_err(|error| failure(&error))
    };
    let (from, to) = (parse(from)?, parse(to)?);
    if let (Some(from), Some(to)) = (from, to)
        && from >= to
    {
        return Err(invalid("from must be before to"));
    }
    Ok(AnalysisWindow {
        from,
        to,
        count_back,
    })
}

fn within(
    name: &str,
    value: Option<u32>,
    range: std::ops::RangeInclusive<u32>,
    default: u32,
) -> Result<usize, CallToolResult> {
    let value = value.unwrap_or(default);
    if !range.contains(&value) {
        return Err(invalid(format!(
            "{name} must be between {} and {}",
            range.start(),
            range.end()
        )));
    }
    Ok(value as usize)
}

/// The options the arguments name.
fn features_options(params: &ChartFeaturesParams) -> Result<FeaturesOptions, CallToolResult> {
    let defaults = FeaturesOptions::default();
    let pivot = params
        .pivot
        .as_ref()
        .map_or(Ok(defaults.pivot), PivotArg::mode)?;
    if params.include.as_ref().is_some_and(|kinds| kinds.len() > 3) {
        return Err(invalid(
            "include holds at most 3 entries: levels, fib and patterns",
        ));
    }
    let wants = |kind: IncludeKind, default: bool| {
        params
            .include
            .as_ref()
            .map_or(default, |kinds| kinds.contains(&kind))
    };
    Ok(FeaturesOptions {
        pivot,
        align_window: within("align_window", params.align_window, 0..=10, 2)?,
        max_pivots: within("max_pivots", params.max_pivots, 5..=100, 40)?,
        include_levels: wants(IncludeKind::Levels, true),
        include_fib: wants(IncludeKind::Fib, true),
        include_patterns: wants(IncludeKind::Patterns, false),
    })
}

/// A reply's JSON, as the text content of a result.
fn text_result(mut value: Value, notes: &[String]) -> CallToolResult {
    if !notes.is_empty()
        && let Some(object) = value.as_object_mut()
    {
        object.insert(
            "notes".to_owned(),
            notes.iter().cloned().map(Value::from).collect(),
        );
    }
    CallToolResult::success(vec![ContentBlock::text(value.to_string())])
}

impl DegenViewMcp {
    /// Another timeframe of the chart's market: the app thread names the market (it never fetches),
    /// the provider answers through the chart's own work lane, and the chart is left alone.
    async fn fetched_analysis_data(
        &self,
        client: &crate::mcp::state::ClientIdentity,
        workspace_id: u64,
        chart_id: u64,
        window: AnalysisWindow,
        timeframe: degenview_market_core::Timeframe,
    ) -> Result<AnalysisData, CallToolResult> {
        let reply = self
            .bridge
            .call(
                client,
                Permission::ChartsCandlesRead,
                ChartCommand::AnalysisTarget {
                    workspace_id,
                    chart_id,
                },
                REQUEST_TIMEOUT,
            )
            .await;
        let target = match reply {
            Ok(McpReply::AnalysisTarget(target)) => *target,
            Ok(_) => return Err(unexpected()),
            Err(error) => return Err(failure(&error)),
        };
        let limit = if window.from.is_some() || window.to.is_some() {
            MAX_ANALYSIS_BARS
        } else {
            window.count_back
        };
        let Some(permit) = self.shared.try_candle_job() else {
            return Err(failure(&McpError::ResourceLimit(
                "Too many candle requests are running; try again shortly".into(),
            )));
        };
        let fetch = self.shared.candle_fetch();
        let (sender, receiver) = tokio::sync::oneshot::channel();
        {
            let source = target.instrument.source;
            let symbol = target.instrument.symbol.clone();
            crate::service::work_queue::submit_for(source, move || {
                let _permit = permit;
                let _ = sender.send(fetch(source, &symbol, timeframe, limit as u32));
            });
        }
        let candles = match tokio::time::timeout(FETCH_DEADLINE, receiver).await {
            Ok(Ok(Ok(candles))) => candles,
            Ok(Ok(Err(error))) => {
                return Err(failure(&McpError::AppUnavailable(
                    crate::service::provider_message::message(&error)
                        .chars()
                        .take(300)
                        .collect::<String>(),
                )));
            }
            Ok(Err(_)) => {
                return Err(failure(&McpError::AppUnavailable(
                    "The request was interrupted".into(),
                )));
            }
            Err(_) => return Err(failure(&McpError::Timeout)),
        };
        fetched_data(
            &target,
            timeframe,
            &candles,
            &window,
            (workspace_id, chart_id),
        )
        .map_err(|error| failure(&error))
    }

    /// Asks the app thread for the bars (and, when the caller may read them, the drawings and
    /// script outputs) of a window.
    async fn analysis_data(
        &self,
        client: &crate::mcp::state::ClientIdentity,
        workspace_id: u64,
        chart_id: u64,
        window: AnalysisWindow,
        drawings: bool,
        indicators: bool,
    ) -> Result<AnalysisData, CallToolResult> {
        // Never plan data behind a grant the caller lacks; checked again once the answer is back.
        let drawings = drawings && self.shared.allows(&client.id, Permission::DrawingsRead);
        let indicators = indicators && self.shared.allows(&client.id, Permission::ChartsRead);
        let reply = self
            .bridge
            .call(
                client,
                Permission::ChartsCandlesRead,
                ChartCommand::AnalysisData {
                    workspace_id,
                    chart_id,
                    window,
                    include_drawings: drawings,
                    include_indicators: indicators,
                },
                REQUEST_TIMEOUT,
            )
            .await;
        let mut data = match reply {
            Ok(McpReply::Analysis(data)) => *data,
            Ok(_) => return Err(unexpected()),
            Err(error) => return Err(failure(&error)),
        };
        if !self.shared.allows(&client.id, Permission::DrawingsRead) {
            data.drawings.clear();
        }
        if !self.shared.allows(&client.id, Permission::ChartsRead) {
            data.indicators.clear();
        }
        Ok(data)
    }
}

#[tool_router(router = chart_analysis_router, vis = "pub(in crate::mcp)")]
impl DegenViewMcp {
    #[tool(
        name = "degenview_chart_features",
        description = "Evaluate a chart numerically, the preferred way to read it: code reads the bars and you read a compact JSON result with no raw bars. It reads the market's own candles of a chart (never Renko or Heikin Ashi bricks), cut at the replay position, from what the chart has loaded: the newest count_back bars (1-2000, default 300), or the bars from (inclusive) to to (exclusive), as ISO-8601 UTC or epoch ms. Returns: meta (provider, symbol, resolution, barCount, first/last bar time, hasMoreBefore, priceStep, atrLast, and detector: the rules version and the effective parameters (pivot, alignWindow, maxPivots, structureToleranceAtr) that made this output); a table of the last max_pivots (5-100, default 40) confirmed zigzag pivots with bar index i (0-based in the returned window), time, kind H/L, price, structure label (HH/LH/EH/HL/LL/EL), the bar where it was confirmed and the value of every indicator output at the pivot (align_window 0-10 bars, default 2, picks the output's extreme near the pivot); the provisional unconfirmed extreme; market structure (trend, invalidation price, last labels); regular and hidden divergences of every own-pane indicator output (oscillators) between consecutive pivots, plus a per-pair summary so absence is informative (overlay outputs such as moving averages appear in the pivot table but are skipped for divergence); per indicator its pane, last values or error (one failing script does not fail the call); and checks of the chart's saved drawings against the data (anchor bar, nearest pivot, whether the anchor sits on the bar's extreme; for trend lines and rays touches and closes beyond the line, for horizontal lines touches and closes above/below; other types report anchors only). Indicators are the Pine scripts applied to the chart, as \"<script>.<plot>\"; they need the charts.read permission, and drawings (of the market the chart shows: each market keeps its own set) need drawings.read, else they are left out. pivot sets the swing size: {mode:\"atr\", multiple (default 3), period (default 14)} or {mode:\"percent\", percent}. Prices are rounded to 6 significant digits (priceStep is null: no price step is known) and indicator values to 4. Times are UTC ISO strings (date only for 1D, 1W, 1M). include_drawings: false skips drawings; include_indicators: false skips indicators. include (an array of \"levels\", \"fib\" and \"patterns\", default levels and fib) turns on the support/resistance zones (levels: clustered confirmed pivot prices as a table of low, high, mid, support/resistance role against the last close, pivot count, bar touches after the first pivot, first/last pivot bar, distance from the last close in ATR and score; at most 8) and the Fibonacci confluence (fib: places where retracement/extension levels 0.236-0.786 and 1.272/1.618 of the last 3 legs meet each other or a zone, as price, low, high, number of distinct legs, zone hit and sources \"ratio@legEndBar\" or \"zone\"; at most 8) and, only when asked for, patterns: candlestick candidates on the newest 20 bars (bullish/bearish engulfing, hammer, shooting star, doji, morning/evening star, inside/outside bar) as a table of bar index i, time, name, side bullish/bearish/neutral and note \"candidate\"; at most 20 rows, fixed documented thresholds, a shape that is present and not a signal that price will turn. Pivots are confirmed only some bars after the extreme, so the newest leg is provisional. These are descriptions of the past, not forecasts. timeframe (e.g. 1W, 1D, 4h) reads that timeframe of the chart's market from its provider instead, read-only: the chart keeps its timeframe and bars, and the result has no indicators or drawings (for a top-down look read a higher and a lower timeframe in turn). Pair it with degenview_get_chart_snapshot for a visual check of what the numbers say.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn chart_features(
        &self,
        Caller(client): Caller,
        Parameters(params): Parameters<ChartFeaturesParams>,
    ) -> Result<CallToolResult, CallToolResult> {
        let workspace_id = parse_workspace_id(&params.workspace_id)?;
        let chart_id = parse_chart_id(&params.chart_id)?;
        let window = window(params.from.as_ref(), params.to.as_ref(), params.count_back)?;
        let options = features_options(&params)?;
        let data = match params.timeframe.as_deref() {
            Some(text) => {
                let timeframe = parse_timeframe(text)?;
                self.fetched_analysis_data(&client, workspace_id, chart_id, window, timeframe)
                    .await?
            }
            None => {
                self.analysis_data(
                    &client,
                    workspace_id,
                    chart_id,
                    window,
                    params.include_drawings.unwrap_or(true),
                    params.include_indicators.unwrap_or(true),
                )
                .await?
            }
        };
        let meta = data.meta;
        let output = chart_features(FeaturesInput {
            bars: data.bars,
            indicators: data.indicators,
            drawings: data.drawings,
            options,
            meta,
        });
        let value = serde_json::to_value(&output).map_err(|_| {
            failure(&McpError::AppUnavailable(
                "The analysis could not be written".into(),
            ))
        })?;
        Ok(text_result(value, &data.notes))
    }

    #[tool(
        name = "degenview_elliott_check",
        description = "Validate an Elliott wave count that YOU propose against the published rules. It does not find counts: take candidate pivots from degenview_chart_features first, then pass pattern (impulse, diagonal, zigzag or flat) and points [{time, price}] with time as ISO-8601 UTC or epoch ms. Impulse and diagonal need 6 points (start of wave 1, then the ends of waves 1-5); zigzag and flat need 4 (start of A, then the ends of A, B, C). Each time is mapped to the bar at or before it. The bars are read like degenview_chart_features reads them (the market's own candles of the chart, the newest count_back 1-2000 default 300, or from inclusive to to exclusive). The result holds mapped (point, bar index i, time, price), and result: {valid, verdict, hardRules: [{rule, pass, detail}], guidelines: [{name, value, target, pass}], guidelineScore 0-1, anchorIssues (points more than 0.25 ATR from their bar's high or low)}. Hard rules decide validity (point order, alternation, each point the extreme of its segment, wave 2 not beyond the start of wave 1, wave 3 passing wave 1's end and not the shortest, wave 4 outside wave 1 except in a diagonal, zigzag and flat rules); guidelines are Fibonacci-style ratios and alternation. A point whose time lies outside the bars is refused with INVALID_ARGUMENT naming the bars read: widen from/to or count_back. Results are rule checks on a count candidate, not forecasts: present only valid candidates, with their guideline score, and say that.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn elliott_check(
        &self,
        Caller(client): Caller,
        Parameters(params): Parameters<ElliottCheckParams>,
    ) -> Result<CallToolResult, CallToolResult> {
        let workspace_id = parse_workspace_id(&params.workspace_id)?;
        let chart_id = parse_chart_id(&params.chart_id)?;
        let window = window(params.from.as_ref(), params.to.as_ref(), params.count_back)?;
        if params.points.is_empty() || params.points.len() > MAX_COUNT_POINTS {
            return Err(invalid(format!(
                "points holds 1 to {MAX_COUNT_POINTS} entries"
            )));
        }
        let mut points = Vec::with_capacity(params.points.len());
        for (index, point) in params.points.iter().enumerate() {
            if !point.price.is_finite() {
                return Err(invalid(format!("Point {index} needs a finite price")));
            }
            points.push(TimedPoint {
                time_ms: parse_time(&point.time).map_err(|error| failure(&error))?,
                price: point.price,
            });
        }
        let data = self
            .analysis_data(&client, workspace_id, chart_id, window, false, false)
            .await?;
        let output = elliott_check(ElliottCheckInput {
            bars: data.bars,
            symbol: data.meta.symbol,
            resolution: data.meta.resolution,
            pattern: params.pattern.pattern(),
            points,
        })
        .map_err(|error| invalid(error.to_string()))?;
        let value = serde_json::to_value(&output).map_err(|_| {
            failure(&McpError::AppUnavailable(
                "The check could not be written".into(),
            ))
        })?;
        Ok(text_result(value, &data.notes))
    }

    #[tool(
        name = "degenview_elliott_projections",
        description = "What an Elliott count that is still IN PROGRESS implies, computed by code (never compute these numbers yourself). Same arguments as degenview_elliott_check, but pass only the points so far: the start of wave 1 (or A) and the end of each finished wave, 2 to 5 points for an impulse or diagonal, 2 or 3 for a zigzag or flat; a complete count is refused. The prefix is first checked against the hard rules its finished waves already decide (alternation, wave 2 within wave 1, wave 3 past wave 1, wave 4 outside wave 1 except in a diagonal, B within A) and its guidelines scored. ONLY if valid does the result hold projection: {direction, currentWave, targets [{label, low, high}] (Fibonacci zones for the wave in progress), timeMarks [{label, ratio, i, t}] (Fibonacci time windows), priceInvalidation {price, rule} (the price that kills the count), timeInvalidation {i, t, rule} (the date after which it is unlikely)}. An invalid prefix returns valid false, the failed hardRules and no projection: drop that count. Levels a valid count implies, not forecasts; say so.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn elliott_projections(
        &self,
        Caller(client): Caller,
        Parameters(params): Parameters<ElliottCheckParams>,
    ) -> Result<CallToolResult, CallToolResult> {
        let workspace_id = parse_workspace_id(&params.workspace_id)?;
        let chart_id = parse_chart_id(&params.chart_id)?;
        let window = window(params.from.as_ref(), params.to.as_ref(), params.count_back)?;
        if params.points.is_empty() || params.points.len() > MAX_COUNT_POINTS {
            return Err(invalid(format!(
                "points holds 1 to {MAX_COUNT_POINTS} entries"
            )));
        }
        let mut points = Vec::with_capacity(params.points.len());
        for (index, point) in params.points.iter().enumerate() {
            if !point.price.is_finite() {
                return Err(invalid(format!("Point {index} needs a finite price")));
            }
            points.push(TimedPoint {
                time_ms: parse_time(&point.time).map_err(|error| failure(&error))?,
                price: point.price,
            });
        }
        let data = self
            .analysis_data(&client, workspace_id, chart_id, window, false, false)
            .await?;
        let output = elliott_projections(ElliottCheckInput {
            bars: data.bars,
            symbol: data.meta.symbol,
            resolution: data.meta.resolution,
            pattern: params.pattern.pattern(),
            points,
        })
        .map_err(|error| invalid(error.to_string()))?;
        let value = serde_json::to_value(&output).map_err(|_| {
            failure(&McpError::AppUnavailable(
                "The projection could not be written".into(),
            ))
        })?;
        Ok(text_result(value, &data.notes))
    }

    #[tool(
        name = "degenview_plan_elliott_drawings",
        description = "Plans the drawings of an Elliott run so you compute no number or colour. Read-only: it draws nothing. Give 1 to 4 scenarios (the primary and up to 3 alternates; exactly one primary, default the first) each with: count (the start and the end of each finished wave), path (the projected path after the count, with times and prices copied from degenview_elliott_projections targets and time marks), end_label, invalidation {wave, price, after} (from priceInvalidation and timeInvalidation) and, only for a COMPLETE count, tool (elliott_impulse, elliott_correction, ...; else the count is drawn as a polyline). Also symbol, timeframe, date (YYYY-MM-DD) and bar_seconds. Returns {folder: \"Elliott · SYMBOL TF · date\", drawings: [...], dropped, budget}: at most 14 drawings, the primary count solid, each alternate a fainter dashed projected path with an end label, one short invalidation line per scenario labelled like \"B invalid < 58,200 or after 12 Dec\", one colour per scenario, label overlaps resolved. Over the budget the alternates' labels go first, then the faintest alternates, and `dropped` says what. Send `drawings` unchanged in ONE degenview_add_drawings call so the user approves the set once.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn plan_elliott_drawings(
        &self,
        Parameters(params): Parameters<PlanElliottParams>,
    ) -> Result<CallToolResult, CallToolResult> {
        Ok(text_result(plan_result(&params)?, &[]))
    }
}
