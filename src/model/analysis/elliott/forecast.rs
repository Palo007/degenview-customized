//! `degenview_elliott_projections`: a count that is still in progress, checked and then projected.
//!
//! [`super::validate_elliott`] needs a finished count, and [`project_elliott`] needs an
//! unfinished one, so the prefix of a count (the start and the end of each finished wave) is checked
//! here against the hard rules and guidelines that its waves already decide. Only a valid prefix is
//! projected. Rule checks and levels a count implies, not forecasts.

use serde::Serialize;

use super::super::drawing_checks::bar_step_ms;
use super::super::features::{
    ElliottCheckError, ElliottCheckInput, ElliottMeta, MappedPoint, map_count_points,
};
use super::super::report::{TimeFormat, sig};
use super::super::{
    atr::{atr, last_atr},
    drop_non_finite,
};
use super::projections::{Projection, TimedPoint as ProjPoint, project_elliott};
use super::{Guideline, HardRule, Pattern};

const DIGITS: usize = 6;

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ProjectionError {
    #[error(transparent)]
    Check(#[from] ElliottCheckError),
    #[error("A projection needs at least 2 points (the start and the end of the first wave).")]
    TooFewPoints,
    #[error(
        "The count is complete ({0} points): pass the points so far (fewer than {0}) to see what comes next."
    )]
    Complete(usize),
    #[error("The bars give no bar length to place a time window on.")]
    NoBarLength,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ZoneOut {
    pub label: String,
    pub low: f64,
    pub high: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TimeMarkOut {
    pub label: String,
    pub ratio: f64,
    pub i: usize,
    pub t: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PriceInvalidationOut {
    pub price: f64,
    pub rule: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TimeInvalidationOut {
    pub i: usize,
    pub t: String,
    pub rule: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectionOut {
    pub direction: &'static str,
    pub current_wave: &'static str,
    pub targets: Vec<ZoneOut>,
    pub time_marks: Vec<TimeMarkOut>,
    pub price_invalidation: PriceInvalidationOut,
    pub time_invalidation: TimeInvalidationOut,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectionOutput {
    pub meta: ElliottMeta,
    pub mapped: Vec<MappedPoint>,
    pub valid: bool,
    pub verdict: String,
    pub hard_rules: Vec<HardRule>,
    pub guidelines: Vec<Guideline>,
    pub guideline_score: f64,
    /// Present only when the count is valid.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub projection: Option<ProjectionOut>,
}

fn hard(rule: &str, pass: bool, detail: impl Into<String>) -> HardRule {
    HardRule {
        rule: rule.to_string(),
        pass,
        detail: detail.into(),
    }
}

fn guide(name: &str, value: f64, target: &str, low: f64, high: f64) -> Guideline {
    Guideline {
        name: name.to_string(),
        value: sig(value, 4),
        target: target.to_string(),
        pass: (low..=high).contains(&value),
        note: None,
    }
}

/// The rules and guidelines the waves of a count so far already decide. `u` is the price times the
/// direction sign, so the first wave rises.
fn prefix_rules(pattern: Pattern, u: &[f64]) -> (Vec<HardRule>, Vec<Guideline>) {
    let n = u.len();
    let (mut rules, mut guides) = (Vec::new(), Vec::new());
    let w = |k: usize| (u[k] - u[k - 1]).abs();
    match pattern {
        Pattern::Impulse | Pattern::Diagonal => {
            if n >= 3 {
                rules.push(hard(
                    "wave2WithinWave1",
                    u[2] >= u[0],
                    "wave 2 does not retrace beyond the start of wave 1",
                ));
                guides.push(guide(
                    "wave2Retracement",
                    w(2) / w(1),
                    "0.382-0.786 of wave 1",
                    0.382,
                    0.786,
                ));
            }
            if n >= 4 {
                rules.push(hard(
                    "wave3PassesWave1End",
                    u[3] > u[1],
                    "wave 3 ends beyond the end of wave 1",
                ));
                guides.push(guide(
                    "wave3ToWave1",
                    w(3) / w(1),
                    "1.382-2.618 of wave 1",
                    1.382,
                    2.618,
                ));
            }
            if n >= 5 {
                rules.push(hard(
                    "wave4OutsideWave1",
                    pattern == Pattern::Diagonal || u[4] > u[1],
                    if pattern == Pattern::Diagonal {
                        "a diagonal may overlap"
                    } else {
                        "wave 4 stays beyond the end of wave 1"
                    },
                ));
                guides.push(guide(
                    "wave4Retracement",
                    w(4) / w(3),
                    "0.236-0.5 of wave 3",
                    0.236,
                    0.5,
                ));
            }
        }
        Pattern::Zigzag | Pattern::Flat => {
            if n >= 3 {
                if pattern == Pattern::Flat {
                    let b = (u[1] - u[2]) / w(1);
                    rules.push(hard(
                        "bRetracesMostOfA",
                        b >= 0.9,
                        format!("wave B retraces {b:.3} of wave A"),
                    ));
                } else {
                    rules.push(hard(
                        "bUnderFullRetracement",
                        u[2] > u[0],
                        "wave B stops short of the start of wave A",
                    ));
                }
            }
        }
    }
    (rules, guides)
}

fn project_out(p: Projection, time: TimeFormat) -> ProjectionOut {
    let round = |v: f64| sig(v, DIGITS).unwrap_or(v);
    ProjectionOut {
        direction: p.direction,
        current_wave: p.current_wave,
        targets: p
            .targets
            .into_iter()
            .map(|z| ZoneOut {
                label: z.label,
                low: round(z.low),
                high: round(z.high),
            })
            .collect(),
        time_marks: p
            .time_marks
            .into_iter()
            .map(|m| TimeMarkOut {
                label: m.label,
                ratio: m.ratio,
                i: m.index,
                t: time.format(m.time * 1000),
            })
            .collect(),
        price_invalidation: PriceInvalidationOut {
            price: round(p.price_invalidation.price),
            rule: p.price_invalidation.rule,
        },
        time_invalidation: TimeInvalidationOut {
            i: p.time_invalidation.index,
            t: time.format(p.time_invalidation.time * 1000),
            rule: p.time_invalidation.rule,
        },
    }
}

/// Checks the prefix of a count (fewer points than the pattern has) and, if it is valid, projects
/// the wave in progress.
pub fn elliott_projections(input: ElliottCheckInput) -> Result<ProjectionOutput, ProjectionError> {
    let (bars, _) = drop_non_finite(&input.bars);
    let time = TimeFormat::for_resolution(&input.resolution);
    let counted = map_count_points(&bars, &input, time)?;
    let n = counted.len();
    if n < 2 {
        return Err(ProjectionError::TooFewPoints);
    }
    let full = input.pattern.point_count();
    if n >= full {
        return Err(ProjectionError::Complete(full));
    }
    let step = bar_step_ms(&bars);
    if step < 1000 {
        return Err(ProjectionError::NoBarLength);
    }
    let atr_last = last_atr(&atr(&bars, 14));
    let mut rules = Vec::new();
    rules.push(hard(
        "indicesIncreasing",
        counted.windows(2).all(|w| w[0].index < w[1].index),
        "each point sits on a later bar than the one before",
    ));
    let sign = if counted[1].price > counted[0].price {
        1.0
    } else {
        -1.0
    };
    rules.push(hard(
        "alternation",
        counted[1].price != counted[0].price
            && counted
                .windows(2)
                .enumerate()
                .all(|(k, w)| (w[1].price > w[0].price) == ((sign > 0.0) == (k % 2 == 0))),
        "odd points move one way and even points back, each strictly",
    ));
    let gates_pass = rules.iter().all(|r| r.pass);
    let mut guidelines = Vec::new();
    if gates_pass {
        let u: Vec<f64> = counted.iter().map(|p| sign * p.price).collect();
        let (more_rules, guides) = prefix_rules(input.pattern, &u);
        rules.extend(more_rules);
        guidelines = guides;
    }
    let valid = rules.iter().all(|r| r.pass);
    let verdict = if valid {
        format!(
            "valid so far: {n} points obey every hard rule the finished waves decide; wave {} is in progress",
            n
        )
    } else {
        let failed: Vec<&str> = rules
            .iter()
            .filter(|r| !r.pass)
            .map(|r| r.rule.as_str())
            .collect();
        format!("rejected: {}", failed.join(", "))
    };
    let passed = guidelines.iter().filter(|g| g.pass).count();
    let guideline_score = if guidelines.is_empty() {
        0.0
    } else {
        sig(passed as f64 / guidelines.len() as f64, 3).unwrap_or(0.0)
    };
    let projection = valid
        .then(|| {
            let pts: Vec<ProjPoint> = counted
                .iter()
                .map(|p| ProjPoint {
                    index: p.index,
                    time: bars[p.index].time_ms / 1000,
                    price: p.price,
                })
                .collect();
            project_elliott(input.pattern.into(), &pts, step / 1000)
        })
        .flatten()
        .map(|p| project_out(p, time));
    Ok(ProjectionOutput {
        meta: ElliottMeta {
            symbol: input.symbol,
            resolution: input.resolution,
            bar_count: bars.len(),
            atr_last: atr_last.and_then(|a| sig(a, DIGITS)),
        },
        mapped: counted
            .iter()
            .enumerate()
            .map(|(point, p)| MappedPoint {
                point,
                i: p.index,
                t: time.format(bars[p.index].time_ms),
                price: sig(p.price, DIGITS),
            })
            .collect(),
        valid,
        verdict,
        hard_rules: rules,
        guidelines,
        guideline_score,
        projection,
    })
}
