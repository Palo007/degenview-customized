//! Symbol search: `v1/finance/search?q=` answers `{"quotes":[{"symbol","shortname","longname",
//! "quoteType","exchange"}]}`. Every hit is kept (the fork's choice over upstream's US stocks and ETFs
//! only), and a typed ticker the search misses is confirmed by its chart. The indices, futures and
//! currency pairs are not asked for: they are the venue's own lists
//! ([`degenview_market_core::market::index`], [`degenview_market_core::market::contract`]), which
//! know the tickers Yahoo's search does not (`SPX` is `^GSPC`, `GOLD` is `GC=F`). Nor is an option
//! contract typed whole (`AAPL261218C00200000`): its symbol says what it is. Adapted from
//! yfinance-rs (MIT), see `NOTICE.md`.

use super::Yahoo;
use super::auth::Auth;
use super::wire::{
    LIST_STATUSES, SEARCH_URL, exchange_name, is_listed_abroad, is_symbol, is_us_stock, json,
};
use crate::error::ProviderError;
use crate::venue::search::{Cut, Found, NAME_SEPARATOR, SearchResult, StockListing, SymbolSearch};
use degenview_market_core::DataSource;
use degenview_market_core::market::asset_name::company_name;
use degenview_market_core::market::contract::{self, Contract};
use degenview_market_core::market::index::{self, StockIndex};
use degenview_market_core::market::option::{self, OptionContract};
use degenview_market_core::market::yahoo_listing;
use serde_json::Value;

/// How many hits one search asks Yahoo for; the app ranks and cuts them.
const HITS: usize = 30;

impl SymbolSearch for Yahoo {
    fn search_tickers(&self, query: &str) -> Result<Found, ProviderError> {
        let query = query.trim();
        if query.is_empty() {
            return Ok(Found::none());
        }
        let mut found = self.known_tickers(query);
        found.hits.extend(self.search_listed(query)?);
        // A ticker Yahoo's search misses may still be one its chart serves (`^TNX`, `EURGBP=X`):
        // offered when its chart holds a bar of the last week.
        if found.hits.is_empty() {
            found.hits.extend(self.exact_symbol(query)?);
        }
        Ok(found)
    }

    /// The indices, futures and currency pairs: their lists are this venue's own, and their candles
    /// do not come through the search, so a search Yahoo refuses (a rate limit) need not hide them.
    fn known_tickers(&self, query: &str) -> Found {
        let query = query.trim();
        if query.is_empty() {
            return Found::none();
        }
        let hits = index::matching(query)
            .map(index_hit)
            .chain(contract::matching(query).map(contract_hit))
            .chain(option::parse(query).map(|contract| option_hit(query, &contract)))
            .collect();
        Found::ranked(hits, query.to_uppercase(), Cut::First(HITS))
    }
}

impl Yahoo {
    /// The stocks and ETFs Yahoo's own search answers `query` with.
    fn search_listed(&self, query: &str) -> Result<Vec<SearchResult>, ProviderError> {
        let url = format!(
            "{SEARCH_URL}?q={}&quotesCount={HITS}&newsCount=0&listsCount=0",
            crate::url::encode_component(query)
        );
        let body = self.send(&url, Auth::Crumb, LIST_STATUSES)?;
        parse_hits(&body)
    }

    /// The query as a hit when it is a ticker Yahoo's chart serves.
    fn exact_symbol(&self, query: &str) -> Result<Option<SearchResult>, ProviderError> {
        if query.len() > 24 || query.contains(char::is_whitespace) {
            return Ok(None);
        }
        let symbol = query.to_uppercase();
        Ok(self
            .has_recent_bars(&symbol)?
            .then(|| SearchResult::new(DataSource::Yahoo, symbol.clone(), symbol)))
    }

