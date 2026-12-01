use super::candles::plan;
use super::catalog::Catalog;
use super::search_rank::normalize;
use crate::model::{DataSource, Kline, Timeframe};
use crate::service::net::http;
use crate::service::{MarketSource, ProviderError, SearchResult, rank_results};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};

/// Where one Binance market family lives: spot and USDⓈ-M futures answer the same row shapes
/// from different hosts, so one provider serves both.
struct Endpoints {
    klines: &'static str,
    exchange_info: &'static str,
    catalog: &'static Catalog<Pair>,
    source: DataSource,
    /// Keep only perpetual contracts that are trading (futures list dated ones too).
    perpetual_only: bool,
}

static SPOT: Endpoints = Endpoints {
    klines: "https://api.binance.com/api/v3/klines",
    exchange_info: "https://api.binance.com/api/v3/exchangeInfo",
    catalog: &CATALOG,
    source: DataSource::Binance,
    perpetual_only: false,
};

static USDM: Endpoints = Endpoints {
    klines: "https://fapi.binance.com/fapi/v1/klines",
    exchange_info: "https://fapi.binance.com/fapi/v1/exchangeInfo",
    catalog: &CATALOG_USDM,
    source: DataSource::BinanceUsdm,
    perpetual_only: true,
};

pub struct Binance {
    endpoints: &'static Endpoints,
}

pub static BINANCE: Binance = Binance { endpoints: &SPOT };

pub static BINANCE_USDM: Binance = Binance { endpoints: &USDM };

/// Set after the futures host first refused this location: later searches skip it silently.
static USDM_BLOCKED: AtomicBool = AtomicBool::new(false);

impl Endpoints {
    /// A futures answer of HTTP 451/403 is a location block: say so, and where to look instead.
    fn explain(&self, error: ProviderError, example: &str) -> ProviderError {
        if !self.perpetual_only {
            return error;
        }
        match error {
            ProviderError::Network(http::Error::Status(451 | 403)) => {
                USDM_BLOCKED.store(true, Ordering::Relaxed);
                location_block_error(example)
            }
            other => other,
        }
    }
}

/// The error for a refused futures location, naming the TradingView ticker to use instead.
fn location_block_error(example: &str) -> ProviderError {
    ProviderError::other(format!(
        "{LOCATION_BLOCK} TradingView lists BINANCE:{example}.P."
    ))
}

/// True once the futures host has refused this location this session.
pub fn is_usdm_blocked() -> bool {
    USDM_BLOCKED.load(Ordering::Relaxed)
}

/// True for the answer `explain` gives a refused futures location (HTTP 451/403).
pub fn is_location_block(error: &ProviderError) -> bool {
    matches!(error, ProviderError::Other(message) if message.starts_with(LOCATION_BLOCK))
}

const LOCATION_BLOCK: &str = "Binance Futures is not available from your location.";

/// The most klines one Binance request returns.
const MAX_PER_REQUEST: usize = 1_000;

impl MarketSource for Binance {
    fn serves_ranges(&self) -> bool {
        true
    }

    fn fetch_klines(
        &self,
        symbol: &str,
        timeframe: Timeframe,
        limit: u32,
    ) -> Result<Vec<Kline>, ProviderError> {
        let endpoints = self.endpoints;
        let plan = plan(endpoints.source, timeframe)?;
        let requested = plan.base_count(limit as usize);
        if requested > MAX_PER_REQUEST {
            // More finer candles than one request holds: page back from now.
            let end_ms = crate::service::now_ms() + 1;
            return self.fetch_klines_range(symbol, timeframe, 0, end_ms, limit as usize);
        }
        let url = format!(
            "{}?symbol={}&interval={}&limit={requested}",
            endpoints.klines,
            symbol.to_uppercase(),
            plan.base().interval()
        );
        let body = crate::service::net::http::get_text(
            &url,
            &[],
            crate::service::net::http::Retry::Transient,
        )
        .map_err(|error| endpoints.explain(error.into(), &symbol.to_uppercase()))?;
        Ok(plan.shape(parse_klines(&body)?, requested, limit as usize))
    }

