# Plan: a TradingView market source for DegenView

Hand this file to a fresh Claude session working inside the `degenview` repo.
It explains the data architecture borrowed from OpenChart, the TradingView wire
protocol, and a Rust sketch plus plan for a `TradingViewSource`.

Everything about the wire protocol was read from OpenChart's working TypeScript
implementation (`openchart/server/data/providers/tradingview/`, MIT licensed).
The Rust below is a **sketch, never compiled**. Verify every DegenView API name
against the real code before relying on it (see "Verify first").

## 1. Goal

Add TradingView as one more `DataSource` in DegenView, so charts can show
anonymous, free TradingView candles (stocks, futures, indices, forex, crypto from
many venues) next to the existing Binance, Coinbase, Alpaca and other sources.
No account needed. An optional logged-in session is a later, separate phase.

## 2. Risks to settle before building

- **Unofficial protocol.** The WebSocket API is undocumented. TradingView can
  change or block it at any time. Isolate it behind one module so breakage is
  contained, and degrade to a clear error.
- **Terms of service.** Automated access may violate TradingView's terms. The
  README markets DegenView as a free TradingView alternative, so this is a
  real legal and reputational question for the owner. Get an explicit decision
  before shipping. Consider making the source opt-in (off by default) with a
  disclosure.
- **Data limits.** Anonymous data is often delayed for exchange-licensed
  markets. The socket tells you so (section 4.5). Surface it in the UI; never
  present delayed bars as live.
- **Bar caps.** Anonymous/free sessions get at most 5,000 bars per request.

## 3. Architecture borrowed from OpenChart

OpenChart never lets a chart talk to a source directly. Four layers:

1. **Dataset definition**: source-neutral declaration (keys, schema, access
   modes: select / stream / search).
2. **Provider**: one per source, owns I/O, config, rate limits, lifetime.
   Publishes ready datasets, withdraws them when disabled or misconfigured.
3. **Catalog + Feed**: merges all providers; the UI consumes one contract with
   no source-specific code. Registration happens in one place.
4. **Access check**: each provider reports granted/denied independent of its
   enabled flag. Failures are errors, never "empty".

Ideas worth adopting in DegenView regardless of TradingView:

- Separate **access check** from **enabled**, so a bad key reads as an error.
- A **single interval vocabulary** with folding finer bars when a source lacks
  an interval. DegenView already has this (`model::market::bucket`,
  `candles::plan`, `DataSource::plan`). Reuse it; do not add a second one.
- **Per-client quota/cooldown state** that survives reactivation (OpenChart
  uses one shared 429 cooldown for search + profile).
- **Parse once at the boundary, trust afterward.** Decode frames into typed
  structs immediately; drop only the malformed candle, keep its siblings.

DegenView already mirrors layers 1-3: `service::MarketSource` (trait),
`service::for_source` (registry), `service::market::*` (one file per source),
`service::market::live::*` (streams). So the work is a new source module, not a
new architecture.

## 4. TradingView wire protocol

### 4.1 Endpoints

| Purpose | URL |
| --- | --- |
| Symbol search (HTTP GET, JSON) | `https://symbol-search.tradingview.com/symbol_search/v3/` |
| Market data socket (anonymous / free) | `wss://data.tradingview.com/socket.io/websocket?from=chart%2F&type=chart` |
| Market data socket (paid plans) | `wss://prodata.tradingview.com/socket.io/websocket?from=chart%2F&type=chart` |

Search query params: `text`, `hl=1`, `exchange` (empty or a venue prefix),
`lang=en`, `search_type=undefined`, `domain=production`, `sort_by_country=US`.
Send `Origin`/`Referer: https://www.tradingview.com/` and a browser
`User-Agent`. The socket needs an `Origin` header matching its host
(`https://data.tradingview.com`).

Search response: `{ symbols: [ { symbol, description, type, exchange,
source_id, prefix, currency_code, is_primary_listing, typespecs,
contracts?: [...] } ] }`. Names contain `<em>` highlight tags and HTML
entities; strip them. The exchange code is `prefix ?? source_id ?? exchange`,
upper-cased, must match `^[A-Z0-9_.-]+$`. A futures family has `contracts`;
expand each contract as its own listing (families are never symbols). Dedupe
on `EXCHANGE:SYMBOL`.

