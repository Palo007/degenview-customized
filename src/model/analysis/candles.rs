//! Candlestick candidates on the newest bars: shapes a trader names, found by fixed rules.
//!
//! A hit says the last bars have that shape, never that price will turn. Each rule reads only
//! the bar and the bars before it. Thresholds are fractions of a bar's high-low range:
//!
//! - doji: body at most [`DOJI_BODY`] of the range.
//! - hammer (bullish) and shooting star (bearish): body above [`DOJI_BODY`], the long shadow at
//!   least [`LONG_SHADOW`] times the body, the other shadow at most [`SHORT_SHADOW`] of the
//!   range, after a fall (hammer) or rise (star): the previous close against the close
//!   [`TREND_LOOKBACK`] bars earlier.
//! - engulfing: the body opposes the previous body, is larger, and spans it from open to close.
//! - morning and evening star: a long first body (at least [`LONG_BODY`]), a small middle body (at
//!   most [`SMALL_BODY`] of its range), then a body of the first one's opposite colour closing
//!   past the first body's midpoint.
//! - inside bar: high and low strictly inside the previous bar's. Outside bar: strictly outside.
//!
//! A bar without open, high, low or close, or with no range, matches nothing.

use super::FeatureBar;

/// Bars scanned, counted from the newest.
pub const PATTERN_BARS: usize = 20;
/// Rows kept in the table, the newest ones.
pub const MAX_PATTERNS: usize = 20;
/// A doji's body is at most this fraction of its range.
pub const DOJI_BODY: f64 = 0.1;
/// A hammer's or star's long shadow is at least this many bodies.
pub const LONG_SHADOW: f64 = 2.0;
/// A hammer's or star's other shadow is at most this fraction of the range.
pub const SHORT_SHADOW: f64 = 0.1;
/// Bars back (from the one before the signal bar) that the prior move is measured against.
pub const TREND_LOOKBACK: usize = 3;
/// A star pattern's first body is at least this fraction of its range.
pub const LONG_BODY: f64 = 0.5;
/// A star pattern's middle body is at most this fraction of its range.
pub const SMALL_BODY: f64 = 0.3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Bullish,
    Bearish,
    Neutral,
}

impl Side {
    pub fn as_str(self) -> &'static str {
        match self {
            Side::Bullish => "bullish",
            Side::Bearish => "bearish",
            Side::Neutral => "neutral",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pattern {
    BullishEngulfing,
    BearishEngulfing,
    Hammer,
    ShootingStar,
    Doji,
    MorningStar,
    EveningStar,
    InsideBar,
    OutsideBar,
}

impl Pattern {
    pub fn name(self) -> &'static str {
        match self {
            Pattern::BullishEngulfing => "bullish_engulfing",
            Pattern::BearishEngulfing => "bearish_engulfing",
            Pattern::Hammer => "hammer",
            Pattern::ShootingStar => "shooting_star",
            Pattern::Doji => "doji",
            Pattern::MorningStar => "morning_star",
            Pattern::EveningStar => "evening_star",
            Pattern::InsideBar => "inside_bar",
            Pattern::OutsideBar => "outside_bar",
        }
    }

    pub fn side(self) -> Side {
        match self {
            Pattern::BullishEngulfing | Pattern::Hammer | Pattern::MorningStar => Side::Bullish,
            Pattern::BearishEngulfing | Pattern::ShootingStar | Pattern::EveningStar => {
                Side::Bearish
            }
            Pattern::Doji | Pattern::InsideBar | Pattern::OutsideBar => Side::Neutral,
        }
    }
}

/// A pattern whose last bar is `index`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Candidate {
    pub index: usize,
    pub pattern: Pattern,
}

/// A bar with every price present and a range.
#[derive(Clone, Copy)]
struct Ohlc {
    open: f64,
    high: f64,
    low: f64,
    close: f64,
}

