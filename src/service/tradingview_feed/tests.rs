use super::client::{
    ANONYMOUS_MAX_BARS, Link, Series, history_over, initial_bars, opening_frames, range_argument,
    session_id,
};
use super::protocol::*;
use super::search::{Cooldown, Listing, clean_text, logo_url, parse_listings, search_url};
use super::{NATIVE_RESOLUTIONS, fetch, kline, resolution};
use crate::pine::time::trading_session::MarketSessions;
use degenview_market::error::{ErrorKind, ProviderError};
use degenview_market::ports::http::Error as HttpError;
use degenview_market::venue::candles::CandleRequest;
use degenview_market_core::market::session_mode::SessionMode;
use degenview_market_core::{DataSource, Kline, Timeframe, VenueSymbol};

fn aapl() -> VenueSymbol {
    VenueSymbol::new(DataSource::TradingView, "NASDAQ:AAPL")
}
use serde_json::json;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

fn update(method: &str, rows: &[serde_json::Value]) -> ServerFrame {
    let candles: Vec<_> = rows.iter().map(|v| json!({ "v": v })).collect();
    let payload = json!({ "m": method, "p": ["cs", { "sds_1": { "s": candles } }] });
    decode(&payload.to_string()).unwrap()
}

#[test]
fn encodes_one_method_with_its_string_length() {
    let body = r#"{"m":"set_auth_token","p":["token"]}"#;
    assert_eq!(
        encode("set_auth_token", json!(["token"])),
        format!("~m~{}~m~{body}", body.len())
    );
}

#[test]
fn length_counts_utf16_units_not_bytes() {
    // U+1F600 is 4 bytes in UTF-8 and 2 UTF-16 units; "é" is 2 bytes and 1 unit.
    assert_eq!(frame("é😀"), "~m~3~m~é😀");
    let two = format!("{}{}", frame("é😀"), frame("x"));
    assert_eq!(parse_frames(&two).unwrap(), vec!["é😀", "x"]);
}