    fn fetch_klines_range(
        &self,
        symbol: &str,
        timeframe: Timeframe,
        start_ms: i64,
        end_ms: i64,
        max: usize,
    ) -> Result<Vec<Kline>, ProviderError> {
        const PAGE: usize = MAX_PER_REQUEST;
        // Pages are fetched side by side: their start times follow from the interval alone.
        const PARALLEL: usize = 8;
        let endpoints = self.endpoints;
        let plan = plan(endpoints.source, timeframe)?;
        let interval = plan.base().interval();
        let requested = plan.base_count(max);
        let step = plan.base().nominal_ms();
        let page_ms = step * PAGE as i64;
        let first = (end_ms - step * requested as i64).max(start_ms);
        let starts: Vec<i64> = (0..)
            .map(|index| first + index * page_ms)
            .take_while(|start| *start < end_ms)
            .collect();
        let mut candles: Vec<Kline> = Vec::new();
        for batch in starts.chunks(PARALLEL) {
            let pages: Vec<Result<Vec<Kline>, ProviderError>> = std::thread::scope(|scope| {
                let handles: Vec<_> = batch
                    .iter()
                    .map(|&from| {
                        let interval = &interval;
                        scope.spawn(move || {
                            let to = (from + page_ms).min(end_ms) - 1;
                            let url = format!(
                                "{}?symbol={}&interval={interval}&startTime={from}&endTime={to}&limit={PAGE}",
                                endpoints.klines,
                                symbol.to_uppercase()
                            );
                            let body =
                                crate::service::net::http::get_text(&url, &[], crate::service::net::http::Retry::Transient)?;
                            parse_klines(&body)
                        })
                    })
                    .collect();
                handles
                    .into_iter()
                    .map(|handle| {
                        handle.join().unwrap_or_else(|_| {
                            Err(ProviderError::other("The candle download stopped."))
                        })
                    })
                    .collect()
            });
            for page in pages {
                candles.extend(
                    page.map_err(|error| endpoints.explain(error, &symbol.to_uppercase()))?,
                );
            }
        }
        candles.sort_by_key(|candle| candle.open_time);
        candles.dedup_by_key(|candle| candle.open_time);
        if candles.len() > requested {
            candles.drain(..candles.len() - requested);
        }
        Ok(plan.shape(candles, requested, max))
    }

    fn search_tickers(&self, query: &str) -> Result<Vec<SearchResult>, ProviderError> {
        // `BTC-USDT` and `btc/usdt` find `BTCUSDT`: Binance writes no separator.
        let needle = normalize(query);
        if needle.is_empty() {
            return Ok(Vec::new());
        }
        let endpoints = self.endpoints;
        if endpoints.perpetual_only && USDM_BLOCKED.load(Ordering::Relaxed) {
            return Ok(Vec::new());
        }
        let pairs = endpoints
            .catalog
            .get(|| download_pairs(endpoints))
            .map_err(|error| endpoints.explain(error, &needle))?;
        let mut results = matching_pairs(&pairs, &needle);
        for result in &mut results {
            result.source = endpoints.source;
        }
        Ok(rank_results(results, query).into_iter().take(20).collect())
    }
}

/// The listed markets whose name contains `needle` (letters and digits, upper case).
fn matching_pairs(pairs: &[Pair], needle: &str) -> Vec<SearchResult> {
    pairs
        .iter()
        .filter(|pair| pair.symbol.contains(needle))
        .map(|pair| {
            SearchResult::new(
                crate::model::DataSource::Binance,
                pair.symbol.clone(),
                pair.symbol.clone(),
            )
            .pair(pair.base.clone(), pair.quote.clone())
        })
        .collect()
}

/// One tradable market from `exchangeInfo`: all the search needs of it.
#[derive(Clone, Debug, Deserialize, Serialize)]
struct Pair {
    symbol: String,
    base: String,
    quote: String,
}

/// Every market that is trading, downloaded at most once a day.
static CATALOG: Catalog<Pair> = Catalog::new("catalog_binance");

/// The same for the USDⓈ-M perpetuals.
static CATALOG_USDM: Catalog<Pair> = Catalog::new("catalog_binance_usdm");

/// Forgets the lists held in memory (after the disk cache was cleared), and the futures
/// location block, so the next search tries again.
pub(in crate::service) fn clear_catalog() {
    CATALOG.clear_memory();
    CATALOG_USDM.clear_memory();
    USDM_BLOCKED.store(false, Ordering::Relaxed);
}

