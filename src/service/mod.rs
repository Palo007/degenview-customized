pub mod alert;
pub mod annotation;
pub mod archive;
pub mod attachment;
pub mod cache;
pub mod depth;
pub mod discovery;
pub mod editor_theme;
pub mod fundamentals;
pub mod fx;
pub mod image;
pub mod keychain;
pub mod liquidation;
pub mod live;
pub mod llm;
pub mod net;
pub mod notify;
pub mod portfolio;
pub mod provider_message;
pub mod snapshot;
pub mod sound;
pub mod stream;
pub mod system;
pub mod taker_flow;
pub mod tradingview;
pub mod tradingview_feed;
pub mod update;
pub mod watchlist_quotes;
pub mod webhook;
pub(in crate::service) mod wiring;
pub mod work_queue;

use degenview_market::candles::normalize;
use degenview_market::error::{ErrorKind, ProviderError};
use degenview_market::venue::Venue;
use degenview_market::venue::candles::{CandleRequest, Span};
use degenview_market::venue::exchange::ExchangeVenue;
use degenview_market::venue::options::OptionChain;
use degenview_market::venue::search::{SearchResult, StockListing};
use degenview_market_core::exchange::Exchange;
use degenview_market_core::market::cmc::LatestReading;
use degenview_market_core::market::oanda::OandaCredentials;
use degenview_market_core::market::session_mode::SessionMode;
use degenview_market_core::{DataSource, Kline, Listing, PmSeries, Timeframe, VenueSymbol};

/// The venue behind `source`.
pub fn for_source(source: DataSource) -> &'static dyn Venue {
    wiring::venues().venue(source)
}

/// [`CandleSource::request_reach`] of `source`; None too for a venue that serves the newest
/// candles only.
///
/// [`CandleSource::request_reach`]: degenview_market::venue::candles::CandleSource::request_reach
pub fn request_reach(source: DataSource) -> Option<usize> {
    match for_source(source).candles() {
        degenview_market::venue::candles::Candles::Ranged(candles) => candles.request_reach(),
        degenview_market::venue::candles::Candles::Newest(_) => None,
    }
}

/// The venue of `exchange`, with its order book, liquidations and trades.
pub fn for_exchange(exchange: Exchange) -> &'static dyn ExchangeVenue {
    wiring::venues().exchange(exchange)
}

/// Every venue, in the order the pickers list them.
pub fn venues() -> impl Iterator<Item = &'static dyn Venue> {
    wiring::venues().all()
}

/// The listings whose forming candle a chart takes from a socket.
pub fn candle_stream_listings() -> impl Iterator<Item = Listing> {
    venues()
        .filter_map(Venue::candle_stream)
        .flat_map(|stream| stream.listings().iter().copied())
}

/// Whether candles older than the ones held can be had for `source` at `timeframe`, which
/// scrolling back past what a refresh brings needs: its venue serves older pages, and its history
/// goes on past one page of the candles it makes `timeframe` from.
pub fn pages_back(source: DataSource, timeframe: Timeframe) -> bool {
    (source == DataSource::TradingView || for_source(source).candles().serves_ranges())
        && source.history_outlasts_a_page(timeframe)
}

/// Whether a chart of `listing` takes its forming candle from a socket: its venue streams candles
/// and follows that market.
pub fn streams_candles(listing: Listing) -> bool {
    for_source(listing.source)
        .candle_stream()
        .is_some_and(|stream| stream.listings().contains(&listing))
}

/// Whether the host of `source`'s provider keeps a schedule of its own for requests (one every few
/// seconds), so its charts are asked for less often.
pub fn is_paced(source: DataSource) -> bool {
    for_source(source)
        .info()
        .pace
        .is_some_and(degenview_market::ports::http::Pace::spaces_requests)
}

/// Settings ▸ Alpaca ▸ Test Connection, with the keys typed on the page.
pub fn alpaca_test_connection(key_id: &str, secret_key: &str) -> Result<(), ProviderError> {
    wiring::venues().alpaca.test_connection(key_id, secret_key)
}

/// Settings ▸ Oanda ▸ Test Connection, with the login typed on the page.
pub fn oanda_test_connection(login: &OandaCredentials) -> Result<(), ProviderError> {
    wiring::venues().oanda.test_connection(login)
}

