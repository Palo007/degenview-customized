//! Divergences: price and an oscillator disagreeing between two consecutive swings.

use super::FeatureBar;
use super::pivots::{Kind, Pivot};

/// Divergences reported at most.
pub const MAX_DIVERGENCES: usize = 30;

/// A named indicator output aligned to the bars.
#[derive(Debug, Clone, Copy)]
pub struct SeriesRef<'a> {
    pub id: &'a str,
    pub values: &'a [Option<f64>],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DivergenceOptions {
    /// Bars around a pivot searched for the indicator's extreme; 0 reads the pivot bar only.
    pub align_window: usize,
    /// Pairs kept per pivot kind, the latest ones.
    pub max_pairs: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DivergenceKind {
    /// Price makes a new extreme the indicator does not confirm: a reversal sign.
    Regular,
    /// The indicator makes a new extreme price does not: a continuation sign.
    Hidden,
}

impl DivergenceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            DivergenceKind::Regular => "regular",
            DivergenceKind::Hidden => "hidden",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Bullish,
    Bearish,
}

impl Side {
    pub fn as_str(self) -> &'static str {
        match self {
            Side::Bullish => "bullish",
            Side::Bearish => "bearish",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PivotValue {
    pub index: usize,
    pub time_ms: i64,
    pub price: f64,
    pub value: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Divergence {
    pub series: String,
    pub kind: DivergenceKind,
    pub side: Side,
    pub p1: PivotValue,
    pub p2: PivotValue,
    pub price_delta: f64,
    pub indicator_delta: f64,
    pub confirmed_at: usize,
    /// No later bar has gone beyond the second pivot.
    pub still_valid: bool,
}

/// What was checked for one pair of pivots, so that no divergence is also an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PairSummary {
    pub kind: Kind,
    pub p1_index: usize,
    pub p2_index: usize,
    pub confirmed_at: usize,
    pub checked: usize,
    pub skipped: usize,
    pub regular: usize,
    pub hidden: usize,
    pub none: usize,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct DivergenceReport {
    pub divergences: Vec<Divergence>,
    pub pairs: Vec<PairSummary>,
}

/// The indicator's value for a pivot: the minimum (low pivot) or maximum (high pivot) finite value
/// within `window` bars of it, never past the confirming bar (no look-ahead).
pub fn value_at(values: &[Option<f64>], pivot: &Pivot, window: usize) -> Option<f64> {
    let finite = |i: usize| values.get(i).copied().flatten().filter(|v| v.is_finite());
    if window == 0 {
        return finite(pivot.index);
    }
    let end = (pivot.index + window).min(pivot.confirmed_at.unwrap_or(pivot.index));
    let found = (pivot.index.saturating_sub(window)..=end).filter_map(finite);
    match pivot.kind {
        Kind::Low => found.min_by(f64::total_cmp),
        Kind::High => found.max_by(f64::total_cmp),
    }
}

/// True while no later bar has gone beyond the pivot.
pub fn still_valid(bars: &[FeatureBar], pivot: &Pivot) -> bool {
    bars.iter()
        .skip(pivot.index + 1)
        .all(|bar| match pivot.kind {
            Kind::Low => bar.low.is_none_or(|low| low >= pivot.price),
            Kind::High => bar.high.is_none_or(|high| high <= pivot.price),
        })
}

/// Compares every pair of consecutive same-kind confirmed pivots on every series. Pairs come
/// oldest first by confirming bar.
pub fn divergences(
    bars: &[FeatureBar],
    pivots: &[Pivot],
    series: &[SeriesRef],
    options: DivergenceOptions,
) -> DivergenceReport {
    let confirmed: Vec<&Pivot> = pivots
        .iter()
        .filter(|p| p.confirmed_at.is_some() && p.confirmed_time_ms.is_some())
        .collect();
    let mut pairs: Vec<(&Pivot, &Pivot)> = Vec::new();
    for kind in [Kind::Low, Kind::High] {
        let same: Vec<&Pivot> = confirmed
            .iter()
            .copied()
            .filter(|p| p.kind == kind)
            .collect();
        let mut of_kind: Vec<(&Pivot, &Pivot)> = same.windows(2).map(|w| (w[0], w[1])).collect();
        if let Some(max) = options.max_pairs {
            of_kind.drain(..of_kind.len().saturating_sub(max));
        }
        pairs.extend(of_kind);
    }
    pairs.sort_by_key(|(_, p2)| (p2.confirmed_at, p2.index));

    let mut report = DivergenceReport::default();
    for (p1, p2) in pairs {
        let confirmed_at = p2.confirmed_at.unwrap_or(p2.index);
        let bullish = p2.kind == Kind::Low;
        let valid = still_valid(bars, p2);
        let mut summary = PairSummary {
            kind: p2.kind,
            p1_index: p1.index,
            p2_index: p2.index,
            confirmed_at,
            checked: 0,
            skipped: 0,
            regular: 0,
            hidden: 0,
            none: 0,
        };
        for s in series {
            let (Some(v1), Some(v2)) = (
                value_at(s.values, p1, options.align_window),
                value_at(s.values, p2, options.align_window),
            ) else {
                summary.skipped += 1;
                continue;
            };
            summary.checked += 1;
            let (a, b) = (p1.price, p2.price);
            let price_up = b > a;
            let kind =
                (b != a && v2 != v1 && price_up != (v2 > v1)).then_some(if price_up == !bullish {
                    DivergenceKind::Regular
                } else {
                    DivergenceKind::Hidden
                });
            match kind {
                None => summary.none += 1,
                Some(kind) => {
                    match kind {
                        DivergenceKind::Regular => summary.regular += 1,
                        DivergenceKind::Hidden => summary.hidden += 1,
                    }
                    report.divergences.push(Divergence {
                        series: s.id.to_string(),
                        kind,
                        side: if bullish {
                            Side::Bullish
                        } else {
                            Side::Bearish
                        },
                        p1: PivotValue {
                            index: p1.index,
                            time_ms: p1.time_ms,
                            price: a,
                            value: v1,
                        },
                        p2: PivotValue {
                            index: p2.index,
                            time_ms: p2.time_ms,
                            price: b,
                            value: v2,
                        },
                        price_delta: b - a,
                        indicator_delta: v2 - v1,
                        confirmed_at,
                        still_valid: valid,
                    });
                }
            }
        }
        report.pairs.push(summary);
    }
    report
}
