use crate::clock::now_ms;
use crate::host::mcp::{McpTabs, confirmation};
use crate::mcp::bridge::{McpError, McpReply};
use crate::mcp::chart::analysis::{AnalysisData, AnalysisTarget, AnalysisWindow, window_range};
use crate::mcp::chart::control::{ChartChangeResult, TimeframeResult};
use crate::mcp::chart::drawings::{DrawingEdit, NewDrawing};
use crate::mcp::chart::{ChartCommand, data};
use crate::mcp::confirm::Summary;
use crate::mcp::indicator::{IndicatorValuesResult, ReadingMeta, ReadingRequest, indicator_values};
use crate::mcp::tools::McpIndicator;
use crate::mcp::types::{
    AddChartResult, AddChartStatus, AddIndicatorResult, CandlesResult, ChartInfo, ChartStatus,
    ChartsResult, DrawingsChangeResult, DrawingsResult, DrawingsStatus, IndicatorStatus,
    IndicatorsInfo, PaneInfo, PineInstanceInfo, WorkspaceInfo,
};
use crate::model::analysis::drawing_checks::{DrawingInput, DrawingKind};
use crate::model::analysis::{FeatureBar, FeaturesMeta, IndicatorInput, OutputSeries};
use crate::model::{ChartType, Drawing, DrawingCommand, IndicatorConfig, Tool};
use crate::workspace::{
    ChartSummary, ChartTypeError, ChartWorkspace, IndicatorError, IndicatorOutcome, RemoveOutcome,
    ScriptPlots,
};
use degenview_market_core::{DataSource, InstrumentId, Timeframe};
use eframe::egui;