/// Settings ▸ CoinMarketCap ▸ Test Connection, with the key saved (or in the environment).
pub fn cmc_test_connection() -> Result<(), ProviderError> {
    wiring::venues().cmc.test_connection()
}

/// Settings ▸ Tiingo ▸ Test Connection, with the saved token.
pub fn tiingo_test_connection() -> Result<(), ProviderError> {
    wiring::venues().tiingo.test_connection()
}

/// Where the candles kept for good are stored: `candle-archive.sqlite` in the data directory.
pub fn candle_archive_path() -> Option<std::path::PathBuf> {
    Some(crate::paths::data_dir()?.join(wiring::archive::FILE_NAME))
}

/// The last reading fetched for a CoinMarketCap "Latest" chart, if any. Cheap enough to ask at
/// every frame: it reads what a fetch kept.
pub fn cmc_latest_reading(symbol: &str) -> Option<LatestReading> {
    wiring::venues().cmc.latest_reading(symbol)
}

/// CoinMarketCap's Fear & Greed Index now, with its daily history (oldest first) when asked for.
/// Blocks. Shares the venue's hour-long response cache with the chart.
pub fn cmc_fear_greed(with_history: bool) -> Result<LatestReading, ProviderError> {
    wiring::venues().cmc.fear_greed(with_history)
}

/// The names the venues that publish them call the assets they list, from their day-long market
/// lists. Blocks.
pub fn listed_asset_names() -> std::sync::Arc<discovery::names::Listed> {
    discovery::names::listed(
        venues()
            .filter_map(Venue::asset_names)
            .flat_map(|names| names.fetch_asset_names()),
    )
}

/// The month every watchlist sidebar draws. One for the app, so tabs and windows showing the same
/// markets share their reads.
pub fn month_trends() -> &'static discovery::trend::TrendLoader {
    static MONTH: std::sync::LazyLock<discovery::trend::TrendLoader> =
        std::sync::LazyLock::new(|| {
            discovery::trend::TrendLoader::new(discovery::trend::MONTH_DAYS, glance_klines)
        });
    &MONTH
}

/// The candles `request` names from the provider behind its symbol's source, oldest first. A
/// source folds finer candles for a length it lacks and answers `ErrorKind::Unsupported` when it
/// cannot reach it, never a nearby one. A source whose API takes no time range
/// (`Candles::Newest`) answers `ErrorKind::NoTimeRange` to any span but the newest.
pub fn fetch_candles(request: &CandleRequest<'_>) -> Result<Vec<Kline>, ProviderError> {
    if request.symbol.source() == DataSource::BinanceUsdm {
        return with_perpetual_fallback(request.symbol, |symbol| {
            fetch_candles(&CandleRequest {
                symbol,
                timeframe: request.timeframe,
                span: request.span,
            })
        });
    }
    let source = request.symbol.source();
    if source == DataSource::TradingView {
        // TradingView's socket lives in the app (the crate only declares the source).
        return tradingview_feed::fetch(request, SessionMode::Regular)
            .map(|(klines, _)| normalize(klines));
    }
    let venue = for_source(source);
    let fetch = |request: &CandleRequest<'_>| venue.candles().fetch(request).map(normalize);
    let Span::Latest(limit) = request.span else {
        return fetch(request);
    };
    let symbol = request.symbol;
    let timeframe = request.timeframe;
    let tail = |limit: u32| fetch(&CandleRequest::latest(symbol, timeframe, limit as usize));
    match cache::policy(symbol.listing(), timeframe) {
        Some(policy) => cache::fetch(
            source,
            symbol.as_str(),
            timeframe,
            limit as u32,
            policy,
            tail,
        ),
        None => tail(limit as u32),
    }
}

/// The market a symbol is asked as: a Binance Futures (`BinanceUsdm`) symbol is the Binance
/// perpetual of the same pair (`BTCUSDT` is `BTCUSDT.P`), because the grammar reads a bare Binance
/// id as spot. Every other symbol is unchanged. Saved charts and watchlists keep `BinanceUsdm`.
pub fn aliased(symbol: &VenueSymbol) -> VenueSymbol {
    if symbol.source() == DataSource::BinanceUsdm {
        VenueSymbol::new(
            DataSource::Binance,
            &degenview_market::binance_usdm_alias(symbol.as_str()),
        )
    } else {
        symbol.clone()
    }
}

