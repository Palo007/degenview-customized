//! The drawings of an Elliott run, planned: pure, no numbers left to the model.
//!
//! Input: ranked scenarios (the primary and up to three alternates, each with its count so far, its
//! projected path and its invalidation) plus the symbol, timeframe and date. Output: the folder
//! name and the drawings to add, within [`BUDGET`]. The primary count is drawn solid (with the
//! Elliott tool at its degree when the count is complete, else as a polyline); each alternate is only
//! a fainter dashed projected path with an end label; every scenario gets one short invalidation
//! line and its label, in its own colour. Labels go through [`resolve_label_overlaps`] with boxes
//! estimated from text length and the given scale. Over budget, alternate labels go first, then the
//! faintest alternates.

use serde_json::{Value, json};

use super::super::label_layout::{LabelBox, resolve_label_overlaps};

/// Drawings one run may add at most.
pub const BUDGET: usize = 14;
/// Scenarios one run plans at most: the primary and three alternates.
pub const MAX_SCENARIOS: usize = 4;
/// One colour per scenario, in order. None is blue.
pub const PALETTE: [&str; MAX_SCENARIOS] = ["#F59E0B", "#A78BFA", "#14B8A6", "#F472B6"];
/// Alpha suffix of an alternate's line, so it reads fainter than the primary.
const FAINT: &str = "80";
const CHAR_PX: f32 = 6.5;
const LABEL_PAD_PX: f32 = 8.0;
const LABEL_H_PX: f32 = 16.0;
const MAX_NUDGE_PX: f32 = 48.0;
const INVALIDATION_BARS: i64 = 10;
/// Bars between the end of a count and the start of its invalidation ray and label.
const INVALIDATION_LEAD_BARS: i64 = 3;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlanPoint {
    pub time_ms: i64,
    pub price: f64,
}

/// The Elliott drawing tool a complete count is drawn with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElliottTool {
    Impulse,
    Triangle,
    TripleCombo,
    Correction,
    DoubleCombo,
}

