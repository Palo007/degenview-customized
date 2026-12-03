// Framing, heartbeat, candle and status decoding, and the test cases are ported from OpenChart's
// TradingView provider (server/data/providers/tradingview/protocol.ts), MIT licensed.
// Copyright (c) 2026 Longsurf, Inc.

//! TradingView's socket.io-style framing and the few wire shapes DegenView trusts.

use crate::pine::time::trading_session::MarketSessions;
use serde::Deserialize;
use serde_json::{Value, json};

/// `~m~<len>~m~<payload>`; `<len>` counts UTF-16 code units, like JavaScript's `string.length`.
pub(crate) fn frame(payload: &str) -> String {
    format!("~m~{}~m~{}", payload.encode_utf16().count(), payload)
}

/// One client command: `{"m": method, "p": params}`, framed.
pub(crate) fn encode(method: &str, params: Value) -> String {
    frame(&json!({ "m": method, "p": params }).to_string())
}

/// The echo a server heartbeat (`~h~42`) is answered with: the same payload, framed.
pub(crate) fn heartbeat_frame(payload: &str) -> String {
    frame(payload)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FrameError {
    NoPrefix,
    Unterminated,
    BadLength,
    Short,
}

impl std::fmt::Display for FrameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NoPrefix => "TradingView frame has no length prefix",
            Self::Unterminated => "TradingView frame length is unterminated",
            Self::BadLength => "TradingView frame length is not a number",
            Self::Short => "TradingView frame is shorter than its length",
        })
    }
}

/// Splits one WebSocket message into its payloads (a message may hold several records).
pub(crate) fn parse_frames(input: &str) -> Result<Vec<&str>, FrameError> {
    let mut out = Vec::new();
    let mut rest = input;
    while !rest.is_empty() {
        let after = rest.strip_prefix("~m~").ok_or(FrameError::NoPrefix)?;
        let end = after.find("~m~").ok_or(FrameError::Unterminated)?;
        let len: usize = after[..end].parse().map_err(|_| FrameError::BadLength)?;
        let body = &after[end + 3..];
        // Walk characters until `len` UTF-16 units are consumed.
        let mut units = 0;
        let mut cut = None;
        for (index, ch) in body.char_indices() {
            if units >= len {
                cut = Some(index);
                break;
            }
            units += ch.len_utf16();
        }
        let cut = match cut {
            Some(index) if units == len => index,
            None if units == len => body.len(),
            _ => return Err(FrameError::Short),
        };
        out.push(&body[..cut]);
        rest = &body[cut..];
    }
    Ok(out)
}

/// The answer to a server message that wants one: every heartbeat record in it, echoed and framed.
/// `None` when the message holds no heartbeat (or is not framed at all).
pub(crate) fn heartbeat_reply(text: &str) -> Option<String> {
    let payloads = parse_frames(text).ok()?;
    let echoes: String = payloads
        .iter()
        .filter(|payload| payload.starts_with("~h~"))
        .map(|payload| heartbeat_frame(payload))
        .collect();
    (!echoes.is_empty()).then_some(echoes)
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ServerFrame {
    Heartbeat(String),
    /// The first message of a connection: an object with no `m`.
    Hello,
    Message {
        method: String,
        params: Vec<Value>,
    },
}

pub(crate) fn decode(payload: &str) -> Result<ServerFrame, serde_json::Error> {
    if payload.starts_with("~h~") {
        return Ok(ServerFrame::Heartbeat(payload.to_owned()));
    }
    #[derive(Deserialize)]
    struct Envelope {
        m: Option<String>,
        p: Option<Vec<Value>>,
    }
    let envelope: Envelope = serde_json::from_str(payload)?;
    Ok(match envelope.m {
        None => ServerFrame::Hello,
        Some(method) => ServerFrame::Message {
            method,
            params: envelope.p.unwrap_or_default(),
        },
    })
}

/// One decoded candle; `volume` is `None` when the source sends none (indices, yields).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Candle {
    pub open_time_ms: i64,
    pub open: f64,
    pub high: f64,
    pub low: f64,
    pub close: f64,
    pub volume: Option<f64>,
}

