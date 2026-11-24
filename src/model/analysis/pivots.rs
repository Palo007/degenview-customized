//! A non-repainting zigzag: a swing is confirmed only once price reverses by a threshold.

use super::FeatureBar;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    High,
    Low,
}

impl Kind {
    pub fn letter(self) -> &'static str {
        match self {
            Kind::High => "H",
            Kind::Low => "L",
        }
    }
}

/// How big a reversal has to be.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PivotMode {
    /// `multiple` times the ATR of `period` bars at the confirming bar.
    Atr { multiple: f64, period: usize },
    /// `percent` of the extreme's price.
    Percent { percent: f64 },
}

impl Default for PivotMode {
    fn default() -> Self {
        PivotMode::Atr {
            multiple: 3.0,
            period: super::atr::DEFAULT_PERIOD,
        }
    }
}

impl PivotMode {
    /// The ATR period the mode needs (the default one for percent mode, which only uses ATR for
    /// tolerances).
    pub fn atr_period(self) -> usize {
        match self {
            PivotMode::Atr { period, .. } => period,
            PivotMode::Percent { .. } => super::atr::DEFAULT_PERIOD,
        }
    }
}

/// A swing high or low. `index` is the extreme's bar; `confirmed_at` the later bar that proved
/// it (`None` for the provisional extreme). Anything "known at bar j" must use `confirmed_at`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pivot {
    pub index: usize,
    pub time_ms: i64,
    pub kind: Kind,
    pub price: f64,
    pub confirmed_at: Option<usize>,
    pub confirmed_time_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ZigZag {
    pub pivots: Vec<Pivot>,
    /// The extreme of the leg in progress, not yet confirmed.
    pub provisional: Option<Pivot>,
}

#[derive(Clone, Copy, PartialEq)]
enum Leg {
    Up,
    Down,
}

/// Confirmed pivots of `bars` and the provisional one. `atr` is the per-bar ATR (see
/// [`super::atr::atr`]); with ATR mode no turn is possible while it is still unavailable.
pub fn zigzag_pivots(bars: &[FeatureBar], atr: &[Option<f64>], mode: PivotMode) -> ZigZag {
    let threshold = |price: f64, j: usize| -> Option<f64> {
        match mode {
            PivotMode::Percent { percent } => Some(price.abs() * percent / 100.0),
            PivotMode::Atr { multiple, .. } => atr.get(j).copied().flatten().map(|a| a * multiple),
        }
    };
    let pivot = |(index, price): (usize, f64), kind: Kind, j: usize| Pivot {
        index,
        time_ms: bars[index].time_ms,
        kind,
        price,
        confirmed_at: Some(j),
        confirmed_time_ms: Some(bars[j].time_ms),
    };

    let mut pivots = Vec::new();
    let (mut max, mut min) = (None::<(usize, f64)>, None::<(usize, f64)>);
    let mut leg = None::<Leg>;
    let mut candidate = (0usize, 0.0f64);
    for (j, bar) in bars.iter().enumerate() {
        let (Some(high), Some(low)) = (bar.high, bar.low) else {
            continue;
        };
        match leg {
            None => {
                let top = match max {
                    Some(m) if m.1 >= high => m,
                    _ => (j, high),
                };
                let bottom = match min {
                    Some(m) if m.1 <= low => m,
                    _ => (j, low),
                };
                (max, min) = (Some(top), Some(bottom));
                let turn_down = threshold(top.1, j).is_some_and(|t| low <= top.1 - t);
                let turn_up = threshold(bottom.1, j).is_some_and(|t| high >= bottom.1 + t);
                if turn_down && (!turn_up || top.0 <= bottom.0) {
                    pivots.push(pivot(top, Kind::High, j));
                    leg = Some(Leg::Down);
                    candidate = (j, low);
                } else if turn_up {
                    pivots.push(pivot(bottom, Kind::Low, j));
                    leg = Some(Leg::Up);
                    candidate = (j, high);
                }
            }
            Some(Leg::Up) => {
                if high > candidate.1 {
                    candidate = (j, high);
                }
                if threshold(candidate.1, j).is_some_and(|size| low <= candidate.1 - size) {
                    pivots.push(pivot(candidate, Kind::High, j));
                    leg = Some(Leg::Down);
                    candidate = (j, low);
                }
            }
            Some(Leg::Down) => {
                if low < candidate.1 {
                    candidate = (j, low);
                }
                if threshold(candidate.1, j).is_some_and(|size| high >= candidate.1 + size) {
                    pivots.push(pivot(candidate, Kind::Low, j));
                    leg = Some(Leg::Up);
                    candidate = (j, high);
                }
            }
        }
    }
    let provisional = leg.map(|leg| Pivot {
        index: candidate.0,
        time_ms: bars[candidate.0].time_ms,
        kind: if leg == Leg::Up {
            Kind::High
        } else {
            Kind::Low
        },
        price: candidate.1,
        confirmed_at: None,
        confirmed_time_ms: None,
    });
    ZigZag {
        pivots,
        provisional,
    }
}
