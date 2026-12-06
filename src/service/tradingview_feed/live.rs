//! TradingView's chart socket as a live candle feed. The protocol has no multiplexing: one socket
//! carries one series (one symbol at one resolution), so a feed of several symbols is several
//! sessions, up to `MAX_SOCKETS`. A symbol past the cap keeps the chart's periodic refetch.
//!
//! Each socket opens a two-bar series; the server then pushes `du` frames with the forming bar.
//! Heartbeats (`~h~N`) are echoed by the session itself.

use degenview_market::venue::socket::{Frame, Keepalive, Session};
use degenview_market_core::market::session_mode::SessionMode;
use degenview_market_core::{Kline, Timeframe};

use crate::service::net::ws::Handshake;
use crate::service::tradingview_feed::protocol::{
    StreamStatus, decode, frame_candles, parse_frames, stream_status,
};
use crate::service::tradingview_feed::{
    DATA_HOST, DATA_URL, LiveSeries, ORIGIN, USER_AGENT, heartbeat_reply, kline, opening_frames,
    resolution,
};
use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Turns one message of a session into the `(symbol, kline)` updates it carries.
pub(crate) type Parser = Arc<dyn Fn(Frame<'_>) -> Vec<(String, Kline)> + Send + Sync>;

/// What every TradingView socket needs on top of its [`Session`]: the browser headers of the
/// upgrade request and the echo of the server's heartbeats.
pub(crate) const HANDSHAKE: Handshake<'static> = Handshake {
    headers: &[("Origin", ORIGIN), ("User-Agent", USER_AGENT)],
    reply: Some(heartbeat_reply),
};

/// The most sockets one feed opens. TradingView counts connections per client, so this stays small.
pub(super) const MAX_SOCKETS: usize = 8;
/// Bars of history a live series asks for: the forming bar and the one before it.
const BAR_COUNT: usize = 2;

/// Whether the "delayed" notice was already printed; one line per run, not one per socket.
static DELAY_REPORTED: AtomicBool = AtomicBool::new(false);

/// One session per symbol and mode (first `MAX_SOCKETS`, no repeats), each with the parser that
/// names its updates and the mode its bars are tagged with; `None` when TradingView does not
/// serve `base` candles itself.
pub(crate) fn sessions(
    symbols: &[(String, SessionMode)],
    base: Timeframe,
) -> Option<Vec<(Session, Parser, SessionMode)>> {
    let resolution = resolution(base)?;
    let mut seen = BTreeSet::new();
    let sessions: Vec<_> = symbols
        .iter()
        .filter(|(symbol, mode)| {
            seen.insert((symbol.to_uppercase(), *mode == SessionMode::Extended))
        })
        .take(MAX_SOCKETS)
        .map(|(symbol, mode)| {
            let parser: Parser = {
                let symbol = symbol.clone();
                Arc::new(move |frame| match frame {
                    Frame::Text(text) => parse_updates(text, &symbol, base),
                    Frame::Binary(_) => Vec::new(),
                })
            };
            (session(symbol, resolution, *mode), parser, *mode)
        })
        .collect();
    (!sessions.is_empty()).then_some(sessions)
}

/// The session of one series. The `cs_` id is made once: it only has to be unique on its socket,
/// and a reconnect is a new socket.
fn session(symbol: &str, resolution: &'static str, mode: SessionMode) -> Session {
    let series = LiveSeries {
        symbol,
        resolution,
        adjustment: "splits",
        session: mode,
    };
    let (_chart_session, subscribe) = opening_frames(&series, BAR_COUNT);
    Session {
        url: DATA_URL.to_owned(),
        host: DATA_HOST.to_owned(),
        port: 443,
        subscribe,
        // The server's heartbeats arrive every half minute or so, closed market or not, and count
        // as data; a socket that hears nothing for this long is dead.
        max_data_silence: Duration::from_secs(120),
        keepalive: Keepalive::Frame,
    }
}