### 4.2 Framing

Every message is `~m~<len>~m~<payload>`, where `<len>` is the **JavaScript
string length (UTF-16 code units)** of the payload, not bytes. One WebSocket
message may hold several concatenated records. Client payloads are JSON
`{"m": method, "p": [params...]}`.

Heartbeat: a server payload starting `~h~` (e.g. `~h~42`) must be echoed back
verbatim, framed. Miss it and the server closes the socket. The first server
frame is a hello object with no `m` field.

### 4.3 Client message sequence (history and live use the same opening)

```text
set_auth_token      ["unauthorized_user_token"]
set_locale          ["en", "US"]
chart_create_session [cs, ""]                       cs = "cs_" + 12 random [a-z0-9]
resolve_symbol      [cs, "sds_sym_1", "=" + json({"adjustment":"splits","backadjustment":"default","symbol":"NASDAQ:AAPL"})]
create_series       [cs, "sds_1", "s1", "sds_sym_1", RESOLUTION, BAR_COUNT, ""]
```

- The `resolve_symbol` third argument is the literal `=` followed by JSON.
- `adjustment`: `none` (raw), `splits`, `dividends`.
- One socket serves one chart session / one series. Open another socket for
  another symbol or timeframe.

Resolution strings: `1S` 1s, `1` 1m, `5`, `15`, `30`, `60` 1h, `240` 4h, `D`,
`W`, `M`. OpenChart only maps these ten. TradingView itself accepts more
minute values (e.g. `3`, `45`, `120`, `180`); **unverified**, so test before
exposing them. For any interval DegenView has but TradingView lacks, use
DegenView's existing fold plan instead of substituting a neighbour.

### 4.4 Server messages you act on

| Method | Meaning |
| --- | --- |
| `timescale_update` | History batch. `p[1].sds_1.s` is an array of `{ "i": idx, "v": [t, o, h, l, c, vol?] }` |
| `du` | Data update (live). Same candle shape. The forming bar is resent as it changes |
| `series_completed` | Initial load done. `p[2]` is the mode (see 4.5) |
| `symbol_error` | `p[2]` has the reason |
| `series_error` | `p[3]` has the reason |
| `critical_error`, `protocol_error` | Fatal; fail the request |

Candle tuple: `[openTimeSeconds, open, high, low, close, volume?]`. Time is
**Unix seconds** (multiply by 1000). Volume may be null or absent (indices,
yields). A candle with a non-finite price is dropped alone; keep its siblings.

Error text mapping (lower-case substring match on the reason):

- `not entitled`, `permission denied` -> access denied
- `invalid symbol`, `unknown symbol`, `not found`, `resolve error` -> not found
- `unsupported resolution` -> unsupported interval
- anything else -> unavailable (include the symbol in the message)

### 4.5 Delay status

`series_completed` `p[2]` is the explicit mode: `streaming` means live;
`delayed_streaming_<seconds>` means delayed by that many seconds. Anything else
is unknown. Never infer delay from bar timestamps.

### 4.6 History paging

1. Send the opening sequence with an initial `BAR_COUNT`.
2. For a date range, also send
   `modify_series [cs, "sds_1", "s1", "sds_sym_1", RESOLUTION, "r,<fromSec>:<toSec>"]`.
   Two `series_completed` messages arrive in that case (create, then modify);
   act on the second.
3. If the caller needs earlier bars than the earliest received, send
   `request_more_data [cs, "sds_1", maxBars]` and wait for the next
   `series_completed`. Stop when the earliest bar did not move since the last
   request (no more history) or you have enough.
4. Filter to `[from, to)`, dedupe by open time (later wins), sort ascending.
   Keep the newest `count` when only a count was asked.
5. Timeouts: 15 s to open the socket, 30 s of silence for a response.
   Heartbeats keep a socket open but must **not** extend a pending response's
   timeout.

Initial bar count heuristic from OpenChart: `ceil((to-from)/step * 1.5) +
count`, clamped to `[2, 5000]`.

### 4.7 Live

Open a socket with the opening sequence and `BAR_COUNT = 2`, read until
`series_completed` (candles can arrive before it, and must be kept), then
forward every `du` candle as an update. Echo heartbeats. Treat an unexpected
close as a disconnect so DegenView's reconnect-with-backoff takes over; do not
silently skip a gap.

