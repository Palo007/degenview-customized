//! Yahoo Finance: stocks, ETFs, indices, currencies, futures and crypto from the public chart and
//! search endpoints (no key). A market is named as Yahoo names it: `AAPL`, `VOD.L`, `^GSPC`,
//! `EURUSD=X`, `BTC-USD`.
//!
//! The request shapes and retention limits follow the MIT-licensed Yahoo client of OpenChart,
//! Copyright (c) 2026 Longsurf, Inc.

mod parse;
#[cfg(test)]
mod tests;
mod window;

use crate::model::{DataSource, Kline, SessionMode, Timeframe};
use crate::pine::time::trading_session::MarketSessions;
use crate::service::net::http::{self, Retry};
use crate::service::{MarketSource, NAME_SEPARATOR, ProviderError, SearchResult, rank_results};
use std::time::Duration;

const BASE_URL: &str = "https://query1.finance.yahoo.com";
const HEADERS: [(&str, &str); 2] = [
    ("User-Agent", "Mozilla/5.0"),
    ("Accept", "application/json"),
];
/// Extra tries after HTTP 429 or 418, each after a longer pause.
const THROTTLE_RETRIES: u64 = 2;
/// Hits asked of the search.
const SEARCH_HITS: usize = 10;

/// The source the candles and hits are attributed to.
const SOURCE: DataSource = DataSource::Yahoo;

pub struct Yahoo;

pub const YAHOO: Yahoo = Yahoo;

impl MarketSource for Yahoo {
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
            .map(|(bars, _)| bars)
    }

    fn fetch_klines_session(
        &self,
        symbol: &str,
        timeframe: Timeframe,
        limit: u32,
        mode: SessionMode,
    ) -> Result<(Vec<Kline>, Option<MarketSessions>), ProviderError> {
        let mode = crate::service::effective_mode(timeframe, mode);
        let (bars, sessions) = fetch_back(
            symbol,
            timeframe,
            0,
            crate::service::now_ms(),
            limit as usize,
            mode,
        )?;
        if bars.is_empty() {
            return Err(ProviderError::other(format!(
                "Yahoo Finance has no {timeframe} candles for {symbol}."
            )));
        }
        Ok((bars, crate::service::reported_sessions(mode, sessions)))
    }

    fn fetch_klines_range(
        &self,
        symbol: &str,
        timeframe: Timeframe,
        start_ms: i64,
        end_ms: i64,
        max: usize,
    ) -> Result<Vec<Kline>, ProviderError> {
        fetch_back(
            symbol,
            timeframe,
            start_ms,
            end_ms,
            max,
            SessionMode::Regular,
        )
        .map(|(bars, _)| bars)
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
        let (bars, sessions) = fetch_back(symbol, timeframe, start_ms, end_ms, max, mode)?;
        Ok((bars, crate::service::reported_sessions(mode, sessions)))
    }

    fn search_tickers(&self, query: &str) -> Result<Vec<SearchResult>, ProviderError> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let url = format!(
            "{BASE_URL}/v1/finance/search?q={}&quotesCount={SEARCH_HITS}&newsCount=0",
            crate::model::webhook::policy::url_encode(query)
        );
        let mut hits = parse::parse_search(&get(&url)?)?;
        if hits.is_empty() {
            hits = exact_symbol(query)?;
        }
        let results = hits
            .into_iter()
            .map(|hit| {
                let name = if hit.name.is_empty() {
                    hit.symbol.clone()
                } else {
                    format!("{}{NAME_SEPARATOR}{}", hit.symbol, hit.name)
                };
                SearchResult::new(SOURCE, name, hit.symbol)
            })
            .collect();
        Ok(rank_results(results, query))
    }
}

