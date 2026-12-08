//! Venue prefixes: `BINANCE:BTCUSDT`, `nasdaq: aapl`. One reading for the watchlist import and
//! the symbol picker, so a line that imports also finds its market when typed.
//!
//! A prefix is a provider's watchlist slug ([`DataSource::watchlist_slug`]) or a US stock
//! exchange. An exchange names a listing, not a provider: the caller says who the user's US stocks
//! come from (`us_stocks`: Alpaca once its keys are saved, else Yahoo Finance, which needs none).
//! Anything else (KUCOIN, BITSTAMP, HKEX) names a venue no provider
//! here lists; the parse keeps the prefix so callers can say so.

use crate::DataSource;

/// The US stock exchanges, whose listings Alpaca and Yahoo Finance both serve.
pub const US_EXCHANGES: [&str; 7] = [
    "NASDAQ",
    "NYSE",
    "AMEX",
    "ARCA",
    "NYSEARCA",
    "BATS",
    "NYSEAMERICAN",
];

/// What `PREFIX:SYMBOL` says.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VenueQuery {
    /// The text before the first colon, trimmed and upper-cased.
    pub prefix: String,
    /// The provider that serves the prefix; `None` for a venue none does.
    pub source: Option<DataSource>,
    /// What follows the colon, trimmed. May be empty while the user is still typing.
    pub symbol: String,
}

fn is_us_exchange(prefix: &str) -> bool {
    US_EXCHANGES
        .iter()
        .any(|exchange| exchange.eq_ignore_ascii_case(prefix.trim()))
}

/// The provider a venue prefix names, in any case and with stray spaces: a watchlist slug, or
/// `us_stocks` for a US stock exchange.
pub fn source_for_prefix(prefix: &str, us_stocks: DataSource) -> Option<DataSource> {
    if is_us_exchange(prefix) {
        return Some(us_stocks);
    }
    DataSource::from_watchlist_slug(prefix.trim())
}

/// A US exchange's ticker as `source` writes it: Yahoo Finance puts a share class after a hyphen
/// (`BRK-B`) where the exchanges and Alpaca write a dot.
pub fn us_ticker(source: DataSource, ticker: &str) -> String {
    if source == DataSource::Yahoo {
        ticker.replace('.', "-")
    } else {
        ticker.to_owned()
    }
}

/// The inverse of [`us_ticker`]: a stock source's ticker as the exchanges and SEC EDGAR write it,
/// a share class after a dot (`BRK.B`).
pub fn exchange_ticker(source: DataSource, ticker: &str) -> String {
    if source == DataSource::Yahoo {
        ticker.replace('-', ".")
    } else {
        ticker.to_owned()
    }
}

/// Splits `text` at its first colon into a venue and a symbol. `None` when there is no colon.
pub fn parse(text: &str, us_stocks: DataSource) -> Option<VenueQuery> {
    let (prefix, symbol) = text.split_once(':')?;
    let symbol = symbol.trim();
    Some(VenueQuery {
        source: source_for_prefix(prefix, us_stocks),
        prefix: prefix.trim().to_uppercase(),
        symbol: if is_us_exchange(prefix) {
            us_ticker(us_stocks, symbol)
        } else {
            symbol.to_owned()
        },
    })
}

