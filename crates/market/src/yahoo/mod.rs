//! Yahoo Finance: stocks, ETFs, indices, currencies, futures and crypto from the public chart and
//! search endpoints (no key). A market is named as Yahoo names it: `AAPL`, `VOD.L`, `^GSPC`,
//! `EURUSD=X`, `BTC-USD`.
//!
//! The request shapes and retention limits follow the MIT-licensed Yahoo client of OpenChart,
//! Copyright (c) 2026 Longsurf, Inc.
//!
//! Its concerns are beside this file: `window` (which lengths Yahoo serves, how far back and how
//! wide a request may reach) and `parse` (its answers as candles, session hours and search hits).

mod parse;
mod quotes;
#[cfg(test)]
mod tests;
mod window;

use crate::candles::plan;
use crate::error::{ErrorKind, ProviderError};
use crate::ports::clock::Clock;
use crate::ports::context::MarketContext;
use crate::ports::http::{self, Http, Request, Retry};
use crate::url::encode_component;
use crate::venue::Venue;
use crate::venue::candles::{CandleRequest, CandleSource, Candles, Span};
use crate::venue::info::{Caching, VenueInfo};
use crate::venue::quotes::QuoteSource;
use crate::venue::search::{Cut, Found, NAME_SEPARATOR, SearchResult, SymbolSearch};
use degenview_market_core::{DataSource, Kline, Timeframe};
use std::sync::Arc;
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

/// The trading hours a chart answer reports, as the app's session windows are written: `zone` is
/// an IANA name, the others are `HHMM-HHMM:23456` in the exchange's local time. The app turns
/// them into its own session type.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SessionWindows {
    pub zone: String,
    pub regular: String,
    pub pre: Option<String>,
    pub post: Option<String>,
}

impl SessionWindows {
    /// Whether the answer reports any hours outside the regular session.
    pub fn has_extended_hours(&self) -> bool {
        self.pre.is_some() || self.post.is_some()
    }
}

pub struct Yahoo {
    http: Arc<dyn Http>,
    clock: Arc<dyn Clock>,
}

impl Yahoo {
    pub fn new(context: &MarketContext) -> Self {
        Self {
            http: context.http.clone(),
            clock: context.clock.clone(),
        }
    }

    /// The candles `request` names, and the session windows the first answer reported. With
    /// `extended`, the bars of the pre- and post-market are asked for too; candles of a day or
    /// longer are always the regular session. Hours are reported either way: the caller drops them
    /// when an extended request found none outside the regular session.
    pub fn fetch_with_sessions(
        &self,
        request: &CandleRequest<'_>,
        extended: bool,
    ) -> Result<(Vec<Kline>, Option<SessionWindows>), ProviderError> {
        let CandleRequest {
            symbol,
            timeframe,
            span,
        } = *request;
        let plan = plan(SOURCE, timeframe)?;
        let extended = extended && timeframe.nominal_ms() < Timeframe::DAY_1.nominal_ms();
        let requested = plan.base_count(span.count());
        match span {
            Span::Latest(count) => {
                let (bars, sessions) = self.fetch_back(
                    symbol.as_str(),
                    plan.base(),
                    0,
                    self.clock.now_ms(),
                    requested,
                    extended,
                )?;
                if bars.is_empty() {
                    return Err(ProviderError::new(SOURCE, ErrorKind::NoData));
                }
                Ok((plan.shape(bars, requested, count), sessions))
            }
            Span::Between {
                start_ms,
                end_ms,
                max,
            } => {
                let (bars, sessions) = self.fetch_back(
                    symbol.as_str(),
                    plan.base(),
                    start_ms,
                    end_ms,
                    requested,
                    extended,
                )?;
                let bars = if start_ms > 0 {
                    plan.shape_since(bars, requested, start_ms, max)
                } else {
                    plan.shape(bars, requested, max)
                };
                Ok((bars, sessions))
            }
        }
    }

    /// The newest `max` bars of `timeframe` that open in `[start_ms, end_ms)`, oldest first, paged
    /// back in windows to the start or to what Yahoo still keeps of that length. The session
    /// windows are the first ones an answer reported.
    fn fetch_back(
        &self,
        symbol: &str,
        timeframe: Timeframe,
        start_ms: i64,
        end_ms: i64,
        max: usize,
        extended: bool,
    ) -> Result<(Vec<Kline>, Option<SessionWindows>), ProviderError> {
        if window::token(timeframe).is_none() {
            return Err(ProviderError::unsupported(SOURCE, timeframe));
        }
        let oldest = window::retention_ms(timeframe)
            .map_or(0, |kept| self.clock.now_ms() - kept)
            .max(start_ms)
            .max(0);
        let mut sessions = None;
        let bars = window::page_back(
            oldest,
            end_ms,
            window::window_ms(timeframe, max),
            max,
            |from, to| {
                let (bars, found) = self.fetch_window(symbol, timeframe, from, to, extended)?;
                if sessions.is_none() {
                    sessions = found;
                }
                Ok(bars)
            },
        )?;
        Ok((bars, sessions))
    }

