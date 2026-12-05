//! What only the exchanges can say, through the app's own wiring (the real network, proxy and
//! cache): the venues serve their candles, find their markets and name an unknown one. Each is
//! `#[ignore]`d; run them with
//! `cargo test -p degenview --lib service::wiring::live_tests -- --ignored --nocapture`.

use super::venues;
use crate::service::discovery::rank::settle;
use crate::service::{fetch_candles, fetch_klines};
use degenview_market::error::{ErrorKind, ProviderError};
use degenview_market::venue::candles::{CandleRequest, CandleSource, TAIL_LIMIT};
use degenview_market::venue::search::{SearchResult, SymbolSearch};
use degenview_market_core::{DataSource, Kline, Timeframe, VenueSymbol};

fn symbol(source: DataSource, text: &str) -> VenueSymbol {
    VenueSymbol::new(source, text)
}

/// What the app shows for `query` on `venue`.
fn search(venue: &dyn SymbolSearch, query: &str) -> Result<Vec<SearchResult>, ProviderError> {
    Ok(settle(venue.search_tickers(query)?))
}

#[test]
#[ignore = "needs the network"]
fn live_okx_serves_candles_pairs_and_a_chart_of_every_native() {
    let okx = &venues().okx;
    let hits = search(okx, "btc-usdt").expect("search");
    assert_eq!(hits[0].symbol, "BTC-USDT");
    assert_eq!(hits[0].quote.as_deref(), Some("USDT"));
    for native in DataSource::Okx.natives() {
        let candles = okx
            .fetch_candles(&CandleRequest::latest(
                &symbol(DataSource::Okx, "BTC-USDT"),
                *native,
                350,
            ))
            .expect("candles");
        // Months and quarters reach back only to the market's listing.
        if *native >= Timeframe::MONTH_1 {
            assert!(candles.len() > 30, "{native}");
        } else {
            assert_eq!(candles.len(), 350, "{native}");
        }
        assert!(
            candles
                .windows(2)
                .all(|pair| pair[0].open_time < pair[1].open_time),
            "{native}"
        );
    }
    // A 22-minute chart of 500 candles is eleven thousand one-minute ones: 37 pages.
    let folded = okx
        .fetch_candles(&CandleRequest::latest(
            &symbol(DataSource::Okx, "BTC-USDT"),
            Timeframe::parse("22m").unwrap(),
            500,
        ))
        .expect("folded candles");
    assert_eq!(folded.len(), 500);
    let error = okx
        .fetch_candles(&CandleRequest::latest(
            &symbol(DataSource::Okx, "NOPE-USDT"),
            Timeframe::HOUR_1,
            5,
        ))
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::UnknownSymbol);
}

#[test]
#[ignore = "needs the network"]
fn live_bybit_serves_candles_pairs_and_every_native() {
    let hits = search(&venues().bybit, "btc-usdt").expect("search");
    assert_eq!(hits[0].symbol, "BTCUSDT");
    assert_eq!(hits[0].quote.as_deref(), Some("USDT"));
    for native in DataSource::Bybit.natives() {
        // More than one page of the shortest bars, so paging is exercised.
        let wanted = if *native == Timeframe::MINUTE_1 {
            1_500
        } else {
            350
        };
        let candles = venues()
            .bybit
            .fetch_candles(&CandleRequest::latest(
                &symbol(DataSource::Bybit, "BTCUSDT"),
                *native,
                wanted,
            ))
            .expect("candles");
        // Weeks and months reach back only to the market's listing.
        if *native >= Timeframe::WEEK_1 {
            assert!(candles.len() > 30, "{native}");
        } else {
            assert_eq!(candles.len(), wanted, "{native}");
        }
        assert!(
            candles
                .windows(2)
                .all(|pair| pair[0].open_time < pair[1].open_time),
            "{native}"
        );
    }
    // A 22-minute chart of 500 candles is eleven thousand one-minute ones: 12 pages.
    let folded = venues()
        .bybit
        .fetch_candles(&CandleRequest::latest(
            &symbol(DataSource::Bybit, "BTCUSDT"),
            Timeframe::parse("22m").unwrap(),
            500,
        ))
        .expect("folded candles");
    assert_eq!(folded.len(), 500);
    let error = venues()
        .bybit
        .fetch_candles(&CandleRequest::latest(
            &symbol(DataSource::Bybit, "NOPEUSDT"),
            Timeframe::HOUR_1,
            5,
        ))
        .unwrap_err();
    assert_eq!(
        error,
        ProviderError::refused(DataSource::Bybit, "Not supported symbols")
    );
}

