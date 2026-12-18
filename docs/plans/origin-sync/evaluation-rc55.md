# Origin sync after rc.51 to rc.55 (evaluation, 2026-12-18)

Range: upstream `399475b34..31d800eae` (161 non-merge commits, +108k / -17k lines, 909 files). Read-only evaluation. Nothing ported.
Open from before: the rc.51 draft list (`evaluation-rc51.md`, upstream `fb8facb36..399475b34`) is still not ported (owned_ttf_parser still 0.25.1, no `CUSTOM:` in main).
Method: 3 helpers (sonnet), one per area, by commit stats, `git grep` on main and `git apply --check`. No deep code diff for every row: diff the fork file against the upstream hunk before each port.
Checks done by main: `8114be986` and `12fd5e096` apply clean; fork `degenview-brokers =0.4.0` (coinbase only) vs upstream `=0.9.0` (6 brokers); fork Polymarket still calls CLOB `/prices-history`.

## Status 2026-12-18

Batch 1 ported to main (see app-inventory ledger row "rc55 sync, batch 1"). Broker DoH reverted: it needs the brokers crate 0.9 (owner item). Text-cut rewrite `10bdbb186` `09bdddc6b` `824a0f6ae` deferred.

## Pick list (what is worth merging)

Batch 1, small fixes, low risk, take now (one branch `port/rc55-step1`):
- Polymarket charts load again `b9d7391b6`
- Live trading History re-reads as orders finish `cf909a0c8`
- Live trading requests use DNS over HTTPS `25326da5e`
- Kraken NANO / XNO `7f2b66128` `444fff8b7`
- Pine script with byte order mark `c10c2d0c3` (one small conflict in `src/store/scripts/mod.rs`)
- Right-aligned labels same distance `8114be986` (clean); text on lines not struck through `12fd5e096` (clean)
- Ctrl magnet flip on first point `df64b6259` (clean; check against fork click model)
- Stale background alert agent restarts after update (area C)
- Watchlist import paste box scrolls (area C)
- Yanked `owned_ttf_parser` 0.25.1 -> 0.25.3 (rc.51 draft #9)
- Position stop/target stay on their side `f887a6c3e` (rc.51 draft #5)

Batch 2, new features, medium (one branch each):
- Scroll-to-latest button + Alt+Shift+Right `35d6d1d6f` (no fork twin)
- Price alert crossing either direction (fork has only up / down)
- CJK glyph fallback in every language; Polish; Traditional Chinese (fork-only strings show in English)
- Vietcap + Vietnamese dong, Tadawul via Yahoo, Fear & Greed MCP tool
- Watchlist "Ticker Symbol" display (rc.51 draft #7)

Owner decisions (big or changes fork look):
- Brokers crate 0.4 -> 0.9 (Binance, Kraken, OKX, Bitvavo, Alpaca live/Paper/sign-in)
- Custom data (rc.51 #1) and MetaTrader 5 (needs custom data)
- Pine engine moved to its own crate `397ebf9b1` `662072118`: every later Pine patch conflicts until taken
- Indicators behind candles `f70946652`, smooth wheel zoom, option chain rewrite, timeframe Customize panel, layout menu vs fork symbol sync `2e15380c6`
- Pine alerts that run without the chart (new `crates/alert-core`), alert sound choice, Yahoo native 1h (protected fork 1h), MOEX root CA
- rc.51 drawing pointer parity, watchlist session icon


## Area A

# AREA A: brokers, live trading, market data (range 399475b34..upstream/main)

Fork facts checked: the fork HAS live broker trading (Coinbase only): `degenview-brokers =0.4.0` features ["coinbase"] (Cargo.toml:161), `docs/broker-trading.md`, `src/host/broker`, `src/host/trading` (TradingHub), `src/ui/settings/brokers.rs`, `src/ui/broker/panel.rs`, `src/trading/broker/commands.rs`. Upstream is on `=0.9.0` with ["coinbase","binance","kraken","okx","alpaca","bitvavo"]. Fork has Alpaca DATA (`crates/market/src/alpaca/`, keys in `src/ui/settings/api_keys.rs`) but no Alpaca sign-in, no tick stream. Fork has NO custom data at all (no `src/host/custom`, `crates/market/src/custom`, `docs/custom-data.md`); custom data predates the range (commit 350e6db16, 2026-12-08, before rc.50 base) but was never ported.

| Feature | Upstream commits | Fork twin | Class | Evidence | Effort | Risk | Pick |
|---|---|---|---|---|---|---|---|
| Binance spot live broker | b1716a572 db67aa7dd | none (Coinbase only) | NEW BUT TOUCHES FORK | Enabling = Cargo feature + locales + `host/trading/tests.rs`; code lives in brokers crate 0.4.1+ | S (after crate bump) | M | Take (with crate bump) |
| Kraken spot live broker (experimental) | e00b484c0 1a29ab950 | none | NEW BUT TOUCHES FORK | Same pattern: feature flag + strings + tests | S | M | Take (with crate bump) |
| OKX spot live broker + account region (US/AU/EEA) in Settings > Brokers | 4c2917550 a9c3f9740 4378702ec | none | NEW BUT TOUCHES FORK | Region field changes `src/ui/settings/brokers.rs` (fork-modified, "kept fork without paper_choices") | M | M | Take (region UI needs hand merge) |
| Bitvavo live broker | eecc77b92 eaac6b1c8 2275d3d19 2e8874085 | none (fork has Bitvavo DATA only: `crates/market/src/bitvavo`) | NEW BUT TOUCHES FORK | Needs brokers 0.9.0; broker list order change in brokers UI | S | M | Take (with crate bump) |
| Alpaca live + Paper brokers | 9e93c0021 541224c1b | none (data only) | NEW BUT TOUCHES FORK | brokers 0.8.0; Paper vs live choice is the "paper_choices" the fork left out in rc50 (brokers.rs conflict) | M | H | Owner |
| Sign in with Alpaca (OAuth PKCE, keys kept) + Alpaca page layout, dividends/splits via sign-in | 72420c845 958ad80db 2f9aca93c 517be0642 ae299c97a fd680578f | Alpaca API-key form `src/ui/settings/api_keys.rs` | NEW BUT TOUCHES FORK | Adds `src/service/alpaca_sign_in/*`, changes `keychain/api_keys.rs`, `ports/credentials.rs`, api_keys.rs; keys behaviour must stay | L | H | Owner |
| Alpaca tick-by-tick streaming (watchlist rows + chart) with one shared trade socket | 545336e36 ef363dccc 2345d0810 8aa876e67 | none (fork Alpaca = REST quotes) | NEW BUT TOUCHES FORK | New `alpaca/quote_stream.rs`, `src/service/live/trades/mod.rs` (524 lines), edits `market-core/feed.rs`, `venue/streams.rs` | L | H | Owner (not needed unless Alpaca stocks matter) |
| Live trading requests use the DoH setting | 25326da5e 576755d16 | DoH ported rc50 (`src/service/net/dns/`); `service/net/proxy/broker.rs` has no DNS | NEW PORT | Fork has DoH but broker requests still use system DNS (broker.rs has no resolver) | S | L | Take |
| Live History tab re-reads when orders finish | cf909a0c8 | `src/ui/broker/panel.rs` (same `Paged<T>` struct, no stale/refresh) | NEW BUT TOUCHES FORK | Bug present in fork: History list reads once. 4 files, only panel.rs + gallery + docs; fork panel may differ | S | L | Take |
| Polymarket charts load again (/v2/prices-history on data API) | b9d7391b6 | `crates/market/src/polymarket/klines.rs` (CLOB `/prices-history`) | NEW PORT | Fork still on the old endpoint upstream says broke; touches klines, quotes, live_tests only | S | L | Take |
| Kraken Nano asked as NANO, XNO market pinned | 7f2b66128 444fff8b7 | `crates/market-core/src/market/grammar/kraken.rs` | NEW PORT | Fork grammar has LEGACY map XBT/XDG, no NANO case; 9 lines + tests | S | L | Take |
| CoinMarketCap Fear & Greed as MCP tool + gauge comparison/date fix | 659a8213b | `crates/market/src/cmc.rs`, `market-core/market/cmc.rs`, `src/ui/chart/cmc_gauge.rs` (gauge only, no MCP tool) | NEW BUT TOUCHES FORK | Edits cmc.rs in both crates (fork modified?), `src/mcp/*` (new tool); history lookbacks already in fork `days_ago/range` | M | M | Take (check gauge look unchanged) |
| Yahoo own 1h bars for futures/FX (2y back; 1h/2h/4h) and US shares regular session, half days, tests | 574190d17 23d4a6c06 8984baa35 611ccb237 9c6d2c4f1 | `crates/market/src/yahoo/klines.rs`: fork 1h folds from 30m (protected R1, "upstream has no 60m") | DIFFERENT KEEP FORK | Upstream adds a native 1h path (282+384 lines in klines.rs, natives, bucket/grid.rs); fork 1h is a protected extra. Parity not proven | L | H | Owner |
| MOEX (Moscow Exchange) data source | 531183482 | none | NEW BUT TOUCHES FORK | New `crates/market/src/moex/`, `moex_hours.rs`, `grammar/moex.rs`, root CA `assets/certs/russian_trusted_root_ca.der`, new `src/service/net/trust.rs` (fork lacks it); edits `source.rs`, symbol picker | L | H | Owner (trust-store change) |
| Vietcap (VCI) venue: HOSE/HNX/UPCOM candles, search, quotes | 4ccfcf1c1 | none | NEW BUT TOUCHES FORK | New `crates/market/src/vci/`, `grammar/vci.rs`, 61 files; edits `source.rs`, `symbol_picker/search.rs` | M | M | Take |
| Vietnamese dong as paper/portfolio currency (+ dong-sized starting balance, zh-Hant) | 9054acc46 e56ac2454 e31b6b94e | none (fork has VND only as quote token in grammar) | NEW BUT TOUCHES FORK | 21 files; touches `src/trading/money.rs`, `ui/paper/account_sheet.rs` (fork Toronto/CAD portfolio work overlaps) | M | M | Take with Vietcap (only useful with it) |
| Tadawul (Saudi) shares via Yahoo, riyals, Sun-Thu week | dda66265a | none (no `.SR`/Tadawul in fork) | NEW BUT TOUCHES FORK | 38 files; touches Yahoo catalog/grammar, calendars; fork Yahoo extras (any ticker) may already chart `2222.SR` but not the week/currency | M | M | Take (after Toronto/Yahoo listings port check) |
| MetaTrader 5 one-click source in Settings > Data Sources | 26ec55fbe 29e46e590 (README) | none; fork has no custom data | NEW BUT TOUCHES FORK | Builds on `src/host/custom/*` and `crates/market/src/custom/` (custom data, never ported) plus `ui/settings/data_sources/*` split | L (custom data first) | H | Owner (custom data decision) |
| Custom data follow-ups (the dependency of MT5) | 26ec55fbe only in range; base custom data 350e6db16, 627b83ec6, c5968c168, 477ed52e9 are BEFORE range | none | NEW PORT (prerequisite, outside range) | `docs/custom-data.md`, `src/host/custom`, `src/model/custom`, `src/service/custom`, `crates/market/src/custom` all absent in fork | L | H | Owner |

Row counts: NEW PORT 4 (DoH brokers, Polymarket, Kraken NANO, custom-data prerequisite), NEW BUT TOUCHES FORK 13, DIFFERENT KEEP FORK 1, ALREADY 0, EQUIVALENT REPLACE 0.

Dependencies:
- Binance, Kraken, OKX, Bitvavo, Alpaca brokers all need `degenview-brokers` bumped from `=0.4.0` ["coinbase"] to `=0.9.0` with features ["coinbase","binance","kraken","okx","alpaca","bitvavo"] (upstream Cargo.toml:173, dev-dependency :300). Intermediate steps 0.4.1, 0.8.0, 0.9.0 are in the range; Cargo.lock changes. Crate API changes across 0.4 to 0.9 are unknown: first compile the bump alone against the fork's `host/broker`, `host/trading`, `ui/settings/brokers.rs`, `trading/broker/commands.rs`.
- Range commits 397ebf9b1 (degenview-pine crate) and 662072118 (degenview-bars crate) touch Cargo.toml: workspace restructure, outside AREA A, but they conflict with every Cargo.toml hunk here.
- MOEX needs new `src/service/net/trust.rs` + root CA asset. MT5 needs custom data (absent). VND needs Vietcap to be useful.
- Locales: nearly every item adds strings to 7 .po files plus messages.pot; fork keeps its side, regenerate pot.

Unassigned commits in area: none found. Listed-but-not-mapped (belong to other helpers or not area): e54583a7a/c80091610 (Pine alerts), d5d5284da/a68df627a (live tests of candle sockets, MEXC; chart data, not broker), 2e15380c6, cf3cb2814, b2937ab96 (alerts card), 9b91c962f, 8e0ddf448, 7fda3038e (chart UI).

Owner questions:
1. Broker set: take the crate bump (0.9.0) and enable Binance, Kraken, OKX (with region), Bitvavo next to Coinbase? Options: (a) bump and enable all four, Alpaca left off; (b) stay Coinbase-only. Pick (a): the fork's own rule says no broker is named in app layers, so each is a feature flag; first prove the bump compiles with the fork's brokers.rs.
2. Alpaca: sign-in and Alpaca live/paper brokers touch the fork's Alpaca key form and the "paper_choices" the owner left out in rc50. Options: (a) port brokers only, keep key form as is; (b) port sign-in as well. Pick (a) later, (b) only if you want to avoid pasting keys. Tick streaming: skip unless you trade Alpaca stocks.
3. Yahoo native 1h: the fork's 1h (folded from 30m, protected) differs from upstream's native 1h with 2 years for futures/FX. Options: (a) keep fork 1h, port nothing; (b) compare depth and look, then lean to origin per the 12-11 rule. Pick (a) for now, with a point-by-point test on ES=F and EURUSD=X.
4. Custom data and MetaTrader 5: the fork has no custom data. Options: (a) port custom data crate/hosts first then MT5; (b) skip both. Pick (b) unless you use MetaTrader.
5. MOEX adds a Russian root CA to the app trust store. Options: (a) take; (b) skip. Pick (b) unless you need Russian markets.

Top picks to take now: Polymarket fix (S), Live History refresh (S), Kraken NANO (S), broker DoH (S).

## Area B

# AREA B: chart, drawing UI, Pine (399475b34..upstream/main)

Method: commit subjects/stat, `git grep` of main for twins, `git apply --check` of each patch against main. "Conflicts" below is mostly assets/locales/*.po and docs/*.md hunks (routine, regenerate), unless a src file is named. Not every row got a deep code read; rows marked (shallow) rest on grep and stat only.

| Feature | Upstream commits | Fork twin | Class | Evidence | Effort | Risk | Pick |
|---|---|---|---|---|---|---|---|
| Price axis "Scale price chart only" + "Auto (fits data to screen)" | 7fda3038e (2e43b5af4 zh-Hant text) | none (fork only has invert scale, `price_inverted`, Alt+I in the same menu) | NEW BUT TOUCHES FORK | No grep hit for scale-chart-only/auto in src; same price-axis menu as fork's invert row. Patch conflicts in .po only. | M | M | Take (check invert row look unchanged) |
| Smooth mouse-wheel zoom | 54084ceb9, ae5c09b14, e31b6b94e (note text) | `src/ui/chart/card/navigation/wheel.rs` + `navigation/mod.rs` (comment: each wheel event applied at once, no easing) | NEW BUT TOUCHES FORK | Fork zoom is immediate, step per event; upstream eases it and linked charts. Behaviour change for a fork feature. Conflicts in `card/body.rs`, `docs/chart-navigation.md`. | M | M | Owner |
| Indicators behind candles, lift on hover/select | f70946652, 4173f9db0 (test) | none (draw order not found in fork) | NEW BUT TOUCHES FORK | Changes look of every chart with an indicator; touches compare-panes draw order (fork: crosshair/ring over compared panes). Conflicts in docs; 19 files. | L | H | Owner |
| Scroll to most recent bar button + Alt+Shift+Right | 35d6d1d6f, then 1363daf0b (buttons to foot middle), 35c75fb75 (logo bottom-left) | none (no scroll-to-latest in src/changes) | NEW PORT (1363daf0b/35c75fb75 move chart chrome = touches fork) | grep found only logs-view jump_to_latest. 35d6d1d6f fails only on pl.po missing; 1363daf0b, 35c75fb75 conflict in docs + code. | M | M | Take 35d6d1d6f; Owner for 1363daf0b + 35c75fb75 |
| Timeframe picker Customize panel, removable presets, one-click favorites | cf3cb2814 | `src/store/timeframe_picker.rs` (`timeframePicker.pinned`, `.favorites`) + `kit::timeframe_picker` | DIFFERENT KEEP FORK (partly overlapping) | Fork already has pinned custom + favorites shown as bar buttons; upstream adds Customize panel and removable presets. Look and storage keys differ; 31 files, 1861 lines. | L | H | Owner |
| Script settings: Auto apply, drag by title, pin beside charts | 1715282cc | partial: `pine_studio/ai` auto_apply (AI only, unrelated); settings dialog `pine_studio/inputs.rs` | NEW BUT TOUCHES FORK | Fork has inputs dialog (changes/pine-studio-inputs-dialog.md); upstream reworks its window behaviour. Conflicts in .pot/po; src not checked (shallow). | M | M | Owner |
| Pine inline inputs on one row | a8b39fc64 (also 207a4553c is alert editor, other area) | `src/pine_studio/inputs.rs`; `changes/pine-inline-inputs.json` is a different fix (input inside expression) | NEW BUT TOUCHES FORK | Same file as fork's inputs view; conflicts in `inputs.rs:97`. 7 files, +1201 lines (mostly tests). | M | M | Take after fork's inputs view check |
| Pine inputs without group under previous group | a8b39fc64 (same commit, release note "declared before them") | `inputs.rs::groups()` groups by `group`, first-appearance order | NEW BUT TOUCHES FORK | Fork `groups()` puts ungrouped under None at its first position. Upstream rule differs; likely only an ordering change. | S | L | Take (bundled with row above) |
| Pine BOM fix | c10c2d0c3 | none (BOM only stripped in asset names) | NEW PORT | Conflict at `src/store/scripts/mod.rs:25` (small). 8 files, +104. | S | L | Take |
| Drawing template: ask before replacing same name | c21cd89e7 | `src/model/drawings/template.rs`, `store/drawing_template.rs` (fork refuses a clash with "already exists") | NEW BUT TOUCHES FORK | Fork rejects, upstream asks to replace. Touches `properties/templates.rs`. Conflicts in po. | M | L | Take (behaviour change is an addition; tell owner) |
| Ctrl/Cmd magnet flip on first point | df64b6259 | `src/ui/drawing/layer` (magnet hover snap `changes/magnet-hover-snap.md`) | NEW BUT TOUCHES FORK | Applies clean (`git apply --check` ok), 2 files, 26 lines. Fork's magnet preview and click model (`click.rs`) may bypass the same path. | S | M | Take, test on fork (shallow) |
| Text on lines not struck through (centered) | 12fd5e096, plus follow-ups 10bdbb186, 824a0f6ae, 09bdddc6b, 9b91c962f (6 px gap) | `ui/drawing/layer/draw.rs` (fork `TEXT_GAP` 4.0) | NEW BUT TOUCHES FORK | 12fd5e096 applies clean (+189 mostly tests). Later four conflict in `draw.rs:77/123`; they rebuild the cut and change gap 4 to 6 px (look change). | M | M | Take 12fd5e096; Owner for gap chain |
| Right-aligned line/ray labels keep distance from price scale | 8114be986, 8f8956027 (test) | `draw.rs` text anchoring | NEW PORT | 8114be986 applies clean (3 files, +65). 8f8956027 needs a missing changes file. | S | L | Take |
| Fibonacci Left/Right labels outside the levels | 8e0ddf448 | `ui/drawing/layer/fib_shapes.rs` (`LABEL_GAP`, `LabelPlace`) | NEW BUT TOUCHES FORK | Conflict `docs/fibonacci-gann-tools.md`; moves the labels in look. Fork look must stay unless owner agrees. | M | M | Owner |
| Option chain calls and puts side by side (Delta, breakeven); Bid/Ask split | ed944586d, 83f278aaa | `src/ui/chart/symbol_picker/options/{mod,rows}.rs` (fork: switch above strikes for calls or puts) | DIFFERENT KEEP FORK (origin covers it) | Fork has a single-side switch built on its Yahoo/Alpaca chain; upstream replaces the layout (21 files, +2120). Owner gains: both sides at once, Delta, theo price, breakeven, time left. Loses: his single-side layout, and fork's per-source work conflicts likely. | L | H | Owner (Lean-to-origin rule) |
| Layout menu: new asset into last-used layout, New layout | b3077e393, 675b26662, 2e15380c6 | `src/workspace/layout/mod.rs`, `workspace/empty_page` (recents), `model/chart/sync` (Symbol sync switch) | NEW BUT TOUCHES FORK | Conflicts in `workspace/layout/mod.rs:268`, `app/tests.rs`. 2e15380c6 changes symbol-sync scope (fork-protected Layout switches). | M | H | Owner |
| Symbol in a Pane (indicator, move compared symbol to pane) | none found in range (only in release-notes of 51/55 and locale commits) | fork compare panes (market pane title, compared market panes) | ALREADY? unclear | Not found in code by subject or -S; could be in an rc.51 commit judged elsewhere. | - | - | Owner (needs sha lookup) |
| Chart shows loading when slow; card says how long it waited | b472c5fe7, 6223180d7 | `card/body.rs` (`loading` arg unused at line 596; `CardState::Loading`) | NEW BUT TOUCHES FORK | Conflicts in pot / agent-guides docs; 6223180d7 touches 18 files (message change). Fork has no slow-load text. | M | L | Take |
| Chart settings tab bar shrinks to fit | 31d800eae | `src/ui/chart/settings*` | NEW BUT TOUCHES FORK | 4 files, +90; conflicts in docs/agent-guides/ui-style.md only. Fork has extra tabs (volume, canvas), so check fit. | S | L | Take |
| Dash only the part of a line the plot shows | 6a064eec1 | `ui/chart/canvas.rs` | NEW BUT TOUCHES FORK | Conflict `canvas.rs:297`. Visible dash fix. | S | M | Take, review |
| Left toolbar labels hide only under toolbar's menus | accf19b95 | left tool sidebar (`tool_sidebar.rs`, fork changed it in favorites reorder) | NEW BUT TOUCHES FORK | Applies clean, 2 files, +152. Fork changed `ToolSidebarInput`. | S | L | Take (shallow) |

Class counts: NEW PORT 3 (BOM, align-right, scroll button basic), NEW BUT TOUCHES FORK 13, DIFFERENT KEEP FORK 2 (timeframe picker, option chain), ALREADY 0, EQUIVALENT REPLACE 0, unclear 1.

Unassigned commits in area: 1343/1456-type moves from chrome - 1363daf0b, 35c75fb75 (counted under scroll button); 4173f9db0 test only; the Pine engine crate move 397ebf9b1, 662072118 (degenview-bars), b36bbaf3a, 622173df1, 9e8aea7a6 (wording pins), 10eeffbdc (serde_json dev-dep) are structural refactors that change `src/pine` paths: every later Pine patch will conflict until taken. These belong to a "structure" decision (Owner: take the crate split first or not at all). Pine alert commits (0779d899d..bb1c31e27 etc.) belong to the alerts area.

## Owner questions
1. Smooth wheel zoom (54084ceb9): fork zooms one step per wheel event at once. (a) keep fork, skip; (b) take easing. Pick: (a) keep, until he has tried it, since it is a feel change.
2. Indicators behind candles (f70946652): (a) skip; (b) take. Pick: (b) only after a look test, since it changes every chart look; fork rule says Owner.
3. Option chain side by side (ed944586d, 83f278aaa): (a) keep single-side switch; (b) take origin's two-sided table (gain Delta, breakeven, theo, time left; lose fork layout and per-source tweaks). Pick: (b) per 2026-12-11 lean-to-origin, after a parity check.
4. Timeframe picker Customize panel (cf3cb2814): (a) keep fork pinned/favorites; (b) take Customize panel. Pick: (a), then re-list after seeing a screenshot.
5. Pine engine crate split (397ebf9b1 and friends): (a) take it first; (b) skip and hand-port Pine patches. Pick: (a), else Pine rows cost a lot more.
6. Layout menu and symbol-sync scope (b3077e393, 2e15380c6): (a) skip; (b) take. Pick: (a) skip 2e15380c6 (touches fork's Symbol sync switch), take the rest only after a look.

## Area C

# AREA C: alerts, watchlist import, locales, MCP (non Fear&Greed), noise

Range `399475b34..upstream/main`. Read-only review; nothing built or run. Effort/Risk are estimates from diff stats and file overlap.

| Feature | Upstream commits | Fork twin | Class | Evidence (max 2 lines) | Effort | Risk | Pick |
|---|---|---|---|---|---|---|---|
| Pine script alerts that run without the chart (Alerts window manages them, survive chart/indicator close, shared candle sockets, queue/crash/gap handling) | 0779d899d c80091610 678d6c280 970979bb0 934262a10 e54583a7a 72bf2d0d9 680ede288 a5a1c418c 12519eaf8 | `src/host/pine/subscription.rs`, `src/model/alert/pine.rs`, `src/ui/alert/script_list.rs` (fork script alerts are chart-fed; `changes/removed-chart-alert-id.json` ties them to a chart) | NEW BUT TOUCHES FORK | Adds `crates/alert-core`, `host/alert/pine_worker.rs`, `pine_delivery.rs`; fork `src/host/alert` has 1 pine mention, no worker. 970979bb0 rewrites 500 lines of `src/pine/runtime/execution.rs`. | L | H | Owner |
| Script alert sheet redesign (settings-list inputs, window over Alerts, Create Alert button in Pine Studio rail, footer note) | 18cdb91ff bb8424d06 740297ed6 00453f470 4ea89bcc7 1287c4f97 bb1c31e27 8b91bb3f8 207a4553c 160fa68c9 | `src/ui/alert/pine_editor.rs` (fork's own sheet, documented in `docs/agent-guides/alerts-webhooks.md` as following the price alert sheet) | DIFFERENT KEEP FORK | Fork has its own sheet look, protected by strong rule; parity not proven. Look/behaviour changes (window over Alerts, new rail button). | M | M | Skip (Owner if he wants the Pine Studio rail button) |
| Alert sound choice (chime/bell/tick), repeat 1/2/3/5, queue, hear-it button, duplicate keeps sound, synced field | 46fe3ddbf 566114df9 b7f9a74bf 6db0fe977 a02e46d72 b2937ab96 ced045151 | `src/service/sound/mod.rs`, `src/model/alert/notification.rs` (`sound_enabled` bool, OS system sound; `Sound::AlertTriggered`) | NEW BUT TOUCHES FORK | Fork: on/off plus system sound only; upstream adds embedded wavs (`assets/sounds/`), a sound card in the editor, one synced field. Touches fork `model/alert/mod.rs` (+250 lines fork-side) and iCloud sync fields. | M | M | Owner (lean-to-origin rule: parity check below) |
| Price alert crossing in either direction (`Crosses`, typed way, MCP, lines both sides) | 46adb9419 69f41ed4b 8e17ef90a | `src/model/alert/` (`CrossesAbove`/`CrossesBelow` only), `draft/mod.rs` | NEW BUT TOUCHES FORK | Fork has no `Crosses`. Touches engine, line alerts, chart context, MCP alert tools; fork has sloped-line and USD-unit alerts to keep. | M | M | Take (after check that sloped/Fib line alerts keep working) |
| Alert banner shows again (drawn in every tab window) | 1d9cfd6b9 | `src/ui/alert/banner.rs`, `SharedBanner` in `src/app/alert`, `changes/alert-banner-visible.md` | ALREADY | Fork fixed it its own way: `alert_banner` shared slot painted in `src/app/window.rs:285`. | S | L | Skip |
| Restart a stale background alert agent after an update | 8e5ae0302 | `src/service/alert/background_service.rs`, `src/app/alert/registration.rs` (both unchanged in fork) | NEW PORT | Upstream touches only registration, runtime, background_service, +5 lines in model/alert; fork files untouched since base. | S | L | Take |
| Watchlist import paste box scrolls (Import button stays in view) | 4573f3241 | `src/ui/watchlist/sidebar/modals.rs` (fork unchanged from base) | NEW PORT | Upstream diff is +36/-8 in `modals.rs` plus tests; applies cleanly, and the user's untracked `watchlist-import.txt` shows long lists matter. | S | L | Take |
| Han, kana, Hangul drawn in every interface language (system font fallback provider) | 255994fe6 | `src/ui/theme/cjk.rs` (fork: Chinese UI and language names only) | NEW PORT | Adds `ui/theme/han_fallback.rs` and `install_han_fallback` in `theme/mod.rs`; fork has no fallback for CJK typed under non-zh UI. Watch the editor-font path in `install_fonts`. | M | M | Take |
| Polish interface language | 5af415507 00d986e9f beefbc6b0 0d508ceed 526a8fe83 c535314d1 d978b150a 49dbd0bb8 d400ad40e (+ Polish text in c1d911bec) | none (`assets/locales` has de es hi ru zh) | NEW PORT | `pl.po` is 27k lines; fork-only strings will be untranslated (English fallback) until translated. Packaging, language registration and docs need the fork's de/es/hi/ru/zh set kept. | M | M | Take |
| Traditional Chinese (zh-Hant) interface language | ab9bc7849 e0f022c60 e31b6b94e 2e43b5af4 | none (fork `zh.po` is Simplified) | NEW PORT | Adds `zh-Hant.po` (25k lines), Windows `.isl`, flatpak, locale negotiation in `src/i18n/locale.rs`, font subset +800 bytes. Fork-only strings fall back to English. | M | M | Take |
| MCP server failures, notices and permission names worded in the language in use | 874596247 e01375718 9b9c70d23 2053d8d7c | `src/mcp/mod.rs`, `src/host/mcp/mod.rs` (English `format!` strings) | NEW BUT TOUCHES FORK | Rewrites `mcp/mod.rs` (+45/-19), `tls.rs` (132 lines), `model/mcp`; adds about 230 lines to each .po. Fork MCP has extra tools/strings, so po merge conflicts likely. | M | M | Take (low priority) |

Counts: ALREADY 1, EQUIVALENT REPLACE 0, DIFFERENT KEEP FORK 1, NEW PORT 5, NEW BUT TOUCHES FORK 4 (total 11 rows).

## Point-by-point where origin covers a fork feature (alert sound)
Loses with origin's version: fork's plain on/off using the operating system's own alert sound (Funk, SystemExclamation) would turn into one of three bundled sounds, unless the port keeps "system sound" as a fourth choice. Gains: choice of chime/bell/tick, 1/2/3/5 repeats, a sound queue (no overlapping), a button to hear it, per-alert sound that duplicates keep. Look differs (new sound card in the editor), so it is not EQUIVALENT.

## Noise commits
Tests/fmt/clippy/docs/release/lock only (no feature): 27a4a3a15 a8532378f 165868c23 e0f022c60 adb323a76 9e83d60f1 9b99abd12 1a29ab950 576755d16 8f8956027 4378702ec 517be0642 29e46e590 e5caa2c9f (removes 298 low-value tests; fork keeps its own tests, skip) d5d5284da 9893ddc41 a68df627a (live tests of shared sockets; only needed if the Pine alerts row is taken) 66684f86f cd7dec3a0 d7152bcd1 7b54f32b1 7b1929a81 (release bumps) 2e8874085 e223bff75 024f7ba7d 541224c1b 2275d3d19 (lock/crate pins) c1d911bec (changelog texts hi/pl/zh-Hant).

## Unassigned commits (fit no area C row)
9f8f1784b (layers icon redesign), 622173df1 662072118 9e8aea7a6 (bars crate / chart-kind names refactor), 9054acc46 e56ac2454 (dong paper currency), b4fdbe724 b472c5fe7 6223180d7 (busy-wait wording, chart loading), 2345d0810 8aa876e67 (shared Alpaca trade socket, brokers), 35c75fb75 1363daf0b accf19b95 31d800eae (chart chrome), b3077e393 675b26662 2e15380c6 (layouts). All belong to the broker/chart helpers or need an owner pick of an area.

## Owner questions
1. Independent Pine alerts (alert survives chart close, background worker): (a) take it, port the worker and runtime and keep the fork's script sheet and Alerts pane look; (b) skip for now. Pick: (a) but as its own branch, last, because it is L effort, High risk and changes the Pine runtime. Note that today a fork script alert is tied to its chart.
2. Alert sound: (a) port upstream's choice and repeat with "system sound" kept as the default so nothing changes until he picks; (b) keep the fork's on/off sound. Pick: (a).
3. Script alert sheet redesign: (a) keep the fork's sheet, port only the "Create Alert" button in Pine Studio's rail; (b) skip all. Pick: (a) only if he uses Pine Studio often; else (b).

## Status 2026-12-18, batch 2

- Ported: watchlist ticker-only display, price alert Crossing (first two commits), Fear & Greed MCP tool, scroll to most recent bar, Han/kana/Hangul fallback.
- Reverted: Polish and zh-Hant (catalog test needs every fork string translated).
- Deferred: 8e17ef90a typed Way (needs origin alert sounds).
- Skipped by owner: Vietcap + dong, Tadawul.