/// A query Yahoo's search does not know may still be a ticker its chart serves (an index, a
/// currency pair): confirmed with the last week of daily candles.
fn exact_symbol(query: &str) -> Result<Vec<parse::Hit>, ProviderError> {
    if query.len() > 24 || query.contains(char::is_whitespace) {
        return Ok(Vec::new());
    }
    let symbol = query.to_uppercase();
    let now = crate::service::now_ms();
    let found = match fetch_window(
        &symbol,
        Timeframe::DAY_1,
        now - 7 * window::DAY_MS,
        now,
        SessionMode::Regular,
    ) {
        Ok((bars, _)) => !bars.is_empty(),
        Err(ProviderError::Other(_)) => false,
        Err(error) => return Err(error),
    };
    Ok(found
        .then(|| parse::Hit {
            symbol,
            name: String::new(),
        })
        .into_iter()
        .collect())
}

/// The newest `max` bars of `timeframe` that open in `[start_ms, end_ms)`, oldest first, paged
/// back in windows to the start or to what Yahoo still keeps of that length. The session windows
/// are the first ones an answer reported.
fn fetch_back(
    symbol: &str,
    timeframe: Timeframe,
    start_ms: i64,
    end_ms: i64,
    max: usize,
    mode: SessionMode,
) -> Result<(Vec<Kline>, Option<MarketSessions>), ProviderError> {
    if window::token(timeframe).is_none() {
        return Err(ProviderError::unsupported(SOURCE, timeframe));
    }
    let oldest = window::retention_ms(timeframe)
        .map_or(0, |kept| crate::service::now_ms() - kept)
        .max(start_ms)
        .max(0);
    let mut sessions = None;
    let bars = window::page_back(
        oldest,
        end_ms,
        window::window_ms(timeframe, max),
        max,
        |from, to| {
            let (bars, found) = fetch_window(symbol, timeframe, from, to, mode)?;
            if sessions.is_none() {
                sessions = found;
            }
            Ok(bars)
        },
    )?;
    Ok((bars, sessions))
}

/// The chart URL of one window. `includePrePost` follows the mode.
fn chart_url(symbol: &str, token: &str, period1: i64, period2: i64, mode: SessionMode) -> String {
    let extended = mode == SessionMode::Extended;
    format!(
        "{BASE_URL}/v8/finance/chart/{}?interval={token}&includePrePost={extended}&period1={period1}&period2={period2}",
        crate::model::webhook::policy::url_encode(symbol)
    )
}

/// One chart request: the bars that open in `[from_ms, to_ms)`, none when Yahoo has nothing there,
/// and the session windows its answer reports.
fn fetch_window(
    symbol: &str,
    timeframe: Timeframe,
    from_ms: i64,
    to_ms: i64,
    mode: SessionMode,
) -> Result<(Vec<Kline>, Option<MarketSessions>), ProviderError> {
    let token = window::token(timeframe).ok_or(ProviderError::unsupported(SOURCE, timeframe))?;
    let (period1, period2) = window::period_secs(timeframe, from_ms, to_ms);
    let url = chart_url(symbol, token, period1, period2, mode);
    match get(&url) {
        Ok(body) => parse::parse_chart_sessions(&body, timeframe),
        // A window before the market's first bar is answered as a bad request.
        Err(ProviderError::Network(http::Error::Status(400))) => Ok((Vec::new(), None)),
        Err(ProviderError::Network(http::Error::Status(404))) => Err(ProviderError::other(
            "Yahoo Finance does not list this symbol.",
        )),
        Err(error) => Err(error),
    }
}

/// A GET that waits and asks again, a bounded number of times, when Yahoo throttles (429, 418).
fn get(url: &str) -> Result<String, ProviderError> {
    let mut attempt = 0;
    loop {
        match http::get_text(url, &HEADERS, Retry::Transient) {
            Err(http::Error::Status(429 | 418)) if attempt < THROTTLE_RETRIES => {
                attempt += 1;
                std::thread::sleep(Duration::from_millis(600 * attempt));
            }
            other => return other.map_err(ProviderError::from),
        }
    }
}
