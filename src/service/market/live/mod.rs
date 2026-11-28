use crate::lock::lock;
use crate::model::{DataSource, Kline, SessionMode, Timeframe};
use crate::service::net::ws::{Frame, Session};
use eframe::egui;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

mod binance;
mod bybit;
mod gateio;
mod kraken;
mod mexc;
mod okx;
mod tradingview;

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
    LAST_FOCUSED_MS.store(crate::model::watchlist::now_ms(), Ordering::Relaxed);
}

/// How long a live tick may wait for its redraw: short while the app is in use, longer behind
/// other apps.
fn live_repaint_delay() -> std::time::Duration {
    let since = crate::model::watchlist::now_ms() - LAST_FOCUSED_MS.load(Ordering::Relaxed);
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

/// Turns one message of an exchange's stream into `(symbol, kline)`.
type Parser = Arc<dyn Fn(Frame<'_>) -> Vec<(String, Kline)> + Send + Sync>;

/// A parser of text messages.
fn text_parser(parse: impl Fn(&str) -> Option<(String, Kline)> + Send + Sync + 'static) -> Parser {
    Arc::new(move |frame| match frame {
        Frame::Text(text) => parse(text).into_iter().collect(),
        Frame::Binary(_) => Vec::new(),
    })
}

/// A kline feed for one workspace's charts of one source: background threads (one per connection:
/// an exchange that caps the topics of a connection gets several) that reconnect with backoff and
/// put `(symbol, kline)` updates in the inbox.
pub struct LiveFeed {
    pub inbox: Arc<LiveInbox>,
    signature: (Vec<(String, SessionMode)>, Timeframe),
    shutdown: Arc<AtomicBool>,
}

impl LiveFeed {
    /// Opens the stream of `base` candles for `symbols`, each with the hours it is streamed in
    /// (only TradingView serves a session apart; the other sources take every mode as Regular);
    /// `None` when `source` streams none.
    pub fn connect(
        source: DataSource,
        symbols: Vec<(String, SessionMode)>,
        base: Timeframe,
        ctx: egui::Context,
    ) -> Option<Self> {
        let shared =
            |sessions: Vec<Session>, parse: Parser| -> Vec<(Session, Parser, SessionMode)> {
                sessions
                    .into_iter()
                    .map(|session| (session, Arc::clone(&parse), SessionMode::Regular))
                    .collect()
            };
        let names: Vec<String> = symbols.iter().map(|(symbol, _)| symbol.clone()).collect();
        let sessions: Vec<(Session, Parser, SessionMode)> = match source {
            DataSource::Binance => shared(
                vec![binance::session(&names, base)],
                text_parser(binance::parse_kline),
            ),
            DataSource::BinanceUsdm => shared(
                binance::futures_sessions(&names, base),
                text_parser(binance::parse_kline),
            ),
            DataSource::Okx => shared(
                vec![okx::session(&names, base)?],
                text_parser(move |text| okx::parse_kline(text, base)),
            ),
            DataSource::Kraken => shared(
                vec![kraken::session(&names, base)?],
                text_parser(move |text| kraken::parse_kline(text, base)),
            ),
            DataSource::Bybit => shared(
                vec![bybit::session(&names, base)?],
                text_parser(bybit::parse_kline),
            ),
            DataSource::Gate => shared(
                vec![gateio::session(&names, base)?],
                text_parser(move |text| gateio::parse_kline(text, base)),
            ),
            DataSource::Mexc => shared(
                mexc::sessions(&names, base)?,
                Arc::new(move |frame| mexc::parse_kline(frame, base).into_iter().collect()),
            ),
            // One socket per symbol; the symbols past the cap keep the chart's refetch.
            DataSource::TradingView => tradingview::sessions(&symbols, base)?,
            _ => return None,
        };
        let inbox = Arc::new(LiveInbox::default());
        let shutdown = Arc::new(AtomicBool::new(false));
        for (session, parse, mode) in sessions {
            let thread_shutdown = Arc::clone(&shutdown);
            let thread_inbox = Arc::clone(&inbox);
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                session.run_frames(&thread_shutdown, |frame| {
                    let updates = parse(frame);
                    if !updates.is_empty() {
                        for (symbol, kline) in updates {
                            thread_inbox.push(symbol, mode, kline);
                        }
                        // Ticks arrive many times a second; one redraw per short window
                        // shows them all without redrawing on every frame of the socket.
                        ctx.request_repaint_after(live_repaint_delay());
                    }
                    true
                });
            });
        }
        Some(Self {
            inbox,
            signature: (symbols, base),
            shutdown,
        })
    }

    /// The symbols and candle length this feed was opened for, so the owner can tell when a
    /// reconnect is needed.
    pub fn signature(&self) -> &(Vec<(String, SessionMode)>, Timeframe) {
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

    /// Run with `cargo test --lib live::tests::live_okx -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs the network"]
    fn live_okx_streams_the_forming_candle() {
        let feed = LiveFeed::connect(
            DataSource::Okx,
            vec![("BTC-USDT".to_owned(), SessionMode::Regular)],
            Timeframe::MINUTE_1,
            egui::Context::default(),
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
        let feed = LiveFeed::connect(
            DataSource::Kraken,
            vec![("BTC/USD".to_owned(), SessionMode::Regular)],
            Timeframe::MINUTE_1,
            egui::Context::default(),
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
        let feed = LiveFeed::connect(
            DataSource::Bybit,
            vec![
                ("NOPEUSDT".to_owned(), SessionMode::Regular),
                ("BTCUSDT".to_owned(), SessionMode::Regular),
                ("eth/usdt".to_owned(), SessionMode::Regular),
            ],
            Timeframe::MINUTE_1,
            egui::Context::default(),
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

    /// Run with `cargo test --lib live::tests::live_gate -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs the network"]
    fn live_gate_streams_the_forming_candle_of_every_market_asked_for_even_beside_an_unknown_one() {
        let feed = LiveFeed::connect(
            DataSource::Gate,
            vec![
                ("NOPE_USDT".to_owned(), SessionMode::Regular),
                ("BTC_USDT".to_owned(), SessionMode::Regular),
                ("eth/usdt".to_owned(), SessionMode::Regular),
            ],
            Timeframe::MINUTE_1,
            egui::Context::default(),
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
        let feed = LiveFeed::connect(
            DataSource::Mexc,
            vec![
                ("NOPEUSDT".to_owned(), SessionMode::Regular),
                ("BTCUSDT".to_owned(), SessionMode::Regular),
                ("eth/usdt".to_owned(), SessionMode::Regular),
            ],
            Timeframe::MINUTE_1,
            egui::Context::default(),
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

    /// Run with `cargo test --lib live::tests::live_tradingview -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs the network"]
    fn live_tradingview_streams_the_forming_candle() {
        let feed = LiveFeed::connect(
            DataSource::TradingView,
            vec![("BINANCE:BTCUSDT".to_owned(), SessionMode::Regular)],
            Timeframe::MINUTE_1,
            egui::Context::default(),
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
    fn a_source_without_a_candle_stream_opens_none() {
        assert!(
            LiveFeed::connect(
                DataSource::Coinbase,
                vec![("BTC-USD".to_owned(), SessionMode::Regular)],
                Timeframe::MINUTE_1,
                egui::Context::default()
            )
            .is_none()
        );
        // OKX has no 8-hour bar to stream.
        assert!(
            LiveFeed::connect(
                DataSource::Okx,
                vec![("BTC-USDT".to_owned(), SessionMode::Regular)],
                Timeframe::parse("8h").unwrap(),
                egui::Context::default()
            )
            .is_none()
        );
    }
}