/// Runs a chart command on the app thread, on the workspace it names.
pub fn run(
    command: ChartCommand,
    tabs: &impl McpTabs,
    ctx: &egui::Context,
) -> Result<McpReply, McpError> {
    use ChartCommand as C;
    match command {
        C::ListWorkspaces => {
            let mut workspaces = Vec::new();
            tabs.each_workspace(|workspace, focused| {
                workspaces.push(workspace_info(workspace, focused));
            });
            Ok(McpReply::Workspaces(workspaces))
        }
        C::ListCharts { workspace_id } => tabs.with_workspace(workspace_id, |workspace| {
            Ok(McpReply::Charts(charts_result(workspace)))
        }),
        C::AddChart {
            workspace_id,
            instrument,
        } => tabs.with_workspace(workspace_id, |workspace| {
            Ok(McpReply::ChartAdded(add_chart(workspace, &instrument, ctx)))
        }),
        C::ApplyIndicator {
            workspace_id,
            chart_id,
            indicator,
            ema_period,
        } => tabs.with_workspace(workspace_id, |workspace| {
            apply_indicator(workspace, chart_id, indicator, ema_period)
                .map(McpReply::IndicatorApplied)
        }),
        C::RemoveIndicator {
            workspace_id,
            chart_id,
            indicator,
        } => tabs.with_workspace(workspace_id, |workspace| {
            remove_indicator(workspace, chart_id, indicator).map(McpReply::IndicatorApplied)
        }),
        C::GetIndicatorValues {
            workspace_id,
            chart_id,
            request,
        } => tabs.with_workspace(workspace_id, |workspace| {
            indicator_readings(workspace, chart_id, &request)
                .map(|result| McpReply::IndicatorValues(Box::new(result)))
        }),
        C::GetSessionStats {
            workspace_id,
            chart_id,
            query,
        } => tabs.with_workspace(workspace_id, |workspace| {
            session_statistics(workspace, chart_id, &query)
                .map(|result| McpReply::SessionStats(Box::new(result)))
        }),
        C::GetCandles {
            workspace_id,
            chart_id,
            limit,
            before,
        } => tabs.with_workspace(workspace_id, |workspace| {
            chart_candles(workspace, chart_id, limit, before)
                .map(|result| McpReply::Candles(Box::new(result)))
        }),
        C::ListDrawings {
            workspace_id,
            chart_id,
            only_ai,
        } => tabs.with_workspace(workspace_id, |workspace| {
            chart_drawings(workspace, chart_id, only_ai)
                .map(|result| McpReply::Drawings(Box::new(result)))
        }),
        C::AnalysisData {
            workspace_id,
            chart_id,
            window,
            include_drawings,
            include_indicators,
        } => tabs.with_workspace(workspace_id, |workspace| {
            analysis_data(
                workspace,
                chart_id,
                &window,
                include_drawings,
                include_indicators,
            )
            .map(|data| McpReply::Analysis(Box::new(data)))
        }),
        C::AnalysisTarget {
            workspace_id,
            chart_id,
        } => tabs.with_workspace(workspace_id, |workspace| {
            let data = workspace
                .chart_data(chart_id)
                .ok_or_else(|| no_chart(workspace, chart_id))?;
            Ok(McpReply::AnalysisTarget(Box::new(AnalysisTarget {
                instrument: data.instrument.clone(),
                chart_timeframe: workspace.timeframe(),
                replay_ms: data.replay_ms,
            })))
        }),
        C::AddDrawings {
            workspace_id,
            chart_id,
            drawings,
            folder,
        } => tabs.with_workspace(workspace_id, |workspace| {
            add_drawings(workspace, chart_id, &drawings, folder.as_deref())
                .map(|result| McpReply::DrawingsChanged(Box::new(result)))
        }),
        C::AddNewsNotes {
            workspace_id,
            chart_id,
            notes,
        } => tabs.with_workspace(workspace_id, |workspace| {
            add_news_notes(workspace, chart_id, &notes)
                .map(|result| McpReply::DrawingsChanged(Box::new(result)))
        }),
        C::EditDrawing {
            workspace_id,
            chart_id,
            edit,
        } => tabs.with_workspace(workspace_id, |workspace| {
            edit_drawing(workspace, chart_id, &edit)
                .map(|result| McpReply::DrawingsChanged(Box::new(result)))
        }),
        C::RemoveDrawings {
            workspace_id,
            chart_id,
            drawing_ids,
        } => tabs.with_workspace(workspace_id, |workspace| {
            remove_drawings(workspace, chart_id, &drawing_ids)
                .map(|result| McpReply::DrawingsChanged(Box::new(result)))
        }),
        C::ClearAiDrawings {
            workspace_id,
            chart_id,
        } => tabs.with_workspace(workspace_id, |workspace| {
            clear_ai_drawings(workspace, chart_id)
                .map(|result| McpReply::DrawingsChanged(Box::new(result)))
        }),
        C::SetTimeframe {
            workspace_id,
            timeframe,
        } => tabs.with_workspace(workspace_id, |workspace| {
            Ok(McpReply::Timeframe(set_timeframe(
                workspace, timeframe, ctx,
            )))
        }),
        C::SetChartType {
            workspace_id,
            chart_id,
            chart_type,
        } => tabs.with_workspace(workspace_id, |workspace| {
            set_chart_type(workspace, chart_id, chart_type)
                .map(|result| McpReply::ChartChanged(Box::new(result)))
        }),
        C::RemoveChart {
            workspace_id,
            chart_id,
        } => tabs.with_workspace(workspace_id, |workspace| {
            remove_chart(workspace, chart_id).map(|result| McpReply::ChartChanged(Box::new(result)))
        }),
    }
}

/// What a chart command the user is asked about would do (see [`confirmation`]).
pub fn describe(command: &ChartCommand, tabs: &impl McpTabs) -> Result<Summary, McpError> {
    match command {
        ChartCommand::RemoveChart {
            workspace_id,
            chart_id,
        } => tabs.with_workspace(*workspace_id, |workspace| {
            confirmation::remove_chart(workspace, *chart_id)
        }),
        ChartCommand::RemoveDrawings {
            workspace_id,
            chart_id,
            drawing_ids,
        } => tabs.with_workspace(*workspace_id, |workspace| {
            confirmation::remove_drawings(workspace, *chart_id, drawing_ids)
        }),
        ChartCommand::ClearAiDrawings {
            workspace_id,
            chart_id,
        } => tabs.with_workspace(*workspace_id, |workspace| {
            confirmation::clear_ai_drawings(workspace, *chart_id)
        }),
        ChartCommand::AddDrawings {
            workspace_id,
            chart_id,
            drawings,
            folder,
        } => tabs.with_workspace(*workspace_id, |workspace| {
            confirmation::add_drawings(workspace, *chart_id, drawings, folder.as_deref())
        }),
        ChartCommand::EditDrawing {
            workspace_id,
            chart_id,
            edit,
        } => tabs.with_workspace(*workspace_id, |workspace| {
            confirmation::edit_drawing(workspace, *chart_id, edit)
        }),
        _ => confirmation::plainly(command),
    }
}

