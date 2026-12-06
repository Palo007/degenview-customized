//! TradingView's anonymous market data: stocks, indices, futures, forex and crypto by
//! `EXCHANGE:SYMBOL` (`NASDAQ:AAPL`, `BINANCE:BTCUSDT`). The protocol is unofficial: one WebSocket
//! per history read (`client`), one HTTPS GET per search (`search`). See
//! `docs/degenview-tradingview-source.md`.
//!
//! The source serves nine candle lengths itself (`resolution`); any other length is folded by the
//! caller from those, never substituted by a nearby one.

mod client;
pub(crate) mod live;
pub(crate) mod protocol;
mod search;
#[cfg(test)]
mod tests;

use crate::pine::time::trading_session::MarketSessions;
use client::Series;
use degenview_market::error::{ErrorKind, ProviderError};
use degenview_market::venue::candles::{CandleRequest, Span};
use degenview_market::venue::search::SearchResult;
use degenview_market_core::market::bucket::next_bucket_start_ms;
use degenview_market_core::market::derivative::{self, Derivative};
use degenview_market_core::market::session_mode::SessionMode;
use degenview_market_core::{DataSource, Kline, TimeUnit, Timeframe};
use protocol::Candle;

pub use client::ANONYMOUS_MAX_BARS;
pub(crate) use client::Series as LiveSeries;
pub(crate) use client::{DATA_HOST, DATA_URL, ORIGIN, USER_AGENT, opening_frames};
pub(crate) use protocol::heartbeat_reply;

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

/// The newest `count` candles (`Span::Latest`) or the ones between two instants (`Span::Between`) of
/// the market `request` names, and the trading hours TradingView reports for it (`None` when it
/// reports none or Extended was asked and the market has no hours outside the regular session).
/// Oldest first.
pub fn fetch(
    request: &CandleRequest<'_>,
    mode: SessionMode,
) -> Result<(Vec<Kline>, Option<MarketSessions>), ProviderError> {
    let symbol = request.symbol.as_str();
    let timeframe = request.timeframe;
    let mode = crate::service::effective_mode(timeframe, mode);
    let series = series(symbol, timeframe, mode)?;
    match request.span {
        Span::Latest(limit) => {
            let count = limit.clamp(1, ANONYMOUS_MAX_BARS);
            let (candles, sessions) =
                client::history(&series, None, count, timeframe.nominal_ms())?;
            if candles.is_empty() {
                return Err(ProviderError::new(SEARCH_SOURCE, ErrorKind::NoData));
            }
            Ok((
                klines(&candles, timeframe),
                crate::service::reported_sessions(mode, sessions),
            ))
        }
        Span::Between {
            start_ms,
            end_ms,
            max,
        } => {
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
    }
}

/// The markets TradingView lists for `query`, best first.
pub fn search(query: &str) -> Result<Vec<SearchResult>, ProviderError> {
    let listings = search::search(query)?;
    // Each hit brings its artwork: the picker and the watchlist draw it with no second request.
    for listing in &listings {
        if let Some(logoid) = &listing.logo {
            crate::service::image::icon::remember(
                SEARCH_SOURCE,
                &listing.full_symbol(),
                &search::logo_url(logoid),
            );
        }
    }
    Ok(listings.iter().map(search_result).collect())
}

/// TradingView's artwork for `full_symbol` (`BYBIT:BTCUSD.P`, `NYMEX:CL1!`): the hit that is
/// that market, else the first hit on that exchange (a continuous future's family).
pub fn logo_for(full_symbol: &str) -> Result<Option<String>, ProviderError> {
    let listings = search::search(full_symbol)?;
    let exchange = full_symbol
        .split_once(':')
        .map_or("", |(exchange, _)| exchange);
    let found = listings
        .iter()
        .find(|listing| listing.full_symbol().eq_ignore_ascii_case(full_symbol))
        .or_else(|| {
            listings
                .iter()
                .find(|listing| listing.exchange.eq_ignore_ascii_case(exchange))
        });
    Ok(found
        .and_then(|listing| listing.logo.as_deref())
        .map(search::logo_url))
}

/// TradingView's artwork for the stock or fund `ticker` (`AAPL`), when a listing has exactly
/// that ticker.
pub fn stock_logo(ticker: &str) -> Result<Option<String>, ProviderError> {
    let ticker = ticker.trim();
    if ticker.is_empty() || ticker.contains(':') {
        return Ok(None);
    }
    Ok(search::search(ticker)?
        .iter()
        .filter(|listing| listing.symbol.eq_ignore_ascii_case(ticker))
        .filter(|listing| matches!(listing.kind.as_str(), "stock" | "fund" | "dr" | "index"))
        .find_map(|listing| listing.logo.as_deref())
        .map(search::logo_url))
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
            degenview_market::venue::search::NAME_SEPARATOR,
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
