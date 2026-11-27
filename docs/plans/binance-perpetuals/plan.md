# Binance USDⓈ-M perpetuals as a native chart source — implementation plan

Status: plan only (no code changed). Decision taken by the user: **Option A**: Binance perpetuals
are charted natively; TradingView's `BINANCE:BTCUSDT.P` rows stay listed and remain the fallback.

## TL;DR

- New `DataSource::BinanceUsdm` (display "Binance Futures", slug `BINANCEUSDM`, serde
  `binance_usdm`, MCP `binanceusdm`), served by the existing Binance provider code refactored to
  take an endpoint set (spot `api.binance.com/api/v3`, futures `fapi.binance.com/fapi/v1`): no
  copy-pasted kline/paging/parser code.
- Perpetuals only (`contractType == "PERPETUAL"`, `status == "TRADING"`). Dated quarterlies out.
- Live candles on `wss://fstream.binance.com/market/stream?streams=<s>@kline_<i>/...` (the `/market/`
  category the app already uses for `aggTrade` and `forceOrder`), verified by an ignored live test
  with a documented fallback.
- Rows and charts say what they are: picker kind column "Perpetual" (via `derivative::of`), venue
  "Binance Futures" wherever `display_name` shows.
- Geo-block (HTTP 451, 403) reads as one plain sentence naming TradingView as the fallback; the quote
  engine backs the source off instead of retrying.
- No new crates, no new assets (reuses `binance.svg`). 7 packets, each < 100k tokens for one Sonnet
  helper. Critical path: P1 → P2 → (P3, P4, P5) → P6 → P7.

## Context

### Verified facts

Anchors were read on HEAD `2d70ea78`; `main` is 3 commits behind it and differs only in Pine Studio
assistant / MCP session files (`src/mcp/tools.rs` anchors were read from `main`). Re-grep before
editing: the anchor text is authoritative, line numbers approximate.

| Fact | Where |
| --- | --- |
| `DataSource` enum, 15 variants, `#[serde(rename_all = "snake_case")]` | `src/model/market/source.rs:6-24` |
| Disabled mask is `1 << (self as u32)` in an `AtomicU32` (a 16th variant is bit 15: fits) | `source.rs:80-82` |
| `ALL: [DataSource; 15]`, `CANDLE_STREAMS: [_; 7]`, `QUOTE_STREAMS: [_; 5]`; tests assert 15 | `source.rs:62, 163, 174, 354, 374` |
| `display_name`, `watchlist_slug`, `provides_volume`, `display_symbol`, `base_asset`, `quote_asset` arms | `source.rs:113-296` |
| `InstrumentId::api_symbol` / `normalized` (key = `SLUG:API_SYMBOL`) | `src/model/market/instrument.rs:36-119` |
| Venue prefix = `DataSource::from_watchlist_slug` (no second table) | `src/model/market/venue.rs:34-43`, test table `:65-79` |
| Perp/future kind read from TradingView symbols only (`source != TradingView` → `None`) | `src/model/market/derivative.rs:71-86`; test `:150` |
| Picker provider order `PROVIDERS: [DataSource; 12]` | `src/ui/chart/symbol_picker/search.rs:29-42` |
| `result_kind` / `result_trading_kind` use `derivative::of`; `trading_kind` "Spot" arm | `search.rs:179-218` |
| `Scope::keeps` narrows TradingView answers only | `search.rs:~100-114` |
| `Lookup::contract` routes typed `VENUE:SYMBOL.P` to TradingView | `src/ui/chart/symbol_picker/lookup.rs:~67-92` |
| Spot provider: `BASE_URL` (`:9`), `MAX_PER_REQUEST = 1000`, 8 parallel pages, `catalog_binance` (`:143`), `exchangeInfo` (`:150-157`), `parse_pairs`, `parse_klines` | `src/service/market/binance.rs:1-208` |
| Spot live: `HOST = stream.binance.com`, `/stream?streams=`, `parse_kline` | `src/service/market/live/binance.rs:8-56` |
| `LiveFeed::connect` per-source match | `src/service/market/live/mod.rs:98-126` |
| fstream `/market/ws/` already in use | `src/service/taker_flow/binance.rs:12-19`, `src/service/liquidation/binance.rs:13-17` |
| Provider registry | `src/service/mod.rs:~235` |
| Cache policy arm (folded timeframes only) | `src/service/cache/mod.rs:44` |
| `classify_status` | `src/service/watchlist_quotes/provider.rs:144-170`; batch sizes `:~71`; dispatch `:~107`; MEXC 24hr fetch `:~197`; tests `:~1073` |
| `http::Error::Status(u16)` is matchable; `ProviderError::Network(http::Error)` | `src/service/net/http.rs:63-65`, `src/service/market/error.rs:11-12` |
| Settings `GROUPS` (a test fails if a source is missing) | `src/ui/settings/data_sources.rs:11-21` |
| MCP `McpSource` (`rename_all = "lowercase"`), `source_id`, `source_slug` | `src/mcp/tools.rs:149-180` (main), `src/mcp/market/mod.rs:80-95`, `src/host/mcp/chart.rs:235-252` |
| Pine `SOURCE:SYMBOL` prefixes | `src/host/pine/mod.rs:151-179` (`resolve_symbol`, `source_for_slug`) |
| Taker-flow asset gate | `src/model/taker_flow/mod.rs:40-52` |
| Order-book gate (spot only) | `src/model/depth/market.rs:15-29` |
| Template: the MEXC commit touched 46 files; mirror its list | `git show --stat f1d54ac3` |

### Binance USDⓈ-M facts used

- `https://fapi.binance.com/fapi/v1/klines`: same row shape as spot; `limit` up to 1500. Weight:
  <100 → 1, <500 → 2, ≤1000 → 5, >1000 → 10. **1000 per request** (more candles per weight, same
  paging code). IP limit 2400 weight/min; 8 parallel pages cost 40.
- `/fapi/v1/exchangeInfo` → `symbols[]`: `symbol`, `baseAsset`, `quoteAsset`, `contractType`
  (`PERPETUAL`, `CURRENT_QUARTER`, `NEXT_QUARTER`, ...), `status` (`TRADING`, `SETTLING`, ...).
