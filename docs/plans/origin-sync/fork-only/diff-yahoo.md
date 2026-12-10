# Step 10 diff: fork Yahoo client vs upstream Yahoo client

Read-only comparison. Fork = crates/market/src/yahoo/{mod,parse,quotes,window,tests}.rs (1329 lines, OpenChart request shapes, no crumb). Upstream (4b9908474) = yahoo/{auth,klines,wire,search,quotes,mod,tests}.rs plus market-core market/{index,contract,listing,session/forex}.rs and grammar/yahoo.rs.

## Fork-only parts (upstream lacks)

1. **Regular / Extended session on Yahoo stock charts** (user sees: the chart-settings Regular/Extended switch works on Yahoo; pre/post bars appear; session windows feed Pine session variables and the chart shading).
   - Fork: crates/market/src/yahoo/mod.rs:45-190 (SessionWindows, fetch_with_sessions, chart_url includePrePost={extended}); parse.rs:84-130 (parse_sessions from meta.tradingPeriods, exchangeTimezoneName); src/service/mod.rs:262-285 (Yahoo arm builds MarketSessions::from_windows) and :497 reported_sessions.
   - Upstream equivalent: **no**. Upstream hard-codes includePrePost=false (klines.rs:366). SessionMode, from_windows and Chart.session do not exist upstream at all (the whole feature is fork-only, also used by TradingView). Upstream only shows a pre/post market PRICE in watchlist quotes (quotes.rs extended_quote), not bars.
   - Recommendation: **KEEP**, re-add on top of upstream klines.rs: pass the flag into the URL, parse meta windows, keep the service arm. Needs care: upstream klines.rs folds bars by Grid (UsEquities 09:30-16:00 grid, lead bar, flat-candle drop); pre/post rows must bypass or extend that grid. Effort **M** (L if the grid logic fights it).

2. **Any Yahoo ticker charts, not only upstream's list** (user sees: non-US stocks `VOD.L`, `SAP.DE`; crypto `BTC-USD`; any index (`^FTSE`, `^TNX`); any future (`ES=F`, `ZC=F`, `DX-Y.NYB`); any pair (`EURGBP=X`) all chart).
   - Fork: parse.rs / mod.rs fetch accept whatever Yahoo answers; no listing filter.
   - Upstream equivalent: **partial**. wire.rs:21-50 is_charted allows only: US stock/ETF on NMS/NGM/NCM/NYQ/ASE/PCX/BTS in USD; 11 indices (^GSPC ^NDX ^IXIC ^DJI ^RUT ^NYA ^SOX ^OEX ^MID ^SP600 ^VIX); 17 contracts (8 futures GC SI CL BZ NG HG PL PA, 9 =X pairs). Everything else returns UnknownSymbol (klines.rs:472). Upstream says on purpose: "others' to chart, sit on other time grids" (VOD.L is in pence).
   - Recommendation: **KEEP** (strong rule), as a fallback: for a symbol outside upstream's lists keep the fork behaviour (generic UTC bucket grid, price as Yahoo sends it, currency not assumed USD). Effort **M-L** (the fork grid/window code for them must be kept beside upstream's klines.rs, or is_charted relaxed and a generic Grid added). See question 1.