#[test]
#[ignore = "needs the network"]
fn live_bitget_serves_candles_pairs_and_every_native_of_both_markets() {
    let hits = search(&venues().bitget, "btc-usdt").expect("search");
    assert_eq!(hits[0].symbol, "BTCUSDT");
    assert!(hits.iter().any(|hit| hit.symbol == "BTCUSDT.P"));
    for market in ["BTCUSDT", "BTCUSDT.P"] {
        let fetch = |timeframe, wanted| {
            venues()
                .bitget
                .fetch_candles(&CandleRequest::latest(
                    &symbol(DataSource::Bitget, market),
                    timeframe,
                    wanted,
                ))
                .unwrap_or_else(|error| panic!("{market} {timeframe}: {error:?}"))
        };
        for native in DataSource::Bitget.natives() {
            // More than one page, so the history endpoint and its cursor are exercised.
            let candles = fetch(*native, 500);
            // Weeks and months reach back only to the market's listing.
            if *native >= Timeframe::WEEK_1 {
                assert!(candles.len() > 60, "{market} {native}: {}", candles.len());
            } else {
                assert_eq!(candles.len(), 500, "{market} {native}");
            }
            assert!(
                candles.windows(2).all(|pair| {
                    pair[0].open_time < pair[1].open_time
                        && (*native >= Timeframe::MONTH_1
                            || pair[1].open_time - pair[0].open_time == native.nominal_ms())
                }),
                "{market} {native} has a gap or a repeat"
            );
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("after 1970")
                .as_millis() as i64;
            let newest = candles.last().expect("candles");
            assert!(newest.close_time >= now - 5_000, "{market} {native} lags");
        }
        assert_eq!(fetch(Timeframe::parse("22m").unwrap(), 500).len(), 500);
    }
    let error = venues()
        .bitget
        .fetch_candles(&CandleRequest::latest(
            &symbol(DataSource::Bitget, "NOPEUSDT"),
            Timeframe::HOUR_1,
            5,
        ))
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::UnknownSymbol);
}

#[test]
#[ignore = "needs the network"]
fn live_mexc_serves_candles_pairs_and_every_native() {
    let mexc = &venues().mexc;
    let hits = search(mexc, "btc-usdt").expect("search");
    assert_eq!(hits[0].symbol, "BTCUSDT");
    assert_eq!(hits[0].quote.as_deref(), Some("USDT"));
    for native in DataSource::Mexc.natives() {
        // More than one page of the shortest bars, so paging is exercised.
        let wanted = if *native == Timeframe::MINUTE_1 {
            1_200
        } else {
            350
        };
        let candles = mexc
            .fetch_candles(&CandleRequest::latest(
                &symbol(DataSource::Mexc, "BTCUSDT"),
                *native,
                wanted,
            ))
            .expect("candles");
        // Weeks and months reach back only as far as the grid does.
        if *native >= Timeframe::WEEK_1 {
            assert!(candles.len() > 30, "{native}");
        } else {
            assert_eq!(candles.len(), wanted, "{native}");
        }
        assert!(
            candles
                .windows(2)
                .all(|pair| pair[0].open_time < pair[1].open_time),
            "{native}"
        );
    }
    // A 22-minute chart of 500 candles is eleven thousand one-minute ones: 22 pages.
    let folded = mexc
        .fetch_candles(&CandleRequest::latest(
            &symbol(DataSource::Mexc, "BTCUSDT"),
            Timeframe::parse("22m").unwrap(),
            500,
        ))
        .expect("folded candles");
    assert_eq!(folded.len(), 500);
    // Daily history is on the grid all the way: no candle cut at UTC+8 midnight remains.
    let mut days = mexc
        .fetch_candles(&CandleRequest::latest(
            &symbol(DataSource::Mexc, "BTCUSDT"),
            Timeframe::DAY_1,
            500,
        ))
        .expect("days");
    loop {
        let end = days[0].open_time;
        let page = mexc
            .fetch_candles(&CandleRequest::between(
                &symbol(DataSource::Mexc, "BTCUSDT"),
                Timeframe::DAY_1,
                0,
                end,
                1_000,
            ))
            .expect("an older page");
        if page.is_empty() {
            break;
        }
        days.splice(0..0, page);
    }
    assert!(days.len() > 2_500, "{}", days.len());
    assert!(days.iter().all(|day| day.open_time % 86_400_000 == 0));
    let error = mexc
        .fetch_candles(&CandleRequest::latest(
            &symbol(DataSource::Mexc, "NOPEUSDT"),
            Timeframe::HOUR_1,
            5,
        ))
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::UnknownSymbol);
}

