//! What views read fundamentals through: one handle shared by every window. Asking is cheap, so a
//! view asks each frame it shows something; nothing is fetched for what no view shows. A change
//! repaints the windows that asked since the last one.

use degenview_fundamentals::{Fundamentals, Part, Priority, Snapshot, Symbol};
use degenview_market_core::lock::lock;
use degenview_market_core::market::venue::{US_EXCHANGES, exchange_ticker};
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
    /// a market that is not a security. Remembers `ctx`'s window, which repaints on a change.
    pub fn view(
        &self,
        ctx: &egui::Context,
        instrument: &InstrumentId,
        parts: &[Part],
        priority: Priority,
    ) -> Option<Snapshot> {
        let snapshot = self.ask(instrument, parts, priority)?;
        lock(&self.viewers).insert(ctx.viewport_id());
        Some(snapshot)
    }

    /// What is known about `instrument`, asking for nothing: for a view that only reports on
    /// what others asked for.
    pub fn known(&self, ctx: &egui::Context, instrument: &InstrumentId) -> Option<Snapshot> {
        let snapshot = self.peek(instrument)?;
        lock(&self.viewers).insert(ctx.viewport_id());
        Some(snapshot)
    }

    /// As [`view`](Self::view) for a caller with no window to repaint (the MCP tools): it polls
    /// [`peek`](Self::peek) for the answer instead.
    pub fn ask(
        &self,
        instrument: &InstrumentId,
        parts: &[Part],
        priority: Priority,
    ) -> Option<Snapshot> {
        let symbol = security(instrument)?;
        for &part in parts {
            self.service.request(&symbol, part, priority);
        }
        Some(self.service.snapshot(&symbol))
    }

    /// What is known about `instrument`, asking for nothing and remembering no window.
    pub fn peek(&self, instrument: &InstrumentId) -> Option<Snapshot> {
        Some(self.service.snapshot(&security(instrument)?))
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
        // An exchange suffix (`VOD.L`, a European ETF), an index (`^GSPC`), a currency or future
        // (`=`) or a crypto pair (`BTC-USD`) is not a US stock; a share class (`BRK-B`) is.
        DataSource::Yahoo => DataSource::Yahoo.is_us_stock(symbol).then_some(symbol)?,
        _ => return None,
    };
    // Named as the exchanges and SEC EDGAR name it, so Yahoo's `BRK-B` and Alpaca's `BRK.B` are
    // one security with one cache entry.
    Symbol::new(&exchange_ticker(instrument.source, ticker))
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
        // A fund on a European exchange has no SEC or Alpaca data behind it.
        let european = InstrumentId::new(DataSource::Yahoo, "DCAM.PA");
        assert_eq!(security(&european), None);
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
        let class = |source, symbol| security(&InstrumentId::new(source, symbol));
        assert_eq!(
            class(DataSource::Yahoo, "BRK-B"),
            class(DataSource::Alpaca, "BRK.B")
        );
        assert_eq!(
            class(DataSource::Yahoo, "BRK-B")
                .expect("security")
                .as_str(),
            "BRK.B"
        );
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

    /// A caller without a window (an MCP tool) asks and reads without leaving a viewport to
    /// repaint; a view does leave one.
    #[test]
    fn asking_without_a_window_remembers_no_viewport() {
        use degenview_fundamentals::testing::{
            FakeAlpaca, FakeContact, FakeTransport, ManualClock, TempDir,
        };
        use degenview_fundamentals::{Config, Priority};
        let cache = TempDir::new();
        let transport = Arc::new(FakeTransport::new());
        let host = FundamentalsHost::over(Fundamentals::new(Config {
            cache_dir: cache.path().to_path_buf(),
            transport: transport.clone(),
            alpaca: Arc::new(FakeAlpaca::new(false)),
            sec: Arc::new(FakeContact::new(false)),
            product: "DegenView/test".into(),
            clock: Arc::new(ManualClock::at(1_800_000_000_000)),
            on_change: Arc::new(|| {}),
        }));
        let stock = InstrumentId::new(DataSource::Alpaca, "AAPL");
        let crypto = InstrumentId::new(DataSource::Binance, "BTCUSDT");

        assert!(
            host.ask(&stock, &[Part::Actions], Priority::Visible)
                .is_some()
        );
        assert!(host.peek(&stock).is_some());
        assert!(lock(&host.viewers).is_empty());
        assert!(
            host.ask(&crypto, &[Part::Actions], Priority::Visible)
                .is_none()
        );
        assert!(host.peek(&crypto).is_none());

        let ctx = egui::Context::default();
        assert!(host.known(&ctx, &stock).is_some());
        assert_eq!(lock(&host.viewers).len(), 1);
        lock(&host.viewers).clear();
        assert!(
            host.view(&ctx, &stock, &[Part::Actions], Priority::Visible)
                .is_some()
        );
        assert_eq!(lock(&host.viewers).len(), 1);
        // A market that is not a security leaves no viewport either.
        lock(&host.viewers).clear();
        assert!(host.known(&ctx, &crypto).is_none());
        assert!(lock(&host.viewers).is_empty());
    }
}
