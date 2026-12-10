//! The forming candle of a chart's markets, from the sockets of a venue that streams candles
//! (`degenview_market::venue::streams`): an engine on the venues, which keeps one feed per workspace
//! and source and leaves what it receives in an inbox for the workspace to apply.

use crate::service::net::ws;
use crate::service::notify::Notify;
use crate::service::tradingview_feed;
use degenview_market::venue::streams::{CandleSockets, CandleStream};
use degenview_market_core::lock::lock;
use degenview_market_core::market::session_mode::SessionMode;
use degenview_market_core::{DataSource, Kline, Listing, Timeframe, VenueSymbol};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// The most bars the inbox keeps. A feed nobody reads for days (a background tab, a hidden
/// window) still sees one new bar per symbol per interval, so this is only a backstop.
const INBOX_CAPACITY: usize = 4096;
/// The longest a live tick waits before the chart redraws with it.
const LIVE_REPAINT: std::time::Duration = std::time::Duration::from_millis(200);
/// The same while no DegenView window has had the focus for [`BACKGROUND_AFTER_MS`]: a chart
/// behind other apps still moves, but once a second.
const BACKGROUND_REPAINT: std::time::Duration = std::time::Duration::from_secs(1);
const BACKGROUND_AFTER_MS: i64 = 2_000;
/// When a DegenView window last had the focus (ms since the epoch); 0 before the first frame.
static LAST_FOCUSED_MS: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

/// Called each frame a DegenView window has the focus, so live ticks redraw at full rate.
pub fn note_window_focused() {
    LAST_FOCUSED_MS.store(crate::clock::now_ms(), Ordering::Relaxed);
}

/// How long a live tick may wait for its redraw: short while the app is in use, longer behind
/// other apps.
fn live_repaint_delay() -> std::time::Duration {
    let since = crate::clock::now_ms() - LAST_FOCUSED_MS.load(Ordering::Relaxed);
    if since > BACKGROUND_AFTER_MS {
        BACKGROUND_REPAINT
    } else {
        LIVE_REPAINT
    }
}

/// What a live feed has received and the workspace has not applied yet: the latest update of each
/// `(bar, symbol, session)`. A kline stream resends the forming bar every second or two, and applying the
/// last of those is the same as applying all of them, so the queue never grows with time. A plain
/// channel did: it is only drained while the workspace is painted, and a tab left in the
/// background kept every update for as long as the app ran.
#[derive(Default)]
pub struct LiveInbox {
    latest: Mutex<BTreeMap<(i64, String, bool), Kline>>,
}

impl LiveInbox {
    fn push(&self, symbol: String, mode: SessionMode, kline: Kline) {
        let mut latest = lock(&self.latest);
        latest.insert(
            (kline.open_time, symbol, mode == SessionMode::Extended),
            kline,
        );
        while latest.len() > INBOX_CAPACITY {
            latest.pop_first();
        }
    }

    /// Everything received since the last call, oldest bar first.
    pub fn drain(&self) -> Vec<(String, SessionMode, Kline)> {
        let mut latest = lock(&self.latest);
        std::mem::take(&mut *latest)
            .into_iter()
            .map(|((_, symbol, extended), kline)| {
                let mode = if extended {
                    SessionMode::Extended
                } else {
                    SessionMode::Regular
                };
                (symbol, mode, kline)
            })
            .collect()
    }
}

/// What a feed was opened for: its markets, each with the hours it streams (only TradingView
/// streams by session; every other source's markets are `Regular`), and the candle length.
pub type Signature = (Vec<(VenueSymbol, SessionMode)>, Timeframe);

/// A kline feed for one workspace's charts of one source: background threads (one per connection:
/// an exchange that caps the topics of a connection gets several) that reconnect with backoff and
/// put `(symbol, kline)` updates in the inbox.
pub struct LiveFeed {
    pub inbox: Arc<LiveInbox>,
    /// Whether its klines hold only what the socket saw of a bar ([`CandleStream::partial`]).
    pub partial: bool,
    signature: Signature,
    shutdown: Arc<AtomicBool>,
}

