//! What Bybit answers in, whatever the request: its HTTP statuses and the `retCode` envelope.
//! Failures arrive as HTTP 200 with a `retCode` other than 0; some regions are refused with
//! HTTP 403.

use super::Bybit;
use crate::error::{ErrorKind, ProviderError, Statuses};
use crate::ports::http::Request;
use degenview_market_core::exchange::Market;
use degenview_market_core::{DataSource, Listing};
use serde_json::Value;

/// What v5 calls `market`, in a REST `category` and in the path of a public socket.
pub(crate) fn category(market: Market) -> &'static str {
    match market {
        Market::Spot => "spot",
        Market::Perpetual => "linear",
    }
}

/// Whether `pair` (a Bybit symbol without the `.P`) on `market` is an inverse perpetual: coin
/// margined, quoted in USD (`BTCUSD`), where the linear ones are quoted in USDT or USDC. Contract
/// sizes there are dollars, and the candle and ticker turnover is the base coin.
pub(crate) fn is_inverse(market: Market, pair: &str) -> bool {
    market == Market::Perpetual && pair.to_uppercase().ends_with("USD")
}

/// `category` for the one market `pair` names: a perpetual quoted in USD is `inverse`.
pub(crate) fn category_of(market: Market, pair: &str) -> &'static str {
    if is_inverse(market, pair) {
        INVERSE
    } else {
        category(market)
    }
}

/// Bybit's category of its coin margined perpetuals.
pub(crate) const INVERSE: &str = "inverse";

/// The listing of one of Bybit's markets: whose failures a request for it reports.
pub(crate) fn listing(market: Market) -> Listing {
    Listing::new(DataSource::Bybit, market)
}

impl Bybit {
    /// A request about `market`, with Bybit's regional refusal told apart from a network failure.
    pub fn get(&self, market: Market, url: &str) -> Result<String, ProviderError> {
        self.http
            .fetch(listing(market), &Request::get(url).statuses(STATUSES))
    }
}

/// What Bybit's HTTP statuses mean beyond a rate limit, at every endpoint (none of them names a
/// market by status): some regions are refused with a 403, as is a client that asks too often.
pub(crate) const STATUSES: Statuses = &[(403, ErrorKind::Blocked)];

/// Whether a `retCode` says to slow down: 10006 (too many visits) and 10018 (the IP limit).
fn is_rate_limit(code: i64) -> bool {
    matches!(code, 10_006 | 10_018)
}

/// The `result` of an answer, or the provider's refusal. Failures arrive as HTTP 200 with a
/// `retCode` other than 0.
pub(crate) fn result_of(market: Market, body: &str) -> Result<Value, ProviderError> {
    let venue = listing(market);
    let mut value: Value =
        serde_json::from_str(body).map_err(|error| ProviderError::malformed(venue, error))?;
    let code = value
        .get("retCode")
        .and_then(Value::as_i64)
        .ok_or_else(|| ProviderError::malformed(venue, "expected a retCode"))?;
    if code != 0 {
        if is_rate_limit(code) {
            return Err(ProviderError::new(venue, ErrorKind::RateLimited));
        }
        return Err(ProviderError::refused_because(
            venue,
            value.get("retMsg").and_then(Value::as_str),
        ));
    }
    value
        .get_mut("result")
        .map(Value::take)
        .ok_or_else(|| ProviderError::malformed(venue, "expected a result"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::http;

    #[test]
    fn a_perpetual_quoted_in_usd_is_inverse_and_the_rest_keep_their_category() {
        assert_eq!(category_of(Market::Perpetual, "BTCUSD"), "inverse");
        assert_eq!(category_of(Market::Perpetual, "ethusd"), "inverse");
        assert_eq!(category_of(Market::Perpetual, "BTCUSDT"), "linear");
        assert_eq!(category_of(Market::Perpetual, "BTCPERP"), "linear");
        assert_eq!(category_of(Market::Spot, "BTCUSDT"), "spot");
        assert_eq!(category_of(Market::Spot, "BTCUSD"), "spot");
    }

    #[test]
    fn a_refusal_is_bybits_message_and_the_limits_are_rate_limits() {
        let unknown = r#"{"retCode":10001,"retMsg":"Not supported symbols","result":{}}"#;
        assert_eq!(
            result_of(Market::Spot, unknown),
            Err(ProviderError::refused(
                DataSource::Bybit,
                "Not supported symbols"
            ))
        );
        for code in [10_006, 10_018] {
            let limited =
                format!(r#"{{"retCode":{code},"retMsg":"Too many visits!","result":{{}}}}"#);
            let error = result_of(Market::Spot, &limited).unwrap_err();
            assert_eq!(
                error,
                ProviderError::new(DataSource::Bybit, ErrorKind::RateLimited),
                "{code}"
            );
        }
        let region =
            ProviderError::http_with(DataSource::Bybit, STATUSES, http::Error::Status(403));
        assert_eq!(region.kind, ErrorKind::Blocked);
        assert_eq!(
            result_of(Market::Perpetual, unknown).unwrap_err().venue,
            Listing::BYBIT_PERPETUAL,
            "a failure names the market that was asked"
        );
        assert!(result_of(Market::Spot, "not json").is_err());
        assert!(result_of(Market::Spot, r#"{"retCode":0}"#).is_err());
        assert!(result_of(Market::Spot, r#"{"result":{"list":[]}}"#).is_err());
    }
}
