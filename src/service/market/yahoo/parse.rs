//! Yahoo's answers as candles and search hits.

use super::window;
use crate::model::{Kline, Timeframe};
use crate::pine::time::trading_session::MarketSessions;
use crate::service::ProviderError;
use serde_json::Value;

/// A chart answer's bars, oldest first. A row whose prices are not all there is dropped (a gap in
/// the session, or a bar still forming); a missing volume is 0. An error Yahoo words as "no data
/// for this window" is an empty answer, any other is the provider's own words.
#[cfg(test)]
pub(super) fn parse_chart(body: &str, timeframe: Timeframe) -> Result<Vec<Kline>, ProviderError> {
    parse_chart_sessions(body, timeframe).map(|(bars, _)| bars)
}

/// `parse_chart`, with the session windows the answer's `meta` reports.
pub(super) fn parse_chart_sessions(
    body: &str,
    timeframe: Timeframe,
) -> Result<(Vec<Kline>, Option<MarketSessions>), ProviderError> {
    let value: Value = serde_json::from_str(body).map_err(ProviderError::data)?;
    let chart = value
        .get("chart")
        .ok_or_else(|| ProviderError::data("no chart in the answer"))?;
    if let Some(error) = chart.get("error").filter(|error| !error.is_null()) {
        return no_data_or_error(error).map(|bars| (bars, None));
    }
    let Some(result) = chart
        .get("result")
        .and_then(Value::as_array)
        .and_then(|results| results.first())
    else {
        return Ok((Vec::new(), None));
    };
    let sessions = result.get("meta").and_then(parse_sessions);
    let offset_ms = result
        .pointer("/meta/gmtoffset")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        * 1_000;
    let stamps = array(result.get("timestamp"));
    let Some(quote) = result.pointer("/indicators/quote/0") else {
        return Ok((Vec::new(), sessions));
    };
    let (open, high, low, close, volume) = (
        array(quote.get("open")),
        array(quote.get("high")),
        array(quote.get("low")),
        array(quote.get("close")),
        array(quote.get("volume")),
    );
    let mut bars = Vec::with_capacity(stamps.len());
    for (index, stamp) in stamps.iter().enumerate() {
        let at = |series: &[Value]| series.get(index).and_then(Value::as_f64);
        let (Some(stamp), Some(o), Some(h), Some(l), Some(c)) =
            (stamp.as_i64(), at(open), at(high), at(low), at(close))
        else {
            continue;
        };
        let open_time = window::open_ms(timeframe, stamp * 1_000, offset_ms);
        bars.push(Kline {
            open_time,
            close_time: window::close_ms(timeframe, open_time),
            open: o,
            high: h,
            low: l,
            close: c,
            volume: at(volume).filter(|v| *v >= 0.0).unwrap_or(0.0),
        });
    }
    bars.sort_by_key(|bar| bar.open_time);
    bars.dedup_by_key(|bar| bar.open_time);
    Ok((bars, sessions))
}

/// The session windows of a chart answer's `meta`: the zone is `exchangeTimezoneName` (an IANA
/// name; the `timezone` of a period is an abbreviation such as `EST`), the hours are the pre,
/// regular and post periods of one day, as `HHMM-HHMM` in the exchange's local time on weekdays.
/// None unless the answer reports a regular period and at least one extended one: without extended
/// hours there is nothing for a chart to switch, and a weekday-only guess would misread a market
/// that trades on weekends.
pub(super) fn parse_sessions(meta: &Value) -> Option<MarketSessions> {
    let zone = meta.get("exchangeTimezoneName")?.as_str()?;
    let period = |name: &str| {
        let periods = meta.get("tradingPeriods").and_then(|all| all.get(name));
        // `tradingPeriods.<name>` is a list of one-period lists, one per day.
        let first = periods
            .and_then(Value::as_array)
            .and_then(|days| days.first())
            .and_then(|day| day.as_array().map_or(Some(day), |list| list.first()));
        let current = meta
            .get("currentTradingPeriod")
            .and_then(|all| all.get(name));
        window_text(first.or(current)?)
    };
    let regular = period("regular")?;
    let (pre, post) = (period("pre"), period("post"));
    if pre.is_none() && post.is_none() {
        return None;
    }
    MarketSessions::from_windows(zone, &regular, pre.as_deref(), post.as_deref())
}

/// `"HHMM-HHMM:23456"` for a period `{start, end, gmtoffset}` (epoch seconds, offset in seconds).
fn window_text(period: &Value) -> Option<String> {
    let number = |key: &str| period.get(key).and_then(Value::as_i64);
    let (start, end, offset) = (number("start")?, number("end")?, number("gmtoffset")?);
    if end <= start {
        return None;
    }
    let local = |seconds: i64| {
        let minutes = (seconds + offset).div_euclid(60).rem_euclid(24 * 60);
        format!("{:02}{:02}", minutes / 60, minutes % 60)
    };
    Some(format!("{}-{}:23456", local(start), local(end)))
}

fn array(value: Option<&Value>) -> &[Value] {
    value
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
}

/// Yahoo answers a window with nothing in it as an error ("Data doesn't exist for startDate = …").
fn no_data_or_error(error: &Value) -> Result<Vec<Kline>, ProviderError> {
    let text = |key| error.get(key).and_then(Value::as_str).unwrap_or_default();
    let (code, description) = (text("code"), text("description"));
    if description.contains("Data doesn't exist") || description.contains("No data found") {
        return Ok(Vec::new());
    }
    Err(if code == "Not Found" {
        ProviderError::other("Yahoo Finance does not list this symbol.")
    } else if description.is_empty() {
        ProviderError::other("Yahoo Finance refused the request.")
    } else {
        ProviderError::other(format!("Yahoo Finance: {description}"))
    })
}

/// One match of `/v1/finance/search`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Hit {
    pub symbol: String,
    pub name: String,
}

/// The quotes of a search answer, in Yahoo's order; a quote without a symbol is dropped, and a
/// name is the long one, else the short one, else empty.
pub(super) fn parse_search(body: &str) -> Result<Vec<Hit>, ProviderError> {
    let value: Value = serde_json::from_str(body).map_err(ProviderError::data)?;
    Ok(array(value.get("quotes"))
        .iter()
        .filter_map(|quote| {
            let text = |key| {
                quote
                    .get(key)
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|text| !text.is_empty())
            };
            Some(Hit {
                symbol: text("symbol")?.to_owned(),
                name: text("longname")
                    .or_else(|| text("shortname"))
                    .unwrap_or_default()
                    .to_owned(),
            })
        })
        .collect())
}
