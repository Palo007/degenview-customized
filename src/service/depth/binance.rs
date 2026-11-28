//! Binance spot: one combined socket with the 100 ms depth diffs and the aggregated trades, a REST
//! snapshot of 5,000 levels a side to start the book from, and the tick size from the exchange
//! info.
//!
//! USDⓈ-M perpetuals are the same shapes on other hosts: the futures sockets are split by kind
//! of stream, so the depth diffs are on `/public` and the aggregated trades on `/market`, two
//! sockets (the second is [`DepthVenue::trade_session`]); the snapshot is `/fapi/v1/depth` of 1,000
//! levels a side; the exchange info lists every symbol; and a diff names the one before it (`pu`).

use super::DepthError;
use super::levels;
use super::venue::DepthVenue;
use crate::model::depth::{
    BookEvent, BookSync, Delta, DiffStream, Event, FuturesDiffStream, Levels, Price, Snapshot,
    Trade,
};
use crate::model::exchange::Market;
use crate::model::taker_flow::Taker;
use crate::service::net::http::{self, Retry};
use crate::service::net::ws::{Keepalive, Session};
use serde_json::Value;
use std::time::Duration;

const HOST: &str = "stream.binance.com";
const REST: &str = "https://api.binance.com/api/v3";
const SNAPSHOT_LEVELS: u32 = 5_000;
const FUTURES_HOST: &str = "fstream.binance.com";
const FUTURES_REST: &str = "https://fapi.binance.com/fapi/v1";
/// The most `/fapi/v1/depth` answers with at its weight of 20.
const FUTURES_SNAPSHOT_LEVELS: u32 = 1_000;

pub(super) struct Binance {
    pub market: Market,
}

impl Binance {
    fn futures(&self) -> bool {
        self.market == Market::Perpetual
    }

    fn rest(&self) -> &'static str {
        if self.futures() { FUTURES_REST } else { REST }
    }

    /// A combined-stream socket of `streams` on the futures host under `path` (`public` or `market`).
    fn futures_session(path: &str, streams: &str) -> Session {
        Self::socket(FUTURES_HOST, &format!("/{path}/stream?streams={streams}"))
    }

    fn socket(host: &str, path_and_query: &str) -> Session {
        Session {
            url: format!("wss://{host}{path_and_query}"),
            host: host.to_owned(),
            port: 443,
            subscribe: Vec::new(),
            // A thin market can be quiet for a long while: the ping says the socket is alive.
            max_data_silence: Duration::from_secs(600),
            keepalive: Keepalive::Frame,
            headers: Vec::new(),
            reply: None,
        }
    }
}

impl DepthVenue for Binance {
    fn session(&self, symbol: &str) -> Session {
        let symbol = symbol.to_lowercase();
        if self.futures() {
            return Self::futures_session("public", &format!("{symbol}@depth@100ms"));
        }
        Self::socket(
            HOST,
            &format!("/stream?streams={symbol}@depth@100ms/{symbol}@aggTrade"),
        )
    }

    fn trade_session(&self, symbol: &str) -> Option<Session> {
        self.futures().then(|| {
            Self::futures_session("market", &format!("{}@aggTrade", symbol.to_lowercase()))
        })
    }

    fn tick_size(&self, symbol: &str) -> Result<Price, DepthError> {
        if self.futures() {
            // The futures exchange info has no per-symbol form: it lists every contract.
            let body = get(&format!("{FUTURES_REST}/exchangeInfo"), symbol)?;
            return parse_futures_tick_size(&body, symbol);
        }
        let body = get(&format!("{REST}/exchangeInfo?symbol={symbol}"), symbol)?;
        parse_tick_size(&body)
    }

    fn book_sync(&self) -> Box<dyn BookSync> {
        if self.futures() {
            Box::new(FuturesDiffStream::default())
        } else {
            Box::new(DiffStream::default())
        }
    }

    fn snapshot(&self, symbol: &str) -> Result<Snapshot, DepthError> {
        let limit = if self.futures() {
            FUTURES_SNAPSHOT_LEVELS
        } else {
            SNAPSHOT_LEVELS
        };
        let url = format!("{}/depth?symbol={symbol}&limit={limit}", self.rest());
        get(&url, symbol).and_then(|body| parse_snapshot(&body))
    }

    fn parse(&self, text: &str) -> Vec<Event> {
        parse_message(text).into_iter().collect()
    }
}

/// Binance answers an unknown symbol with HTTP 400.
fn get(url: &str, symbol: &str) -> Result<String, DepthError> {
    http::get_text(url, &[], Retry::Transient).map_err(|error| match error {
        http::Error::Status(400) => DepthError::UnknownSymbol(symbol.to_owned()),
        other => DepthError::Http(other),
    })
}