/// The market a symbol names, wherever symbols are written as text (a Pine script's
/// `request.security`, a script alert's key): `PREFIX:REST` is `REST` on the provider the prefix
/// names ([`source_for_prefix`]), and any bare text is a Binance symbol as written, the chart's
/// default source. `None` for a prefix no provider serves: it is never guessed.
pub fn resolve(text: &str, us_stocks: DataSource) -> Option<(DataSource, String)> {
    if let Some(query) = parse(text, us_stocks) {
        return Some((query.source?, query.symbol));
    }
    Some((DataSource::Binance, text.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With Alpaca's keys saved; the keyless reading has its own tests.
    fn parse(text: &str) -> Option<VenueQuery> {
        super::parse(text, DataSource::Alpaca)
    }

    fn resolve(text: &str) -> Option<(DataSource, String)> {
        super::resolve(text, DataSource::Alpaca)
    }

    #[test]
    fn a_share_class_is_spelled_per_source_and_back() {
        assert_eq!(us_ticker(DataSource::Yahoo, "BRK.B"), "BRK-B");
        assert_eq!(exchange_ticker(DataSource::Yahoo, "BRK-B"), "BRK.B");
        assert_eq!(exchange_ticker(DataSource::Alpaca, "BRK.B"), "BRK.B");
        assert_eq!(exchange_ticker(DataSource::Yahoo, "AAPL"), "AAPL");
    }

    fn source(text: &str) -> Option<DataSource> {
        parse(text).and_then(|query| query.source)
    }

    #[test]
    fn every_provider_slug_names_its_provider() {
        for (slug, expected) in [
            ("BINANCE", DataSource::Binance),
            ("BINANCEUSDM", DataSource::BinanceUsdm),
            ("COINBASE", DataSource::Coinbase),
            ("OKX", DataSource::Okx),
            ("KRAKEN", DataSource::Kraken),
            ("BYBIT", DataSource::Bybit),
            ("BITGET", DataSource::Bitget),
            ("GATEIO", DataSource::Gate),
            ("MEXC", DataSource::Mexc),
            ("COINGECKO", DataSource::CoinGecko),
            ("DEXSCREENER", DataSource::DexScreener),
            ("ALPACA", DataSource::Alpaca),
            ("OANDA", DataSource::Oanda),
            ("TIINGO", DataSource::Tiingo),
            ("POLYMARKET", DataSource::Polymarket),
            ("KALSHI", DataSource::Kalshi),
            ("CMC", DataSource::CoinMarketCap),
        ] {
            assert_eq!(source(&format!("{slug}:X")), Some(expected), "{slug}");
        }
    }

    #[test]
    fn tradingview_and_yahoo_prefixes_keep_the_rest_of_the_symbol() {
        let query = parse("TRADINGVIEW:NASDAQ:AAPL").unwrap();
        assert_eq!(query.source, Some(DataSource::TradingView));
        assert_eq!(query.symbol, "NASDAQ:AAPL");
        let query = parse("yahoo:^GSPC").unwrap();
        assert_eq!(query.source, Some(DataSource::Yahoo));
        assert_eq!(query.symbol, "^GSPC");
        assert_eq!(parse("YAHOO:EURUSD=X").unwrap().symbol, "EURUSD=X");
    }

    #[test]
    fn every_us_exchange_is_served_by_alpaca() {
        for exchange in US_EXCHANGES {
            assert_eq!(
                source(&format!("{exchange}:AAPL")),
                Some(DataSource::Alpaca),
                "{exchange}"
            );
        }
    }

    #[test]
    fn without_alpaca_keys_a_us_exchange_is_served_by_yahoo() {
        for exchange in US_EXCHANGES {
            assert_eq!(
                super::resolve(&format!("{exchange}:AAPL"), DataSource::Yahoo),
                Some((DataSource::Yahoo, "AAPL".to_owned())),
                "{exchange}"
            );
        }
        // Yahoo writes a share class after a hyphen, only for what an exchange named.
        assert_eq!(
            super::resolve("NYSE:BRK.B", DataSource::Yahoo),
            Some((DataSource::Yahoo, "BRK-B".to_owned()))
        );
        assert_eq!(resolve("NYSE:BRK.B").unwrap().1, "BRK.B");
        // A prefix that names its provider is that provider's, whoever serves the exchanges.
        assert_eq!(
            super::resolve("ALPACA:AAPL", DataSource::Yahoo),
            Some((DataSource::Alpaca, "AAPL".to_owned()))
        );
    }

    #[test]
    fn a_prefix_is_read_in_any_case_and_with_spaces() {
        let query = parse("  Binance : btcusdt ").unwrap();
        assert_eq!(query.source, Some(DataSource::Binance));
        assert_eq!(query.prefix, "BINANCE");
        assert_eq!(query.symbol, "btcusdt", "the symbol keeps its case");
        assert_eq!(source("nYsE:ibm"), Some(DataSource::Alpaca));
    }

    #[test]
    fn a_venue_no_provider_serves_keeps_its_prefix() {
        for prefix in ["KUCOIN", "BITSTAMP", "HKEX", "SSE", "CME", "FX"] {
            let query = parse(&format!("{}:BTCUSDT", prefix.to_lowercase())).unwrap();
            assert_eq!(query.source, None, "{prefix}");
            assert_eq!(query.prefix, prefix);
            assert_eq!(query.symbol, "BTCUSDT");
        }
    }

    #[test]
    fn text_without_a_colon_is_no_venue_query() {
        assert_eq!(parse("BTCUSDT"), None);
        assert_eq!(parse(""), None);
    }

    #[test]
    fn only_the_first_colon_splits() {
        let query = parse("POLYMARKET:Fed: cut").unwrap();
        assert_eq!(query.source, Some(DataSource::Polymarket));
        assert_eq!(query.symbol, "Fed: cut");
    }

    #[test]
    fn a_prefix_with_nothing_after_it_has_an_empty_symbol() {
        let query = parse("binance:").unwrap();
        assert_eq!(query.source, Some(DataSource::Binance));
        assert_eq!(query.symbol, "");
        assert_eq!(parse(":BTC").unwrap().source, None);
    }
}