#[test]
#[ignore = "needs the network"]
fn live_bitvavo_serves_candles_pairs_and_every_native() {
    let bitvavo = &venues().bitvavo;
    let hits = search(bitvavo, "btc-eur").expect("search");
    assert_eq!(hits[0].symbol, "BTC-EUR");
    assert_eq!(hits[0].quote.as_deref(), Some("EUR"));
    let now = crate::clock::now_ms();
    for native in DataSource::Bitvavo.natives() {
        // More than one page of the shortest bars, so paging is exercised.
        let wanted = if *native == Timeframe::MINUTE_1 {
            2_000
        } else {
            350
        };
        let candles = bitvavo
            .fetch_candles(&CandleRequest::latest(
                &symbol(DataSource::Bitvavo, "BTC-EUR"),
                *native,
                wanted,
            ))
            .expect("candles");
        // Days, weeks and months reach back only to the market's listing in 2019.
        if *native >= Timeframe::DAY_1 {
            assert!(candles.len() > 80, "{native}");
        } else {
            assert_eq!(candles.len(), wanted, "{native}");
        }
        assert!(
            candles
                .windows(2)
                .all(|pair| pair[0].open_time < pair[1].open_time),
            "{native}"
        );
        // The newest is the forming one.
        let last = candles.last().expect("a candle");
        assert!(last.close_time >= now, "{native}: {last:?}");
    }
    // All of a market's history: the paging ends at its first day.
    let days = bitvavo
        .fetch_candles(&CandleRequest::latest(
            &symbol(DataSource::Bitvavo, "BTC-EUR"),
            Timeframe::DAY_1,
            5_000,
        ))
        .expect("every day");
    assert!(days.len() > 2_500, "{}", days.len());
    let older = bitvavo
        .fetch_candles(&CandleRequest::between(
            &symbol(DataSource::Bitvavo, "BTC-EUR"),
            Timeframe::DAY_1,
            0,
            days[0].open_time,
            100,
        ))
        .expect("before the first day");
    assert!(older.is_empty(), "{older:?}");
    let error = bitvavo
        .fetch_candles(&CandleRequest::latest(
            &symbol(DataSource::Bitvavo, "NOPE-EUR"),
            Timeframe::HOUR_1,
            5,
        ))
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::UnknownSymbol);
}

/// The socket takes every candle length up to a day (one it does not know refuses the whole
/// subscribe, so each has to be accepted), and the forming bar arrives on it.
#[test]
#[ignore = "needs the network"]
fn live_bitvavo_streams_the_forming_candle_of_every_streamed_length() {
    use crate::service::live::LiveFeed;
    use crate::service::notify::Notify;
    use degenview_market::venue::Venue;
    use degenview_market_core::Listing;
    use std::time::{Duration, Instant};

    let stream = venues().bitvavo.candle_stream().expect("a candle stream");
    let listing = Listing::spot(DataSource::Bitvavo);
    let streamed: Vec<Timeframe> = DataSource::Bitvavo
        .natives()
        .iter()
        .copied()
        .filter(|native| *native <= Timeframe::DAY_1)
        .collect();
    let feeds: Vec<_> = streamed
        .iter()
        .map(|base| {
            let symbols = ["BTC-EUR", "ETH-EUR"]
                .map(|text| symbol(DataSource::Bitvavo, text))
                .to_vec();
            let feed = LiveFeed::connect(stream, listing, symbols, *base, Notify::new(|| {}));
            (*base, feed.expect("a feed"))
        })
        .collect();
    let mut waiting: Vec<_> = feeds.iter().collect();
    let deadline = Instant::now() + Duration::from_secs(120);
    while !waiting.is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(500));
        waiting.retain(|(base, feed)| {
            let updates = feed.inbox.drain();
            for (symbol, _mode, kline) in &updates {
                let now = crate::clock::now_ms();
                assert!(
                    kline.close_time >= now - 5_000,
                    "{base} {symbol}: {kline:?}"
                );
                assert!(kline.low <= kline.high, "{base} {symbol}: {kline:?}");
                println!("{base:>4} {symbol} close {}", kline.close);
            }
            updates.is_empty()
        });
    }
    let silent: Vec<_> = waiting.iter().map(|(base, _)| base.to_string()).collect();
    assert!(silent.is_empty(), "no candle for {silent:?}");
    for weekly in [Timeframe::WEEK_1, Timeframe::MONTH_1] {
        let symbols = vec![symbol(DataSource::Bitvavo, "BTC-EUR")];
        assert!(LiveFeed::connect(stream, listing, symbols, weekly, Notify::new(|| {})).is_none());
    }
}

