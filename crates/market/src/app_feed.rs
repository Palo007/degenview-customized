//! The sources whose network code lives in the app, not in this crate (TradingView's socket
//! protocol, which needs custom headers and replies the sockets here do not carry). The crate only
//! declares it, so the exhaustive `Venues::venue` match stays one place; the app answers for it
//! before it asks a venue.

use super::venue::Venue;
use super::venue::candles::{Candles, NewestCandles};
use super::venue::info::{Caching, VenueInfo};
use super::venue::search::{Found, SymbolSearch};
use crate::error::{ErrorKind, ProviderError};
use degenview_market_core::{DataSource, Kline, Timeframe, VenueSymbol};

pub struct AppFeed {
    info: &'static VenueInfo,
}

static TRADINGVIEW: VenueInfo = VenueInfo {
    id: DataSource::TradingView,
    caching: Caching::Never,
    pace: None,
};

impl AppFeed {
    pub const fn tradingview() -> Self {
        Self { info: &TRADINGVIEW }
    }
}

impl NewestCandles for AppFeed {
    fn fetch_newest(
        &self,
        _symbol: &VenueSymbol,
        _timeframe: Timeframe,
        _count: usize,
    ) -> Result<Vec<Kline>, ProviderError> {
        Err(ProviderError::new(self.info.id, ErrorKind::NoData))
    }
}

impl SymbolSearch for AppFeed {
    fn search_tickers(&self, _query: &str) -> Result<Found, ProviderError> {
        Ok(Found::answered(Vec::new()))
    }
}

impl Venue for AppFeed {
    fn info(&self) -> &'static VenueInfo {
        self.info
    }

    fn candles(&self) -> Candles<'_> {
        Candles::Newest(self)
    }

    fn search(&self) -> &dyn SymbolSearch {
        self
    }
}
