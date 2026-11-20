# Plan: regular vs extended trading session

Start-of-session prompt: "Read AGENTS.md, then implement docs/plans/session-regular-extended.md,
phase by phase. Stop after each phase and report."

## Goal

A chart of a stock can show **Regular** hours only or **Extended** hours (pre-market, regular,
after-hours), like TradingView's "Session" setting. First for TradingView and Yahoo as sources.
Extended bars are shaded or tinted so they can be told apart.

## Facts already known (checked in the code, 2026-11-19)

- TradingView: `src/service/market/tradingview/client.rs` `opening_frames` sends
  `resolve_symbol` with `{"adjustment","backadjustment","symbol"}`. No `session` key, so the
  server gives regular hours. `Series` (same file, ~line 32) has `symbol`, `resolution`,
  `adjustment`. `series()` in `tradingview/mod.rs` builds it.
- Yahoo: `src/service/market/yahoo/mod.rs:144` has `includePrePost=false` in the URL.
- Alpaca: stock bars; extended hours come with the feed; not yet checked.
- `Kline` (`src/model/market/kline.rs`) has no session field and is built in about 115 files.
  Do **not** add a field to it. Use a side table (see Phase 2).
- Chart time zone setting already exists (`ChartCanvas.scales.time_zone`, see
  `docs/chart-canvas.md`). Session boundaries must be shown in the exchange's zone or the chart's.

## Research paths (do these first, write answers into this file)

1. **TradingView wire format.** Open a TradingView chart in a browser, DevTools > Network > WS.
   Switch Session to Extended. Copy the `resolve_symbol` frame. Expect `"session":"extended"`
   (regular = `"regular"`). Also record: does the `symbol_resolved` reply list `subsessions`
   (ids like `regular`, `premarket`, `postmarket`) and `session_display`? Does each bar carry
   a session id, or only a time?
2. **Yahoo.** Fetch `...&includePrePost=true` for AAPL 5m. Read `meta.currentTradingPeriod`
   (`pre`, `regular`, `post` with start and end) and `meta.tradingPeriods`. Check that 1D+ bars
   are unchanged with the flag on.
3. **Alpaca.** Does the bars endpoint return pre/post bars for the feed in use? Which feed
   (`iex` or `sip`) and any key tier limit.
4. **Which instruments have sessions.** Crypto and FX do not. Futures have their own
   sessions. Decide: show the switch only when the source reports sessions for the symbol.
5. **Aggregation.** 4h, 1D, 1W, 1M bars built from extended data: TradingView keeps daily bars
   as regular-session OHLC even in extended mode. Confirm and copy that rule.
6. **Live updates.** TradingView source polls every 15 s (docs/agent-guides/market-data.md).
   Confirm the forming bar keeps its session after a poll.
7. **Pine.** `session.ispremarket`, `session.ismarket`, `session.ispostmarket`,
   `session.isfirstbar`, `syminfo.session`: what does the Pine runtime return today
   (`src/pine/`)? Extended data changes script results. Check what `corpus` tests assume.

## Research answers (2026-11-19)

V = verified (code read or live fetch), I = inferred, open = needs a live check.

1. **TradingView wire.** V (Mathieu2301/TradingView-API @2740ed9, `src/chart/chart-session.ts:185-215`,
   `types.ts:89,101-131`): `resolve_symbol` JSON takes `"session":"regular"|"extended"`; leaving the key
   out means regular. `symbol_resolved` has `timezone`, `session`, `session_display`, `subsession_id`,
   `subsessions[{id, description, session, "session-display", ...}]`, `has_extended_hours`.
   I: bars carry no session id (`[time,o,h,l,c,v]` only). Open: real subsession ids and session string
   format; a live capture.
   Repo: `Series` `tradingview/client.rs:32-37`, frame `client.rs:109-113`, `series()` `tradingview/mod.rs:54-61`.
   The live socket also builds a series: `service/market/live/tradingview.rs:57-62` (add the key there too;
   resubscribe when the mode changes). Test builder `tradingview/tests.rs:325`.