pub fn source_slug(source: DataSource) -> &'static str {
    match source {
        DataSource::Binance => "binance",
        DataSource::BinanceUsdm => "binanceusdm",
        DataSource::Coinbase => "coinbase",
        DataSource::Okx => "okx",
        DataSource::Kraken => "kraken",
        DataSource::Bybit => "bybit",
        DataSource::Bitget => "bitget",
        DataSource::KuCoin => "kucoin",
        DataSource::Gate => "gateio",
        DataSource::Mexc => "mexc",
        DataSource::Bitvavo => "bitvavo",
        DataSource::Bitstamp => "bitstamp",
        DataSource::Hyperliquid => "hyperliquid",
        DataSource::CoinGecko => "coingecko",
        DataSource::DexScreener => "dexscreener",
        DataSource::Alpaca => "alpaca",
        DataSource::Oanda => "oanda",
        DataSource::Tiingo => "tiingo",
        DataSource::Biquote => "biquote",
        DataSource::CryptoCap => "cryptocap",
        DataSource::Polymarket => "polymarket",
        DataSource::Kalshi => "kalshi",
        DataSource::CoinMarketCap => "coinmarketcap",
        DataSource::TradingView => "tradingview",
        DataSource::Yahoo => "yahoo",
        DataSource::Formula => "formula",
    }
}

pub fn workspace_info(workspace: &ChartWorkspace, active: bool) -> WorkspaceInfo {
    WorkspaceInfo {
        workspace_id: workspace.id().to_string(),
        title: workspace.title(),
        chart_count: workspace.chart_count(),
        active,
        timeframe: workspace.timeframe().label(),
    }
}

fn chart_info(chart: ChartSummary) -> ChartInfo {
    let (indicators, timeframe) = (chart.indicators, chart.timeframe);
    let status = if chart.error.is_some() {
        ChartStatus::Error
    } else if chart.loading {
        ChartStatus::Loading
    } else {
        ChartStatus::Ready
    };
    ChartInfo {
        chart_id: chart.id.to_string(),
        instrument: chart.instrument.key(),
        source: source_slug(chart.instrument.source).to_owned(),
        symbol: chart.instrument.symbol.clone(),
        display_symbol: chart.display_symbol,
        timeframe: chart.timeframe.label(),
        chart_type: if chart.is_line_chart {
            "line"
        } else {
            chart.chart_type.slug()
        }
        .to_owned(),
        indicators: indicators_info(indicators, timeframe),
        panes: chart
            .panes
            .into_iter()
            .map(|(id, name)| PaneInfo {
                instance_id: id.to_string(),
                name,
            })
            .collect(),
        pine_instances: chart
            .pine_instances
            .into_iter()
            .map(|(id, name)| PineInstanceInfo {
                instance_id: id.to_string(),
                script_name: name,
            })
            .collect(),
        status,
        error: chart.error,
        focused: chart.focused,
    }
}

/// What the chart draws now: applied and not hidden with its eye.
fn indicators_info(config: IndicatorConfig, timeframe: Timeframe) -> IndicatorsInfo {
    let drawn = config.drawn_on(Some(timeframe));
    IndicatorsInfo {
        volume: drawn.show_volume,
        rsi: drawn.show_rsi,
        ema: drawn.show_ema,
        ema_period: config.ema_period,
        bollinger: drawn.show_bollinger,
        trend_flips: drawn.show_trend_flips,
    }
}

/// The chart's indicators as they are now, once a change is done.
fn indicators_now(workspace: &ChartWorkspace, chart_id: u64) -> Result<IndicatorsInfo, McpError> {
    workspace
        .chart_summaries()
        .into_iter()
        .find(|chart| chart.id == chart_id)
        .map(|chart| indicators_info(chart.indicators, workspace.timeframe()))
        .ok_or_else(|| no_chart(workspace, chart_id))
}

