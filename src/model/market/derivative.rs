//! Crypto perpetuals and dated futures, read from the symbol TradingView lists them under.
//!
//! TradingView names a perpetual swap `EXCHANGE:BASEQUOTE.P` (`BINANCE:BTCUSDT.P`), a dated
//! future with its expiry (`BINANCE:BTCUSDT25Z2026`: day, month code, year) and a continuous
//! future with a rank (`CME:BTC1!`). The search answers `swap` for the first and `futures` for the
//! others, but a saved market keeps only its symbol, so the kind is read from the symbol itself.

use crate::model::DataSource;

/// What a derivative market is.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Derivative {
    /// A swap with no expiry.
    Perpetual,
    /// A contract that expires, or the continuous series of the front ones.
    Future,
}

impl Derivative {
    /// The word a row shows for the market.
    pub fn label(self) -> &'static str {
        match self {
            Self::Perpetual => "Perpetual",
            Self::Future => "Future",
        }
    }
}

/// Venues that list crypto contracts (TradingView's exchange codes).
const CRYPTO_VENUES: [&str; 17] = [
    "BINANCE", "BYBIT", "OKX", "DERIBIT", "BITGET", "BINGX", "MEXC", "KUCOIN", "GATEIO", "BITMEX",
    "BITFINEX", "HTX", "PHEMEX", "BITUNIX", "COINBASE", "KRAKEN", "DELTA",
];

/// Roots of the crypto futures regulated exchanges list (CME's Bitcoin, Ether and their micros).
const REGULATED_ROOTS: [&str; 4] = ["BTC", "ETH", "MBT", "MET"];

/// Month codes of futures: F January ... Z December.
const MONTH_CODES: &str = "FGHJKMNQUVXZ";

/// The root of a futures symbol with its expiry or rank stripped (`BTCUSDT25Z2026` and `BTC1!`
/// both name a contract), or `None` for a symbol that is neither.
fn contract_root(ticker: &str) -> Option<&str> {
    if let Some(rest) = ticker.strip_suffix('!') {
        let root = rest.trim_end_matches(|c: char| c.is_ascii_digit());
        return (rest.len() > root.len() && root.len() >= 2).then_some(root);
    }
    let bytes = ticker.as_bytes();
    let len = bytes.len();
    if len < 7 || !ticker.is_ascii() || !bytes[len - 4..].iter().all(u8::is_ascii_digit) {
        return None;
    }
    if !MONTH_CODES.as_bytes().contains(&bytes[len - 5]) {
        return None;
    }
    let mut root = &ticker[..len - 5];
    // The day of the month some venues put before the month code.
    if root.len() > 3
        && root.as_bytes()[root.len() - 2..]
            .iter()
            .all(u8::is_ascii_digit)
        && !root.as_bytes()[root.len() - 3].is_ascii_digit()
    {
        root = &root[..root.len() - 2];
    }
    (root.len() >= 2).then_some(root)
}

/// What `source`'s market `full_symbol` (`EXCHANGE:SYMBOL`) is when it is a crypto perpetual or
/// future (every Binance Futures market is a perpetual, named without an exchange prefix); `None` for a spot market, a stock or a future of anything but crypto.
pub fn of(source: DataSource, full_symbol: &str) -> Option<Derivative> {
    if source == DataSource::BinanceUsdm {
        return Some(Derivative::Perpetual);
    }
    if source != DataSource::TradingView {
        return None;
    }
    let (exchange, ticker) = full_symbol.split_once(':')?;
    let exchange = exchange.trim().to_uppercase();
    let ticker = ticker.trim().to_uppercase();
    // Only crypto is named with `.P`.
    if ticker.len() > 2 && ticker.ends_with(".P") {
        return Some(Derivative::Perpetual);
    }
    let root = contract_root(&ticker)?;
    let crypto = CRYPTO_VENUES.contains(&exchange.as_str())
        || (exchange == "CME" && REGULATED_ROOTS.contains(&root));
    crypto.then_some(Derivative::Future)
}

/// The asset a contract trades (`BTC` for `BTCUSDT.P` quoted in `USDT`), when the symbol says.
pub fn base_asset(full_symbol: &str, currency: Option<&str>) -> Option<String> {
    let ticker = full_symbol.split_once(':')?.1.trim().to_uppercase();
    let root = if let Some(perp) = ticker.strip_suffix(".P") {
        perp
    } else {
        contract_root(&ticker)?
    };
    let root = currency
        .map(str::to_uppercase)
        .and_then(|quote| root.strip_suffix(quote.as_str()).filter(|b| !b.is_empty()))
        .unwrap_or(root);
    (!root.is_empty()).then(|| root.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const TV: DataSource = DataSource::TradingView;

    #[test]
    fn a_dot_p_symbol_is_a_perpetual_on_any_venue() {
        for symbol in [
            "BINANCE:BTCUSDT.P",
            "bybit:ethusd.p",
            "OKX:BTCUSDT.P",
            "BITGET:SOLUSDT.P",
        ] {
            assert_eq!(of(TV, symbol), Some(Derivative::Perpetual), "{symbol}");
        }
        assert_eq!(of(TV, "BINANCE:.P"), None);
    }

    #[test]
    fn a_dated_or_continuous_crypto_contract_is_a_future() {
        for symbol in [
            "BINANCE:BTCUSDT25Z2026",
            "OKX:BTCUSD27X2026",
            "BINANCE:BTCUSDT26H2027",
            "CME:BTC1!",
            "CME:MBT2!",
            "CME:BTCZ2026",
            "DERIBIT:BTCUSD1!",
        ] {
            assert_eq!(of(TV, symbol), Some(Derivative::Future), "{symbol}");
        }
    }

    #[test]
    fn spot_stocks_and_other_futures_are_not_crypto_derivatives() {
        for symbol in [
            "BINANCE:BTCUSDT",
            "NASDAQ:AAPL",
            "CME_MINI:ES1!",
            "CME:ES1!",
            "NYMEX:CLZ2026",
            "BINANCE:BTCUSDT_MPRICE",
            "BTCUSDT.P",
        ] {
            assert_eq!(of(TV, symbol), None, "{symbol}");
        }
        assert_eq!(of(DataSource::Binance, "BTCUSDT.P"), None);
        assert_eq!(
            of(DataSource::BinanceUsdm, "BTCUSDT"),
            Some(Derivative::Perpetual)
        );
    }

    #[test]
    fn the_asset_is_the_symbol_without_the_quote_and_expiry() {
        assert_eq!(
            base_asset("BINANCE:BTCUSDT.P", Some("USDT")).as_deref(),
            Some("BTC")
        );
        assert_eq!(
            base_asset("BYBIT:BTCUSD.P", Some("USD")).as_deref(),
            Some("BTC")
        );
        assert_eq!(
            base_asset("BINANCE:BTCUSDT25Z2026", Some("USDT")).as_deref(),
            Some("BTC")
        );
        assert_eq!(base_asset("CME:BTC1!", Some("USD")).as_deref(), Some("BTC"));
        assert_eq!(
            base_asset("BINANCE:BTCUSDT.P", None).as_deref(),
            Some("BTCUSDT")
        );
        assert_eq!(base_asset("NASDAQ:AAPL", Some("USD")), None);
    }
}