/// Perpetuals of the main dex and of a builder's, a numbered spot pair, search, prices and both
/// sockets. Only the newest few thousand candles of a length are kept, so no length is asked for
/// more than a page.
#[test]
#[ignore = "needs the network"]
fn live_hyperliquid_serves_perpetuals_spot_pairs_search_and_prices() {
    use degenview_market::venue::quotes::{QuoteRequest, QuoteSource};
    use degenview_market_core::exchange::Market;
    let hyperliquid = &venues().hyperliquid;
    for query in ["btc", "hype", "s&p 500", "nasdaq", "purr"] {
        let hits = search(hyperliquid, query).expect("search");
        println!(
            "{query}: {:?}",
            hits.iter()
                .take(6)
                .map(|hit| format!("{} {}", hit.symbol, hit.full_symbol))
                .collect::<Vec<_>>()
        );
        assert!(!hits.is_empty(), "{query}");
    }
    let now = crate::clock::now_ms();
    let fetch = |name: &str, timeframe: Timeframe, wanted: usize| {
        hyperliquid.fetch_candles(&CandleRequest::latest(
            &symbol(DataSource::Hyperliquid, name),
            timeframe,
            wanted,
        ))
    };
    let ordered = |name: &str, candles: &[Kline]| {
        assert!(
            candles
                .windows(2)
                .all(|pair| pair[0].open_time < pair[1].open_time),
            "{name}"
        );
    };
    for native in DataSource::Hyperliquid.natives() {
        let candles = fetch("BTC", *native, 350).expect("candles");
        println!("BTC {native}: {} bars", candles.len());
        assert!(candles.len() > 300, "{native}: {}", candles.len());
        ordered("BTC", &candles);
        let last = candles.last().expect("a candle");
        assert!(last.close_time >= now, "{native}: {last:?}");
    }
    // Weeks and months are folded from days, from Monday and from the first of the month.
    for timeframe in [Timeframe::WEEK_1, Timeframe::MONTH_1] {
        let candles = fetch("BTC", timeframe, 100).expect("folded candles");
        println!("BTC {timeframe}: {} bars", candles.len());
        assert!(candles.len() > 20, "{timeframe}");
        ordered("BTC", &candles);
    }
    for name in ["kPEPE", "xyz:SP500", "xyz:XYZ100", "PURR/USDC", "@107"] {
        let candles = fetch(name, Timeframe::HOUR_1, 200).expect(name);
        println!("{name}: {} bars, last {:?}", candles.len(), candles.last());
        assert!(!candles.is_empty(), "{name}");
        ordered(name, &candles);
    }
    // A refresh's window of a few bars holds all it asks for.
    let tail = fetch("BTC", Timeframe::MINUTE_1, TAIL_LIMIT as usize).expect("a tail");
    assert_eq!(tail.len(), TAIL_LIMIT as usize);
    assert!(tail.last().expect("a candle").close_time >= now, "{tail:?}");
    // A builder's ticker typed with its dex, in any case, is found as listed.
    let builder = search(hyperliquid, "IO:AAPL").expect("search");
    assert!(
        builder.iter().any(|hit| hit.full_symbol == "io:AAPL"),
        "{builder:?}"
    );
    let minutes = fetch("BTC", Timeframe::MINUTE_1, 4_000).expect("minutes");
    let older = hyperliquid
        .fetch_candles(&CandleRequest::between(
            &symbol(DataSource::Hyperliquid, "BTC"),
            Timeframe::HOUR_1,
            0,
            fetch("BTC", Timeframe::HOUR_1, 100).expect("hours")[0].open_time,
            200,
        ))
        .expect("an older page");
    assert!(minutes.len() > 3_000, "{}", minutes.len());
    assert_eq!(older.len(), 200);
    let error = fetch("NOPE", Timeframe::HOUR_1, 5).unwrap_err();
    assert_eq!(error.kind, ErrorKind::UnknownSymbol);

    for (market, names) in [
        (Market::Perpetual, ["BTC", "xyz:SP500"]),
        (Market::Spot, ["PURR/USDC", "@107"]),
    ] {
        let requests = names.map(|name| QuoteRequest::plain(DataSource::Hyperliquid, name));
        let quotes = hyperliquid
            .fetch_quotes(market, &requests)
            .expect("quotes")
            .outcome
            .quotes;
        println!("{quotes:?}");
        assert_eq!(quotes.len(), 2, "{market:?}");
    }
}

/// Both markets' candle sockets take their subscriptions, and the forming candle arrives.
#[test]
#[ignore = "needs the network"]
fn live_hyperliquid_streams_candles_and_prices() {
    use crate::service::live::LiveFeed;
    use crate::service::notify::Notify;
    use degenview_market::venue::Venue;
    use degenview_market_core::Listing;
    use degenview_market_core::exchange::Market;
    use std::time::{Duration, Instant};

    let hyperliquid = &venues().hyperliquid;
    let stream = hyperliquid.candle_stream().expect("a candle stream");
    for (market, names) in [
        (Market::Perpetual, ["BTC", "xyz:SP500"]),
        (Market::Spot, ["PURR/USDC", "@107"]),
    ] {
        let symbols = names.map(|name| symbol(DataSource::Hyperliquid, name));
        let feed = LiveFeed::connect(
            stream,
            Listing::new(DataSource::Hyperliquid, market),
            symbols.to_vec(),
            Timeframe::MINUTE_1,
            Notify::new(|| {}),
        )
        .expect("a feed");
        // One connection carries both: the busy perpetuals must each arrive over it.
        let wanted = if market == Market::Perpetual { 2 } else { 1 };
        let deadline = Instant::now() + Duration::from_secs(120);
        let mut seen = std::collections::BTreeSet::new();
        while seen.len() < wanted && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(250));
            seen.extend(feed.inbox.drain().into_iter().map(|(name, _)| name));
        }
        println!("{market:?}: {seen:?}");
        assert!(seen.len() >= wanted, "{market:?}: {seen:?}");
    }
    let weekly = LiveFeed::connect(
        stream,
        Listing::new(DataSource::Hyperliquid, Market::Perpetual),
        vec![symbol(DataSource::Hyperliquid, "BTC")],
        Timeframe::WEEK_1,
        Notify::new(|| {}),
    );
    assert!(weekly.is_none(), "weeks are folded, not streamed");
}

