//! What views read fundamentals through: one handle shared by every window. Asking is cheap, so a
//! view asks each frame it shows something; nothing is fetched for what no view shows. A change
//! repaints the windows that asked since the last one.

use degenview_fundamentals::{Fundamentals, Part, Priority, Snapshot, Symbol};
use degenview_market_core::lock::lock;
use degenview_market_core::market::venue::US_EXCHANGES;
use degenview_market_core::{DataSource, InstrumentId};
use eframe::egui;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

type Viewers = Arc<Mutex<HashSet<egui::ViewportId>>>;

/// A cheap handle: clones share one service.
#[derive(Clone)]
pub struct FundamentalsHost {
    service: Fundamentals,
    viewers: Viewers,
}

impl FundamentalsHost {
    /// Starts the app's service with the saved SEC contact, or nothing when there is no folder to
    /// cache in.
    pub fn start(ctx: &egui::Context, sec_contact: &str) -> Option<Self> {
        crate::service::fundamentals::set_contact(sec_contact);
        let directory = crate::service::cache::disk::global()
            .directory(crate::service::cache::disk::Kind::Fundamentals)?;
        let viewers = Viewers::default();
        let (waiting, ctx) = (viewers.clone(), ctx.clone());
        let on_change = Arc::new(move || {
            for viewport in lock(&waiting).drain() {
                ctx.request_repaint_of(viewport);
            }
        });
        Some(Self {
            service: crate::service::fundamentals::start(directory, on_change),
            viewers,
        })
    }

    /// A host over a service built on fakes.
    #[cfg(test)]
    pub(crate) fn over(service: Fundamentals) -> Self {
        Self {
            service,
            viewers: Viewers::default(),
        }
    }

    /// What is known about `instrument`, asking for `parts` to be refreshed if stale. `None` for
    /// a market that is not a security.
    pub fn view(
        &self,
        ctx: &egui::Context,
        instrument: &InstrumentId,
        parts: &[Part],
        priority: Priority,
    ) -> Option<Snapshot> {
        let symbol = security(instrument)?;
        for &part in parts {
            self.service.request(&symbol, part, priority);
        }
        self.known(ctx, instrument)
    }

    /// What is known about `instrument`, asking for nothing: for a view that only reports on
    /// what others asked for.
    pub fn known(&self, ctx: &egui::Context, instrument: &InstrumentId) -> Option<Snapshot> {
        let symbol = security(instrument)?;
        lock(&self.viewers).insert(ctx.viewport_id());
        Some(self.service.snapshot(&symbol))
    }
}

/// The security behind a market, if it is one: a US stock on Alpaca, on TradingView
/// (`NASDAQ:NVDA` on a US exchange) or on Yahoo (a plain ticker such as `NVDA`). All three name
/// the same SEC security, so they share one set of fundamentals.
pub fn security(instrument: &InstrumentId) -> Option<Symbol> {
    let symbol = instrument.symbol.trim();
    let ticker = match instrument.source {
        DataSource::Alpaca => symbol,
        DataSource::TradingView => {
            let (exchange, ticker) = symbol.split_once(':')?;
            let exchange = exchange.trim();
            US_EXCHANGES
                .iter()
                .any(|us| us.eq_ignore_ascii_case(exchange))
                .then_some(ticker.trim())?
        }
        // An exchange suffix (`VOD.L`), an index (`^GSPC`), a currency or future (`=`) or a
        // crypto pair (`-`) is not a US stock.
        DataSource::Yahoo => (!symbol.contains(['.', '^', '=', '-'])).then_some(symbol)?,
        _ => return None,
    };
    Symbol::new(ticker)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_us_stock_has_a_security_behind_it() {
        let stock = InstrumentId::new(DataSource::Alpaca, "brk.b");
        assert_eq!(security(&stock).expect("security").as_str(), "BRK.B");
        let crypto = InstrumentId::new(DataSource::Binance, "BTCUSDT");
        assert_eq!(security(&crypto), None);
    }

    #[test]
    fn a_us_stock_on_tradingview_or_yahoo_is_the_same_security() {
        for (source, symbol) in [
            (DataSource::TradingView, "NASDAQ:NVDA"),
            (DataSource::TradingView, "nyse: nvda"),
            (DataSource::Yahoo, "NVDA"),
        ] {
            let found = security(&InstrumentId::new(source, symbol));
            assert_eq!(
                found.map(|s| s.as_str().to_owned()).as_deref(),
                Some("NVDA"),
                "{symbol}"
            );
        }
        for (source, symbol) in [
            (DataSource::TradingView, "BINANCE:BTCUSDT"),
            (DataSource::TradingView, "NVDA"),
            (DataSource::Yahoo, "VOD.L"),
            (DataSource::Yahoo, "BTC-USD"),
            (DataSource::Yahoo, "^GSPC"),
        ] {
            assert_eq!(
                security(&InstrumentId::new(source, symbol)),
                None,
                "{symbol}"
            );
        }
    }
}
