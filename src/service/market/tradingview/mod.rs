//! TradingView's anonymous market data: stocks, indices, futures, forex and crypto by
//! `EXCHANGE:SYMBOL` (`NASDAQ:AAPL`, `BINANCE:BTCUSDT`). The protocol is unofficial: one WebSocket
//! per history read (`client`), one HTTPS GET per search (`search`). See
//! `docs/degenview-tradingview-source.md`.
//!
//! The source serves nine candle lengths itself (`resolution`); any other length is folded by the
//! caller from those, never substituted by a nearby one.

mod client;
pub(crate) mod protocol;
mod search;
#[cfg(test)]
mod tests;

use crate::model::market::bucket::next_bucket_start_ms;
use crate::model::market::derivative::{self, Derivative};
use crate::model::{DataSource, Kline, SessionMode, TimeUnit, Timeframe};
use crate::pine::time::trading_session::MarketSessions;
use crate::service::{MarketSource, ProviderError, SearchResult};
use client::Series;
use protocol::Candle;

pub use client::ANONYMOUS_MAX_BARS;
pub(crate) use client::Series as LiveSeries;
pub(crate) use client::{DATA_HOST, DATA_URL, ORIGIN, USER_AGENT, opening_frames};
pub(crate) use protocol::heartbeat_reply;

pub struct TradingView;

pub const TRADINGVIEW: TradingView = TradingView;

/// What a search hit is tagged with.
const SEARCH_SOURCE: DataSource = DataSource::TradingView;

/// The candle lengths TradingView serves itself, with their resolution tokens.
pub const NATIVE_RESOLUTIONS: [(Timeframe, &str); 9] = [
    (Timeframe::MINUTE_1, "1"),
    (Timeframe::MINUTE_5, "5"),
    (Timeframe::MINUTE_15, "15"),
    (Timeframe::MINUTE_30, "30"),
    (Timeframe::HOUR_1, "60"),
    (Timeframe::HOUR_4, "240"),
    (Timeframe::DAY_1, "D"),
    (Timeframe::WEEK_1, "W"),
    (Timeframe::MONTH_1, "M"),
];

/// TradingView's token for a candle length it serves itself.
pub fn resolution(timeframe: Timeframe) -> Option<&'static str> {
    NATIVE_RESOLUTIONS
        .iter()
        .find(|(native, _)| *native == timeframe)
        .map(|(_, token)| *token)
}

fn series(
    symbol: &str,
    timeframe: Timeframe,
    session: SessionMode,
) -> Result<Series<'_>, ProviderError> {
    let resolution =
        resolution(timeframe).ok_or(ProviderError::unsupported(SEARCH_SOURCE, timeframe))?;
    Ok(Series {
        symbol,
        resolution,
        adjustment: "splits",
        session,
    })
}

/// The `Kline` of a decoded candle; a missing volume (an index) is zero.
pub(crate) fn kline(candle: &Candle, timeframe: Timeframe) -> Kline {
    let close_time = match timeframe.unit() {
        // Hours of an exchange do not line up with UTC buckets: take the nominal length.
        TimeUnit::Minute | TimeUnit::Hour => candle.open_time_ms + timeframe.nominal_ms() - 1,
        _ => next_bucket_start_ms(timeframe, candle.open_time_ms) - 1,
    };
    Kline {
        open_time: candle.open_time_ms,
        close_time,
        open: candle.open,
        high: candle.high,
        low: candle.low,
        close: candle.close,
        volume: candle.volume.unwrap_or(0.0),
    }
}

fn klines(candles: &[Candle], timeframe: Timeframe) -> Vec<Kline> {
    candles
        .iter()
        .map(|candle| kline(candle, timeframe))
        .collect()
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as i64)
}

impl MarketSource for TradingView {
    fn serves_ranges(&self) -> bool {
        true
    }