/// Applies an indicator through the workspace's own method and describes the result. A built-in
/// goes on the price plot, RSI in a band of it.
pub fn apply_indicator(
    workspace: &mut ChartWorkspace,
    chart_id: u64,
    indicator: McpIndicator,
    ema_period: Option<usize>,
) -> Result<AddIndicatorResult, McpError> {
    let workspace_id = workspace.id();
    let applied = workspace
        .apply_indicator(chart_id, indicator.built_in(), ema_period)
        .map(|(outcome, _)| outcome);
    match applied {
        Ok(outcome) => Ok(AddIndicatorResult {
            workspace_id: workspace_id.to_string(),
            chart_id: chart_id.to_string(),
            indicator: indicator.id().to_owned(),
            status: match outcome {
                IndicatorOutcome::Added => IndicatorStatus::Added,
                IndicatorOutcome::Updated => IndicatorStatus::Updated,
                IndicatorOutcome::AlreadyApplied => IndicatorStatus::AlreadyApplied,
            },
            indicators: indicators_now(workspace, chart_id)?,
        }),
        Err(IndicatorError::NoSuchChart) => Err(McpError::NotFound(format!(
            "No chart {chart_id} in workspace {workspace_id}"
        ))),
        Err(IndicatorError::UnsupportedOnLineChart) => Err(McpError::Unsupported(format!(
            "{} is not available on line charts",
            indicator.title()
        ))),
        Err(IndicatorError::NoParameters) => Err(McpError::InvalidArgument(format!(
            "{} has no parameters",
            indicator.title()
        ))),
        Err(IndicatorError::InvalidEmaPeriod) => Err(McpError::InvalidArgument(format!(
            "EMA period must be one of {:?}",
            crate::model::EMA_PERIODS
        ))),
    }
}

pub fn charts_result(workspace: &ChartWorkspace) -> ChartsResult {
    ChartsResult {
        workspace_id: workspace.id().to_string(),
        charts: workspace
            .chart_summaries()
            .into_iter()
            .map(chart_info)
            .collect(),
    }
}

/// Adds the chart through the workspace's own path and describes the outcome.
pub fn add_chart(
    workspace: &mut ChartWorkspace,
    instrument: &InstrumentId,
    ctx: &eframe::egui::Context,
) -> AddChartResult {
    let outcome = workspace.add_chart_for(instrument, ctx);
    let chart = workspace
        .chart_summaries()
        .into_iter()
        .find(|chart| chart.id == outcome.chart_id);
    AddChartResult {
        workspace_id: workspace.id().to_string(),
        chart_id: outcome.chart_id.to_string(),
        instrument: instrument.key(),
        source: source_slug(instrument.source).to_owned(),
        timeframe: chart
            .as_ref()
            .map_or_else(|| workspace.timeframe(), |chart| chart.timeframe)
            .label(),
        symbol: chart.as_ref().map_or_else(
            || instrument.symbol.clone(),
            |chart| chart.instrument.symbol.clone(),
        ),
        display_symbol: chart.map_or_else(
            || instrument.source.display_symbol(&instrument.symbol),
            |chart| chart.display_symbol,
        ),
        status: if outcome.created {
            AddChartStatus::Created
        } else {
            AddChartStatus::AlreadyPresent
        },
    }
}

pub(super) fn no_chart(workspace: &ChartWorkspace, chart_id: u64) -> McpError {
    McpError::NotFound(format!(
        "No chart {chart_id} in workspace {}",
        workspace.id()
    ))
}

/// The newest `limit` real candles of a chart, or those before `before`.
pub fn chart_candles(
    workspace: &ChartWorkspace,
    chart_id: u64,
    limit: usize,
    before: Option<i64>,
) -> Result<CandlesResult, McpError> {
    let data = workspace
        .chart_data(chart_id)
        .ok_or_else(|| no_chart(workspace, chart_id))?;
    let meta = data::CandleMeta {
        workspace_id: workspace.id(),
        chart_id,
        older_supported: crate::service::pages_back(data.instrument.source, data.timeframe),
        instrument: data.instrument,
        timeframe: data.timeframe.label(),
        chart_type: data.chart_type,
        replay_ms: data.replay_ms,
        now_ms: now_ms(),
    };
    Ok(data::candles_result(&meta, data.candles, limit, before))
}