static USDM_BLOCKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether a Binance Futures request already came back as "not available from your location".
pub fn is_usdm_blocked() -> bool {
    USDM_BLOCKED.load(std::sync::atomic::Ordering::Relaxed)
}

/// Whether `error` says the Binance perpetual host refuses this location (a 403 or 451).
pub fn is_futures_location_block(error: &ProviderError) -> bool {
    use degenview_market::error::ErrorKind;
    use degenview_market::ports::http;
    error.venue == Listing::BINANCE_PERPETUAL
        && matches!(
            error.kind,
            ErrorKind::Blocked | ErrorKind::Transport(http::Error::Status(403 | 451))
        )
}

/// Fetches through `fetch` the Binance perpetual of a Binance Futures `symbol`; an answer of
/// "not available from your location" is retried once through TradingView's `BINANCE:<stem>.P`,
/// so a blocked user keeps the data.
fn with_perpetual_fallback<T>(
    symbol: &VenueSymbol,
    fetch: impl Fn(&VenueSymbol) -> Result<T, ProviderError>,
) -> Result<T, ProviderError> {
    with_perpetual_fallback_known(symbol, is_usdm_blocked(), fetch)
}

/// [`with_perpetual_fallback`], given whether the futures host is already known to refuse this
/// location: then TradingView is asked at once, without the futures request.
pub(crate) fn with_perpetual_fallback_known<T>(
    symbol: &VenueSymbol,
    blocked: bool,
    fetch: impl Fn(&VenueSymbol) -> Result<T, ProviderError>,
) -> Result<T, ProviderError> {
    let perpetual = aliased(symbol);
    let tradingview = || {
        let stem = perpetual.as_str().trim_end_matches(".P").to_uppercase();
        fetch(&VenueSymbol::new(
            DataSource::TradingView,
            &format!("BINANCE:{stem}.P"),
        ))
    };
    if blocked {
        return tradingview();
    }
    match fetch(&perpetual) {
        Err(error) if is_futures_location_block(&error) => {
            USDM_BLOCKED.store(true, std::sync::atomic::Ordering::Relaxed);
            tradingview()
        }
        other => other,
    }
}

/// [`fetch_candles`] for a chart's session `mode`, and the trading hours the source reported.
/// TradingView and Yahoo answer for the mode (candles of a day or longer are always Regular);
/// every other source has no sessions and answers as [`fetch_candles`] does.
pub fn fetch_candles_session(
    request: &CandleRequest<'_>,
    mode: SessionMode,
) -> Result<
    (
        Vec<Kline>,
        Option<crate::pine::time::trading_session::MarketSessions>,
    ),
    ProviderError,
> {
    use crate::pine::time::trading_session::MarketSessions;
    let mode = effective_mode(request.timeframe, mode);
    match request.symbol.source() {
        DataSource::TradingView => {
            let (klines, sessions) = tradingview_feed::fetch(request, mode)?;
            Ok((normalize(klines), reported_sessions(mode, sessions)))
        }
        DataSource::Yahoo => {
            let (klines, windows) = wiring::venues()
                .yahoo
                .fetch_with_sessions(request, mode == SessionMode::Extended)?;
            let sessions = windows.and_then(|w| {
                MarketSessions::from_windows(
                    &w.zone,
                    &w.regular,
                    w.pre.as_deref(),
                    w.post.as_deref(),
                )
            });
            Ok((normalize(klines), reported_sessions(mode, sessions)))
        }
        _ => fetch_candles(request).map(|klines| (klines, None)),
    }
}

/// The newest `limit` candles of the market `symbol` names on `source`: [`fetch_candles`] for a
/// caller that holds the market as text.
pub fn fetch_klines(
    source: DataSource,
    symbol: &str,
    timeframe: Timeframe,
    limit: u32,
) -> Result<Vec<Kline>, ProviderError> {
    fetch_candles(&CandleRequest::latest(
        &VenueSymbol::new(source, symbol),
        timeframe,
        limit as usize,
    ))
}