/// The candles of series `sds_1` in a `timescale_update` or `du` frame. A malformed candle (a
/// missing or non-finite price, a negative volume) is dropped alone, never its siblings.
pub(crate) fn frame_candles(frame: &ServerFrame) -> Vec<Candle> {
    let ServerFrame::Message { method, params } = frame else {
        return Vec::new();
    };
    if method != "timescale_update" && method != "du" {
        return Vec::new();
    }
    let Some(rows) = params
        .get(1)
        .and_then(|value| value.get("sds_1"))
        .and_then(|value| value.get("s"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    rows.iter().filter_map(candle).collect()
}

/// The session windows of a `symbol_resolved` frame. The ids and string format of its
/// `subsessions` are read defensively: the regular hours come from the `regular` subsession, else
/// the top-level `session`; `premarket` and `postmarket` subsessions are the extended hours, kept
/// only when a string this app's session parser reads. The `night` subsession is the overnight
/// window (20:00-04:00 on a US stock). None when the zone or the regular hours are
/// unreadable, so a chart never guesses.
pub(crate) fn frame_sessions(frame: &ServerFrame) -> Option<MarketSessions> {
    let ServerFrame::Message { method, params } = frame else {
        return None;
    };
    if method != "symbol_resolved" {
        return None;
    }
    resolved_sessions(params.get(2)?)
}

fn resolved_sessions(resolved: &Value) -> Option<MarketSessions> {
    let zone = resolved.get("timezone")?.as_str()?;
    let subsessions = resolved.get("subsessions").and_then(Value::as_array);
    let subsession = |id: &str| {
        subsessions?
            .iter()
            .find(|sub| sub.get("id").and_then(Value::as_str) == Some(id))
            .and_then(|sub| sub.get("session")?.as_str())
    };
    let regular = subsession("regular").or_else(|| resolved.get("session")?.as_str())?;
    // `has_extended_hours: false` is the server saying there is nothing outside the regular hours.
    let extended = resolved
        .get("has_extended_hours")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let (pre, post, night) = if extended {
        (
            subsession("premarket"),
            subsession("postmarket"),
            subsession("night"),
        )
    } else {
        (None, None, None)
    };
    // A malformed extended string drops that window alone, not the regular one.
    let sessions = MarketSessions::from_windows(zone, regular, pre, post)
        .or_else(|| MarketSessions::from_windows(zone, regular, None, None))?;
    match night {
        Some(window) => sessions.clone().with_overnight(window).or(Some(sessions)),
        None => Some(sessions),
    }
}

/// Whether a `symbol_resolved` frame lists the `24h` subsession: the symbol trades through the
/// night, and a read that asks for `24h` gets those bars as well as the pre- and post-market.
pub(crate) fn frame_offers_24h(frame: &ServerFrame) -> bool {
    let ServerFrame::Message { method, params } = frame else {
        return false;
    };
    method == "symbol_resolved"
        && params
            .get(2)
            .and_then(|resolved| resolved.get("subsessions")?.as_array())
            .is_some_and(|subsessions| {
                subsessions
                    .iter()
                    .any(|sub| sub.get("id").and_then(Value::as_str) == Some("24h"))
            })
}

fn candle(row: &Value) -> Option<Candle> {
    let values = row.get("v")?.as_array()?;
    let number = |index: usize| values.get(index)?.as_f64().filter(|x| x.is_finite());
    let volume = match values.get(5) {
        None | Some(Value::Null) => None,
        Some(raw) => Some(raw.as_f64().filter(|x| x.is_finite() && *x >= 0.0)?),
    };
    Some(Candle {
        open_time_ms: (number(0)? * 1000.0).round() as i64,
        open: number(1)?,
        high: number(2)?,
        low: number(3)?,
        close: number(4)?,
        volume,
    })
}

/// Whether a stream is real time, as the server says in `series_completed`'s `p[2]`. Delay is never
/// inferred from bar times.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum StreamStatus {
    Live,
    Delayed { seconds: u64 },
    Unknown,
}

pub(crate) fn stream_status(frame: &ServerFrame) -> Option<StreamStatus> {
    let ServerFrame::Message { method, params } = frame else {
        return None;
    };
    if method != "series_completed" {
        return None;
    }
    Some(match params.get(2).and_then(Value::as_str) {
        Some("streaming") => StreamStatus::Live,
        Some(mode) => mode
            .strip_prefix("delayed_streaming_")
            .and_then(|seconds| seconds.parse().ok())
            .filter(|seconds| *seconds > 0)
            .map_or(StreamStatus::Unknown, |seconds| StreamStatus::Delayed {
                seconds,
            }),
        None => StreamStatus::Unknown,
    })
}

/// Why TradingView refused a series.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum Refusal {
    AccessDenied(String),
    NotFound(String),
    UnsupportedInterval(String),
    Other(String),
}

/// The refusal in a `symbol_error`, `series_error`, `critical_error` or `protocol_error` frame.
pub(crate) fn frame_refusal(frame: &ServerFrame) -> Option<Refusal> {
    let ServerFrame::Message { method, params } = frame else {
        return None;
    };
    let reason = match method.as_str() {
        "symbol_error" => params.get(2).and_then(Value::as_str),
        "series_error" => params.get(3).and_then(Value::as_str),
        "critical_error" | "protocol_error" => {
            return Some(Refusal::Other(format!("TradingView: {method}")));
        }
        _ => return None,
    };
    Some(classify(reason.unwrap_or("TradingView refused the series")))
}

pub(crate) fn classify(text: &str) -> Refusal {
    let low = text.to_lowercase();
    let text = text.to_owned();
    if low.contains("not entitled") || low.contains("permission denied") {
        Refusal::AccessDenied(text)
    } else if [
        "invalid symbol",
        "unknown symbol",
        "not found",
        "resolve error",
    ]
    .iter()
    .any(|key| low.contains(key))
    {
        Refusal::NotFound(text)
    } else if low.contains("unsupported resolution") {
        Refusal::UnsupportedInterval(text)
    } else {
        Refusal::Other(text)
    }
}