2. **Yahoo.** V (live curl, AAPL): `meta.currentTradingPeriod = {pre, regular, post}`, each
   `{timezone, start, end, gmtoffset}` in epoch seconds (04:00-09:30, 09:30-16:00, 16:00-20:00 ET).
   `meta.tradingPeriods = {pre:[[p]...], regular:[...], post:[...]}`, one entry per day. 5m/2d with the
   flag: 336 bars. 1d bars are identical with the flag on and off. URL: `yahoo/mod.rs:135-144` (`fetch_window`).
3. **Alpaca.** V: repo hardcodes `feed=iex` (`service/market/alpaca.rs:26,222`). Free plan is IEX only; SIP
   needs a paid plan. No session parameter. I: intraday bars include pre/post trades (thin on IEX).
   Out of scope for the first version.
4. **Which instruments.** V: no instrument-type metadata in the model (`model/market/instrument.rs`).
   Gate the switch on the source (TradingView, Yahoo) plus what the source reports: TradingView
   `has_extended_hours`/`subsessions`, Yahoo `currentTradingPeriod.pre` present.
5. **Daily bars.** Yahoo V: unchanged. TradingView open (no browser); I: regular OHLC. Rule stays:
   1D and above always request regular.
6. **Live updates.** V: TradingView now has a live WebSocket (`live/tradingview.rs:56-75`), not a 15 s poll;
   `docs/agent-guides/market-data.md:90` is stale. Yahoo still polls 15 s. Derive-at-draw makes the
   forming bar's session a non-issue.
7. **Pine.** V: session windows already exist: `MarketSessions` in `src/pine/time/trading_session.rs:103-180`
   (`for_kind`, `is_regular`, `is_premarket`, `is_postmarket`, `starts_/ends_regular_session`). Stock =
   America/New_York, 0930-1600 regular, 0400-0930 pre, 1600-2000 post, Mon-Fri; any other kind = 24x7 UTC.
   Used by `pine/builtins/market_values.rs:68-134`, `pine/runtime/session/build.rs:210`,
   `model/session_stats/mod.rs:38`. `syminfo.session` is always `"session.regular"` (`market_values.rs:55`).
   `SymbolInfo` (`pine/compiler/program.rs:154-164`) has no session field. Tests:
   `pine/tests/language.rs:1805-1900` (four session tests, one asserts `"session.regular"`). Corpus is not
   present locally (`.pine-corpus/` missing). Anchored VWAP and volume profile do not reset per session
   (`docs/forecast-tools.md:44,143-150`); `ta.vwap` reset logic not read yet.
8. **Cache.** V: the candle cache is in memory only, key `"{source:?}:{symbol}:{timeframe}"`
   (`service/cache/mod.rs:74`). TradingView and Yahoo are not cached (`cache::policy` :39-54). No disk
   candle table. Add `:extended` to the key only for Extended, so Regular keys stay the same.
9. **Provider API.** V: no request struct. `MarketSource::fetch_klines` / `fetch_klines_range`
   (`service/mod.rs:149-221`). A new parameter touches every impl and caller.
10. **Per-chart setting.** V: `ChartCanvas.scales.time_zone` (`model/chart/canvas/mod.rs:200`) is saved with
    the chart and templates (`docs/chart-canvas.md:77-82`). Session is data, not look; decide where it lives
    in Phase 3. storage.md:6: serde default required, no migrations.

**Plan changes from research and review cycle 1:** folded into the phases below (decisions D1-D14 in
`.omo/plans/session-regular-extended.review-ledger.md` §2).

## Phases

### Phase 0: read
AGENTS.md guides: market-data.md, charts.md, chart-canvas.md, storage.md, pine.md, tabs-state.md,
ui-style.md, workspace-toolbar.md, keyboard-shortcuts.md, mcp.md, forecast-tools.md. Also
`docs/plans/tradingview-source-plan.md`.

### Phase 1: model
- New `model/market/session.rs`: `SessionMode { Regular, Extended }` (serde snake_case, default
  Regular) and `SessionKind { Pre, Regular, Post }`. Nothing else moves there.
