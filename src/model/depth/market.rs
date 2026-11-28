//! Which markets have an order book to show.

use crate::model::exchange::{Exchange, Market, Venue};
use crate::model::market::derivative::{self, Derivative};
use crate::model::{DataSource, InstrumentId};

/// A market on an exchange whose book can be followed: the key of one feed.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct DepthMarket {
    pub venue: Venue,
    /// The exchange's own name for it: `BTCUSDT`.
    pub symbol: String,
}

/// The book of the market a chart shows, when its exchange is one that sends books: the spot
/// markets of Binance and Bybit, Binance's USDⓈ-M perpetuals, and TradingView's `.P` perpetuals
/// of those two exchanges. A dated future (`BINANCE:BTCUSDT25Z2026`, `CME:BTC1!`) has none.
pub fn market_of(source: DataSource, symbol: &str) -> Option<DepthMarket> {
    let (exchange, market, name) = match source {
        DataSource::Binance => (Exchange::Binance, Market::Spot, symbol),
        DataSource::Bybit => (Exchange::Bybit, Market::Spot, symbol),
        DataSource::BinanceUsdm => (Exchange::Binance, Market::Perpetual, symbol),
        DataSource::TradingView => {
            let (exchange, name) = tradingview_perpetual(symbol)?;
            (exchange, Market::Perpetual, name)
        }
        _ => return None,
    };
    let source = match (exchange, market) {
        (Exchange::Binance, Market::Spot) => DataSource::Binance,
        (Exchange::Binance, Market::Perpetual) => DataSource::BinanceUsdm,
        (Exchange::Bybit, _) => DataSource::Bybit,
    };
    Some(DepthMarket {
        venue: Venue { exchange, market },
        symbol: InstrumentId::new(source, name).api_symbol(),
    })
}

/// `BINANCE:BTCUSDT.P` or `BYBIT:BTCUSDT.P`: the exchange and its own name for the contract.
/// Binance lists USDT and USDC perpetuals; Bybit's linear book is the USDT ones. A contract
/// settled in coin (`BTCUSD.P`) is not either.
fn tradingview_perpetual(full_symbol: &str) -> Option<(Exchange, &str)> {
    if derivative::of(DataSource::TradingView, full_symbol) != Some(Derivative::Perpetual) {
        return None;
    }
    let (prefix, ticker) = full_symbol.split_once(':')?;
    let name = ticker
        .trim()
        .strip_suffix(".P")
        .or_else(|| ticker.trim().strip_suffix(".p"))?;
    let exchange = match prefix.trim().to_uppercase().as_str() {
        "BINANCE" => Exchange::Binance,
        "BYBIT" => Exchange::Bybit,
        _ => return None,
    };
    let quotes: &[&str] = match exchange {
        Exchange::Binance => &["USDT", "USDC"],
        Exchange::Bybit => &["USDT"],
    };
    let upper = name.to_uppercase();
    let base = quotes.iter().find_map(|quote| upper.strip_suffix(quote))?;
    let plain = !base.is_empty() && upper.chars().all(|c| c.is_ascii_alphanumeric());
    plain.then_some((exchange, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn market(source: DataSource, symbol: &str) -> Option<(Exchange, Market, String)> {
        market_of(source, symbol).map(|m| (m.venue.exchange, m.venue.market, m.symbol))
    }

    #[test]
    fn spot_charts_of_binance_and_bybit_have_a_spot_book() {
        assert_eq!(
            market(DataSource::Binance, "btcusdt"),
            Some((Exchange::Binance, Market::Spot, "BTCUSDT".to_owned()))
        );
        assert_eq!(
            market(DataSource::Bybit, "ETHUSDT"),
            Some((Exchange::Bybit, Market::Spot, "ETHUSDT".to_owned()))
        );
        assert_eq!(market(DataSource::Coinbase, "BTC-USD"), None);
    }

    #[test]
    fn a_binance_futures_chart_has_the_usdm_perpetual_book() {
        assert_eq!(
            market(DataSource::BinanceUsdm, "1000PEPEUSDT"),
            Some((
                Exchange::Binance,
                Market::Perpetual,
                "1000PEPEUSDT".to_owned()
            ))
        );
    }

    #[test]
    fn a_tradingview_perpetual_of_binance_or_bybit_has_its_exchanges_perpetual_book() {
        let tv = DataSource::TradingView;
        assert_eq!(
            market(tv, "BINANCE:BTCUSDT.P"),
            Some((Exchange::Binance, Market::Perpetual, "BTCUSDT".to_owned()))
        );
        assert_eq!(
            market(tv, "BINANCE:ETHUSDC.P"),
            Some((Exchange::Binance, Market::Perpetual, "ETHUSDC".to_owned()))
        );
        assert_eq!(
            market(tv, "bybit:solusdt.p"),
            Some((Exchange::Bybit, Market::Perpetual, "SOLUSDT".to_owned()))
        );
    }

    #[test]
    fn dated_futures_coin_margined_swaps_other_exchanges_and_spot_have_no_book() {
        let tv = DataSource::TradingView;
        for symbol in [
            "BINANCE:BTCUSDT25Z2026",
            "CME:BTC1!",
            "BINANCE:BTCUSD.P",
            "BYBIT:ETHUSDC.P",
            "OKX:BTCUSDT.P",
            "BINANCE:BTCUSDT",
            "BINANCE:USDT.P",
            "BINANCE:BTC USDT.P",
        ] {
            assert_eq!(market(tv, symbol), None, "{symbol}");
        }
    }
}
