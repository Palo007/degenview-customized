//! Yahoo Finance for US stocks and ETFs, Toronto listings, supported European ETFs, any other
//! ticker it charts and the options on US stocks: candles, search, prices and option chains,
//! with no key.
//!
//! Its concerns are beside this file: `auth` (the cookie and crumb Yahoo asks of some requests,
//! and the one place every request is sent through), `wire` (the answers' shapes), `klines`
//! (candles), `search` (symbol search), `quotes` (watchlist prices) and `options` (option
//! chains). The request flow and wire formats are adapted from yfinance-rs (MIT), see `NOTICE.md`.

mod auth;
mod klines;
mod options;
mod quotes;
mod search;
#[cfg(test)]
mod tests;
mod wire;

use super::ports::clock::Clock;
use super::ports::context::MarketContext;
use super::ports::http::Http;
use super::venue::Venue;
use super::venue::candles::Candles;
use super::venue::info::{Caching, VenueInfo};
use super::venue::options::OptionChains;
use super::venue::quotes::QuoteSource;
use super::venue::search::SymbolSearch;
use degenview_market_core::DataSource;
use std::sync::{Arc, Mutex};

/// The trading hours a chart answer reports, as the app's session windows are written: `zone` is
/// an IANA name, the others are `HHMM-HHMM:23456` in the exchange's local time. The app turns
/// them into its own session type.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SessionWindows {
    pub zone: String,
    pub regular: String,
    pub pre: Option<String>,
    pub post: Option<String>,
}

impl SessionWindows {
    /// Whether the answer reports any hours outside the regular session.
    pub fn has_extended_hours(&self) -> bool {
        self.pre.is_some() || self.post.is_some()
    }
}

pub struct Yahoo {
    http: Arc<dyn Http>,
    clock: Arc<dyn Clock>,
    /// The cookie and crumb of the last handshake, `None` before the first one or after Yahoo
    /// refused them.
    session: Mutex<Option<Arc<auth::Session>>>,
    /// Held while a handshake is made, so requests refused together share one new session.
    refresh: Mutex<()>,
    /// Until when a handshake that failed is not tried again, in the clock's milliseconds: a
    /// refused host is not asked twice for every request that wants a session.
    handshake_barred_until: std::sync::atomic::AtomicI64,
}

impl Yahoo {
    pub fn new(context: &MarketContext) -> Self {
        Self {
            http: context.http.clone(),
            clock: context.clock.clone(),
            session: Mutex::default(),
            refresh: Mutex::default(),
            handshake_barred_until: std::sync::atomic::AtomicI64::new(i64::MIN),
        }
    }
}

static INFO: VenueInfo = VenueInfo {
    id: DataSource::Yahoo,
    caching: Caching::Never,
    pace: None,
};

impl Venue for Yahoo {
    fn info(&self) -> &'static VenueInfo {
        &INFO
    }

    fn candles(&self) -> Candles<'_> {
        Candles::Ranged(self)
    }

    fn search(&self) -> &dyn SymbolSearch {
        self
    }

    fn option_chains(&self) -> Option<&dyn OptionChains> {
        Some(self)
    }

    fn quotes(&self) -> Option<&dyn QuoteSource> {
        Some(self)
    }
}
