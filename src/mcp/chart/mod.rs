//! The chart tools (`tools`, `control`) and what they hand the app thread ([`ChartCommand`], run in
//! `host::mcp::chart`): workspaces, charts, built-in indicators, candles, drawings and chart
//! control. `data` builds their results from plain values; `drawings` checks drawing arguments.

pub mod analysis;
pub mod control;
pub mod data;
pub mod drawings;
pub mod elliott_plan;
pub mod news;
pub mod tools;

use crate::mcp::chart::control::{REMOVE_CHART, SET_CHART_TYPE, SET_TIMEFRAME};
use crate::mcp::chart::drawings::{DrawingEdit, NewDrawing};
use crate::mcp::chart::news::NewNewsNote;
use crate::mcp::confirm::{Confirm, Gate};
use crate::mcp::indicator::ReadingRequest;
use crate::mcp::indicator::tools::REMOVE_INDICATOR;
use crate::mcp::session_stats::Query;
use crate::mcp::tools::{
    ADD_CHART, ADD_DRAWINGS, ADD_INDICATOR, ADD_NEWS_NOTES, CLEAR_AI_DRAWINGS, DELETE_DRAWINGS,
    UPDATE_DRAWING,
};
use crate::model::{BuiltIn, ChartType, InstrumentId, Timeframe};

#[derive(Debug, Clone, PartialEq)]
pub enum ChartCommand {
    ListWorkspaces,
    ListCharts {
        workspace_id: u64,
    },
    AddChart {
        workspace_id: u64,
        instrument: InstrumentId,
    },
    ApplyIndicator {
        workspace_id: u64,
        chart_id: u64,
        indicator: BuiltIn,
        ema_period: Option<usize>,
    },
    /// Takes a built-in indicator off a chart.
    RemoveIndicator {
        workspace_id: u64,
        chart_id: u64,
        indicator: BuiltIn,
    },
    /// Built-in indicator readings over a chart's candles.
    GetIndicatorValues {
        workspace_id: u64,
        chart_id: u64,
        request: ReadingRequest,
    },
    /// Session statistics over a chart's candles.
    GetSessionStats {
        workspace_id: u64,
        chart_id: u64,
        query: Query,
    },
    /// The newest `limit` candles of a chart, or those before `before` (epoch ms).
    GetCandles {
        workspace_id: u64,
        chart_id: u64,
        limit: usize,
        before: Option<i64>,
    },
    /// `only_ai` keeps the drawings an AI client drew.
    ListDrawings {
        workspace_id: u64,
        chart_id: u64,
        only_ai: bool,
    },
    /// The bars of a window of a chart, with its drawings and script outputs when asked, for the
    /// numeric analysis tools.
    AnalysisData {
        workspace_id: u64,
        chart_id: u64,
        window: crate::mcp::chart::analysis::AnalysisWindow,
        include_drawings: bool,
        include_indicators: bool,
    },
    /// The market and replay position of a chart, for an analysis of another timeframe that the
    /// tool thread fetches itself.
    AnalysisTarget {
        workspace_id: u64,
        chart_id: u64,
    },
    AddDrawings {
        workspace_id: u64,
        chart_id: u64,
        drawings: Vec<NewDrawing>,
        /// The folder the whole set is filed in (made when the chart has none of that name).
        folder: Option<String>,
    },
    /// News notes, one undo step like the other drawings.
    AddNewsNotes {
        workspace_id: u64,
        chart_id: u64,
        notes: Vec<NewNewsNote>,
    },
    EditDrawing {
        workspace_id: u64,
        chart_id: u64,
        edit: Box<DrawingEdit>,
    },
    RemoveDrawings {
        workspace_id: u64,
        chart_id: u64,
        drawing_ids: Vec<u64>,
    },
    /// Removes every unlocked drawing an AI client drew, and only those.
    ClearAiDrawings {
        workspace_id: u64,
        chart_id: u64,
    },
    /// Moves the whole workspace to another timeframe.
    SetTimeframe {
        workspace_id: u64,
        timeframe: Timeframe,
    },
    SetChartType {
        workspace_id: u64,
        chart_id: u64,
        chart_type: ChartType,
    },
    RemoveChart {
        workspace_id: u64,
        chart_id: u64,
    },
}

impl Confirm for ChartCommand {
    fn gate(&self) -> Gate {
        match self {
            // Cannot be undone from here.
            Self::RemoveDrawings { .. } => Gate::Ask(DELETE_DRAWINGS),
            Self::ClearAiDrawings { .. } => Gate::Ask(CLEAR_AI_DRAWINGS),
            Self::RemoveChart { .. } => Gate::Ask(REMOVE_CHART),
            // Changes, but easy to see and to undo in the app.
            Self::AddChart { .. } => Gate::AskRemote(ADD_CHART),
            Self::ApplyIndicator { .. } => Gate::AskRemote(ADD_INDICATOR),
            Self::RemoveIndicator { .. } => Gate::AskRemote(REMOVE_INDICATOR),
            Self::AddDrawings { .. } => Gate::AskRemote(ADD_DRAWINGS),
            Self::AddNewsNotes { .. } => Gate::AskRemote(ADD_NEWS_NOTES),
            Self::EditDrawing { .. } => Gate::AskRemote(UPDATE_DRAWING),
            Self::SetTimeframe { .. } => Gate::AskRemote(SET_TIMEFRAME),
            Self::SetChartType { .. } => Gate::AskRemote(SET_CHART_TYPE),
            // Reads.
            Self::ListWorkspaces
            | Self::ListCharts { .. }
            | Self::GetIndicatorValues { .. }
            | Self::GetSessionStats { .. }
            | Self::GetCandles { .. }
            | Self::AnalysisData { .. }
            | Self::AnalysisTarget { .. }
            | Self::ListDrawings { .. } => Gate::Free,
        }
    }

    fn plain_summary(&self) -> Option<(String, String)> {
        Some(match self {
            Self::AddChart { instrument, .. } => {
                ("Add a chart".to_owned(), instrument.symbol.clone())
            }
            Self::ApplyIndicator { indicator, .. } => (
                "Add an indicator to a chart".to_owned(),
                format!("{indicator:?}"),
            ),
            Self::RemoveIndicator { indicator, .. } => (
                "Remove an indicator from a chart".to_owned(),
                format!("{indicator:?}"),
            ),
            Self::AddDrawings { drawings, .. } => (
                "Draw on a chart".to_owned(),
                if drawings.len() == 1 {
                    "1 drawing".to_owned()
                } else {
                    format!("{} drawings", drawings.len())
                },
            ),
            // The same question as any other drawing: the owner approves "Draw on a chart" once.
            Self::AddNewsNotes { notes, .. } => (
                "Draw on a chart".to_owned(),
                if notes.len() == 1 {
                    "1 news note".to_owned()
                } else {
                    format!("{} news notes", notes.len())
                },
            ),
            Self::EditDrawing { .. } => ("Change a drawing".to_owned(), String::new()),
            Self::SetTimeframe { timeframe, .. } => {
                ("Change the timeframe".to_owned(), timeframe.to_string())
            }
            Self::SetChartType { chart_type, .. } => (
                "Change the chart type".to_owned(),
                format!("{chart_type:?}"),
            ),
            _ => return None,
        })
    }
}
