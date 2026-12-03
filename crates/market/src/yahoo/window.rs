//! Which candles Yahoo serves, and how far back and how wide one request may reach. Pure
//! arithmetic over timeframes; no I/O.

use crate::error::ProviderError;
use degenview_market_core::market::bucket;
use degenview_market_core::{Kline, TimeUnit, Timeframe};

pub(super) const DAY_MS: i64 = 86_400_000;
/// The most requests one fetch makes, whatever the windows hold.
const MAX_REQUESTS: usize = 60;
/// Windows in a row that may answer nothing before the history is taken to have ended.
const MAX_EMPTY_WINDOWS: usize = 2;

/// The `interval` Yahoo's chart API takes for a length it serves natively.
pub(super) fn token(timeframe: Timeframe) -> Option<&'static str> {
    match (timeframe.unit(), timeframe.count()) {
        (TimeUnit::Minute, 1) => Some("1m"),
        (TimeUnit::Minute, 5) => Some("5m"),
        (TimeUnit::Minute, 15) => Some("15m"),
        (TimeUnit::Minute, 30) => Some("30m"),
        (TimeUnit::Hour, 1) => Some("60m"),
        (TimeUnit::Day, 1) => Some("1d"),
        (TimeUnit::Week, 1) => Some("1wk"),
        (TimeUnit::Month, 1) => Some("1mo"),
        _ => None,
    }
}

/// How far back from now Yahoo keeps candles of `timeframe`; `None` for days and longer.
pub(super) fn retention_ms(timeframe: Timeframe) -> Option<i64> {
    match (timeframe.unit(), timeframe.count()) {
        (TimeUnit::Minute, 1) => Some(30 * DAY_MS),
        (TimeUnit::Minute, _) => Some(59 * DAY_MS),
        (TimeUnit::Hour, _) => Some(729 * DAY_MS),
        _ => None,
    }
}

/// The widest span one request may ask for.
fn max_window_ms(timeframe: Timeframe) -> i64 {
    match timeframe.unit() {
        TimeUnit::Second | TimeUnit::Minute if timeframe.count() == 1 => 7 * DAY_MS,
        TimeUnit::Second | TimeUnit::Minute => 59 * DAY_MS,
        TimeUnit::Hour => 729 * DAY_MS,
        TimeUnit::Day => 7_300 * DAY_MS,
        TimeUnit::Week | TimeUnit::Month => 36_500 * DAY_MS,
    }
}

/// Wall-clock time per bar's worth of data: markets are open part of the day and five days of
/// seven, so a request must reach further back than the bars alone span.
fn gap_factor(timeframe: Timeframe) -> f64 {
    match timeframe.unit() {
        TimeUnit::Second | TimeUnit::Minute | TimeUnit::Hour => 6.0,
        TimeUnit::Day => 1.6,
        TimeUnit::Week | TimeUnit::Month => 1.2,
    }
}

/// The span to ask for to get `requested` bars: wide enough to hold them through weekends and
/// holidays (at least a week, so a short tail refresh still reaches the last session), never wider
/// than Yahoo allows.
pub(super) fn window_ms(timeframe: Timeframe, requested: usize) -> i64 {
    let span =
        (timeframe.nominal_ms() as f64 * requested.max(1) as f64 * gap_factor(timeframe)) as i64;
    let shortest = if timeframe.is_intraday() {
        7 * DAY_MS
    } else {
        (2 * timeframe.nominal_ms()).max(14 * DAY_MS)
    };
    span.clamp(shortest, max_window_ms(timeframe).max(shortest))
}

/// `period1` and `period2`, in seconds, for bars that open in `[start_ms, end_ms)`. Both edges are
/// read past and the bars filtered by their time afterwards: a daily bar is stamped at its
/// exchange's open, and weekly bars start on the weekday of `period1`, so that must be a Monday.
pub(super) fn period_secs(timeframe: Timeframe, start_ms: i64, end_ms: i64) -> (i64, i64) {
    let (start, end) = match timeframe.unit() {
        TimeUnit::Second | TimeUnit::Minute | TimeUnit::Hour => (start_ms, end_ms),
        TimeUnit::Day => (start_ms - DAY_MS, end_ms + 2 * DAY_MS),
        TimeUnit::Week => (bucket::bucket_start_ms(Timeframe::WEEK_1, start_ms), end_ms),
        TimeUnit::Month => (
            bucket::bucket_start_ms(Timeframe::MONTH_1, start_ms),
            end_ms,
        ),
    };
    (start.div_euclid(1_000), end.div_euclid(1_000))
}

/// Where Yahoo's bar stamped `stamp_ms` opens. Intraday bars are stamped at their start. A day,
/// week or month is stamped at its exchange's open, so the exchange's local date (`offset_ms`
/// from UTC) names it, and it opens where this app cuts that bucket.
pub(super) fn open_ms(timeframe: Timeframe, stamp_ms: i64, offset_ms: i64) -> i64 {
    if timeframe.is_intraday() {
        stamp_ms
    } else {
        bucket::bucket_start_ms(timeframe, stamp_ms + offset_ms)
    }
}

/// A millisecond before the next bar opens.
pub(super) fn close_ms(timeframe: Timeframe, open_ms: i64) -> i64 {
    if timeframe.is_intraday() {
        open_ms + timeframe.nominal_ms() - 1
    } else {
        bucket::next_bucket_start_ms(timeframe, open_ms) - 1
    }
}

/// The newest `max` bars that open in `[start_ms, end_ms)`, oldest first, read in windows of
/// `window_ms` from `end_ms` backwards. `fetch(from, to)` answers the bars that open in
/// `[from, to)`. An empty window is a holiday run or the market's start: two in a row end it.
pub(super) fn page_back(
    start_ms: i64,
    end_ms: i64,
    window_ms: i64,
    max: usize,
    mut fetch: impl FnMut(i64, i64) -> Result<Vec<Kline>, ProviderError>,
) -> Result<Vec<Kline>, ProviderError> {
    let mut bars: Vec<Kline> = Vec::new();
    let mut to = end_ms;
    let mut empty = 0;
    for _ in 0..MAX_REQUESTS {
        if bars.len() >= max || to <= start_ms {
            break;
        }
        let from = (to - window_ms).max(start_ms);
        let batch: Vec<Kline> = fetch(from, to)?
            .into_iter()
            .filter(|bar| bar.open_time >= from && bar.open_time < to)
            .collect();
        if batch.is_empty() {
            empty += 1;
            if empty >= MAX_EMPTY_WINDOWS {
                break;
            }
        } else {
            empty = 0;
            bars.splice(0..0, batch);
        }
        to = from;
    }
    if bars.len() > max {
        bars.drain(..bars.len() - max);
    }
    Ok(bars)
}