3. **Typed-ticker fallback in search** (user types an exact Yahoo ticker Yahoo search misses, e.g. `^TNX`, `EURGBP=X`, and it is offered).
   - Fork: mod.rs:209-238 exact_symbol (checks last week of daily candles), used at :273.
   - Upstream equivalent: **partial**. known_tickers (search.rs:34-47) matches only its fixed index/contract lists with aliases (SPX, GOLD); free tickers outside are not offered. search_listed keeps US stocks/ETFs only.
   - Recommendation: follows item 2 (KEEP if 2 is kept; DROP if owner takes upstream's list). Effort **S**.

4. **Search shows every Yahoo hit** (non-US listings, crypto, funds) with name text `SYMBOL name`; fork Cut::All, no quoteType/exchange filter (mod.rs:257-290, parse.rs:63-84).
   - Upstream equivalent: **no** (US stocks/ETFs only, plus Indices/Futures/Forex tabs).
   - Recommendation: follows item 2. Effort **S**.

5. **Yahoo not counted down; Yahoo grammar shared with Alpaca** (fork src/model/chart/countdown/mod.rs:33-37; grammar/mod.rs:123 Yahoo = alpaca::Grammar).
   - Upstream: countdown ON for futures and pairs (611a34d10), own yahoo grammar (same uppercase rule). Result on switch: futures/pairs Yahoo charts gain a countdown; stocks/indices stay without. This is a new look only on markets the fork could not chart before, so accepted (no question). Effort **S**.

6. **Fork-only helper behaviour with no upstream twin, low value**: THROTTLE_RETRIES (429/418 retries, mod.rs:36) is replaced by upstream auth.rs retry and handshake-barring; `chartPreviousClose`-correct quote from 5 daily bars (quotes.rs) is replaced by upstream v7 batch quote (better). **DROP both**, nothing lost.

Not found fork-only: alerts, watchlist, Pine request.security (host/pine/mod.rs:344 maps "YAHOO" prefix only) and portfolio use Yahoo through the generic venue traits, which upstream keeps (Venue/CandleSource/QuoteSource/SymbolSearch). Fork tests (tests.rs 580 lines) are tied to the fork client and go with it; tests for item 1 must be re-written.

## Upstream-only parts the owner gets

- Cookie + crumb handshake (auth.rs), refused-host barring.
- Indices tab with 11 US indices (alias search: SPX, NDX, DOW, VIX), ^VIX Cboe full-day grid and two session windows, delayed-market marks (15 min, D) and alert delay.
- Futures tab (8) and Forex tab rows for 9 Yahoo pairs (see overlap below), futures/pairs countdown.
- Robust candles: lead bar, re-ask, flat/made-up candle drop, weekend window start (fixes VIX HTTP 500), split not mixed, index round levels, single-precision price rounding.
- Watchlist quotes: one v7/quote batch request, with pre/post-market price for stocks.
- Chart header: company name and exchange via stock_listing.
- Forex overlap: the fork Forex tab lists Tiingo and Oanda only (symbol_picker/search.rs scope test). Upstream adds Yahoo to the Forex tab (search.rs:125 `source.is_forex() || Yahoo`) with the key-setup card kept (cc9486974). So EURUSD appears from up to three sources; no fork forex source is removed or changed. Accept as upstream behaviour.

Dependencies step 10 pulls in (so the step is bigger than the yahoo folder): market-core index.rs, contract.rs, listing.rs, session/forex.rs, DataSource::market_grid(symbol), provides_volume(symbol, timeframe) (fork has provides_volume(self) only), quoted_decimals (fork has it), Grid::CboeFull (fork grid.rs has UsEquities and Forex only), picker Scopes Indices/Futures, delay marks. Port commits that need other steps (biquote, step 11) must be ordered after.

## Data/settings migration

- Saved symbol text (`YAHOO:AAPL`, `YAHOO:^GSPC`, `YAHOO:EURUSD=X`): upstream grammar is the same (uppercase, no other change) and DataSource::Yahoo stays 16 (fork test at source.rs:369); layouts, drawings, watchlists, alerts keep loading with no migration.
- Saved Yahoo symbols OUTSIDE upstream's lists (VOD.L, BTC-USD, ^FTSE, ES=F, EURGBP=X) would load but the chart/quote errors with UnknownSymbol, alerts on them would fail. Avoided if item 2 is kept; otherwise a one-time scan of saved layouts/watchlists/alerts is needed to list them.
- Charts saved in Extended session on a Yahoo stock: field Chart.session is the fork's and stays; if item 1 is not re-added they silently show Regular. With item 1 kept: no change.
- Caching: fork Caching::Never, upstream Caching::Always(0); no on-disk cache for Yahoo exists in the fork (cache::policy None), so nothing to clear.
- New runtime need: cookie/crumb handshake needs network access to fc.yahoo.com and getcrumb; a blocked host (corporate proxy, some EU consent walls) now fails Yahoo entirely, where the fork client needed none. Not a data issue; mention in release note.

## Questions for the owner

1. Yahoo symbols outside upstream's lists (non-US stocks, crypto like BTC-USD, other indices/futures/pairs, typed tickers; items 2-4): A) follow upstream, they stop charting; B) keep them working beside upstream's client. Reason: fork strong rule says no dropping without your yes; saved charts and alerts on them would break otherwise. Pick: **B** (effort M-L; crypto names could be dropped separately since native crypto venues cover them: your call).
2. Extended-hours session on Yahoo (item 1): no question; decided KEEP (strong rule, upstream lacks it).