- `/fapi/v1/ticker/24hr` without a symbol: every market (weight 40): `symbol`, `lastPrice`,
  `openPrice`, `priceChangePercent`, `volume`, `quoteVolume`, `closeTime` (rolling 24 h).
- Intervals as spot; its `3d` starts off this app's grid like spot's, so natives = spot's list.
- WebSocket: USDⓈ-M sockets are split into `/public`, `/market`, `/private`; kline is a market
  stream: `wss://fstream.binance.com/market/stream?streams=btcusdt@kline_1m/...` (combined
  `{"stream","data":{"e":"kline",...,"k":{...}}}`, spot's `k` fields). 200 streams per connection.
  **P3 verifies the URL with an ignored live test; if refused, `/stream` is used and the finding goes
  into `docs/agent-guides/market-data.md`.**
- Geo-block: `fapi` answers HTTP 451 (restricted location, e.g. the US), sometimes 403.

### Branch and worktree

The current branch `feat/pine-strategy-lab-backtest` holds unrelated uncommitted Pine work. Execution
starts in its own worktree from `main` (AGENTS.md "Worktrees"):

```bash
git -C C:/Backup/CoDiNG/Trading/degenview worktree add ../degenview-binance-perps -b feat/binance-perpetuals main
```

All edits, builds (that worktree's own `target/`) and commits happen there; the original checkout is
never touched.

### Extra anchors (read on HEAD `2d70ea78` while writing the packets)

| Fact | Where |
| --- | --- |
| `ALL` is in Settings order, not enum order: `BinanceUsdm` goes second in `ALL`, last in the enum | `source.rs:61-78` |
| Spot provider: `pub struct Binance` + `pub const BINANCE` (`:11-13`), `impl MarketSource` (`:18-117`), `static CATALOG: Catalog<Pair> = Catalog::new("catalog_binance")` (`:143`), `download_pairs` (`:150`) | `src/service/market/binance.rs` |
| Spot live `session(symbols, base) -> Session`, one connection, `HOST` const | `src/service/market/live/binance.rs:8-27` |
| `natives`, `serves`, `supports_older_history` exhaustive matches | `src/model/market/natives/mod.rs:210-275` |
| `asset_of` gate and the Binance/Bybit one-letter-stem rule | `src/model/taker_flow/mod.rs:38-56` |
| Taker flow sums every venue of the asset; Binance spot and perp are already in the venue list | `src/model/exchange/mod.rs:25-53`, `src/service/taker_flow/mod.rs:36` |
| `depth::market_of` returns `None` for any source it does not list (spot books only) | `src/model/depth/market.rs:16-29` |
| `classify_status`: `(Binance \| Alpaca, 400)` gives `Rejected`, `(Mexc, 403)` gives `Failed` | `src/service/watchlist_quotes/provider.rs:144-170` |
| Watchlist batch size `DataSource::Binance => 100` (`:61`), dispatch (`:101`) | `src/service/watchlist_quotes/provider.rs` |
| Engine `ALL_SOURCES: [DataSource; 15]` | `src/service/watchlist_quotes/engine.rs:~762` |
| Pine tests for `resolve_symbol` | `src/host/pine/mod.rs:~420-435` |
| Lists naming the crypto sources that the compiler will NOT flag (wildcard arms or arrays): `src/model/portfolio/csv.rs:106`, `src/ui/portfolio/asset_picker.rs:30`, `src/pine_studio/preview/market_picker.rs:31`, `src/pine_studio/preview/mod.rs:67`, `src/ui/alert/script_list.rs:60`, `src/ui/chart/picker_kit/artwork.rs:33, :82`, `src/ui/kit/ticker_icon.rs:25`, `src/service/image/icon.rs:202`, `src/model/watchlist/quote.rs:26, :178, :197`, `src/model/watchlist/text.rs:253`, `src/ui/watchlist/rows.rs:53`, `src/workspace/chart/mod.rs:216`, `src/service/market/candles.rs:106, :143`, `src/service/market/search_rank.rs:103`, `src/model/market/instrument.rs:47, :108`, `src/model/market/source.rs:257, :275` | `rg -n "DataSource::Mexc\b" src` lists them all |
| Unreleased fragment `changes/crypto-perpetuals.md` (TradingView perps, not in `v0.6.0-rc.34`) | `changes/` |
| `docs/agent-guides/mcp.md` names no sources: no edit there | grep, no hits |

## Decisions

- **D1** New `DataSource::BinanceUsdm`, appended at the END of the enum. Reason: the disabled mask is
  `1 << (self as u32)`, so existing ids and saved masks keep their bits.
- **D2** Display "Binance Futures", watchlist slug `BINANCEUSDM`, stored id `binance_usdm` (serde
  snake_case), MCP id `binanceusdm` (`McpSource` lowercase). Reason: each follows the rule its table
  already uses; "Binance Futures" is what Binance calls the product in its own app.
- **D3** Symbols are Binance's own names (`BTCUSDT`); key `BINANCEUSDM:BTCUSDT`. Reason: the same
  `api_symbol` path as spot; the source, not the symbol, tells spot from perp.
- **D4** Picker kind column reads "Perpetual" through `model::market::derivative::of`, extended for
  this source; "Binance Futures" shows wherever `display_name` shows. Reason: one place decides the
  kind, and the TradingView rows already say "Perpetual" that way.
- **D5** Picker lists Binance Futures right after Binance (`PROVIDERS` and `ALL`). TradingView
  `BINANCE:*.P` rows stay, no dedupe; typed `BINANCE:X.P` still routes to TradingView. Reason: the
  user picked Option A, TradingView stays the fallback where `fapi` is blocked.
- **D6** Perpetuals only: `contractType == "PERPETUAL"` and `status == "TRADING"`. Reason: dated
  quarterlies need expiry handling the app has no model for.
- **D7** `src/service/market/binance.rs` takes an endpoint set (spot `/api/v3`, futures `/fapi/v1`);
  no copied download, paging or parse code. Reason: identical row shapes; one fix serves both.
- **D8** 1000 candles a request, same `cache::policy` arm as Binance. Reason: weight 5 per page
  keeps 8 parallel pages at 40 of the 2400/min budget.
- **D9** Live: `wss://fstream.binance.com/market/stream?streams=...`, at most 200 streams per
  connection; an `#[ignore]` live test checks the path; fall back to `/stream` if refused. Reason:
  Binance's documented split; the app already uses `/market/` for `aggTrade` and `forceOrder`.
- **D10** Watchlist prices: one REST `/fapi/v1/ticker/24hr` call (all markets) filtered locally.
  Reason: same shape as MEXC's proven path; weight 40 per refresh, no socket to keep.
- **D11** Errors: HTTP 451/403 on charts and search read "Binance Futures is not available from your
  location. TradingView lists BINANCE:<X>.P." Watchlist: 403/451 back off the whole source via
  `provider::classify_status`; a 400 is `Failed` too, NOT `Rejected` (the all-markets ticker call sends
  no symbol, so `Rejected` would make the engine bisect the batch and repeat the weight-40 call).
  Reason: a geo-block never heals on retry.
- **D12** Market-flow panel: taker flow follows a perp chart (fstream `aggTrade` exists); the order
  book (DOM) stays off for perps. Reason: taker flow is per asset and already sums the perp venue;
  `depth` only models spot books.
- **D13** Pine `request.security("BINANCE:X.P", ...)` resolves to Binance Futures `X`;
  `BINANCEUSDM:X` also works. Reason: TradingView scripts name perps that way.
- **D14** Settings: its own enable switch next to Binance (disabled-sources mask). Excluded from the
  portfolio asset picker and CSV import. Reason: a perp is not a holding.
- **D15** Reuse `assets/source_logos/binance.svg`; no new crates; tests use recorded JSON fixtures,
  live tests are `#[ignore]` only. Reason: supply-chain rules and offline CI.
- **D16** Changelog: NO new fragment. Edit the one line of the unreleased `changes/crypto-perpetuals.md`
  (same feature) to: `new: Crypto perpetual swaps and futures (for example BINANCE:BTCUSDT.P) can be
  searched in the Crypto tab and charted with live updates, Binance's straight from Binance ("Binance
  Futures"), the rest through TradingView.` Reason: one change, one fragment (see R8).
- **D17** Pine fallback: when BinanceUsdm answers a Pine `BINANCE:X.P` request with 451/403, retry the
  same request through TradingView `BINANCE:X.P`. Reason: a geo-blocked user keeps the data they had.
- **D18** Paper trading: `supports_paper_trading` (`src/workspace/trade/paper.rs:129`) also excludes
  `BinanceUsdm`. Reason: spot-style fills ignore leverage and funding.

## Packets

Order: P1 → P2 → (P3 ∥ P4 ∥ P5) → P6 → P7. P3, P4 and P5 touch disjoint files except
`src/model/market/source.rs` (P3 only: `CANDLE_STREAMS`) and `docs/` (P6 only). Run them as three
helpers only if each commits before the next starts a build in the same worktree; otherwise run them
in sequence. Every packet ends with the crate compiling, its check green and one commit (message in
the packet). Each helper reads this plan's Context, Decisions and its own packet only; line numbers
are approximate, the quoted anchor text decides. Required reading for every helper: `AGENTS.md`,
`docs/agent-guides/core.md`, `docs/agent-guides/market-data.md`, plus the guide its packet names.

Finding every place a new source must appear: `cargo check --all-targets 2>&1 | grep -A6 E0004`
lists the exhaustive matches; `rg -n "DataSource::Mexc" src` lists the rest (the Extra anchors table
says which packet owns each). MEXC commit `f1d54ac3` (`git show f1d54ac3 -- <file>`) shows the shape
of each edit.

### P1: model (enum, ids, slug, kind, mask)

Files and anchors:
- `src/model/market/source.rs`: enum (`:8-24`), `ALL` (`:62-78`), `display_name`, `watchlist_slug`,
  `provides_volume`, `display_symbol`, `base_asset`, `quote_asset` (`:113-296`), tests (`:354, :374`).
- `src/model/market/instrument.rs:47, :108` (`api_symbol`, `normalized`).
- `src/model/market/venue.rs` test table `:65-79`.
- `src/model/market/derivative.rs:71-86` (`of`), tests `:~105-160`.
- `src/model/market/natives/mod.rs:210-275` (`natives`, `serves`, `supports_older_history`) and
  `natives/tests.rs`.
- `src/ui/settings/data_sources.rs:11-21` (`GROUPS`, "Crypto exchanges").
- `src/mcp/market/mod.rs:80-95` (`source_id`), `src/host/mcp/chart.rs:235-252` (`source_slug`):
  the compiler-forced arms only; the `McpSource` variant is P5.
- `src/service/mod.rs:~235` (`for_source`): compiler-forced; temporary arm (step 7).
- Every other arm `cargo check --all-targets` demands (E0004), in any file: P1 leaves the crate
  compiling. Where the arm is a plain value (a name, a list membership), write the final value from
  the Decisions. Where it needs code a later packet writes (a dispatch to a fetcher or socket that
  does not exist yet), join the arm that already answers "unsupported" or "none" for other sources
  and mark it `TODO(Pn)` naming the owning packet; that packet removes the marker.

Steps:
1. Append `BinanceUsdm` as the LAST variant (after `Yahoo`), doc comment "Binance's USDⓈ-M
   perpetual futures (`fapi.binance.com`)". Extend the enum's doc comment: `BTCUSDT` on Binance and
   on Binance Futures are two markets.
2. `ALL: [DataSource; 16]` with `BinanceUsdm` second, right after `Binance` (Settings order, D5).
   Tests asserting 15 become 16 (`:354, :374`).
3. Arms: `display_name` "Binance Futures"; `watchlist_slug` "BINANCEUSDM"; `provides_volume` true;
   `display_symbol`, `base_asset`, `quote_asset`: join the `Self::Binance | Self::Bybit` arms
   (`:257, :275`). `instrument.rs:47, :108`: join the Binance arms.
4. `natives`: `Self::Binance | Self::BinanceUsdm => &BINANCE`; join the `true` groups of `serves`
   and `supports_older_history`.
5. `derivative::of`: first statement `if source == DataSource::BinanceUsdm { return
   Some(Derivative::Perpetual); }` (before the TradingView check; a native hit's `full_symbol` has no
   `EXCHANGE:` prefix). Update its doc comment. Keep the test at `:150` (`of(Binance, "BTCUSDT.P")`
   is `None`); add `of(BinanceUsdm, "BTCUSDT") == Some(Perpetual)`.
6. `GROUPS`: `DataSource::BinanceUsdm` right after `DataSource::Binance` in "Crypto exchanges".
7. `service/mod.rs::for_source`: `DataSource::BinanceUsdm => &market::binance::BINANCE, // TODO(P2):
   futures endpoint set` so the crate compiles; P2 replaces it.
8. `source_id` (`mcp/market/mod.rs`) and `source_slug` (`host/mcp/chart.rs`): `"binanceusdm"`.
9. `venue.rs` test table: add `("BINANCEUSDM", DataSource::BinanceUsdm)`.
10. Tests in `source.rs`: serde round-trip `"binance_usdm"`; `BinanceUsdm as u32 == 15` (the mask
    bit fits a `u32`, earlier bits unchanged); `display_name`, `watchlist_slug`,
    `base_asset("BTCUSDT") == "BTC"`; switching it off leaves `Binance.is_enabled()` true.

Must NOT: reorder existing variants; add the source to `CANDLE_STREAMS`, `QUOTE_STREAMS`, the
picker's `PROVIDERS`, or the portfolio/CSV lists (later packets, or excluded by D14).

Check: `cargo check --all-targets && cargo test --lib model::market && cargo test --lib ui::settings && cargo test --lib`
Done: check green; `rg -c BinanceUsdm src` totals at least 15; `rg -n "TODO.P[2-5]" src` lists only
the placeholders step 7 and the E0004 rule created (named in the commit body).
Commit: `Add the Binance Futures data source to the model`.

### P2: REST provider (endpoint set, catalog, cache, errors, classify_status)

Files and anchors:
- `src/service/market/binance.rs` (~330 lines with tests; read in chunks): `BASE_URL` `:9`,
  `pub struct Binance` / `pub const BINANCE` `:11-13`, `MAX_PER_REQUEST` `:16`, `impl MarketSource`
  `:18-117`, `CATALOG` `:143`, `download_pairs` `:150-157`, `parse_pairs` `:159`, `parse_klines`
  `:178`, tests `:210-330`.
- `src/service/mod.rs:~235` (`for_source`: remove the `TODO(P2)`).
- `src/service/cache/mod.rs:44` (`policy`); `src/service/cache/control.rs` (MEXC added one line there).
- `src/service/market/candles.rs:106, :143` (source lists); `src/service/market/search_rank.rs:103`.
- `src/service/market/error.rs:11-12`, `src/service/net/http.rs:63-65` (`Error::Status(u16)`).
- `src/service/watchlist_quotes/provider.rs:144-170` (`classify_status`), its tests `:~1073`.

Steps:
1. Give the provider an endpoint set: a `struct Endpoints` holding the klines URL, the
   exchangeInfo URL, a `&'static Catalog<Pair>`, the `DataSource` its hits carry and a
   `perpetual_only` flag. `pub struct Binance` gets one field pointing at it. `BINANCE`
   keeps its name but becomes `pub static` (a const cannot hold `&'static Catalog`: `Catalog<T>` holds
   Mutexes, `src/service/market/catalog.rs:29-34`; `for_source`'s `&market::binance::BINANCE` still works) and today's spot values (`https://api.binance.com/api/v3/...`,
   `catalog_binance`). Add `pub static BINANCE_USDM`: `https://fapi.binance.com/fapi/v1/klines`,
   `https://fapi.binance.com/fapi/v1/exchangeInfo`, a second
   `static CATALOG_USDM: Catalog<Pair> = Catalog::new("catalog_binance_usdm")`, source
   `BinanceUsdm`, `perpetual_only: true`. Request, paging and parse code stays single (D7).
2. `parse_pairs`: when `perpetual_only`, keep a symbol only if `contractType == "PERPETUAL"` and
   `status == "TRADING"`; spot keeps today's filter.
3. Paging unchanged for both: `MAX_PER_REQUEST = 1000`, 8 parallel pages (D8).
4. Geo-block (D11): on the futures endpoint set only, turn
   `ProviderError::Network(http::Error::Status(451 | 403))` from klines or exchangeInfo into the
   message `Binance Futures is not available from your location. TradingView lists BINANCE:<X>.P.`
   (`<X>` = requested symbol; for search, the uppercased query, or `BINANCE:BTCUSDT.P` as the example
   when the query is empty). Throttle: after the first 451/403 in a session, mark the futures source
   unavailable (a static flag cleared by `clear_catalog()`), so later search keystrokes skip it silently
   and the message shows once per session. Use the `ProviderError` variant that already carries user text (read
   `error.rs`); add a variant only if none does.
5. `for_source`: `DataSource::BinanceUsdm => &market::binance::BINANCE_USDM`.
6. `cache::policy`: add `DataSource::BinanceUsdm` to the Binance/Bybit/Gate/Mexc arm (`:44`).
   `cache/control.rs:52` already calls `binance::clear_catalog()` (`binance.rs:147`): make that function
   also clear `CATALOG_USDM`; no edit to `control.rs`. Add the source to the `candles.rs` lists (`:106`,
   and the test import `:143` if a test fetches each source; live ones stay `#[ignore]`) and
   `search_rank.rs:103` (`Some("USDT")`).
7. `classify_status` (`provider.rs:144`): do NOT add `BinanceUsdm` to the `(Binance | Alpaca, 400)` =>
   `Rejected` arm. The all-markets ticker call sends no symbol; `Rejected` makes the engine bisect the
   batch (`engine.rs` ~862) and each probe repeats the weight-40 call. A 400 falls through to `Failed`. New arm `(DataSource::BinanceUsdm, 403 | 451)` gives
   `QuoteFailure::Failed("Binance Futures refused the request (HTTP <code>): it is not available in
   every country")`, written like the MEXC arm.
8. Tests, recorded JSON as `const &str` in the test module: exchangeInfo with one
   `PERPETUAL`/`TRADING`, one `CURRENT_QUARTER`/`TRADING`, one `PERPETUAL`/`SETTLING` keeps only the
   first; a futures kline body parses through the shared parser; `BINANCE_USDM` URLs start with
   `https://fapi.binance.com/fapi/v1/`; a 451 maps to the geo-block text naming
   `BINANCE:BTCUSDT.P`; `classify_status(BinanceUsdm, 451)`, `403` and `400` are all `Failed`
   (never `Rejected`); spot's existing tests still pass untouched. One `#[ignore]` live test fetching ten
   `1h` candles of `BTCUSDT` from futures.

Must NOT: copy fetch, paging or parsing into a new file; change spot URLs or behaviour; add a crate.

Check: `cargo test --lib service::market::binance && cargo test --lib service::watchlist_quotes::provider && cargo test --lib service::cache`
Done: check green; `rg -F "TODO(P2)" src` prints nothing; `rg -F "fapi.binance.com/fapi/v1" src/service/market/binance.rs` hits.
Commit: `Serve Binance Futures candles and search from the Binance provider`.

### P3: live candles (fstream combined kline stream)

Extra reading: the "Live data" part of `docs/agent-guides/market-data.md` (`:~150-165`).

Files and anchors:
- `src/service/market/live/binance.rs:8-56` (`HOST`, `session`, `parse_kline`) and its tests.
- `src/service/market/live/mod.rs:98-126` (`LiveFeed::connect` per-source match, `shared` helper).
- `src/model/market/source.rs:~163` (`CANDLE_STREAMS: [_; 7]`) and the test that counts it.
- `src/workspace/chart/live.rs` (MEXC commit added tests at `:~260-280`: mirror one).

Steps:
1. In `live/binance.rs` add `const FUTURES_HOST: &str = "fstream.binance.com";`,
   `const FUTURES_PATH: &str = "/market/stream";` and `const MAX_FUTURES_STREAMS: usize = 200;`.
   Refactor `session` into a private builder taking host and path; keep `pub(super) fn session`
   (spot, unchanged URL `wss://stream.binance.com/stream?streams=...`) and add
   `pub(super) fn futures_sessions(symbols: &[String], base: Timeframe) -> Vec<Session>` that
   chunks `symbols` by 200 and builds one `Session` per chunk on
   `wss://fstream.binance.com/market/stream?streams=<lowercase>@kline_<interval>/...`.
   `parse_kline` is shared: the futures message has spot's shape (D9).
2. `LiveFeed::connect`: `DataSource::BinanceUsdm => shared(binance::futures_sessions(&names, base),
   text_parser(binance::parse_kline))`.
3. `CANDLE_STREAMS`: add `DataSource::BinanceUsdm` (array length 8), fix the counting test.
4. Tests: the futures URL for `["BTCUSDT","ETHUSDT"]` at `1m` is exactly
   `wss://fstream.binance.com/market/stream?streams=btcusdt@kline_1m/ethusdt@kline_1m`, host
   `fstream.binance.com`; 450 symbols give 3 sessions of 200/200/50; a recorded futures kline
   message (`{"stream":"btcusdt@kline_1m","data":{"e":"kline",...,"k":{...}}}`) parses to the
   expected `Kline`; spot URL test unchanged.
5. One `#[ignore]` live test: connect a futures session for `BTCUSDT@kline_1m` and require one
   parsed kline within 15 s. The helper runs it once
   (`cargo test --lib live::binance -- --ignored --nocapture`). If the server refuses
   `/market/stream` (handshake error or no message), switch `FUTURES_PATH` to `/stream`, re-run,
   and write the finding into the P6 note for `market-data.md`. If both fail (geo-block from the
   helper's network), keep `/market/stream`, say so in the packet report, and leave the live test
   for P7's user check.

Must NOT: change the spot host, path or message parsing; add a quote socket for this source
(`QUOTE_STREAMS` stays 5; watchlist prices are REST, D10).

Check: `cargo test --lib service::market::live && cargo test --lib model::market::source && cargo test --lib workspace::chart::live`
Done: check green; `rg -F "TODO(P3)" src` prints nothing; ignored live test result (pass, fallback used, or blocked) stated in the commit
body. Commit: `Stream live Binance Futures candles`.

### P4: watchlist prices (one REST ticker call)

Files and anchors (`src/service/watchlist_quotes/provider.rs` is large: read by anchor):
- `chunk_size` `:58-70`; dispatch `:96-112`; `binance_url` `:178-185`; `fn binance` `:187`;
  `fn mexc` `:196` (the all-markets template); MEXC parser doc `:~482`; tests `:1028, :1069, :1271`.
- `src/service/watchlist_quotes/engine.rs:~762` (`ALL_SOURCES: [DataSource; 15]`).
- `src/model/watchlist/quote.rs:18-30` (`for_source`: `Rolling24h` arm), `:~178`, `:~197`
  (`maximum_age_secs` and the list after it).
- `src/model/watchlist/text.rs:~253` (import parse arm `Binance | Bybit | Mexc`).
- `src/ui/watchlist/rows.rs:~53` (`icon_base_symbol` arm).

Steps:
1. `const BINANCE_USDM_TICKER: &str = "https://fapi.binance.com/fapi/v1/ticker/24hr";`
   `chunk_size`: `DataSource::BinanceUsdm => 2_000` with the "one call answers every market" comment.
2. `fn binance_usdm(requests)`: one GET without a symbol (weight 40), parse the array with
   `symbol`, `lastPrice`, `openPrice`, `priceChangePercent`, `volume`, `quoteVolume`, `closeTime`
   into `SourceQuote` exactly as the MEXC parser does (open = 24 h reference, rolling 24 h). Reuse
   the MEXC/Binance number helpers; a requested symbol missing from the answer is left out (the
   engine marks it), not an error.
3. Dispatch: `DataSource::BinanceUsdm => binance_usdm(requests).map(Outcome::from_quotes)`.
   HTTP statuses go through `get(...)` and therefore `classify_status` (P2 arms: 403/451 back the source off;
   400 is `Failed`, never `Rejected`).
4. `engine.rs` `ALL_SOURCES`: add it after `Binance` (length 16).
5. `quote.rs`: add to the `Rolling24h` arm and to the crypto lists at `:~178, :~197`.
   `text.rs:~253`: add to the `Binance | Bybit | Mexc` arm so `BINANCEUSDM:BTCUSDT` imports.
   `rows.rs:~53`: add to the `Binance | Bybit | Mexc` arm (icon of `BTCUSDT` is `btc`).
6. Tests with a recorded three-market answer: the requested two come back with price, 24 h change
   and volumes; a symbol absent from the answer is absent from the result; an `[]` answer gives no
   quotes and no error; a `{"code":-1121,...}` error object is a failure; `BINANCEUSDM:BTCUSDT`
   parses in watchlist text import; `icon_base_symbol` of a Binance Futures `ETHUSDT` is `eth`;
   `engine::source_of("BINANCEUSDM:BTCUSDT") == BinanceUsdm`.

Must NOT: open a ticker socket; touch the spot Binance ticker (`binance_url`).

Check: `cargo test --lib service::watchlist_quotes && cargo test --lib model::watchlist && cargo test --lib ui::watchlist`
Done: check green; `rg -F "TODO(P4)" src` prints nothing; `rg -F "fapi/v1/ticker/24hr" src` hits once
outside tests.
Commit: `Show Binance Futures prices in watchlists`.

### P5: picker, Pine, MCP, taker-flow routing and the remaining lists

Extra reading: `docs/symbol-picker.md`, `docs/market-flow.md`, `docs/agent-guides/mcp.md`,
`docs/agent-guides/pine.md` (request.security part).

Files and anchors:
- `src/ui/chart/symbol_picker/search.rs`: `PROVIDERS: [DataSource; 12]` `:28-41`; `Scope::lists`
  `:~87-96` (Crypto = `PROVIDERS` minus stock sources: no edit expected); `Scope::keeps` `:105-115`
  (no edit); `result_kind` / `result_trading_kind` `:192-206` (already route through
  `derivative::of`); `trading_kind` `:209-220`.
- `src/ui/chart/symbol_picker/lookup.rs:~67-92` (`Lookup::contract`: typed `VENUE:SYMBOL.P` stays
  TradingView, no code change; tests only).
- `src/host/pine/mod.rs:151-179` (`resolve_symbol`, `source_for_slug`), tests `:~420-435`.
- `src/mcp/tools.rs:149-180` (`McpSource`, `rename_all = "lowercase"`, `From`/match to
  `DataSource` at `:~172`); `src/mcp/market/tools.rs:~55-70` (`ALL_SOURCES: [McpSource; 12]`).
- `src/model/taker_flow/mod.rs:38-56` (`asset_of`).
- `src/model/depth/market.rs:16-29` (no code change; one test).
- Lists (add `DataSource::BinanceUsdm` beside `DataSource::Binance` or `Mexc`, as MEXC's commit did):
  `src/service/image/icon.rs:~202`, `src/ui/kit/ticker_icon.rs:~25`,
  `src/ui/chart/picker_kit/artwork.rs:~33, :~82`, `src/pine_studio/preview/market_picker.rs:~31`,
  `src/pine_studio/preview/mod.rs:~67`, `src/ui/alert/script_list.rs:~60`,
  `src/ui/kit/source_logo.rs:9` (reuse `binance.svg`; join the Binance arm) and
  `src/workspace/chart/mod.rs:~216` (`picker_query`) if P1 did not already have to.
- Exclusions (D14, do NOT add): `src/model/portfolio/csv.rs:~106`, `src/ui/portfolio/asset_picker.rs:~30`.

Steps:
1. `PROVIDERS: [DataSource; 13]` with `DataSource::BinanceUsdm` right after `DataSource::Binance`
   (D5). `trading_kind`: `DataSource::BinanceUsdm => "Perpetual"` (the source alone says it).
   `market_kind` stays "Crypto" via `_`. No dedupe against TradingView `BINANCE:*.P` rows.
2. Pine `resolve_symbol`: when the prefix resolves to `Binance` and the rest ends with `.P`
   (case-insensitive, non-empty stem), return `(DataSource::BinanceUsdm, stem)`; `source_for_slug`:
   `"BINANCEUSDM" => Some(DataSource::BinanceUsdm)`. A bare symbol still defaults to spot Binance.
   Update the doc comment.
3. MCP: add `McpSource::Binanceusdm` (serializes `binanceusdm`, D2) mapping to
   `DataSource::BinanceUsdm`; add it to `ALL_SOURCES` after `Binance` (length 13). Update any MCP
   tool description string or schema enum text that lists the source ids (grep `"mexc"` in
   `src/mcp/`).
4. `asset_of`: add `BinanceUsdm` to the gate and to the `Binance | Bybit` one-letter-stem rule, so a
   perp chart feeds the asset's taker flow (D12). Order book: nothing; `market_of` stays spot.
5. The lists above: add the source where MEXC's commit added MEXC; artwork and icons resolve
   `BTCUSDT` to the `btc` asset like spot Binance.
6. Pine fallback (D17): in `src/host/pine/mod.rs` `series` (`:93`) and `intrabars` (`:63`), when the
   fetch from `BinanceUsdm` fails with 451/403, retry once through `DataSource::TradingView` with the
   symbol `BINANCE:<stem>.P` (read how the TradingView source names perps; verify by grep).
   Paper trading (D18): `supports_paper_trading` (`src/workspace/trade/paper.rs:129`) returns false for
   `BinanceUsdm` as well as `CoinMarketCap`.
   Tests: picker `PROVIDERS[1] == BinanceUsdm`; a 451 from BinanceUsdm retries via TradingView
   `BINANCE:BTCUSDT.P` and a 200 does not; `supports_paper_trading(BinanceUsdm)` is false and
   `supports_paper_trading(Binance)` true; `result_kind` of a native `BTCUSDT` hit on
   BinanceUsdm is "Perpetual" and its `display_name` "Binance Futures"; TradingView
   `BINANCE:BTCUSDT.P` still kept in the Crypto tab; `Lookup` of typed `BINANCE:BTCUSDT.P` still
   goes to TradingView and typed `BINANCEUSDM:BTCUSDT` to Binance Futures; Pine
   `resolve_symbol("BINANCE:BTCUSDT.P") == Some((BinanceUsdm, "BTCUSDT"))`,
   `resolve_symbol("binance:ethusdt.p")` likewise, `resolve_symbol("BINANCE:BTCUSDT")` stays spot;
   MCP `"binanceusdm"` deserializes to the new variant and back; `asset_of(BinanceUsdm, "BTCUSDT")
   == Some("BTC")`, `asset_of(BinanceUsdm, "1000PEPEUSDT") == Some("1000PEPE")`;
   `depth::market_of(BinanceUsdm, "BTCUSDT")` is `None`; the CSV import and asset-picker source lists
   do not contain it.

Must NOT: hide or merge TradingView perp rows; route typed `BINANCE:X.P` away from TradingView in the
picker; enable the order book for perps; add the source to portfolio lists.

Check: `cargo test --lib ui::chart::symbol_picker && cargo test --lib host::pine && cargo test --lib mcp && cargo test --lib model::taker_flow && cargo test --lib model::depth && cargo test --lib model::portfolio`
Done: check green; `rg -F "TODO(P5)" src` prints nothing; `rg -n "DataSource::Mexc" src` and
`rg -n "DataSource::BinanceUsdm" src` agree file by file except mexc.rs, live/mexc.rs, Mexc-only arms
(e.g. `classify_status`), the D14 exclusions and P4/P3 files.
Commit: `List Binance Futures in the picker, Pine, MCP and taker flow`.

### P6: docs and changelog

Extra reading: `docs/agent-guides/releases-updates.md` (release notes part), `changes/README.md`.

Files and anchors:
- `docs/agent-guides/market-data.md`: provider table (MEXC row `:~84`: add a Binance Futures row
  after the Binance row), "Older history" list `:~116`, live data paragraph `:~157`.
- `docs/symbol-picker.md`: provider lists `:~24, :~105, :~117, :~142`, ranking order `:~155-156`;
  add one paragraph: Binance Futures rows read "Perpetual", TradingView `BINANCE:*.P` rows stay,
  typed `BINANCE:X.P` goes to TradingView.
- `docs/market-flow.md`: Taker flow `:~62` (a Binance Futures chart feeds its asset's flow), Order
  book `:~97-101` (stays spot only: "a Binance Futures chart shows No order book").
- `docs/chart-navigation.md:~206` (older-history table: Binance Futures row, "Yes, as Binance").
- `docs/architecture/cache.md:~19` (catalog list: add Binance Futures, `catalog_binance_usdm`).
- `docs/source-logos.md:~5` (Binance Futures reuses `binance.svg`).
- `README.md:~33` and `packaging/flatpak/es.nico.degenview.metainfo.xml:~21` (user-facing source
  lists: "Binance (spot and perpetual futures)" wording, text only; no other change in `packaging/`).
- `docs/agent-guides/mcp.md` lists no source ids: no edit (re-check with `rg -i mexc docs/agent-guides/mcp.md docs/mcp-*.md`; edit only if a hit appears).
- `changes/crypto-perpetuals.md` (edit its one line, D16; no new fragment).

Steps:
1. Market-data row (one table row, same columns as MEXC's): "Binance Futures | as Binance |
   USDⓈ-M public API, no key, perpetuals only (`contractType PERPETUAL`, `status TRADING`); same
   provider code as Binance with the `fapi/v1` endpoint set; 1000 candles a request (weight 5);
   `catalog_binance_usdm`; live `wss://fstream.binance.com/market/stream` combined kline streams,
   200 per connection (or `/stream`, per P3's finding); watchlists one `/fapi/v1/ticker/24hr`
   (weight 40); HTTP 451/403 is a geo-block: the message names TradingView's `BINANCE:<X>.P`, the
   watchlist backs the source off; Pine `BINANCE:X.P` and `BINANCEUSDM:X` resolve here; held and
   tail-refreshed when folded (`cache::policy`)".
2. Each other doc: the smallest edit that names Binance Futures where the source lists are.
3. Edit `changes/crypto-perpetuals.md` so it stays exactly one line:
   `new: Crypto perpetual swaps and futures (for example BINANCE:BTCUSDT.P) can be searched in the Crypto tab and charted with live updates, Binance's straight from Binance ("Binance Futures"), the rest through TradingView.`
   Do NOT create `changes/binance-perpetuals.md` (Risk R8).
4. `docs/icloud-sync.md`: add a row to the "Newer versions" table with the P7 step 7 result (R9).

Must NOT: edit `CHANGELOG.md`; restyle docs beyond the source mentions.

Check: `tools/release.sh 0.0.0 --dry-run` is NOT run (it needs a picked version); instead
`cat changes/crypto-perpetuals.md` shows one `new:` line naming Binance Futures, `ls changes/binance-perpetuals.md` fails, the icloud-sync.md row exists, and
`rg -n "Binance Futures" docs README.md packaging changes | wc -l` is at least 8.
Done: every file above mentions Binance Futures (or is confirmed to need none).
Commit: `Document the Binance Futures source`.

### P7: verification

Runs in the worktree after P1-P6 are committed. Agents never launch the app (user memory: ask the
user to open it).

Steps:
1. `cargo fmt --check`
2. `cargo clippy --all-targets --locked` (no new warnings against `main`)
3. `cargo test --locked` (fast suite; the Pine corpus is not affected by this change)
4. `cargo deny check` (expected unchanged: no new crates; `git diff main -- Cargo.toml Cargo.lock`
   is empty)
5. Run the ignored live tests once from the helper's network and report each result:
   `cargo test --lib -- --ignored binance` (futures klines, futures socket). A 451/403 here means a
   blocked network, not a failure; say so.
6. Geo-block check: with the source returning 451 (fixture or blocked network), typing in the picker
   shows the 451 message at most once per session, not on every keystroke, and the source reads as
   unavailable afterwards (P2 step 4 throttle).
7. Saved-data check (R9): `git show v0.5.1:<path>` for the layout decode path (`PersistedChart`,
   `src/model/chart/persisted.rs`) and the watchlist decode path (`InstrumentId`); confirm a row that
   fails to decode is kept and never replaced by a re-saved default. If it would be overwritten, STOP
   and escalate to the user. Record the result for P6's `docs/icloud-sync.md` row.
8. Plan audit: every Decision D1-D18 has code or a test that shows it (list file:line per D);
   `git diff main --stat` touches no file outside this plan's packets; `rg -F "TODO(P" src` is
   empty.
9. Hand to the user for the visual check (they open the app): (a) ⌘K, type `BTCUSDT`: a "Binance
   Futures" row right after Binance's, kind "Perpetual", Binance logo; TradingView
   `BINANCE:BTCUSDT.P` still listed. (b) Open it: candles load at 1m, 1h, 1D; scrolling back loads
   older history. (c) The forming candle moves live within a minute. (d) Add it to a watchlist:
   price and 24 h change show and refresh. (e) Market flow panel: taker flow shows for BTC, order
   book says "No order book". (f) Settings ▸ Data sources: a Binance Futures switch right after
   Binance; switching it off removes its picker rows. (g) Pine: `request.security("BINANCE:BTCUSDT.P",
   "60", close)` plots.

Check: steps 1-4 all exit 0.
Done: green checks, the live-test report, the audit list, and the user's "okay" on step 9.
Commit: none (fixes found here go into the packet they belong to, as a new commit).

### Dependency matrix

| Packet | Needs | Blocks | Size (one Sonnet helper) |
| --- | --- | --- | --- |
| P1 model | none | all | ~25 files, small edits each (compiler-driven) |
| P2 REST provider | P1 | P3, P4, P5 | 1 large refactor (`binance.rs`) + 5 small files |
| P3 live feed | P2 | P6 | 3-4 files |
| P4 watchlist ticker | P2 | P6 | 5 files (`provider.rs` read by anchor) |
| P5 picker, Pine, MCP, taker flow | P2 | P6 | ~14 files, small edits |
| P6 docs + changelog | P3, P4, P5 | P7 | 9 docs + 1 fragment |
| P7 verification | P6 | done | commands + user check |

## Risks

- **R1 `/market/stream` path.** Binance's USDⓈ-M socket split is recent; if the combined kline
  path is refused, live candles silently fail. Mitigation: P3's ignored live test, `/stream`
  fallback, finding recorded in `market-data.md`; P7 step 5 and the user's live-candle check.
- **R2 Geo-block on the developer's or CI network.** `fapi` answers 451 from restricted places, so
  the live tests may not run. Mitigation: all CI tests use recorded fixtures; live tests are
  `#[ignore]`; the user's own check in P7 is the final word.
- **R3 Compiler-forced arms in P1 reach files later packets own.** Mitigation: the `TODO(Pn)` rule in
  P1, each packet's Done greps its marker away, P7 greps all.
- **R4 Missed non-exhaustive lists** (wildcard `_` arms) leave the source invisible in a corner
  (icon, artwork, import). Mitigation: the Extra anchors list from `rg "DataSource::Mexc"`, P5's
  file-by-file comparison.
- **R5 Weight budget.** Spot and futures have separate IP weight pools, but many open perp charts
  paging back at 8 parallel requests of weight 5, plus a weight-40 ticker each watchlist round, could
  approach 2400/min. Mitigation: 1000-candle pages (D8), one ticker call per round (D10), 429 is
  already `RateLimited` in `classify_status`.
- **R6 Duplicate-looking rows.** Picker shows both "Binance Futures BTCUSDT Perpetual" and
  TradingView "BINANCE:BTCUSDT.P Perpetual". Accepted by D5; the venue column tells them apart.
- **R7 Pine semantics change.** `BINANCE:X.P` in `request.security` used to fail or fall back;
  now it returns native data. Scripts that ran before keep running; the values may now exist where
  they were `na`. This touches Pine runtime resolution: per AGENTS.md "Choosing the release type" it
  ships as a release candidate first.
- **R8 Changelog overlap.** `changes/crypto-perpetuals.md` (TradingView perps) is unreleased and covers
  the same feature, so its one line is edited (D16); no second fragment. Check with
  `tools/release.sh <v> --dry-run` before release.
- **R9 Saved data.** A new enum value written to SQLite, layouts or iCloud records cannot be read by
  an older app version (serde unknown variant; `PersistedChart.source`, `src/model/chart/persisted.rs:17`,
  and `InstrumentId.source`, `src/model/.../instrument.rs:8`, decode strictly). Ship as a release
  candidate first (MINOR rc), like MEXC (RCs from rc.30). Mitigation: P7 step 7 checks v0.5.1 keeps
  undecodable rows; P6 records the result in `docs/icloud-sync.md`; note it in the PR description.
- **R10 The current checkout holds unrelated uncommitted Pine work.** Mitigation: separate worktree
  from `main` (Branch and worktree), never touch the original checkout.

## Out of scope

- Dated quarterly futures (`CURRENT_QUARTER`, `NEXT_QUARTER`) and COIN-M (`dapi`) contracts.
- Funding rate, open interest, mark/index price series, liquidation price lines.
- An order book (DOM) for perps; perp liquidations beyond what the market-flow panel already shows.
- Live trading or paper trading specific to perps (leverage, margin).
- Deduplicating or hiding TradingView `BINANCE:*.P` rows; routing typed `BINANCE:X.P` in the picker.
- A ticker WebSocket for watchlist prices.
- Portfolio holdings, CSV import, alerts specific to perps beyond what any source gets.
- A new logo asset; any new crate.
- Other exchanges' perpetuals (Bybit linear, OKX swaps) natively.

## Open questions (default applied)

- **Name**: "Binance Futures" vs "Binance Perps" vs "Binance USDⓈ-M". Default: **Binance
  Futures** (Binance's own product name; ids stay `binance_usdm` / `BINANCEUSDM` / `binanceusdm`,
  so renaming the label later is one string in `display_name`).