impl Ohlc {
    fn of(bar: &FeatureBar) -> Option<Self> {
        let ohlc = Self {
            open: bar.open?,
            high: bar.high?,
            low: bar.low?,
            close: bar.close?,
        };
        (ohlc.range() > 0.0).then_some(ohlc)
    }

    fn range(self) -> f64 {
        self.high - self.low
    }

    fn body(self) -> f64 {
        (self.close - self.open).abs()
    }

    fn bullish(self) -> bool {
        self.close > self.open
    }

    fn bearish(self) -> bool {
        self.close < self.open
    }

    fn upper_shadow(self) -> f64 {
        self.high - self.open.max(self.close)
    }

    fn lower_shadow(self) -> f64 {
        self.open.min(self.close) - self.low
    }

    fn mid_body(self) -> f64 {
        (self.open + self.close) / 2.0
    }

    fn doji(self) -> bool {
        self.body() <= DOJI_BODY * self.range()
    }
}

/// The patterns whose last bar is among the newest [`PATTERN_BARS`] of `bars`, oldest first.
pub fn detect(bars: &[FeatureBar]) -> Vec<Candidate> {
    let first = bars.len().saturating_sub(PATTERN_BARS);
    (first..bars.len())
        .flat_map(|index| {
            patterns_at(bars, index)
                .into_iter()
                .map(move |pattern| Candidate { index, pattern })
        })
        .collect()
}

/// The patterns whose last bar is `bars[index]`; reads that bar and earlier ones only.
pub fn patterns_at(bars: &[FeatureBar], index: usize) -> Vec<Pattern> {
    let Some(cur) = bars.get(index).and_then(Ohlc::of) else {
        return Vec::new();
    };
    let at = |back: usize| index.checked_sub(back).and_then(|i| Ohlc::of(&bars[i]));
    let prev = at(1);
    let mut found = Vec::new();
    if cur.doji() {
        found.push(Pattern::Doji);
    }
    if let Some(prev) = prev {
        if prev.bearish()
            && cur.bullish()
            && cur.body() > prev.body()
            && cur.open <= prev.close
            && cur.close >= prev.open
        {
            found.push(Pattern::BullishEngulfing);
        }
        if prev.bullish()
            && cur.bearish()
            && cur.body() > prev.body()
            && cur.open >= prev.close
            && cur.close <= prev.open
        {
            found.push(Pattern::BearishEngulfing);
        }
        if cur.high < prev.high && cur.low > prev.low {
            found.push(Pattern::InsideBar);
        }
        if cur.high > prev.high && cur.low < prev.low {
            found.push(Pattern::OutsideBar);
        }
    }
    let shape_ok = |long: f64, short: f64| {
        !cur.doji() && long >= LONG_SHADOW * cur.body() && short <= SHORT_SHADOW * cur.range()
    };
    let before = |back: usize| index.checked_sub(back).and_then(|i| bars[i].close);
    let moved = before(1)
        .zip(before(1 + TREND_LOOKBACK))
        .map(|(a, b)| a - b);
    if shape_ok(cur.lower_shadow(), cur.upper_shadow()) && moved.is_some_and(|m| m < 0.0) {
        found.push(Pattern::Hammer);
    }
    if shape_ok(cur.upper_shadow(), cur.lower_shadow()) && moved.is_some_and(|m| m > 0.0) {
        found.push(Pattern::ShootingStar);
    }
    if let (Some(first), Some(middle)) = (at(2), prev) {
        let long_first = first.body() >= LONG_BODY * first.range();
        let small_middle = middle.body() <= SMALL_BODY * middle.range();
        if long_first && small_middle {
            if first.bearish() && cur.bullish() && cur.close > first.mid_body() {
                found.push(Pattern::MorningStar);
            }
            if first.bullish() && cur.bearish() && cur.close < first.mid_body() {
                found.push(Pattern::EveningStar);
            }
        }
    }
    found
}