/// The spot market list, asking only for what the search reads. Plain `exchangeInfo` is 18 MB (every
/// market ever listed, 3,700 of them, each with its filters and its permission sets); the
/// `TRADING` ones without permission sets are 2.6 MB, the same pairs `parse_pairs` keeps. The
/// futures endpoint takes no such filters and is asked plainly.
const SPOT_EXCHANGE_INFO_QUERY: &str = "?symbolStatus=TRADING&showPermissionSets=false";

/// What this one download may read: six times the 2.6 MB it is today, so listings can grow
/// without breaking search, and far under the plain list. The shared 8 MiB limit stays for
/// every other call.
const EXCHANGE_INFO_MAX_BYTES: u64 = 16 * 1024 * 1024;

fn download_pairs(endpoints: &Endpoints) -> Result<Vec<Pair>, ProviderError> {
    download_pairs_with(endpoints, |url, max_bytes| {
        crate::service::net::http::get_text_with_limit(
            url,
            &[],
            crate::service::net::http::Retry::Transient,
            max_bytes,
        )
    })
}

/// `download_pairs` with the transport passed in, so a test sees the request without a network.
fn download_pairs_with(
    endpoints: &Endpoints,
    get: impl FnOnce(&str, u64) -> Result<String, crate::service::net::http::Error>,
) -> Result<Vec<Pair>, ProviderError> {
    let url = if endpoints.perpetual_only {
        endpoints.exchange_info.to_owned()
    } else {
        format!("{}{SPOT_EXCHANGE_INFO_QUERY}", endpoints.exchange_info)
    };
    let body = get(&url, EXCHANGE_INFO_MAX_BYTES)?;
    parse_pairs_for(&body, endpoints.perpetual_only)
}

#[cfg(test)]
fn parse_pairs(body: &str) -> Result<Vec<Pair>, ProviderError> {
    parse_pairs_for(body, false)
}

fn parse_pairs_for(body: &str, perpetual_only: bool) -> Result<Vec<Pair>, ProviderError> {
    let value: Value = serde_json::from_str(body).map_err(ProviderError::data)?;
    Ok(value
        .get("symbols")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter(|symbol| symbol.get("status").and_then(Value::as_str) == Some("TRADING"))
        .filter(|symbol| {
            !perpetual_only
                || symbol.get("contractType").and_then(Value::as_str) == Some("PERPETUAL")
        })
        .filter_map(|symbol| {
            Some(Pair {
                symbol: symbol.get("symbol")?.as_str()?.to_owned(),
                base: symbol.get("baseAsset")?.as_str()?.to_owned(),
                quote: symbol.get("quoteAsset")?.as_str()?.to_owned(),
            })
        })
        .collect())
}

fn parse_klines(body: &str) -> Result<Vec<Kline>, ProviderError> {
    let value: Value = serde_json::from_str(body).map_err(ProviderError::data)?;
    let rows = value
        .as_array()
        .ok_or_else(|| ProviderError::data("expected a candle array"))?;
    rows.iter().map(parse_row).collect()
}