/// The candles in one message as `(symbol, kline)`, oldest first. Also notes, once, that the
/// provider streams this market with a delay.
fn parse_updates(text: &str, symbol: &str, base: Timeframe) -> Vec<(String, Kline)> {
    let Ok(payloads) = parse_frames(text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for payload in payloads {
        let Ok(frame) = decode(payload) else {
            continue;
        };
        if let Some(StreamStatus::Delayed { seconds }) = stream_status(&frame) {
            note_delay(symbol, seconds);
        }
        out.extend(
            frame_candles(&frame)
                .iter()
                .map(|candle| (symbol.to_owned(), kline(candle, base))),
        );
    }
    out.sort_by_key(|(_, kline)| kline.open_time);
    out
}

fn note_delay(symbol: &str, seconds: u64) {
    if !DELAY_REPORTED.swap(true, Ordering::Relaxed) {
        eprintln!(
            "TradingView streams {symbol} with a {seconds} s delay (the provider's licence for an \
             anonymous session)."
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::tradingview_feed::protocol::frame;
    use serde_json::{Value, json};

    fn du(rows: &[(i64, f64, f64, f64, f64, f64)]) -> String {
        let s: Vec<Value> = rows
            .iter()
            .enumerate()
            .map(|(index, (t, o, h, l, c, v))| json!({"i": index, "v": [t, o, h, l, c, v]}))
            .collect();
        frame(&json!({"m": "du", "p": ["cs_x", {"sds_1": {"s": s}}]}).to_string())
    }

    #[test]
    fn one_symbol_in_two_modes_is_two_sockets_and_a_repeat_is_not() {
        let symbol = |name: &str, mode| (name.to_owned(), mode);
        let sessions = sessions(
            &[
                symbol("NASDAQ:AAPL", SessionMode::Regular),
                symbol("NASDAQ:AAPL", SessionMode::Extended),
                symbol("nasdaq:aapl", SessionMode::Extended),
            ],
            Timeframe::MINUTE_1,
        )
        .unwrap();
        let modes: Vec<SessionMode> = sessions.iter().map(|(_, _, mode)| *mode).collect();
        assert_eq!(modes, [SessionMode::Regular, SessionMode::Extended]);
    }

    #[test]
    fn a_du_frame_becomes_klines_named_after_the_symbol() {
        let text = du(&[
            (1_700_000_000, 1.0, 2.0, 0.5, 1.5, 10.0),
            (1_700_000_060, 1.5, 1.6, 1.4, 1.55, 2.0),
        ]);
        let out = parse_updates(&text, "BINANCE:BTCUSDT", Timeframe::MINUTE_1);
        assert_eq!(out.len(), 2);
        assert_eq!(out[1].0, "BINANCE:BTCUSDT");
        assert_eq!(out[1].1.open_time, 1_700_000_060_000);
        assert_eq!(out[1].1.close_time, 1_700_000_060_000 + 59_999);
        assert_eq!(out[1].1.close, 1.55);
        assert_eq!(out[1].1.volume, 2.0);
    }

    #[test]
    fn heartbeats_and_unframed_noise_make_no_klines() {
        assert!(parse_updates("~m~5~m~~h~42", "X:Y", Timeframe::MINUTE_1).is_empty());
        assert!(parse_updates("garbage", "X:Y", Timeframe::MINUTE_1).is_empty());
        let hello = frame(r#"{"session_id":"s"}"#);
        assert!(parse_updates(&hello, "X:Y", Timeframe::MINUTE_1).is_empty());
    }

    #[test]
    fn the_heartbeat_is_echoed_by_the_session_not_parsed() {
        let reply = HANDSHAKE.reply.expect("a reply hook");
        assert_eq!(reply("~m~5~m~~h~42").as_deref(), Some("~m~5~m~~h~42"));
        assert_eq!(reply(&du(&[(1, 1.0, 1.0, 1.0, 1.0, 1.0)])), None);
    }

    #[test]
    fn a_session_has_the_browser_headers_and_well_framed_opening_messages() {
        let session = session("BINANCE:BTCUSDT", "1", SessionMode::Regular);
        assert_eq!(session.url, DATA_URL);
        assert_eq!(session.host, "data.tradingview.com");
        assert!(
            HANDSHAKE
                .headers
                .contains(&("Origin", "https://data.tradingview.com"))
        );
        assert!(
            HANDSHAKE
                .headers
                .iter()
                .any(|(name, _)| *name == "User-Agent")
        );
        assert_eq!(session.subscribe.len(), 5);
        let methods: Vec<String> = session
            .subscribe
            .iter()
            .map(|message| {
                let payloads = parse_frames(message).expect("framed");
                assert_eq!(payloads.len(), 1);
                let value: Value = serde_json::from_str(payloads[0]).unwrap();
                value["m"].as_str().unwrap().to_owned()
            })
            .collect();
        assert_eq!(
            methods,
            [
                "set_auth_token",
                "set_locale",
                "chart_create_session",
                "resolve_symbol",
                "create_series"
            ]
        );
        let series: Value =
            serde_json::from_str(parse_frames(&session.subscribe[4]).unwrap()[0]).unwrap();
        assert_eq!(series["p"][4], "1");
        assert_eq!(series["p"][5], BAR_COUNT);
        let resolve: Value =
            serde_json::from_str(parse_frames(&session.subscribe[3]).unwrap()[0]).unwrap();
        assert!(
            resolve["p"][2]
                .as_str()
                .unwrap()
                .contains("BINANCE:BTCUSDT")
        );
    }

    #[test]
    fn one_session_per_symbol_up_to_the_cap_and_only_native_timeframes() {
        let many: Vec<(String, SessionMode)> = (0..12)
            .map(|n| (format!("NASDAQ:S{n}"), SessionMode::Regular))
            .collect();
        let out = sessions(&many, Timeframe::HOUR_1).unwrap();
        assert_eq!(out.len(), MAX_SOCKETS);
        let twice = vec![
            ("NASDAQ:AAPL".to_owned(), SessionMode::Regular),
            ("nasdaq:aapl".to_owned(), SessionMode::Regular),
        ];
        assert_eq!(sessions(&twice, Timeframe::DAY_1).unwrap().len(), 1);
        assert!(sessions(&many, Timeframe::parse("8h").unwrap()).is_none());
        assert!(sessions(&[], Timeframe::DAY_1).is_none());
    }

    #[test]
    fn each_session_parser_names_its_own_symbol() {
        let out = sessions(
            &[
                ("NASDAQ:AAPL".to_owned(), SessionMode::Regular),
                ("NASDAQ:MSFT".to_owned(), SessionMode::Regular),
            ],
            Timeframe::MINUTE_1,
        )
        .unwrap();
        let text = du(&[(1_700_000_000, 1.0, 2.0, 0.5, 1.5, 10.0)]);
        let named: Vec<String> = out
            .iter()
            .map(|(_, parse, _)| parse(Frame::Text(&text))[0].0.clone())
            .collect();
        assert_eq!(named, ["NASDAQ:AAPL", "NASDAQ:MSFT"]);
    }
}