impl LiveFeed {
    /// Opens the stream of `base` candles for `symbols` of `listing`; `None` when the venue's
    /// socket cannot carry that candle length.
    pub fn connect(
        stream: &dyn CandleStream,
        listing: Listing,
        symbols: Vec<VenueSymbol>,
        base: Timeframe,
        notify: Notify,
    ) -> Option<Self> {
        let CandleSockets { sessions, parse } = stream.open(listing, &symbols, base)?;
        let inbox = Arc::new(LiveInbox::default());
        let shutdown = Arc::new(AtomicBool::new(false));
        for session in sessions {
            let thread_shutdown = Arc::clone(&shutdown);
            let thread_inbox = Arc::clone(&inbox);
            let parse = Arc::clone(&parse);
            let notify = notify.clone();
            std::thread::spawn(move || {
                ws::run_frames(&session, &thread_shutdown, |frame| {
                    let updates = parse(frame);
                    if !updates.is_empty() {
                        for (symbol, kline) in updates {
                            thread_inbox.push(symbol, SessionMode::Regular, kline);
                        }
                        notify.notify_after(live_repaint_delay());
                    }
                    true
                });
            });
        }
        let symbols = symbols
            .into_iter()
            .map(|symbol| (symbol, SessionMode::Regular))
            .collect();
        Some(Self {
            inbox,
            partial: stream.partial(),
            signature: (symbols, base),
            shutdown,
        })
    }

    /// Opens TradingView's stream of `base` candles for `symbols`, each with the hours it is
    /// streamed in: one socket per symbol and mode (the protocol carries one series per socket).
    /// `None` when TradingView does not serve `base` candles itself.
    pub fn connect_tradingview(
        symbols: Vec<(String, SessionMode)>,
        base: Timeframe,
        notify: Notify,
    ) -> Option<Self> {
        let sessions = tradingview_feed::live::sessions(&symbols, base)?;
        let inbox = Arc::new(LiveInbox::default());
        let shutdown = Arc::new(AtomicBool::new(false));
        for (session, parse, mode) in sessions {
            let thread_shutdown = Arc::clone(&shutdown);
            let thread_inbox = Arc::clone(&inbox);
            let notify = notify.clone();
            std::thread::spawn(move || {
                ws::run_linked_with(
                    &session,
                    tradingview_feed::live::HANDSHAKE,
                    &thread_shutdown,
                    |_| {},
                    |frame| {
                        let updates = parse(frame);
                        if !updates.is_empty() {
                            for (symbol, kline) in updates {
                                thread_inbox.push(symbol, mode, kline);
                            }
                            notify.notify_after(live_repaint_delay());
                        }
                        true
                    },
                );
            });
        }
        let symbols = symbols
            .into_iter()
            .map(|(symbol, mode)| (VenueSymbol::new(DataSource::TradingView, &symbol), mode))
            .collect();
        Some(Self {
            inbox,
            partial: false,
            signature: (symbols, base),
            shutdown,
        })
    }

    /// The symbols and candle length this feed was opened for, so the owner can tell when a
    /// reconnect is needed.
    pub fn signature(&self) -> &Signature {
        &self.signature
    }
}

impl Drop for LiveFeed {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_focused_window_gets_the_fast_redraw() {
        super::note_window_focused();
        assert_eq!(super::live_repaint_delay(), super::LIVE_REPAINT);
    }

    use super::*;
    use degenview_market_core::DataSource;

    /// The feed the app opens for `listing`; `None` when its venue has no candle stream.
    fn connect(
        listing: impl Into<Listing>,
        symbols: &[&str],
        base: Timeframe,
        notify: Notify,
    ) -> Option<LiveFeed> {
        let listing = listing.into();
        let stream = crate::service::for_source(listing.source).candle_stream()?;
        let symbols = symbols
            .iter()
            .map(|symbol| VenueSymbol::new(listing.source, symbol))
            .collect();
        LiveFeed::connect(stream, listing, symbols, base, notify)
    }