/// `{"symbols":[{"filters":[{"filterType":"PRICE_FILTER","tickSize":"0.01000000"},…]}]}`.
fn parse_tick_size(body: &str) -> Result<Price, DepthError> {
    let value: Value =
        serde_json::from_str(body).map_err(|_| DepthError::Parse("exchange info"))?;
    price_filter(value.pointer("/symbols/0/filters"))
}

/// The futures exchange info, `{"symbols":[{"symbol":"BTCUSDT","filters":[…]},…]}`, in which
/// `symbol` is looked for; one that is not there is not listed.
fn parse_futures_tick_size(body: &str, symbol: &str) -> Result<Price, DepthError> {
    let value: Value =
        serde_json::from_str(body).map_err(|_| DepthError::Parse("exchange info"))?;
    let listed = value
        .get("symbols")
        .and_then(Value::as_array)
        .ok_or(DepthError::Parse("exchange info"))?
        .iter()
        .find(|entry| entry.get("symbol").and_then(Value::as_str) == Some(symbol))
        .ok_or_else(|| DepthError::UnknownSymbol(symbol.to_owned()))?;
    price_filter(listed.get("filters"))
}

fn price_filter(filters: Option<&Value>) -> Result<Price, DepthError> {
    filters
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find(|filter| filter.get("filterType").and_then(Value::as_str) == Some("PRICE_FILTER"))
        .and_then(|filter| Price::parse(filter.get("tickSize")?.as_str()?))
        .filter(|tick| *tick > Price::ZERO)
        .ok_or(DepthError::Parse("tick size"))
}

/// `{"lastUpdateId":103300538249,"bids":[["59090.00000000","0.28354000"],…],"asks":[…]}`.
fn parse_snapshot(body: &str) -> Result<Snapshot, DepthError> {
    let value: Value = serde_json::from_str(body).map_err(|_| DepthError::Parse("depth"))?;
    let side = |key| value.get(key).and_then(levels::parse);
    Ok(Snapshot {
        id: value
            .get("lastUpdateId")
            .and_then(Value::as_u64)
            .ok_or(DepthError::Parse("depth"))?,
        levels: Levels {
            bids: side("bids").ok_or(DepthError::Parse("bids"))?,
            asks: side("asks").ok_or(DepthError::Parse("asks"))?,
        },
    })
}