/// The bars of a window of a chart's own candles (cut at the replay position, never constructed
/// bars), with its drawings and its scripts' plots when asked, as plain values for the analysis.
pub fn analysis_data(
    workspace: &ChartWorkspace,
    chart_id: u64,
    window: &AnalysisWindow,
    include_drawings: bool,
    include_indicators: bool,
) -> Result<AnalysisData, McpError> {
    let data = workspace
        .chart_data(chart_id)
        .ok_or_else(|| no_chart(workspace, chart_id))?;
    let times: Vec<i64> = data.candles.iter().map(|bar| bar.open_time).collect();
    let timeframe = workspace.timeframe().label();
    let Some((start, end)) = window_range(&times, window) else {
        return Err(McpError::InvalidArgument(format!(
            "No bars for {} {timeframe} in the requested window. Widen the window or change the \
             timeframe; the chart may still be loading.",
            data.instrument.symbol
        )));
    };
    let mut notes = Vec::new();
    if let Some(replay) = data.replay_ms {
        notes.push(format!(
            "Replay is on: bars after {} are hidden, as on the chart.",
            data::iso(replay)
        ));
    }
    let drawings = if include_drawings {
        data.drawings.iter().filter_map(analysis_drawing).collect()
    } else {
        Vec::new()
    };
    let indicators = if include_indicators {
        let built = workspace.constructed_bars(chart_id).is_some();
        if built {
            notes.push(format!(
                "The chart draws {} bars built from the candles; script outputs sit on those bars, \
                 so they are not aligned with the market's own candles and are reported as errors.",
                data.chart_type.slug()
            ));
        }
        workspace
            .script_plots(chart_id)
            .unwrap_or_default()
            .into_iter()
            .map(|script| analysis_indicator(script, built, data.candles.len(), start..end))
            .collect()
    } else {
        Vec::new()
    };
    Ok(AnalysisData {
        bars: data.candles[start..end]
            .iter()
            .map(|bar| {
                FeatureBar::new(bar.open_time, bar.high, bar.low, bar.close).with_open(bar.open)
            })
            .collect(),
        indicators,
        drawings,
        meta: FeaturesMeta {
            workspace_id: workspace.id().to_string(),
            chart_id: chart_id.to_string(),
            provider: data.instrument.source.watchlist_slug().to_owned(),
            symbol: data.instrument.symbol.clone(),
            resolution: timeframe,
            has_more_before: start > 0
                || crate::service::pages_back(data.instrument.source, workspace.timeframe()),
        },
        notes,
    })
}

/// One script's plots cut to the analysed bars, or the reason they cannot be.
fn analysis_indicator(
    script: ScriptPlots,
    constructed: bool,
    loaded: usize,
    window: std::ops::Range<usize>,
) -> IndicatorInput {
    let mut input = IndicatorInput {
        name: script.name.clone(),
        own_pane: script.own_pane,
        outputs: Vec::new(),
        error: script.error,
    };
    if input.error.is_none() && constructed {
        input.error = Some("Its outputs sit on the chart's constructed bars".to_owned());
    } else if input.error.is_none() && script.bar_count != loaded {
        input.error = Some(format!(
            "Its outputs cover {} bars but the chart holds {loaded}; it may still be running",
            script.bar_count
        ));
    }
    if input.error.is_none() {
        input.outputs = script
            .plots
            .into_iter()
            .map(|(title, values)| OutputSeries {
                id: format!("{}.{title}", script.name),
                values: values.get(window.clone()).unwrap_or_default().to_vec(),
            })
            .collect();
    }
    input
}

