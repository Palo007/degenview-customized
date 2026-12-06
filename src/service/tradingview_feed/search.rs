//! TradingView's symbol search: one HTTPS GET, parsed into listings.

use super::client::USER_AGENT;
use crate::service::net::http;
use degenview_market::error::ProviderError;
use degenview_market::ports::http as ports;
use degenview_market_core::DataSource;
use serde_json::Value;
use std::collections::HashSet;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const SEARCH_URL: &str = "https://symbol-search.tradingview.com/symbol_search/v3/";
/// TradingView's own symbol artwork, the round logos its search and watchlists show.
const LOGO_CDN: &str = "https://s3-symbol-logo.tradingview.com";
/// How long every search stays quiet after TradingView answers 429.
const COOLDOWN: Duration = Duration::from_secs(60);
/// Hits kept of one search.
pub(super) const MAX_HITS: usize = 30;

/// One market TradingView lists: `exchange:symbol` is what the chart is opened with.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Listing {
    pub exchange: String,
    pub symbol: String,
    pub description: String,
    /// TradingView's `type`: `stock`, `crypto`, `futures`, `forex`, `index`, ...
    pub kind: String,
    pub currency: Option<String>,
    /// TradingView's artwork for the market (`crypto/XTVCBTC`, `apple`), as [`logo_url`] serves it.
    pub logo: Option<String>,
}

/// Where TradingView serves the artwork `logoid` names.
pub(crate) fn logo_url(logoid: &str) -> String {
    format!("{LOGO_CDN}/{logoid}.svg")
}

impl Listing {
    /// `NASDAQ:AAPL`.
    pub fn full_symbol(&self) -> String {
        format!("{}:{}", self.exchange, self.symbol)
    }
}

/// One cooldown shared by every search: after a 429 no request goes out until it ends.
pub(super) struct Cooldown(Mutex<Option<Instant>>);

impl Cooldown {
    pub const fn new() -> Self {
        Self(Mutex::new(None))
    }

    /// Whether a request may go out at `now`.
    pub fn open_at(&self, now: Instant) -> bool {
        degenview_market_core::lock::lock(&self.0).is_none_or(|until| now >= until)
    }

    pub fn trip_at(&self, now: Instant, length: Duration) {
        *degenview_market_core::lock::lock(&self.0) = Some(now + length);
    }
}

static COOLDOWN_GATE: Cooldown = Cooldown::new();

pub(crate) fn search(query: &str) -> Result<Vec<Listing>, ProviderError> {
    let text = query.trim();
    if text.is_empty() {
        return Ok(Vec::new());
    }
    if !COOLDOWN_GATE.open_at(Instant::now()) {
        return Err(ProviderError::http(
            DataSource::TradingView,
            ports::Error::Status(429),
        ));
    }
    let url = search_url(text);
    let headers = [
        ("Accept", "application/json"),
        ("Origin", "https://www.tradingview.com"),
        ("Referer", "https://www.tradingview.com/"),
        ("User-Agent", USER_AGENT),
    ];
    let body = match http::get_text(&url, &headers, http::Retry::Never) {
        Ok(body) => body,
        Err(error) => {
            if error == http::Error::Status(429) {
                COOLDOWN_GATE.trip_at(Instant::now(), COOLDOWN);
            }
            return Err(ProviderError::http(
                DataSource::TradingView,
                match error {
                    http::Error::Status(code) => ports::Error::Status(code),
                    http::Error::BodyTooLarge(limit) => ports::Error::BodyTooLarge(limit),
                    http::Error::Network(detail) => ports::Error::Network(detail),
                },
            ));
        }
    };
    parse_listings(&body)
}

/// The search request for `text`: an `EXCHANGE:TEXT` query narrows the search to that venue.
pub(super) fn search_url(text: &str) -> String {
    let (exchange, text) = match text.split_once(':') {
        Some((venue, rest))
            if !venue.is_empty()
                && !rest.trim().is_empty()
                && valid_exchange(&venue.to_uppercase()) =>
        {
            (venue.to_uppercase(), rest.trim())
        }
        _ => (String::new(), text),
    };
    let query = [
        ("text", text),
        ("hl", "1"),
        ("exchange", exchange.as_str()),
        ("lang", "en"),
        ("search_type", "undefined"),
        ("domain", "production"),
        ("sort_by_country", "US"),
    ]
    .iter()
    .map(|(key, value)| format!("{key}={}", percent_encode(value)))
    .collect::<Vec<_>>()
    .join("&");
    format!("{SEARCH_URL}?{query}")
}

fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn valid_exchange(code: &str) -> bool {
    !code.is_empty()
        && code.chars().all(|ch| {
            ch.is_ascii_uppercase() || ch.is_ascii_digit() || matches!(ch, '_' | '.' | '-')
        })
}

/// Removes the `<em>` highlight tags and decodes the HTML entities TradingView leaves in names.
pub(super) fn clean_text(raw: &str) -> String {
    let mut text = raw.to_owned();
    for tag in ["<em>", "</em>", "<EM>", "</EM>"] {
        text = text.replace(tag, "");
    }
    decode_entities(&text).trim().to_owned()
}

fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        let decoded = tail
            .find(';')
            .filter(|end| *end <= 10)
            .and_then(|end| entity(&tail[1..end]).map(|ch| (ch, end)));
        match decoded {
            Some((ch, end)) => {
                out.push(ch);
                rest = &tail[end + 1..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn entity(name: &str) -> Option<char> {
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some(' '),
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => number.parse().ok()?,
            };
            char::from_u32(code)
        }
    }
}

fn text_of(row: &Value, key: &str) -> Option<String> {
    row.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

/// The artwork id of a row: the contract's own, else its family's. `logo.logoid` is what
/// TradingView draws; `logoid` and `base-currency-logoid` are older names of the same.
fn logo_of(family: &Value, contract: Option<&Value>) -> Option<String> {
    let of = |row: &Value| {
        row.pointer("/logo/logoid")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| text_of(row, "logoid"))
            .or_else(|| text_of(row, "base-currency-logoid"))
            .filter(|id| !id.trim().is_empty())
    };
    contract.and_then(of).or_else(|| of(family))
}

/// `{ "symbols": [...] }` into listings: futures families expand into their contracts, names are
/// cleaned, rows with no usable exchange or symbol are dropped and `EXCHANGE:SYMBOL` is unique.
pub(super) fn parse_listings(body: &str) -> Result<Vec<Listing>, ProviderError> {
    let value: Value = serde_json::from_str(body)
        .map_err(|error| ProviderError::malformed(DataSource::TradingView, error))?;
    let rows = value
        .get("symbols")
        .and_then(Value::as_array)
        .ok_or_else(|| {
            ProviderError::malformed(DataSource::TradingView, "answered without symbols")
        })?;
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for family in rows {
        let contracts = family.get("contracts").and_then(Value::as_array);
        let expanded: Vec<(&Value, Option<&Value>)> = match contracts {
            Some(contracts) => contracts.iter().map(|c| (family, Some(c))).collect(),
            None => vec![(family, None)],
        };
        for (family, contract) in expanded {
            let field = |key: &str| {
                contract
                    .and_then(|c| text_of(c, key))
                    .or_else(|| text_of(family, key))
            };
            let Some(symbol) = field("symbol")
                .map(|s| clean_text(&s))
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let Some(exchange) = ["prefix", "source_id", "exchange"]
                .iter()
                .find_map(|key| field(key))
                .map(|code| code.to_uppercase())
                .filter(|code| valid_exchange(code))
            else {
                continue;
            };
            let description = match (
                text_of(family, "description"),
                contract.and_then(|c| text_of(c, "description")),
            ) {
                (Some(family), Some(contract)) => format!("{family} · {contract}"),
                (family, contract) => contract.or(family).unwrap_or_default(),
            };
            let kind = field("type").unwrap_or_default();
            // Mark price, premium and index price series of a contract are not markets to chart.
            if kind == "derivative-metrics" {
                continue;
            }
            let listing = Listing {
                exchange,
                symbol,
                description: clean_text(&description),
                kind,
                currency: field("currency_code"),
                logo: logo_of(family, contract),
            };
            if seen.insert(listing.full_symbol()) {
                out.push(listing);
            }
        }
    }
    out.truncate(MAX_HITS);
    Ok(out)
}