- `MarketSessions` stays in `src/pine/time/trading_session.rs` (D4, D10). Add:
  - `MarketSessions::classify(&self, millis) -> Option<SessionKind>` (None = outside every session). DONE 2026-11-20.
  - A constructor from source windows: zone + regular/pre/post `TradingSession` windows.
  - `zone` stays `&'static str`: add `timezone::canonical(name) -> Option<&'static str>`
    (`src/pine/time/timezone.rs`) mapping an IANA name to its ZONES entry. Unknown zone = no windows.
  - Done: `MarketSessions::from_windows(zone, regular, pre, post)` and `has_extended_hours()`.
- Unit tests: classify on a US DST change day (March and November), weekend, and a non-US zone.

### Phase 2: data
- **Fetch path (D8).** Add default trait methods on `MarketSource` (`src/service/mod.rs:149`):
  `fetch_klines_session(symbol, tf, limit, mode)` and `fetch_klines_range_session(...)`, returning
  `(Vec<Kline>, Option<MarketSessions>)`. Default: call the old method, ignore the mode, return `None`.
  Only TradingView and Yahoo override. Add matching free functions beside `service::fetch_klines`.
  The sources are `&'static` unit structs: never store the mode on them.
- **TradingView.** Add `session` to `Series` (`client.rs:32-37`) and to the `resolve_symbol` JSON
  (`client.rs:109-113`); omit the key for Regular. Parse `symbol_resolved`: `timezone`,
  `subsessions`, `has_extended_hours` into `MarketSessions`. Update test builders
  (`tradingview/tests.rs:227,325`) and `series()` (`tradingview/mod.rs:54-61`).
- **Yahoo.** `includePrePost` from the mode (`yahoo/mod.rs:144`). Windows from `meta.tradingPeriods`
  (or `currentTradingPeriod`), zone from `meta.exchangeTimezoneName` via `timezone::canonical`.
- **Windows only from the source (D9).** No windows = no switch, no tint, mode treated as Regular.
  Never fall back to `for_kind("stock")` for TradingView or Yahoo. Do not change the `kind` mapping in
  `ui/chart/card/body.rs:36-47`.
- **Ignored key.** If Extended was asked and the source reports no extended hours
  (`has_extended_hours` false, no pre/post subsession, no Yahoo `pre`), return `None` windows. The
  chart shows Regular and a one-time notice. Test with a mock reply.
- **Chart keeps the windows.** The chart's fetch result (`workspace/chart/mod.rs:332,426`) stores the
  `Option<MarketSessions>` beside its candles. `classify` runs at draw time. No per-bar map.
- **Live socket (D11).** The mode joins `LiveFeed` identity: signature `(symbols with mode, base)`
  (`workspace/chart/live.rs:18-46`, `service/market/live/mod.rs:61-76`), and
  `live/tradingview.rs:56-62` sends the mode. Updates route by (symbol, mode). Changing the mode
  refetches and resubscribes.
- **Intervals (D5, D14).** 1D and above always request Regular. Below 1D follows the mode; a bar's
  kind is the kind of its open time.
- **Other callers (D13).** Pass Regular: `overlay/mod.rs:82,92` (compare overlays, v1),
  `host/pine/mod.rs:75,105` when the symbol is not the chart's, `pine_studio/preview/fetch.rs`,
  `service/portfolio/history.rs`, watchlist quotes, MCP market tools.
- **Cache.** No change: `cache::policy` is `None` for TradingView and Yahoo (`service/cache/mod.rs:39-54`).
  Add a test that it stays `None` for both, so a later policy cannot mix modes silently.

**Phase 2 status (2026-11-20): DONE.** Live TradingView capture (NASDAQ:AAPL 5m, Extended): top-level
`session` is `"0400-2000"`; subsession ids `night`, `24h`, `premarket`, `regular`, `postmarket`,
`extended`; strings have no day suffix. Parser takes regular from the `regular` subsession. Chart holds
`session` (runtime, not saved yet) and `sessions`; `Chart::set_session` refetches; LiveFeed keyed by
(symbol, mode). Yahoo returns windows only when the reply has a pre or post period.

