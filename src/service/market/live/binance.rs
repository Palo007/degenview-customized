//! Binance's combined kline stream: the symbols and interval are in the URL, nothing is sent.

use crate::model::{Kline, Timeframe};
use crate::service::net::ws::{Keepalive, Session};
use serde_json::Value;
use std::time::Duration;

const HOST: &str = "stream.binance.com";
const FUTURES_HOST: &str = "fstream.binance.com";
const FUTURES_PATH: &str = "/market/stream";
const MAX_FUTURES_STREAMS: usize = 200;

pub(super) fn session(symbols: &[String], base: Timeframe) -> Session {
    build(HOST, "/stream", symbols, base)
}

/// USDⓈ-M futures: one connection per 200 streams, on the `/market` socket.
pub(super) fn futures_sessions(symbols: &[String], base: Timeframe) -> Vec<Session> {
    symbols
        .chunks(MAX_FUTURES_STREAMS)
        .map(|chunk| build(FUTURES_HOST, FUTURES_PATH, chunk, base))
        .collect()
}

fn build(host: &str, path: &str, symbols: &[String], base: Timeframe) -> Session {
    let interval = base.interval();
    let streams = symbols
        .iter()
        .map(|symbol| format!("{}@kline_{interval}", symbol.to_lowercase()))
        .collect::<Vec<_>>()
        .join("/");
    Session {
        headers: Vec::new(),
        reply: None,
        url: format!("wss://{host}{path}?streams={streams}"),
        host: host.to_owned(),
        port: 443,
        subscribe: Vec::new(),
        max_data_silence: Duration::from_secs(60),
        keepalive: Keepalive::Frame,
    }
}

/// `{"stream":"btcusdt@kline_1h","data":{"k":{"t","o","h","l","c","v",…}}}`.
pub(super) fn parse_kline(text: &str) -> Option<(String, Kline)> {
    let value: Value = serde_json::from_str(text).ok()?;
    let stream = value.get("stream")?.as_str()?;
    let symbol = stream.split('@').next()?.to_uppercase();
    let k = value.pointer("/data/k")?;
    let t = k.get("t").and_then(Value::as_i64)?;
    // `T` is the bar's last millisecond, as in the REST rows. Without it the forming bar would read
    // as already closed (`close_time <= now`) and Pine would rebuild on every tick.
    let close_time = k.get("T").and_then(Value::as_i64).unwrap_or(t);
    let open = k.get("o").and_then(Value::as_str)?.parse().ok()?;
    let high = k.get("h").and_then(Value::as_str)?.parse().ok()?;
    let low = k.get("l").and_then(Value::as_str)?.parse().ok()?;
    let close = k.get("c").and_then(Value::as_str)?.parse().ok()?;
    let volume = k.get("v").and_then(Value::as_str)?.parse().ok()?;
    Some((
        symbol,
        Kline {
            open_time: t,
            close_time,
            open,
            high,
            low,
            close,
            volume,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_symbols_and_interval_are_in_the_url() {
        let session = session(&["BTCUSDT".into(), "ETHUSDT".into()], Timeframe::HOUR_1);
        assert_eq!(
            session.url,
            "wss://stream.binance.com/stream?streams=btcusdt@kline_1h/ethusdt@kline_1h"
        );
        assert!(session.subscribe.is_empty());
    }

    #[test]
    fn futures_streams_use_the_market_socket() {
        let sessions = futures_sessions(&["BTCUSDT".into(), "ETHUSDT".into()], Timeframe::MINUTE_1);
        assert_eq!(sessions.len(), 1);
        assert_eq!(
            sessions[0].url,
            "wss://fstream.binance.com/market/stream?streams=btcusdt@kline_1m/ethusdt@kline_1m"
        );
        assert_eq!(sessions[0].host, "fstream.binance.com");
    }

    #[test]
    fn futures_symbols_are_split_at_200_streams() {
        let symbols: Vec<String> = (0..450).map(|i| format!("S{i}USDT")).collect();
        let sizes: Vec<usize> = futures_sessions(&symbols, Timeframe::MINUTE_1)
            .iter()
            .map(|s| s.url.matches("@kline_").count())
            .collect();
        assert_eq!(sizes, [200, 200, 50]);
    }

    #[test]
    fn parses_futures_kline_message() {
        let text = r#"{"stream":"btcusdt@kline_1m","data":{"e":"kline","E":1700000030000,"s":"BTCUSDT","k":{"t":1700000000000,"T":1700000059999,"s":"BTCUSDT","i":"1m","o":"36000.10","h":"36010.00","l":"35990.50","c":"36005.20","v":"12.345","n":10,"x":false,"q":"1","V":"1","Q":"1","B":"0"}}}"#;
        let (symbol, kline) = parse_kline(text).expect("parse");
        assert_eq!(symbol, "BTCUSDT");
        assert_eq!(kline.open_time, 1_700_000_000_000);
        assert_eq!(kline.close_time, 1_700_000_059_999);
        assert_eq!(kline.open, 36000.10);
        assert_eq!(kline.close, 36005.20);
        assert_eq!(kline.volume, 12.345);
    }

    #[test]
    #[ignore = "needs the network"]
    fn live_futures_kline_arrives() {
        use std::sync::atomic::AtomicBool;
        use std::sync::{Arc, mpsc};
        let session = futures_sessions(&["BTCUSDT".into()], Timeframe::MINUTE_1).remove(0);
        let shutdown = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel();
        let stop = Arc::clone(&shutdown);
        std::thread::spawn(move || {
            session.run(&stop, |text| {
                let _ = tx.send(text.to_owned());
                false
            });
        });
        let got = rx.recv_timeout(Duration::from_secs(15));
        shutdown.store(true, std::sync::atomic::Ordering::SeqCst);
        let text = got.expect("a frame within 15 s");
        assert!(text.contains("kline"), "{text}");
    }

    #[test]
    fn parses_kline_stream_message() {
        let text = r#"{"stream":"btcusdt@kline_1h","data":{"k":{"t":1700000000000,"T":1700003599999,"o":"10","h":"12","l":"9","c":"11","v":"42.5","q":"0","x":false}}}"#;
        let (symbol, kline) = parse_kline(text).expect("parse");
        assert_eq!(symbol, "BTCUSDT");
        assert_eq!(kline.open_time, 1_700_000_000_000);
        assert_eq!(kline.close_time, 1_700_003_599_999);
        assert_eq!(kline.high, 12.0);
        assert_eq!(kline.low, 9.0);
        assert_eq!(kline.close, 11.0);
        assert_eq!(kline.volume, 42.5);
    }

    #[test]
    fn a_message_without_a_close_time_falls_back_to_the_open_time() {
        let text = r#"{"stream":"btcusdt@kline_1h","data":{"k":{"t":1700000000000,"o":"10","h":"12","l":"9","c":"11","v":"1"}}}"#;
        let (_, kline) = parse_kline(text).expect("parse");
        assert_eq!(kline.close_time, 1_700_000_000_000);
    }
}
