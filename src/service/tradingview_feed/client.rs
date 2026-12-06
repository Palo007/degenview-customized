//! One short-lived socket per history read. Heartbeats are echoed but never extend a pending
//! response's timeout. The socket goes through `net::ws`, so it follows the proxy setting.

use super::protocol::{
    Candle, Refusal, ServerFrame, decode, encode, frame_candles, frame_offers_24h, frame_refusal,
    frame_sessions, heartbeat_frame, parse_frames,
};
use crate::pine::time::trading_session::MarketSessions;
use crate::service::net::ws;
use degenview_market::error::{ErrorKind, ProviderError};
use degenview_market::ports::http::Error;
use degenview_market_core::DataSource;
use degenview_market_core::market::session_mode::SessionMode;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::io;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use tungstenite::Message;

pub(crate) const DATA_HOST: &str = "data.tradingview.com";
pub(crate) const DATA_URL: &str =
    "wss://data.tradingview.com/socket.io/websocket?from=chart%2F&type=chart";
pub(crate) const ORIGIN: &str = "https://data.tradingview.com";
pub(crate) const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
     (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36";

/// Silence tolerated while a response is pending. Heartbeats do not count as a response.
pub(super) const RESPONSE_TIMEOUT: Duration = Duration::from_secs(30);
/// The symbols (upper case) whose `symbol_resolved` listed a `24h` subsession, learned from the
/// reads so far. An Extended read of one of them asks for `24h` (pre, post and overnight bars);
/// of any other, for `extended`, since a symbol without the subsession would be served the
/// regular hours alone when it is asked for `24h`.
static TRADES_OVERNIGHT: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// Records that `symbol` has a `24h` subsession; whether this is news.
fn learn_overnight(symbol: &str) -> bool {
    TRADES_OVERNIGHT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(symbol.to_uppercase())
}

/// The `session` value of a resolve request; `None` (the key is left out) for the regular hours.
pub(super) fn session_value(series: &Series) -> Option<&'static str> {
    if series.session != SessionMode::Extended {
        return None;
    }
    let overnight = TRADES_OVERNIGHT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .contains(&series.symbol.to_uppercase());
    Some(if overnight { "24h" } else { "extended" })
}

/// The smallest history window TradingView admits an anonymous session: bars per request, and
/// the most one read asks for.
pub const ANONYMOUS_MAX_BARS: usize = 5_000;
/// A read that keeps asking for more history stops here, whatever the server says.
const MAX_PAGES: usize = 30;

/// What to read: `symbol` is `EXCHANGE:SYMBOL`, `resolution` a TradingView token (`"60"`, `"D"`).
pub struct Series<'a> {
    pub symbol: &'a str,
    pub resolution: &'a str,
    /// `splits`, `dividends` or `none`.
    pub adjustment: &'a str,
    /// Extended adds the pre- and post-market bars of a symbol that has them.
    pub session: SessionMode,
}

/// The two things a read needs from a socket, so the paging logic can be tested without one.
pub(super) trait Link {
    fn send(&mut self, frame: String) -> Result<(), ProviderError>;
    /// The next text message; `Ok(None)` when nothing arrived for a moment.
    fn recv(&mut self) -> Result<Option<String>, ProviderError>;
}

type Socket = tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<std::net::TcpStream>>;

struct WsLink(Socket);

impl Link for WsLink {
    fn send(&mut self, frame: String) -> Result<(), ProviderError> {
        self.0.send(Message::Text(frame.into())).map_err(|error| {
            ProviderError::http(DataSource::TradingView, Error::Network(error.to_string()))
        })
    }

    fn recv(&mut self) -> Result<Option<String>, ProviderError> {
        match self.0.read() {
            Ok(Message::Text(text)) => Ok(Some(text.as_str().to_owned())),
            Ok(Message::Close(_)) => Err(ProviderError::http(
                DataSource::TradingView,
                Error::Network("the connection closed".to_owned()),
            )),
            Ok(_) => Ok(None),
            Err(tungstenite::Error::Io(error))
                if matches!(
                    error.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) =>
            {
                Ok(None)
            }
            Err(error) => Err(ProviderError::http(
                DataSource::TradingView,
                Error::Network(error.to_string()),
            )),
        }
    }
}

pub(super) fn open() -> Result<impl Link, ProviderError> {
    let headers = [("Origin", ORIGIN), ("User-Agent", USER_AGENT)];
    let (socket, _route) =
        ws::connect_with_headers(DATA_URL, DATA_HOST, 443, &headers).map_err(|error| {
            ProviderError::http(
                DataSource::TradingView,
                Error::Network(format!("connection failed: {error}")),
            )
        })?;
    Ok(WsLink(socket))
}

/// `prefix` plus 12 random characters of `[a-z0-9]`.
pub(super) fn session_id(prefix: &str) -> String {
    const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let mut bytes = [0_u8; 12];
    if getrandom::fill(&mut bytes).is_err() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_nanos());
        for (index, byte) in bytes.iter_mut().enumerate() {
            *byte = (nanos >> (index * 5)) as u8;
        }
    }
    let mut id = String::from(prefix);
    id.extend(
        bytes
            .iter()
            .map(|byte| ALPHABET[usize::from(*byte) % ALPHABET.len()] as char),
    );
    id
}