/// A combined-stream message, `{"stream":"btcusdt@depth@100ms","data":{…}}`:
/// * `"e":"depthUpdate"`, `"U"` and `"u"` the first and last update ids, `"b"` and `"a"` the
///   changed bids and asks, a size of zero removing the level;
/// * `"e":"aggTrade"`, `"p"` and `"q"`, `"T"` the trade time and `"m"` whether the buyer was the
///   maker, in which case the taker sold.
fn parse_message(text: &str) -> Option<Event> {
    let value: Value = serde_json::from_str(text).ok()?;
    let data = value.get("data")?;
    match data.get("e")?.as_str()? {
        "depthUpdate" => Some(Event::Book(BookEvent::Delta(Delta {
            previous: data.get("pu").and_then(Value::as_u64),
            first: data.get("U")?.as_u64()?,
            last: data.get("u")?.as_u64()?,
            levels: Levels {
                bids: levels::parse(data.get("b")?)?,
                asks: levels::parse(data.get("a")?)?,
            },
        }))),
        "aggTrade" => {
            let size = data.get("q")?.as_str()?.parse::<f64>().ok()?;
            let taker = if data.get("m")?.as_bool()? {
                Taker::Sell
            } else {
                Taker::Buy
            };
            (size > 0.0).then_some(Event::Trade(Trade {
                time_ms: data.get("T")?.as_i64()?,
                price: Price::parse(data.get("p")?.as_str()?)?,
                size,
                taker,
            }))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIFF: &str = r#"{"stream":"btcusdt@depth@100ms","data":{"e":"depthUpdate","E":1795199748000,"s":"BTCUSDT","U":157,"u":160,"b":[["59090.00000000","0.50000000"],["59089.99000000","0.00000000"]],"a":[["59090.01000000","6.31874000"]]}}"#;
    const TRADE: &str = r#"{"stream":"btcusdt@aggTrade","data":{"e":"aggTrade","E":1795199748100,"s":"BTCUSDT","a":12345,"p":"59090.01000000","q":"0.25000000","f":100,"l":105,"T":1795199748090,"m":false}}"#;

    const SPOT: Binance = Binance {
        market: Market::Spot,
    };
    const PERP: Binance = Binance {
        market: Market::Perpetual,
    };
    const FUTURES_DIFF: &str = r#"{"stream":"btcusdt@depth@100ms","data":{"e":"depthUpdate","E":1795870130867,"T":1795870130866,"s":"BTCUSDT","ps":"BTCUSDT","U":12266816905434,"u":12266816912092,"pu":12266816905427,"b":[["59169.70","0.704"],["59169.60","0.000"]],"a":[["59169.80","1.342"]]}}"#;
    const FUTURES_TRADE: &str = r#"{"stream":"btcusdt@aggTrade","data":{"e":"aggTrade","E":1795870164421,"a":3555611894,"s":"BTCUSDT","p":"59169.70","q":"0.050","nq":"0.050","f":8352797115,"l":8352797115,"T":1795870164271,"m":false,"st":1}}"#;

    fn price(text: &str) -> Price {
        Price::parse(text).unwrap()
    }

    fn only(events: Vec<Event>) -> Event {
        assert_eq!(events.len(), 1, "{events:?}");
        events.into_iter().next().unwrap()
    }

    #[test]
    fn one_combined_socket_carries_the_diffs_and_the_trades_and_nothing_is_sent() {
        let session = SPOT.session("BTCUSDT");
        assert_eq!(
            session.url,
            "wss://stream.binance.com/stream?streams=btcusdt@depth@100ms/btcusdt@aggTrade"
        );
        assert!(session.subscribe.is_empty());
        assert_eq!(session.host, "stream.binance.com");
        assert!(matches!(session.keepalive, Keepalive::Frame));
    }

    #[test]
    fn a_depth_update_is_a_delta_over_its_update_ids() {
        let Event::Book(BookEvent::Delta(delta)) = only(SPOT.parse(DIFF)) else {
            panic!("not a delta");
        };
        assert_eq!((delta.first, delta.last), (157, 160));
        assert_eq!(
            delta.levels.bids,
            [(price("59090"), 0.5), (price("59089.99"), 0.0)]
        );
        assert_eq!(delta.levels.asks, [(price("59090.01"), 6.31874)]);
    }

    #[test]
    fn a_buyer_who_was_not_the_maker_is_a_taker_buy() {
        let Event::Trade(trade) = only(SPOT.parse(TRADE)) else {
            panic!("not a trade");
        };
        assert_eq!(trade.taker, Taker::Buy);
        assert_eq!(trade.price, price("59090.01"));
        assert_eq!(trade.size, 0.25);
        assert_eq!(trade.time_ms, 1795199748090);
        let sold = TRADE.replace(r#""m":false"#, r#""m":true"#);
        let Event::Trade(trade) = only(SPOT.parse(&sold)) else {
            panic!("not a trade");
        };
        assert_eq!(trade.taker, Taker::Sell);
    }

    #[test]
    fn anything_else_is_ignored() {
        for ignored in [
            "not json",
            "{}",
            r#"{"result":null,"id":1}"#,
            r#"{"stream":"x","data":{"e":"kline"}}"#,
            r#"{"stream":"x","data":{"e":"depthUpdate","U":1,"u":2,"b":[["1","x"]],"a":[]}}"#,
            r#"{"stream":"x","data":{"e":"depthUpdate","U":1,"u":2,"b":[["-1","1"]],"a":[]}}"#,
            r#"{"stream":"x","data":{"e":"aggTrade","p":"1","q":"0","T":1,"m":true}}"#,
            r#"{"stream":"x","data":{"e":"aggTrade","p":"1","q":"1","m":true}}"#,
        ] {
            assert!(SPOT.parse(ignored).is_empty(), "{ignored}");
        }
    }

    #[test]
    fn the_snapshot_is_the_rest_depth_with_its_update_id() {
        let body = r#"{"lastUpdateId":103300538249,"bids":[["59090.00000000","0.28354000"]],"asks":[["59090.01000000","6.31874000"]]}"#;
        let snapshot = parse_snapshot(body).unwrap();
        assert_eq!(snapshot.id, 103300538249);
        assert_eq!(snapshot.levels.bids, [(price("59090"), 0.28354)]);
        assert_eq!(snapshot.levels.asks, [(price("59090.01"), 6.31874)]);
        for bad in [
            "nope",
            r#"{"bids":[],"asks":[]}"#,
            r#"{"lastUpdateId":1,"bids":[]}"#,
        ] {
            assert!(
                matches!(parse_snapshot(bad), Err(DepthError::Parse(_))),
                "{bad}"
            );
        }
    }

    #[test]
    fn the_tick_size_is_the_price_filters() {
        let body = r#"{"symbols":[{"symbol":"BTCUSDT","filters":[{"filterType":"LOT_SIZE","stepSize":"0.00001"},{"filterType":"PRICE_FILTER","minPrice":"0.01","maxPrice":"1000000","tickSize":"0.01000000"}]}]}"#;
        assert_eq!(parse_tick_size(body), Ok(price("0.01")));
        for bad in [
            "nope",
            r#"{"symbols":[]}"#,
            r#"{"symbols":[{"filters":[{"filterType":"PRICE_FILTER","tickSize":"0.00000000"}]}]}"#,
        ] {
            assert!(
                matches!(parse_tick_size(bad), Err(DepthError::Parse(_))),
                "{bad}"
            );
        }
    }

    #[test]
    fn the_perpetual_has_its_depth_and_its_trades_on_two_futures_sockets() {
        let book = PERP.session("BTCUSDT");
        assert_eq!(
            book.url,
            "wss://fstream.binance.com/public/stream?streams=btcusdt@depth@100ms"
        );
        assert_eq!(book.host, "fstream.binance.com");
        assert!(book.subscribe.is_empty());
        let trades = PERP.trade_session("BTCUSDT").unwrap();
        assert_eq!(
            trades.url,
            "wss://fstream.binance.com/market/stream?streams=btcusdt@aggTrade"
        );
        assert!(SPOT.trade_session("BTCUSDT").is_none());
    }

    #[test]
    fn a_futures_depth_update_carries_the_update_id_before_it() {
        let Event::Book(BookEvent::Delta(delta)) = only(PERP.parse(FUTURES_DIFF)) else {
            panic!("not a delta");
        };
        assert_eq!(delta.previous, Some(12266816905427));
        assert_eq!((delta.first, delta.last), (12266816905434, 12266816912092));
        assert_eq!(delta.levels.asks, [(price("59169.8"), 1.342)]);
        let Event::Book(BookEvent::Delta(spot)) = only(SPOT.parse(DIFF)) else {
            panic!("not a delta");
        };
        assert_eq!(spot.previous, None);
    }

    #[test]
    fn a_futures_trade_is_read_like_a_spot_one() {
        let Event::Trade(trade) = only(PERP.parse(FUTURES_TRADE)) else {
            panic!("not a trade");
        };
        assert_eq!(trade.taker, Taker::Buy);
        assert_eq!(trade.price, price("59169.7"));
        assert_eq!(trade.size, 0.05);
    }

    #[test]
    fn each_market_judges_its_book_by_its_own_chain() {
        assert!(SPOT.book_sync().needs_snapshot());
        let mut sync = PERP.book_sync();
        let snapshot = BookEvent::Snapshot(Snapshot {
            id: 100,
            levels: Levels::default(),
        });
        sync.judge(&snapshot);
        let straddling = |previous| {
            BookEvent::Delta(Delta {
                previous: Some(previous),
                first: 100,
                last: 110,
                levels: Levels::default(),
            })
        };
        sync.judge(&straddling(90));
        // Spot's rule would take this one (it starts at the id after 110); the futures chain needs
        // its `pu` to be 110.
        let next = BookEvent::Delta(Delta {
            previous: Some(105),
            first: 111,
            last: 120,
            levels: Levels::default(),
        });
        sync.judge(&next);
        assert!(sync.needs_snapshot());
    }

    #[test]
    fn the_futures_snapshot_has_the_same_shape_as_the_spot_one() {
        let body = r#"{"lastUpdateId":12266815108590,"E":1795870108584,"T":1795870108580,"bids":[["59179.70","5.330"]],"asks":[["59179.80","0.897"]]}"#;
        let snapshot = parse_snapshot(body).unwrap();
        assert_eq!(snapshot.id, 12266815108590);
        assert_eq!(snapshot.levels.asks, [(price("59179.8"), 0.897)]);
    }

    #[test]
    fn the_futures_tick_size_is_found_by_symbol_in_the_whole_list() {
        let body = r#"{"symbols":[{"symbol":"ETHUSDT","filters":[{"filterType":"PRICE_FILTER","minPrice":"0.01","tickSize":"0.01"}]},{"symbol":"BTCUSDT","filters":[{"filterType":"PRICE_FILTER","minPrice":"261.10","maxPrice":"4529764","tickSize":"0.10"}]}]}"#;
        assert_eq!(parse_futures_tick_size(body, "BTCUSDT"), Ok(price("0.1")));
        assert_eq!(parse_futures_tick_size(body, "ETHUSDT"), Ok(price("0.01")));
        assert_eq!(
            parse_futures_tick_size(body, "DOGEUSDT"),
            Err(DepthError::UnknownSymbol("DOGEUSDT".to_owned()))
        );
        assert!(matches!(
            parse_futures_tick_size("nope", "BTCUSDT"),
            Err(DepthError::Parse(_))
        ));
    }
}
