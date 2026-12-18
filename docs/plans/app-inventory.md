# App inventory: what main has today

Written 2026-12-10 for main `5dc7c672f` (branch main, tests: 11735 pass, 1 known fail, clippy clean). Plain list so nobody says "feature X is missing" when it is in.

## 1. How to use this file

- Before you say a feature is missing, look here, then run `git grep -n -i <word> main -- src crates docs`.
- Before any merge from upstream, read section 4. Every row there must look and work the same after the merge. If not, do not merge into main (rule in CLAUDE.local.md).
- After every port or merge: add the new rows, change the ledger (section 2), and re-run the proof check (every proof path must still match).
- "Source" column is read from git, not from memory: `fork-only` = path is in the fork before the sync (backup/main-before-origin-sync) and not upstream. `origin` = path arrived from upstream in the sync. `both` = path is in both; where they collided, the owner's choice decides (section 2 and 4).
- Proof column is a file or folder in main where the feature's code was found by grep on 2026-12-10. A row without proof was dropped.
- Feature docs: one file per area in `docs/`. Sync notes: `docs/plans/origin-sync/`.

## 2. Origin sync ledger

| Item | State |
|---|---|
| Upstream range in main | rc.43 to rc.46 (upstream `4b9908474`) plus the post-rc.46 commits that were in local upstream/main (`57f377952`, `5dc7c672f`) |
| Main hash | `5dc7c672f` (fast-forwarded wave by wave; wave 3b at `281dd5989`) |
| Backup of main before the sync | `backup/main-before-origin-sync` (`e737233eb`) |
| Earlier ports | step 1+2 on 2026-12-02 (fx, TradingView import, portfolio overhaul, Pine fixes); step 3 on 2026-12-03 (`ebfd7955`); fork-restore `f398bfa8` |
| Waves | 1 (data fixes, store write lock, hours per market, Bitget, Hyperliquid, Pine fixes), 2 (paging, Yahoo client, biquote, time axis by calendar, Pine host caches, array.slice), 3a (header, values line, legend, bar snap, linked crosshair), 3b (delayed marks, drawings, groups, shared drawings, Volume Candles, egui 0.37, Win11 corners, Graphics page) |
| rc50 sync, step 1 (branch `port/rc50-sync`) | Bitvavo and Hyperliquid page edge `3f7d0c45d`; Bybit TradingView `.P` split `e19bc32bb` `645958df3` `097a4a24b`; Bybit inverse perpetuals `8182bf14e` (N17 B: replaces fork `085d49723`, volume in US dollars, bybit folder is upstream's); picker preview from the first candle `20bfc3fd5` (`last_utc_day_line` kept but unused until `MarketHours::ExchangeDays` is ported); warning fixes `8123c5f8b` and the code part of `32c29ea3c` (CI step and its doc line left out) |
| rc50 sync, step 2a and 4 (branch `port/rc50-sync`) | Step 2 partial: stock share class kept in the ticker `0a6e5ee03` (grammar part; Yahoo shares the Alpaca grammar in the fork, so the deleted `grammar/yahoo.rs` hunk and the option `multiple_of` were dropped); monogram for artwork a circle cannot hold `a842c971a`. Step 4: percentage box size bound by range `1e2a7b62a`; tiny-value charts `6d7d06388` (fork's `along` form of `PriceScale::y` kept, floor `f64::MIN_POSITIVE`); strategy percentages below zero `2ef085b21` (fee test only; `docs/formula-symbols.md` and the two upstream-only tests left out). WAITS: `f47253f1b` (Toronto logos, needs `yahoo_listing.rs`, N7) and `7c63d05be dc7b8ade7 ccf635bf1` and step 3. SKIPPED: `4c6e75513 533e314a3` (indicator inputs inside the Indicator titles card) need `card::card_below` from `e28839638` (rc49 item 23, N8); revisit with N8. Fork Yahoo extras (any ticker, typed ticker, extended hours) untouched. |
| rc50 sync, N8 C (branch `port/rc50-sync`, owner decision 2026-12-11) | Invert scale (Alt+I) from `4200d0d2c`: Settings > Appearance switch, price-axis menu row with the Alt+I hint, margins swap ends, Pine markers keep their price side, columns hang from the top, `scale_inverted` read as an alias of the fork field `price_inverted`; card_below and sub_row from `e28839638 29cd15be6 6b46f8bb2 4c6e75513 533e314a3`; upstream `invert_scale_tests`. Fork Volume dialog kept as is. LEFT: growing/falling volume colour rows in Settings > Indicators (`color_sub_row` is unused, marked allow(dead_code)); upstream session-candle docs and `name_beside` | Fork field `price_inverted` stays | commits `38bb5e0b1 28854d67a` plus the N8 C part 3 to 4 commits |
| rc50 sync, step 5 (branch `port/rc50-sync`) | Popover sizing `48a554834` `8279e468d` `df3cd11bf` `830dd1c5e` taken as one net three-way merge into the fork popover (kept: show_movable drag, Defaults menu, Visibility page, live preview, fork input rows). Blank input tooltip counts as none (compiler part of `f8cd52a33`). SKIPPED: Compact mode `7d6d4c638` `0e7eb2198` and the card part of `f8cd52a33`, since the fork popover has no input cards. The popover tests click the middle tab (Style) because the fork has three tabs. Step 6 not done. |
| rc50 sync, step 7 (branch `port/rc50-sync`) | Watchlist extended price under the last price `522b3b2b4`, its move under the change columns `07a04eda4`, optional Ext column `134e4adf1` (N18 B), cherry-picked -x in date order. Conflicts: market-data.md and icloud-sync.md (kept only the Ext paragraphs, not upstream's session-candle text), rows.rs (kept fork Exchange cell, added ExtendedHours), labels.rs and paint.rs imports (fork lacks SessionMode, option contracts). Fork watchlist features untouched. Owner check: watchlist row in a pre-market stock (taller two-line row, Ext column in column menu, show details, move top/bottom). |
| rc50 sync, step 8 (branch `port/rc50-sync`) | DNS over HTTPS `721a1d5f6` `1d53310ef` `0c9f06d7a` `24755b9e1` `514c6602c` cherry-picked -x in date order. Conflicts: host/settings/mod.rs (kept fork AI and SEC contact fields, added doh and dns_check), proxy/tests.rs (took upstream: the no-agent test moved to layout_tests), download.rs (for_url, no get_within: fork lacks it), brokers.rs (kept fork without paper_choices); fork-only favicon.rs moved to `agent::for_url`. Locales: fork side kept, DoH messages merged in for de es ru zh, pot regenerated, hi.po merged clean. Cargo.lock: only `ehttp` removed (egui_extras http loader off). Owner check: Settings, Network, DNS over HTTPS section (switch, URL, check), news link previews and favicons still load with and without a proxy. |
| rc50 sync, step 6 (branch `port/rc50-sync`) | Favorites reorder `a473c8b56` `4ec3fd7d2` `799c15505` `e51d2b96d`, cherry-picked -x in date order; one conflict (`ToolSidebarInput` fields in `tool_sidebar.rs`: kept the fork fields, took upstream doc line). Fork bar-move grip in `favorites_bar.rs` still present (owner check: drag grip, and drag a favorite to reorder). |
| rc50 sync, rc49 N7 market cap rows (branch `port/rc50-sync`) | `9a45782b4` `3b4fbf7e9` `9c65a6d16` `7fa763b27` `b2aa237b6` `d25c7e1eb` cherry-picked -x, conflicts resolved by hand. Fork kept: its `cap_typed`/`behind_a_cap` key stays first, no `behind_a_stock` (origin's "named stock leads its tier" is not in the fork, so the share-before-pool assertion of `a_dex_pool_is_no_coin_pair...` was dropped), no `Scope::Options`, fork venue list (Binance Futures, TradingView) with CRYPTOCAP moved before DEXScreener. 7fa763b27 was mostly in already (substitute matching); added the UI badge/note and msgids in all .po (de/es/hi/ru/zh). Owner check: type TOTAL, USDT.D, dominance in the picker (caps first), Crypto tab lists caps, TradingView import shows "Not the same figure". |
| rc50 sync, rc49 N7 Options (branch `port/rc50-sync`) | `50664a44f e1a376616 dbba5ffee ba634ace9 6cf70dcf5` (Options tab, chains; commit a96ec0cb1) and the follow-ups `54e5bddc1 44e9c2b43 57f599ead eac2d5ca3 f0b9171a2 4f5b1a809 e01a58e36` cherry-picked -x in date order, conflicts by hand: docs/agent-guides/market-data.md, watchlist rows.rs (fork `item.name` kept for `shown_name`, fork Exchange cell and extended price row untouched), model/tab/title.rs (only the contract tooltip test taken; the two freshness tests need code the fork lacks), sidebar detail.rs, chart context mod.rs, symbol_picker tests.rs (fork stub takes a DataSource; `open_chain(source, symbol)`). The picker already had the Show options button. Step 7 left-outs (`name_beside`, OptionContract in watchlist rows) are in; SessionMode parts not taken (fork has no session modes). Owner check: Options tab, a stock's Show options button, a contract row in the watchlist (strike on top, stock and date below), Alpaca named plainly beside a contract. | 
| rc50 sync, rc49 N7 ETFs (branch `port/rc50-sync`) | European Yahoo ETFs `7ced0a08a` (earlier commit) and the ETFs tab `d4b4eba27` cherry-picked -x (`Scope::Etfs`, `SearchResult::etf`, Alpaca funds catalog). Fork kept: no `Scope::Options` (Options not ported yet, N7 rest), Alpaca catalog name `catalog_alpaca` (no `_v2`), every Yahoo hit kept (so the Yahoo etf test expects 4 hits), Stocks arm in fork form (`is_index`/`contract`), biquote has no ETFs. The bare `DIA` assertion is back. Locales: upstream msgids already in all .po, messages.pot regenerated. Still to do in row 18: market caps, Options. Owner check: the ETFs tab (SPY, QQQ on Alpaca; VWCE.DE on Yahoo), Stocks tab without funds. | 
| rc50 sync, step 9c, partial (branch `port/rc50-sync`) | Formula safeguards cherry-picked -x: `e556eb7a2` `e7d63f8d0` `378cae5ab` `6c733b301` `7e9e58919` `a789ebacd` (a formula below zero shows its move and no percentage; alert on a level at or under zero is refused with a reason; a portfolio and paper trading take no formula; MCP paper orders refused without a tradable price). Fork kept: picker preview `signed()` amounts, fork `holdable` (no yahoo_listing or option checks until 2b), MCP `paper_source`, and the fork's BinanceUsdm paper refusal; `supports_paper_trading` now also needs `has_tradable_price`. Locales: fork side, new msgids added by script, messages.pot regenerated. Last commit `a9c515b9c` done afterwards (see the next row). Gates: clippy clean, market-core and market tests pass, lib tests pass except the known CRLF changelog test. Owner check: USD line alerts, R2 time slots, Pine Studio preview. | 
| rc50 sync, step 9c, last commit (branch `port/rc50-sync`) | `a9c515b9c` cherry-picked -x (a formula is charged for its markets' requests: quotes asked outside the round, per-market work lanes, rationed polls; percentages of values below zero divide by the size; compared spreads below zero drawn; MCP drawings and fixed strategy quantity below zero). 13 conflict files resolved by hand. Fork kept: Pine Studio preview Bars property and 5,000-bar load (history.rs backfill stays removed, `fetch.rs` takes `start_for_market` around it), TradingView and Yahoo slow refresh and error wait, `fetch_candles_session` in chart paging, `align_ohlc`, MCP pane drawings (`check_in` folded into `check`; any-value in a pane or below zero), strategy date-range test and Binance futures key test (kept beside upstream's). One test adapted: the Kraken formula price is registered as `KRAKEN:BTC/USD/2` (fork asks XBT as BTC). Gates: clippy clean, market-core, market and lib tests pass except the known CRLF changelog test. Owner check: a spread or formula chart below zero (compare, ruler, drawing), watchlist with formulas, Pine Studio preview 5,000 bars. |
| rc50 sync, step 9b (branch `port/rc50-sync`) | Formula parser fixes `1465d4d6d` `06f0776db` `bb75a2532` `c0db0d5d4` `bb12a3619` `0d38a7691` and script pairs `67ed9c10a` `39e34bacc` `686510814` cherry-picked (9 commits, ampersand, Indian tickers, pair split per venue listing, arithmetic around venue prefix). Two test adaptations: the bare `DIA` line waits for upstream `d4b4eba27` (ETFs tab, not ported); the Pine host test uses the fork's `(DataSource, String)` resolve result. `e69fcb883` and `Grid::WeekdayUtc` stay under step 2b. Gates: clippy clean, market-core and market tests pass, lib tests pass except the known CRLF changelog test. Owner check: a script naming `COINBASE:BTCUSD` and a formula with `RELIANCE`/`M&M` style tickers. | 
| rc50 sync, step 9a (branch `port/rc50-sync`) | Formula symbols (a spread or ratio of markets, as TradingView) cherry-picked -x: 13c94d19b 92c7b11f8 37c6705e1 d99de9d19 0c0500f23 5c98c11df a4b9e69db 2c57b6d3c 494fd6fb5 8e9938797 e00126530 643514c3f 93b651507 (12 of 14 picked; `e69fcb883` Toronto/European listed_ticker skipped, moves to step 2b with yahoo_listing, rc49 N7; its test `an_exchange_prefix_spells_its_leg...` is #[ignore]d). Fixes: `closing_rank` drops origin's `Grid::WeekdayUtc` (fork lacks it, TODO step 2b); `bars_are_real_time` takes (symbol, timeframe); parse.rs got the dot-start, pair-after-venue-prefix, Hyperliquid `A/B` and OKX `-SWAP` rules the picks needed; settings page test skips Formula (no switch). Gates: clippy clean, market-core 479 ok 1 ignored, market 826 ok, degenview lib 12000 ok. |
| rc50 sync, step 2b and 3 (branch `port/rc50-sync`) | Toronto `ccf635bf1` (hand merge), Yahoo listings outside the US `7c63d05be`, formula exchange prefixes `e69fcb883`, Toronto class logos `f47253f1b`, Portfolio in Canadian dollars `89ca74aa1` `7f4486883`; range now up to rc.50 = upstream `fb8facb36`. `dc7b8ade7` (test) skipped: it asserts Yahoo refuses `SAP.ST` and `.TO`, the fork accepts any Yahoo ticker (protected extra R1 A). Logo lookup: fork's single CDN kept, with upstream's share-class and suffix reader `is_stock_ticker`. `bars_are_settled` keeps the fork's signature (no SessionMode) plus the leg delegation. | Fork Yahoo extras kept (any ticker, typed ticker, extended hours) | market-core, market and degenview lib tests; clippy clean |
| rc55 sync, batch 1 (on main directly, owner decision 2026-12-18) | Cherry-picked -x from upstream rc.51 to rc.55: magnet flips on the first point with Ctrl `df64b6259`; centered text on lines not struck through `12fd5e096` (first form only: it cuts the line for centre/middle text); owned_ttf_parser 0.25.3 `82f2f533e`; position levels stay on their sides `f887a6c3e` (test moved into `layer/tests/mod.rs`, fork has no `pointer_tests.rs`; doc keeps only the "levels do not cross" line); right-aligned line labels `8114be986` `8f8956027` (`painted()` helper moved to `line_tests.rs`, paints through fork `Surfaces`); Polymarket `/v2/prices-history` `b9d7391b6`; Pine byte order mark `c10c2d0c3` (`COMPILER_VERSION` now `pine-local-12`); Kraken NANO/XNO `7f2b66128` `444fff8b7`; restart a stale alert agent after an update `8e5ae0302` (macOS login item; doc line on custom data left out); live History re-read `cf909a0c8`; watchlist import sheet scrolls `4573f3241` (tests get the fork `keyboard` field). REVERTED: broker DoH `25326da5e` `576755d16` (needs `degenview-brokers` 0.9 `Network::resolve`; fork pins 0.4.0). SKIPPED: `9b91c962f` (6 px text gap; fork keeps `TEXT_GAP` 4); `10bdbb186` `09bdddc6b` `824a0f6ae` (text-cut rewrite: clashes with fork header room for notes in `draw.rs` and needs origin label plates). Locales: fork side kept, no pl.po. Gates: clippy clean; tests see the commit. Owner check: centered text on a trend line, right-aligned ray label, Ctrl while placing a drawing with magnet on, drag a long position target across the entry, a Polymarket chart, watchlist import of a long list. |
| rc55 sync, batch 2 (on main directly, owner decision 2026-12-18) | Cherry-picked -x: watchlist ticker-only display c16e0befa 3812f5221; price alert Crossing 46adb9419 69f41ed4b; Fear & Greed MCP tool 659a8213b; scroll to most recent bar + Alt+Shift+Right 35d6d1d6f; Han/kana/Hangul fallback 255994fe6. Adapted: line alerts keep their two tabs and the regular tab bar (Crossing is for price levels only); crossing rule shared as `crossed_level` so line alerts judge in their own frame; Unsupported keeps `rest` plus the fork `line` field; Skipped: Polish and zh-Hant (picked, then reverted: the catalog test needs every fork string translated, about 340 pl and 190 zh-Hant missing; owner said skip languages unless very low effort); 8e17ef90a (typed Way, needs upstream alert sounds; MCP crossing and two-sided drag lost), Vietcap 4ccfcf1c1 + dong 9054acc46 e56ac2454 e31b6b94e (37 files), Tadawul dda66265a (15 files, touches protected Yahoo 1h) (owner 2026-12-18: skip both, not needed), 49dbd0bb8 2e43b5af4 (text for features the fork lacks). Owner checks: watchlist menu Symbol Display, a Crossing alert on a price level, a line alert sheet still shows 2 tabs, scroll button after panning left, Alt+Shift+Right, Chinese text in an English UI. |
| NOT in main | upstream rc.47, rc.48, rc.49 (tags exist in upstream; review is the next job) |
| Fundamentals | F3 to F7b are in main through upstream (crate degenview-fundamentals =0.1.1). Branch `port/origin-fund` is superseded |

### Left out or adapted

| Commit or group | What | Why |
|---|---|---|
| `8964354b7` | fullscreen, macOS only | Fork keeps F11 on Windows (owner) |
| iCloud engine (15 commits) | CloudKit sync | Mac only; shared Rust parts wait for a Windows transport |
| `8b4bf7ccf` | calendar fix | Became empty after step 20; same behaviour already in |
| `bfd1dbf41` | needs upstream `service::request_reach` | First left out, then ported as `57f377952` |
| Yahoo client | upstream client taken, fork extras kept on top (R1) | Any ticker, extended hours, typed ticker, all search hits; Yahoo 1h folds from 30m (upstream has no 60m) |
| Time axis | upstream calendar taken (Q1 B) | Linear future axis kept only where a chart has no calendar (R2) |
| Folders to groups | upstream groups replace fork folders (Q3 B) | Old folders migrate on every load path (saved layouts, shared drawings) |
| Object tree | upstream Alt+O | Fork keys re-added: Ctrl+A, Ctrl+G, Esc, Esc in a drag, drop below list = send to back, hold-to-rename 0.8 s |
| Selection, paste, Shift measure | upstream (Q8 B) | Fork quick measure on Shift no longer exists on the main plot |
| Header, OHLC line, legend rows | upstream (Q7 B) | Fork additions kept (section 4) |
| Delayed marks, shared drawings, linked crosshair, bar snap | upstream (Q10, Q4, Q5, Q6 B) | Pane drawings are never shared (R6) |
| Pine marker sizes | upstream kept by owner | |
| Wave 3a/3b fixes | market pane title, Volume menu Settings, failed-bar tooltip "Stopped on bar X of Y", folder to group migration, hold-to-rename, Object tree keys, pane drawings never shared | Found in review, fixed before merge |

## 3. Features by area

Source: fork-only / origin / both (see section 1). "Where" is the menu, key or panel.

### Charts

| Feature | Where in app | Source | Proof |
|---|---|---|---|
| Chart types (candles, bars, line, area, Heikin Ashi, price-based types) | Chart type menu | both | `src/model/chart` |
| Price scale modes: Regular, Percent, Log, Indexed; invert scale | Scale menu / alt+key | both | `src/ui/chart/scale_menu.rs` |
| Compare overlays (markets drawn on the chart) | Compare button | both | `src/ui/chart/card` |
| Scroll to the most recent bar button + Alt+Shift+Right | Chart foot, keyboard | both (origin 35d6d1d6f) | `src/ui/chart/buttons.rs` |
| Zoom to a rectangle, Zoom out history | Zoom tool | both | `src/model/chart/viewport` |
| Go to date | Alt+G / date button | fork-only | `src/workspace/go_to_date` |
| Bar countdown (TradingView 24/7 and stocks; not Yahoo) | Chart settings, default off | both | `src/model/chart/countdown/mod.rs` |
| Time axis past newest bar by market calendar; linear fallback where no calendar (R2) | Chart axis | both | `crates/market-core/src/calendar.rs` |
| Time axis labels like TradingView (weights, bold) | Chart axis | both | `crates/chart-core` |
| Crosshair bar-snap; linked crosshair by period; pane crosshair; magnet hover snap | Chart | both | `src/ui/chart/card/crosshair.rs` |
| Chart canvas settings and chart appearance templates | Chart settings, Canvas | both | `docs/chart-canvas.md` |
| Chart snapshots (camera: five actions) | Toolbar camera | both | `src/ui/chart/snapshot_scene.rs` |
| Session statistics view | Chart menu | both | `src/ui/chart/session_stats_view` |
| Linked charts (timeframe, pan, zoom) and tab linking by colour | Tab colour dot | both | `src/workspace/tab_link` |
| Regular / Extended session switch (also on Yahoo stocks) | Chart settings | origin | `crates/market/src/yahoo/klines.rs` |
| Chart-only fullscreen, F11 on Windows | F11 | fork-only | `src/workspace/chart_only.rs` |
| Maximize chart and range buttons | Chart corner | fork-only | `src/workspace/maximize.rs` |
| Replay and replay trading | Replay button | fork-only | `src/workspace/replay_trading.rs` |
| Market flow panel: liquidations, taker flow, order book | Flame button | both | `src/workspace/market_flow.rs` |
| Cursors: Cross, Dot, Arrow, Demonstration, Eraser | Tool rail first tile | both | `src/model/cursor` |

### Drawings

| Feature | Where in app | Source | Proof |
|---|---|---|---|
| Drawing tools (basic, Fibonacci/Gann, patterns, forecast, annotation) | Tool strip | both | `src/model/drawings/tool.rs` |
| Drawing groups (nested; replace old folders) | Object tree | origin | `src/model/drawings/groups` |
| Filing key and old-folder to group migration on every load path | Load | fork-only | `src/model/drawings/label.rs` |
| Object tree, Alt+O, hold-to-rename 0.8 s, Ctrl+A, Ctrl+G, Esc, Esc in drag, drop below list = to back | Alt+O | both | `src/ui/chart/object_tree` |
| Object tree: "Move to group" menu | Right-click a row | both | `src/ui/chart/object_tree` |
| Pane drawings (indicator panes), undo puts them back; never shared | Draw in a pane | fork-only | `src/model/drawings/pane.rs` |
| AI mark on drawings, MCP add_drawings into a named group | Object tree chip | fork-only | `src/model/drawings/label.rs` |
| Drawing age (changed_at); Manage layout drawings / old drawings | Object tree | fork-only | `src/model/drawings/label.rs` |
| Shared drawings and share modes (globe button) | Drawing menu | origin | `src/model/drawings/synced.rs` |
| Drawing keeps last look; templates; favourites | Tool strip star | both | `src/model/drawings/favorites.rs` |
| Shift to measure (upstream rework; Q8 B) | Shift+click | both | `src/ui/drawing/layer` |
| Paste (upstream placement, Q8 B); pane-aware paste | Ctrl+V | both | `src/ui/drawing/layer/mod.rs` |
| Drawing options stay across tabs; drawings survive restart | Tools | both | `src/store/drawing_template.rs` |
| Line alerts past the end; slope line and Fib alerts | Alert on a drawing | both | `src/model/alert` |

### Legend

| Feature | Where in app | Source | Proof |
|---|---|---|---|
| Header with change beside the title; OHLC values line; legend rows (upstream) | Chart top-left | origin | `src/ui/chart/legend` |
| Market pane title for compared market panes | Legend | both | `src/ui/chart/card/frame.rs` |
| Failed-bar tooltip "Stopped on bar X of Y" | Legend warning mark | origin | `src/ui/chart/card/legend.rs` |
| Volume row menu: Settings; Volume Candles width; volume settings dialog | Volume row right-click | fork-only | `src/ui/chart/volume_dialog.rs` |
| Indicator picker and catalog | Indicators button | fork-only | `src/ui/chart/indicator_picker` |
| Indicator value labels on the axis | Chart settings | both | `src/model/indicators` |

### Pine

| Feature | Where in app | Source | Proof |
|---|---|---|---|
| Pine Studio editor with themes and colour swatches | Pine Studio | both | `src/pine_studio` |
| Debugger (breakpoints, stepping) | Pine Studio | both | `src/pine/debug` |
| Profiler (per-line time) | Pine Studio | both | `src/pine/profile` |
| Logs: log.info / log.warning / log.error | Pine Studio | both | `src/pine/logs` |
| Volume footprint: request.footprint | Script | both | `src/pine/footprint` |
| Interactive inputs (confirm = true), Reset points | Script settings | both | `src/pine/inputs` |
| Linked colour inputs (color_links) | Script settings | both | `src/pine/inputs` |
| array.slice as a live window (origin Q11) | Script | both | `src/pine/builtins/array.rs` |
| Overloads and builtin names free to declare | Script | both | `src/pine/check` |
| Strategy Lab: backtest, optimizer, run history, trade focus, 20k trade cap | Strategy tab | both | `src/pine/strategy` |
| TA parity (true range, na sources) | Script | both | `src/pine/builtins` |
| Time zones, number text, round_to_mintick | Script | both | `src/pine/time/timezone.rs` |
| User-defined functions and methods | Script | both | `src/pine/check` |
| Native RSI indicator | Indicators | both | `src/model/indicators` |

### Markets

| Feature | Where in app | Source | Proof |
|---|---|---|---|
| Binance, Bybit, OKX, Kraken, Coinbase, Gate.io, MEXC, Bitvavo | Symbol picker | both | `crates/market/src` |
| Bitget spot and USDT perpetuals (origin) | Symbol picker | origin | `crates/market/src/bitget` |
| Toronto stocks and ETFs, and Yahoo listings outside the US (Paris, Frankfurt and others), exchange prefixes in formulas (`TSX:RY`) | Symbol picker, watchlist import, formulas | origin | `crates/market-core/src/market/yahoo_listing.rs`, `venue::listed_ticker` |
| Hyperliquid perpetuals and spot (origin) | Symbol picker | origin | `crates/market/src/hyperliquid` |
| Biquote keyless source (origin) | Symbol picker | origin | `crates/market/src/biquote` |
| Yahoo: upstream client (crumb auth) plus fork extras: any ticker, extended hours, typed ticker, all search hits; 1h from 30m | Symbol picker | both | `crates/market/src/yahoo` |
| Yahoo indices tab, VIX hours, futures, forex pairs (origin) | Symbol picker tabs | both | `crates/market-core/src/market` |
| Market cap rows in the symbol picker: the crypto market caps (TOTAL, TOTAL2, BTC.D, USDT.D ...) and Yahoo indices rank before tokens of anyone's (DEX pools, CoinGecko coins, Hyperliquid builder markets), CRYPTOCAP is asked before DEXScreener, listed on the Crypto tab too, catalogs searched by one rule (origin `9a45782b4` `3b4fbf7e9` `9c65a6d16` `b2aa237b6` `d25c7e1eb`), TradingView import offers CRYPTOCAP symbols as "Not the same figure" substitute with a note (`7fa763b27`) | Symbol picker tabs | both | `src/service/discovery/rank.rs`, `src/ui/chart/symbol_picker/search.rs`, `src/ui/tradingview/choose/symbols.rs` |
| ETFs tab in the symbol picker: funds of Alpaca (matched to the Nasdaq Trader directories) and Yahoo (`quoteType`) leave Stocks, kind column says "ETF", empty tab offers well-known funds (origin `d4b4eba27`) | Symbol picker tabs | both | `src/ui/chart/symbol_picker/search.rs`, `crates/market/src/alpaca/funds.rs` |
| Options tab in the symbol picker: a stock's option chain by expiry (Yahoo with cookie and crumb, Alpaca with the saved keys, paced and isolated), Show options button, contracts chart from minute candles, watchlist rows lead with the strike (origin `50664a44f` to `6cf70dcf5`, `54e5bddc1` to `e01a58e36`) | Symbol picker tabs | both | `src/ui/chart/symbol_picker`, `crates/market/src/alpaca/options.rs`, `crates/market-core/src/market/option.rs` |
| European Yahoo ETFs (listing check, `yahoo_listing.rs`; origin `7ced0a08a`) | Symbol picker, Yahoo | both | `crates/market/src/yahoo` |
| Delayed-market marks ("D" beside price, 15 min delayed) | Chart header | both | `src/ui/chart/card` |
| Hours per market (market grid by symbol) | Chart | both | `crates/market-core/src/market` |
| Oanda, Tiingo (forex), Alpaca (stocks) | Symbol picker | both | `crates/market/src/oanda` |
| Polymarket, Kalshi prediction markets | Symbol picker | both | `crates/market/src/polymarket` |
| TradingView market source and hidden-drawing sync | Symbol picker | both | `src/service/tradingview` |
| DexScreener, GeckoTerminal, CoinGecko, CMC | Symbol picker | both | `crates/market/src/coingecko` |
| Paging older candles, short pages (Alpaca, Bitvavo) | Chart scroll | both | `crates/market/src/paging.rs` |
| Market emblems and source logos | Picker | both | `assets/source_logos` |

### Fundamentals

| Feature | Where in app | Source | Proof |
|---|---|---|---|
| Financials window (6 pages) | Chart menu | both | `src/ui` |
| Chart markers: dividends, splits, earnings, popover; events toggle | Chart | both | `src/service/fundamentals` |
| Watchlist summary; Settings SEC EDGAR | Watchlist, Settings | both | `src/ui/settings/sec_edgar.rs` |

### Alerts

| Feature | Where in app | Source | Proof |
|---|---|---|---|
| Price alerts, line alerts, script alerts | Alerts pane | fork-only | `src/workspace/alerts_pane.rs` |
| Price alert Crossing (either direction), price levels only | Alert sheet | both (origin 46adb9419) | `src/model/alert/mod.rs` `crossed_level` |
| Windows notifications, sound, in-app banner | Settings, Notifications | both | `src/service/notify.rs` |
| Webhook delivery | Alert dialog | both | `src/service/webhook` |

### Trading

| Feature | Where in app | Source | Proof |
|---|---|---|---|
| Paper trading | Trade panel | both | `src/trading/paper` |
| Live broker trading (venue layer, BrokerCommands) | Trade panel | both | `src/trading/broker/commands.rs` |
| Order drafts, preview, confirm | Trade panel | both | `src/trading/preview.rs` |
| Portfolio tab, portfolio cards, fx rates | Portfolio tab | both | `src/model/portfolio` |
| Portfolio held and reported in Canadian dollars (a Toronto share is valued in CAD) | Portfolio tab | origin | `src/model/portfolio/mod.rs` (`holdable`) |
| Import from TradingView (layouts, drawings, watchlists, scripts) | Settings / menu | both | `src/service/tradingview` |

### Watchlist

| Feature | Where in app | Source | Proof |
|---|---|---|---|
| Watchlist with quotes, move to top/bottom, hidden with Space | Watchlist panel | both | `src/workspace/watchlist.rs` |
| Watchlist quote streaming | Watchlist | both | `src/service/watchlist_quotes` |
| Ticker-only symbol display per list | Watchlist menu, Symbol Display | both (origin c16e0befa) | `src/ui/watchlist/rows.rs` `title` |

### AI / MCP

| Feature | Where in app | Source | Proof |
|---|---|---|---|
| AI assistant in Pine Studio (own API key or Claude Code CLI) | Pine Studio | both | `src/service/llm` |
| Chart co-pilot docked pane | Right of chart | fork-only | `src/workspace/copilot.rs` |
| Local MCP server (chart, indicator, alert, paper, pine, portfolio tools) | Settings, MCP | both | `src/mcp/tools.rs` |
| Fear & Greed Index MCP tool | MCP `degenview_get_fear_greed` | both (origin 659a8213b) | `src/mcp/tools.rs` |

### Settings

| Feature | Where in app | Source | Proof |
|---|---|---|---|
| Settings window pages (Appearance, Graphics, Data sources, Network...) | Settings | both | `src/ui/settings/mod.rs` |
| Graphics page (upstream rc.46) plus fork art additions | Settings, Graphics | origin | `src/ui/settings/graphics.rs` |
| Fork art page | Settings | both | `src/ui/settings/art.rs` |
| Network proxy | Settings, Network | both | `src/ui/settings/network` |
| DNS over HTTPS (own resolver, hosts file, Network page section, DNS server check) | Settings, Network | origin (ported rc50 step 8) | `src/service/net/dns`, `src/ui/settings/network/dns.rs` |
| Formula symbols (market arithmetic: `BINANCE:ETHUSDT/BINANCE:BTCUSDT`; own bars from legs, picker, menu names) | Chart, symbol picker | origin (ported rc50 step 9a) | `crates/market-core/src/market/formula` |
| Remember window frame; Win11 rounded corners | Window | both | `src/ui/settings/window.rs` |
| Keyboard shortcut catalog and F1 sheet | F1 | both | `src/ui/shortcut.rs` |

### Sync

| Feature | Where in app | Source | Proof |
|---|---|---|---|
| iCloud sync engine (Mac only; not in main) | Settings, Sync | both | `src/sync` |
| Two tabs one layout drawings; save while another writes (store write lock) | Layouts | origin | `src/store/other_writer.rs` |

### i18n

| Feature | Where in app | Source | Proof |
|---|---|---|---|
| Interface languages (en, de, es, hi, ru, zh) | Settings | both | `src/i18n` |
| Han, kana and Hangul drawn in every interface language | everywhere | both (origin 255994fe6) | `src/ui/theme/han_fallback.rs` |

## 4. Protected list: fork features that must survive every merge

From CLAUDE.local.md (fork wins) and docs/plans/origin-sync/fork-only/. Never drop, replace or call these "left" without the owner. One exception: when origin ships an equivalent, converge on origin only with evidence that look and behaviour are the same.

| Feature | Kind | Source | Proof |
|---|---|---|---|
| Bybit inverse perpetuals (`BTCUSD.P`): now upstream's code, volume in US dollars (owner N17 B, 2026-12-11; was fork `085d49723`, volume in the coin) | Origin, owner choice | origin | `crates/market/src/bybit` |
| Magnet preview: crosshair sits on the snapped point before the click | Fork look | both | `src/ui/drawing/layer/mod.rs` |
| Magnet in indicator panes snaps to the script values | Fork look | both | `src/ui/drawing/layer/snap.rs` |
| Crosshair, tags and ring over compared market panes | Fork look | both | `src/ui/chart/card/crosshair.rs` |
| Layout menu switches: Crosshair and Symbol sync | Fork look | both | `src/model/chart/sync` |
| Indicator value tags on the price scale | Fork look | fork-only | `src/ui/chart/card/indicator_tags.rs` |
| Volume settings dialog (MA length, colours, per-timeframe) | Fork look | fork-only | `src/ui/chart/volume_dialog.rs` |
| Volume MA pair in the values line | Fork look | both | `src/ui/chart/card/crosshair.rs` |
| Built-in RSI (own pane and legend row) | Fork look | both | `src/model/indicators/mod.rs` |
| Bar countdown default off; not on Yahoo | Fork look | both | `src/model/chart/countdown/mod.rs` |
| Prediction-market header: leading outcome and chance | Fork look | both | `src/ui/chart/card/crosshair.rs` |
| Linked colour inputs | Fork look | both | `src/pine/inputs` |
| Pine input.time pick and drag | Fork look | both | `src/pine/inputs` |
| Volume dialog: Reset settings and Save as default (live preview not proven here) | Fork look | fork-only | `src/ui/chart/volume_dialog.rs` |
| Volume dialog (whole: Volume MA, per-timeframe visibility, Defaults with sync, live preview, Cancel, undo, legend gear) stays per owner N8 C (2026-12-11), origin's volume colours are not merged into it | Fork look | fork-only | `src/ui/chart/volume_dialog.rs` |
| USD line alerts | Fork look | both | `src/model/alert` |
| Binance Futures in the picker | Fork look | both | `crates/market/src/binance` |
| 20k strategy trade cap | Fork look | both | `src/pine/strategy` |
| F11 fullscreen on Windows (upstream macOS-only fullscreen left out) | Fork look | both | `src/ui/shortcut.rs` |
| Pane drawings (PaneRef) with undo; never shared | Fork data | fork-only | `src/model/drawings/pane.rs` |
| Drawing age (changed_at) and Manage layout drawings | Fork data | fork-only | `src/model/drawings/label.rs` |
| Move to group menu and slow-click rename 0.8 s | Fork data | both | `src/ui/chart/object_tree/mod.rs` |
| Yahoo: any ticker, extended hours, typed ticker, all search hits (R1) | Fork data | origin | `crates/market/src/yahoo/search.rs` |
| Linear future time slots where the market has no calendar (R2) | Fork data | both | `src/ui/drawing/render.rs` |
| Prefer Pine marker sizes: upstream kept by owner | Fork data | both | `src/pine/outputs` |

Also fork-only by owner decision R3 to R6: AI mark on drawings, MCP add_drawings into a named group, Manage layout drawings, drawing age, Move to group menu, slow-click rename, pane drawings with undo (not shareable). Rows above carry the proof.
Fork parts the owner agreed to drop (do not re-add): fork flat folders and Alt+Shift+O, fork Shift quick measure on the main plot, fork paste-at-pointer, fork header price row and "move over the screen bars" change, fork legend click-opens-settings and "+N more" line, fork time tag text "MM-DD HH:MM" (R3 kept 9 parts, dropped 5; exact split in fork-only/diff-*.md).

## 5. Known gaps and not verified

| Area | Gap | Source |
|---|---|---|
| Owner check | Screenshots still wanted: Yahoo extended hours, BTC-USD, VOD.L; time axis past newest bar on a stock, EURUSD (Tiingo), Oanda; header, values line, legend, Volume Candles width, Object tree groups, Alt+O | morning-report.md |
| Tests | 1 known fail: changelog test (CRLF line endings in this working copy) | morning-report.md |
| Tests | Flaky once: `ui::chart::card::points::tests::a_price_pick_in_a_pane_shows_one_line_and_the_value_the_click_gives` (passed alone) | morning-report.md |
| Translations | New de, es, ru, zh strings from wave 3a were written by hand; need a native check | morning-report.md |
| Yahoo | Upstream client needs fc.yahoo.com and getcrumb; a blocked host fails Yahoo entirely | diff-yahoo.md |
| iCloud | Engine not in main; real CloudKit and a second Mac never tried; pictures are never deleted | annotation-tools.md, icloud-sync.md |
| AI assistant | Review sheet, links, Copy, typing and Keychain prompt not seen in a real window; default model names may need updating | ai-assistant.md |
| Chart canvas | Not verified: seconds-chart weights, pre/post bars on the axis, 12-hour clock | chart-canvas.md |
| Countdown | Inferred, not verified: floor at 00:00, place above price, Heikin Ashi, instant a bar closes | chart-canvas.md |
| Zoom rectangle | Inferred: 8 pt minimum, 8-deep zoom-out history, Escape, log scale, panes | chart-navigation.md |
| Coinbase history | Not verified live | chart-navigation.md |
| Broker layer | Settings > Brokers still talks to BrokerHost directly; rest goes through BrokerCommands | broker-trading.md |
| Not ported | request.security rewrite, input-in-if, undo of script settings, Alpaca half days (excluded from step 2) | origin-port-status.md |
| Not ported | Step 3 "origin crates/ market split" not planned | origin-port-status.md |
| Not proven here | Alert rows showing a venue for Oanda, Tiingo, TradingView and Yahoo scripts (review accepted it; no single grep found it) | morning-report.md |
| Not proven here | Many "Proof" paths prove the file holds the feature's code, not that the screen works; the "fn" style proofs only show the file exists | this file |