    /// What Yahoo lists `ticker` as, for a chart's header: the company and, for US listings, the
    /// exchange as TradingView names it. `None` for a ticker outside the US stocks and supported ETFs it lists.
    pub fn stock_listing(&self, ticker: &str) -> Result<Option<StockListing>, ProviderError> {
        let ticker = ticker.trim();
        if !is_symbol(ticker) {
            return Ok(None);
        }
        // An index, a future or a currency pair is named by its list, an option by its symbol,
        // and none of them is listed on an exchange of its own.
        let named = index::find(ticker)
            .map(|index| index.name.to_owned())
            .or_else(|| contract::find(ticker).map(|contract| contract.name.to_owned()))
            .or_else(|| option::parse(ticker).map(|contract| contract.name()));
        if let Some(company) = named {
            return Ok(Some(StockListing {
                company,
                exchange: None,
            }));
        }
        let url = format!(
            "{SEARCH_URL}?q={}&quotesCount=10&newsCount=0&listsCount=0",
            crate::url::encode_component(ticker)
        );
        let body = self.send(&url, Auth::Crumb, LIST_STATUSES)?;
        parse_listing(&body, ticker)
    }
}

/// A listed index as a hit, named as stocks are: `^GSPC — S&P 500`.
fn index_hit(index: &StockIndex) -> SearchResult {
    SearchResult::new(
        DataSource::Yahoo,
        format!("{}{NAME_SEPARATOR}{}", index.symbol, index.name),
        index.symbol,
    )
}

/// A listed future or currency pair as a hit: `GC=F — Gold`.
fn contract_hit(contract: &Contract) -> SearchResult {
    SearchResult::new(
        DataSource::Yahoo,
        format!("{}{NAME_SEPARATOR}{}", contract.symbol, contract.name),
        contract.symbol,
    )
}

/// An option contract as a hit: `AAPL261218C00200000 — AAPL Dec 18 2026 200 Call`.
fn option_hit(symbol: &str, contract: &OptionContract) -> SearchResult {
    let symbol = symbol.to_uppercase();
    SearchResult::new(
        DataSource::Yahoo,
        format!("{symbol}{NAME_SEPARATOR}{}", contract.name()),
        symbol,
    )
}

fn parse_listing(body: &str, ticker: &str) -> Result<Option<StockListing>, ProviderError> {
    let value = json(body)?;
    let quotes = value
        .get("quotes")
        .and_then(Value::as_array)
        .ok_or_else(|| ProviderError::malformed(DataSource::Yahoo, "no quotes"))?;
    Ok(quotes.iter().find_map(|quote| {
        let text = |name: &str| quote.get(name).and_then(Value::as_str).map(str::trim);
        if !text("symbol")?.eq_ignore_ascii_case(ticker) {
            return None;
        }
        let us_listing = is_us_stock(text("exchange"), text("quoteType"), Some("USD"));
        if !us_listing && !is_listed_abroad(ticker, text("quoteType"), text("currency")) {
            return None;
        }
        let name = text("longname")
            .or_else(|| text("shortname"))
            .filter(|name| !name.is_empty())?;
        Some(StockListing {
            company: company_name(name),
            exchange: if us_listing {
                text("exchange").map(exchange_name)
            } else {
                yahoo_listing::find(ticker).and_then(|listing| listing.exchange)
            }
            .map(str::to_owned),
        })
    }))
}

fn parse_hits(body: &str) -> Result<Vec<SearchResult>, ProviderError> {
    let value = json(body)?;
    let quotes = value
        .get("quotes")
        .and_then(Value::as_array)
        .ok_or_else(|| ProviderError::malformed(DataSource::Yahoo, "no quotes"))?;
    Ok(quotes.iter().filter_map(hit).collect())
}