    /// One chart request: the bars that open in `[from_ms, to_ms)`, none when Yahoo has nothing
    /// there, and the session windows its answer reports.
    fn fetch_window(
        &self,
        symbol: &str,
        timeframe: Timeframe,
        from_ms: i64,
        to_ms: i64,
        extended: bool,
    ) -> Result<(Vec<Kline>, Option<SessionWindows>), ProviderError> {
        let token =
            window::token(timeframe).ok_or(ProviderError::unsupported(SOURCE, timeframe))?;
        let (period1, period2) = window::period_secs(timeframe, from_ms, to_ms);
        let url = chart_url(symbol, token, period1, period2, extended);
        match self.get(&url) {
            Ok(body) => parse::parse_chart_sessions(&body, timeframe),
            // A window before the market's first bar is answered as a bad request.
            Err(http::Error::Status(400)) => Ok((Vec::new(), None)),
            Err(http::Error::Status(404)) => {
                Err(ProviderError::new(SOURCE, ErrorKind::UnknownSymbol))
            }
            Err(error) => Err(ProviderError::http(SOURCE, error)),
        }
    }

    /// A GET that waits and asks again, a bounded number of times, when Yahoo throttles (429, 418).
    fn get(&self, url: &str) -> Result<String, http::Error> {
        let mut attempt = 0;
        loop {
            match self
                .http
                .get(&Request::get(url).headers(&HEADERS).retry(Retry::Transient))
            {
                Err(http::Error::Status(429 | 418)) if attempt < THROTTLE_RETRIES => {
                    attempt += 1;
                    std::thread::sleep(Duration::from_millis(600 * attempt));
                }
                other => return other,
            }
        }
    }

    /// A query Yahoo's search does not know may still be a ticker its chart serves (an index, a
    /// currency pair): confirmed with the last week of daily candles.
    fn exact_symbol(&self, query: &str) -> Result<Vec<parse::Hit>, ProviderError> {
        if query.len() > 24 || query.contains(char::is_whitespace) {
            return Ok(Vec::new());
        }
        let symbol = query.to_uppercase();
        let now = self.clock.now_ms();
        let found = match self.fetch_window(
            &symbol,
            Timeframe::DAY_1,
            now - 7 * window::DAY_MS,
            now,
            false,
        ) {
            Ok((bars, _)) => !bars.is_empty(),
            Err(ProviderError {
                kind: ErrorKind::UnknownSymbol | ErrorKind::NoData | ErrorKind::Refused(_),
                ..
            }) => false,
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
}

/// The chart URL of one window. `includePrePost` follows `extended`.
fn chart_url(symbol: &str, token: &str, period1: i64, period2: i64, extended: bool) -> String {
    format!(
        "{BASE_URL}/v8/finance/chart/{}?interval={token}&includePrePost={extended}&period1={period1}&period2={period2}",
        encode_component(symbol)
    )
}

impl CandleSource for Yahoo {
    fn fetch_candles(&self, request: &CandleRequest<'_>) -> Result<Vec<Kline>, ProviderError> {
        self.fetch_with_sessions(request, false)
            .map(|(bars, _)| bars)
    }
}

impl SymbolSearch for Yahoo {
    fn search_tickers(&self, query: &str) -> Result<Found, ProviderError> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(Found::none());
        }
        let url = format!(
            "{BASE_URL}/v1/finance/search?q={}&quotesCount={SEARCH_HITS}&newsCount=0",
            encode_component(query)
        );
        let body = self
            .get(&url)
            .map_err(|error| ProviderError::http(SOURCE, error))?;
        let mut hits = parse::parse_search(&body)?;
        if hits.is_empty() {
            hits = self.exact_symbol(query)?;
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
        Ok(Found::ranked(results, query, Cut::All))
    }
}

static INFO: VenueInfo = VenueInfo {
    id: SOURCE,
    caching: Caching::Never,
    pace: None,
};

impl Venue for Yahoo {
    fn info(&self) -> &'static VenueInfo {
        &INFO
    }

    fn candles(&self) -> Candles<'_> {
        Candles::Ranged(self)
    }

    fn search(&self) -> &dyn SymbolSearch {
        self
    }

    fn quotes(&self) -> Option<&dyn QuoteSource> {
        Some(self)
    }
}