### Phase 3: setting and UI
- **Per-chart setting (D12).** Follow the `scale_mode` pattern: `#[serde(default)] session: SessionMode` on
  `PersistedChart` (`model/chart/persisted.rs`), `ChartConfig` (`layout.rs`, part of the
  fingerprint) and `ChartContext` (`context/mod.rs`). Not in `ChartCanvas`, not in templates
  (`docs/chart-canvas.md:150-155`). No new `setting` key, no migration.
- **Controls (D1).** A "Session: Regular / Extended" row in chart settings and a toolbar control.
  Shown only when the chart holds windows. Flat, no blue, `kit::fitted_menu`. No shortcut (D7).
- **MCP.** Expose in chart tools only if `docs/agent-guides/mcp.md` says per-chart settings belong there.

**Phase 3 status (2026-11-20): DONE.** `session` saved on PersistedChart and ChartConfig (omitted while
Regular), not in ChartContext (no reader), not in templates. Settings row: Appearance page, "Trading hours"
section. Toolbar: RTH/ETH fitted menu right of the timeframe, hidden when the chart has no extended hours
or the timeframe is 1D+. MCP: skipped (mcp.md has no per-chart settings; scale_mode is not exposed either).
Pictures: gallery tests `gallery_of_the_session_menu`, `gallery_of_the_session_row` (ignored).

