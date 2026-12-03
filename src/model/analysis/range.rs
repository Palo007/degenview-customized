//! A time range of bars, summarised for a model: what price did across it and the legs between its
//! confirmed pivots. Pure: the bars come in, a brief and its text lines come out.
//!
//! The legs come from the same non-repainting zigzag the chart features use ([super::pivots]), not
//! from a second wave algorithm: a pivot counts only when a later bar confirmed it, so the legs
//! are what a reader of the range could have seen, and the last leg ends at the range's last bar.

use super::FeatureBar;
use super::atr::atr;
use super::pivots::{PivotMode, zigzag_pivots};
use serde_json::{Value, json};

/// The most bars a range may hold.
pub const MAX_BARS: usize = 5000;
/// The most legs a brief lists; when there are more, the biggest moves are kept.
pub const MAX_WAVES: usize = 12;

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum RangeError {
    #[error("No bar of this range has valid prices.")]
    NoBars,
    #[error("This range holds {0} bars; the most is {MAX_BARS}. Select a shorter one.")]
    TooMany(usize),
}

/// One leg between two points of the range: its first bar, a confirmed pivot or its last bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wave {
    pub from_ms: i64,
    pub to_ms: i64,
    pub start_price: f64,
    pub end_price: f64,
    pub change_pct: f64,
    /// The bars from the leg's first to its last, both counted.
    pub bars: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RangeBrief {
    /// The bars with valid prices that the brief is about.
    pub bars: usize,
    pub from_ms: i64,
    pub to_ms: i64,
    pub open: f64,
    pub close: f64,
    pub high: f64,
    pub low: f64,
    pub change_pct: f64,
    pub waves: Vec<Wave>,
}

/// The market and the series a range was read from, as the brief's first two lines say them. What
/// the app does not know is left out of the line as null, never guessed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RangeSource {
    pub provider: String,
    pub symbol: String,
    pub currency: Option<String>,
    pub resolution: String,
    pub session: Option<String>,
    pub adjustment: Option<String>,
}

fn valid(bar: &FeatureBar) -> Option<FeatureBar> {
    let (open, high, low, close) = (bar.open?, bar.high?, bar.low?, bar.close?);
    let sound = [open, high, low, close]
        .into_iter()
        .all(|price| price.is_finite() && price > 0.0)
        && high >= open.max(close)
        && low <= open.min(close);
    sound.then_some(*bar)
}

fn change_pct(from: f64, to: f64) -> f64 {
    (to / from - 1.0) * 100.0
}

/// The brief of `bars`: bars with a missing, non-finite or non-positive price, or whose
/// high or low does not hold the open and close, are left out. Errors when none is left, or when
/// the range holds more than [MAX_BARS].
pub fn summarize_range(bars: &[FeatureBar]) -> Result<RangeBrief, RangeError> {
    if bars.len() > MAX_BARS {
        return Err(RangeError::TooMany(bars.len()));
    }
    let kept: Vec<FeatureBar> = bars.iter().filter_map(valid).collect();
    let (Some(first), Some(last)) = (kept.first(), kept.last()) else {
        return Err(RangeError::NoBars);
    };
    let (open, close) = (
        first.open.unwrap_or_default(),
        last.close.unwrap_or_default(),
    );
    let high = kept
        .iter()
        .filter_map(|bar| bar.high)
        .fold(f64::MIN, f64::max);
    let low = kept
        .iter()
        .filter_map(|bar| bar.low)
        .fold(f64::MAX, f64::min);
    Ok(RangeBrief {
        bars: kept.len(),
        from_ms: first.time_ms,
        to_ms: last.time_ms,
        open,
        close,
        high,
        low,
        change_pct: change_pct(open, close),
        waves: waves(&kept, open, close),
    })
}

/// The legs from the first bar through the confirmed pivots to the last bar.
fn waves(kept: &[FeatureBar], open: f64, close: f64) -> Vec<Wave> {
    let mode = PivotMode::default();
    let zigzag = zigzag_pivots(kept, &atr(kept, mode.atr_period()), mode);
    let end = kept.len() - 1;
    let mut points = vec![(0, kept[0].time_ms, open)];
    for pivot in zigzag
        .pivots
        .iter()
        .filter(|pivot| pivot.index > 0 && pivot.index < end)
    {
        points.push((pivot.index, pivot.time_ms, pivot.price));
    }
    points.push((end, kept[end].time_ms, close));
    let legs: Vec<Wave> = points
        .windows(2)
        .map(|pair| {
            let ((from_index, from_ms, start), (to_index, to_ms, end_price)) = (pair[0], pair[1]);
            Wave {
                from_ms,
                to_ms,
                start_price: start,
                end_price,
                change_pct: change_pct(start, end_price),
                bars: to_index - from_index + 1,
            }
        })
        .collect();
    keep_biggest(legs)
}

/// At most [MAX_WAVES] legs, the ones that moved most, in the order they happened.
fn keep_biggest(mut legs: Vec<Wave>) -> Vec<Wave> {
    if legs.len() <= MAX_WAVES {
        return legs;
    }
    let mut order: Vec<usize> = (0..legs.len()).collect();
    order.sort_by(|a, b| {
        legs[*b]
            .change_pct
            .abs()
            .total_cmp(&legs[*a].change_pct.abs())
    });
    let mut chosen: Vec<usize> = order.into_iter().take(MAX_WAVES).collect();
    chosen.sort_unstable();
    let mut index = 0;
    legs.retain(|_| {
        index += 1;
        chosen.binary_search(&(index - 1)).is_ok()
    });
    legs
}

impl RangeBrief {
    /// The decimals prices are written with: two more than the leading zeros of the lowest price
    /// the range touched at its open, close or low, at least 2 and at most 10.
    pub fn digits(&self) -> usize {
        let smallest = self.open.min(self.close).min(self.low);
        let digits = (-smallest.log10()).ceil() + 2.0;
        digits.clamp(2.0, 10.0) as usize
    }

    /// The facts as the model reads them, one per line.
    pub fn lines(&self, source: &RangeSource) -> Vec<String> {
        let digits = self.digits();
        let price = |value: f64| format!("{value:.digits$}");
        let pct = |value: f64| format!("{value:+.2}%");
        let (from, to) = (
            degenview_market_core::calendar::iso8601(self.from_ms),
            degenview_market_core::calendar::iso8601(self.to_ms),
        );
        let listing: Value = json!({
            "provider": source.provider,
            "symbol": source.symbol,
            "currency": source.currency,
        });
        let series: Value = json!({
            "resolution": source.resolution,
            "session": source.session,
            "adjustment": source.adjustment,
        });
        let mut lines = vec![
            format!("Listing: {listing}"),
            format!("Series: {series}"),
            format!(
                "Selected range: {from} to {to} UTC; {} bars with valid OHLC.",
                self.bars
            ),
            format!(
                "Observed: {} open -> {} close ({}); high {}, low {}.",
                price(self.open),
                price(self.close),
                pct(self.change_pct),
                price(self.high),
                price(self.low)
            ),
        ];
        lines.push("Price waves:".to_owned());
        lines.extend(self.waves.iter().enumerate().map(|(index, wave)| {
            format!(
                "{}. {} to {}: {} -> {} ({}, {} bars).",
                index + 1,
                degenview_market_core::calendar::iso8601(wave.from_ms),
                degenview_market_core::calendar::iso8601(wave.to_ms),
                price(wave.start_price),
                price(wave.end_price),
                pct(wave.change_pct),
                wave.bars
            )
        }));
        lines
    }
}
