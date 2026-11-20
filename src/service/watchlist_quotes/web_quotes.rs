//! Watchlist prices of the two sources that have no batch quote call: Yahoo Finance (one chart
//! request per symbol) and TradingView (the last daily candles over a short-lived socket). Both go
//! through `service::net`, so the proxy setting applies. A round is at most `chunk_size` symbols,
//! asked one after the other, and each source is refreshed every 20 s (`refresh_interval_secs`).

use super::engine::Outcome;
use super::provider::{QuoteFailure, QuoteRequest};
use crate::model::Timeframe;
use crate::model::watchlist::quote::{SourceQuote, VolumeKind};
use crate::service::MarketSource;
use crate::service::net::http::{self, Retry};
use serde_json::Value;

const YAHOO_URL: &str = "https://query1.finance.yahoo.com/v8/finance/chart";
const YAHOO_HEADERS: [(&str, &str); 2] = [
    ("User-Agent", "Mozilla/5.0"),
    ("Accept", "application/json"),
];

/// A day in milliseconds: the farthest a daily bar's start lies from the quote of its session.
const DAY_MS: i64 = 86_400_000;

pub(super) fn yahoo(requests: &[QuoteRequest]) -> Outcome {
    let mut outcome = Outcome::default();
    let mut stopped: Option<QuoteFailure> = None;
    for request in requests {
        if let Some(failure) = &stopped {
            outcome
                .failed
                .push((vec![request.symbol.clone()], failure.clone()));
            continue;
        }
        let url = format!(
            "{YAHOO_URL}/{}?interval=1d&range=5d",
            encode_symbol(&request.symbol)
        );
        match http::get_text(&url, &YAHOO_HEADERS, Retry::Never) {
            Ok(body) => match parse_yahoo_chart(&body) {
                Some(quote) => {
                    outcome.quotes.insert(request.symbol.clone(), quote);
                }
                None => {
                    outcome.rejected.insert(request.symbol.clone());
                }
            },
            Err(http::Error::Status(404)) => {
                outcome.rejected.insert(request.symbol.clone());
            }
            Err(http::Error::Status(429 | 418)) => {
                stopped = Some(QuoteFailure::RateLimited);
                outcome
                    .failed
                    .push((vec![request.symbol.clone()], QuoteFailure::RateLimited));
            }
            Err(error) => {
                let failure = QuoteFailure::Failed(format!("Yahoo Finance: {error}"));
                outcome.failed.push((vec![request.symbol.clone()], failure));
            }
        }
    }
    outcome
}

/// Yahoo tickers hold `^`, `=` and `.`; only what a path segment cannot carry is escaped.
fn encode_symbol(symbol: &str) -> String {
    symbol
        .trim()
        .chars()
        .flat_map(|ch| match ch {
            'A'..='Z' | 'a'..='z' | '0'..='9' | '.' | '-' | '_' | '=' => {
                ch.to_string().chars().collect::<Vec<_>>()
            }
            other => {
                let mut buffer = [0_u8; 4];
                other
                    .encode_utf8(&mut buffer)
                    .bytes()
                    .flat_map(|byte| format!("%{byte:02X}").chars().collect::<Vec<_>>())
                    .collect()
            }
        })
        .collect()
}

/// The price and the previous close of a `v8/finance/chart` answer for a 5-day daily range. The
/// price is `regularMarketPrice`; the previous close is the daily close before the session that
/// price belongs to (`chartPreviousClose` is the close before the whole range, which is wrong).
pub(super) fn parse_yahoo_chart(body: &str) -> Option<SourceQuote> {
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
    })
}

pub(super) fn tradingview(requests: &[QuoteRequest]) -> Outcome {
    let mut outcome = Outcome::default();
    for request in requests {
        // Three daily candles: today's forming one, yesterday's and one spare.
        match crate::service::market::tradingview::TRADINGVIEW.fetch_klines(
            &request.symbol,
            Timeframe::DAY_1,
            3,
        ) {
            Ok(klines) => match quote_from_daily(&klines) {
                Some(quote) => {
                    outcome.quotes.insert(request.symbol.clone(), quote);
                }
                None => {
                    outcome.rejected.insert(request.symbol.clone());
                }
            },
            Err(error) => {
                outcome.failed.push((
                    vec![request.symbol.clone()],
                    QuoteFailure::Failed(error.to_string()),
                ));
            }
        }
    }
    outcome
}