/// The newest candles of a market for a glance (a watchlist row's sparkline, the symbol picker's
/// preview, the new tab's trends): what a venue that keeps its downloads has kept, without asking
/// it, so resting on a market never spends a rationed plan (Tiingo's); any other venue's as
/// [`fetch_klines`] answers.
pub fn glance_klines(
    source: DataSource,
    symbol: &str,
    timeframe: Timeframe,
    limit: u32,
) -> Result<Vec<Kline>, ProviderError> {
    let Some(kept) = for_source(source).kept() else {
        return fetch_klines(source, symbol, timeframe, limit);
    };
    kept.kept_candles(&CandleRequest::latest(
        &VenueSymbol::new(source, symbol),
        timeframe,
        limit as usize,
    ))
    .map(normalize)
}

/// A chart's candles and, for a streamed source that folds its candles, the base candles the
/// newest of them is made of.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LiveCandles {
    pub candles: Vec<Kline>,
    /// The base candles of the newest candle's bucket, which a live feed's klines of the same
    /// length merge with bar by bar. Empty when the candles are native, the source has no feed or
    /// the request for them failed.
    pub bars: Vec<Kline>,
}

impl From<Vec<Kline>> for LiveCandles {
    fn from(candles: Vec<Kline>) -> Self {
        Self {
            candles,
            bars: Vec::new(),
        }
    }
}

/// [`fetch_klines`], and for a source that streams its candles and folds `timeframe` from finer
/// ones, one more small request for those candles of the newest bucket (one bucket's
/// worth, after the folded answer). A failed second request leaves `bars` empty: the candles are
/// still good.
pub fn fetch_klines_live(
    source: DataSource,
    symbol: &str,
    timeframe: Timeframe,
    limit: u32,
) -> Result<LiveCandles, ProviderError> {
    fetch_klines_live_session(source, symbol, timeframe, limit, SessionMode::Regular)
        .map(|(live, _)| live)
}

/// [`fetch_klines_live`] for a chart's session `mode`, with the trading hours the source reported.
pub fn fetch_klines_live_session(
    source: DataSource,
    symbol: &str,
    timeframe: Timeframe,
    limit: u32,
    mode: SessionMode,
) -> Result<
    (
        LiveCandles,
        Option<crate::pine::time::trading_session::MarketSessions>,
    ),
    ProviderError,
> {
    let symbol = VenueSymbol::new(source, symbol);
    let (candles, sessions) = fetch_candles_session(
        &CandleRequest::latest(&symbol, timeframe, limit as usize),
        mode,
    )?;
    let bars = symbol
        .plan(timeframe)
        .filter(|plan| {
            !plan.is_native()
                && (streams_candles(symbol.listing())
                    || (source == DataSource::TradingView
                        && tradingview_feed::resolution(plan.base()).is_some()))
        })
        .and_then(|plan| {
            // The bars of the forming bucket are of the hours the chart shows.
            let (base, _) = fetch_candles_session(
                &CandleRequest::latest(&symbol, plan.base(), plan.per_target()),
                mode,
            )
            .ok()?;
            Some(plan.newest_bucket(&base))
        })
        .unwrap_or_default();
    Ok((LiveCandles { candles, bars }, sessions))
}

/// How many choices of an event are fetched at once.
const CHOICE_FETCH_PARALLELISM: usize = 6;

/// Price history for each of `choices`, in order. A choice that fails to load comes back empty:
/// the chart draws whatever arrived.
pub fn fetch_choices(
    source: DataSource,
    choices: &[PmSeries],
    timeframe: Timeframe,
    limit: u32,
) -> Vec<(String, Vec<Kline>)> {
    let mut histories = Vec::with_capacity(choices.len());
    for batch in choices.chunks(CHOICE_FETCH_PARALLELISM) {
        std::thread::scope(|scope| {
            let handles: Vec<_> = batch
                .iter()
                .map(|choice| {
                    scope.spawn(|| {
                        fetch_klines(source, &choice.token_id, timeframe, limit).unwrap_or_default()
                    })
                })
                .collect();
            for (choice, handle) in batch.iter().zip(handles) {
                histories.push((choice.token_id.clone(), handle.join().unwrap_or_default()));
            }
        });
    }
    histories
}