#[test]
#[ignore = "needs the network"]
fn live_kraken_serves_candles_pairs_and_every_native() {
    let kraken = &venues().kraken;
    let hits = search(kraken, "xbt/usd").expect("search");
    assert_eq!(hits[0].symbol, "BTC/USD");
    assert_eq!(hits[0].quote.as_deref(), Some("USD"));
    for native in DataSource::Kraken.natives() {
        let candles = kraken
            .fetch_candles(&CandleRequest::latest(
                &symbol(DataSource::Kraken, "BTC/USD"),
                *native,
                100,
            ))
            .expect("candles");
        assert_eq!(candles.len(), 100, "{native}");
        assert!(
            candles
                .windows(2)
                .all(|pair| pair[0].open_time < pair[1].open_time),
            "{native}"
        );
    }
    // A weekly chart is folded from the 720 days Kraken holds.
    let weekly = kraken
        .fetch_candles(&CandleRequest::latest(
            &symbol(DataSource::Kraken, "BTC/USD"),
            Timeframe::WEEK_1,
            500,
        ))
        .expect("weekly");
    assert!((90..=105).contains(&weekly.len()), "{}", weekly.len());
    // The chart's first 500 leave the rest of the 720 for one older page, then nothing.
    let shown = kraken
        .fetch_candles(&CandleRequest::latest(
            &symbol(DataSource::Kraken, "BTC/USD"),
            Timeframe::HOUR_1,
            500,
        ))
        .expect("hourly");
    let end = shown[0].open_time;
    let older = kraken
        .fetch_candles(&CandleRequest::between(
            &symbol(DataSource::Kraken, "BTC/USD"),
            Timeframe::HOUR_1,
            0,
            end,
            1_000,
        ))
        .expect("older page");
    assert!((200..=225).contains(&older.len()), "{}", older.len());
    let end = older[0].open_time;
    let none = kraken
        .fetch_candles(&CandleRequest::between(
            &symbol(DataSource::Kraken, "BTC/USD"),
            Timeframe::HOUR_1,
            0,
            end,
            1_000,
        ))
        .expect("second older page");
    assert!(none.is_empty());
    // A tail refresh asks for little.
    let tail = kraken
        .fetch_candles(&CandleRequest::latest(
            &symbol(DataSource::Kraken, "BTC/USD"),
            Timeframe::MINUTE_1,
            4,
        ))
        .expect("tail");
    assert_eq!(tail.len(), 4);
    let error = kraken
        .fetch_candles(&CandleRequest::latest(
            &symbol(DataSource::Kraken, "NOPE/USD"),
            Timeframe::HOUR_1,
            5,
        ))
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::UnknownSymbol);
}

#[test]
#[ignore = "needs the network"]
fn live_gate_serves_candles_pairs_and_every_native() {
    let gate = &venues().gate;
    let hits = search(gate, "btc-usdt").expect("search");
    assert_eq!(hits[0].symbol, "BTC_USDT");
    assert_eq!(hits[0].quote.as_deref(), Some("USDT"));
    for native in DataSource::Gate.natives() {
        // More than one page of the shortest bars, so paging is exercised.
        let wanted = if *native == Timeframe::MINUTE_1 {
            1_500
        } else {
            350
        };
        let candles = gate
            .fetch_candles(&CandleRequest::latest(
                &symbol(DataSource::Gate, "BTC_USDT"),
                *native,
                wanted,
            ))
            .expect("candles");
        // Months reach back only to the market's listing.
        if *native == Timeframe::MONTH_1 {
            assert!(candles.len() > 30, "{native}");
        } else {
            assert_eq!(candles.len(), wanted, "{native}");
        }
        assert!(
            candles
                .windows(2)
                .all(|pair| pair[0].open_time < pair[1].open_time),
            "{native}"
        );
    }
    // A 22-minute chart wants eleven thousand one-minute candles and Gate.io reaches back to
    // 8,900 of them: about 408 candles (days restart the buckets), none of them a fragment.
    let folded = gate
        .fetch_candles(&CandleRequest::latest(
            &symbol(DataSource::Gate, "BTC_USDT"),
            Timeframe::parse("22m").unwrap(),
            500,
        ))
        .expect("folded candles");
    assert!((395..=420).contains(&folded.len()), "{}", folded.len());
    // Paging back from the first 500 reaches the end of what Gate.io holds without an error,
    // and the page after it is empty.
    let hour = gate
        .fetch_candles(&CandleRequest::latest(
            &symbol(DataSource::Gate, "BTC_USDT"),
            Timeframe::MINUTE_1,
            500,
        ))
        .expect("minutes");
    let mut end = hour[0].open_time;
    let mut total = hour.len();
    loop {
        let page = gate
            .fetch_candles(&CandleRequest::between(
                &symbol(DataSource::Gate, "BTC_USDT"),
                Timeframe::MINUTE_1,
                0,
                end,
                1_000,
            ))
            .expect("an older page, or an empty one at the end");
        let Some(first) = page.first() else { break };
        total += page.len();
        end = first.open_time;
    }
    assert!((8_800..=8_900).contains(&total), "{total}");
    let error = gate
        .fetch_candles(&CandleRequest::latest(
            &symbol(DataSource::Gate, "NOPE_USDT"),
            Timeframe::HOUR_1,
            5,
        ))
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::UnknownSymbol);
}

