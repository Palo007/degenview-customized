//! Yahoo's prices for a watchlist. Yahoo has no batch quote call without a key, so each market is
//! one chart request (five daily bars), asked one after the other; a round is a handful of markets
//! (`batch_size`).

use super::{BASE_URL, SOURCE, Yahoo};
use crate::error::{ErrorKind, ProviderError};
use crate::ports::http;
use crate::url::encode_component;
use crate::venue::quotes::{Fetched, Outcome, QuoteRequest, QuoteSource};
use degenview_market_core::exchange::Market;
use degenview_market_core::market::quote::{SourceQuote, VolumeKind};
use serde_json::Value;

/// A day in milliseconds: the farthest a daily bar's start lies from the quote of its session.
const DAY_MS: i64 = 86_400_000;

/// One request per market: a round stays short.
const BATCH: usize = 10;

impl QuoteSource for Yahoo {
    fn batch_size(&self, _: Market) -> usize {
        BATCH
    }

    fn fetch_quotes(&self, _: Market, requests: &[QuoteRequest]) -> Result<Fetched, ProviderError> {
        let mut outcome = Outcome::default();
        let mut stopped: Option<ProviderError> = None;
        for request in requests {
            let name = request.symbol.as_str().to_owned();
            if let Some(failure) = &stopped {
                outcome.failed.push((vec![name], failure.clone()));
                continue;
            }
            let url = format!(
                "{BASE_URL}/v8/finance/chart/{}?interval=1d&range=5d",
                encode_component(request.symbol.as_str().trim())
            );
            match self.get(&url) {
                Ok(body) => match parse_chart_quote(&body) {
                    Some(quote) => {
                        outcome.quotes.insert(name, quote);
                    }
                    None => {
                        outcome.rejected.insert(name);
                    }
                },
                Err(http::Error::Status(404)) => {
                    outcome.rejected.insert(name);
                }
                Err(http::Error::Status(429 | 418)) => {
                    let failure = ProviderError::new(SOURCE, ErrorKind::RateLimited);
                    stopped = Some(failure.clone());
                    outcome.failed.push((vec![name], failure));
                }
                Err(error) => outcome
                    .failed
                    .push((vec![name], ProviderError::http(SOURCE, error))),
            }
        }
        Ok(outcome.into())
    }
}

/// The price and the previous close of a `v8/finance/chart` answer for a 5-day daily range. The
/// price is `regularMarketPrice`; the previous close is the daily close before the session that
/// price belongs to (`chartPreviousClose` is the close before the whole range, which is wrong).
pub(super) fn parse_chart_quote(body: &str) -> Option<SourceQuote> {
    let value: Value = serde_json::from_str(body).ok()?;
    let result = value.pointer("/chart/result/0")?;
    let meta = result.get("meta")?;
    let price = meta
        .get("regularMarketPrice")?
        .as_f64()
        .filter(|price| price.is_finite() && *price > 0.0)?;
    let quote_ms = meta
        .get("regularMarketTime")
        .and_then(Value::as_i64)
        .map(|seconds| seconds * 1_000);
    let times: Vec<i64> = result
        .get("timestamp")
        .and_then(Value::as_array)
        .map(|times| times.iter().filter_map(Value::as_i64).collect())
        .unwrap_or_default();
    let closes: Vec<Option<f64>> = result
        .pointer("/indicators/quote/0/close")
        .and_then(Value::as_array)
        .map(|closes| closes.iter().map(Value::as_f64).collect())
        .unwrap_or_default();
    // Daily bars with a close, oldest first.
    let bars: Vec<(i64, f64)> = times
        .iter()
        .zip(&closes)
        .filter_map(|(time, close)| Some((time * 1_000, (*close)?)))
        .collect();
    let previous = match (bars.last(), quote_ms) {
        // The last bar is the session of the price: the close before it is the one before.
        (Some((start, _)), Some(quote)) if quote - start < DAY_MS => {
            bars.len().checked_sub(2).map(|index| bars[index].1)
        }
        (Some((_, close)), _) => Some(*close),
        (None, _) => meta.get("chartPreviousClose").and_then(Value::as_f64),
    }
    .filter(|close| close.is_finite() && *close > 0.0);
    Some(SourceQuote {
        price,
        previous_day_price: previous,
        volume_24h: meta
            .get("regularMarketVolume")
            .and_then(Value::as_f64)
            .filter(|volume| *volume >= 0.0),
        volume_kind: Some(VolumeKind::Shares),
        timestamp_ms: quote_ms,
        ..SourceQuote::default()
    })
}