    fn kline(open_time: i64, close: f64) -> Kline {
        Kline {
            open_time,
            close_time: open_time + 3_599_999,
            open: 1.0,
            high: 2.0,
            low: 0.5,
            close,
            volume: 1.0,
        }
    }

    /// Run with `cargo test --lib live::tests::live_tradingview -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs the network"]
    fn live_tradingview_streams_the_forming_candle() {
        let feed = LiveFeed::connect_tradingview(
            vec![("BINANCE:BTCUSDT".to_owned(), SessionMode::Regular)],
            Timeframe::MINUTE_1,
            Notify::new(|| {}),
        )
        .expect("TradingView streams one-minute candles");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        loop {
            if let Some((symbol, _, kline)) = feed.inbox.drain().pop() {
                assert_eq!(symbol, "BINANCE:BTCUSDT");
                assert!(kline.close > 0.0 && kline.close_time > kline.open_time);
                return;
            }
            assert!(std::time::Instant::now() < deadline, "no candle in 20 s");
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    }

    #[test]
    fn the_inbox_keeps_only_the_latest_update_of_a_bar() {
        let inbox = LiveInbox::default();
        for tick in 0..10_000 {
            inbox.push(
                "BTCUSDT".into(),
                SessionMode::Regular,
                kline(1_000, f64::from(tick)),
            );
        }
        let drained = inbox.drain();
        assert_eq!(drained.len(), 1);
        assert_eq!(drained[0].2.close, 9_999.0);
        assert!(inbox.drain().is_empty());
    }

    #[test]
    fn the_same_symbol_in_another_session_mode_is_another_feed_signature() {
        let regular = vec![("NASDAQ:AAPL".to_owned(), SessionMode::Regular)];
        let extended = vec![("NASDAQ:AAPL".to_owned(), SessionMode::Extended)];
        assert_ne!(
            (regular.clone(), Timeframe::MINUTE_1),
            (extended, Timeframe::MINUTE_1),
            "a mode switch must reconnect the feed"
        );
        assert_eq!(
            (regular.clone(), Timeframe::MINUTE_1),
            (regular, Timeframe::MINUTE_1)
        );
    }

    #[test]
    fn the_inbox_hands_over_older_bars_first() {
        let inbox = LiveInbox::default();
        inbox.push("ETHUSDT".into(), SessionMode::Regular, kline(2_000, 1.0));
        inbox.push("BTCUSDT".into(), SessionMode::Regular, kline(2_000, 2.0));
        inbox.push("BTCUSDT".into(), SessionMode::Regular, kline(1_000, 3.0));
        let order: Vec<_> = inbox
            .drain()
            .into_iter()
            .map(|(symbol, _, kline)| (kline.open_time, symbol))
            .collect();
        assert_eq!(
            order,
            [
                (1_000, "BTCUSDT".to_string()),
                (2_000, "BTCUSDT".to_string()),
                (2_000, "ETHUSDT".to_string())
            ]
        );
    }

    #[test]
    fn an_unread_inbox_stops_growing_at_its_capacity() {
        let inbox = LiveInbox::default();
        for bar in 0..(INBOX_CAPACITY as i64 + 500) {
            inbox.push(
                "BTCUSDT".into(),
                SessionMode::Regular,
                kline(bar * 3_600_000, 1.0),
            );
        }
        let drained = inbox.drain();
        assert_eq!(drained.len(), INBOX_CAPACITY);
        // The newest bars survive.
        assert_eq!(
            drained.last().unwrap().2.open_time,
            (INBOX_CAPACITY as i64 + 499) * 3_600_000
        );
    }

    /// Run with `cargo test --lib live::tests::live_binance_perpetual -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs the network"]
    fn live_binance_perpetual_streams_the_forming_candle() {
        let feed = connect(
            Listing::BINANCE_PERPETUAL,
            &["BTCUSDT.P"],
            Timeframe::MINUTE_1,
            Notify::new(|| {}),
        )
        .expect("Binance streams one-minute candles");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            if let Some((symbol, _mode, kline)) = feed.inbox.drain().pop() {
                assert_eq!(symbol, "BTCUSDT.P");
                assert!(kline.close > 0.0 && kline.close_time > kline.open_time);
                return;
            }
            assert!(std::time::Instant::now() < deadline, "no candle in 30 s");
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    }

    /// Run with `cargo test --lib live::tests::live_biquote -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs the network"]
    fn live_biquote_streams_what_it_sees_of_the_forming_candle_past_the_server_pings() {
        // A coin ticks at the weekend too.
        let feed = connect(
            DataSource::Biquote,
            &["BTCUSD"],
            Timeframe::MINUTE_1,
            Notify::new(|| {}),
        )
        .expect("biquote streams one-minute candles");
        assert!(feed.partial);
        // Longer than the 30 seconds after which the server closes a client that pinged once
        // and fell silent.
        let started = std::time::Instant::now();
        let mut heard = Vec::new();
        while started.elapsed() < std::time::Duration::from_secs(75) {
            if let Some((symbol, _mode, kline)) = feed.inbox.drain().pop() {
                assert_eq!(symbol, "BTCUSD");
                assert!(kline.low > 0.0 && kline.high >= kline.close);
                heard.push(started.elapsed().as_secs());
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        println!("{} updates, last at {:?} s", heard.len(), heard.last());
        assert!(heard.last().is_some_and(|at| *at > 60));
    }

    /// Run with `cargo test --lib live::tests::live_bitstamp -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs the network"]
    fn live_bitstamp_trades_build_the_forming_candle() {
        let feed = connect(
            DataSource::Bitstamp,
            &["BTCUSD"],
            Timeframe::MINUTE_1,
            Notify::new(|| {}),
        )
        .expect("Bitstamp streams trades");
        assert!(feed.partial);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        loop {
            if let Some((symbol, _, kline)) = feed.inbox.drain().pop() {
                assert_eq!(symbol, "BTCUSD");
                assert!(kline.low <= kline.close && kline.close <= kline.high);
                return;
            }
            assert!(std::time::Instant::now() < deadline, "no trade in 60 s");
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    }

    /// Run with `cargo test --lib live::tests::live_okx -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs the network"]
    fn live_okx_streams_the_forming_candle() {
        let feed = connect(
            DataSource::Okx,
            &["BTC-USDT"],
            Timeframe::MINUTE_1,
            Notify::new(|| {}),
        )
        .expect("OKX streams one-minute candles");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            if let Some((symbol, _, kline)) = feed.inbox.drain().pop() {
                assert_eq!(symbol, "BTC-USDT");
                assert!(kline.close > 0.0 && kline.close_time > kline.open_time);
                return;
            }
            assert!(std::time::Instant::now() < deadline, "no candle in 30 s");
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    }

    /// Run with `cargo test --lib live::tests::live_kraken -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs the network"]
    fn live_kraken_streams_the_forming_candle() {
        let feed = connect(
            DataSource::Kraken,
            &["BTC/USD"],
            Timeframe::MINUTE_1,
            Notify::new(|| {}),
        )
        .expect("Kraken streams one-minute candles");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        loop {
            if let Some((symbol, _, kline)) = feed.inbox.drain().pop() {
                assert_eq!(symbol, "BTC/USD");
                assert!(kline.close > 0.0 && kline.close_time > kline.open_time);
                return;
            }
            assert!(std::time::Instant::now() < deadline, "no candle in 60 s");
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    }

    /// Run with `cargo test --lib live::tests::live_bybit -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs the network"]
    fn live_bybit_streams_the_forming_candle_of_every_market_asked_for_even_beside_an_unknown_one()
    {
        let feed = connect(
            DataSource::Bybit,
            &["NOPEUSDT", "BTCUSDT", "eth/usdt"],
            Timeframe::MINUTE_1,
            Notify::new(|| {}),
        )
        .expect("Bybit streams one-minute candles");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let mut seen = std::collections::BTreeSet::new();
        while seen.len() < 2 {
            for (symbol, _, kline) in feed.inbox.drain() {
                assert!(kline.close > 0.0 && kline.close_time > kline.open_time);
                seen.insert(symbol);
            }
            assert!(
                std::time::Instant::now() < deadline,
                "only {seen:?} in 60 s"
            );
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        assert_eq!(seen.into_iter().collect::<Vec<_>>(), ["BTCUSDT", "ETHUSDT"]);
    }

    /// Run with `cargo test --lib live::tests::live_bitget -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs the network"]
    fn live_bitget_streams_spot_and_perpetual_candles_beside_an_unknown_market() {
        for (listing, symbols, expected, timeframe) in [
            (
                Listing::spot(DataSource::Bitget),
                ["NOPEUSDT", "BTCUSDT", "eth/usdt"],
                ["BTCUSDT", "ETHUSDT"],
                Timeframe::MINUTE_1,
            ),
            (
                Listing::BITGET_PERPETUAL,
                ["NOPEUSDT.P", "BTCUSDT.P", "ETHUSDT.P"],
                ["BTCUSDT.P", "ETHUSDT.P"],
                Timeframe::DAY_1,
            ),
        ] {
            let feed = connect(listing, &symbols, timeframe, Notify::new(|| {}))
                .expect("Bitget streams candles");
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
            let mut seen = std::collections::BTreeSet::new();
            while seen.len() < 2 {
                for (symbol, _, kline) in feed.inbox.drain() {
                    assert!(kline.close > 0.0 && kline.close_time > kline.open_time);
                    seen.insert(symbol);
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "only {seen:?} in 60 s"
                );
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            assert_eq!(seen.into_iter().collect::<Vec<_>>(), expected);
        }
    }

    /// Run with `cargo test --lib live::tests::live_gate -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs the network"]
    fn live_gate_streams_the_forming_candle_of_every_market_asked_for_even_beside_an_unknown_one() {
        let feed = connect(
            DataSource::Gate,
            &["NOPE_USDT", "BTC_USDT", "eth/usdt"],
            Timeframe::MINUTE_1,
            Notify::new(|| {}),
        )
        .expect("Gate.io streams one-minute candles");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let mut seen = std::collections::BTreeSet::new();
        while seen.len() < 2 {
            for (symbol, _, kline) in feed.inbox.drain() {
                assert!(kline.close > 0.0 && kline.close_time > kline.open_time);
                seen.insert(symbol);
            }
            assert!(
                std::time::Instant::now() < deadline,
                "only {seen:?} in 60 s"
            );
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        assert_eq!(
            seen.into_iter().collect::<Vec<_>>(),
            ["BTC_USDT", "ETH_USDT"]
        );
    }

    /// Run with `cargo test --lib live::tests::live_mexc -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs the network"]
    fn live_mexc_streams_the_forming_candle_of_every_market_asked_for_even_beside_an_unknown_one() {
        let feed = connect(
            DataSource::Mexc,
            &["NOPEUSDT", "BTCUSDT", "eth/usdt"],
            Timeframe::MINUTE_1,
            Notify::new(|| {}),
        )
        .expect("MEXC streams one-minute candles");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let mut seen = std::collections::BTreeSet::new();
        while seen.len() < 2 {
            for (symbol, _, kline) in feed.inbox.drain() {
                assert!(kline.close > 0.0 && kline.close_time > kline.open_time);
                seen.insert(symbol);
            }
            assert!(
                std::time::Instant::now() < deadline,
                "only {seen:?} in 60 s"
            );
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        assert_eq!(seen.into_iter().collect::<Vec<_>>(), ["BTCUSDT", "ETHUSDT"]);
    }

    #[test]
    fn a_source_without_a_candle_stream_opens_none() {
        assert!(
            connect(
                DataSource::Coinbase,
                &["BTC-USD"],
                Timeframe::MINUTE_1,
                Notify::new(|| {})
            )
            .is_none()
        );
        // OKX has no 8-hour bar to stream.
        assert!(
            connect(
                DataSource::Okx,
                &["BTC-USDT"],
                Timeframe::parse("8h").unwrap(),
                Notify::new(|| {})
            )
            .is_none()
        );
    }
}