/// A drawing as the analysis checks it: hidden ones, the ruler and unreadable rows are skipped.
pub(crate) fn analysis_drawing(drawing: &Drawing) -> Option<DrawingInput> {
    if drawing.hidden() || drawing.is_ruler() {
        return None;
    }
    let tool = drawing.tool()?;
    let anchors: Vec<(i64, f64)> = drawing
        .anchors()
        .iter()
        .map(|anchor| (anchor.time_ms, anchor.price))
        .collect();
    let kind = match tool {
        Tool::TrendLine | Tool::ExtendedLine if anchors.len() >= 2 => DrawingKind::TrendLine,
        Tool::Ray | Tool::HorizontalRay if !anchors.is_empty() => DrawingKind::Ray,
        Tool::HorizontalLine if !anchors.is_empty() => DrawingKind::HorizontalLine,
        _ => DrawingKind::Other,
    };
    Some(DrawingInput {
        id: drawing.id().to_string(),
        type_name: data::tool_name(tool),
        kind,
        label: Some(drawing.text())
            .filter(|text| !text.is_empty())
            .map(str::to_owned),
        anchors,
    })
}

pub fn chart_drawings(
    workspace: &mut ChartWorkspace,
    chart_id: u64,
    only_ai: bool,
) -> Result<DrawingsResult, McpError> {
    // Another tab may have changed a shared drawing since this one was last shown.
    workspace.follow_shared_drawings();
    let data = workspace
        .chart_data(chart_id)
        .ok_or_else(|| no_chart(workspace, chart_id))?;
    Ok(data::drawings_result_in(
        workspace.id(),
        chart_id,
        data.drawings,
        only_ai,
        &data.panes,
    ))
}

/// The result of a change: the drawings it touched as they are now.
fn drawings_changed(
    workspace: &ChartWorkspace,
    chart_id: u64,
    status: DrawingsStatus,
    ids: &[u64],
) -> Result<DrawingsChangeResult, McpError> {
    let data = workspace
        .chart_data(chart_id)
        .ok_or_else(|| no_chart(workspace, chart_id))?;
    Ok(DrawingsChangeResult {
        workspace_id: workspace.id().to_string(),
        chart_id: chart_id.to_string(),
        status,
        drawing_ids: ids.iter().map(u64::to_string).collect(),
        drawings: data
            .drawings
            .iter()
            .filter(|drawing| ids.contains(&drawing.id()))
            .filter_map(|drawing| data::drawing_info_in(drawing, &data.panes))
            .collect(),
        total_drawings: data::counted(data.drawings),
    })
}

/// Adds the drawings as one undo step. All or none: a drawing that cannot be placed refuses the
/// call before anything changes.
pub fn add_drawings(
    workspace: &mut ChartWorkspace,
    chart_id: u64,
    specs: &[NewDrawing],
    folder: Option<&str>,
) -> Result<DrawingsChangeResult, McpError> {
    // The chart has to know how far a new drawing is shared before it hands out ids.
    workspace.follow_shared_drawings();
    let data = workspace
        .chart_data(chart_id)
        .ok_or_else(|| no_chart(workspace, chart_id))?;
    let first_id = data::next_free_id(data.drawings, data.next_drawing_id);
    let below_zero = data.instrument.source.takes_values_below_zero();
    let drawings = data::plan_add_panes(
        data.drawings,
        data.candles,
        below_zero,
        first_id,
        specs,
        folder,
        &data.panes,
    )?;
    let ids: Vec<u64> = drawings.iter().map(Drawing::id).collect();
    // `plan_add` already refused a range that does not fit.
    let next_free = first_id.saturating_add(ids.len() as u64);
    let commands = drawings.into_iter().map(DrawingCommand::Add).collect();
    workspace.apply_planned_drawings(chart_id, commands, next_free);
    drawings_changed(workspace, chart_id, DrawingsStatus::Added, &ids)
}

/// Adds news notes as one undo step, all or none.
pub fn add_news_notes(
    workspace: &mut ChartWorkspace,
    chart_id: u64,
    specs: &[crate::mcp::chart::news::NewNewsNote],
) -> Result<DrawingsChangeResult, McpError> {
    let data = workspace
        .chart_data(chart_id)
        .ok_or_else(|| no_chart(workspace, chart_id))?;
    let first_id = data::next_free_id(data.drawings, data.next_drawing_id);
    let drawings =
        crate::mcp::chart::news::plan_add_news(data.drawings, data.candles, first_id, specs)?;
    let ids: Vec<u64> = drawings.iter().map(Drawing::id).collect();
    let next_free = first_id.saturating_add(ids.len() as u64);
    let commands = drawings.into_iter().map(DrawingCommand::Add).collect();
    workspace.apply_planned_drawings(chart_id, commands, next_free);
    drawings_changed(workspace, chart_id, DrawingsStatus::Added, &ids)
}

