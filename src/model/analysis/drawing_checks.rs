//! How saved drawings sit against the bars: are their anchors on swings, does a line hold.

use super::FeatureBar;
use super::atr::atr_at;
use super::pivots::{Kind, Pivot};

/// Drawings checked at most; the rest are only counted.
pub const MAX_DRAWINGS: usize = 30;
/// A bar touches a level when its range comes this close, in ATRs.
pub const TOUCH_ATR: f64 = 0.25;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrawingKind {
    /// A line through two anchors: trend lines and extended lines.
    TrendLine,
    /// Starts at an anchor. With two anchors it is a trend line from the first; with one it is a
    /// horizontal ray.
    Ray,
    HorizontalLine,
    /// Reported with its anchors only.
    Other,
}

/// A drawing reduced to what the checks need.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawingInput {
    pub id: String,
    /// The drawing's own type name, echoed in the report.
    pub type_name: String,
    pub kind: DrawingKind,
    pub label: Option<String>,
    /// `(time_ms, price)` per anchor.
    pub anchors: Vec<(i64, f64)>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NearestPivot {
    pub index: usize,
    pub kind: Kind,
    pub price: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AnchorReport {
    pub time_ms: i64,
    pub price: f64,
    /// `None` when the anchor's time is outside the bars.
    pub bar_index: Option<usize>,
    pub nearest_pivot: Option<NearestPivot>,
    pub bars_off: Option<i64>,
    pub price_off_atr: Option<f64>,
    pub on_extreme: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Support,
    Resistance,
}

impl Side {
    pub fn as_str(self) -> &'static str {
        match self {
            Side::Support => "support",
            Side::Resistance => "resistance",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Checks {
    Line {
        side: Side,
        touches: usize,
        close_violations: usize,
        last_violation_i: Option<usize>,
    },
    Level {
        level: f64,
        touches: usize,
        closes_above: usize,
        closes_below: usize,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct DrawingCheck {
    pub id: String,
    pub type_name: String,
    pub label: Option<String>,
    pub anchors: Vec<AnchorReport>,
    pub checks: Option<Checks>,
    pub issues: Vec<String>,
}

/// The typical spacing of the bars (the median gap), 0 with fewer than two.
pub(super) fn bar_step_ms(bars: &[FeatureBar]) -> i64 {
    let mut gaps: Vec<i64> = bars
        .windows(2)
        .map(|w| w[1].time_ms - w[0].time_ms)
        .filter(|g| *g > 0)
        .collect();
    gaps.sort_unstable();
    gaps.get(gaps.len() / 2).copied().unwrap_or(0)
}

/// The bar a time falls on: the last one at or before it, `None` outside the bars.
pub fn bar_at(bars: &[FeatureBar], time_ms: i64, step_ms: i64) -> Option<usize> {
    let (first, last) = (bars.first()?, bars.last()?);
    if time_ms < first.time_ms || time_ms >= last.time_ms + step_ms {
        return None;
    }
    Some(bars.partition_point(|b| b.time_ms <= time_ms) - 1)
}

/// Checks one drawing against the bars. `pivots` are the confirmed pivots, `atr` the per-bar ATR.
pub fn check_drawing(
    drawing: &DrawingInput,
    bars: &[FeatureBar],
    atr: &[Option<f64>],
    pivots: &[Pivot],
) -> DrawingCheck {
    let step = bar_step_ms(bars);
    let anchors: Vec<AnchorReport> = drawing
        .anchors
        .iter()
        .map(|&(time_ms, price)| anchor_report(time_ms, price, bars, atr, pivots, step))
        .collect();
    let mut check = DrawingCheck {
        id: drawing.id.clone(),
        type_name: drawing.type_name.clone(),
        label: drawing.label.clone(),
        anchors,
        checks: None,
        issues: Vec::new(),
    };
    if !drawing.anchors.is_empty() && check.anchors.iter().all(|a| a.bar_index.is_none()) {
        check.issues.push("outside window".to_string());
        return check;
    }
    let mut by_time: Vec<(i64, f64)> = drawing.anchors.clone();
    by_time.sort_by_key(|a| a.0);
    let two_apart = by_time.len() >= 2 && by_time[0].0 != by_time[1].0;
    let line = matches!(drawing.kind, DrawingKind::TrendLine | DrawingKind::Ray) && two_apart;
    if line {
        check_line(&mut check, bars, atr, (by_time[0], by_time[1]));
    } else if let Some(&(time_ms, level)) = drawing
        .anchors
        .first()
        .filter(|_| matches!(drawing.kind, DrawingKind::HorizontalLine | DrawingKind::Ray))
    {
        let from = (drawing.kind == DrawingKind::Ray).then_some(time_ms);
        check_level(&mut check, bars, atr, level, from);
    }
    check
}

fn anchor_report(
    time_ms: i64,
    price: f64,
    bars: &[FeatureBar],
    atr: &[Option<f64>],
    pivots: &[Pivot],
    step: i64,
) -> AnchorReport {
    let mut report = AnchorReport {
        time_ms,
        price,
        bar_index: None,
        nearest_pivot: None,
        bars_off: None,
        price_off_atr: None,
        on_extreme: None,
    };
    let Some(index) = bar_at(bars, time_ms, step) else {
        return report;
    };
    report.bar_index = Some(index);
    let unit = atr_at(atr, index);
    let bar = &bars[index];
    let distance = [bar.high, bar.low]
        .into_iter()
        .flatten()
        .map(|extreme| (price - extreme).abs())
        .fold(f64::INFINITY, f64::min);
    report.on_extreme = distance.is_finite().then_some(distance <= TOUCH_ATR * unit);
    let nearest = pivots
        .iter()
        .filter(|p| p.confirmed_at.is_some())
        .min_by(|a, b| {
            a.index
                .abs_diff(index)
                .cmp(&b.index.abs_diff(index))
                .then((a.price - price).abs().total_cmp(&(b.price - price).abs()))
        });
    if let Some(p) = nearest {
        report.nearest_pivot = Some(NearestPivot {
            index: p.index,
            kind: p.kind,
            price: p.price,
        });
        report.bars_off = Some(p.index as i64 - index as i64);
        report.price_off_atr = (unit > 0.0).then(|| (price - p.price) / unit);
    }
    report
}

fn check_line(
    check: &mut DrawingCheck,
    bars: &[FeatureBar],
    atr: &[Option<f64>],
    (a1, a2): ((i64, f64), (i64, f64)),
) {
    let score: f64 = check
        .anchors
        .iter()
        .filter_map(|a| Some((a.bar_index?, a.price)))
        .filter_map(|(i, price)| Some((price - bars[i].low?).abs() - (price - bars[i].high?).abs()))
        .sum();
    let side = if score < 0.0 || (score == 0.0 && a2.1 >= a1.1) {
        Side::Support
    } else {
        Side::Resistance
    };
    let anchor_bars: Vec<usize> = check.anchors.iter().filter_map(|a| a.bar_index).collect();
    let level_at = |t: i64| a1.1 + (a2.1 - a1.1) * (t - a1.0) as f64 / (a2.0 - a1.0) as f64;
    let (mut touches, mut violations, mut last) = (0, 0, None);
    for (i, bar) in bars.iter().enumerate() {
        if anchor_bars.contains(&i) {
            continue;
        }
        let level = level_at(bar.time_ms);
        if bar.time_ms > a1.0
            && let (Some(high), Some(low)) = (bar.high, bar.low)
            && (high - level).abs().min((low - level).abs()) <= TOUCH_ATR * atr_at(atr, i)
        {
            touches += 1;
        }
        if bar.time_ms > a2.0
            && let Some(close) = bar.close
            && (if side == Side::Support {
                close < level
            } else {
                close > level
            })
        {
            violations += 1;
            last = Some(i);
        }
    }
    for (k, anchor) in check.anchors.iter().enumerate() {
        if let (Some(index), Some(false)) = (anchor.bar_index, anchor.on_extreme) {
            let bar = &bars[index];
            let (to, extreme) = nearest_extreme(bar, anchor.price);
            let unit = atr_at(atr, index);
            let off = (anchor.price - extreme).abs();
            let how = if unit > 0.0 {
                format!("{:.2} ATR", off / unit)
            } else {
                format!("{off} away")
            };
            check
                .issues
                .push(format!("anchor {} is {how} from the bar's {to}", k + 1));
        }
    }
    if violations > 0 {
        check.issues.push(format!(
            "{violations} closes beyond the line after anchor 2, last at bar {}",
            last.unwrap_or(0)
        ));
    }
    if touches == 0 {
        check
            .issues
            .push("no touches after the anchors".to_string());
    }
    check.checks = Some(Checks::Line {
        side,
        touches,
        close_violations: violations,
        last_violation_i: last,
    });
}

/// `("high" | "low", price)` of the bar's extreme closer to `price`.
fn nearest_extreme(bar: &FeatureBar, price: f64) -> (&'static str, f64) {
    match (bar.high, bar.low) {
        (Some(h), Some(l)) if (price - h).abs() <= (price - l).abs() => ("high", h),
        (Some(_), Some(l)) => ("low", l),
        (Some(h), None) => ("high", h),
        (None, Some(l)) => ("low", l),
        (None, None) => ("high", price),
    }
}

fn check_level(
    check: &mut DrawingCheck,
    bars: &[FeatureBar],
    atr: &[Option<f64>],
    level: f64,
    ray_from_ms: Option<i64>,
) {
    let anchor_bar = check.anchors.first().and_then(|a| a.bar_index);
    let (mut touches, mut above, mut below) = (0, 0, 0);
    for (i, bar) in bars.iter().enumerate() {
        if let Some(from) = ray_from_ms
            && (bar.time_ms < from || Some(i) == anchor_bar)
        {
            continue;
        }
        if let (Some(high), Some(low)) = (bar.high, bar.low)
            && (high - level).abs().min((low - level).abs()) <= TOUCH_ATR * atr_at(atr, i)
        {
            touches += 1;
        }
        match bar.close {
            Some(close) if close > level => above += 1,
            Some(close) if close < level => below += 1,
            _ => {}
        }
    }
    check.checks = Some(Checks::Level {
        level,
        touches,
        closes_above: above,
        closes_below: below,
    });
}
