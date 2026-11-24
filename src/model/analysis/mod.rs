//! Numeric chart analysis: what a code-reading of the bars says, with no raw bars in the answer.
//!
//! A port of OpenChart's `chart-features` and Elliott validator, kept pure: bars, indicator
//! series and drawing descriptions go in, plain values and a serializable report come out.
//!
//! - [`atr`]: Wilder average true range, seeded by a simple mean.
//! - [`pivots`]: a non-repainting zigzag; a pivot is known only at its confirming bar.
//! - [`structure`]: higher/lower highs and lows, the trend they imply and its invalidation price.
//! - [`levels`]: support and resistance zones clustered from confirmed pivots.
//! - [`fib`]: Fibonacci levels of the last legs and where they meet each other or a zone.
//! - [`divergence`]: regular and hidden divergences of oscillators between consecutive pivots.
//! - [`elliott`]: rule checks of an Elliott count somebody else proposes; nothing finds waves.
//! - [`drawing_checks`]: how saved drawings sit against the bars.
//! - [`candles`]: candlestick candidates (engulfing, hammer, doji, stars, inside/outside bars) on the last bars.
//! - [`range`]: the brief of a time range the user selected: its move and the legs between confirmed pivots.
//! - [`features`]: the whole pipeline, [`chart_features`] and [`elliott_check`].
//!
//! Every index is into the bars handed to the analysis (0-based), after bars with a non-finite
//! price were dropped; times are epoch milliseconds. These are descriptions of the past, not
//! forecasts.

pub mod atr;
pub mod candles;
mod cluster;
pub mod divergence;
pub mod drawing_checks;
pub mod elliott;
pub mod features;
pub mod fib;
pub mod label_layout;
pub mod levels;
pub mod pivots;
pub mod range;
mod report;
pub mod structure;
pub mod timeframes;

#[cfg(test)]
mod candle_tests;
#[cfg(test)]
mod lookahead_tests;
#[cfg(test)]
mod range_tests;
#[cfg(test)]
mod tests;

pub use features::{
    ElliottCheckInput, FeaturesInput, FeaturesMeta, FeaturesOptions, IndicatorInput, OutputSeries,
    TimedPoint, chart_features, elliott_check,
};

/// One bar as the analysis reads it. A missing price (a gap in the feed) is tolerated: such a bar
/// is skipped by the detectors that need that price.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FeatureBar {
    pub time_ms: i64,
    /// Only the candlestick candidates read it; a bar without one is skipped by them.
    pub open: Option<f64>,
    pub high: Option<f64>,
    pub low: Option<f64>,
    pub close: Option<f64>,
}

impl FeatureBar {
    pub fn new(time_ms: i64, high: f64, low: f64, close: f64) -> Self {
        Self {
            time_ms,
            open: None,
            high: Some(high),
            low: Some(low),
            close: Some(close),
        }
    }

    /// The same bar with its open price.
    pub fn with_open(mut self, open: f64) -> Self {
        self.open = Some(open);
        self
    }

    /// True when any price this bar carries is NaN or infinite.
    fn has_non_finite(&self) -> bool {
        [self.open, self.high, self.low, self.close]
            .into_iter()
            .flatten()
            .any(|v| !v.is_finite())
    }
}

/// Bars the detectors can use, and for each input position whether it was kept (so indicator
/// series can be cut the same way and stay aligned).
pub(crate) fn drop_non_finite(bars: &[FeatureBar]) -> (Vec<FeatureBar>, Vec<bool>) {
    let keep: Vec<bool> = bars.iter().map(|b| !b.has_non_finite()).collect();
    let kept = bars
        .iter()
        .zip(&keep)
        .filter_map(|(bar, keep)| keep.then_some(*bar))
        .collect();
    (kept, keep)
}
