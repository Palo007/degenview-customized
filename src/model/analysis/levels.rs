//! Support and resistance zones: confirmed pivot prices that cluster.

use super::FeatureBar;
use super::atr::last_atr;
use super::cluster::single_linkage;
use super::pivots::{Kind, Pivot};

/// Pivots closer than this many ATRs chain into one zone.
pub const CLUSTER_ATR: f64 = 0.5;
/// Zones reported at most.
pub const MAX_ZONES: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Support,
    Resistance,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Support => "support",
            Role::Resistance => "resistance",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Zone {
    pub low: f64,
    pub high: f64,
    pub mid: f64,
    /// Against the last close: a zone below it supports, one at or above it resists.
    pub role: Role,
    pub pivots: usize,
    pub highs: usize,
    pub lows: usize,
    pub first_index: usize,
    pub last_index: usize,
    /// Bars after the first pivot, other than the zone's own pivot bars, whose range reaches it.
    pub bar_touches: usize,
    pub distance_atr: f64,
    pub score: f64,
}

/// The strongest `max_zones` zones, by price ascending. Empty without an ATR or a close.
pub fn support_resistance(
    bars: &[FeatureBar],
    pivots: &[Pivot],
    atr: &[Option<f64>],
    max_zones: usize,
) -> Vec<Zone> {
    let Some(unit) = last_atr(atr).filter(|u| *u > 0.0) else {
        return Vec::new();
    };
    let Some(last_close) = bars.iter().rev().find_map(|b| b.close) else {
        return Vec::new();
    };
    let n = bars.len();
    let known: Vec<&Pivot> = pivots
        .iter()
        .filter(|p| p.confirmed_at.is_some_and(|c| c < n) && p.index < n)
        .collect();
    let mut zones: Vec<Zone> = single_linkage(known, |p| p.price, CLUSTER_ATR * unit)
        .into_iter()
        .map(|group| zone(&group, bars, last_close, unit))
        .collect();
    zones.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then(b.last_index.cmp(&a.last_index))
    });
    zones.truncate(max_zones);
    zones.sort_by(|a, b| a.mid.total_cmp(&b.mid));
    zones
}

fn zone(group: &[&Pivot], bars: &[FeatureBar], last_close: f64, unit: f64) -> Zone {
    let low = group[0].price;
    let high = group[group.len() - 1].price;
    let mid = (low + high) / 2.0;
    let highs = group.iter().filter(|p| p.kind == Kind::High).count();
    let first_index = group.iter().map(|p| p.index).min().unwrap_or(0);
    let last_index = group.iter().map(|p| p.index).max().unwrap_or(0);
    let bar_touches = (first_index + 1..bars.len())
        .filter(|i| !group.iter().any(|p| p.index == *i))
        .filter_map(|i| Some((bars[i].high?, bars[i].low?)))
        .filter(|(bar_high, bar_low)| *bar_high >= low && *bar_low <= high)
        .count();
    let n = bars.len();
    Zone {
        low,
        high,
        mid,
        role: if mid < last_close {
            Role::Support
        } else {
            Role::Resistance
        },
        pivots: group.len(),
        highs,
        lows: group.len() - highs,
        first_index,
        last_index,
        bar_touches,
        distance_atr: (mid - last_close).abs() / unit,
        score: group.len() as f64 * 2.0
            + bar_touches as f64 * 0.5
            + last_index as f64 / (n.saturating_sub(1)).max(1) as f64,
    }
}
