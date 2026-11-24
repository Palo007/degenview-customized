//! `degenview_plan_elliott_drawings`: the arguments of an Elliott run's drawings, planned by code
//! (`model::analysis::elliott::plan`). Read-only: nothing is drawn; the model sends the returned
//! `drawings` in one `degenview_add_drawings` call, so it never computes a number.

use crate::mcp::chart::drawings::{TimeArg, parse_time};
use crate::mcp::tools::{failure, invalid};
use crate::model::analysis::elliott::plan::{
    BUDGET, ElliottPlan, ElliottTool, LayoutScale, PlanInput, PlanInvalidation, PlanPoint,
    PlanScenario, plan_elliott,
};
use rmcp::model::CallToolResult;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

pub const PLAN_ELLIOTT_DRAWINGS: &str = "degenview_plan_elliott_drawings";

const DEFAULT_PX_PER_BAR: f32 = 8.0;
/// The price span is laid out over this many pixels when estimating label boxes.
const NOMINAL_HEIGHT_PX: f64 = 400.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[allow(clippy::enum_variant_names)] // the names are the drawing tools'
pub enum ElliottToolArg {
    ElliottImpulse,
    ElliottTriangle,
    ElliottTripleCombo,
    ElliottCorrection,
    ElliottDoubleCombo,
}