pub fn edit_drawing(
    workspace: &mut ChartWorkspace,
    chart_id: u64,
    edit: &DrawingEdit,
) -> Result<DrawingsChangeResult, McpError> {
    workspace.follow_shared_drawings();
    let data = workspace
        .chart_data(chart_id)
        .ok_or_else(|| no_chart(workspace, chart_id))?;
    let below_zero = data.instrument.source.takes_values_below_zero();
    let command = data::plan_edit(data.drawings, data.candles, below_zero, edit)?;
    let status = if command.is_some() {
        DrawingsStatus::Updated
    } else {
        DrawingsStatus::Unchanged
    };
    if let Some(command) = command {
        workspace.apply_planned_drawings(chart_id, vec![command], 0);
    }
    drawings_changed(workspace, chart_id, status, &[edit.drawing_id])
}

pub fn remove_drawings(
    workspace: &mut ChartWorkspace,
    chart_id: u64,
    ids: &[u64],
) -> Result<DrawingsChangeResult, McpError> {
    workspace.follow_shared_drawings();
    let data = workspace
        .chart_data(chart_id)
        .ok_or_else(|| no_chart(workspace, chart_id))?;
    let commands = data::plan_remove(data.drawings, ids)?;
    let removed: Vec<u64> = commands
        .iter()
        .filter_map(|command| match command {
            DrawingCommand::Remove(id) => Some(*id),
            _ => None,
        })
        .collect();
    workspace.apply_planned_drawings(chart_id, commands, 0);
    drawings_changed(workspace, chart_id, DrawingsStatus::Removed, &removed)
}

/// Removes every unlocked AI drawing as one undo step.
pub fn clear_ai_drawings(
    workspace: &mut ChartWorkspace,
    chart_id: u64,
) -> Result<DrawingsChangeResult, McpError> {
    let data = workspace
        .chart_data(chart_id)
        .ok_or_else(|| no_chart(workspace, chart_id))?;
    let commands = data::plan_clear_ai(data.drawings);
    let removed: Vec<u64> = commands
        .iter()
        .filter_map(|command| match command {
            DrawingCommand::Remove(id) => Some(*id),
            _ => None,
        })
        .collect();
    let status = if removed.is_empty() {
        DrawingsStatus::Unchanged
    } else {
        DrawingsStatus::Removed
    };
    if !removed.is_empty() {
        workspace.apply_planned_drawings(chart_id, commands, 0);
    }
    drawings_changed(workspace, chart_id, status, &removed)
}

/// Takes an indicator off a chart through the workspace's own method.
pub fn remove_indicator(
    workspace: &mut ChartWorkspace,
    chart_id: u64,
    indicator: McpIndicator,
) -> Result<AddIndicatorResult, McpError> {
    let workspace_id = workspace.id();
    let removed = workspace
        .remove_indicator(chart_id, indicator.built_in())
        .map(|(outcome, _)| outcome);
    match removed {
        Ok(outcome) => Ok(AddIndicatorResult {
            workspace_id: workspace_id.to_string(),
            chart_id: chart_id.to_string(),
            indicator: indicator.id().to_owned(),
            status: match outcome {
                RemoveOutcome::Removed => IndicatorStatus::Removed,
                RemoveOutcome::NotApplied => IndicatorStatus::NotApplied,
            },
            indicators: indicators_now(workspace, chart_id)?,
        }),
        Err(_) => Err(no_chart(workspace, chart_id)),
    }
}