fn parse_row(row: &Value) -> Result<Kline, ProviderError> {
    let value = |index: usize| -> Result<f64, ProviderError> {
        row.get(index)
            .and_then(Value::as_str)
            .and_then(|text| text.parse().ok())
            .ok_or_else(|| ProviderError::data(format!("invalid field {index}")))
    };
    let time = |index: usize| -> Result<i64, ProviderError> {
        row.get(index)
            .and_then(Value::as_i64)
            .ok_or_else(|| ProviderError::data(format!("invalid timestamp {index}")))
    };

    Ok(Kline {
        open_time: time(0)?,
        open: value(1)?,
        high: value(2)?,
        low: value(3)?,
        close: value(4)?,
        volume: value(5)?,
        close_time: time(6)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pair_is_found_however_it_is_separated() {
        let pairs = vec![
            Pair {
                symbol: "BTCUSDT".into(),
                base: "BTC".into(),
                quote: "USDT".into(),
            },
            Pair {
                symbol: "ETHBTC".into(),
                base: "ETH".into(),
                quote: "BTC".into(),
            },
        ];
        for query in ["btcusdt", "BTC-USDT", "btc/usdt", "BTC USDT"] {
            let found = matching_pairs(&pairs, &normalize(query));
            assert_eq!(found.len(), 1, "{query}");
            assert_eq!(found[0].symbol, "BTCUSDT");
        }
        assert_eq!(matching_pairs(&pairs, "BTC").len(), 2);
    }

    #[test]
    fn parses_binance_rows() {
        let body = r#"[[1700000000000,"10.0","12.0","9.0","11.0","42.5",1700003599999]]"#;
        let candles = parse_klines(body).expect("valid response");
        assert_eq!(candles.len(), 1);
        assert_eq!(
            candles[0],
            Kline {
                open_time: 1_700_000_000_000,
                close_time: 1_700_003_599_999,
                open: 10.0,
                high: 12.0,
                low: 9.0,
                close: 11.0,
                volume: 42.5,
            }
        );
    }

    fn base_of(timeframe: &str) -> (String, usize) {
        let plan = plan(DataSource::Binance, Timeframe::parse(timeframe).unwrap()).unwrap();
        (plan.base().interval(), plan.base_count(500))
    }

    #[test]
    fn a_native_length_is_asked_for_as_it_is() {
        for token in [
            "1m", "3m", "5m", "15m", "30m", "1h", "2h", "4h", "6h", "8h", "12h",
        ] {
            assert_eq!(base_of(token), (token.to_owned(), 500), "{token}");
        }
        assert_eq!(base_of("1d"), ("1d".to_owned(), 500));
        assert_eq!(base_of("1w"), ("1w".to_owned(), 500));
        assert_eq!(base_of("1M"), ("1M".to_owned(), 500));
    }

    #[test]
    fn other_lengths_fold_the_coarsest_native_that_nests() {
        // A request for 500 candles also asks for the one the start cuts.
        assert_eq!(base_of("22m"), ("1m".to_owned(), 501 * 22));
        assert_eq!(base_of("6m"), ("3m".to_owned(), 501 * 2));
        assert_eq!(base_of("3h"), ("1h".to_owned(), 501 * 3));
        assert_eq!(base_of("10h"), ("2h".to_owned(), 501 * 5));
        assert_eq!(base_of("24h"), ("12h".to_owned(), 501 * 2));
        // Binance's own 3d is not on the grid the other sources cut, so days are folded.
        assert_eq!(base_of("3d"), ("1d".to_owned(), 501 * 3));
        assert_eq!(base_of("2w"), ("1w".to_owned(), 501 * 2));
        assert_eq!(base_of("3M"), ("1M".to_owned(), 501 * 3));
        assert_eq!(base_of("1Y"), ("1M".to_owned(), 501 * 12));
    }

    #[test]
    fn a_series_of_more_than_one_requests_candles_is_paged_but_its_tail_is_not() {
        assert!(base_of("5m").1 <= MAX_PER_REQUEST);
        assert!(base_of("22m").1 > MAX_PER_REQUEST);
        let tail = plan(DataSource::Binance, Timeframe::parse("22m").unwrap())
            .unwrap()
            .base_count(crate::service::cache::TAIL_LIMIT as usize);
        assert!(tail <= MAX_PER_REQUEST);
    }

    #[test]
    fn rejects_error_objects() {
        let error = parse_klines(r#"{"code":-1121,"msg":"Invalid symbol."}"#)
            .expect_err("object must fail");
        assert_eq!(error, ProviderError::data("expected a candle array"));
    }

    #[test]
    fn the_market_list_asks_for_trading_pairs_only_under_its_own_limit() {
        use crate::service::net::http::Error;
        let body = r#"{"symbols":[
            {"symbol":"BTCUSDT","status":"TRADING","baseAsset":"BTC","quoteAsset":"USDT"}
        ]}"#;
        let mut asked = None;
        let pairs = download_pairs_with(&SPOT, |url, max_bytes| {
            asked = Some((url.to_owned(), max_bytes));
            Ok(body.to_owned())
        })
        .expect("pairs");
        assert_eq!(pairs.len(), 1);

        let (url, max_bytes) = asked.expect("one request");
        assert!(url.starts_with("https://api.binance.com/api/v3/exchangeInfo?"));
        assert!(url.contains("symbolStatus=TRADING"));
        assert!(url.contains("showPermissionSets=false"));
        // Room for the list to grow past today's 2.6 MB, but not the shared limit's job.
        assert!(max_bytes > 8 * 1024 * 1024);
        assert!(max_bytes <= 32 * 1024 * 1024);

        // The futures list takes no such filters.
        let mut asked = None;
        download_pairs_with(&USDM, |url, _| {
            asked = Some(url.to_owned());
            Ok(body.to_owned())
        })
        .expect("pairs");
        assert_eq!(asked.as_deref(), Some(USDM.exchange_info));

        // A too-large answer is still an error and not a partial list.
        let too_big = download_pairs_with(&SPOT, |_, max_bytes| Err(Error::BodyTooLarge(max_bytes)));
        assert_eq!(
            too_big.expect_err("fails"),
            ProviderError::from(Error::BodyTooLarge(EXCHANGE_INFO_MAX_BYTES))
        );
    }

    #[test]
    fn the_catalog_keeps_only_trading_markets_with_all_their_fields() {
        let body = r#"{"symbols":[
            {"symbol":"BTCUSDT","status":"TRADING","baseAsset":"BTC","quoteAsset":"USDT"},
            {"symbol":"LUNAUSDT","status":"BREAK","baseAsset":"LUNA","quoteAsset":"USDT"},
            {"symbol":"NOQUOTE","status":"TRADING","baseAsset":"X"}
        ]}"#;
        let pairs = parse_pairs(body).expect("pairs");
        assert_eq!(pairs.len(), 1);
        assert_eq!(
            (
                pairs[0].symbol.as_str(),
                pairs[0].base.as_str(),
                pairs[0].quote.as_str()
            ),
            ("BTCUSDT", "BTC", "USDT")
        );
        assert!(parse_pairs("not json").is_err());
        assert!(parse_pairs("{}").expect("no symbols").is_empty());
    }

    const FUTURES_INFO: &str = r#"{"symbols":[
        {"symbol":"BTCUSDT","contractType":"PERPETUAL","status":"TRADING","baseAsset":"BTC","quoteAsset":"USDT"},
        {"symbol":"BTCUSDT_261225","contractType":"CURRENT_QUARTER","status":"TRADING","baseAsset":"BTC","quoteAsset":"USDT"},
        {"symbol":"LUNAUSDT","contractType":"PERPETUAL","status":"SETTLING","baseAsset":"LUNA","quoteAsset":"USDT"}
    ]}"#;

    #[test]
    fn futures_keep_only_trading_perpetuals() {
        let pairs = parse_pairs_for(FUTURES_INFO, true).expect("pairs");
        assert_eq!(pairs.len(), 1);
        assert_eq!(pairs[0].symbol, "BTCUSDT");
        // Spot's filter is unchanged.
        assert_eq!(
            parse_pairs_for(FUTURES_INFO, false).expect("pairs").len(),
            2
        );
    }

    #[test]
    fn a_futures_kline_body_parses_with_the_shared_parser() {
        let body = r#"[[1700000000000,"36000.1","36100.0","35900.5","36050.2","1234.567",1700003599999,"0",10,"0","0","0"]]"#;
        let candles = parse_klines(body).expect("valid response");
        assert_eq!(candles.len(), 1);
        assert_eq!(candles[0].close, 36050.2);
    }

    #[test]
    fn the_futures_endpoints_are_on_the_futures_host() {
        assert!(USDM.klines.starts_with("https://fapi.binance.com/fapi/v1/"));
        assert!(
            USDM.exchange_info
                .starts_with("https://fapi.binance.com/fapi/v1/")
        );
        assert!(SPOT.klines.starts_with("https://api.binance.com/api/v3/"));
    }

    #[test]
    fn a_futures_location_block_names_tradingview() {
        let blocked = location_block_error("BTCUSDT");
        assert_eq!(
            blocked,
            ProviderError::other(
                "Binance Futures is not available from your location. TradingView lists BINANCE:BTCUSDT.P."
            )
        );
        assert!(is_location_block(&blocked));
        // Spot is never rewritten (and this touches no shared state).
        let spot = ProviderError::Network(http::Error::Status(451));
        assert_eq!(SPOT.explain(spot.clone(), "X"), spot);
    }

    #[test]
    #[ignore = "needs the network"]
    fn live_futures_candles() {
        let candles = BINANCE_USDM
            .fetch_klines("BTCUSDT", Timeframe::parse("1h").unwrap(), 10)
            .expect("futures candles (HTTP 451/403 is a geo-block, not a bug)");
        assert_eq!(candles.len(), 10);
    }
}
