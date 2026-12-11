//! The functions of `service` that answer from the app's venues. What each venue can do is written
//! out in `crates/market/src/venue/tests.rs`; these check that what the app lists and asks follows it.

use crate::service::{
    candle_stream_listings, fetch_candles, for_source, pages_back, streams_candles,
    supports_trending, trending, venues,
};
use DataSource::BinanceUsdm;
use DataSource::{
    Alpaca, Binance, Bitget, Bitstamp, Bitvavo, Bybit, CoinGecko, CoinMarketCap, Coinbase, DexScreener, Formula, Gate,
    Hyperliquid, Kalshi, Kraken, KuCoin, Mexc, Oanda, Okx, Polymarket, Tiingo, Yahoo,
};
use degenview_market::error::ErrorKind;
use degenview_market::venue::Venue;
use degenview_market::venue::candles::CandleRequest;
use degenview_market_core::exchange::Market;
use degenview_market_core::{DataSource, Listing, Timeframe, VenueSymbol};

#[test]
fn the_app_lists_the_listings_that_stream_from_its_venues() {
    let from_the_venues: Vec<Listing> = venues()
        .filter_map(Venue::candle_stream)
        .flat_map(|stream| stream.listings().iter().copied())
        .collect();
    assert!(!from_the_venues.is_empty());
    assert_eq!(
        candle_stream_listings().collect::<Vec<_>>(),
        from_the_venues
    );
}

#[test]
fn the_app_asks_the_venue_behind_a_source() {
    for source in DataSource::ALL {
        // Binance Futures is the Binance venue's perpetual markets.
        let named = if source == DataSource::BinanceUsdm {
            Binance
        } else {
            source
        };
        assert_eq!(for_source(source).info().id, named);
    }
    // Binance Futures is served by the Binance venue.
    assert_eq!(venues().count(), DataSource::ALL.len() - 1);
}

#[test]
fn a_binance_futures_symbol_is_asked_as_the_binance_perpetual() {
    use crate::service::aliased;
    assert_eq!(
        aliased(&VenueSymbol::new(BinanceUsdm, "BTCUSDT")),
        VenueSymbol::new(Binance, "BTCUSDT.P")
    );
    assert_eq!(
        aliased(&VenueSymbol::new(BinanceUsdm, "BTCUSDT")).listing(),
        Listing::BINANCE_PERPETUAL
    );
    let spot = VenueSymbol::new(Binance, "BTCUSDT");
    assert_eq!(aliased(&spot), spot);
}

#[test]
fn a_blocked_futures_fetch_is_retried_through_tradingview_once() {
    use crate::service::{is_futures_location_block, with_perpetual_fallback_known};
    use degenview_market::error::ProviderError;
    use degenview_market::ports::http;
    use std::cell::RefCell;
    let blocked = || ProviderError::new(Listing::BINANCE_PERPETUAL, ErrorKind::Blocked);
    assert!(is_futures_location_block(&blocked()));
    assert!(is_futures_location_block(&ProviderError::new(
        Listing::BINANCE_PERPETUAL,
        ErrorKind::Transport(http::Error::Status(451)),
    )));
    assert!(!is_futures_location_block(&ProviderError::new(
        Listing::new(Binance, Market::Spot),
        ErrorKind::Blocked,
    )));
    let futures = VenueSymbol::new(BinanceUsdm, "BTCUSDT");
    let calls = RefCell::new(Vec::new());
    let got = with_perpetual_fallback_known(&futures, false, |symbol| {
        calls
            .borrow_mut()
            .push((symbol.source(), symbol.as_str().to_owned()));
        if symbol.source() == Binance {
            Err(blocked())
        } else {
            Ok(1)
        }
    });
    assert_eq!(got.unwrap(), 1);
    assert_eq!(
        *calls.borrow(),
        vec![
            (Binance, "BTCUSDT.P".to_owned()),
            (DataSource::TradingView, "BINANCE:BTCUSDT.P".to_owned()),
        ]
    );
    // A lower-case symbol still gives TradingView's upper-case ticker; a known block skips the
    // futures request.
    let seen = RefCell::new(Vec::new());
    let lower = VenueSymbol::new(BinanceUsdm, "btcusdt");
    let _ = with_perpetual_fallback_known(&lower, true, |symbol| {
        seen.borrow_mut()
            .push((symbol.source(), symbol.as_str().to_owned()));
        Ok(1)
    });
    assert_eq!(
        *seen.borrow(),
        vec![(DataSource::TradingView, "BINANCE:BTCUSDT.P".to_owned())]
    );
    // A good answer, or another failure, is not retried.
    let count = RefCell::new(0);
    let _ = with_perpetual_fallback_known(&futures, false, |_| {
        *count.borrow_mut() += 1;
        Ok(1)
    });
    let _ = with_perpetual_fallback_known(&futures, false, |_| {
        *count.borrow_mut() += 1;
        Err::<i32, _>(ProviderError::new(
            Listing::BINANCE_PERPETUAL,
            ErrorKind::NoData,
        ))
    });
    assert_eq!(*count.borrow(), 2);
}

#[test]
fn only_polymarket_ranks_its_busiest_markets_for_the_app() {
    assert!(supports_trending(Polymarket));
    assert!(!supports_trending(Kalshi));
    assert_eq!(trending(Kalshi, 5).unwrap(), []);
}

#[test]
fn the_service_gives_the_same_answer_to_a_time_range() {
    for source in [CoinGecko, Polymarket, Kalshi, CoinMarketCap] {
        let symbol = VenueSymbol::new(source, "x");
        let error = fetch_candles(&CandleRequest::between(&symbol, Timeframe::HOUR_1, 0, 1, 1))
            .expect_err("no range");
        assert_eq!(error.kind, ErrorKind::NoTimeRange, "{source:?}");
    }
}

#[test]
fn a_listing_streams_its_candles_only_where_its_venue_follows_that_market() {
    for listing in candle_stream_listings() {
        assert!(streams_candles(listing), "{listing:?}");
    }
    assert!(!streams_candles(Listing::new(Okx, Market::Perpetual)));
    assert!(!streams_candles(Listing::spot(Alpaca)));
}

#[test]
fn older_candles_can_be_had_where_they_could_when_the_sources_were_listed_by_hand() {
    // The hand list: every exchange and Tiingo's archive, Kraken once (it holds 720 candles), and GeckoTerminal's
    // pools while a page of the base candles is short of its 180 days (from 1m up to the 8h
    // folded from 4h; no seconds, and 12h and longer are first-fetch cap); no line chart.
    let exchanges = [
        Binance,
        Coinbase,
        Okx,
        Kraken,
        Bybit,
        Bitget,
        KuCoin,
        Gate,
        Mexc,
        Bitvavo,
        Bitstamp,
        Hyperliquid,
        Alpaca,
        Oanda,
        Yahoo,
        Tiingo,
        BinanceUsdm,
        DataSource::TradingView,
        // As far back as its legs go.
        Formula,
    ];
    let pools = [
        Timeframe::MINUTE_1,
        Timeframe::MINUTE_5,
        Timeframe::MINUTE_15,
        Timeframe::MINUTE_30,
        Timeframe::HOUR_1,
        Timeframe::HOUR_4,
        Timeframe::HOUR_8,
    ];
    for source in DataSource::ALL {
        for timeframe in Timeframe::PRESETS {
            let expected = match source {
                source if exchanges.contains(&source) => true,
                DexScreener => pools.contains(&timeframe),
                _ => false,
            };
            assert_eq!(
                pages_back(source, timeframe),
                expected,
                "{source:?} {timeframe}"
            );
        }
    }
}