### 4.8 Optional signed-in session (phase 4, not for the first cut)

Cookies `sessionid` (+ `sessionid_sign`, `device_t`). GET
`https://www.tradingview.com/` with the cookie header, read the inline
`var user = {...};` JSON for `username`, `auth_token`, `pro_plan`, `is_pro`;
send that `auth_token` in `set_auth_token`; paid plans use the `prodata`
host. History caps by plan: free 5,000, pro 10,000, pro_plus 10,000,
pro_premium 20,000, ultimate 40,000. Redirects must never forward cookies
off TradingView hosts. Store cookies in DegenView's `service::keychain`, never
in config files or logs.

## 5. DegenView integration points

Facts read from the DegenView tree. Re-verify before editing.

- Trait: `MarketSource` in `src/service/mod.rs`: `fetch_klines(symbol,
  timeframe, limit)`, `fetch_klines_range(symbol, timeframe, start_ms, end_ms,
  max)` (default errors), `search_tickers(query)` (default empty).
- Registry: `service::for_source(DataSource)` match arm returning
  `&'static dyn MarketSource`.
- Enum: `DataSource` in `src/model/market/source.rs` (`display_name`,
  `watchlist_slug`, prediction-market flag, volume support, line/candle mode).
- Checklist for a new source: `docs/agent-guides/market-data.md` ("Adding a
  provider"): DataSource metadata, implement trait, register, symbol picker,
  `SourceLogo` plus attribution in `docs/source-logos.md`.
- Shaping: `candles::plan(source, tf)` -> fold plan; `plan.shape(...)`;
  `service::normalize` runs on every result (sort, dedupe, repair OHLC).
- `Kline { open_time, close_time, open, high, low, close, volume: f64 }`.
  Map TradingView null volume to `0.0` and set the source's volume-support
  flag to false for indices so the volume panel hides rather than showing a
  flat zero. Decide per instrument type; see open questions.
- Live: `src/service/market/live/` with one file per exchange, using
  `service::net::ws::{Session, Frame, Keepalive}`. `Session` carries `url`,
  `host`, `port`, `subscribe: Vec<String>`, `max_data_silence`, `keepalive`.
- HTTP: `service::net::http::get_text(url, headers, Retry)`.
- Deps already present: `tungstenite` (rustls), `ureq`, `serde`, `serde_json`.
  No new crates are needed.

### Design conflicts to resolve

1. **Symbol format.** DegenView reads `VENUE:SYMBOL` text only in
   `model::market::venue` (and maps US exchanges to Alpaca). TradingView's own
   identity is `EXCHANGE:SYMBOL` (e.g. `NASDAQ:AAPL`, `BINANCE:BTCUSDT`). Keep
   the full string as the TradingView `symbol`, and give the source a distinct
   watchlist slug (e.g. `TRADINGVIEW`) so `TRADINGVIEW:NASDAQ:AAPL` does not
   collide with Alpaca's `NASDAQ:AAPL`. Check how venue parsing handles a
   second colon.
2. **Socket per series.** TradingView needs one socket per symbol+timeframe.
   For history that is a short-lived socket per request (like a REST call).
   For live, a watchlist of N symbols means N sockets; cap it and fall back to
   polling `fetch_klines` for the rest.
3. **Framing and heartbeat echo.** `ws::Keepalive` may not support echoing
   `~h~N`, and `subscribe` frames must be wrapped in `~m~len~m~`. Either add a
   `Keepalive` variant or drive `tungstenite` directly for TradingView.

## 6. Rust sketch

Place under `src/service/market/tradingview/` (`mod.rs`, `protocol.rs`,
`client.rs`, `search.rs`) and a live file at
`src/service/market/live/tradingview.rs`. Not compiled; adjust to the real
types.

### 6.1 `protocol.rs`: framing and decoding

```rust
//! TradingView's socket.io-style framing and the few wire shapes we trust.
use serde::Deserialize;
use serde_json::{json, Value};

/// `~m~<len>~m~<payload>`; `<len>` counts UTF-16 code units, like JavaScript.
pub fn encode(method: &str, params: Value) -> String {
    let body = json!({ "m": method, "p": params }).to_string();
    format!("~m~{}~m~{}", body.encode_utf16().count(), body)
}

pub fn heartbeat_frame(payload: &str) -> String {
    format!("~m~{}~m~{}", payload.encode_utf16().count(), payload)
}

#[derive(Debug, PartialEq)]
pub enum FrameError {
    NoPrefix,
    Unterminated,
    BadLength,
    Short,
}

/// Split one WebSocket message into its payloads.
pub fn parse_frames(input: &str) -> Result<Vec<&str>, FrameError> {
    let mut out = Vec::new();
    let mut rest = input;
    while !rest.is_empty() {
        let after = rest.strip_prefix("~m~").ok_or(FrameError::NoPrefix)?;
        let end = after.find("~m~").ok_or(FrameError::Unterminated)?;
        let len: usize = after[..end].parse().map_err(|_| FrameError::BadLength)?;
        let body = &after[end + 3..];
        // Walk chars until `len` UTF-16 units are consumed.
        let mut units = 0;
        let mut cut = None;
        for (i, ch) in body.char_indices() {
            if units == len {
                cut = Some(i);
                break;
            }
            units += ch.len_utf16();
        }
        let cut = match cut {
            Some(i) => i,
            None if units == len => body.len(),
            None => return Err(FrameError::Short),
        };
        out.push(&body[..cut]);
        rest = &body[cut..];
    }
    Ok(out)
}

#[derive(Debug)]
pub enum ServerFrame {
    Heartbeat(String),
    Hello,
    Message { method: String, params: Vec<Value> },
}

pub fn decode(payload: &str) -> Result<ServerFrame, serde_json::Error> {
    if payload.starts_with("~h~") {
        return Ok(ServerFrame::Heartbeat(payload.to_owned()));
    }
    #[derive(Deserialize)]
    struct Envelope {
        m: Option<String>,
        p: Option<Vec<Value>>,
    }
    let env: Envelope = serde_json::from_str(payload)?;
    Ok(match env.m {
        None => ServerFrame::Hello,
        Some(method) => ServerFrame::Message { method, params: env.p.unwrap_or_default() },
    })
}

/// One decoded candle; volume stays `None` when the source has none.
#[derive(Debug, Clone, PartialEq)]
pub struct Candle {
    pub open_time_ms: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: Option<f64>,
}

/// Candles of series `sds_1` in a `timescale_update` or `du` frame. A malformed
/// candle is dropped alone, never its siblings.
pub fn frame_candles(frame: &ServerFrame) -> Vec<Candle> {
    let ServerFrame::Message { method, params } = frame else { return vec![] };
    if method != "timescale_update" && method != "du" {
        return vec![];
    }
    let Some(rows) = params
        .get(1)
        .and_then(|v| v.get("sds_1"))
        .and_then(|v| v.get("s"))
        .and_then(Value::as_array)
    else {
        return vec![];
    };
    rows.iter()
        .filter_map(|row| {
            let v = row.get("v")?.as_array()?;
            let n = |i: usize| v.get(i)?.as_f64().filter(|x| x.is_finite());
            let seconds = n(0)?;
            let time = (seconds * 1000.0) as i64;
            Some(Candle {
                open_time_ms: time,
                open: n(1)?,
                high: n(2)?,
                low: n(3)?,
                close: n(4)?,
                volume: n(5).filter(|x| *x >= 0.0),
            })
        })
        .collect()
}

#[derive(Debug, PartialEq)]
pub enum StreamStatus {
    Live,
    Delayed { seconds: u64 },
    Unknown,
}

/// `series_completed` carries the explicit mode in `p[2]`.
pub fn stream_status(frame: &ServerFrame) -> Option<StreamStatus> {
    let ServerFrame::Message { method, params } = frame else { return None };
    if method != "series_completed" {
        return None;
    }
    let mode = params.get(2).and_then(Value::as_str);
    Some(match mode {
        Some("streaming") => StreamStatus::Live,
        Some(m) => m
            .strip_prefix("delayed_streaming_")
            .and_then(|s| s.parse().ok())
            .filter(|s| *s > 0)
            .map_or(StreamStatus::Unknown, |seconds| StreamStatus::Delayed { seconds }),
        None => StreamStatus::Unknown,
    })
}

/// The refusal reason of a `symbol_error` / `series_error` / fatal frame, if any.
pub enum Refusal {
    AccessDenied(String),
    NotFound(String),
    UnsupportedInterval(String),
    Other(String),
}

pub fn frame_refusal(frame: &ServerFrame) -> Option<Refusal> {
    let ServerFrame::Message { method, params } = frame else { return None };
    let strings: Vec<&str> = params.iter().filter_map(Value::as_str).collect();
    let reason = match method.as_str() {
        "symbol_error" => strings.get(2).copied(),
        "series_error" => strings.get(3).copied(),
        "critical_error" | "protocol_error" => {
            return Some(Refusal::Other(format!("TradingView: {method}")));
        }
        _ => return None,
    };
    let text = reason.unwrap_or("TradingView refused the series").to_owned();
    let low = text.to_lowercase();
    Some(if low.contains("not entitled") || low.contains("permission denied") {
        Refusal::AccessDenied(text)
    } else if ["invalid symbol", "unknown symbol", "not found", "resolve error"]
        .iter()
        .any(|k| low.contains(k))
    {
        Refusal::NotFound(text)
    } else if low.contains("unsupported resolution") {
        Refusal::UnsupportedInterval(text)
    } else {
        Refusal::Other(text)
    })
}
```

### 6.2 `client.rs`: one request-scoped socket

```rust
//! One short-lived socket per history read. Heartbeats are echoed but never
//! extend a pending response's timeout.
use super::protocol::*;
use serde_json::json;
use std::time::{Duration, Instant};
use tungstenite::{connect, http::Request, Message};

const DATA_URL: &str = "wss://data.tradingview.com/socket.io/websocket?from=chart%2F&type=chart";
const ORIGIN: &str = "https://data.tradingview.com";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
    (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36";
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(30);
/// Anonymous and free sessions: the smallest history window TradingView admits.
pub const ANONYMOUS_MAX_BARS: usize = 5_000;

pub struct Series<'a> {
    pub symbol: &'a str,   // "NASDAQ:AAPL"
    pub resolution: &'a str, // "1", "60", "D", ...
    pub adjustment: &'a str, // "splits" | "none" | "dividends"
}

fn session_id(prefix: &str) -> String {
    // use the app's existing RNG; any 12 chars of [a-z0-9] work
    todo!("prefix + 12 random [a-z0-9]")
}

type Socket = tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<std::net::TcpStream>>;

fn open() -> Result<Socket, ProviderError> {
    let request = Request::builder()
        .uri(DATA_URL)
        .header("Origin", ORIGIN)
        .header("User-Agent", USER_AGENT)
        // plus Host / Sec-WebSocket-* headers via IntoClientRequest in real code
        .body(())
        .map_err(ProviderError::data)?;
    let (mut socket, _) = connect(request).map_err(|e| ProviderError::other(e.to_string()))?;
    // set a read timeout on the underlying stream so `read` cannot block forever
    socket.send(Message::text(encode("set_auth_token", json!(["unauthorized_user_token"]))))
        .map_err(ProviderError::data)?;
    socket.send(Message::text(encode("set_locale", json!(["en", "US"]))))
        .map_err(ProviderError::data)?;
    Ok(socket)
}

fn open_series(socket: &mut Socket, series: &Series, bars: usize) -> Result<String, ProviderError> {
    let cs = session_id("cs_");
    let send = |s: &mut Socket, m: &str, p| s.send(Message::text(encode(m, p)));
    send(socket, "chart_create_session", json!([cs, ""]))?;
    let resolve = format!(
        "={}",
        json!({ "adjustment": series.adjustment, "backadjustment": "default", "symbol": series.symbol })
    );
    send(socket, "resolve_symbol", json!([cs, "sds_sym_1", resolve]))?;
    send(socket, "create_series",
        json!([cs, "sds_1", "s1", "sds_sym_1", series.resolution, bars, ""]))?;
    Ok(cs)
}

/// Next non-heartbeat frame, echoing heartbeats and enforcing the response deadline.
fn next_response(socket: &mut Socket) -> Result<ServerFrame, ProviderError> {
    let deadline = Instant::now() + RESPONSE_TIMEOUT;
    loop {
        if Instant::now() > deadline {
            return Err(ProviderError::other("TradingView stopped responding."));
        }
        let message = socket.read().map_err(|e| ProviderError::other(e.to_string()))?;
        let Message::Text(text) = message else { continue };
        for payload in parse_frames(&text).map_err(|e| ProviderError::data(format!("{e:?}")))? {
            match decode(payload).map_err(ProviderError::data)? {
                ServerFrame::Heartbeat(h) => {
                    socket.send(Message::text(heartbeat_frame(&h)))
                        .map_err(ProviderError::data)?;
                }
                frame => return Ok(frame), // NB: real code must queue the remaining payloads
            }
        }
    }
}

/// Newest `count` candles, or a time range when `range` is set.
pub fn history(
    series: &Series,
    range: Option<(i64, i64)>, // [from_ms, to_ms)
    count: usize,
    step_ms: i64,
) -> Result<Vec<Candle>, ProviderError> {
    let mut socket = open()?;
    let initial = match range {
        Some((from, to)) => {
            (((to - from) as f64 / step_ms as f64 * 1.5).ceil() as usize + count)
                .clamp(2, ANONYMOUS_MAX_BARS)
        }
        None => count.clamp(2, ANONYMOUS_MAX_BARS),
    };
    let cs = open_series(&mut socket, series, initial)?;
    let expected_completions = if let Some((from, to)) = range {
        socket.send(Message::text(encode("modify_series", json!([
            cs, "sds_1", "s1", "sds_sym_1", series.resolution,
            format!("r,{}:{}", from / 1000, (to - 1) / 1000)
        ])))).map_err(ProviderError::data)?;
        2
    } else {
        1
    };

    let mut bars = std::collections::BTreeMap::new(); // open_time -> Candle (later wins)
    let (mut completed, mut earliest, mut previous_earliest) = (0, i64::MAX, None::<i64>);
    loop {
        let frame = next_response(&mut socket)?;
        if let Some(refusal) = frame_refusal(&frame) {
            return Err(map_refusal(refusal)); // -> ProviderError
        }
        for c in frame_candles(&frame) {
            earliest = earliest.min(c.open_time_ms);
            bars.insert(c.open_time_ms, c);
        }
        if matches!(&frame, ServerFrame::Message { method, .. } if method == "series_completed") {
            completed += 1;
            if completed < expected_completions { continue; }
            let have = bars.len();
            let needs_more = match range {
                Some((from, _)) => earliest > from,
                None => have < count,
            };
            if !needs_more || Some(earliest) == previous_earliest { break; }
            previous_earliest = Some(earliest);
            socket.send(Message::text(encode("request_more_data",
                json!([cs, "sds_1", ANONYMOUS_MAX_BARS]))))
                .map_err(ProviderError::data)?;
        }
    }
    let mut out: Vec<Candle> = bars.into_values().collect();
    if let Some((from, to)) = range {
        out.retain(|c| c.open_time_ms >= from && c.open_time_ms < to);
    } else if out.len() > count {
        out.drain(..out.len() - count);
    }
    Ok(out)
}
```

### 6.3 `mod.rs`: the `MarketSource` impl

```rust
pub struct TradingView;
pub const TRADINGVIEW: TradingView = TradingView;

impl MarketSource for TradingView {
    fn fetch_klines(&self, symbol: &str, timeframe: Timeframe, limit: u32)
        -> Result<Vec<Kline>, ProviderError>
    {
        let plan = plan(DataSource::TradingView, timeframe)?; // fold plan for missing natives
        let requested = plan.base_count(limit as usize);
        let base = plan.base();
        let series = Series { symbol, resolution: resolution_of(base)?, adjustment: "splits" };
        let candles = client::history(&series, None, requested, base.nominal_ms())?;
        Ok(plan.shape(to_klines(candles, base.nominal_ms()), requested, limit as usize))
    }

    fn fetch_klines_range(&self, symbol: &str, timeframe: Timeframe,
        start_ms: i64, end_ms: i64, max: usize) -> Result<Vec<Kline>, ProviderError>
    {
        let plan = plan(DataSource::TradingView, timeframe)?;
        let base = plan.base();
        let series = Series { symbol, resolution: resolution_of(base)?, adjustment: "splits" };
        let candles = client::history(&series, Some((start_ms, end_ms.min(now_ms()))),
            plan.base_count(max), base.nominal_ms())?;
        Ok(plan.shape(to_klines(candles, base.nominal_ms()), plan.base_count(max), max))
    }

    fn search_tickers(&self, query: &str) -> Result<Vec<SearchResult>, ProviderError> {
        search::search(query) // GET symbol_search/v3, strip <em>, expand contracts, rank
    }
}

fn to_klines(candles: Vec<Candle>, step_ms: i64) -> Vec<Kline> {
    candles.into_iter().map(|c| Kline {
        open_time: c.open_time_ms,
        close_time: c.open_time_ms + step_ms - 1,
        open: c.open, high: c.high, low: c.low, close: c.close,
        volume: c.volume.unwrap_or(0.0),
    }).collect()
}

/// Native interval token, or UnsupportedInterval so the fold plan takes over.
fn resolution_of(base: Timeframe) -> Result<&'static str, ProviderError> { todo!() }
```

For monthly, weekly and daily bars, `close_time = open + nominal - 1` is wrong
for calendar months (30-day nominal in DegenView). Use
`bucket::next_bucket_start_ms(open) - 1`, as the Kraken live file does.

### 6.4 `live/tradingview.rs`: live bars

Open one socket per symbol with `BAR_COUNT = 2`, send the opening sequence,
echo heartbeats, and for every `du`/`timescale_update` candle call
`inbox.push(symbol, kline)`. Emit a status (live or delayed N seconds) once on
`series_completed` so the chart can badge delayed data. Reconnect with the
existing backoff. Decide whether `LiveFeed::connect` (which expects a
`Session` plus a `Parser`) can host this or whether TradingView needs its own
thread that implements the same inbox contract.

## 7. Phased plan

1. **Protocol core + tests (no UI).** `protocol.rs` with unit tests ported from
   `openchart/server/data/providers/tradingview/protocol.test.ts` (frame
   splitting, concatenated frames, heartbeats, candle decoding incl. missing
   volume, status parsing, error mapping). No network needed.
2. **History client.** `client.rs` plus a feature-gated or `#[ignore]` live
   test against TradingView (BTC, AAPL; 1m, 1h, 1D; range and count; paging past
   the first 5,000 bars). Compare candles against Binance for `BINANCE:BTCUSDT`
   as a sanity check.
3. **Search.** `search.rs` against the real endpoint; fixtures for futures
   contract expansion, `<em>` stripping, missing exchange, dedupe.
4. **Wire into DegenView.** `DataSource::TradingView` variant and metadata,
   `for_source` arm, symbol picker tab, logo + attribution, venue/slug conflict
   (section 5), opt-in setting with a disclosure. Follow
   `docs/agent-guides/market-data.md` exactly.
5. **Live.** `live/tradingview.rs`, socket cap, delayed-data badge, polling
   fallback beyond the cap.
6. **Optional signed-in session** (section 4.8): keychain storage, profile
   validation, `prodata` host, higher bar caps, an "access" check separate from
   "enabled".

Run the repo's own checks (formatting, clippy, tests as defined in its
`AGENTS.md`/`BUILDING.md`) after every phase.

## 8. Verify first

Before writing code, read and confirm:

- `src/service/mod.rs` (`MarketSource`, `for_source`, `normalize`)
- `src/service/market/binance.rs` and `kraken.rs` (closest templates)
- `src/service/market/live/mod.rs`, `live/kraken.rs`, `service/net/ws.rs`
  (can `Keepalive`/`subscribe` express TradingView framing?)
- `src/model/market/source.rs`, `natives/`, `bucket/`, `venue.rs`
- `docs/agent-guides/market-data.md`
- `DataSource::plan` and how natives are declared, so TradingView's interval
  list (section 4.3) is declared once and `serves` agrees with the fetch.

## 9. Open questions for the owner

1. Is shipping an unofficial TradingView source acceptable given its terms?
   Opt-in, off by default, with disclosure?
2. Should indices and other volume-less instruments hide the volume panel or
   show zero?
3. Is the signed-in session worth it, or is anonymous enough?
4. What should DegenView do with delayed data: badge, or block live-only
   features (alerts, paper trading) on it?