/// The messages that start a chart session for `series` with `bars` initial bars. Returns the
/// session id and the frames to send, in order.
pub(crate) fn opening_frames(series: &Series, bars: usize) -> (String, Vec<String>) {
    opening_frames_as(series, session_value(series), bars)
}

/// `opening_frames`, asking for the `session` subsession (`None`: the regular hours).
fn opening_frames_as(
    series: &Series,
    session: Option<&'static str>,
    bars: usize,
) -> (String, Vec<String>) {
    let cs = session_id("cs_");
    let mut spec = json!({
        "adjustment": series.adjustment,
        "backadjustment": "default",
        "symbol": series.symbol,
    });
    if let Some(session) = session {
        spec["session"] = json!(session);
    }
    let resolve = format!("={spec}");
    let frames = vec![
        encode("set_auth_token", json!(["unauthorized_user_token"])),
        encode("set_locale", json!(["en", "US"])),
        encode("chart_create_session", json!([cs, ""])),
        encode("resolve_symbol", json!([cs, "sds_sym_1", resolve])),
        encode(
            "create_series",
            json!([cs, "sds_1", "s1", "sds_sym_1", series.resolution, bars, ""]),
        ),
    ];
    (cs, frames)
}

/// `[from, to)` as the `modify_series` range argument (seconds, `to` inclusive).
pub(super) fn range_argument(from_ms: i64, to_ms: i64) -> String {
    format!(
        "r,{}:{}",
        from_ms.div_euclid(1000),
        (to_ms - 1).div_euclid(1000)
    )
}

/// How many bars to ask for first.
pub(super) fn initial_bars(range: Option<(i64, i64)>, count: usize, step_ms: i64) -> usize {
    match range {
        Some((from, to)) => {
            let span = (to - from).max(0) as f64 / step_ms.max(1) as f64;
            ((span * 1.5).ceil() as usize + count).clamp(2, ANONYMOUS_MAX_BARS)
        }
        None => count.clamp(2, ANONYMOUS_MAX_BARS),
    }
}

pub(super) fn refusal_error(refusal: Refusal, symbol: &str) -> ProviderError {
    match refusal {
        Refusal::AccessDenied(text) => ProviderError::refused(
            DataSource::TradingView,
            format!("TradingView denies this data ({text}) for {symbol}."),
        ),
        Refusal::NotFound(_) => {
            ProviderError::new(DataSource::TradingView, ErrorKind::UnknownSymbol)
        }
        Refusal::UnsupportedInterval(_) => ProviderError::refused(
            DataSource::TradingView,
            format!("TradingView has no such interval for {symbol}."),
        ),
        Refusal::Other(text) => ProviderError::refused(
            DataSource::TradingView,
            format!("TradingView could not serve {symbol}: {text}"),
        ),
    }
}

/// Reads frames, echoing heartbeats, and enforces the response deadline.
struct Reader<'a, L: Link> {
    link: &'a mut L,
    queue: VecDeque<ServerFrame>,
    /// When something other than a heartbeat last arrived, or a request was last sent.
    progress: Instant,
    timeout: Duration,
}

impl<'a, L: Link> Reader<'a, L> {
    fn new(link: &'a mut L, timeout: Duration) -> Self {
        Self {
            link,
            queue: VecDeque::new(),
            progress: Instant::now(),
            timeout,
        }
    }

    fn request(&mut self, frame: String) -> Result<(), ProviderError> {
        self.progress = Instant::now();
        self.link.send(frame)
    }

    /// The next frame that is not a heartbeat.
    fn next(&mut self) -> Result<ServerFrame, ProviderError> {
        loop {
            if let Some(frame) = self.queue.pop_front() {
                return Ok(frame);
            }
            if self.progress.elapsed() > self.timeout {
                return Err(ProviderError::http(
                    DataSource::TradingView,
                    Error::Network("stopped responding".to_owned()),
                ));
            }
            let Some(text) = self.link.recv()? else {
                continue;
            };
            for payload in parse_frames(&text)
                .map_err(|error| ProviderError::malformed(DataSource::TradingView, error))?
            {
                match decode(payload)
                    .map_err(|error| ProviderError::malformed(DataSource::TradingView, error))?
                {
                    ServerFrame::Heartbeat(beat) => self.link.send(heartbeat_frame(&beat))?,
                    frame => {
                        self.progress = Instant::now();
                        self.queue.push_back(frame);
                    }
                }
            }
        }
    }
}

/// The newest `count` candles of `series`, or the ones opening in `range` (`[from_ms, to_ms)`),
/// oldest first, at most `count` (the newest). `step_ms` sizes the first request.
pub(super) fn history(
    series: &Series,
    range: Option<(i64, i64)>,
    count: usize,
    step_ms: i64,
) -> Result<(Vec<Candle>, Option<MarketSessions>), ProviderError> {
    let mut link = open()?;
    history_sessions_over(&mut link, series, range, count, step_ms, RESPONSE_TIMEOUT)
}