    fn fetch_klines(
        &self,
        symbol: &str,
        timeframe: Timeframe,
        limit: u32,
    ) -> Result<Vec<Kline>, ProviderError> {
        self.fetch_klines_session(symbol, timeframe, limit, SessionMode::Regular)
            .map(|(klines, _)| klines)
    }

    fn fetch_klines_session(
        &self,
        symbol: &str,
        timeframe: Timeframe,
        limit: u32,
        mode: SessionMode,
    ) -> Result<(Vec<Kline>, Option<MarketSessions>), ProviderError> {
        let mode = crate::service::effective_mode(timeframe, mode);
        let series = series(symbol, timeframe, mode)?;
        let count = (limit as usize).clamp(1, ANONYMOUS_MAX_BARS);
        let (candles, sessions) = client::history(&series, None, count, timeframe.nominal_ms())?;
        if candles.is_empty() {
            return Err(ProviderError::other(format!(
                "TradingView has no candles for {symbol}."
            )));
        }
        Ok((
            klines(&candles, timeframe),
            crate::service::reported_sessions(mode, sessions),
        ))
    }

    fn fetch_klines_range(
        &self,
        symbol: &str,
        timeframe: Timeframe,
        start_ms: i64,
        end_ms: i64,
        max: usize,
    ) -> Result<Vec<Kline>, ProviderError> {
        self.fetch_klines_range_session(
            symbol,
            timeframe,
            start_ms,
            end_ms,
            max,
            SessionMode::Regular,
        )
        .map(|(klines, _)| klines)
    }

    fn fetch_klines_range_session(
        &self,
        symbol: &str,
        timeframe: Timeframe,
        start_ms: i64,
        end_ms: i64,
        max: usize,
        mode: SessionMode,
    ) -> Result<(Vec<Kline>, Option<MarketSessions>), ProviderError> {
        let mode = crate::service::effective_mode(timeframe, mode);
        let series = series(symbol, timeframe, mode)?;
        let end_ms = end_ms.min(now_ms());
        if end_ms <= start_ms || max == 0 {
            return Ok((Vec::new(), None));
        }
        let count = max.min(ANONYMOUS_MAX_BARS);
        let (candles, sessions) = client::history(
            &series,
            Some((start_ms, end_ms)),
            count,
            timeframe.nominal_ms(),
        )?;
        Ok((
            klines(&candles, timeframe),
            crate::service::reported_sessions(mode, sessions),
        ))
    }

    fn search_tickers(&self, query: &str) -> Result<Vec<SearchResult>, ProviderError> {
        Ok(search::search(query)?
            .into_iter()
            .map(|listing| search_result(&listing))
            .collect())
    }
}

/// A hit as the picker shows it: `AAPL — Apple Inc.` for `NASDAQ:AAPL`.
fn search_result(listing: &search::Listing) -> SearchResult {
    let full_symbol = listing.full_symbol();
    let derivative = derivative::of(SEARCH_SOURCE, &full_symbol);
    let mut description = listing.description.clone();
    // A few venues call their swap a "linear futures contract": the row must still say perpetual.
    if derivative == Some(Derivative::Perpetual)
        && !description.to_lowercase().contains("perpetual")
    {
        let name = description.trim().to_owned();
        description = if name.is_empty() {
            "Perpetual".to_owned()
        } else {
            format!("{name} · Perpetual")
        };
    }
    let label = if description.is_empty() {
        listing.symbol.clone()
    } else {
        format!(
            "{}{}{}",
            listing.symbol,
            crate::service::NAME_SEPARATOR,
            description
        )
    };
    let mut result = SearchResult::new(SEARCH_SOURCE, label, full_symbol.clone());
    // The asset lets "btc" rank a perpetual with the spot markets of bitcoin.
    if derivative.is_some()
        && let Some(base) = derivative::base_asset(&full_symbol, listing.currency.as_deref())
    {
        result.base = Some(base);
    }
    result
}