/// Fetches ETH from Binance, Coinbase, OKX, Kraken, Bybit, Bitget, Gate.io, MEXC, Bitvavo and a Uniswap pool and compares their buckets. Run with
/// `cargo test --release --lib live_sources_cut -- --ignored --nocapture`.
#[test]
#[ignore = "needs the network"]
fn live_sources_cut_the_same_buckets() {
    use degenview_market_core::DataSource::{
        Binance, Bitget, Bitvavo, Bybit, Coinbase, DexScreener, Gate, Kraken, Mexc, Okx,
    };
    let pool = "0x88e6a0c2ddd26feeb64f039a2c41296fcb3f5640";
    let odd = ["5m", "22m", "3h", "4h", "6h", "12h", "2D", "3D", "2W", "6M"]
        .map(|text| Timeframe::parse(text).expect("a timeframe"));
    for interval in Timeframe::LEGACY.into_iter().chain(odd) {
        let fetch = |source, symbol: &str| {
            fetch_klines(source, symbol, interval, 500)
                .map_err(|error| format!("{source:?} {interval}: {error:?}"))
        };
        let binance = fetch(Binance, "ETHUSDT").unwrap();
        let coinbase = fetch(Coinbase, "ETH-USD").unwrap();
        let okx = fetch(Okx, "ETH-USDT").unwrap();
        let kraken = fetch(Kraken, "ETH/USD").unwrap();
        let bybit = fetch(Bybit, "ETHUSDT").unwrap();
        let gate = fetch(Gate, "ETH_USDT").unwrap();
        let bitget = fetch(Bitget, "ETHUSDT").unwrap();
        let mexc = fetch(Mexc, "ETHUSDT").unwrap();
        let bitvavo = fetch(Bitvavo, "ETH-EUR").unwrap();
        // GeckoTerminal's free quota is small; a refusal skips it rather than failing the rest.
        let dex = fetch(DexScreener, pool)
            .map_err(|error| println!("skipped: {error}"))
            .ok();
        let opens = |bars: &[Kline]| -> std::collections::BTreeSet<i64> {
            bars.iter().map(|bar| bar.open_time).collect()
        };
        let (b, c, o, k, y, g, m, v) = (
            opens(&binance),
            opens(&coinbase),
            opens(&okx),
            opens(&kraken),
            opens(&bybit),
            opens(&gate),
            opens(&mexc),
            opens(&bitvavo),
        );
        let d = dex.as_deref().map(opens);
        let t = opens(&bitget);
        // Compare inside the range every source covers.
        let from = [
            b.first(),
            c.first(),
            o.first(),
            k.first(),
            y.first(),
            g.first(),
            m.first(),
            v.first(),
            t.first(),
            d.as_ref().and_then(|d| d.first()),
        ]
        .into_iter()
        .flatten()
        .max()
        .copied()
        .unwrap();
        let within = |set: &std::collections::BTreeSet<i64>| -> Vec<i64> {
            set.iter().copied().filter(|time| *time >= from).collect()
        };
        println!(
            "{interval:>3}: binance {:>4} coinbase {:>4} okx {:>4} kraken {:>4} bybit {:>4} gate {:>4} mexc {:>4} bitvavo {:>4} dex {:>4} | shared range {:>4} bars",
            b.len(),
            c.len(),
            o.len(),
            k.len(),
            y.len(),
            g.len(),
            m.len(),
            v.len(),
            d.as_ref().map_or(0, |d| d.len()),
            within(&b).len(),
        );
        assert_eq!(within(&b), within(&c), "{interval} binance vs coinbase");
        assert_eq!(within(&b), within(&o), "{interval} binance vs okx");
        assert_eq!(within(&b), within(&k), "{interval} binance vs kraken");
        assert_eq!(within(&b), within(&y), "{interval} binance vs bybit");
        assert_eq!(within(&b), within(&g), "{interval} binance vs gate");
        assert_eq!(within(&b), within(&m), "{interval} binance vs mexc");
        assert_eq!(within(&b), within(&v), "{interval} binance vs bitvavo");
        assert_eq!(within(&b), within(&t), "{interval} binance vs bitget");
        if let Some(d) = &d {
            assert_eq!(within(&b), within(d), "{interval} binance vs dexscreener");
        }
    }
}