impl ElliottTool {
    pub fn tool_name(self) -> &'static str {
        match self {
            Self::Impulse => "elliott_impulse",
            Self::Triangle => "elliott_triangle",
            Self::TripleCombo => "elliott_triple_combo",
            Self::Correction => "elliott_correction",
            Self::DoubleCombo => "elliott_double_combo",
        }
    }

    pub fn point_count(self) -> usize {
        match self {
            Self::Impulse | Self::Triangle | Self::TripleCombo => 6,
            Self::Correction | Self::DoubleCombo => 4,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlanInvalidation {
    /// The wave the rule belongs to, as the label writes it ("B", "2").
    pub wave: String,
    pub price: f64,
    /// The time after which the scenario is unlikely.
    pub after_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlanScenario {
    pub primary: bool,
    /// 1 is the best alternate; the order among alternates.
    pub rank: u32,
    /// Index into [`PALETTE`]; a taken one is replaced by the first free one.
    pub colour_index: usize,
    /// Set only for a complete count; else the count is drawn as a polyline.
    pub tool: Option<ElliottTool>,
    /// The degree that writes the wave labels (snake_case, default intermediate).
    pub degree: String,
    /// The start and the end of each finished wave.
    pub count: Vec<PlanPoint>,
    /// The projected path after the last count point (the planner starts it there).
    pub path: Vec<PlanPoint>,
    /// Text at the end of the path, e.g. "C 61,800".
    pub end_label: String,
    pub invalidation: PlanInvalidation,
}

/// Pixels the plan's labels are estimated on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutScale {
    pub bar_ms: i64,
    pub px_per_bar: f32,
    /// Pixels per price unit (a positive number; y grows downward).
    pub px_per_unit: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlanInput {
    pub scenarios: Vec<PlanScenario>,
    pub symbol: String,
    pub timeframe: String,
    /// `YYYY-MM-DD`.
    pub date: String,
    pub scale: LayoutScale,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Count,
    Path,
    EndLabel,
    Invalidation,
    InvalidationLabel,
}

impl Role {
    fn is_label(self) -> bool {
        matches!(self, Self::EndLabel | Self::InvalidationLabel)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dash {
    Solid,
    Dashed,
    Dotted,
}

impl Dash {
    fn name(self) -> &'static str {
        match self {
            Self::Solid => "solid",
            Self::Dashed => "dashed",
            Self::Dotted => "dotted",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlannedDrawing {
    /// Position in the planned order (0 is the primary).
    pub scenario: usize,
    pub role: Role,
    pub tool: &'static str,
    pub points: Vec<PlanPoint>,
    pub text: Option<String>,
    pub color: String,
    pub text_color: Option<String>,
    pub width: f64,
    pub dash: Dash,
    pub degree: Option<String>,
}

impl PlannedDrawing {
    /// The drawing as one entry of `degenview_add_drawings`.
    pub fn to_add_arguments(&self) -> Value {
        let mut out = serde_json::Map::new();
        out.insert("tool".into(), self.tool.into());
        let points: Vec<Value> = self
            .points
            .iter()
            .map(|p| json!({ "time": p.time_ms, "price": p.price }))
            .collect();
        out.insert("points".into(), points.into());
        out.insert("color".into(), self.color.clone().into());
        if self.tool != "text" {
            out.insert("width".into(), self.width.into());
            out.insert("dash".into(), self.dash.name().into());
        }
        if let Some(text) = &self.text {
            out.insert("text".into(), text.clone().into());
        }
        if let Some(color) = &self.text_color {
            out.insert("text_color".into(), color.clone().into());
        }
        if let Some(degree) = &self.degree {
            out.insert("degree".into(), degree.clone().into());
        }
        out.into()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Dropped {
    pub scenario: usize,
    pub role: Role,
    pub reason: &'static str,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ElliottPlan {
    pub folder: String,
    pub drawings: Vec<PlannedDrawing>,
    pub dropped: Vec<Dropped>,
}

impl ElliottPlan {
    /// The `drawings` argument of one `degenview_add_drawings` call.
    pub fn add_arguments(&self) -> Value {
        self.drawings
            .iter()
            .map(PlannedDrawing::to_add_arguments)
            .collect::<Vec<_>>()
            .into()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlanError {
    #[error("Plan 1 to {MAX_SCENARIOS} scenarios.")]
    ScenarioCount,
    #[error("Exactly one scenario is the primary.")]
    NoSinglePrimary,
    #[error("Scenario {0}: a count needs at least 2 points, or {1} for its tool.")]
    CountPoints(usize, usize),
    #[error("Scenario {0}: a projected path needs 1 to 31 points after the count.")]
    PathPoints(usize),
    #[error("A price or a time is not finite or the scale is not positive.")]
    BadNumber,
}

/// The folder a run's drawings go in.
pub fn folder_name(symbol: &str, timeframe: &str, date: &str) -> String {
    format!("Elliott \u{b7} {symbol} {timeframe} \u{b7} {date}")
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// "12 Dec" (UTC) from epoch ms.
pub fn day_month(time_ms: i64) -> String {
    let z = time_ms.div_euclid(86_400_000) + 719_468;
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{day} {}", MONTHS[(month - 1) as usize])
}

/// A price as a label writes it: thousands separated, fewer decimals the larger it is.
pub fn format_price(price: f64) -> String {
    let abs = price.abs();
    let decimals = if abs >= 1_000.0 {
        0
    } else if abs >= 10.0 {
        2
    } else if abs >= 1.0 {
        4
    } else {
        6
    };
    let text = format!("{abs:.decimals$}");
    let (int, frac) = text
        .split_once('.')
        .map_or((text.as_str(), ""), |(a, b)| (a, b));
    let mut grouped = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(c);
    }
    let frac = frac.trim_end_matches('0');
    let sign = if price < 0.0 { "-" } else { "" };
    if frac.is_empty() {
        format!("{sign}{grouped}")
    } else {
        format!("{sign}{grouped}.{frac}")
    }
}

/// "B invalid < 58,200 or after 12 Dec": `<` when the price lies below the end of the count, `>`
/// above it.
pub fn invalidation_label(inv: &PlanInvalidation, last_count_price: f64) -> String {
    let side = if inv.price < last_count_price {
        '<'
    } else {
        '>'
    };
    let mut text = format!("{} invalid {side} {}", inv.wave, format_price(inv.price));
    if let Some(after) = inv.after_ms {
        text.push_str(&format!(" or after {}", day_month(after)));
    }
    text
}

struct Item {
    drawing: PlannedDrawing,
    /// Identifies a label for the overlap pass.
    priority: i32,
}

fn with_alpha(color: &str, alpha: &str) -> String {
    format!("{color}{alpha}")
}

fn validate(input: &PlanInput) -> Result<(), PlanError> {
    let n = input.scenarios.len();
    if !(1..=MAX_SCENARIOS).contains(&n) {
        return Err(PlanError::ScenarioCount);
    }
    if input.scenarios.iter().filter(|s| s.primary).count() != 1 {
        return Err(PlanError::NoSinglePrimary);
    }
    let s = input.scale;
    let bad_scale = |v: f32| !v.is_finite() || v <= 0.0;
    if s.bar_ms <= 0 || bad_scale(s.px_per_bar) || bad_scale(s.px_per_unit) {
        return Err(PlanError::BadNumber);
    }
    for (i, sc) in input.scenarios.iter().enumerate() {
        let want = sc.tool.map_or(2, ElliottTool::point_count);
        let bad_count = match sc.tool {
            Some(_) => sc.count.len() != want,
            None => sc.count.len() < 2 || sc.count.len() > 32,
        };
        if bad_count {
            return Err(PlanError::CountPoints(i, want));
        }
        if sc.path.is_empty() || sc.path.len() > 31 {
            return Err(PlanError::PathPoints(i));
        }
        let finite = sc
            .count
            .iter()
            .chain(&sc.path)
            .all(|p| p.price.is_finite() && p.price > 0.0)
            && sc.invalidation.price.is_finite();
        if !finite {
            return Err(PlanError::BadNumber);
        }
    }
    Ok(())
}

/// Plans the run. Scenarios are ordered: the primary first, then by rank.
pub fn plan_elliott(input: &PlanInput) -> Result<ElliottPlan, PlanError> {
    validate(input)?;
    let mut scenarios: Vec<&PlanScenario> = input.scenarios.iter().collect();
    scenarios.sort_by_key(|s| (!s.primary, s.rank));

    // One colour per scenario: the wanted one, or the first free one.
    let mut taken = [false; MAX_SCENARIOS];
    let mut colours = Vec::new();
    for s in &scenarios {
        let want = s.colour_index % MAX_SCENARIOS;
        let pick = if taken[want] {
            taken.iter().position(|t| !t).unwrap_or(want)
        } else {
            want
        };
        taken[pick] = true;
        colours.push(PALETTE[pick]);
    }

    let mut items: Vec<Item> = Vec::new();
    for (k, s) in scenarios.iter().enumerate() {
        let colour = colours[k];
        let line = if s.primary {
            colour.to_string()
        } else {
            with_alpha(colour, FAINT)
        };
        let last = *s.count.last().expect("validated");
        let label_priority = if s.primary { 100 } else { 50 - s.rank as i32 };
        let mut push = |role: Role,
                        tool,
                        points: Vec<PlanPoint>,
                        text: Option<String>,
                        color: String,
                        width,
                        dash,
                        degree: Option<String>,
                        priority| {
            items.push(Item {
                drawing: PlannedDrawing {
                    scenario: k,
                    role,
                    tool,
                    points,
                    text_color: text.is_some().then(|| colour.to_string()),
                    text,
                    color,
                    width,
                    dash,
                    degree,
                },
                priority,
            });
        };
        if s.primary {
            match s.tool {
                Some(tool) => push(
                    Role::Count,
                    tool.tool_name(),
                    s.count.clone(),
                    None,
                    line.clone(),
                    2.0,
                    Dash::Solid,
                    Some(s.degree.clone()),
                    0,
                ),
                None => push(
                    Role::Count,
                    "polyline",
                    s.count.clone(),
                    None,
                    line.clone(),
                    2.0,
                    Dash::Solid,
                    None,
                    0,
                ),
            }
        }
        let mut path = vec![last];
        path.extend(s.path.iter().copied());
        let end = *path.last().expect("not empty");
        push(
            Role::Path,
            "path",
            path,
            None,
            line.clone(),
            if s.primary { 2.0 } else { 1.5 },
            if s.primary {
                Dash::Dotted
            } else {
                Dash::Dashed
            },
            None,
            0,
        );
        push(
            Role::EndLabel,
            "text",
            vec![end],
            Some(s.end_label.clone()),
            colour.to_string(),
            0.0,
            Dash::Solid,
            None,
            label_priority,
        );
        let end_ms = s
            .invalidation
            .after_ms
            .unwrap_or(last.time_ms + INVALIDATION_BARS * input.scale.bar_ms)
            .max(last.time_ms + (INVALIDATION_LEAD_BARS + 1) * input.scale.bar_ms);
        // Starts a few bars after the count's end, clear of the wave label written there.
        let start = PlanPoint {
            time_ms: last.time_ms + INVALIDATION_LEAD_BARS * input.scale.bar_ms,
            price: s.invalidation.price,
        };
        push(
            Role::Invalidation,
            "trend_line",
            vec![
                start,
                PlanPoint {
                    time_ms: end_ms,
                    ..start
                },
            ],
            None,
            line.clone(),
            1.0,
            Dash::Dotted,
            None,
            0,
        );
        push(
            Role::InvalidationLabel,
            "text",
            vec![start],
            Some(invalidation_label(&s.invalidation, last.price)),
            colour.to_string(),
            0.0,
            Dash::Solid,
            None,
            label_priority - 1,
        );
    }

    let mut dropped = Vec::new();
    // Over budget: alternate labels first (the faintest alternate's first, end labels before
    // invalidation labels), then the faintest alternates whole.
    let alternates = scenarios.len() - 1;
    for role in [Role::EndLabel, Role::InvalidationLabel] {
        for k in (1..=alternates).rev() {
            if items.len() <= BUDGET {
                break;
            }
            if let Some(at) = items
                .iter()
                .position(|i| i.drawing.scenario == k && i.drawing.role == role)
            {
                items.remove(at);
                dropped.push(Dropped {
                    scenario: k,
                    role,
                    reason: "over budget",
                });
            }
        }
    }
    for k in (1..=alternates).rev() {
        if items.len() <= BUDGET {
            break;
        }
        let mut at = 0;
        while at < items.len() {
            if items[at].drawing.scenario == k {
                let gone = items.remove(at);
                dropped.push(Dropped {
                    scenario: k,
                    role: gone.drawing.role,
                    reason: "faintest alternate over budget",
                });
            } else {
                at += 1;
            }
        }
    }

    resolve_labels(&mut items, &mut dropped, input.scale);

    Ok(ElliottPlan {
        folder: folder_name(&input.symbol, &input.timeframe, &input.date),
        drawings: items.into_iter().map(|i| i.drawing).collect(),
        dropped,
    })
}

/// Nudges overlapping text labels apart (vertically, within [`MAX_NUDGE_PX`]) and drops the ones
/// no offset frees, lowest priority first.
fn resolve_labels(items: &mut Vec<Item>, dropped: &mut Vec<Dropped>, scale: LayoutScale) {
    let labels: Vec<usize> = (0..items.len())
        .filter(|&i| items[i].drawing.role.is_label())
        .collect();
    let (Some(t0), Some(p0)) = (
        labels.first().map(|&i| items[i].drawing.points[0].time_ms),
        labels.first().map(|&i| items[i].drawing.points[0].price),
    ) else {
        return;
    };
    let boxes: Vec<LabelBox> = labels
        .iter()
        .map(|&i| {
            let d = &items[i].drawing;
            let p = d.points[0];
            let chars = d.text.as_deref().map_or(0, |t| t.chars().count()) as f32;
            LabelBox {
                id: i as u32,
                x: ((p.time_ms - t0) as f64 / scale.bar_ms as f64) as f32 * scale.px_per_bar,
                y: -((p.price - p0) as f32) * scale.px_per_unit,
                w: chars * CHAR_PX + LABEL_PAD_PX,
                h: LABEL_H_PX,
                priority: items[i].priority,
            }
        })
        .collect();
    let layout = resolve_label_overlaps(&boxes, LABEL_H_PX, MAX_NUDGE_PX);
    for (before, after) in boxes
        .iter()
        .filter_map(|b| layout.kept.iter().find(|k| k.id == b.id).map(|k| (b, k)))
    {
        let moved = (after.y - before.y) as f64;
        if moved != 0.0 {
            items[before.id as usize].drawing.points[0].price -= moved / scale.px_per_unit as f64;
        }
    }
    let mut gone: Vec<usize> = layout.dropped.iter().map(|&id| id as usize).collect();
    gone.sort_unstable_by(|a, b| b.cmp(a));
    for at in gone {
        let item = items.remove(at);
        dropped.push(Dropped {
            scenario: item.drawing.scenario,
            role: item.drawing.role,
            reason: "overlaps a label",
        });
    }
}

#[cfg(test)]
#[path = "plan_tests.rs"]
mod tests;