#[cfg(test)]
pub(super) fn history_over<L: Link>(
    link: &mut L,
    series: &Series,
    range: Option<(i64, i64)>,
    count: usize,
    step_ms: i64,
    timeout: Duration,
) -> Result<Vec<Candle>, ProviderError> {
    history_sessions_over(link, series, range, count, step_ms, timeout).map(|(candles, _)| candles)
}

/// `history_over`, with the session windows the server resolved the symbol to (None when it sent
/// none, or none this app can read). The first Extended read of a symbol that trades through the
/// night is asked for "extended" before the server says so; it is read again as "24h".
///
/// TradingView's "24h" history starts at the first night session it recorded, so it can be
/// shorter than "extended": a stock listed today trades its first day before any night, and
/// that day is missing from "24h". When a "24h" read runs out of history before what was asked,
/// the older bars come from an "extended" read.
pub(super) fn history_sessions_over<L: Link>(
    link: &mut L,
    series: &Series,
    range: Option<(i64, i64)>,
    count: usize,
    step_ms: i64,
    timeout: Duration,
) -> Result<(Vec<Candle>, Option<MarketSessions>), ProviderError> {
    let first = session_value(series);
    let mut read = read_series(link, series, first, range, count, step_ms, timeout)?;
    if read.offers_24h && learn_overnight(series.symbol) && series.session == SessionMode::Extended
    {
        read = read_series(link, series, Some("24h"), range, count, step_ms, timeout)?;
    }
    let session = session_value(series);
    let SeriesRead {
        mut candles,
        sessions,
        ran_out,
        ..
    } = read;
    if session == Some("24h") && ran_out {
        let oldest = candles.first().map(|candle| candle.open_time_ms);
        let older = read_series(
            link,
            series,
            Some("extended"),
            range,
            count,
            step_ms,
            timeout,
        )?;
        let mut merged: Vec<Candle> = older
            .candles
            .into_iter()
            .filter(|candle| oldest.is_none_or(|oldest| candle.open_time_ms < oldest))
            .collect();
        merged.append(&mut candles);
        if merged.len() > count {
            merged.drain(..merged.len() - count);
        }
        candles = merged;
    }
    Ok((candles, sessions))
}

/// What one read of a series returned.
struct SeriesRead {
    candles: Vec<Candle>,
    sessions: Option<MarketSessions>,
    /// The server listed a `24h` subsession for the symbol.
    offers_24h: bool,
    /// The server had no older bars before the read had what it asked for.
    ran_out: bool,
}

/// One read of `series` as the `session` subsession (`None`: the regular hours).
fn read_series<L: Link>(
    link: &mut L,
    series: &Series,
    session: Option<&'static str>,
    range: Option<(i64, i64)>,
    count: usize,
    step_ms: i64,
    timeout: Duration,
) -> Result<SeriesRead, ProviderError> {
    let mut reader = Reader::new(link, timeout);
    let (cs, frames) = opening_frames_as(series, session, initial_bars(range, count, step_ms));
    for frame in frames {
        reader.request(frame)?;
    }
    let mut expected = 1;
    if let Some((from, to)) = range {
        reader.request(encode(
            "modify_series",
            json!([
                cs,
                "sds_1",
                "s1",
                "sds_sym_1",
                series.resolution,
                range_argument(from, to)
            ]),
        ))?;
        // The create and the modify each complete; the second one counts.
        expected = 2;
    }

    let mut sessions = None;
    let mut offers_24h = false;
    let mut bars: BTreeMap<i64, Candle> = BTreeMap::new();
    let (mut completed, mut previous_earliest) = (0, None::<i64>);
    let mut ran_out = false;
    for _ in 0..MAX_PAGES * 2 {
        // Read until the next completion.
        loop {
            let frame = reader.next()?;
            if let Some(refusal) = frame_refusal(&frame) {
                return Err(refusal_error(refusal, series.symbol));
            }
            if sessions.is_none() {
                sessions = frame_sessions(&frame);
            }
            offers_24h |= frame_offers_24h(&frame);
            for candle in frame_candles(&frame) {
                bars.insert(candle.open_time_ms, candle);
            }
            if matches!(&frame, ServerFrame::Message { method, .. } if method == "series_completed")
            {
                completed += 1;
                break;
            }
        }
        if completed < expected {
            continue;
        }
        let earliest = bars.keys().next().copied();
        let needs_more = match range {
            Some((from, _)) => earliest.is_none_or(|first| first > from),
            None => bars.len() < count,
        };
        if !needs_more {
            break;
        }
        if earliest == previous_earliest {
            ran_out = true;
            break;
        }
        previous_earliest = earliest;
        reader.request(encode(
            "request_more_data",
            json!([cs, "sds_1", ANONYMOUS_MAX_BARS]),
        ))?;
    }

    let mut out: Vec<Candle> = bars.into_values().collect();
    if let Some((from, to)) = range {
        out.retain(|candle| candle.open_time_ms >= from && candle.open_time_ms < to);
    }
    if out.len() > count {
        out.drain(..out.len() - count);
    }
    Ok(SeriesRead {
        candles: out,
        sessions,
        offers_24h,
        ran_out,
    })
}