#[test]
#[ignore = "needs the network and a Tiingo token in DEGENVIEW_TIINGO_API_KEY"]
fn live_tiingo_draws_forex_from_the_archive_on_the_forex_day() {
    use crate::service::keychain::api_keys::TIINGO_API_KEY_ENV;
    if std::env::var(TIINGO_API_KEY_ENV).is_err() {
        return;
    }
    let tiingo = &venues().tiingo;
    tiingo.test_connection().expect("the token works");
    let hits = search(tiingo, "eur/usd").expect("search");
    assert_eq!(hits[0].symbol, "eurusd");
    let eurusd = symbol(DataSource::Tiingo, "EURUSD");
    // One request: the newest 200 days of half hours, then every length from the archive.
    let days = tiingo
        .fetch_candles(&CandleRequest::latest(&eurusd, Timeframe::DAY_1, 100))
        .expect("days");
    assert_eq!(days.len(), 100);
    for day in &days {
        let ny = day.open_time - 5 * 3_600_000;
        let weekday = (ny.div_euclid(86_400_000) + 3).rem_euclid(7);
        // Opens on the evening before a weekday: Sunday to Thursday in New York.
        assert!(weekday == 6 || weekday < 4, "{day:?}");
    }
    for length in ["30m", "1h", "4h", "1W", "1M"] {
        let candles = tiingo
            .fetch_candles(&CandleRequest::latest(
                &eurusd,
                Timeframe::parse(length).unwrap(),
                20,
            ))
            .expect(length);
        assert!(!candles.is_empty(), "{length}");
        assert!(
            candles.iter().all(|c| c.high >= c.low && c.close > 0.5),
            "{length}"
        );
    }
    // An older page reaches back past the first window.
    let first = days[0].open_time;
    let older = tiingo
        .fetch_candles(&CandleRequest::between(
            &eurusd,
            Timeframe::DAY_1,
            0,
            first,
            150,
        ))
        .expect("older days");
    assert_eq!(older.len(), 150);
    assert!(older.last().unwrap().open_time < first);
}

#[test]
#[ignore = "needs the network, an open forex market and a Tiingo token in DEGENVIEW_TIINGO_API_KEY"]
fn live_tiingo_streams_the_forming_half_hour_of_a_pair() {
    use crate::service::keychain::api_keys::TIINGO_API_KEY_ENV;
    use crate::service::live::LiveFeed;
    use crate::service::notify::Notify;
    use degenview_market::venue::Venue;
    use degenview_market_core::Listing;
    use degenview_market_core::market::session::forex;
    if std::env::var(TIINGO_API_KEY_ENV).is_err() || !forex::is_open(crate::clock::now_ms()) {
        return;
    }
    let stream = venues().tiingo.candle_stream().expect("a candle socket");
    let feed = LiveFeed::connect(
        stream,
        Listing::spot(DataSource::Tiingo),
        vec![symbol(DataSource::Tiingo, "eurusd")],
        Timeframe::MINUTE_30,
        Notify::new(|| {}),
    )
    .expect("a feed");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let mut updates = Vec::new();
    while updates.is_empty() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(250));
        updates = feed.inbox.drain();
    }
    let (symbol, _, candle) = updates.pop().expect("a quote within 30 seconds");
    assert_eq!(symbol, "eurusd");
    let now = crate::clock::now_ms();
    assert!(candle.open_time <= now && now - candle.open_time < 30 * 60_000);
    assert!(candle.low <= candle.close && candle.close <= candle.high);
}

