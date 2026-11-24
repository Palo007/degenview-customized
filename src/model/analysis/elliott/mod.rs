//! Elliott wave rule checks. Nothing here finds waves: a count is proposed (by a person or a
//! model, from the pivots) and the published rules are checked against the bars.
//!
//! Points are numbered from 0: point 0 starts the first wave and point k ends wave k (or, for
//! zigzag and flat, wave A, B, C for 1, 2, 3). All comparisons run in "unit space",
//! `u[i] = sign * price[i]` with `sign` the direction of the first move, so up and down counts
//! share code.

use serde::{Deserialize, Serialize};

use super::FeatureBar;

pub mod forecast;
pub mod plan;
pub mod projections;

const EXTREME_TOLERANCE: f64 = 1e-5;
const ANCHOR_ATR: f64 = 0.25;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pattern {
    Impulse,
    Diagonal,
    Zigzag,
    Flat,
}

impl Pattern {
    /// Points a count of this pattern has.
    pub fn point_count(self) -> usize {
        match self {
            Pattern::Impulse | Pattern::Diagonal => 6,
            Pattern::Zigzag | Pattern::Flat => 4,
        }
    }
}

/// A count point already mapped onto a bar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CountPoint {
    pub index: usize,
    pub price: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HardRule {
    pub rule: String,
    pub pass: bool,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Guideline {
    pub name: String,
    pub value: Option<f64>,
    pub target: String,
    pub pass: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// A count point that is not on its bar's extreme.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AnchorIssue {
    pub point: usize,
    pub index: usize,
    pub price: f64,
    pub bar_price: f64,
    pub off_atr: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElliottResult {
    pub pattern: Pattern,
    /// `"up"` or `"down"`; absent when the points do not even give a direction.
    pub direction: Option<&'static str>,
    pub valid: bool,
    pub verdict: String,
    pub hard_rules: Vec<HardRule>,
    pub guidelines: Vec<Guideline>,
    pub guideline_score: f64,
    pub anchor_issues: Vec<AnchorIssue>,
}

/// Checks `points` as a count of `pattern` over `bars`. `atr` (the last ATR, 0 if unknown)
/// only scales the anchor check.
pub fn validate_elliott(
    bars: &[FeatureBar],
    atr: f64,
    pattern: Pattern,
    points: &[CountPoint],
) -> ElliottResult {
    let mut result = ElliottResult {
        pattern,
        direction: None,
        valid: false,
        verdict: String::new(),
        hard_rules: Vec::new(),
        guidelines: Vec::new(),
        guideline_score: 0.0,
        anchor_issues: Vec::new(),
    };
    if !pass_gates(&mut result, bars.len(), points) {
        return result;
    }
    let sign = if points[1].price > points[0].price {
        1.0
    } else {
        -1.0
    };
    result.direction = Some(if sign > 0.0 { "up" } else { "down" });
    let u: Vec<f64> = points.iter().map(|p| sign * p.price).collect();

    let extremes = segment_extremes(bars, points, sign);
    result.hard_rules.push(extremes.0);
    let rules = match pattern {
        Pattern::Impulse | Pattern::Diagonal => {
            wave_rules(pattern, &u, points, &mut result.guidelines)
        }
        Pattern::Zigzag | Pattern::Flat => abc_rules(pattern, &u, &mut result.guidelines),
    };
    result.hard_rules.extend(rules);
    result.anchor_issues = anchor_issues(points, &extremes.1, atr);

    result.valid = result.hard_rules.iter().all(|r| r.pass);
    let passed = result.guidelines.iter().filter(|g| g.pass).count();
    let total = result.guidelines.len();
    if total > 0 {
        result.guideline_score = (passed as f64 / total as f64 * 1000.0).round() / 1000.0;
    }
    result.verdict = if result.valid {
        format!(
            "valid count candidate ({passed}/{total} guidelines met); a rule check, not a forecast"
        )
    } else {
        failed_verdict(&result.hard_rules)
    };
    result
}

fn failed_verdict(rules: &[HardRule]) -> String {
    let failed: Vec<&str> = rules
        .iter()
        .filter(|r| !r.pass)
        .map(|r| r.rule.as_str())
        .collect();
    format!("not a valid count: {}", failed.join(", "))
}

fn rule(name: &str, pass: bool, detail: String) -> HardRule {
    HardRule {
        rule: name.to_string(),
        pass,
        detail,
    }
}

/// The ordered gates (point count, indices in range, indices increasing, alternation). Each one
/// that fails ends the check; returns whether all passed.
fn pass_gates(result: &mut ElliottResult, bar_count: usize, points: &[CountPoint]) -> bool {
    let want = result.pattern.point_count();
    let mut gate = |name: &str, pass: bool, detail: String| {
        result.hard_rules.push(rule(name, pass, detail));
        if !pass {
            result.verdict = failed_verdict(&result.hard_rules);
        }
        pass
    };
    if !gate(
        "pointCount",
        points.len() == want,
        format!("{} points given, {want} needed", points.len()),
    ) {
        return false;
    }
    if !gate(
        "indicesInRange",
        points.iter().all(|p| p.index < bar_count),
        format!("every point maps to one of the {bar_count} bars"),
    ) {
        return false;
    }
    if !gate(
        "indicesIncreasing",
        points.windows(2).all(|w| w[0].index < w[1].index),
        "each point sits on a later bar than the one before".to_string(),
    ) {
        return false;
    }
    let sign = (points[1].price - points[0].price).signum();
    let alternates = points[1].price != points[0].price
        && points.windows(2).enumerate().all(|(k, w)| {
            let up = w[1].price > w[0].price;
            up == ((sign > 0.0) == (k % 2 == 0))
        });
    gate(
        "alternation",
        alternates,
        "odd points move one way and even points back, each strictly".to_string(),
    )
}

/// Whether point `i` is a high of the count.
fn is_high(sign: f64, i: usize) -> bool {
    (sign > 0.0) == (i % 2 == 1)
}

/// The bar price a point should reach: its bar's high for a high point, low otherwise.
fn bar_extreme(bars: &[FeatureBar], p: &CountPoint, high: bool) -> Option<f64> {
    let bar = &bars[p.index];
    if high { bar.high } else { bar.low }
}

/// Each point must be the extreme of the bars around it (up to its neighbours). Returns the rule
/// and the bar price per point for the anchor check.
fn segment_extremes(
    bars: &[FeatureBar],
    points: &[CountPoint],
    sign: f64,
) -> (HardRule, Vec<Option<f64>>) {
    let mut bar_prices = Vec::with_capacity(points.len());
    let mut offenders = Vec::new();
    for (i, p) in points.iter().enumerate() {
        let high = is_high(sign, i);
        let reference = bar_extreme(bars, p, high);
        bar_prices.push(reference);
        let reference = reference.unwrap_or(p.price);
        let from = if i > 0 { points[i - 1].index } else { p.index };
        let to = if i + 1 < points.len() {
            points[i + 1].index
        } else {
            p.index
        };
        let slack = EXTREME_TOLERANCE * reference.abs();
        let beaten = bars[from..=to].iter().any(|bar| {
            if high {
                bar.high.is_some_and(|h| h > reference + slack)
            } else {
                bar.low.is_some_and(|l| l < reference - slack)
            }
        });
        if beaten {
            offenders.push(i.to_string());
        }
    }
    let detail = if offenders.is_empty() {
        "every point is the extreme of the bars between its neighbours".to_string()
    } else {
        format!("bars beyond the point: {}", offenders.join(", "))
    };
    (
        rule("extremeOfSegment", offenders.is_empty(), detail),
        bar_prices,
    )
}

fn in_range(value: f64, low: f64, high: f64) -> bool {
    (low..=high).contains(&value)
}

fn guideline(name: &str, value: f64, target: &str, pass: bool) -> Guideline {
    Guideline {
        name: name.to_string(),
        value: Some(value),
        target: target.to_string(),
        pass,
        note: None,
    }
}

fn wave_rules(
    pattern: Pattern,
    u: &[f64],
    points: &[CountPoint],
    guidelines: &mut Vec<Guideline>,
) -> Vec<HardRule> {
    let w = |k: usize| (u[k] - u[k - 1]).abs();
    let (w1, w2, w3, w4, w5) = (w(1), w(2), w(3), w(4), w(5));
    let outside = pattern == Pattern::Diagonal || u[4] > u[1];
    let rules = vec![
        rule(
            "wave2WithinWave1",
            u[2] >= u[0],
            "wave 2 does not retrace beyond the start of wave 1".to_string(),
        ),
        rule(
            "wave3PassesWave1End",
            u[3] > u[1],
            "wave 3 ends beyond the end of wave 1".to_string(),
        ),
        rule(
            "wave3NotShortest",
            w3 >= w1.min(w5),
            format!("wave 3 is {w3:.6} against waves 1 and 5 at {w1:.6} and {w5:.6}"),
        ),
        rule(
            "wave4OutsideWave1",
            outside,
            if pattern == Pattern::Diagonal {
                "a diagonal may overlap".to_string()
            } else {
                "wave 4 stays beyond the end of wave 1".to_string()
            },
        ),
    ];

    let (r2, r4) = (w2 / w1, w4 / w3);
    guidelines.push(guideline(
        "wave2Retracement",
        r2,
        "0.382-0.786 of wave 1",
        in_range(r2, 0.382, 0.786),
    ));
    let to1 = w3 / w1;
    guidelines.push(guideline(
        "wave3ToWave1",
        to1,
        "1.382-2.618 of wave 1",
        in_range(to1, 1.382, 2.618),
    ));
    guidelines.push(guideline(
        "wave4Retracement",
        r4,
        "0.236-0.5 of wave 3",
        in_range(r4, 0.236, 0.5),
    ));
    let (t2, t4) = (
        (points[2].index - points[1].index) as f64,
        (points[4].index - points[3].index) as f64,
    );
    let time_ratio = t2 / t4;
    let mut alternation = guideline(
        "alternation",
        time_ratio,
        "waves 2 and 4 differ in depth (one past 0.5) or take at least twice as long",
        (r2 >= 0.5) != (r4 >= 0.5) || time_ratio >= 2.0 || time_ratio <= 0.5,
    );
    alternation.note = Some(format!(
        "retracements {r2:.3} and {r4:.3}; value is the bars of wave 2 over wave 4"
    ));
    guidelines.push(alternation);
    let (to1, to_13) = (w5 / w1, w5 / (u[3] - u[0]).abs());
    guidelines.push(guideline(
        "wave5Size",
        to1,
        "0.9-1.1 of wave 1, or 0.556-0.68 of waves 1 to 3",
        in_range(to1, 0.9, 1.1) || in_range(to_13, 0.556, 0.68),
    ));
    rules
}

fn abc_rules(pattern: Pattern, u: &[f64], guidelines: &mut Vec<Guideline>) -> Vec<HardRule> {
    let a = (u[1] - u[0]).abs();
    let c = (u[3] - u[2]).abs();
    let c_to_a = c / a;
    match pattern {
        Pattern::Flat => {
            let b_to_a = (u[1] - u[2]) / a;
            let reach = (u[3] - u[0]) / a;
            guidelines.push(guideline(
                "cToA",
                c_to_a,
                "1.0-1.65 of wave A",
                in_range(c_to_a, 1.0, 1.65),
            ));
            vec![
                rule(
                    "bRetracesMostOfA",
                    b_to_a >= 0.9,
                    format!("wave B retraces {b_to_a:.3} of wave A"),
                ),
                rule(
                    "cReachesAEnd",
                    reach >= 0.9,
                    format!("wave C reaches {reach:.3} of wave A from its start"),
                ),
            ]
        }
        _ => {
            guidelines.push(guideline(
                "cToA",
                c_to_a,
                "0.618-1.618 of wave A",
                in_range(c_to_a, 0.618, 1.618),
            ));
            vec![
                rule(
                    "bUnderFullRetracement",
                    u[2] > u[0],
                    "wave B stops short of the start of wave A".to_string(),
                ),
                rule(
                    "cPassesAEnd",
                    u[3] > u[1],
                    "wave C ends beyond the end of wave A".to_string(),
                ),
            ]
        }
    }
}

fn anchor_issues(points: &[CountPoint], bar_prices: &[Option<f64>], atr: f64) -> Vec<AnchorIssue> {
    let limit = if atr > 0.0 { ANCHOR_ATR * atr } else { 1e-9 };
    points
        .iter()
        .zip(bar_prices)
        .enumerate()
        .filter_map(|(point, (p, bar_price))| {
            let bar_price = (*bar_price)?;
            let off = (p.price - bar_price).abs();
            (off > limit).then(|| AnchorIssue {
                point,
                index: p.index,
                price: p.price,
                bar_price,
                off_atr: (atr > 0.0).then(|| off / atr),
            })
        })
        .collect()
}