### Phase 4: drawing (done, code only; not yet built)
Done: tint (`model::chart::session_view::extended_bands`, `ChartCard::paint_extended_tint`), the two canvas
settings `extended_tint` (default on) and `bar_countdown` (default off) on the Canvas settings page, the
countdown line on the last-price label (`session_view::countdown_text`, `ChartCard::bar_countdown`), the
values tooltip header tag (`bar_session_tag`; the duplicate "Chg" row of the tooltip is gone, the
readout's own is the one), pictures `gallery_of_the_session_look`. The "Chg" readout is already the
bar's up/down colour (all its values take it). The countdown needs a candle stream
(`DataSource::CANDLE_STREAMS`); Yahoo and Coinbase have none and show no countdown. Both toggles sit
on the Canvas page, not Appearance, because they are `ChartCanvas` settings and the countdown also
serves crypto charts that have no Session row.
- Tint the plot background behind pre and post bars (D2): faint neutral fill, not blue.
- "Show extended-hours tint" on/off: a canvas look setting (in `ChartCanvas`, so templates carry it),
  default on, serde default.
- **Next-candle timer on the price label (TradingView's "Countdown to bar close").** A second line
  under the last-price label on the price axis reads the time left in the forming bar (`mm:ss`, or
  `hh:mm:ss` from an hour up, `Nd hh:mm` on daily and longer). Setting "Show countdown to bar close" on
  or off: a canvas look setting in `ChartCanvas` beside the tint toggle, so templates carry it; serde
  default (TradingView ships it off, so default off). Rules:
  - Close time = the forming bar's open plus the timeframe, capped by the session end (`MarketSessions`)
    in Regular mode on intraday stock charts; the last bar of a session ends at the session close.
  - Shown only while the chart is live and not in Replay; hidden when the last bar is stale (market
    closed) or the market has no feed. It repaints once a second (`request_repaint_after`), not every frame.
  - Same flat style as the price label, never blue; follow `docs/agent-guides/charts.md` price-label rules.
  - Tests: unit test for the remaining-time text and the session-end cap; picture of the label with the
    timer on (ui-style.md).
- Time axis and crosshair keep the chart's time zone. Values tooltip gets a session tag ("Pre-market").
- Docs: `docs/chart-canvas.md`, `docs/agent-guides/market-data.md` (fix line 90: TradingView live socket).

### Phase 5: Pine and indicators (done, code only; not yet built)
- Done: the chart's own Pine runs read the chart's candles, which already arrive in its session mode
  (Phase 2), plus its windows and mode through `SymbolInfo`. `ChartCard::set_pine_session` is called
  from `workspace/grid.rs` each frame. Security calls for another symbol and alert subscriptions
  keep `sessions: None`, Regular (D13).
- Done: `SymbolInfo` has `sessions: Option<MarketSessions>` and `session_mode: SessionMode`;
  `session_flag` classifies with the reported windows before `for_kind`.
- Done: `syminfo.session` is `"session.extended"` in Extended, else `"session.regular"`.
- Done: the Regular tests in `pine/tests/language.rs` are unchanged; added
  `an_extended_chart_classifies_bars_by_the_reported_hours`.
- VWAP: anchored VWAP and volume profile do not reset per session (`docs/forecast-tools.md`); no change.
  Verified: `ta.vwap` (`pine/builtins/ta/mod.rs`, `evaluate_vwap`) restarts when the UTC day of the
  bar's open changes, or on the script's own `anchor`; it ignores `session.isfirstbar` and the
  exchange zone. On a US stock in Extended mode the day boundary is 19:00 New York in winter
  (splitting the after-hours) and 20:00 in summer. Left as is: TradingView resets on the session
  start; changing it is a separate decision.

### Phase 6: tests and checks
- Unit tests (written, not yet run; all exist in the service, pine/time and model tests): classify, `timezone::canonical`, TradingView frame has the session key only for
  Extended, Yahoo URL flag, Yahoo windows parse, ignored-key mock, LiveFeed signature differs by mode,
  cache policy stays `None`, serde default for old saved charts.
- Tint: unit test on the tint-band computation (which x ranges are tinted), plus a screenshot of a chart
  in Extended mode and of the toolbar menu (ui-style.md).
- Run: `cargo test`, clippy with `-D warnings`, `cargo fmt --all -- --check`.
  Windows build uses `BUILDING-WINDOWS-GNU.md` (PATH w64devkit, RUSTFLAGS shim).
  `rustfmt` is missing on this PC: `rustup component add rustfmt`.

## Risks

- TradingView's wire format is unofficial. Keep the new key behind the source and handle a
  reply that ignores it (chart stays regular, switch shows a notice).
- Extended data is thin and gappy in some symbols. Gap handling must not break the
  time axis ticks.
- Anonymous TradingView sessions may refuse extended data for some exchanges. Test NASDAQ,
  NYSE, and one non-US exchange.
- Cache keys: a wrong key shows regular bars in extended mode. Test it.

## Decisions (user, 2026-11-19)

1. Switch placement: chart settings **and** the toolbar.
2. Pre/post look: **tinted background**. No dimmed candles. Changed 2026-11-20: two washes as on
   TradingView, orange for the pre-market and blue for the after-hours (first version was one neutral fill).

## Overnight (2026-11-20)

The user chose: Extended includes the overnight session on TradingView US stocks (no third mode).
Live facts: `symbol_resolved` lists `night` "2000-0400" and `24h` "2000-2000"; `"session":"24h"`
returns bars through the night and live updates; `night` alone returns none; unknown values fall back
to regular; XETR:SAP has no `24h` and falls back to regular when asked for it. Done:
`MarketSessions::with_overnight` / `SessionKind::Overnight` (Pine `ispremarket`, `ispostmarket`,
`ismarket` are false overnight), `protocol::resolved_sessions` reads `night`, the client asks for
`24h` only when the symbol lists it (re-read once, then cached), a violet wash, the tooltip tag
"Overnight" and an "Overnight" pill on the last-price label while the last bar is overnight. Yahoo
unchanged. Not done: a live feed opened before any history read of the symbol streams "extended" until
it is next restarted.

## Done when

TradingView and Yahoo stock charts switch between Regular and Extended from chart settings and the
toolbar. The choice is saved per chart and not in templates. Extended bars are tinted. Two charts of one
symbol in different modes do not share bars. Daily bars are unchanged. `market-data.md:90` is fixed.
`cargo test`, clippy `-D warnings` and `cargo fmt --all -- --check` pass.