/// The newest daily candle's close is the price; the one before it, the previous close.
pub(super) fn quote_from_daily(klines: &[crate::model::Kline]) -> Option<SourceQuote> {
    let last = klines.last()?;
    if !(last.close.is_finite() && last.close > 0.0) {
        return None;
    }
    Some(SourceQuote {
        price: last.close,
        previous_day_price: klines
            .len()
            .checked_sub(2)
            .map(|index| klines[index].close)
            .filter(|close| close.is_finite() && *close > 0.0),
        volume_24h: (last.volume > 0.0).then_some(last.volume),
        volume_kind: None,
        timestamp_ms: Some(crate::model::watchlist::now_ms()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Kline;

    const CHART: &str = r#"{"chart":{"result":[{"meta":{"regularMarketPrice":190.5,
      "chartPreviousClose":180.0,"regularMarketTime":1700000000,"regularMarketVolume":1234567},
      "timestamp":[1699300000,1699386400,1699900000,1699986400],
      "indicators":{"quote":[{"close":[181.0,182.0,null,188.0]}]}}],"error":null}}"#;

    #[test]
    fn yahoo_price_and_the_close_before_the_current_session() {
        // Last bar starts 1700000000 - 1699986400 s = 13 600 s before the quote: the same session.
        let quote = parse_yahoo_chart(CHART).unwrap();
        assert_eq!(quote.price, 190.5);
        assert_eq!(quote.previous_day_price, Some(182.0));
        assert_eq!(quote.volume_24h, Some(1_234_567.0));
        assert_eq!(quote.timestamp_ms, Some(1_700_000_000_000));
    }

    #[test]
    fn yahoo_uses_the_last_close_when_the_quote_is_of_a_later_day() {
        let body = CHART.replace("1700000000", "1700200000");
        let quote = parse_yahoo_chart(&body).unwrap();
        assert_eq!(quote.previous_day_price, Some(188.0));
    }

    #[test]
    fn yahoo_without_bars_falls_back_to_the_chart_previous_close() {
        let body = r#"{"chart":{"result":[{"meta":{"regularMarketPrice":5.0,
          "chartPreviousClose":4.0},"indicators":{"quote":[{}]}}]}}"#;
        let quote = parse_yahoo_chart(body).unwrap();
        assert_eq!(quote.previous_day_price, Some(4.0));
        assert_eq!(quote.timestamp_ms, None);
    }

    #[test]
    fn yahoo_refusals_and_junk_give_no_quote() {
        assert!(
            parse_yahoo_chart(
                r#"{"chart":{"result":null,"error":{"code":"Not Found","description":"x"}}}"#
            )
            .is_none()
        );
        assert!(parse_yahoo_chart("not json").is_none());
        assert!(
            parse_yahoo_chart(r#"{"chart":{"result":[{"meta":{"regularMarketPrice":0}}]}}"#)
                .is_none()
        );
    }

    #[test]
    fn tickers_are_escaped_only_where_a_path_needs_it() {
        assert_eq!(encode_symbol("^GSPC"), "%5EGSPC");
        assert_eq!(encode_symbol("EURUSD=X"), "EURUSD=X");
        assert_eq!(encode_symbol("VOD.L"), "VOD.L");
        assert_eq!(encode_symbol("BTC-USD"), "BTC-USD");
        assert_eq!(encode_symbol("A B"), "A%20B");
    }

    fn daily(close: f64, volume: f64) -> Kline {
        Kline {
            open_time: 0,
            close_time: 1,
            open: close,
            high: close,
            low: close,
            close,
            volume,
        }
    }

    #[test]
    fn tradingview_takes_the_last_two_daily_closes() {
        let quote =
            quote_from_daily(&[daily(9.0, 1.0), daily(10.0, 5.0), daily(11.0, 7.0)]).unwrap();
        assert_eq!(quote.price, 11.0);
        assert_eq!(quote.previous_day_price, Some(10.0));
        assert_eq!(quote.volume_24h, Some(7.0));
        let single = quote_from_daily(&[daily(3.0, 0.0)]).unwrap();
        assert_eq!(single.previous_day_price, None);
        assert_eq!(single.volume_24h, None);
        assert!(quote_from_daily(&[]).is_none());
        assert!(quote_from_daily(&[daily(0.0, 1.0)]).is_none());
    }
}