/// One quote as a hit, whatever it is (a non-US listing, a crypto asset, a fund: the fork shows
/// every Yahoo hit), named by its long name, else its short.
fn hit(quote: &Value) -> Option<SearchResult> {
    let text = |name: &str| quote.get(name).and_then(Value::as_str).map(str::trim);
    let symbol = text("symbol").filter(|symbol| is_symbol(symbol))?;
    let symbol = symbol.to_uppercase();
    let label = match text("longname")
        .or_else(|| text("shortname"))
        .filter(|name| !name.is_empty())
    {
        Some(name) => format!("{symbol}{NAME_SEPARATOR}{name}"),
        None => symbol.clone(),
    };
    Some(SearchResult::new(DataSource::Yahoo, label, symbol).fund(text("quoteType") == Some("ETF")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::fakes::Rig;
    use crate::yahoo::tests::{SEARCH, venue};

    #[test]
    fn every_hit_is_kept_named_by_its_company() {
        let hits = parse_hits(SEARCH).expect("hits");
        let labels: Vec<_> = hits
            .iter()
            .map(|hit| (hit.symbol.as_str(), hit.full_symbol.as_str()))
            .collect();
        assert_eq!(
            labels,
            [
                ("AAPL — Apple Inc.", "AAPL"),
                ("APC.DE — APPLE", "APC.DE"),
                ("SPY — SPDR S&P 500 ETF Trust", "SPY"),
                ("BTC-USD — Bitcoin USD", "BTC-USD")
            ]
        );
        assert!(hits.iter().all(|hit| hit.source == DataSource::Yahoo));
        // Yahoo's own `quoteType` says which of them is a fund.
        assert_eq!(
            hits.iter().map(|hit| hit.etf).collect::<Vec<_>>(),
            [false, false, true, false]
        );
    }

    #[test]
    fn a_recognized_foreign_etf_is_a_search_hit_beside_a_foreign_share() {
        let body = r#"{"quotes":[
            {"symbol":"DCAM.PA","shortname":"Ducalion Capital Acquisition","quoteType":"ETF","exchange":"PAR","currency":"EUR"},
            {"symbol":"VOD.L","shortname":"Vodafone Group","quoteType":"EQUITY","exchange":"LSE","currency":"GBP"}]}"#;
        let hits = parse_hits(body).expect("hits");
        // The fork shows every hit.
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].full_symbol, "DCAM.PA");
        assert!(hits[0].etf);
    }

    /// As Yahoo answered `RY.TO` on 2026-12-10: a Toronto share is a hit and its listing names the
    /// exchange TradingView does. (The fork keeps every hit Yahoo's search gives.)
    #[test]
    fn a_toronto_share_is_a_hit_with_its_exchange() {
        let body = r#"{"quotes":[
            {"symbol":"RY.TO","longname":"Royal Bank of Canada","quoteType":"EQUITY","exchange":"TOR"},
            {"symbol":"VML.V","shortname":"Viscount Mining Corp.","quoteType":"EQUITY","exchange":"VAN"}]}"#;
        let hits = parse_hits(body).expect("hits");
        let symbols: Vec<_> = hits.iter().map(|hit| hit.full_symbol.as_str()).collect();
        assert_eq!(symbols, ["RY.TO", "VML.V"]);
        let listing = parse_listing(body, "RY.TO")
            .expect("answer")
            .expect("listed");
        assert_eq!(listing.company, "Royal Bank of Canada");
        assert_eq!(listing.exchange.as_deref(), Some("TSX"));
    }

    #[test]
    fn a_stock_is_a_hit_whichever_code_yahoo_gives_its_exchange() {
        // As some of Yahoo's servers answer: Nasdaq as `NAS`, the NYSE as `NYSE`.
        let body = r#"{"quotes":[
            {"exchange":"NAS","shortname":"Costco Wholesale Corp","quoteType":"EQUITY","symbol":"COST","longname":"Costco Wholesale Corporation"},
            {"exchange":"NYSE","shortname":"Costamare Inc","quoteType":"EQUITY","symbol":"CMRE"},
            {"exchange":"MEX","shortname":"Costco Wholesale Corp","quoteType":"EQUITY","symbol":"COST.MX"}]}"#;
        let hits: Vec<_> = parse_hits(body)
            .expect("hits")
            .into_iter()
            .map(|hit| hit.full_symbol)
            .collect();
        // Any ticker Yahoo knows is kept (owner R1), the Mexican listing too.
        assert_eq!(hits, ["COST", "CMRE", "COST.MX"]);
        let listing = parse_listing(body, "COST")
            .expect("answer")
            .expect("listed");
        assert_eq!(listing.exchange.as_deref(), Some("NASDAQ"));
    }

    #[test]
    fn a_search_is_one_request_with_the_text_escaped_and_ranked_by_the_app() {
        let rig = Rig::new();
        rig.http.on("/v1/finance/search?", SEARCH);
        let found = venue(&rig).search_tickers("  apple inc ").expect("found");
        assert_eq!(
            found.order,
            crate::venue::search::Order::ranked("APPLE INC")
        );
        assert_eq!(found.cut, Cut::First(HITS));
        let sent = rig.http.sent();
        assert_eq!(
            sent[0].url,
            "https://query2.finance.yahoo.com/v1/finance/search?q=apple%20inc&quotesCount=30&newsCount=0&listsCount=0"
        );
        assert!(
            venue(&rig)
                .search_tickers("   ")
                .expect("none")
                .hits
                .is_empty()
        );
    }

    #[test]
    fn an_index_is_found_by_a_ticker_yahoos_own_search_does_not_know() {
        let rig = Rig::new();
        rig.http.on("/v1/finance/search?", r#"{"quotes":[]}"#);
        let found = venue(&rig).search_tickers("spx").expect("found");
        let hits: Vec<_> = found
            .hits
            .iter()
            .map(|hit| (hit.symbol.as_str(), hit.full_symbol.as_str()))
            .collect();
        assert_eq!(hits, [("^GSPC — S&P 500", "^GSPC")]);
    }

    #[test]
    fn a_search_yahoo_refuses_fails_and_still_knows_the_indices() {
        let rig = Rig::new();
        rig.http.on_raw("/v1/finance/search?", 429, "", &[]);
        // The refusal is told even where an index matches: `dow` also names a stock.
        assert!(
            venue(&rig)
                .search_tickers("spx")
                .unwrap_err()
                .is_rate_limited()
        );
        let known = venue(&rig).known_tickers(" spx ");
        assert_eq!(known.hits.len(), 1);
        assert_eq!(known.hits[0].full_symbol, "^GSPC");
        assert!(venue(&rig).known_tickers("apple").hits.is_empty());
        assert!(venue(&rig).known_tickers("  ").hits.is_empty());
    }

    #[test]
    fn a_typed_ticker_yahoos_search_misses_is_offered_when_its_chart_holds_a_bar() {
        let rig = Rig::new();
        rig.http.on("/v1/finance/search?", r#"{"quotes":[]}"#);
        rig.http.on(
            "/v8/finance/chart/%5ETNX?",
            r#"{"chart":{"result":[{"meta":{"symbol":"^TNX","currency":"USD",
            "exchangeName":"CBOE","instrumentType":"INDEX"},"timestamp":[1794407400],
            "indicators":{"quote":[{"open":[4],"high":[4],"low":[4],"close":[4],"volume":[0]}]}}],
            "error":null}}"#,
        );
        let found = venue(&rig).search_tickers("^tnx").expect("found");
        let hits: Vec<_> = found
            .hits
            .iter()
            .map(|hit| (hit.symbol.as_str(), hit.full_symbol.as_str()))
            .collect();
        assert_eq!(hits, [("^TNX", "^TNX")]);
    }

    #[test]
    fn an_index_is_named_without_a_request() {
        let rig = Rig::new();
        let listing = venue(&rig)
            .stock_listing("^gspc")
            .expect("answer")
            .expect("listed");
        assert_eq!(listing.company, "S&P 500");
        assert_eq!(listing.exchange, None);
        assert!(rig.http.sent().is_empty());
    }

    #[test]
    fn a_ticker_is_listed_as_its_company_on_the_exchange_tradingview_names() {
        let listing = parse_listing(SEARCH, "aapl")
            .expect("answer")
            .expect("listed");
        assert_eq!(listing.company, "Apple Inc.");
        assert_eq!(listing.exchange.as_deref(), Some("NASDAQ"));
        let spy = parse_listing(SEARCH, "SPY")
            .expect("answer")
            .expect("listed");
        assert_eq!(spy.exchange.as_deref(), Some("AMEX"));
        // A London listing and an unknown ticker are no listing.
        assert_eq!(parse_listing(SEARCH, "APC.DE").expect("answer"), None);
        assert_eq!(parse_listing(SEARCH, "NOPE").expect("answer"), None);

        let paris = r#"{"quotes":[{"symbol":"DCAM.PA","longname":"Amundi ETF",
        "quoteType":"ETF","exchange":"PAR","currency":"EUR"}]}"#;
        let listing = parse_listing(paris, "DCAM.PA")
            .expect("answer")
            .expect("listed");
        assert_eq!(listing.company, "Amundi ETF");
        assert_eq!(listing.exchange, None);
    }
}
