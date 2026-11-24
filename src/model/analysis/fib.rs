//! Fibonacci levels of the last legs and the prices where they meet.

use super::cluster::single_linkage;
use super::levels::Zone;
use super::pivots::Pivot;

pub const RETRACEMENTS: [f64; 5] = [0.236, 0.382, 0.5, 0.618, 0.786];
pub const EXTENSIONS: [f64; 2] = [1.272, 1.618];
/// Legs (consecutive confirmed pivots) whose levels are drawn.
pub const FIB_LEGS: usize = 3;
/// Levels closer than this many ATRs meet.
pub const TOUCH_ATR: f64 = 0.25;
/// Confluences reported at most.
pub const MAX_CONFLUENCES: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FibLevel {
    pub price: f64,
    /// The bar of the leg's end pivot.
    pub leg: usize,
    pub ratio: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Source {
    Fib { leg: usize, ratio: f64 },
    Zone,
}

impl Source {
    /// `ratio@leg` or `zone`.
    pub fn label(&self) -> String {
        match self {
            Source::Fib { leg, ratio } => format!("{ratio}@{leg}"),
            Source::Zone => "zone".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Confluence {
    pub price: f64,
    pub low: f64,
    pub high: f64,
    pub leg_count: usize,
    pub zone_hit: bool,
    /// Distinct legs plus zones: how many independent things agree.
    pub distinct: usize,
    pub sources: Vec<Source>,
}

/// Retracement and extension levels of the last `legs` legs between confirmed pivots.
pub fn fib_levels(pivots: &[Pivot], legs: usize) -> Vec<FibLevel> {
    let confirmed: Vec<&Pivot> = pivots.iter().filter(|p| p.confirmed_at.is_some()).collect();
    let mut levels = Vec::new();
    for i in confirmed.len().saturating_sub(legs).max(1)..confirmed.len() {
        let (start, end) = (confirmed[i - 1], confirmed[i]);
        let length = end.price - start.price;
        if length == 0.0 {
            continue;
        }
        levels.extend(RETRACEMENTS.iter().map(|&ratio| FibLevel {
            price: end.price - length * ratio,
            leg: end.index,
            ratio,
        }));
        levels.extend(EXTENSIONS.iter().map(|&ratio| FibLevel {
            price: start.price + length * ratio,
            leg: end.index,
            ratio,
        }));
    }
    levels
}

/// Prices where at least two distinct legs, or a leg and a zone, agree within `TOUCH_ATR`
/// ATRs, best first by count then zone hit, then listed by price ascending.
pub fn fib_confluence(
    levels: &[FibLevel],
    zones: &[Zone],
    atr: f64,
    max: usize,
) -> Vec<Confluence> {
    if atr <= 0.0 {
        return Vec::new();
    }
    let items: Vec<(f64, Source)> = levels
        .iter()
        .map(|l| {
            (
                l.price,
                Source::Fib {
                    leg: l.leg,
                    ratio: l.ratio,
                },
            )
        })
        .chain(zones.iter().map(|z| (z.mid, Source::Zone)))
        .collect();
    let mut found: Vec<Confluence> = single_linkage(items, |item| item.0, TOUCH_ATR * atr)
        .into_iter()
        .map(|group| {
            let prices = group.iter().map(|item| item.0);
            let mut legs: Vec<usize> = group
                .iter()
                .filter_map(|item| match item.1 {
                    Source::Fib { leg, .. } => Some(leg),
                    Source::Zone => None,
                })
                .collect();
            legs.sort_unstable();
            legs.dedup();
            let zone_sources = group.iter().filter(|item| item.1 == Source::Zone).count();
            Confluence {
                price: prices.clone().sum::<f64>() / group.len() as f64,
                low: prices.clone().fold(f64::INFINITY, f64::min),
                high: prices.fold(f64::NEG_INFINITY, f64::max),
                leg_count: legs.len(),
                zone_hit: zone_sources > 0,
                distinct: legs.len() + zone_sources,
                sources: group.into_iter().map(|item| item.1).collect(),
            }
        })
        .filter(|c| c.distinct >= 2)
        .collect();
    found.sort_by(|a, b| {
        b.distinct
            .cmp(&a.distinct)
            .then(b.zone_hit.cmp(&a.zone_hit))
    });
    found.truncate(max);
    found.sort_by(|a, b| a.price.total_cmp(&b.price));
    found
}
