//! What a depth feed needs of an exchange. One implementation per exchange (`binance.rs`,
//! `bybit.rs`); the feed holds a `dyn DepthVenue` and never knows which exchange it runs on.

use super::{DepthError, binance, bybit};
use crate::model::depth::{BookSync, Event, Price, Snapshot};
use crate::model::exchange::{Exchange, Venue};
use crate::service::net::ws::Session;

pub trait DepthVenue: Send + Sync {
    /// The socket for the market `symbol` (the exchange's own name for it): the order book and
    /// the trades, with whatever must be sent once connected.
    fn session(&self, symbol: &str) -> Session;

    /// A second socket for the trades, when the exchange keeps them apart from the book (Binance's
    /// futures sockets are split by kind of stream); its messages go through [`Self::parse`] too.
    fn trade_session(&self, _symbol: &str) -> Option<Session> {
        None
    }

    /// The smallest step the market's price moves in.
    fn tick_size(&self, symbol: &str) -> Result<Price, DepthError>;

    /// The rules that judge this exchange's book updates. Which book protocol an exchange speaks
    /// is stated here and nowhere else.
    fn book_sync(&self) -> Box<dyn BookSync>;

    /// The whole book, fetched over REST. Called only while the venue's [`BookSync`] says it
    /// `needs_snapshot`; a venue whose socket sends its own snapshots answers
    /// [`DepthError::Unsupported`] and is never asked.
    fn snapshot(&self, symbol: &str) -> Result<Snapshot, DepthError>;

    /// What one message of the socket says; nothing for a message that is not news (an
    /// acknowledgement, a heartbeat, another topic).
    fn parse(&self, text: &str) -> Vec<Event>;
}

/// The venue that follows `venue`'s book: an exchange's spot or perpetual market.
pub fn for_venue(venue: Venue) -> Box<dyn DepthVenue> {
    let Venue { exchange, market } = venue;
    match exchange {
        Exchange::Binance => Box::new(binance::Binance { market }),
        Exchange::Bybit => Box::new(bybit::Bybit { market }),
    }
}