impl ElliottToolArg {
    fn tool(self) -> ElliottTool {
        match self {
            Self::ElliottImpulse => ElliottTool::Impulse,
            Self::ElliottTriangle => ElliottTool::Triangle,
            Self::ElliottTripleCombo => ElliottTool::TripleCombo,
            Self::ElliottCorrection => ElliottTool::Correction,
            Self::ElliottDoubleCombo => ElliottTool::DoubleCombo,
        }
    }
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanPointArg {
    /// ISO-8601 UTC or epoch milliseconds. May lie in the future for a projected path.
    pub time: TimeArg,
    pub price: f64,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanInvalidationArg {
    /// The wave the rule belongs to, as the label writes it ("B", "2").
    #[schemars(length(max = 8))]
    pub wave: String,
    /// The price that kills the scenario (from degenview_elliott_projections).
    pub price: f64,
    /// The time after which the scenario is unlikely (from degenview_elliott_projections).
    pub after: Option<TimeArg>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanScenarioArg {
    /// True for the primary scenario; exactly one. Default: the first scenario.
    pub primary: Option<bool>,
    /// Order among the alternates, 1 first. Default: the position in the list.
    pub rank: Option<u32>,
    /// The Elliott tool of a COMPLETE count (its point count is checked); leave out for a count in
    /// progress, which is drawn as a polyline.
    pub tool: Option<ElliottToolArg>,
    /// Wave-label degree (snake_case), default intermediate.
    #[schemars(length(max = 20))]
    pub degree: Option<String>,
    /// The start and the end of each finished wave.
    #[schemars(length(min = 2, max = 32))]
    pub count: Vec<PlanPointArg>,
    /// The projected path after the count: 1 to 31 points, e.g. the target of the wave in progress.
    #[schemars(length(min = 1, max = 31))]
    pub path: Vec<PlanPointArg>,
    /// Text at the end of the path, e.g. "C 61,800".
    #[schemars(length(max = 40))]
    pub end_label: String,
    pub invalidation: PlanInvalidationArg,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanElliottParams {
    /// The primary and 1 to 3 alternates.
    #[schemars(length(min = 1, max = 4))]
    pub scenarios: Vec<PlanScenarioArg>,
    /// For the folder name, e.g. BTCUSDT.
    #[schemars(length(max = 40))]
    pub symbol: String,
    /// For the folder name, e.g. 1D.
    #[schemars(length(max = 12))]
    pub timeframe: String,
    /// For the folder name, `YYYY-MM-DD`.
    #[schemars(length(max = 10))]
    pub date: String,
    /// Seconds in one bar of the chart's timeframe (3600 for 1h, 86400 for 1D).
    #[schemars(range(min = 1))]
    pub bar_seconds: u32,
    /// Pixels per bar on screen, to estimate where labels collide. Default 8.
    pub px_per_bar: Option<f32>,
}

fn point(arg: &PlanPointArg) -> Result<PlanPoint, CallToolResult> {
    Ok(PlanPoint {
        time_ms: parse_time(&arg.time).map_err(|error| failure(&error))?,
        price: arg.price,
    })
}

fn points(args: &[PlanPointArg]) -> Result<Vec<PlanPoint>, CallToolResult> {
    args.iter().map(point).collect()
}

/// The planner's input from the arguments.
pub fn plan_input(params: &PlanElliottParams) -> Result<PlanInput, CallToolResult> {
    let any_primary = params.scenarios.iter().any(|s| s.primary == Some(true));
    let mut scenarios = Vec::new();
    for (i, s) in params.scenarios.iter().enumerate() {
        let after_ms = s
            .invalidation
            .after
            .as_ref()
            .map(|t| parse_time(t).map_err(|error| failure(&error)))
            .transpose()?;
        scenarios.push(PlanScenario {
            primary: s.primary.unwrap_or(!any_primary && i == 0),
            rank: s.rank.unwrap_or(i as u32),
            colour_index: i,
            tool: s.tool.map(ElliottToolArg::tool),
            degree: s
                .degree
                .clone()
                .unwrap_or_else(|| "intermediate".to_owned()),
            count: points(&s.count)?,
            path: points(&s.path)?,
            end_label: s.end_label.clone(),
            invalidation: PlanInvalidation {
                wave: s.invalidation.wave.clone(),
                price: s.invalidation.price,
                after_ms,
            },
        });
    }
    let (mut low, mut high) = (f64::MAX, f64::MIN);
    for p in scenarios.iter().flat_map(|s| s.count.iter().chain(&s.path)) {
        low = low.min(p.price);
        high = high.max(p.price);
    }
    let span = if high > low {
        high - low
    } else {
        high.abs().max(1.0)
    };
    Ok(PlanInput {
        scenarios,
        symbol: params.symbol.clone(),
        timeframe: params.timeframe.clone(),
        date: params.date.clone(),
        scale: LayoutScale {
            bar_ms: i64::from(params.bar_seconds) * 1000,
            px_per_bar: params.px_per_bar.unwrap_or(DEFAULT_PX_PER_BAR),
            px_per_unit: (NOMINAL_HEIGHT_PX / span) as f32,
        },
    })
}

/// Plans the run and writes it for the model.
pub fn plan_result(params: &PlanElliottParams) -> Result<Value, CallToolResult> {
    let input = plan_input(params)?;
    let plan: ElliottPlan = plan_elliott(&input).map_err(|error| invalid(error.to_string()))?;
    let dropped: Vec<Value> = plan
        .dropped
        .iter()
        .map(|d| json!({ "scenario": d.scenario, "role": format!("{:?}", d.role), "reason": d.reason }))
        .collect();
    Ok(json!({
        "folder": plan.folder,
        "budget": BUDGET,
        "count": plan.drawings.len(),
        "drawings": plan.add_arguments(),
        "add_drawings_arguments": { "folder": plan.folder, "drawings": plan.add_arguments() },
        "dropped": dropped,
        "next": "Send `folder` and `drawings` unchanged as the arguments of one degenview_add_drawings call (plus workspace_id and chart_id): one approval, one undo step, one folder. Nothing has been drawn yet.",
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arg(time: i64, price: f64) -> PlanPointArg {
        PlanPointArg {
            time: TimeArg::Millis(time),
            price,
        }
    }

    fn scenario(primary: Option<bool>) -> PlanScenarioArg {
        PlanScenarioArg {
            primary,
            rank: None,
            tool: None,
            degree: None,
            count: vec![arg(1_764_000_000_000, 100.0), arg(1_764_086_400_000, 110.0)],
            path: vec![arg(1_764_172_800_000, 105.0)],
            end_label: "2 105".into(),
            invalidation: PlanInvalidationArg {
                wave: "2".into(),
                price: 95.0,
                after: None,
            },
        }
    }

    fn params(scenarios: Vec<PlanScenarioArg>) -> PlanElliottParams {
        PlanElliottParams {
            scenarios,
            symbol: "BTCUSDT".into(),
            timeframe: "1D".into(),
            date: "2026-11-24".into(),
            bar_seconds: 86_400,
            px_per_bar: None,
        }
    }

    #[test]
    fn the_first_scenario_is_the_primary_by_default() {
        let result = plan_result(&params(vec![scenario(None), scenario(None)])).unwrap();
        assert_eq!(
            result["folder"],
            "Elliott \u{b7} BTCUSDT 1D \u{b7} 2026-11-24"
        );
        assert_eq!(result["drawings"][0]["tool"], "polyline");
        assert_eq!(result["drawings"][0]["dash"], "solid");
    }

    #[test]
    fn the_result_carries_the_folder_for_one_add_call() {
        let result = plan_result(&params(vec![scenario(None)])).unwrap();
        assert_eq!(result["add_drawings_arguments"]["folder"], result["folder"]);
        assert_eq!(
            result["add_drawings_arguments"]["drawings"],
            result["drawings"]
        );
    }

    #[test]
    fn two_primaries_are_refused() {
        let both = params(vec![scenario(Some(true)), scenario(Some(true))]);
        assert!(plan_result(&both).is_err());
    }

    #[test]
    fn an_elliott_tool_with_a_short_count_is_refused() {
        let mut s = scenario(None);
        s.tool = Some(ElliottToolArg::ElliottImpulse);
        assert!(plan_result(&params(vec![s])).is_err());
    }
}
