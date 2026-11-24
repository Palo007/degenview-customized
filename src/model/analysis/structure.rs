//! Market structure: higher/lower highs and lows and the trend they imply.

use super::pivots::{Kind, Pivot};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Label {
    /// Higher high.
    HH,
    /// Lower high.
    LH,
    /// Equal high, within the tolerance.
    EH,
    HL,
    LL,
    EL,
}

impl Label {
    pub fn as_str(self) -> &'static str {
        match self {
            Label::HH => "HH",
            Label::LH => "LH",
            Label::EH => "EH",
            Label::HL => "HL",
            Label::LL => "LL",
            Label::EL => "EL",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trend {
    Up,
    Down,
    Range,
}

impl Trend {
    pub fn as_str(self) -> &'static str {
        match self {
            Trend::Up => "up",
            Trend::Down => "down",
            Trend::Range => "range",
        }
    }
}

/// A confirmed pivot with its label; the first pivot of each kind has none.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LabeledPivot {
    pub pivot: Pivot,
    pub label: Option<Label>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Structure {
    pub pivots: Vec<LabeledPivot>,
    pub trend: Trend,
    /// The price whose break ends the trend: the last low of an uptrend, the last high of a downtrend.
    pub invalidation: Option<f64>,
}

/// Labels the confirmed pivots against the previous pivot of the same kind. Prices within
/// `tolerance` count as equal. The trend comes from the last label of each kind.
#[cfg(test)]
pub fn market_structure(pivots: &[Pivot], tolerance: f64) -> Structure {
    market_structure_with(pivots, |_| tolerance)
}

/// Like [`market_structure`], with a tolerance per pivot. Taking it from what was known when the
/// pivot was confirmed keeps a label from changing as later bars arrive.
pub fn market_structure_with(pivots: &[Pivot], tolerance: impl Fn(&Pivot) -> f64) -> Structure {
    let (mut prev_high, mut prev_low) = (None::<f64>, None::<f64>);
    let (mut last_high, mut last_low) = (None::<(Label, f64)>, None::<(Label, f64)>);
    let mut labeled = Vec::new();
    for pivot in pivots.iter().filter(|p| p.confirmed_at.is_some()) {
        let (prev, last) = match pivot.kind {
            Kind::High => (&mut prev_high, &mut last_high),
            Kind::Low => (&mut prev_low, &mut last_low),
        };
        let label = prev.map(|prev| {
            let diff = pivot.price - prev;
            let equal = diff.abs() <= tolerance(pivot);
            match (pivot.kind, equal, diff > 0.0) {
                (Kind::High, true, _) => Label::EH,
                (Kind::High, false, true) => Label::HH,
                (Kind::High, false, false) => Label::LH,
                (Kind::Low, true, _) => Label::EL,
                (Kind::Low, false, true) => Label::HL,
                (Kind::Low, false, false) => Label::LL,
            }
        });
        *prev = Some(pivot.price);
        if let Some(label) = label {
            *last = Some((label, pivot.price));
        }
        labeled.push(LabeledPivot {
            pivot: *pivot,
            label,
        });
    }
    let high = last_high.map(|(label, _)| label);
    let low = last_low.map(|(label, _)| label);
    let (trend, invalidation) = match (high, low) {
        (Some(Label::HH), Some(Label::HL)) => (Trend::Up, prev_low),
        (Some(Label::LH), Some(Label::LL)) => (Trend::Down, prev_high),
        _ => (Trend::Range, None),
    };
    Structure {
        pivots: labeled,
        trend,
        invalidation,
    }
}