/// Indicator readings over a market chart's own candles, cut at the replay position.
pub fn indicator_readings(
    workspace: &ChartWorkspace,
    chart_id: u64,
    request: &ReadingRequest,
) -> Result<IndicatorValuesResult, McpError> {
    let data = workspace
        .chart_data(chart_id)
        .ok_or_else(|| no_chart(workspace, chart_id))?;
    // A constructed chart type (Heikin Ashi, Renko, …) draws bars built from the candles, and its
    // indicators are computed over those: read the same ones.
    let constructed = workspace.constructed_bars(chart_id);
    let meta = ReadingMeta {
        workspace_id: workspace.id(),
        chart_id,
        instrument: data.instrument.key(),
        timeframe: data.timeframe.label(),
        chart_type: data.chart_type.slug().to_owned(),
        constructed: constructed.is_some(),
        replay_ms: data.replay_ms,
        market_time_ms: data
            .instrument
            .source
            .market_time_ms(&data.instrument.symbol, now_ms()),
    };
    let bars = constructed.as_deref().unwrap_or(data.candles);
    Ok(indicator_values(&meta, bars, request))
}

/// Session statistics over a market chart's own candles, cut at the replay position. Never the
/// bars of a constructed chart type: a Renko brick or a Heikin Ashi bar is not a trading day.
pub fn session_statistics(
    workspace: &ChartWorkspace,
    chart_id: u64,
    query: &crate::mcp::session_stats::Query,
) -> Result<crate::mcp::session_stats::SessionStatsResult, McpError> {
    let data = workspace
        .chart_data(chart_id)
        .ok_or_else(|| no_chart(workspace, chart_id))?;
    let meta = crate::mcp::session_stats::Meta {
        workspace_id: workspace.id(),
        chart_id,
        instrument: data.instrument.key(),
        timeframe: data.timeframe.label(),
        bar_ms: data.timeframe.nominal_ms(),
        hours: crate::model::session_stats::MarketHours::for_market(
            data.instrument.source,
            &data.instrument.symbol,
        ),
    };
    crate::mcp::session_stats::session_stats(&meta, data.candles, query)
}

/// Moves the workspace to another timeframe through the toolbar's own path.
pub fn set_timeframe(
    workspace: &mut ChartWorkspace,
    timeframe: Timeframe,
    ctx: &eframe::egui::Context,
) -> TimeframeResult {
    let previous = workspace.timeframe();
    let changed = workspace.set_timeframe_for_mcp(timeframe, ctx);
    TimeframeResult {
        workspace_id: workspace.id().to_string(),
        timeframe: workspace.timeframe().label(),
        previous_timeframe: previous.label(),
        status: if changed { "changed" } else { "unchanged" }.to_owned(),
        chart_count: workspace.chart_count(),
    }
}

fn chart_now(workspace: &ChartWorkspace, chart_id: u64) -> Option<ChartInfo> {
    let summary = workspace
        .chart_summaries()
        .into_iter()
        .find(|chart| chart.id == chart_id)?;
    Some(chart_info(summary))
}

/// Switches a market chart's type through the chart's own method.
pub fn set_chart_type(
    workspace: &mut ChartWorkspace,
    chart_id: u64,
    chart_type: ChartType,
) -> Result<ChartChangeResult, McpError> {
    let changed = match workspace.set_chart_type_for_mcp(chart_id, chart_type) {
        Ok(changed) => changed,
        Err(ChartTypeError::NoSuchChart) => return Err(no_chart(workspace, chart_id)),
        Err(ChartTypeError::Unsupported(reason)) => {
            return Err(McpError::Unsupported(format!(
                "{} is not available on this chart: {reason}",
                chart_type.label()
            )));
        }
    };
    Ok(ChartChangeResult {
        workspace_id: workspace.id().to_string(),
        chart_id: chart_id.to_string(),
        status: if changed { "changed" } else { "unchanged" }.to_owned(),
        chart: chart_now(workspace, chart_id),
        charts_in_workspace: workspace.chart_count(),
    })
}

/// Removes a market chart through the workspace's own path.
pub fn remove_chart(
    workspace: &mut ChartWorkspace,
    chart_id: u64,
) -> Result<ChartChangeResult, McpError> {
    if !workspace.remove_market_chart(chart_id) {
        return Err(no_chart(workspace, chart_id));
    }
    Ok(ChartChangeResult {
        workspace_id: workspace.id().to_string(),
        chart_id: chart_id.to_string(),
        status: "removed".to_owned(),
        chart: None,
        charts_in_workspace: workspace.chart_count(),
    })
}
