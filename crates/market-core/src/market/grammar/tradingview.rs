//! TradingView's ids are `EXCHANGE:TICKER` pairs (`NASDAQ:AAPL`), kept as they were typed.

use super::SymbolGrammar;

pub struct Grammar;

impl SymbolGrammar for Grammar {
    fn id(&self, symbol: &str) -> String {
        symbol.to_owned()
    }

    fn display(&self, symbol: &str) -> String {
        symbol.to_owned()
    }
}