#[test]
#[ignore = "needs the network and an Oanda login in DEGENVIEW_OANDA_ACCOUNT_ID and DEGENVIEW_OANDA_ACCESS_TOKEN"]
fn live_oanda_answers_for_every_market_it_quotes_without_trading_it() {
    use crate::service::keychain::api_keys::{OANDA_ACCESS_TOKEN_ENV, OANDA_ACCOUNT_ID_ENV};
    use degenview_market::venue::Venue;
    use degenview_market::venue::quotes::{QuoteRequest, QuoteSource};
    use degenview_market_core::exchange::Market;
    use degenview_market_core::market::oanda::QUOTED_MARKETS;
    if std::env::var(OANDA_ACCOUNT_ID_ENV).is_err()
        || std::env::var(OANDA_ACCESS_TOKEN_ENV).is_err()
    {
        return;
    }
    let oanda = &venues().oanda;
    // The account trades currency pairs only; gold is found beside them.
    let hits = search(oanda, "xauusd").expect("search");
    assert_eq!(hits[0].symbol, "XAU_USD");
    let quotes: &dyn QuoteSource = oanda.quotes().expect("a quote source");
    let mut priced = 0;
    let mut unpriced = Vec::new();
    for market in QUOTED_MARKETS {
        let market_symbol = symbol(DataSource::Oanda, market.name);
        // A name the venue no longer knows answers 400 here: the table has moved with Oanda.
        oanda
            .fetch_candles(&CandleRequest::latest(
                &market_symbol,
                Timeframe::MINUTE_1,
                1,
            ))
            .unwrap_or_else(|error| panic!("{}: {error:?}", market.name));
        // And it has to come back from `/pricing`, or its watchlist row stays blank for good.
        let requests = [QuoteRequest::plain(DataSource::Oanda, market.name)];
        let outcome = quotes
            .fetch_quotes(Market::Spot, &requests)
            .unwrap_or_else(|error| panic!("{}: {error:?}", market.name))
            .outcome;
        if outcome.quotes.contains_key(market.name) {
            priced += 1;
        } else {
            unpriced.push(market.name);
        }
    }
    // A shut market answers with no prices at all, which says nothing of one name.
    if priced == 0 {
        eprintln!("no prices at all: the market is shut");
        return;
    }
    assert!(
        unpriced.is_empty(),
        "{unpriced:?} are quoted but not priced"
    );
}

/// `^VIX` through the app's own fetch: whatever the day, its hours and half hours open on its two
/// runs (from 03:15 and from 09:30 New York) and nowhere outside them.
#[test]
#[ignore = "needs the network"]
fn live_yahoo_cuts_vix_on_its_own_day() {
    use degenview_market_core::market::session;
    for (timeframe, minutes) in [(Timeframe::MINUTE_30, 30), (Timeframe::HOUR_1, 60)] {
        let candles = fetch_klines(DataSource::Yahoo, "^VIX", timeframe, 200).expect("candles");
        assert!(candles.len() > 60, "{}", candles.len());
        for candle in &candles {
            let day = session::local_day(candle.open_time);
            let into = (candle.open_time - session::midnight_ms(day)) / 60_000;
            let anchor = if into < 570 { 195 } else { 570 };
            assert!((195..975).contains(&into), "{into}");
            assert_eq!((into - anchor) % minutes, 0, "{timeframe} opens at {into}");
            println!(
                "{timeframe} {day} {:02}:{:02} o={:.2} h={:.2} l={:.2} c={:.2}",
                into / 60,
                into % 60,
                candle.open,
                candle.high,
                candle.low,
                candle.close
            );
        }
    }
}

/// `^VIX`'s days load from any start, a weekend's included: Yahoo itself answers a 500 for a window
/// that opens on 2024-03-10, the Sunday US daylight saving time began.
#[test]
#[ignore = "needs the network"]
fn live_yahoo_serves_vix_days() {
    let newest = fetch_klines(DataSource::Yahoo, "^VIX", Timeframe::DAY_1, 500).expect("candles");
    // A few short of 500: Yahoo sends rows on holidays, which the index's grid leaves out.
    assert!(newest.len() > 480, "{}", newest.len());
    // 2024-03-10 10:00 UTC to 2024-03-20.
    let (start, end) = (1_710_064_800_000, 1_710_892_800_000);
    let spring = fetch_candles(&CandleRequest::between(
        &symbol(DataSource::Yahoo, "^VIX"),
        Timeframe::DAY_1,
        start,
        end,
        100,
    ))
    .expect("candles");
    // The Monday after it to the Tuesday of the week after.
    assert_eq!(spring.len(), 7, "{spring:?}");
}

/// Yahoo's quotes are as late as `DataSource::data_delay` declares: a declared delay covers what
/// is measured (a price alert allows that and a minute), and a market declared current is. Run it
/// in New York hours; a failure means Yahoo changed a market's delay.
#[test]
#[ignore = "needs the network and an open US session"]
fn live_yahoo_quotes_are_as_late_as_declared() {
    use degenview_market::venue::quotes::{QuoteRequest, QuoteSource};
    use degenview_market_core::exchange::Market;
    let symbols = [
        "^RUT", "^NYA", "^OEX", "^MID", "^VIX", "^GSPC", "^NDX", "^DJI", "AAPL",
    ];
    let requests: Vec<_> = symbols
        .iter()
        .map(|symbol| QuoteRequest::plain(DataSource::Yahoo, symbol))
        .collect();
    let fetched = venues()
        .yahoo
        .fetch_quotes(Market::Spot, &requests)
        .expect("quotes");
    let now = crate::clock::now_ms();
    for symbol in symbols {
        let at = fetched.outcome.quotes[symbol].timestamp_ms.expect("a time");
        let age = (now - at) / 1000;
        let delay = DataSource::Yahoo
            .data_delay(symbol)
            .map_or(0, |delay| delay.as_secs() as i64);
        println!("{symbol:6} age {age:4} s, declared {delay} s");
        assert!(
            (delay - 60..delay + 60).contains(&age),
            "{symbol}: {age} s old"
        );
    }
}