#[test]
fn splits_concatenated_frames_and_echoes_heartbeats_exactly() {
    let batch = format!("{}{}", heartbeat_frame("~h~42"), encode("x", json!([1])));
    assert_eq!(
        parse_frames(&batch).unwrap(),
        vec!["~h~42", r#"{"m":"x","p":[1]}"#]
    );
    assert_eq!(
        decode("~h~42").unwrap(),
        ServerFrame::Heartbeat("~h~42".into())
    );
    assert_eq!(heartbeat_reply(&batch).unwrap(), "~m~5~m~~h~42");
    assert_eq!(heartbeat_reply(&encode("x", json!([1]))), None);
    assert_eq!(heartbeat_reply("not framed"), None);
}

#[test]
fn reads_the_handshake_as_hello_and_named_messages_as_commands() {
    assert_eq!(
        decode(r#"{"session_id":"abc"}"#).unwrap(),
        ServerFrame::Hello
    );
    assert_eq!(
        decode(r#"{"m":"series_completed","p":["cs","sds_1"]}"#).unwrap(),
        ServerFrame::Message {
            method: "series_completed".into(),
            params: vec![json!("cs"), json!("sds_1")],
        }
    );
}

#[test]
fn rejects_truncated_and_unterminated_lengths() {
    assert_eq!(parse_frames("~m~10~m~short"), Err(FrameError::Short));
    assert_eq!(parse_frames("~m~4"), Err(FrameError::Unterminated));
    assert_eq!(parse_frames("nope"), Err(FrameError::NoPrefix));
    assert_eq!(parse_frames("~m~x~m~a"), Err(FrameError::BadLength));
    // A cut inside a surrogate pair is short, not a panic.
    assert_eq!(parse_frames("~m~1~m~😀"), Err(FrameError::Short));
}

#[test]
fn reads_explicit_completion_status_without_inferring_real_time() {
    let status = |mode: Option<&str>| {
        let mut params = vec![json!("cs"), json!("sds_1")];
        params.extend(mode.map(|m| json!(m)));
        stream_status(&ServerFrame::Message {
            method: "series_completed".into(),
            params,
        })
    };
    assert_eq!(status(Some("streaming")), Some(StreamStatus::Live));
    assert_eq!(
        status(Some("delayed_streaming_600")),
        Some(StreamStatus::Delayed { seconds: 600 })
    );
    assert_eq!(
        status(Some("delayed_streaming_900")),
        Some(StreamStatus::Delayed { seconds: 900 })
    );
    assert_eq!(
        status(Some("delayed_streaming_nope")),
        Some(StreamStatus::Unknown)
    );
    assert_eq!(status(Some("end_of_data")), Some(StreamStatus::Unknown));
    assert_eq!(status(None), Some(StreamStatus::Unknown));
    assert_eq!(stream_status(&update("du", &[])), None);
}

#[test]
fn converts_candle_seconds_to_milliseconds_and_keeps_ohlcv() {
    let candles = frame_candles(&update(
        "timescale_update",
        &[json!([1_700_000_000, 1, 2, 0.5, 1.5, 10])],
    ));
    assert_eq!(
        candles,
        vec![Candle {
            open_time_ms: 1_700_000_000_000,
            open: 1.0,
            high: 2.0,
            low: 0.5,
            close: 1.5,
            volume: Some(10.0),
        }]
    );
}

#[test]
fn streams_du_updates_and_ignores_incomplete_candles() {
    let candles = frame_candles(&update(
        "du",
        &[
            json!([1_700_000_060, 2, 3, 1, 2.5, 4]),
            json!([1_700_000_120, 2, 3]),
        ],
    ));
    assert_eq!(candles.len(), 1);
    assert_eq!(candles[0].open_time_ms, 1_700_000_060_000);
    assert_eq!(candles[0].close, 2.5);
}

#[test]
fn indices_keep_complete_ohlc_with_missing_volume() {
    let candles = frame_candles(&update(
        "timescale_update",
        &[
            json!([1_700_000_000, 1, 2, 0.5, 1.5]),
            json!([1_700_000_060, 2, 3, 1.5, 2.5, null]),
            json!([1_700_000_120, 3, 4, 2.5, 3.5, 0]),
            json!([1_700_000_180, 3, 4, 2.5, 3.5, -1]),
        ],
    ));
    let seen: Vec<_> = candles.iter().map(|c| (c.close, c.volume)).collect();
    assert_eq!(seen, vec![(1.5, None), (2.5, None), (3.5, Some(0.0))]);
    // A missing volume charts as zero.
    assert_eq!(kline(&candles[0], Timeframe::MINUTE_1).volume, 0.0);
}

#[test]
fn a_non_finite_or_non_numeric_candle_is_dropped_alone() {
    let candles = frame_candles(&update(
        "timescale_update",
        &[
            json!([1_700_000_000, 1, 2, 0.5, 1.5, 1]),
            json!([1_700_000_060, "x", 2, 1, 1.5, 1]),
            json!([1_700_000_120, null, 2, 1, 1.5, 1]),
            json!([1_700_000_180, 3, 4, 2.5, 3.5, 1]),
        ],
    ));
    assert_eq!(candles.len(), 2);
}

#[test]
fn non_data_methods_and_malformed_payloads_produce_no_candles() {
    assert!(frame_candles(&update("series_completed", &[])).is_empty());
    let odd = decode(r#"{"m":"timescale_update","p":["cs",42]}"#).unwrap();
    assert!(frame_candles(&odd).is_empty());
}

#[test]
fn refusals_are_mapped_by_their_reason() {
    let refusal = |method: &str, params: serde_json::Value| {
        frame_refusal(&ServerFrame::Message {
            method: method.into(),
            params: params.as_array().unwrap().clone(),
        })
    };
    assert!(matches!(
        refusal(
            "symbol_error",
            json!(["cs", "sds_sym_1", "Not entitled to this data"])
        ),
        Some(Refusal::AccessDenied(_))
    ));
    assert!(matches!(
        refusal("symbol_error", json!(["cs", "sds_sym_1", "invalid symbol"])),
        Some(Refusal::NotFound(_))
    ));
    assert!(matches!(
        refusal(
            "series_error",
            json!(["cs", "sds_1", "s1", "Unsupported resolution 7"])
        ),
        Some(Refusal::UnsupportedInterval(_))
    ));
    assert!(matches!(
        refusal("series_error", json!(["cs", "sds_1", "s1", "boom"])),
        Some(Refusal::Other(_))
    ));
    assert!(matches!(
        refusal("critical_error", json!([])),
        Some(Refusal::Other(_))
    ));
    assert_eq!(refusal("du", json!([])), None);
}

#[test]
fn natives_map_to_tradingview_resolutions() {
    assert_eq!(resolution(Timeframe::HOUR_1), Some("60"));
    assert_eq!(resolution(Timeframe::HOUR_4), Some("240"));
    assert_eq!(resolution(Timeframe::DAY_1), Some("D"));
    assert_eq!(resolution(Timeframe::MONTH_1), Some("M"));
    assert_eq!(resolution(Timeframe::HOUR_8), None);
    assert_eq!(NATIVE_RESOLUTIONS.len(), 9);
}

#[test]
fn a_length_it_lacks_is_an_error_not_a_neighbour() {
    let symbol = aapl();
    let error = fetch(
        &CandleRequest::latest(&symbol, Timeframe::HOUR_8, 10),
        SessionMode::Regular,
    )
    .unwrap_err();
    assert!(error.is_unsupported_interval(), "{error:?}");
    let error = fetch(
        &CandleRequest::between(&symbol, Timeframe::HOUR_12, 0, 1, 10),
        SessionMode::Regular,
    )
    .unwrap_err();
    assert!(error.is_unsupported_interval(), "{error:?}");
}

#[test]
fn close_times_end_just_before_the_next_open() {
    let candle = Candle {
        open_time_ms: 1_700_000_000_000,
        open: 1.0,
        high: 1.0,
        low: 1.0,
        close: 1.0,
        volume: None,
    };
    assert_eq!(
        kline(&candle, Timeframe::MINUTE_5).close_time,
        1_700_000_000_000 + 300_000 - 1
    );
    let daily = Candle {
        open_time_ms: 1_699_920_000_000,
        ..candle
    };
    assert_eq!(
        kline(&daily, Timeframe::DAY_1).close_time,
        1_699_920_000_000 + 86_400_000 - 1
    );
}

#[test]
fn opening_sequence_matches_the_protocol() {
    let series = Series {
        symbol: "NASDAQ:AAPL",
        resolution: "60",
        adjustment: "splits",
        session: SessionMode::Regular,
    };
    let (cs, frames) = opening_frames(&series, 300);
    assert!(cs.starts_with("cs_") && cs.len() == 15);
    assert_eq!(frames.len(), 5);
    let payloads: Vec<_> = frames
        .iter()
        .map(|f| decode(parse_frames(f).unwrap()[0]).unwrap())
        .collect();
    let method = |i: usize| match &payloads[i] {
        ServerFrame::Message { method, .. } => method.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(
        (0..5).map(method).collect::<Vec<_>>(),
        [
            "set_auth_token",
            "set_locale",
            "chart_create_session",
            "resolve_symbol",
            "create_series"
        ]
    );
    let ServerFrame::Message { params, .. } = &payloads[3] else {
        unreachable!()
    };
    let resolve = params[2].as_str().unwrap();
    assert!(resolve.starts_with('='));
    let spec: serde_json::Value = serde_json::from_str(&resolve[1..]).unwrap();
    assert_eq!(spec["symbol"], "NASDAQ:AAPL");
    assert_eq!(spec["adjustment"], "splits");
    assert_eq!(spec["backadjustment"], "default");
    let ServerFrame::Message { params, .. } = &payloads[4] else {
        unreachable!()
    };
    assert_eq!(params[4], "60");
    assert_eq!(params[5], 300);
}

#[test]
fn session_ids_are_twelve_lowercase_alphanumerics() {
    let id = session_id("cs_");
    assert!(
        id[3..]
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
    );
    assert_ne!(id, session_id("cs_"));
}

#[test]
fn bar_counts_and_ranges_are_clamped() {
    assert_eq!(initial_bars(None, 300, 60_000), 300);
    assert_eq!(initial_bars(None, 1, 60_000), 2);
    assert_eq!(initial_bars(None, 99_999, 60_000), ANONYMOUS_MAX_BARS);
    // 10 bars of range, times 1.5, plus the count.
    assert_eq!(initial_bars(Some((0, 600_000)), 5, 60_000), 20);
    assert_eq!(
        initial_bars(Some((0, i64::MAX / 4)), 5, 60_000),
        ANONYMOUS_MAX_BARS
    );
    assert_eq!(
        range_argument(1_700_000_000_000, 1_700_000_060_000),
        "r,1700000000:1700000059"
    );
}

// ---- history over a scripted link -------------------------------------------------------

struct Script {
    /// What the server sends, one entry per `recv`; `None` is a quiet moment.
    inbox: VecDeque<Option<String>>,
    sent: Vec<String>,
}

impl Script {
    fn new(inbox: Vec<Option<String>>) -> Self {
        Self {
            inbox: inbox.into(),
            sent: Vec::new(),
        }
    }

    fn methods(&self) -> Vec<String> {
        self.sent
            .iter()
            .filter_map(|f| match decode(parse_frames(f).ok()?.first()?).ok()? {
                ServerFrame::Message { method, .. } => Some(method),
                _ => None,
            })
            .collect()
    }
}

impl Link for Script {
    fn send(&mut self, frame: String) -> Result<(), ProviderError> {
        self.sent.push(frame);
        Ok(())
    }

    fn recv(&mut self) -> Result<Option<String>, ProviderError> {
        match self.inbox.pop_front() {
            Some(message) => Ok(message),
            None => Err(ProviderError::interrupted(DataSource::TradingView)),
        }
    }
}

fn timescale(seconds: &[i64]) -> Option<String> {
    let rows: Vec<_> = seconds
        .iter()
        .map(|s| json!([s, 1, 2, 0.5, 1.5, 10]))
        .collect();
    Some(frame(&encode_payload("timescale_update", rows)))
}

fn encode_payload(method: &str, rows: Vec<serde_json::Value>) -> String {
    let candles: Vec<_> = rows.into_iter().map(|v| json!({ "v": v })).collect();
    json!({ "m": method, "p": ["cs", { "sds_1": { "s": candles } }] }).to_string()
}

fn completed() -> Option<String> {
    Some(encode(
        "series_completed",
        json!(["cs", "sds_1", "streaming"]),
    ))
}

fn series() -> Series<'static> {
    Series {
        symbol: "NASDAQ:AAPL",
        resolution: "60",
        adjustment: "splits",
        session: SessionMode::Regular,
    }
}

const T: Duration = Duration::from_secs(5);

#[test]
fn a_count_read_takes_the_newest_bars_and_echoes_heartbeats() {
    let mut link = Script::new(vec![
        Some(heartbeat_frame("~h~1")),
        Some(frame(r#"{"session_id":"abc"}"#)),
        timescale(&[100, 200, 300, 400]),
        completed(),
    ]);
    let got = history_over(&mut link, &series(), None, 2, 3_600_000, T).unwrap();
    assert_eq!(
        got.iter().map(|c| c.open_time_ms).collect::<Vec<_>>(),
        [300_000, 400_000]
    );
    assert!(link.sent.contains(&heartbeat_frame("~h~1")));
    assert!(!link.methods().contains(&"request_more_data".to_owned()));
}

#[test]
fn a_short_read_pages_back_until_the_earliest_bar_stops_moving() {
    let mut link = Script::new(vec![
        timescale(&[300, 400]),
        completed(),
        timescale(&[100, 200]),
        completed(),
        // Nothing earlier: the earliest bar did not move.
        completed(),
    ]);
    let got = history_over(&mut link, &series(), None, 10, 3_600_000, T).unwrap();
    assert_eq!(got.len(), 4);
    assert_eq!(got[0].open_time_ms, 100_000);
    let more = link
        .methods()
        .iter()
        .filter(|m| *m == "request_more_data")
        .count();
    assert_eq!(more, 2);
}

#[test]
fn a_range_read_waits_for_the_second_completion_and_filters() {
    let mut link = Script::new(vec![
        timescale(&[10, 20]),
        completed(), // create_series
        timescale(&[100, 200, 300, 400]),
        completed(), // modify_series
    ]);
    let got = history_over(&mut link, &series(), Some((200_000, 400_000)), 10, 1_000, T).unwrap();
    assert_eq!(
        got.iter().map(|c| c.open_time_ms).collect::<Vec<_>>(),
        [200_000, 300_000]
    );
    assert!(link.methods().contains(&"modify_series".to_owned()));
}

#[test]
fn a_refusal_ends_the_read_with_its_reason() {
    let mut link = Script::new(vec![Some(encode(
        "symbol_error",
        json!(["cs", "sds_sym_1", "invalid symbol"]),
    ))]);
    let error = history_over(&mut link, &series(), None, 5, 60_000, T).unwrap_err();
    assert_eq!(error.kind, ErrorKind::UnknownSymbol, "{error:?}");
}

#[test]
fn heartbeats_do_not_extend_a_pending_response() {
    // Heartbeats forever, no data: the 50 ms deadline must still fire.
    struct Chatty(Vec<String>);
    impl Link for Chatty {
        fn send(&mut self, frame: String) -> Result<(), ProviderError> {
            self.0.push(frame);
            Ok(())
        }
        fn recv(&mut self) -> Result<Option<String>, ProviderError> {
            std::thread::sleep(Duration::from_millis(5));
            Ok(Some(heartbeat_frame("~h~9")))
        }
    }
    let started = Instant::now();
    let error = history_over(
        &mut Chatty(Vec::new()),
        &series(),
        None,
        5,
        60_000,
        Duration::from_millis(50),
    )
    .unwrap_err();
    assert!(
        matches!(&error.kind, ErrorKind::Transport(HttpError::Network(detail)) if detail.contains("stopped responding")),
        "{error:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(2));
}

// ---- search -------------------------------------------------------------------------------

#[test]
fn search_text_loses_highlight_tags_and_entities() {
    assert_eq!(clean_text("<em>AAPL</em>"), "AAPL");
    assert_eq!(
        clean_text("S&amp;P 500 &lt;Index&gt; &#39;x&#x27; &quot;y&quot;"),
        "S&P 500 <Index> 'x' \"y\""
    );
    assert_eq!(clean_text("AT&T &unknown; & co"), "AT&T &unknown; & co");
}

#[test]
fn search_url_carries_the_documented_parameters() {
    let url = search_url("apple inc");
    assert!(url.starts_with("https://symbol-search.tradingview.com/symbol_search/v3/?"));
    for part in [
        "text=apple%20inc",
        "hl=1",
        "exchange=&",
        "lang=en",
        "search_type=undefined",
        "domain=production",
        "sort_by_country=US",
    ] {
        assert!(url.contains(part), "{part} in {url}");
    }
    assert!(search_url("nasdaq:aapl").contains("exchange=NASDAQ"));
    assert!(search_url("nasdaq:aapl").contains("text=aapl"));
}

#[test]
fn listings_are_cleaned_expanded_and_deduped() {
    let body = json!({ "symbols": [
        { "symbol": "<em>AAPL</em>", "description": "<em>Apple</em> Inc.", "type": "stock",
          "exchange": "NASDAQ", "currency_code": "USD" },
        { "symbol": "AAPL", "description": "dup", "type": "stock", "exchange": "nasdaq" },
        { "symbol": "BTCUSDT", "description": "Bitcoin / TetherUS", "type": "crypto",
          "exchange": "Binance", "source_id": "BINANCE", "prefix": "bybit_x" },
        { "symbol": "ES", "description": "E-mini S&amp;P", "type": "futures", "exchange": "CME",
          "contracts": [ { "symbol": "ESZ2026", "description": "Dec 2026" },
                          { "symbol": "ESH2027", "exchange": "cme_mini" } ] },
        { "symbol": "BAD", "exchange": "bad exchange!" },
        { "description": "no symbol", "exchange": "X" }
    ]})
    .to_string();
    let listings = parse_listings(&body).unwrap();
    let full: Vec<_> = listings.iter().map(Listing::full_symbol).collect();
    assert_eq!(
        full,
        [
            "NASDAQ:AAPL",
            "BYBIT_X:BTCUSDT",
            "CME:ESZ2026",
            "CME_MINI:ESH2027"
        ]
    );
    assert_eq!(listings[0].description, "Apple Inc.");
    assert_eq!(listings[0].currency.as_deref(), Some("USD"));
    assert_eq!(listings[2].description, "E-mini S&P · Dec 2026");
    assert_eq!(listings[2].kind, "futures");
}

#[test]
fn crypto_perpetuals_and_dated_futures_are_listed_and_named_for_the_picker() {
    // Shapes taken from the live search: a swap row, its mark-price series, a futures family.
    let body = json!({ "symbols": [
        { "symbol": "<em>BTCUSDT.P</em>", "description": "Bitcoin / TetherUS <em>P</em>ERPETUAL CONTRACT",
          "type": "swap", "typespecs": ["crypto", "perpetual"], "exchange": "Binance",
          "prefix": "BINANCE", "currency_code": "USDT" },
        { "symbol": "BTCUSDT.P", "description": "BTCUSDT Perpetual Swap Contract", "type": "swap",
          "exchange": "OKX", "currency_code": "USDT" },
        { "symbol": "BTCUSDT.P", "description": "Bitcoin / Tether LINEAR FUTURES CONTRACT",
          "type": "swap", "exchange": "Bitunix", "prefix": "BITUNIX", "currency_code": "USDT" },
        { "symbol": "<em>BTCUSDT.P</em>_MPRICE", "description": "Mark Price",
          "type": "derivative-metrics", "exchange": "Binance", "prefix": "BINANCE" },
        { "symbol": "BTCUSDT", "description": "Bitcoin / TetherUS", "type": "futures",
          "exchange": "Binance", "source_id": "BINANCE", "currency_code": "USDT",
          "contracts": [ { "symbol": "BTCUSDT25Z2026", "description": "Dec 2026", "prefix": "BINANCE" },
                          { "symbol": "BTCUSDT26H2027", "description": "Mar 2027", "prefix": "BINANCE" } ] }
    ]})
    .to_string();
    let listings = parse_listings(&body).unwrap();
    let full: Vec<_> = listings.iter().map(Listing::full_symbol).collect();
    assert_eq!(
        full,
        [
            "BINANCE:BTCUSDT.P",
            "OKX:BTCUSDT.P",
            "BITUNIX:BTCUSDT.P",
            "BINANCE:BTCUSDT25Z2026",
            "BINANCE:BTCUSDT26H2027"
        ]
    );
    assert_eq!(listings[0].kind, "swap");
    let hits: Vec<_> = listings.iter().map(super::search_result).collect();
    // A venue that calls its swap a futures contract still reads as a perpetual.
    assert!(
        hits[2].symbol.ends_with("· Perpetual"),
        "{}",
        hits[2].symbol
    );
    assert_eq!(hits[1].base.as_deref(), Some("BTC"));
    assert_eq!(hits[3].base.as_deref(), Some("BTC"));
    assert_eq!(
        hits[3].symbol,
        "BTCUSDT25Z2026 — Bitcoin / TetherUS · Dec 2026"
    );
    assert_eq!(hits[3].full_symbol, "BINANCE:BTCUSDT25Z2026");
}

#[test]
fn a_perpetual_is_asked_for_with_its_own_symbol_and_resolution() {
    assert!(search_url("BINANCE:BTCUSDT.P").contains("exchange=BINANCE"));
    assert!(search_url("BINANCE:BTCUSDT.P").contains("text=BTCUSDT.P"));
    assert!(search_url("btcusdt.p").contains("text=btcusdt.p"));
    assert_eq!(resolution(Timeframe::HOUR_4), Some("240"));
}

#[test]
fn a_malformed_search_body_is_a_data_error() {
    let malformed = |body| {
        matches!(
            parse_listings(body),
            Err(ProviderError {
                kind: ErrorKind::Malformed(_),
                ..
            })
        )
    };
    assert!(malformed("{}"));
    assert!(malformed("nope"));
}

#[test]
fn one_cooldown_silences_search_until_it_ends() {
    let gate = Cooldown::new();
    let now = Instant::now();
    assert!(gate.open_at(now));
    gate.trip_at(now, Duration::from_secs(60));
    assert!(!gate.open_at(now + Duration::from_secs(59)));
    assert!(gate.open_at(now + Duration::from_secs(60)));
}

// ---- sessions ---------------------------------------------------------------------------

fn resolve_spec(mode: SessionMode) -> serde_json::Value {
    let series = Series {
        session: mode,
        ..series()
    };
    let (_, frames) = opening_frames(&series, 10);
    let ServerFrame::Message { params, .. } = decode(parse_frames(&frames[3]).unwrap()[0]).unwrap()
    else {
        unreachable!()
    };
    serde_json::from_str(&params[2].as_str().unwrap()[1..]).unwrap()
}

#[test]
fn only_an_extended_read_sends_the_session_key() {
    assert_eq!(resolve_spec(SessionMode::Extended)["session"], "extended");
    assert!(resolve_spec(SessionMode::Regular).get("session").is_none());
}

fn resolved(payload: serde_json::Value) -> ServerFrame {
    decode(&json!({ "m": "symbol_resolved", "p": ["cs", "sds_sym_1", payload] }).to_string())
        .unwrap()
}

fn nyse() -> MarketSessions {
    MarketSessions::from_windows(
        "America/New_York",
        "0930-1600:23456",
        Some("0400-0930:23456"),
        Some("1600-2000:23456"),
    )
    .unwrap()
}

#[test]
fn symbol_resolved_subsessions_become_session_windows() {
    let frame = resolved(json!({
        "timezone": "America/New_York",
        "session": "0930-1600:23456",
        "has_extended_hours": true,
        "subsessions": [
            { "id": "regular", "description": "Regular Trading Hours", "session": "0930-1600:23456", "private": false },
            { "id": "premarket", "description": "Premarket", "session": "0400-0930:23456", "private": false },
            { "id": "postmarket", "description": "Postmarket", "session": "1600-2000:23456", "private": false },
        ],
    }));
    assert_eq!(frame_sessions(&frame), Some(nyse()));
}

#[test]
fn symbol_resolved_without_subsessions_has_regular_hours_only_or_none() {
    let regular_only = resolved(json!({
        "timezone": "America/New_York",
        "session": "0930-1600:23456",
    }));
    let sessions = frame_sessions(&regular_only).unwrap();
    assert!(!sessions.has_extended_hours());
    // No readable zone or session: no windows, never a guess.
    assert_eq!(
        frame_sessions(&resolved(json!({ "session": "0930-1600" }))),
        None
    );
    assert_eq!(
        frame_sessions(&resolved(json!({ "timezone": "America/New_York" }))),
        None
    );
    assert_eq!(
        frame_sessions(&resolved(
            json!({ "timezone": "America/New_York", "session": "??" })
        )),
        None
    );
    assert_eq!(frame_sessions(&update("timescale_update", &[])), None);
}

#[test]
fn a_symbol_without_extended_hours_reports_regular_windows_only() {
    let frame = resolved(json!({
        "timezone": "America/New_York",
        "session": "0930-1600:23456",
        "has_extended_hours": false,
        "subsessions": [
            { "id": "regular", "session": "0930-1600:23456" },
            { "id": "premarket", "session": "0400-0930:23456" },
        ],
    }));
    assert!(!frame_sessions(&frame).unwrap().has_extended_hours());
}

#[test]
fn an_unreadable_extended_string_keeps_the_regular_hours() {
    let frame = resolved(json!({
        "timezone": "America/New_York",
        "subsessions": [
            { "id": "regular", "session": "0930-1600:23456" },
            { "id": "premarket", "session": "not a session" },
        ],
    }));
    let sessions = frame_sessions(&frame).unwrap();
    assert!(!sessions.has_extended_hours());
}

#[test]
fn history_returns_the_windows_beside_the_candles() {
    let frame = resolved(json!({
        "timezone": "America/New_York",
        "session": "0930-1600:23456",
        "subsessions": [
            { "id": "regular", "session": "0930-1600:23456" },
            { "id": "premarket", "session": "0400-0930:23456" },
            { "id": "postmarket", "session": "1600-2000:23456" },
        ],
    }));
    let text = match &frame {
        ServerFrame::Message { method, params } => json!({ "m": method, "p": params }).to_string(),
        _ => unreachable!(),
    };
    let mut link = Script::new(vec![
        Some(super::protocol::frame(&text)),
        timescale(&[100, 200]),
        completed(),
    ]);
    let (candles, sessions) =
        super::client::history_sessions_over(&mut link, &series(), None, 2, 3_600_000, T).unwrap();
    assert_eq!(candles.len(), 2);
    assert_eq!(sessions, Some(nyse()));
}

fn resolve_sessions_sent(link: &Script) -> Vec<Option<String>> {
    link.sent
        .iter()
        .filter_map(
            |text| match decode(parse_frames(text).ok()?.first()?).ok()? {
                ServerFrame::Message { method, params } if method == "resolve_symbol" => {
                    let spec: serde_json::Value =
                        serde_json::from_str(&params[2].as_str()?[1..]).ok()?;
                    Some(
                        spec.get("session")
                            .and_then(|s| s.as_str())
                            .map(str::to_owned),
                    )
                }
                _ => None,
            },
        )
        .collect()
}

fn resolved_text(payload: serde_json::Value) -> Option<String> {
    Some(super::protocol::frame(
        &json!({ "m": "symbol_resolved", "p": ["cs", "sds_sym_1", payload] }).to_string(),
    ))
}

fn us_stock_subsessions(with_night: bool) -> serde_json::Value {
    let mut subsessions = vec![
        json!({ "id": "regular", "session": "0930-1600:23456" }),
        json!({ "id": "premarket", "session": "0400-0930:23456" }),
        json!({ "id": "postmarket", "session": "1600-2000:23456" }),
        json!({ "id": "extended", "session": "0400-2000:23456" }),
    ];
    if with_night {
        subsessions.push(json!({ "id": "night", "session": "2000-0400" }));
        subsessions.push(json!({ "id": "24h", "session": "2000-2000" }));
    }
    json!({
        "timezone": "America/New_York",
        "session": "0930-1600:23456",
        "has_extended_hours": true,
        "subsessions": subsessions,
    })
}

#[test]
fn the_night_subsession_becomes_the_overnight_window() {
    let sessions = frame_sessions(&resolved(us_stock_subsessions(true))).unwrap();
    assert_eq!(sessions, nyse().with_overnight("2000-0400").unwrap());
    assert!(sessions.has_extended_hours());
    // Without the subsession the night stays outside every session.
    let without = frame_sessions(&resolved(us_stock_subsessions(false))).unwrap();
    assert_eq!(without, nyse());
    // The server saying there are no extended hours drops the night with the rest.
    let mut none = us_stock_subsessions(true);
    none["has_extended_hours"] = json!(false);
    assert!(
        !frame_sessions(&resolved(none))
            .unwrap()
            .has_extended_hours()
    );
    // A night this app cannot read leaves the other windows.
    let mut bad = us_stock_subsessions(true);
    bad["subsessions"][4]["session"] = json!("nope");
    assert_eq!(frame_sessions(&resolved(bad)), Some(nyse()));
}

#[test]
fn only_a_listed_24h_subsession_offers_the_overnight_read() {
    assert!(frame_offers_24h(&resolved(us_stock_subsessions(true))));
    assert!(!frame_offers_24h(&resolved(us_stock_subsessions(false))));
    assert!(!frame_offers_24h(&resolved(
        json!({ "timezone": "Europe/Berlin" })
    )));
    assert!(!frame_offers_24h(&update("timescale_update", &[])));
}

#[test]
fn an_extended_read_is_asked_again_as_24h_once_the_symbol_lists_it() {
    let series = Series {
        symbol: "NASDAQ:NVDA",
        session: SessionMode::Extended,
        ..series()
    };
    let mut link = Script::new(vec![
        resolved_text(us_stock_subsessions(true)),
        timescale(&[100, 200]),
        completed(),
        resolved_text(us_stock_subsessions(true)),
        timescale(&[100, 200]),
        completed(),
    ]);
    let (candles, sessions) =
        super::client::history_sessions_over(&mut link, &series, None, 2, 3_600_000, T).unwrap();
    assert_eq!(
        resolve_sessions_sent(&link),
        [Some("extended".to_owned()), Some("24h".to_owned())]
    );
    assert_eq!(candles.len(), 2, "the second read's bars");
    let night = 1_704_153_600_000 + (22 + 5) * 3_600_000; // 22:00 New York, 2024-01-02
    assert!(sessions.unwrap().is_overnight(night));
    // Learned: a later read, and the live feed's opening frames, ask for 24h at once.
    assert_eq!(resolve_spec_of(&series)["session"], "24h");
    let mut again = Script::new(vec![
        resolved_text(us_stock_subsessions(true)),
        timescale(&[100, 200]),
        completed(),
    ]);
    super::client::history_sessions_over(&mut again, &series, None, 2, 3_600_000, T).unwrap();
    assert_eq!(resolve_sessions_sent(&again), [Some("24h".to_owned())]);
}

/// TradingView's "24h" history starts at the first night it recorded: a stock listed today has
/// its first day in "extended" only (NASDAQ:ANT, listed 2026-11-19). A short "24h" read takes the
/// older bars from "extended".
#[test]
fn a_24h_read_that_runs_out_takes_the_older_bars_from_extended() {
    let series = Series {
        symbol: "NASDAQ:NEWLISTING",
        session: SessionMode::Extended,
        ..series()
    };
    let mut link = Script::new(vec![
        // The first read asks for "extended" and learns the symbol trades at night.
        resolved_text(us_stock_subsessions(true)),
        timescale(&[100, 200]),
        completed(),
        completed(),
        // Read again as "24h": the first day is missing.
        resolved_text(us_stock_subsessions(true)),
        timescale(&[200, 300]),
        completed(),
        completed(),
        // The older bars come from "extended".
        resolved_text(us_stock_subsessions(true)),
        timescale(&[100, 200]),
        completed(),
        completed(),
    ]);
    let (candles, _) =
        super::client::history_sessions_over(&mut link, &series, None, 10, 3_600_000, T).unwrap();
    assert_eq!(
        resolve_sessions_sent(&link),
        [
            Some("extended".to_owned()),
            Some("24h".to_owned()),
            Some("extended".to_owned())
        ]
    );
    let times: Vec<i64> = candles.iter().map(|c| c.open_time_ms).collect();
    assert_eq!(times, [100_000, 200_000, 300_000]);
}

#[test]
fn a_full_24h_read_is_not_backfilled() {
    let series = Series {
        symbol: "NASDAQ:FULLNIGHT",
        session: SessionMode::Extended,
        ..series()
    };
    let mut link = Script::new(vec![
        resolved_text(us_stock_subsessions(true)),
        timescale(&[100, 200]),
        completed(),
        resolved_text(us_stock_subsessions(true)),
        timescale(&[200, 300]),
        completed(),
    ]);
    let (candles, _) =
        super::client::history_sessions_over(&mut link, &series, None, 2, 3_600_000, T).unwrap();
    assert_eq!(
        resolve_sessions_sent(&link),
        [Some("extended".to_owned()), Some("24h".to_owned())]
    );
    assert_eq!(candles.len(), 2);
}

#[test]
fn a_symbol_without_a_24h_subsession_stays_on_extended() {
    let series = Series {
        symbol: "XETR:SAP",
        session: SessionMode::Extended,
        ..series()
    };
    let mut link = Script::new(vec![
        resolved_text(json!({
            "timezone": "Europe/Berlin",
            "session": "0900-1730:23456",
            "subsessions": [{ "id": "regular", "session": "0900-1730:23456" }],
        })),
        timescale(&[100, 200]),
        completed(),
    ]);
    super::client::history_sessions_over(&mut link, &series, None, 2, 3_600_000, T).unwrap();
    assert_eq!(resolve_sessions_sent(&link), [Some("extended".to_owned())]);
    assert_eq!(resolve_spec_of(&series)["session"], "extended");
}

#[test]
fn a_regular_read_never_sends_a_session_even_for_a_24h_symbol() {
    let series = Series {
        symbol: "NASDAQ:NVDA",
        session: SessionMode::Regular,
        ..series()
    };
    assert!(resolve_spec_of(&series).get("session").is_none());
}

fn resolve_spec_of(series: &Series) -> serde_json::Value {
    let (_, frames) = opening_frames(series, 10);
    let ServerFrame::Message { params, .. } = decode(parse_frames(&frames[3]).unwrap()[0]).unwrap()
    else {
        unreachable!()
    };
    serde_json::from_str(&params[2].as_str().unwrap()[1..]).unwrap()
}

#[test]
fn a_day_or_longer_asks_for_the_regular_session() {
    use crate::service::{effective_mode, reported_sessions};
    for timeframe in [Timeframe::DAY_1, Timeframe::WEEK_1, Timeframe::MONTH_1] {
        assert_eq!(
            effective_mode(timeframe, SessionMode::Extended),
            SessionMode::Regular
        );
    }
    for timeframe in [Timeframe::MINUTE_5, Timeframe::HOUR_1, Timeframe::HOUR_4] {
        assert_eq!(
            effective_mode(timeframe, SessionMode::Extended),
            SessionMode::Extended
        );
    }
    // Extended asked, no extended hours reported: the key was ignored, so no windows.
    let regular = MarketSessions::from_windows("America/New_York", "0930-1600:23456", None, None);
    assert_eq!(
        reported_sessions(SessionMode::Extended, regular.clone()),
        None
    );
    assert_eq!(
        reported_sessions(SessionMode::Regular, regular.clone()),
        regular
    );
    assert_eq!(
        reported_sessions(SessionMode::Extended, Some(nyse())),
        Some(nyse())
    );
}

// ---- network (run with `cargo test --lib tradingview -- --ignored`) ------------------------

fn live(symbol: &str) {
    let market = VenueSymbol::new(DataSource::TradingView, symbol);
    let (hourly, _) = fetch(
        &CandleRequest::latest(&market, Timeframe::HOUR_1, 300),
        SessionMode::Regular,
    )
    .unwrap();
    assert!(hourly.len() >= 100, "{symbol}: {} bars", hourly.len());
    assert!(hourly.windows(2).all(|w| w[0].open_time < w[1].open_time));
    let last: &Kline = hourly.last().unwrap();
    assert!(last.close.is_finite() && last.high >= last.low);

    let end = hourly[hourly.len() - 1].open_time;
    let start = end - 48 * 3_600_000;
    let (range, _) = fetch(
        &CandleRequest::between(&market, Timeframe::HOUR_1, start, end, 500),
        SessionMode::Regular,
    )
    .unwrap();
    assert!(!range.is_empty(), "{symbol}: empty range");
    assert!(
        range
            .iter()
            .all(|k| k.open_time >= start && k.open_time < end)
    );
}

#[test]
#[ignore = "needs network"]
fn live_btcusdt_on_binance() {
    live("BINANCE:BTCUSDT");
}

#[test]
#[ignore = "needs network"]
fn live_btcusdt_perpetual_on_binance() {
    live("BINANCE:BTCUSDT.P");
}

#[test]
#[ignore = "needs network"]
fn live_btcusdt_dated_future_on_binance() {
    live("BINANCE:BTCUSDT25Z2026");
}

#[test]
#[ignore = "needs network"]
fn live_aapl_on_nasdaq() {
    live("NASDAQ:AAPL");
}

/// Prints the `symbol_resolved` payload TradingView sends for an Extended read of NASDAQ:AAPL.
#[test]
#[ignore = "needs network"]
fn live_symbol_resolved_for_an_extended_read() {
    let series = Series {
        session: SessionMode::Extended,
        ..series()
    };
    let mut link = super::client::open().unwrap();
    let (_, frames) = opening_frames(
        &Series {
            resolution: "5",
            ..series
        },
        50,
    );
    for frame in frames {
        link.send(frame).unwrap();
    }
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(20) {
        let Some(text) = link.recv().unwrap() else {
            continue;
        };
        for payload in parse_frames(&text).unwrap() {
            if let Ok(ServerFrame::Message { method, params }) = decode(payload)
                && method == "symbol_resolved"
            {
                println!("SYMBOL_RESOLVED {}", params[2]);
                return;
            }
        }
    }
    panic!("no symbol_resolved");
}

#[test]
#[ignore = "needs network"]
fn live_extended_aapl_reports_windows() {
    let symbol = aapl();
    let (bars, sessions) = fetch(
        &CandleRequest::latest(&symbol, Timeframe::MINUTE_5, 300),
        SessionMode::Extended,
    )
    .unwrap();
    assert!(!bars.is_empty());
    println!("SESSIONS {sessions:?}");
}

#[test]
#[ignore = "needs network"]
fn live_search_finds_apple() {
    let hits = super::search("aapl").unwrap();
    assert!(
        hits.iter().any(|h| h.full_symbol == "NASDAQ:AAPL"),
        "{hits:?}"
    );
}

#[test]
fn each_listing_carries_tradingview_artwork() {
    let body = r#"{"symbols":[
        {"symbol":"<em>BTCUSD.P</em>","type":"swap","prefix":"BYBIT","logo":{"style":"single","logoid":"crypto/XTVCBTC"},"base-currency-logoid":"crypto/XTVCBTC"},
        {"symbol":"ETHBTC","type":"spot","prefix":"BINANCE","base-currency-logoid":"crypto/XTVCETH"},
        {"symbol":"CL","type":"futures","prefix":"NYMEX","logoid":"crude-oil","contracts":[{"symbol":"CL1!"}]},
        {"symbol":"NOLOGO","type":"stock","prefix":"NYSE"}
    ]}"#;
    let listings = parse_listings(body).unwrap();
    let logos: Vec<_> = listings
        .iter()
        .map(|listing| (listing.full_symbol(), listing.logo.clone()))
        .collect();
    assert_eq!(
        logos,
        [
            (
                "BYBIT:BTCUSD.P".to_owned(),
                Some("crypto/XTVCBTC".to_owned())
            ),
            (
                "BINANCE:ETHBTC".to_owned(),
                Some("crypto/XTVCETH".to_owned())
            ),
            ("NYMEX:CL1!".to_owned(), Some("crude-oil".to_owned())),
            ("NYSE:NOLOGO".to_owned(), None),
        ]
    );
    assert_eq!(
        logo_url("crypto/XTVCBTC"),
        "https://s3-symbol-logo.tradingview.com/crypto/XTVCBTC.svg"
    );
}
