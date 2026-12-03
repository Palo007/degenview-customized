//! Watchlist prices of TradingView, which has no quote call: the last daily candles over its
//! short-lived socket (Yahoo's are in the market crate). A round is at most `batch_size` symbols,
//! asked one after the other, and the source is refreshed every 20 s (`refresh_interval_secs`).

use degenview_market::error::ErrorKind;
use degenview_market::venue::candles::CandleRequest;
use degenview_market::venue::quotes::{Fetched, Outcome, QuoteRequest};
use degenview_market_core::market::quote::SourceQuote;
use degenview_market_core::market::session_mode::SessionMode;
use degenview_market_core::{Kline, Timeframe};

/// One socket per symbol: a round stays short.
pub(super) const TRADINGVIEW_BATCH: usize = 10;

pub(super) fn tradingview(requests: &[QuoteRequest]) -> Fetched {
    let mut outcome = Outcome::default();
    for request in requests {
        let name = request.symbol.as_str().to_owned();
        // Two daily candles: today's forming one and yesterday's.
        let candles = CandleRequest::latest(&request.symbol, Timeframe::DAY_1, 2);
        let fetched = crate::service::tradingview_feed::fetch(
            &candles,
            SessionMode::Regular,
        );
        match fetched {
            Ok((klines, _)) => match quote_from_daily(&klines) {
                Some(quote) => {
                    outcome.quotes.insert(name, quote);
                }
                None => {
                    outcome.rejected.insert(name);
                }
            },
            Err(error) if matches!(error.kind, ErrorKind::UnknownSymbol) => {
                outcome.rejected.insert(name);
            }
            Err(error) => outcome.failed.push((vec![name], error)),
        }
    }
    outcome.into()
}

/// The newest daily candle's close is the price; the one before it, the previous close.
pub(super) fn quote_from_daily(klines: &[Kline]) -> Option<SourceQuote> {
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
        timestamp_ms: Some(crate::clock::now_ms()),
        ..SourceQuote::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