/// Search one provider: its hits best first, as many as it keeps. The venue lists its markets and
/// says what it looked for; which comes first is the app's to say (`discovery::rank`).
pub fn search(source: DataSource, query: &str) -> Result<Vec<SearchResult>, ProviderError> {
    if source == DataSource::Binance {
        // Binance Futures is a venue of its own in the picker, so its perpetuals are listed there
        // and not twice.
        return Ok(search_listed(source, query)?
            .into_iter()
            .filter(|hit| hit.market() != degenview_market_core::exchange::Market::Perpetual)
            .collect());
    }
    search_listed(source, query)
}

/// Every hit a provider lists (Binance with its perpetuals), `BinanceUsdm` being those.
fn search_listed(source: DataSource, query: &str) -> Result<Vec<SearchResult>, ProviderError> {
    if source == DataSource::BinanceUsdm {
        // Binance lists its perpetuals beside spot; Binance Futures is those markets, named by
        // their bare id (`BTCUSDT`; `aliased` adds the `.P` again for every request).
        let bare = |name: &str| name.strip_suffix(".P").unwrap_or(name).to_owned();
        return Ok(search_listed(DataSource::Binance, query)?
            .into_iter()
            .filter(|hit| hit.market() == degenview_market_core::exchange::Market::Perpetual)
            .map(|hit| SearchResult {
                source: DataSource::BinanceUsdm,
                symbol: bare(&hit.symbol),
                full_symbol: bare(&hit.full_symbol),
                ..hit
            })
            .collect());
    }
    if source == DataSource::TradingView {
        return Ok(discovery::rank::settle(
            degenview_market::venue::search::Found::answered(tradingview_feed::search(query)?),
        ));
    }
    Ok(discovery::rank::settle(
        for_source(source).search().search_tickers(query)?,
    ))
}

/// The markets `source` knows to match `query` without asking it, best first: what to list beside
/// the failure of a [`search`].
pub fn known_matches(source: DataSource, query: &str) -> Vec<SearchResult> {
    discovery::rank::settle(for_source(source).search().known_tickers(query))
}

/// What a stock source lists a stock as, company and exchange, for a chart's header. Alpaca's
/// reads the asset list searches use, so it may download it; Yahoo's is a search. Never from a
/// frame.
pub fn stock_listing(
    source: DataSource,
    ticker: &str,
) -> Result<Option<StockListing>, ProviderError> {
    match source {
        DataSource::Yahoo => wiring::venues().yahoo.stock_listing(ticker),
        _ => wiring::venues().alpaca.stock_listing(ticker),
    }
}

/// `source`'s options on `underlying` that expire on `expiry` (a day since 1970-01-01), or on the
/// nearest date there is one. Never from a frame.
pub fn option_chain(
    source: DataSource,
    underlying: &str,
    expiry: Option<i64>,
) -> Result<OptionChain, ProviderError> {
    match for_source(source).option_chains() {
        Some(chains) => chains.fetch_option_chain(underlying, expiry),
        None => Err(ProviderError::new(source, ErrorKind::UnknownSymbol)),
    }
}

/// Whether a provider can say which markets are busiest right now (Kalshi cannot).
pub fn supports_trending(source: DataSource) -> bool {
    for_source(source).trending().is_some()
}

/// The provider's busiest markets, or an empty list when it cannot say.
pub fn trending(source: DataSource, limit: usize) -> Result<Vec<SearchResult>, ProviderError> {
    for_source(source)
        .trending()
        .map_or(Ok(Vec::new()), |venue| venue.fetch_trending(limit))
}

/// The mode a source is asked for: candles of a day or longer are always the regular session.
pub(crate) fn effective_mode(timeframe: Timeframe, mode: SessionMode) -> SessionMode {
    if timeframe.nominal_ms() >= Timeframe::DAY_1.nominal_ms() {
        SessionMode::Regular
    } else {
        mode
    }
}

/// The windows to hand on: none when Extended was asked and the source reports no hours outside
/// the regular session (it ignored the key), so the caller treats the chart as Regular.
pub(crate) fn reported_sessions(
    mode: SessionMode,
    sessions: Option<crate::pine::time::trading_session::MarketSessions>,
) -> Option<crate::pine::time::trading_session::MarketSessions> {
    sessions.filter(|sessions| mode == SessionMode::Regular || sessions.has_extended_hours())
}

#[cfg(test)]
mod tests;
