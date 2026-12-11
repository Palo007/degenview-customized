//! The venues behind DegenView's markets: what each one lists, how it cuts candles, quotes, depth,
//! liquidations and live sockets, and the ports through which it reaches the world.
//!
//! A venue is built with the ports it uses (`ports`: the network, the clock, the credentials, the
//! lookup cache and the archive) and calls nothing global, so it runs offline on recorded answers; the app supplies
//! the real ports and runs the sockets a venue describes (`venue::socket`). The pure types a venue is
//! built from, with no I/O, are in `degenview-market-core`. Neither crate draws or writes words for a
//! person. docs/agent-guides/market-data.md.

mod alpaca;
mod app_feed;
mod binance;
mod biquote;
mod bitget;
mod bitstamp;
mod bitvavo;
mod bybit;
pub mod candles;
pub mod catalog;
pub mod cmc;
mod coinbase;
mod coingecko;
mod crypto_cap;
mod dexscreener;
pub mod error;
mod formula;
mod gateio;
mod geckoterminal;
mod hyperliquid;
mod kalshi;
mod kline_endpoint;
mod kraken;
mod kucoin;
mod mexc;
mod oanda;
mod okx;
mod paging;
mod polymarket;
pub mod ports;
pub mod retry;
pub mod tiingo;
pub mod url;
pub mod venue;
pub mod venues;
pub mod yahoo;

/// The Binance perpetual id of a Binance Futures (`BinanceUsdm`) symbol: `BTCUSDT` is
/// `BTCUSDT.P`. Saved watchlists, layouts and alerts keep `BinanceUsdm`; every fetch, stream, quote,
/// book and flow for it goes through Binance's perpetual code with this id.
pub fn binance_usdm_alias(symbol: &str) -> String {
    if symbol.to_uppercase().ends_with(".P") {
        symbol.to_owned()
    } else {
        format!("{symbol}.P")
    }
}

#[cfg(test)]
mod usdm_alias_tests {
    use super::binance_usdm_alias;

    #[test]
    fn a_binance_futures_symbol_maps_to_the_binance_perpetual() {
        assert_eq!(binance_usdm_alias("BTCUSDT"), "BTCUSDT.P");
        assert_eq!(binance_usdm_alias("BTCUSDT.P"), "BTCUSDT.P");
    }
}
