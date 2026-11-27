# Paper trading of Binance USDⓈ-M perpetuals — implementation plan

Status: plan only (no code changed). Follows `docs/plans/binance-perpetuals/plan.md` (merged to
`main` at `edd801b4`), whose decision D18 kept `DataSource::BinanceUsdm` ("Binance Futures") out of
paper trading. This plan lifts D18 with a real perpetual model.

## TL;DR

- Binance Futures charts become paper-tradable as a new asset class `PaperAssetClass::Perpetual`:
  **isolated margin, one-way positions**, leverage 1-125× chosen per market in the order sheet
  (account default 20×, capped by a bundled maintenance-margin bracket table), Binance VIP 0 fees
  (maker 0.02 %, taker 0.05 %, editable per account).
- Fills stay on the chart's last price (as every paper market); P&L, return, margin and
  **liquidation run on Binance's mark price** (`<symbol>@markPrice@1s`, public, no key).
- **Funding** is charged from Binance's own funding history (`/fapi/v1/fundingRate`: exact rate and
  mark per event), live about 15 s after each funding time, and on open for the time the app was
  closed or asleep. The same catch-up replays the last-price bars (stop-loss, take-profit, as live paper
  judges them) and the mark-price bars (liquidation) of the gap, so a stop-loss, take-profit or
  liquidation that would have happened while closed happens on open, in time order.
- Liquidation closes the whole position at its liquidation price and costs exactly its isolated
  margin (Binance's outcome), with a notice, the fill sound and a "Liquidated" trade.
- Older builds cannot read any row holding a perpetual (new enum value), so their strict paper
  read refuses to load and never re-saves (nothing stripped); ships as a **release candidate**.
- No new crates. 12 packets (P6 is split into P6a and P6b), each one Sonnet helper. Critical path:
  P1 → P2 → P3 → P4 → P6a → P6b → P7 → P8 → P10 → P11 (P5 beside P3/P4, P9 beside P8).
- Review log: Reviewed by Momus (OKAY) and Oracle (5 FAIL fixed) on 2026-11-26.

## Context

### Verified facts (read on `main` @ `edd801b4`)

Re-grep before editing: the quoted anchor text is authoritative, line numbers approximate.

| Fact | Where |
| --- | --- |
| `supports_paper_trading` is `!matches!(self, Self::CoinMarketCap \| Self::BinanceUsdm)`; tests assert BinanceUsdm false | `src/model/market/source.rs:234-238`, tests `:365-367` |
| `PaperAssetClass { Stock, Crypto, Forex, Futures, Prediction }`, serde snake_case, `#[default] Stock`; matched only in `PaperLeverageConfiguration::leverage` | `src/model/paper/mod.rs:32-38`, `:159-169` |
| `PaperFillPriceSource { BidAsk, LastPriceFallback, BarFallback }` `:106`; `PaperOrderRole { Entry, TakeProfit, StopLoss }` `:89`; role matched in `src/mcp/paper/mod.rs:~125-130`, `src/model/paper/format.rs:70-76`, `src/trading/paper/backend.rs:120-133`, `src/ui/paper/chart_trading.rs:132-140` | `src/model/paper/mod.rs` |
| `PaperAccountSettings` (commission, per-class leverage, slippage, chart toggles), all `#[serde(default)]` | `mod.rs:172-206` |
| `PaperInstrument::chart`: asset class from source (Alpaca Stock, prediction, else Crypto); key `"{display_name}:{symbol}"` (so `Binance Futures:BTCUSDT`); quote currency always Usd; tick 1e-8 | `mod.rs:236-276` |
| Structs that gain fields: `PaperOrderRequest` `:313`, `PaperOrder` `:343`, `PaperFill` `:389`, `PaperPosition` `:407`, `PaperClosedTrade` `:502` (`net_pnl` `:521`), `PaperTradingSnapshot` `:557`, `PaperTradingError` `:579` (`message` `:599`) | `src/model/paper/mod.rs` |
| Engine is cash-based: margin is a reservation; cash moves only by realized P&L and commission. `metrics` (`:430`): equity = cash + unrealized; position margin = qty × exit price / class leverage; available = equity − position margin − orders margin | `src/model/paper/engine.rs` (1807 lines) |
| Engine anchors: `submit` `:180`, `try_accept` `:239` (calls `self.evaluate(order.id, Some((take_profit, stop_loss)))` `:264`), `modify` → `self.evaluate(order.id, None)` `:347`, `process_except` `:365` (`self.evaluate(id, None)` `:394`), `unrealized_pnl` `:488`, `evaluate` `:502`, `fill` `:586` (fill `timestamp: now_ms()`), `apply_position` `:672`, `create_bracket_children` `:767`, `append_bracket_child` `:818`, `rebalance_protection` `:895` (cancels protection once the position is gone), `validate` `:949`, `reference_price` `:1014`, `reducible_quantity` `:1039`, `leverage` `:1072`, `funds_needed` `:1083`, `available_excluding` `:1108`, `check_fill_funds` `:1122`, `liquidation_price` `:1167` (misnamed: it is the bid/ask/last exit price), `commission` `:1271`, `now_ms` `:1315`, tests `:1345` | `src/model/paper/engine.rs` |
| Strict paper read: any row that fails to decode fails the whole read | `src/store/paper.rs:21-35` |
| `PaperHost::load` sets `load_error` on a failed read; `process_quote` and `apply_for` refuse while it is set (no save). v0.5.1 has the same (`src/paper_host.rs:63, :229, :358`; `src/store/paper.rs:24-32` strict) | `src/host/paper/mod.rs:89-145, :372-376, :~525` |
| `PaperHost` fields `:35-52`; quotes cleared on load `:108`; `reload` keeps quotes `:147-177`; `tracks` `:179`; `mark` `:260`; `return_ratio` `:273`; `process_quote` persists only when a working order exists `:372-438`; `market_against_position` `:~480`; `apply_for` (candidate engine, integrity, save, publish) `:~515-598` | `src/host/paper/mod.rs` (615 lines) |
| iCloud: one record per account bundle of raw JSON rows; apply refuses a bundle whose rows do not decode (`keep(record, "invalid")`) and never overwrites an unreadable local account (`local_unreadable`) | `src/sync/engine/apply/paper.rs:~22-55`, `src/sync/record/paper.rs:13-33` |
| Paper quotes come from charts: `sync_paper_quotes` per workspace frame, candle close when `bars_are_real_time`, skips unsupported sources | `src/workspace/trade/paper.rs:19-75`; gate `:129-131`; tests `:236-244` |
| Shared order sheet: `TicketCaps` (`src/trading/model.rs:~114-135`), `TradeDraft` (`src/trading/draft.rs:~40-73`, `fit_to(caps)` `:~110`), `Estimate` (`draft.rs:~170-182`); literals: `trading/broker/backend.rs:352, :828`, `trading/confirm.rs:109, :137`, `trading/draft.rs:233`, `trading/paper/backend.rs:318, :396` | `src/trading/` |
| Paper backend: `instrument` refuses unsupported sources `:140-157`; `paper_ticket` sets `ticket.leverage` from the class `:161-211`; `market` caps `:294-334`; `check` estimate `:366-406`; `preview` `:435` | `src/trading/paper/backend.rs` |
| Ticket figures: `market_price` `:314`, `valuation_price` `:324`, `notional` `:332`, `required_margin` `:344`, `estimated_fee` `:351`, `issues` `:383`, `request` `:446`; `TicketDraft` fields `:208-231` | `src/model/paper/ticket.rs` (900 lines) |
| Sheet summary rows (Order value, Trading fee, Margin, Total) `:~378-425`; options and time-in-force dropdown `:~430-470` (`paper::form::dropdown_field_with` → `kit::fitted_menu`, `src/ui/paper/form.rs:156, :232`) | `src/ui/trade/order_sheet/form.rs` (564 lines) |
| Positions table: 9 fixed columns `:288-298`; `PositionsInput` closures `:257-265` | `src/ui/paper/tables.rs` (946 lines) |
| Chart overlay `OverlayPosition` `:186`, `PaperCardState.positions: Vec<(PaperPosition, f64)>` `:532-600`; fed by `configure_paper_cards` | `src/ui/paper/chart_trading.rs`, `src/workspace/trade/paper.rs:77-120` |
| Account sheet: one leverage text applied to every class `:239-245`; `LEVERAGE_PRESETS` `:20` | `src/ui/paper/account_sheet.rs` (688 lines) |
| Panel shows the `owned_elsewhere` note and the `last_error` banner | `src/ui/paper/panel/mod.rs:239-246` |
| MCP: `paper_source` refuses BinanceUsdm `:167-178` (test `:646`); `PlaceOrderParams` `deny_unknown_fields` `:92-130`; tool descriptions `:307, :337`; infos and builders `src/mcp/paper/mod.rs:199-240` (position), `:242-275` (order), `:306-335` (fill); `place_paper_order` bridge `src/host/mcp/paper.rs:333` | `src/mcp/paper/` |
| Socket feeds on a lease: `service::stream::{Stream, Worker, Lease}`; per-key feeds `host::lease_map::LeaseMap`; templates `src/host/taker_flow/mod.rs` (`LeaseMap<String, …>` per asset), `src/service/taker_flow/binance.rs` (fstream `/market/ws/<s>@aggTrade`) | `src/service/stream/mod.rs`, `src/host/lease_map/mod.rs` |
| Futures provider: `USDM` endpoints `:30-36`, `is_location_block` `:78`, `LOCATION_BLOCK` `:82`; `/market/stream` kline socket verified live by the earlier plan | `src/service/market/binance.rs`, `src/service/market/live/binance.rs:8-23` |
| Background jobs: `service::work_queue::start_for(source, …)` (`:281`) returns a `Pending` polled per frame | `src/service/work_queue.rs` |
| App ticks: `self.tick_broker_notices(); self.tick_paper_sound();` `src/app/mod.rs:457-458`; bodies `src/app/background.rs:19-65` (notice → `workspace.announce` + `macos_notifications::notify_async`); app-wide hosts as fields `src/app/mod.rs:148, :410`; `let paper = Arc::new(Mutex::new(PaperHost::load(…)))` `:222` | `src/app/` |
| Literal sites that gain fields (compiler-driven, E0063): `PaperOrderRequest {` 30 in 12 files, `PaperOrder {` 12/6, `PaperPosition {` 11/8, `PaperClosedTrade {` 8/5, `PaperTradingSnapshot {` 10/8, `PaperFill {` 2/3 | `git grep -nF "<Type> {" main -- src` |
| Layering test module `src/layout_tests.rs` (`cargo test --lib layout_tests`); `thiserror` is already a dependency | `src/lib.rs:9`, `Cargo.toml:49` |

### Binance USDⓈ-M facts used (checked from this machine 2026-11-26, not geo-blocked)

- `GET /fapi/v1/premiumIndex?symbol=BTCUSDT` (no key): `markPrice`, `indexPrice`, `lastFundingRate`,
  `nextFundingTime`, `time`. Without `symbol`: every market (959 rows).
- `GET /fapi/v1/fundingRate?symbol=&startTime=&endTime=&limit=1000` (no key): rows
  `{"symbol","fundingTime","fundingRate","markPrice","rateType"}`. `fundingTime` is NOT on the round
  second (`1795651200003`, `1795680000001`): keep it as given (only a sort key floors it to the second); `startTime = funded_through + 1`
  returns only later events (verified: `[]` right after the last one). Its limit is shared,
  500 per 5 min per IP. An unknown symbol answers HTTP 400 `{"code":-1121,"msg":"Invalid symbol."}`.
- `GET /fapi/v1/fundingInfo` (no key) lists only symbols with non-default settings (833: 4 h 465,
  8 h 364, 1 h 4; BTCUSDT and ETHUSDT 8 h). Not needed: funding comes from the history.
- `GET /fapi/v1/markPriceKlines?symbol=&interval=1m|1h&startTime=&endTime=&limit=1500` (no key):
  rows `[openTime,"open","high","low","close","0",closeTime,…]`; weight 10 at 1500.
- `GET /fapi/v1/klines?symbol=&interval=1m|1h&startTime=&endTime=&limit=1500` (no key): last-price bars,
  the same row shape; the series a chart draws and live paper fills and protects on (F5).
- `GET /fapi/v1/leverageBracket` is SIGNED: without a key it answers HTTP 401
  `{"code":-2014,"msg":"API-key format invalid."}` (verified).
- `exchangeInfo` has per symbol `maintMarginPercent` / `requiredMarginPercent`, but they are
  placeholders: `2.5000` / `5.0000` on all 958 perpetuals (verified). Also `liquidationFee`
  (0.0125-0.015), `PRICE_FILTER.tickSize`, `LOT_SIZE`, `MIN_NOTIONAL` (not used, D19).
- Mark stream: `wss://fstream.binance.com/market/ws/<symbol lower>@markPrice@1s`, payload
  `{"e":"markPriceUpdate","E":ms,"s":"BTCUSDT","p":mark,"i":index,"P":settle est.,"r":funding rate,"T":next funding ms}`
  (numbers as strings, `E`/`T` integers). P5 verifies the `/market/ws/` path with an ignored live
  test (fallback `/ws/`), as the kline and aggTrade sockets were.
- Funding fee = position notional at mark × funding rate; longs pay when the rate is positive; only
  positions open at the funding timestamp pay. Fees (USDⓈ-M, VIP 0): maker 0.0200 %, taker 0.0500 %.
  A new symbol's default leverage on Binance is 20×.
- Isolated liquidation (one-way), Binance's formula with wallet = isolated margin M, quantity Q,
  entry EP, bracket maintenance rate r and maintenance amount cum:
  long `LP = (Q·EP − M − cum) / (Q·(1 − r))`, short `LP = (Q·EP + M + cum) / (Q·(1 + r))`.
  At LP the margin balance equals the maintenance margin `Q·LP·r − cum`; Binance's isolated
  liquidation takes it, so the trader loses exactly M.
  Worked: long 1 BTC at 60,000, 20× → M = 3,000, r = 0.004, cum = 0 → LP = 57,000 / 0.996 =
  57,228.9157; short → LP = 63,000 / 1.004 = 62,749.0040.
- Geo-block: `fapi` / `fstream` answer HTTP 451 (sometimes 403) from restricted places
  (`binance::is_location_block`).

### Branch and worktree

The current checkout (`feat/pine-strategy-lab-backtest`) holds unrelated uncommitted work and is
never touched. Execution happens in its own worktree from `main`:

```bash
git -C C:/Backup/CoDiNG/Trading/degenview worktree add ../degenview-perp-paper -b feat/perp-paper-trading main
```

All edits, builds (that worktree's own `target/`) and commits happen in
`C:/Backup/CoDiNG/Trading/degenview-perp-paper`. Remove the worktree after the merge
(`tools/clean-worktrees.sh --remove-merged`).

### How to run (every helper brief carries this block)

- Read `AGENTS.md`, `docs/agent-guides/core.md`, `docs/agent-guides/storage.md`, this plan's
  Context + Decisions + its own packet, and the guides the packet names. Line numbers are
  approximate; quoted anchors decide.
- Build env, in every Bash call:
  `export PATH="/c/Users/user/.tools/w64devkit/bin:$HOME/.cargo/bin:$PATH"; export RUSTFLAGS="-L native=C:/Users/user/.tools/mingw-shim"; export CARGO_INCREMENTAL=0`
  (the disk is low). Always `--locked`. Edition 2024. Never `cargo fmt` (it writes); format only the
  files you touched: `rustfmt --edition 2024 <file>`. `rg` is not on PATH: use `git grep -n`.
- PROGRESS: append `- HH:MM · <who> (<model>) · ctx <N>k · <event>` to the session progress file
  (path given in the brief; it lives in the main checkout's `.claude/progress/`) at the start and end
  of each step and before and after each build or test.
- Never launch the app. No network in default `cargo test` (recorded JSON as `const &str`); live
  tests are `#[ignore]`. No new crates, no git dependencies; `Cargo.toml`/`Cargo.lock` unchanged.
- UI: flat, never blue, menus via `kit::fitted_menu` (or `paper::form::dropdown_field_with`), colour
  only for state (`theme::DOWN` / `theme::UP` / `Tone`). Finished work only: no TODO, stub or debug
  output.
- Each packet ends with the crate compiling, its Check green, its Done greps true and one commit with
  the packet's message (ending with the attribution line the session gives). Report in ≤ 15 lines.

### Extra anchors

| Fact | Where |
| --- | --- |
| `engine.rs` must become `engine/mod.rs` to get a child file (rule "`mod.rs`, not `foo.rs` + `foo/`"; `layout_tests.rs` enforces it) | `docs/agent-guides/core.md` Naming |
| `same_ledger` compares listed fields only (quotes excluded) | `src/host/paper/mod.rs:~55-66` |
| `store.paper_trading()` builds `PaperTradingSnapshot { … }` field by field | `src/store/paper.rs:22-34` |
| Export headers `FILLS_HEADER` / `TRADES_HEADER` | `src/model/paper/export.rs:15-16` |
| Integrity checks (structural only) | `src/model/paper/integrity.rs` |
| `TicketDraft.commission` is a `PaperCommissionConfiguration`; `Percentage { value }` is percent of notional | `src/model/paper/ticket.rs:216, :351-362` |
| Formatters `format::price(value, &instrument)`, `format::money`, `format::signed_money` | `src/model/paper/format.rs:191, :210, :237` |
| Account sheet builds `settings` from `base_settings` | `src/ui/paper/account_sheet.rs:~230-255` |
| `docs/icloud-sync.md` "Newer versions" table (`binance_usdm` row `:193`) | `docs/icloud-sync.md:~180-195` |
| Paper-trading quotes section | `docs/agent-guides/market-data.md:248-259` |
| MCP paper-writes rule | `docs/agent-guides/mcp.md:207-213` |
| Module tables | `docs/architecture/modules.md` (`model/` `:92`, `trading/` `:211`, host and service tables) |

## Decisions

- **D1 Scope.** `supports_paper_trading` becomes `!matches!(self, Self::CoinMarketCap)`: Binance
  Futures charts trade on paper as perpetuals. TradingView `BINANCE:X.P` charts keep today's
  spot-style paper trading (no mark, funding or liquidation). Reason: only Binance gives the public
  mark and funding data; TradingView's feed has neither.
- **D2 Asset class.** New `PaperAssetClass::Perpetual` (serde `"perpetual"`), set by
  `PaperInstrument::chart` for `DataSource::BinanceUsdm`. Reason: one switch for every perpetual rule,
  and every row carrying such an instrument is unreadable to all older builds (D14).
- **D3 Margin mode: isolated, one-way, for v1.** No cross margin, hedge mode or add/remove margin.
  Reason: a paper account also holds stocks and spot; cross would liquidate perpetuals over unrelated
  losses, and isolated gives a liquidation price per position that only funding moves.
- **D4 Leverage.** Chosen per market in the order sheet (presets 1, 2, 3, 5, 10, 20, 25, 50, 75, 100,
  125, filtered to the bracket maximum); remembered per instrument in the account
  (`perpetual.leverage_by_instrument`, written by the engine on submit), else the account default
  (20×). While a position is open on the market the sheet shows its leverage locked ("Set when the
  position opened. Close it to change."); a request with another leverage is refused
  (`LeverageLocked`); adds, reverses, closes and bracket children use the position's leverage.
  Reason: Binance users pick leverage per symbol; locking avoids re-margining an open position.
- **D5 Fees.** Perpetual fills charge the account's perpetual maker/taker rates (defaults maker
  0.0200 %, taker 0.0500 %), never the account's general commission. Maker = a `Limit` order filled
  by a later quote (from `process_except`: it rested); taker = market, stop, stop-limit, and any
  order that fills inside `submit` or `modify`. The fill records `liquidity`. Reason: Binance's VIP 0
  schedule; resting vs taking is what decides it there.
- **D6 Prices.** Fills keep the chart price (`sync_paper_quotes`). Unrealized P&L, return, margin
  ratio and liquidation use the mark; with no mark yet, P&L falls back to the exit price
  (bid/ask/last). Liquidation acts only on a mark received at most 10 s ago (`MARK_MAX_AGE_MS = 10_000`), measured from
  the local time the socket thread stored it (`received_ms`), never from Binance's event time `E`, so a wrong
  Mac clock cannot freeze or prolong liquidation (F4); `E` keeps ordering marks and bars. An
  order that adds exposure is refused without such a mark: "Waiting for Binance Futures' mark price."
  (`PaperTradingError::NoMarkPrice`), and an order whose resulting liquidation price that mark has
  already reached is refused too (`WouldLiquidate`, N7). Reason: Binance values and liquidates on the mark; a position
  must never open unwatched.
- **D7 Mark feed.** `host::perpetual::PerpetualHost` (app-wide, one instance) keeps one socket per
  symbol (`LeaseMap`, `<s>@markPrice@1s` on `/market/ws/`). Demand: every perpetual position (any
  account; mirrors for display), every working perpetual order, and every Binance Futures chart drawn
  (`PaperHost::want_marks`, renewed per frame by `sync_paper_quotes`, lapsing after 3 s). Reason: the
  existing lease pattern; a chart needs a mark before its first order.
- **D8 Maintenance margin.** Bundled tier tables in `model/paper/perpetual/brackets.rs`: Table A for
  `BTCUSDT` (`ETHUSDT` shares it only if P2 step 1a confirms that, else it gets its own table),
  provisional Table B for every other symbol (values in P2, verified or marked "unverified"). The
  bracket is picked by the position's notional at its entry price (the liquidation price also checks the
  bracket at the notional it lands on, N5); its maximum leverage caps the order's
  leverage (`LeverageTooHigh`); the maintenance amount is derived (`cum₁ = 0`,
  `cumₙ = cumₙ₋₁ + floorₙ·(rₙ − rₙ₋₁)`), never typed. A position above the last tier's cap is refused
  (`PositionTooLarge`). The UI says "Liq. price (est.)". Reason: `leverageBracket` needs an API key
  (401) and `exchangeInfo`'s `maintMarginPercent` is a placeholder (verified); a bundled table works
  offline and errs early, not late.
- **D9 Isolated accounting.** Isolated margin M = quantity × fill price / leverage on open; an add adds
  its own initial margin; a partial close releases M in proportion; a reversal starts a fresh M for the
  remainder. Funding moves cash, realized P&L and M by the same amount (M is floored at 0 only as an integrity guard: a payment that leaves the
  position at or past its liquidation price liquidates it, D11). Metrics:
  `position_margin` counts M for perpetuals; `available_funds` excludes perpetual unrealized P&L
  (`cash + Σ unrealized(non-perp) − Σ margin(non-perp) − Σ M − orders margin`, floored at 0); equity
  includes all unrealized P&L. Return for a perpetual = unrealized / M (Binance's ROE). Reason:
  Binance's isolated semantics in a cash-based engine without moving cash around.
- **D10 Liquidation.** When a fresh mark reaches the liquidation price (long ≤, short ≥), the engine
  closes the whole position at the liquidation price: an order with the new role
  `PaperOrderRole::Liquidation` (kind Market, leverage of the position, filled at once), a fill with
  source `PaperFillPriceSource::MarkPrice` and liquidity taker, commission = the margin balance left at
  that price (`max(M + gross, 0)`, the clearance), so the liquidation itself costs exactly the remaining M (the trade's net P&L is −(initial margin) − entry fee, since funding already reduced M). The closed trade gets
  `liquidated: true`; `rebalance_protection` cancels its protection; the journal says
  "Liquidated BTCUSDT long 0.5 at 57,228.92 (mark 57,226.10): isolated margin 3,000.00 lost"; the host
  queues a notice (focused-tab message + system notification); the fill sound plays (it counts as a
  fill). Reason: Binance's isolated outcome, explained in place.
- **D11 Funding.** Always from `/fapi/v1/fundingRate` history: payment = signed quantity × event mark ×
  rate (positive = paid), on the quantity held at the funding time (F2). A fill that changes a
  perpetual position records `pending_funding` segments `(after_ms, until_ms = fill time, quantity
  before)` on the position (a position that closes or reverses hands them to its closed trade), so an
  event is charged on the segment holding its time, else on the current quantity; a close seconds after
  the funding time still pays it, on the closed trade. Only events with `fundingTime > funded_through_ms`
  count (set to the fill time on open, reset on reversal), ordered by `funding_key` (the time floored to
  the second, F1). Every funding fetch, live or catch-up, starts at `min(funded_through_ms)` of the
  symbol's owned positions (F3). Live: a funding job is due whenever `oldest_funded_ms < due_funding[symbol]`
  (the largest `next_funding_ms` seen that is now in the past) and `now ≥ due + 15 s`, with the normal
  backoff; there is no fixed number of tries, the state keeps it due until the event is applied. A
  payment that leaves the position at or past its new liquidation price liquidates it at the event's
  time (N1). Every interval (1 h / 4 h / 8 h) works unchanged. An event with an empty or unparsable
  `markPrice` uses the open of the 1 m mark bar starting at its time (fetched in the same job). Reason:
  exact rates and marks, the right quantity, one code path for live and catch-up.
- **D12 Catch-up.** When an owned perpetual position comes under watch and its mark has not been acted
  on for more than `MARK_MAX_AGE_MS` (10 s: start, wake, socket gap, take-over; N2), one job per symbol
  fetches funding history from `min(oldest funded_through_ms, oldest checked_through_ms)` (F3), last-price
  bars (`/fapi/v1/klines`, F5) and mark-price bars (1 m when the gap is ≤ 24 h, else 1 h) from `min
  checked_through_ms` to now. The engine walks them in time order, merging funding events (by
  `funding_key`, the time floored to the second) with bars (by `open_ms`), funding first on ties (F1):
  funding at its time; per bar, the adverse levels crossed in the order the price meets them (long: the
  higher of stop-loss and liquidation first; short: the lower), then take-profit. Stop-loss and
  take-profit are judged on the last-price bar, as live paper does; liquidation on the mark bar. A bar
  opening before `checked_through_ms` holds time already watched, so it can only liquidate (N4). Fills are
  at the order's price (a stop the bar opened past fills at the worse of stop price and bar open;
  stop-loss taker, take-profit maker), liquidation as D10, all with source `MarkPrice` and the bar's open
  time as the fill time. While a symbol's catch-up is pending its live marks are stored and shown but not
  acted on; when it is applied the stored latest mark is processed once more with act = true (N2). Entry
  orders never fill retroactively (unchanged paper rule). Reason: what Binance would have done while the
  app was closed, conservative where a bar cannot tell.
- **D13 Persistence.** No save per mark tick. `checked_through_ms` advances in memory with each fresh
  mark and is saved with the next ledger change (fill, funding, liquidation, catch-up, user action).
  Reason: rewriting every paper table (80 ms at 5,000 fills) plus an iCloud upload per tick is too
  costly; the catch-up re-checks at most the time since the last save. A `reload` (an iCloud change from
  another Mac) keeps the larger of the stored and in-memory `checked_through_ms` of each position (N3).
- **D14 Saved data and older builds.** New fields are `#[serde(default)]` and left out while empty
  (`skip_serializing_if`): `PaperAccountSettings.perpetual` (when default),
  `PaperOrderRequest.leverage` / `PaperOrder.leverage`, `PaperFill.liquidity`,
  `PaperPosition.perpetual` (with `pending_funding` empty), `PaperClosedTrade.funding` (0) /
  `liquidated` (false) / `pending_funding` (empty). Spot and stock
  rows stay byte-identical. Every row with a perpetual instrument holds `"asset_class":"perpetual"`
  (and `"source":"binance_usdm"`), which no older build decodes: its strict read sets `load_error` and
  it never saves paper data; an iCloud bundle with such rows stays in its inbox (`invalid`). Accepted
  loss: an older build that re-saves an account with no perpetual rows drops the remembered leverages
  and fee overrides (they return to defaults). Ships as a MINOR release candidate. Reason: AGENTS.md
  release table (store schema, possible data loss).
- **D15 Geo-block.** HTTP 451/403 from the mark socket or the funding/mark REST is
  `PerpetualError::LocationBlocked`. The paper panel shows one line: "Binance Futures is not available
  from your location: funding and liquidation of N paper positions wait until it is." Jobs retry every
  5 min; nothing is charged or liquidated meanwhile; the next catch-up covers the gap. New perpetual
  orders are impossible (no chart price, no mark). Any other failure: "Binance Futures did not answer:
  funding and liquidation of N paper positions wait until it does." with backoff 30 s doubling to
  5 min. Reason: a blocked user keeps the positions and loses nothing Binance would not have taken.
- **D16 UI.** Order sheet: a "Leverage" dropdown (only when `TicketCaps.leverage` is set), the
  "Margin" row (isolated margin) and a "Liq. price (est.)" row. Positions table: side tag
  "LONG 20×"/"SHORT 5×"; columns "Liq. price (est.)", "Margin", "Funding" only when a listed position
  is a perpetual ("—" for the others); Return = ROE. Trades table: a "Liquidated" tag (Bad tone); net
  P&L includes funding. Chart: a dashed line at the liquidation price with a "Liq." pill in
  `theme::DOWN`. Account sheet: a "Perpetual futures" section (default leverage, maker %, taker %).
  Paper panel: the D15 status line under the owner note. Reason: what a Binance user looks for, in the
  app's flat style.
- **D17 MCP.** `degenview_place_paper_order` takes optional `leverage` (integer 1-125; only for source
  `binanceusdm`, otherwise `INVALID`). Position info gains `perpetual` (leverage, margin_mode
  `"isolated"`, isolated_margin, maintenance_margin, liquidation_price, mark_price, funding_paid,
  funding_rate, next_funding_time); order info `leverage`; fill info `liquidity`; trade info
  `funding`, `liquidated`; role `"liquidation"`, price source `"mark_price"`. New fields are omitted
  for other markets. Reason: an agent must see the risk figures the panel shows.
- **D18 Changelog.** New fragment `changes/perp-paper-trading.md`, one line:
  `new: Binance Futures perpetuals can be paper traded with leverage, isolated margin, funding every few hours and liquidation at the mark price.`
  Reason: a new capability, distinct from `crypto-perpetuals.md` (charting).
- **D19 Contract specs.** No lot size, tick or minimum notional from `exchangeInfo`: perpetual
  instruments keep `PaperInstrument::chart`'s defaults, as spot paper does. Reason: paper spot does
  not enforce venue filters either; one less network dependency before an order.
- **D20 Module layout.** `model/paper/perpetual/{mod.rs, brackets.rs, margin.rs, funding.rs,
  catch_up.rs}` (pure, inline tests); `model/paper/engine.rs` → `model/paper/engine/mod.rs` +
  `engine/perpetual.rs`; `service/perpetual/{mod.rs, binance.rs}`; `host/perpetual/mod.rs`;
  `host/paper/perpetual.rs`. Reason: one concern per file; `model/` stays I/O-free (layout tests).
- **D21 Ownership.** Only the Mac that runs an account (not in `PaperHost::elsewhere`) charges
  funding, liquidates and catches up for it; mirrors show marks only. Taking an account over makes its
  positions due for catch-up. Reason: iCloud's one-active-Mac rule.
- **D22 Export.** The trades CSV appends `funding,liquidated` after its existing columns. Reason:
  existing column positions stay where scripts expect them.

## Packets

Order: P1 → P2 → P3 → P4 → P6a → P6b → P7 → P8 → P10 → P11; P5 may run beside P3/P4 (it touches only
`src/service/perpetual/` and one line of `src/service/mod.rs`), P9 beside P8 (only `src/mcp/`,
`src/host/mcp/`). Helpers sharing the worktree run in parallel only if each commits before the other
starts a build; otherwise in sequence. Every helper reads the "How to run" block first.

### P1: model types (asset class, perpetual state, new fields)

Extra reading: `docs/icloud-sync.md` "Newer versions" (`:~180-200`) and "Portfolios and paper trading".

Files and anchors:
- `src/model/paper/mod.rs`: enums `:32`, `:89`, `:106`; `PaperLeverageConfiguration::leverage`
  `:159-169`; `PaperAccountSettings` `:172-206`; `PaperInstrument::chart` `:236-276`; structs `:313`,
  `:343`, `:389`, `:407`, `:502` (`net_pnl` `:521`), `:557`; `PaperTradingError` `:579-620`; tests at
  the end.
- `src/model/paper/format.rs:70-76` (`PaperOrderRole::badge_text`); `src/model/paper/integrity.rs`;
  `src/model/paper/export.rs:15-16` and the trade row writer (`:~150-165`).
- `src/store/paper.rs:22-34` (snapshot literal).
- Compiler-forced only (E0063 / E0004), one line per site, any file: every struct literal of the
  types above and every exhaustive match on `PaperOrderRole`, `PaperFillPriceSource`,
  `PaperAssetClass` (`src/mcp/paper/mod.rs:~125-130` and `:~329`, `src/trading/paper/backend.rs:120-133`,
  `src/ui/paper/chart_trading.rs:132-140`).

Steps:
1. `PaperAssetClass::Perpetual` (last variant). `PaperLeverageConfiguration::leverage`:
   `PaperAssetClass::Perpetual => 1.0` with a doc line "perpetual leverage lives on the order and the
   position (`PaperPerpetualSettings`)".
2. `PaperOrderRole::Liquidation` (last); `PaperFillPriceSource::MarkPrice` (last). New
   `#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)] #[serde(rename_all = "snake_case")] pub enum PaperLiquidity { Maker, Taker }`.
   Badge text for `Liquidation`: `"LIQ"` (and "Liquidation" wherever roles have a long title).
   Forced arms: MCP role text `"liquidation"`, price source `"mark_price"`; backend row tag for
   `Liquidation`: `RowStatus { label: "LIQ", tone: Tone::Bad }`; overlay tint `theme::DOWN`.
3. `pub struct PaperPerpetualSettings { default_leverage: f64 = 20.0, maker_fee_percent: f64 = 0.02,
   taker_fee_percent: f64 = 0.05, leverage_by_instrument: BTreeMap<String, f64> }`, each field
   `#[serde(default = …)]`, `Default` with those values, `fn is_default(&self) -> bool`, and
   `fn leverage_for(&self, instrument_key: &str) -> f64` (remembered, else default). Add to
   `PaperAccountSettings` as
   `#[serde(default, skip_serializing_if = "PaperPerpetualSettings::is_default")] pub perpetual: PaperPerpetualSettings`.
4. `pub struct PaperPerpetualPosition { leverage: f64, isolated_margin: f64, funding_paid: f64,
   funded_through_ms: i64, checked_through_ms: i64, pending_funding: Vec<PendingFunding> }` (all `#[serde(default)]`; doc each field:
   `funding_paid` positive = paid; `funded_through_ms` = the last funding event applied, or the open
   time; `checked_through_ms` = the last time a mark was checked against the liquidation price). Add `pending_funding: Vec<PendingFunding>` (`#[serde(default, skip_serializing_if = "Vec::is_empty")]`) and
   `pub struct PendingFunding { after_ms: i64, until_ms: i64, signed_quantity: f64 }` (Clone, Debug,
   PartialEq, serde default): the quantity held over `(after_ms, until_ms]`, recorded by a fill that
   changes the position so funding charged later uses the quantity held at the funding time (D11, F2).
   `PaperPosition.perpetual: Option<PaperPerpetualPosition>` with
   `#[serde(default, skip_serializing_if = "Option::is_none")]`.
5. `leverage: Option<f64>` on `PaperOrderRequest` and `PaperOrder`; `liquidity: Option<PaperLiquidity>`
   on `PaperFill` (all skip-if-none). `PaperClosedTrade`:
   `#[serde(default, skip_serializing_if = "is_zero")] funding: f64` and
   `#[serde(default, skip_serializing_if = "std::ops::Not::not")] liquidated: bool`;
   `net_pnl()` becomes `gross_pnl - commission - funding`. A closed trade also gets
    `#[serde(default, skip_serializing_if = "Vec::is_empty")] pending_funding: Vec<PendingFunding>` (the
    segments of the position that ended it, still to be settled).
6. `pub struct PaperMark { instrument_key: String, price: f64, index: Option<f64>,
   funding_rate: Option<f64>, next_funding_ms: Option<i64>, timestamp: i64, received_ms: i64 }` (`timestamp` = Binance's event time `E`, for
   ordering, bars and funding; `received_ms` = the local `now_ms()` when the socket thread stored the
   update, the only clock freshness uses, F4) (Clone, Debug, PartialEq;
   no serde). `PaperTradingSnapshot.marks: HashMap<String, PaperMark>` with `#[serde(skip)]` and the
   doc "transient, never stored; the host keeps it across reloads".
7. `PaperInstrument::chart`: `DataSource::BinanceUsdm` → `PaperAssetClass::Perpetual` (before the
   prediction check). Add `pub fn is_perpetual(&self) -> bool`.
8. `PaperTradingError` variants and messages:
   `NoMarkPrice` "Waiting for Binance Futures' mark price.";
   `LeverageTooHigh { maximum: f64 }` "At this size Binance Futures allows at most {maximum}× leverage.";
   `LeverageLocked { leverage: f64 }` "This position was opened at {leverage}×. Close it to trade at another leverage.";
   `PositionTooLarge` "This position would be larger than Binance Futures allows.";
    `WouldLiquidate` "This order would be liquidated at once at the current mark price." (N7);
   `InvalidLeverage` "Leverage must be between 1× and 125×." (leverage printed without a trailing `.0`).
9. Integrity (`integrity.rs`): an order or position whose instrument is perpetual must carry
   `leverage` / `perpetual` with `1 ≤ leverage ≤ 125`; `isolated_margin` and `funding_paid` finite,
   `isolated_margin ≥ 0`; a non-perpetual row must not carry them; account perpetual fee percents
   finite and within `[0, 1]`, default leverage within `[1, 125]`. One message each, worded like the
   existing ones.
10. Export: append `,funding,liquidated` to `TRADES_HEADER` and the two values to each trade row
    (`liquidated` as `true`/`false`).
11. Fix every E0063/E0004 site the compiler lists
    (`cargo check --all-targets --locked 2>&1 | grep -E "^error\[E00(63|04)\]" -A6`): struct literals
    get `leverage: None`, `perpetual: None`, `liquidity: None`, `funding: 0.0`, `liquidated: false`,
    `marks: HashMap::new()` (or rely on an existing `..Default::default()`). Nothing else in those files.
12. Tests (`model/paper/mod.rs` tests): `PaperInstrument::chart("BTCUSDT", …, BinanceUsdm)` is
    `Perpetual` with key `Binance Futures:BTCUSDT`; Binance spot stays `Crypto`; a spot
    `PaperPosition`, `PaperOrder`, `PaperFill`, `PaperClosedTrade` and default `PaperAccountSettings`
    serialize without any of `perpetual`, `"leverage"`, `liquidity`, `funding`, `liquidated`; a
    perpetual position round-trips; a row with `"asset_class":"perpetual"` fails to decode into a copy
    of main's enum (inline `#[derive(Deserialize)] #[serde(rename_all = "snake_case")] enum OldClass { Stock, Crypto, Forex, Futures, Prediction }`);
    `net_pnl` subtracts funding; `leverage_for` returns the remembered value, else 20. Integrity: one
    test per new rule. Export: the trades header ends with `,funding,liquidated`. Sync safety (the main old-build and iCloud
    test, here and not later): a bundle holding a perpetual position (with pending funding), order, fill
    and trade passes `sync::record::paper::split_bundle` / `bundle_value` and
    `sync::engine::apply::paper::decodes` and comes back byte-identical.

Must NOT: change the engine's behaviour (P3); touch `supports_paper_trading` (P7); rename existing
fields or variants; add a `since` marker or a schema bump (strict decoding is the guard, D14).

Check: `cargo check --all-targets --locked && cargo test --locked --lib model::paper && cargo test --locked --lib store::paper && cargo test --locked --lib sync`
Done: check green; `git grep -n "Perpetual" src/model/paper/mod.rs` hits the variant, the settings and
the position struct; `git grep -n "skip_serializing_if" src/model/paper/mod.rs | wc -l` is at least 9.
Commit: `Add perpetual types to the paper-trading model`.

### P2: perpetual math (pure: brackets, margin, funding, bar ordering)

Files (all new, inline `#[cfg(test)] mod tests`):
- `src/model/paper/perpetual/mod.rs`: module docs, `pub mod` lines,
  `pub const MARK_MAX_AGE_MS: i64 = 10_000;`,
  `pub const LEVERAGE_PRESETS: [u32; 11] = [1, 2, 3, 5, 10, 20, 25, 50, 75, 100, 125];`,
  `pub const MAX_LEVERAGE: f64 = 125.0;`.
- `src/model/paper/perpetual/brackets.rs`, `margin.rs`, `funding.rs`, `catch_up.rs`.
- `src/model/paper/mod.rs`: `pub mod perpetual;` only.

Steps:
1. `brackets.rs`: `struct Tier { cap: f64, max_leverage: f64, rate: f64 }` (floor = the previous cap,
   the first floor 0) and `pub struct Bracket { floor, cap, max_leverage, rate, amount }`. Two tables,
   with a doc comment giving the date, the source and the status of each table ("verified against
   <source> on <date>" or "unverified", step 1a; Binance's `/fapi/v1/leverageBracket` needs an API key):

   Table A (`BTCUSDT`; `ETHUSDT` only once step 1a confirms it, else its own table), cap / max × / rate: 300,000 / 125 / 0.40 %; 800,000 / 100 / 0.50 %;
   3,000,000 / 75 / 0.65 %; 12,000,000 / 50 / 1.00 %; 70,000,000 / 25 / 2.00 %; 100,000,000 / 20 /
   2.50 %; 230,000,000 / 10 / 5.00 %; 480,000,000 / 5 / 10.00 %; 600,000,000 / 4 / 12.50 %;
   800,000,000 / 3 / 15.00 %; 1,200,000,000 / 2 / 25.00 %; 1,800,000,000 / 1 / 50.00 %.

   Table B (every other symbol; provisional: tier 1 is no looser than the 20× / 2.5 % that new or thin
    listings start at, N6): 100,000 / 20 / 2.50 %;
   250,000 / 10 / 5.00 %; 1,000,000 / 5 / 10.00 %; 3,000,000 / 4 / 12.50 %; 5,000,000 / 3 / 15.00 %;
   10,000,000 / 2 / 25.00 %; 20,000,000 / 1 / 50.00 %.

   `pub fn bracket(symbol: &str, notional: f64) -> Option<Bracket>`: the tier with
   `floor ≤ notional < cap` (notional 0 → tier 1), `amount` derived per D8; `None` above the last cap.
   `pub fn max_leverage(symbol: &str) -> f64` (tier 1's). Tests: Table A amounts 0, 300, 1,500,
   12,000, 132,000, 482,000, 2,982,000 for tiers 1-7; continuity (the maintenance margin is equal on
   both sides of every cap); every tier has `rate < 1 / max_leverage`; `bracket("BTCUSDT", 1.9e9)` is
   `None`; `bracket("1000PEPEUSDT", 4_000.0)` is Table B tier 1; `max_leverage("DOGEUSDT") == 20.0`.
1a. Verify the tables (N6), before this packet's commit: check every tier (cap, max leverage, rate) of
    both tables, and ETHUSDT's, against Binance's public "Leverage & Margin" page
    (binance.com/en/futures/trading-rules/perpetual/leverage-margin, per symbol: BTCUSDT, ETHUSDT and two
    or three thin symbols) or, if the user provides a read-only key, the signed `GET /fapi/v1/leverageBracket`
    (dev time only, never at runtime, the key never stored or committed). Record the date and source in
    the `brackets.rs` doc comment (and later in `docs/paper-perpetuals.md`). If a tier cannot be verified
    (the page needs a browser, no key), keep the conservative values above, mark the table `unverified`
    in the doc comment, in the docs and in the order sheet's "(est.)" hover text, and say so in the
    report. If ETHUSDT's brackets differ from Table A, give it its own table and a test.
2. `margin.rs`:
   `pub struct Isolated { pub signed_quantity: f64, pub entry: f64, pub margin: f64, pub leverage: f64 }`;
   `pub fn initial_margin(quantity, price, leverage) -> f64` (`quantity × price / leverage`);
   `pub fn liquidation_price(symbol, &Isolated) -> Option<f64>` (the D8 bracket at `|Q|·entry`,
   Binance's formula from Context, then recomputed with the bracket at `|Q|·LP` and the tighter result
   kept: higher for a long, lower for a short, N5; `None` for zero quantity or a non-positive result);
   `pub fn maintenance_margin(symbol, &Isolated, mark) -> Option<f64>` (`|Q|·mark·r − amount` with the
   bracket of the mark notional `|Q|·mark`);
   `pub fn after_fill(state: Option<Isolated>, signed_delta, price, leverage) -> Option<Isolated>`:
   open (`None` → new, margin = initial), add (same side: weighted entry, margin += the add's initial
   margin), partial reduce (entry kept, margin × remaining / old), full close (`None`), reversal (new
   state for the remainder at `price`, fresh margin). The engine (P3) and the ticket (P7) use it as the
   single source of margin accounting. Tests: the worked example (57,228.9157 / 62,749.0040 to 1e-4);
   at LP the margin balance `M + Q·(LP − EP)` equals `maintenance_margin` (long and short); add,
   partial reduce (half closed → margin halves), close, reversal; a Table A tier 2 position uses
   `amount = 300`.
3. `funding.rs`: `pub struct FundingEvent { pub time_ms: i64, pub rate: f64, pub mark: f64 }`;
   `pub fn funding_key(time_ms: i64) -> i64` (`time_ms - time_ms.rem_euclid(1000)`: the second an event
   belongs to, F1); `pub fn payment(signed_quantity: f64, event: &FundingEvent) -> f64`
   (`signed_quantity × mark × rate`, positive = paid);
   `pub fn due(events: &[FundingEvent], after_ms: i64, until_ms: i64) -> impl Iterator<Item = &FundingEvent>`
   (real `time_ms` strictly after `after_ms` and at most `until_ms`, ordered by `funding_key` then
   `time_ms`); `pub fn quantity_at(time_ms: i64, segments: &[PendingFunding], current: f64) -> f64` (the
   segment with `after_ms < time_ms ≤ until_ms`, else `current`, F2). Tests: long 0.5 at rate 0.0001 and
   mark 60,000 pays 3.0; a short receives 3.0; a negative rate flips both; `due` skips
   `time_ms == after_ms` and works with odd milliseconds (`1795680000001`); `funding_key(1795680000003)`
   is `1795680000000`; `quantity_at` picks the segment holding the time and falls back to `current`.
4. `catch_up.rs`: `pub struct MarkBar { pub open_ms: i64, pub close_ms: i64, pub open: f64, pub high: f64, pub low: f64 }`
   (the same shape holds mark bars and last-price bars);
   `pub enum Hit { StopLoss(u64), TakeProfit(u64), Liquidation }`;
   `pub struct Protection { pub order_id: u64, pub stop_loss: bool, pub price: f64 }`;
   `pub enum Step<'a> { Funding(&'a FundingEvent), Bar { last: Option<&'a MarkBar>, mark: Option<&'a MarkBar> } }`;
   `pub fn merge<'a>(funding: &'a [FundingEvent], last: &'a [MarkBar], mark: &'a [MarkBar]) -> Vec<Step<'a>>`:
   funding ordered by `funding_key`, bars paired by equal `open_ms` (a missing side is `None`), merged
   by time, a funding event first when its key equals a bar's `open_ms` (F1);
   `pub fn hits(long: bool, liquidation: Option<f64>, protection: &[Protection], last: Option<&MarkBar>, mark: Option<&MarkBar>) -> Vec<Hit>`
   per D12: stop-loss and take-profit levels are tested on `last`, the liquidation level on `mark`
   (F5); adverse levels crossed (long: `low ≤ level`; short: `high ≥ level`) ordered by proximity to the
   bar's open (the mark bar's, else the last bar's; long: descending price; short: ascending), then
   take-profits crossed (long: `high ≥ price`; short: `low ≤ price`), nearest first; the list ends after
   the first `Liquidation`. Tests: long with SL 58,000 and liq 57,229 in a bar with low 57,000 →
   `[StopLoss, Liquidation]`; SL below liq → `[Liquidation]`; TP and SL in one bar → SL first; the short
   mirror; a bar touching nothing → empty; a stop touched only by the mark bar's low is not a hit; `merge`
   puts a funding event at `open_ms + 3` before the bar opening at `open_ms` and one at `open_ms + 61_000`
   after it.

Must NOT: import anything outside `crate::model` (layout tests); add serde to these types; read the
network or the clock (callers pass times).

Check: `cargo test --locked --lib model::paper::perpetual && cargo test --locked --lib layout_tests`
Done: check green; `git grep -n "fn liquidation_price\|fn bracket\|fn payment\|fn hits\|fn after_fill\|fn funding_key\|fn merge" src/model/paper/perpetual`
lists all seven; the `brackets.rs` doc comment names the source and the verified or unverified status; `git grep -n "use crate::service\|use crate::host" src/model/paper/perpetual` prints nothing.
Commit: `Add perpetual margin, bracket and funding math`.

### P3: engine core (leverage, fees, isolated margin, metrics, validation)

Extra reading: `docs/agent-guides/market-data.md` "Paper-trading quotes" (`:248-259`).

Files and anchors (`engine.rs` is 1807 lines: read by anchor, never whole):
- `git mv src/model/paper/engine.rs src/model/paper/engine/mod.rs` first (no `pub use` alias; the
  path `model::paper::engine` does not change).
- `src/model/paper/engine/mod.rs`: anchors from Context (`submit` `:180` … `commission` `:1271`).
- `src/model/paper/perpetual/{brackets.rs, margin.rs}` (P2, read only).

Steps:
1. Rename `fn liquidation_price(&self, position)` (`:1167`) to `fn exit_price` and its callers
   (`metrics`, `unrealized_pnl`); doc "the price the position would close at now: bid for a long, ask
   for a short, else the last trade".
2. Leverage: replace `fn leverage(account, instrument)` (`:1072`) by
   `fn order_leverage(order: &PaperOrder, account: &PaperAccount) -> f64`: a perpetual →
   `order.leverage.unwrap_or(1.0)`; otherwise today's class leverage. `funds_needed` and
   `check_fill_funds` use it.
3. Submit (`:180`) for a perpetual instrument, before the other checks: leverage = the open
   position's `perpetual.leverage` if any (a request with a different `leverage` → `LeverageLocked`),
   else `request.leverage`, else `account.settings.perpetual.leverage_for(key)`; outside `[1, 125]` →
   `InvalidLeverage`; store it on the order. When it differs from the remembered value, write
   `leverage_by_instrument[key]` on the account in the same operation. Bracket children
   (`create_bracket_children` `:767`, `append_bracket_child` `:818`) copy the parent's `leverage`.
4. For a perpetual order that adds exposure (`increase > 0` as in `funds_needed`), in `try_accept`
   (before the funds check) and in `modify` (before re-evaluation): the instrument's mark
   (`snapshot.marks[key]`) must exist with `now_ms() − received_ms ≤ MARK_MAX_AGE_MS` (`NoMarkPrice`;
   the local receive time, never the event time, F4); the resulting position notional (existing +
   increase at the reference price) must have a bracket (`PositionTooLarge`) whose `max_leverage ≥
   leverage` (`LeverageTooHigh { maximum }`); and the liquidation price of the resulting position
   (`margin::after_fill` at the reference price, then `margin::liquidation_price`) must not already be
   reached by that mark (long `mark ≤ LP`, short `mark ≥ LP`): `WouldLiquidate` (N7). Fills, closes and
   protection are never checked this way.
5. Liquidity and fees: `evaluate(order_id, bracket)` gains `resting: bool` (`process_except` passes
   `true`; `try_accept` and `modify` pass `false`); `fill(…)` gains `liquidity: PaperLiquidity` and
   `at_ms: i64` (used for the fill and position timestamps; current callers pass `now_ms()`).
   Liquidity = `Maker` when `resting && order.kind == PaperOrderType::Limit`, else `Taker`.
   `commission(…)` for a perpetual uses `Percentage { value: maker_fee_percent | taker_fee_percent }`
   from the account's perpetual settings, otherwise the account's commission as today. The fill
   stores `liquidity: Some(..)` for a perpetual, `None` otherwise. `funds_needed` estimates perpetual
   fees at the taker rate.
6. `apply_position` (`:672`) for a perpetual fill: keep every existing P&L, commission and
   closed-trade step, and maintain `position.perpetual` through `margin::after_fill` (P2). Open →
   `leverage` from the order, `funded_through_ms = checked_through_ms = fill.timestamp`,
   `funding_paid = 0`; add → margin grows, funding fields kept; partial close → the closed share of
   `funding_paid` moves to the closed trade's `funding` (pro rata, like `allocated_entry_commission`)
   and margin shrinks pro rata; reversal → fresh state for the remainder (both times = fill time);
   full close → the remaining `funding_paid` goes to the closed trade. Funding was booked to cash when
   it was charged (P4), so nothing else moves cash. Every fill that changes the quantity of a perpetual
   position first pushes `PendingFunding { after_ms: max(funded_through_ms, last segment's until_ms),
   until_ms: fill.timestamp, signed_quantity: quantity before }` on the position; a full close or a
   reversal moves all its segments to the new closed trade's `pending_funding` (D11, F2).
7. `metrics` (`:430`) and `unrealized_pnl` (`:488`) per D9: a perpetual is marked at
   `snapshot.marks[key].price` when present (any age), else at `exit_price`; its margin is
   `isolated_margin`; available excludes perpetual unrealized P&L. Non-perpetual figures unchanged:
   every existing test passes untouched.
8. Tests (`engine/mod.rs` tests; helpers `perp_instrument()` =
   `PaperInstrument::chart("BTCUSDT", "BTCUSDT", DataSource::BinanceUsdm)` and `mark(key, price, ts)`
   inserting into `snapshot.marks`): a market long of 1 BTC at 60,000 at 20× → margin 3,000, taker fee
   30.00, available 100,000 − 3,000 − 30; a limit buy that rests and fills on a later quote pays maker
   0.02 %; a limit marketable on submit pays taker; no mark → `NoMarkPrice`; a mark received 11 s ago →
   `NoMarkPrice`; a mark with `timestamp = now + 60 s` received just now still counts as fresh (F4);
   a long at 125× whose fresh mark is already below its liquidation price → `WouldLiquidate` (N7); 125× on 400,000 notional (Table A tier 2, max 100) →
   `LeverageTooHigh { maximum: 100 }`; another leverage with a position open → `LeverageLocked`; the
   remembered leverage is written on submit; an add at a new price grows the margin by the add's
   initial margin; closing half releases half the margin and moves half of `funding_paid` to the trade;
   a reversal resets the funding fields; perpetual unrealized P&L uses the mark, not the last price;
   available funds ignore a perpetual's unrealized gain; a close 5 s after a funding time leaves a
   segment on the closed trade, an add leaves one on the position, a reversal moves the old position's
   segments to its trade.

Must NOT: implement liquidation, funding charges or catch-up (P4); change non-perpetual numbers;
add public items beyond what P4 and P6a need.

Check: `cargo test --locked --lib model::paper && cargo test --locked --lib host::paper && cargo test --locked --lib layout_tests`
Done: check green; `git grep -n "fn liquidation_price" src/model/paper/engine` prints nothing;
`git grep -n "PaperLiquidity::Maker" src/model/paper/engine/mod.rs` hits; `src/model/paper/engine.rs`
no longer exists.
Commit: `Trade perpetuals on isolated margin in the paper engine`.

### P4: engine events (marks, liquidation, funding, catch-up, figures)

Files and anchors:
- New `src/model/paper/engine/perpetual.rs` (an `impl PaperTradingEngine` block with inline tests);
  `src/model/paper/engine/mod.rs` gets `mod perpetual;` only: a child module already sees the parent's
  private items, so no visibility changes (`fill`, `apply_position`, `event`, `journal`, `mint`,
  `replace`, `account_index`, `exit_price`).
- `src/model/paper/mod.rs`: two plain structs (steps 1 and 6).
- `src/model/paper/perpetual/{margin.rs, funding.rs, catch_up.rs}` (P2, read only).

Steps:
1. `pub struct PaperLiquidation { account_id, instrument_key, symbol, long: bool, quantity, price,
   mark, margin_lost, at_ms }` (no serde): what the host turns into a notice.
2. `pub fn process_mark(&mut self, mark: PaperMark, skip: &HashSet<u64>, act: bool) -> Vec<PaperLiquidation>`:
   ignore a mark whose `timestamp` is older than the stored one; store it in `snapshot.marks`; when
   `act` and `now_ms() − mark.received_ms ≤ MARK_MAX_AGE_MS` (the local receive time, F4), for each
   perpetual position on that key whose account is not in `skip`: `checked_through_ms = mark.timestamp`;
   compute the liquidation price (`margin::liquidation_price`) and liquidate when reached (long
   `mark ≤ LP`, short `mark ≥ LP`).
3. `fn liquidate(&mut self, account_id, key, price, mark, at_ms) -> PaperLiquidation` per D10: push an
   order (`role: Liquidation`, `kind: Market`, side opposite the position, quantity = position size,
   `leverage` = the position's, status `Filled`, `filled_quantity` = quantity, `average_fill_price` =
   price), a `Filled` event, and a fill (`price_source: MarkPrice`, `liquidity: Some(Taker)`,
   `commission = max(isolated_margin + gross, 0)` with `gross` the P&L at `price`) through
   `apply_position`; then set the new closed trade's `liquidated = true`. Cash and realized P&L move
   by `gross − commission` as `fill` does (= −M). Journal per D10 (`format::price`, money with two
   decimals). `apply_position` → `rebalance_protection` cancels the protection.
4. `pub fn apply_funding(&mut self, account_id, key, events: &[FundingEvent], through_ms: i64) -> bool`
   (`through_ms` = the end of the fetched window): for each position and each event of
   `funding::due(events, funded_through_ms, through_ms)` in order: the quantity is `funding::quantity_at(e.time_ms,
   &position.pending_funding, current)`; `p = funding::payment(quantity, e)`; cash −= p; account realized
   P&L −= p; `funding_paid += p`; `isolated_margin −= p` (floored at 0 only as an integrity guard);
   `funded_through_ms = e.time_ms`; journal "Funding paid 3.00 for BTCUSDT long 0.5 (rate 0.0100 %, mark
   60,000.00)" or "Funding received …". After each event recompute the liquidation price; when the
   event's mark is at or past it, liquidate (`liquidate(…, price = new LP, mark = e.mark, at_ms =
   e.time_ms)`, so the loss stays exactly the remaining margin, N1) and stop that position's events.
   Events falling inside a closed trade's `pending_funding` segment are charged on that segment's
   quantity the same way (cash, realized P&L, `trade.funding += p`). Then drop every segment whose
   `until_ms ≤ through_ms` (position and trades). Returns whether anything changed.
5. `pub fn catch_up(&mut self, account_id, key, funding: &[FundingEvent], last_bars: &[MarkBar], mark_bars: &[MarkBar], until_ms: i64) -> Vec<PaperLiquidation>`
   per D12: `catch_up::merge(funding, last_bars, mark_bars)` (funding first on a shared second, F1).
   Funding → `apply_funding` with that one event (`through_ms = event time`). Bar → build `Protection`s
   from the position's working `TakeProfit` / `StopLoss` children (`stop_price` for stops, `limit_price`
   for take-profits) but pass none when the bar's `open_ms < checked_through_ms` (N4: only liquidation
   can act on time already watched), call `catch_up::hits(…)` with the current liquidation price and the
   two bars, and act on each hit in order while the position exists: protection → `fill(order, remaining
   quantity, price, MarkPrice, None, liquidity, at_ms = bar.open_ms)` at its price, or at the worse of
   its price and the last bar's open when the bar opened past it (stop-loss `Taker`, take-profit
   `Maker`); liquidation → `liquidate(…, price = LP, mark = LP, at_ms = bar.open_ms)`. Then
   `checked_through_ms = until_ms` on what remains, segments dropped as in step 4, and one journal line
   "Caught up 14 h of Binance Futures prices for BTCUSDT" when the gap exceeded 60 s. The host never
   passes accounts it skips.
6. `pub fn perpetual_figures(&self, position: &PaperPosition) -> Option<PerpetualFigures>`;
   `PerpetualFigures { leverage, isolated_margin, maintenance_margin: Option<f64>,
   liquidation_price: Option<f64>, mark: Option<f64>, mark_age_ms: Option<i64> /* now − received_ms */, funding_paid,
   funding_rate: Option<f64>, next_funding_ms: Option<i64>, return_on_margin: Option<f64> }`.
7. Tests (`engine/perpetual.rs`): a fresh mark below LP liquidates a long; cash falls by exactly the remaining M at the
   liquidation (1e-6); the trade is `liquidated` with net P&L −(initial margin) − entry fee; protection is cancelled; a stale mark (11 s), `act = false`
   or a skipped account does nothing; a short mirrors it; funding: a long pays and a short receives
   the exact amounts, `funded_through_ms` becomes the odd-millisecond time, an event at or before it is
   ignored, the margin shrinks by the payment and LP moves (assert the new LP); a payment that
    pushes the position past its new LP liquidates it at the event time (N1); a close 5 s after a
    funding time, funding arriving later: charged on the closed trade at the pre-close quantity (F2); a
    mark with `timestamp = now + 60 s` received now acts, one received 11 s ago does not (F4); catch-up: funding then
   a bar whose low crosses a stop-loss above LP → the stop fills at its stop price with the bar's
   time, no liquidation; a stop below LP → liquidation; a funding event at `open_ms + 3` with a stop hit in that same bar:
    funding is charged first, then the stop fills (F1); a stop the mark bar crossed but the last-price bar
    did not does not fill, and the reverse does (F5); a bar opening before `checked_through_ms` fires no
    stop (N4); a stop gapped past by the bar open fills at the open; no protection → liquidation at LP; only a
   take-profit → it fills as maker; funding after a liquidation in the same window is not charged;
   `checked_through_ms` ends at `until_ms`; `perpetual_figures` of the worked example gives LP
   57,228.9157 and the ROE.

Must NOT: read the clock except through `now_ms()`; touch the host, service or UI; change the
meaning of `process_quote`.

Check: `cargo test --locked --lib model::paper && cargo test --locked --lib layout_tests`
Done: check green; `git grep -n "pub fn process_mark\|pub fn apply_funding\|pub fn catch_up\|pub fn perpetual_figures" src/model/paper/engine/perpetual.rs`
lists four.
Commit: `Liquidate, charge funding and catch up perpetual paper positions`.

### P5: service (mark socket, funding history, mark bars)

Extra reading: `docs/agent-guides/market-data.md` "Network" and "Live data", `docs/network-proxy.md`
(every agent via `service::net` / `http::get_text`; every socket via `net::ws`).

Files and anchors:
- New `src/service/perpetual/mod.rs`: `PerpetualError`, `MarkUpdate`, `MarkFeed`, `CatchUpData`.
- New `src/service/perpetual/binance.rs`: URLs, session, parsers, REST calls, fixtures, tests.
- `src/service/mod.rs`: `pub mod perpetual;` (one line).
- Templates (read only): `src/service/taker_flow/{mod.rs, binance.rs}`, `src/service/liquidation/mod.rs:1-60`,
  `src/service/stream/mod.rs`, `src/service/market/binance.rs:49-82` (451/403 handling),
  `src/service/net/http.rs:63-65` (`Error::Status(u16)`).

Steps:
1. `#[derive(Clone, Debug, thiserror::Error)] pub enum PerpetualError`:
   `LocationBlocked` "Binance Futures is not available from your location.",
   `RateLimited { banned: bool }` "Binance Futures is busy; trying again shortly.",
   `Network(String)` "Binance Futures did not answer: {0}",
   `Data(String)` "Binance Futures sent something unreadable: {0}".
   `http::Error::Status(451 | 403)` → `LocationBlocked`, `429` → `RateLimited { banned: false }`, `418` (an IP
   ban, not "busy", N9) → `RateLimited { banned: true }`, any other error → `Network`. `http::Error::Status`
   carries no headers, so the host waits 30 s doubling for 429 and a flat 5 min for 418 instead of
   reading `Retry-After` (honour that header if the http layer ever exposes it). Callers decide on the variant, never the text.
2. REST in `binance.rs` (blocking; called from `work_queue` jobs only):
   `pub fn funding_history(symbol, after_ms, until_ms) -> Result<Vec<FundingEvent>, PerpetualError>`
   (`/fapi/v1/fundingRate?symbol=…&startTime={after_ms + 1}&endTime={until_ms}&limit=1000`, paging from
   the last `fundingTime + 1` while a page is full);
   `pub fn mark_bars(symbol, from_ms, until_ms, interval: BarInterval) -> Result<Vec<MarkBar>, PerpetualError>`
   (`/fapi/v1/markPriceKlines`, `limit=1500`, paging from the last `close_ms + 1`;
   `BarInterval::{Minute, Hour}` → `1m` / `1h`);
   `pub fn last_bars(symbol, from_ms, until_ms, interval: BarInterval) -> Result<Vec<MarkBar>, PerpetualError>`
   (`/fapi/v1/klines`, public, same paging and rows; reuse the USDM kline fetch of
   `service/market/binance.rs` behind this `service::perpetual` wrapper, F5: stop-loss and take-profit
   are judged on the last price, as live paper does);
   `pub fn catch_up_data(symbol, funding_after_ms, bars_from_ms, until_ms) -> Result<CatchUpData, PerpetualError>`
   = funding history from `funding_after_ms` (the caller passes `min(oldest funded, oldest checked)`, F3)
   + last bars + mark bars from `bars_from_ms` (1 m when `until − bars_from ≤ 24 h`, else 1 h), filling
   each event whose `markPrice` is empty or unparsable from the open of the 1 m mark bar at its time (D11;
   one `limit=1` call per such event). `CatchUpData { funding: Vec<FundingEvent>, mark_bars: Vec<MarkBar>,
   last_bars: Vec<MarkBar>, until_ms }`. Types `FundingEvent` / `MarkBar` come from
   `model::paper::perpetual` (P2).
3. Socket: `pub(super) fn mark_session(symbol: &str) -> Session` on `fstream.binance.com`, path
   `const MARK_PATH: &str = "/market/ws/";` + `<lower>@markPrice@1s`, `max_data_silence` 30 s,
   `Keepalive::Frame` (the aggTrade session's shape). `pub(super) fn parse_mark(text) -> Option<MarkUpdate>`
   for `{"e":"markPriceUpdate","E","s","p","i","r","T"}`;
   `MarkUpdate { symbol, price, index: Option<f64>, funding_rate: Option<f64>, next_funding_ms: Option<i64>, event_ms, received_ms: i64 }` (`event_ms` = Binance's `E`; `received_ms` is 0 from
   `parse_mark` and stamped with the local clock by `MarkFeed` when it stores the update, F4).
4. `mod.rs`: `pub struct MarkFeed { stream: Stream }` with
   `pub fn start(symbol: String, latest: Arc<Mutex<Option<MarkUpdate>>>, lease: Lease, repaint: Repaint) -> Self`
   (one `stream.spawn` following `mark_session`, storing each parsed update with `received_ms` stamped from the local clock and waking on change) and
   `is_running()`, shaped like `LiquidationFeed`. Location blocks are learned from the REST jobs
   (P6b); the socket only reconnects with the stream's backoff.
5. Tests with recorded JSON (`const &str`): a mark message parses (all fields, strings to numbers);
   a non-mark message is `None`; a funding page with odd-millisecond times and one empty `markPrice`
   parses (the empty one flagged for filling); a mark-kline page parses `open_ms, close_ms, open,
   high, low`; the bar interval is 1 m for a 24 h gap and 1 h for 25 h; URL builders give exactly
   `https://fapi.binance.com/fapi/v1/fundingRate?symbol=BTCUSDT&startTime=1795680000002&endTime=1795700000000&limit=1000`
   and `wss://fstream.binance.com/market/ws/btcusdt@markPrice@1s`; `Status(451)` and `Status(403)` map
   to `LocationBlocked`, `429` to `RateLimited { banned: false }`, `418` to `RateLimited { banned: true }`; a
   stored update's `received_ms` is the local clock, not `E`; a last-price kline page parses like a mark one. Ignored live tests: one mark arrives within 15 s on
   `/market/ws/` (if refused, switch `MARK_PATH` to `/ws/`, re-run, and report it for P10's
   `market-data.md` note; if both fail from a blocked network, keep `/market/ws/` and say so);
   `funding_history("BTCUSDT", now − 3 days, now)` returns 9 or 10 events, each with a mark;
   `mark_bars` and `last_bars` at 1 h for one day return 24 or 25 bars.

Must NOT: open a `TcpStream` or build an agent outside `service::net`; run on the UI thread; add a
crate; touch `service/market/`.

Check: `cargo test --locked --lib service::perpetual && cargo test --locked --lib layout_tests`, then once
`cargo test --locked --lib service::perpetual -- --ignored --nocapture` (report pass, fallback used, or blocked).
Done: check green; `git grep -n "markPrice@1s" src/service/perpetual` hits; the live-test result is in
the commit body.
Commit: `Read Binance Futures mark prices and funding history`.

### P6a: paper host side (mark demand, marks, funding, catch-up, notices queue)

Extra reading: `docs/agent-guides/tabs-state.md`, `docs/icloud-sync.md` "Paper accounts: one active Mac".

Files and anchors:
- New `src/host/paper/perpetual.rs` (an `impl PaperHost` block); its tests go in `src/host/paper/tests.rs`.
- `src/host/paper/mod.rs`: fields `:35-52`, `load` `:89-145`, `reload` `:147-177`, `mark` `:260`,
  `return_ratio` `:273`, `reverse_position` `:448`, `market_against_position` `:~480`, `apply_for` `:~515`.
- `src/service/perpetual/` types `CatchUpData` (P5, read only).

Steps:
1. `PaperHost` gains `mark_demand: HashMap<String /*symbol*/, (String /*instrument key*/, Instant)>`,
   `perpetual_status: Option<String>`, `liquidations: Vec<PaperLiquidation>`. `reload` keeps `marks` as it
   keeps `quotes`, and for each owned perpetual position present before and after (same account and
   key) keeps the larger of the stored and in-memory `checked_through_ms` (N3: a synced change from
   another Mac must not trigger a catch-up). `mark()` returns the mark price for a perpetual position
   (any age) before today's rule; `return_ratio` returns `unrealized / isolated_margin` for a perpetual.
   `market_against_position` passes the position's `perpetual.leverage` as the request leverage (close
   and reverse keep it, D4).
2. `host/paper/perpetual.rs`:
   - `pub fn want_marks(&mut self, instrument_key: &str, symbol: &str)` (calls `want_marks_at(…, Instant::now())`)
     and `pub fn want_marks_at(&mut self, instrument_key, symbol, now: Instant)` (stamps `now`).
   - `pub fn perpetual_watch(&self, now: Instant) -> Vec<PerpetualWatch>`;
     `PerpetualWatch { symbol, instrument_key, owned_positions: usize, oldest_checked_ms: Option<i64>, oldest_funded_ms: Option<i64> }`
     per symbol, from perpetual positions (owned: counted and dated; mirrored: display only), working
     perpetual orders, and `mark_demand` entries younger than 3 s as of `now`.
   - `pub fn process_mark(&mut self, mark: PaperMark, act: bool) -> Result<(), PaperHostError>`:
     refuses while `load_error` is set (as `process_quote`); `skip` = the `elsewhere` accounts; a mark
     that liquidates nothing updates the engine in place without a save (like `process_quote`'s
     no-persist path); a liquidation goes through the candidate / integrity / save / publish path,
     bumps `revision`, counts its fill for the sound and pushes the `PaperLiquidation`s.
   - `pub fn apply_funding(&mut self, instrument_key: &str, events: &[FundingEvent], through_ms: i64)` and
     `pub fn apply_catch_up(&mut self, instrument_key: &str, data: &CatchUpData)`: for each owned
     account holding that position, run the engine call on one candidate, check integrity, save once,
     publish; liquidations as above. After `apply_catch_up`, run `process_mark` once more on the stored
     latest mark with `act = true` (marks stored while the job ran were not acted on, N2).
   - `pub fn perpetual_figures(&self, position) -> Option<PerpetualFigures>` (engine passthrough).
   - `pub fn set_perpetual_status(&mut self, Option<String>)`, `pub fn perpetual_status(&self) -> Option<&str>`,
     `pub fn drain_liquidations(&mut self) -> Vec<PaperLiquidation>`.
3. Tests (`host/paper/tests.rs`, in-memory store): a `process_mark` that liquidates nothing does not
   write the store (`total_changes` unchanged); a liquidating mark saves once, bumps `revision`, queues
   one `PaperLiquidation` and counts one fill; a mark for an `elsewhere` account never liquidates;
   `apply_catch_up` for a mirrored account does nothing; `perpetual_watch(now)` lists a symbol from chart
   demand and drops it once `now` is 3 s later (`want_marks_at` and an explicit `Instant`, no sleeping);
   `reload` keeps marks and the larger `checked_through_ms`; a mark with `timestamp = now + 60 s` received
   now liquidates, one received 11 s ago does not (F4); `market_against_position` closes a perpetual at
   its own leverage while the remembered one differs; `return_ratio` is the ROE; `apply_funding` after
   a close (segment on the trade) charges the trade once and saves once.

Must NOT: parse JSON or block; touch the network, `src/app` or the UI; act on another Mac's account;
save on a mark tick without a ledger change.

Check: `cargo check --all-targets --locked && cargo test --locked --lib host::paper && cargo test --locked --lib layout_tests`
Done: check green; `git grep -n "pub fn want_marks\|pub fn perpetual_watch\|pub fn apply_catch_up" src/host/paper/perpetual.rs`
lists all three.
Commit: `Hold perpetual marks, funding and catch-up in the paper host`.

### P6b: PerpetualHost, app wiring and mark demand

Extra reading: `docs/agent-guides/tabs-state.md` (app-wide hosts).

Files and anchors:
- New `src/host/perpetual/mod.rs` (`PerpetualHost`); `src/host/mod.rs` (`pub mod perpetual;`).
- `src/app/mod.rs` (`:148` field, `:410` init, `:457-458` ticks), `src/app/background.rs` (beside
  `tick_paper_sound` `:63`).
- `src/workspace/trade/paper.rs:19-75` (`sync_paper_quotes`: mark demand).
- Templates: `src/host/taker_flow/mod.rs`, `src/host/lease_map/mod.rs`.

Steps:
1. `PerpetualHost` (`host/perpetual/mod.rs`, one per app, `Default`):
   - Feeds: a `LeaseMap<String /*symbol*/, …>` of `service::perpetual::MarkFeed`, each with its
     `latest` slot. Jobs: `pending_catch_up: HashMap<String, Pending<Result<CatchUpData, PerpetualError>>>`,
     `pending_funding: HashMap<String, Pending<Result<Vec<FundingEvent>, PerpetualError>>>` (no try
     counter). Schedule: `due_funding: HashMap<String, i64>` (the largest `next_funding_ms` seen that is
     now in the past), `retry_at: HashMap<String, Instant>` (backoff 30 s doubling to 5 min; 5 min flat
     for `LocationBlocked` and for `RateLimited { banned: true }`, N9), `last_error: HashMap<String, PerpetualError>`.
   - `pub fn tick(&mut self, paper: &Mutex<PaperHost>, ctx: &egui::Context)`, every frame:
     (a) lock `paper` briefly, take `perpetual_watch(Instant::now())`, release; (b) renew a 2 s lease for
     every watched symbol; (c) for each feed with a new `latest`: build a `PaperMark` (key from the
     watch; `timestamp` = the update's `event_ms`, `received_ms` = its `received_ms`), call
     `process_mark(mark, act = !pending_catch_up.contains_key(symbol))`, remember `next_funding_ms`;
     (d) start a catch-up job (`work_queue::start_for(DataSource::BinanceUsdm, …)` running
     `binance::catch_up_data(symbol, min(oldest_funded_ms, oldest_checked_ms), oldest_checked_ms, now)`)
     for a symbol with owned positions whose `oldest_checked_ms` is more than `MARK_MAX_AGE_MS` (10 s,
     N2) old, none pending and no future `retry_at`; (e) start a funding job (`funding_history(symbol,
     oldest_funded_ms, now)`, F3) whenever `due_funding[symbol] + 15 s ≤ now` and `oldest_funded_ms <
     due` (state rule, no try cap), none pending and no future `retry_at`; (f) poll jobs: success →
     `apply_catch_up` / `apply_funding` and clear the backoff; failure → backoff and remember the error;
     (g) status: when a symbol with owned positions has an error, set the D15 line (`LocationBlocked`
     → the location sentence, otherwise the "did not answer" sentence) with N = the owned perpetual
     positions waiting; else clear it.
   - Never holds the `paper` lock while starting a job or touching a feed.
2. App: field `perpetuals: crate::host::perpetual::PerpetualHost` (initialised beside
   `liquidations` at `:410`); in `background.rs`, `fn tick_perpetuals(&mut self, ctx)` calling
   `self.perpetuals.tick(&self.paper, ctx)` and `fn tick_paper_notices(&mut self)` that drains
   `liquidations` and, like `tick_broker_notices`, announces "Paper position liquidated: BTCUSDT long
   0.5 at 57,228.92, isolated margin 3,000.00 lost." on the focused chart tab (`error = true`) and
   sends a system notification (title "Paper position liquidated", the same body). Call both in
   `logic` right before `self.tick_paper_sound()`.
3. `sync_paper_quotes`: for a `DataSource::BinanceUsdm` market chart, call
   `host.want_marks(&instrument.key, &chart.symbol)` every frame, after the `is_market` /
   `supports_paper_trading` check and before the `panel_visible` / `tracks` check (`:29`; a chart alone
   keeps its mark coming; it takes effect once P7 opens the gate).
4. Tests: `PerpetualHost` logic without network (due-funding bookkeeping and the "due while
   `oldest_funded_ms < due`" rule, the 10 s catch-up trigger, the backoff schedule including the flat
   5 min, the status text with N) lives in pure helper functions with unit tests; `cargo test --lib
   workspace::trade` keeps the `sync_paper_quotes` tests green and adds a pure test of the demand
   list (a small function: a Binance Futures market chart yields its key and symbol, a non-market chart
   nothing); the call sits after the `supports_paper_trading` check, so it only runs once P7 opens the gate.

Must NOT: parse JSON or block on the frame thread; hold the paper lock across network work; act on
another Mac's account; save on a mark tick without a ledger change.

Check: `cargo check --all-targets --locked && cargo test --locked --lib host::paper && cargo test --locked --lib host::perpetual && cargo test --locked --lib workspace::trade && cargo test --locked --lib layout_tests`
Done: check green; `git grep -n "tick_perpetuals\|tick_paper_notices" src/app` shows a definition and a
call for each; `git grep -n "want_marks" src/workspace/trade/paper.rs` hits.
Commit: `Run perpetual paper positions on live mark prices and funding`.

### P7: order sheet, ticket, paper backend and the source gate

Extra reading: `docs/agent-guides/ui-style.md`, `docs/broker-trading.md` (the shared sheet).

Files and anchors:
- `src/trading/model.rs` (`TicketCaps` `:~114-135`); `src/trading/draft.rs` (`TradeDraft` `:~40-73`,
  `fit_to` `:~110`, `Estimate` `:~170-182`, test caps `:233`); `src/trading/confirm.rs:109, :137`;
  `src/trading/broker/backend.rs:352, :828` (literals only: `leverage: None`, `liquidation: None`).
- `src/trading/paper/backend.rs` (`instrument` `:140`, `paper_ticket` `:161`, `market` `:294`,
  `check` `:366`, `preview` `:435`).
- `src/model/paper/ticket.rs` (`TicketDraft` `:208-231`, `required_margin` `:344`, `request` `:446`).
- `src/ui/trade/order_sheet/form.rs` (summary `:~378-425`, options `:~430-470`).
- `src/model/market/source.rs:234-238` and tests `:365-367`; `src/workspace/trade/paper.rs:236-244`;
  `src/ui/trade/sheet_gallery.rs` (one fixture).

Steps:
1. Gate (D1): `supports_paper_trading` → `!matches!(self, Self::CoinMarketCap)`; doc "a Binance
   Futures chart trades as a perpetual (isolated margin, funding, liquidation)". Flip the source and
   workspace tests (BinanceUsdm true, CoinMarketCap false).
2. Shared types: `#[derive(Clone, Debug, Eq, PartialEq)] pub struct LeverageCaps { pub choices: Vec<u32>, pub current: u32, pub locked: Option<String> }`
   (the derives of `TicketCaps`, which holds it);
   `TicketCaps.leverage: Option<LeverageCaps>`; `TradeDraft.leverage: Option<u32>` (`None` in `new`);
   `Estimate.liquidation: Option<Decimal>`. Other literals get `leverage: None` / `liquidation: None`.
   `TradeDraft::fit_to(caps)` sets `leverage = None` when `caps.leverage` is `None`.
3. Ticket (`ticket.rs`): `TicketDraft.perpetual: Option<TicketPerpetual>` with
   `TicketPerpetual { leverage: f64, position_entry: f64, position_margin: f64 }` (position fields 0
   when flat). For a perpetual, `required_margin` = the initial margin of the increase at `leverage`;
   `estimated_liquidation()` = `margin::after_fill` of the existing position (from
   `existing_signed_quantity`, `position_entry`, `position_margin`) with this order at
   `valuation_price`, then `margin::liquidation_price`; `None` when the order closes the position.
   `request()` carries `leverage: Some(leverage)` for a perpetual.
4. Backend: `paper_ticket`, for a perpetual: leverage = the open position's, else `draft.leverage`,
   else `account.settings.perpetual.leverage_for(key)`; `ticket.commission = Percentage { value }` at
   the taker rate for Market / Stop / StopLimit and for a Limit marketable against `last`, else the
   maker rate; `ticket.perpetual` from the position. `market()`, for a perpetual:
   `caps.leverage = Some(LeverageCaps { choices: LEVERAGE_PRESETS ≤ brackets::max_leverage(symbol), current: <resolved>, locked: position.map(|_| "Set when the position opened. Close it to change.") })`.
   `check()`: `estimate.margin` from the ticket, `estimate.liquidation` from
   `estimated_liquidation()`; a leverage above the bracket maximum for the draft's notional is a
   `DraftField::Size` issue with the `LeverageTooHigh` text. `preview` / `submit` pass through the
   engine (its refusals `NoMarkPrice`, `LeverageLocked`, `PositionTooLarge` reach the sheet as text).
5. Sheet (`form.rs`): when `rules.caps.leverage` is `Some`, draw a "Leverage" label row and
   `paper::form::dropdown_field_with` over `"{n}×"` labels, selected = `draft.leverage` else
   `current`, enabled only when `locked` is `None` (hover text = the lock sentence), placed above the
   summary card; a pick writes `state.draft.leverage`. Summary: after "Margin" add
   "Liq. price (est.)" with `check.estimate.liquidation` (in the quote asset, "—" when `None`; info
   "Where Binance Futures would liquidate this position, from bundled margin tiers; funding moves
   it."). The "Margin" row already shows when it differs from the order value.
6. Tests: `trading::draft` (`fit_to` clears leverage without caps); paper backend: a Binance Futures
   market gives caps whose `leverage.choices` end at 125 for `BTCUSDT` and 20 for `DOGEUSDT` (provisional Table B), locked
   with an open position; `check` of a 1 BTC market buy at 60,000 at 20× gives margin 3,000,
   liquidation 57,228.92 (±0.01) and a taker fee of 30; a marketable limit is taker, a resting limit
   maker; a TradingView `BINANCE:BTCUSDT.P` market has no leverage caps (spot-style); CoinMarketCap is
   still refused; `src/trading/conformance_tests.rs` stays green; the sheet gallery gains one Binance
   Futures fixture so the picture check shows the leverage row.

Must NOT: show the leverage control for brokers or non-perpetual markets; change broker behaviour;
size a menu by hand.

Check: `cargo check --all-targets --locked && cargo test --locked --lib trading && cargo test --locked --lib ui::trade && cargo test --locked --lib model::paper::ticket && cargo test --locked --lib model::market::source && cargo test --locked --lib workspace::trade`
Done: check green; `git grep -n "CoinMarketCap | Self::BinanceUsdm" src/model/market/source.rs` prints
nothing; `git grep -n "Liq. price (est.)" src/ui/trade/order_sheet/form.rs` hits.
Commit: `Trade Binance Futures on paper from the order sheet with leverage`.

### P8: paper panel, chart line and account sheet

Extra reading: `docs/agent-guides/ui-style.md`, `docs/agent-guides/charts.md` (paper pills use
`ChartCard::below_header` / `top_inset`), `AGENTS.md` "Never blue", "Flat style", "Menus fit their rows".

Files and anchors:
- `src/ui/paper/tables.rs`: `PositionsInput` `:257-265`, `positions_table` `:272-~445` (9 fixed
  columns `:288-298`), `trades_table` `:536-~618` (columns `:548-558`).
- `src/ui/paper/panel/mod.rs`: notes and banner `:239-246`; where `PositionsInput` is built (grep
  `PositionsInput {`); `src/ui/paper/panel/tests.rs`.
- `src/ui/paper/chart_trading.rs`: `OverlayPosition` `:186`, position drawing loops `:228`, `:501`,
  `PaperCardState` `:532-600`.
- `src/workspace/trade/paper.rs:77-120` (`configure_paper_cards`).
- `src/ui/paper/account_sheet.rs`: state `:~90-135`, result `:~230-255`, `LEVERAGE_PRESETS` `:20`.
- `src/ui/paper/panel_gallery.rs` (fixtures for the picture check).

Steps:
1. Positions table: `PositionsInput` gains `perpetual: &dyn Fn(&PaperPosition) -> Option<PerpetualFigures>`
   (the panel passes `host.perpetual_figures`). When any listed position is perpetual the column set
   becomes 12: after "Mark" add "Liq. price (est.)" (price; `theme::DOWN` when the mark is within
   10 % of it, else secondary text), "Margin" (`format::money(isolated_margin)`), "Funding"
   (`format::signed_money(−funding_paid)`, so money received reads positive; `pnl_color`); otherwise
   the 9 columns stay exactly as today. The side tag reads "LONG 20×" / "SHORT 5×" for a perpetual
   (leverage without `.0`). "Return" already comes from `return_ratio` (ROE after P6a).
2. Trades table: for a perpetual trade the "Fees" cell shows `commission + funding` with the hover
   text "Trading fees {c} · funding {f}"; "Net" is `net_pnl()` (includes funding, P1). A liquidated
   trade shows a second tag "LIQUIDATED" (Bad tone) after the side tag.
3. Panel status: under the owner note, when `host.perpetual_status()` is `Some`, draw it as one
   secondary-text line with a warning icon, in the same component as the owner note (not the red
   error banner).
4. Chart line: `OverlayPosition` gains `liquidation: Option<f64>`; `PaperCardState.positions`
   becomes `Vec<(PaperPosition, f64, Option<f64>)>` (P&L, liquidation price); where positions are
   drawn, a dashed horizontal line at the liquidation price in `theme::DOWN` with a small "Liq." pill
   at the right edge (the order-pill component, `theme::DOWN` tint), clipped like order lines; no line
   when `None` or off-scale. `configure_paper_cards` fills it from
   `host.perpetual_figures(position).and_then(|f| f.liquidation_price)`.
5. Account sheet: a section "Perpetual futures" after the commission field: "Default leverage"
   (`dropdown_field_with` over `crate::model::paper::perpetual::LEVERAGE_PRESETS` as "{n}×"; not
   the sheet's own `LEVERAGE_PRESETS` at `:20`, a different `[f64; 7]` list for the other classes), "Maker fee" and "Taker fee" (percent
   text fields with a "%" unit, valid `0 ≤ x ≤ 1`, error "Enter a fee between 0 % and 1 %."). The
   result writes `settings.perpetual.{default_leverage, maker_fee_percent, taker_fee_percent}` and
   keeps `leverage_by_instrument` from `base_settings`; reset fills them from the account.
6. Gallery fixtures: a perpetual long with funding paid and a mark near liquidation, a liquidated
   trade, the status line; the account sheet with its perpetual section.
7. Tests: the positions column set is 9 without perpetuals and 12 with one (the column builder as a
   pure function); the side tag text "LONG 20×"; the funding cell's sign; the trades fee hover text;
   account sheet: an invalid fee gives the error, a valid sheet writes the three settings and keeps
   `leverage_by_instrument`; `configure_paper_cards` passes the liquidation price for a perpetual and
   `None` for spot.

Must NOT: use blue, tiles or shadows; add a column for spot-only accounts; hand-size a menu; draw
outside the plot's clip.

Check: `cargo check --all-targets --locked && cargo test --locked --lib ui::paper && cargo test --locked --lib workspace::trade && cargo test --locked --lib layout_tests`
Done: check green; `git grep -n "Liq. price (est.)" src/ui/paper/tables.rs` and
`git grep -n "Perpetual futures" src/ui/paper/account_sheet.rs` hit. The helper renders the gallery
pictures the existing gallery tests produce and names them in its report for the user's look.
Commit: `Show leverage, margin, liquidation and funding of perpetual paper positions`.

### P9: MCP paper tools

Extra reading: `docs/agent-guides/mcp.md` (the paper rules `:200-215`), `docs/architecture/mcp.md`.

Files and anchors:
- `src/mcp/paper/tools.rs`: `PlaceOrderParams` `:92-130`, `paper_source` `:167-178`, `order_request`
  `:211-270`, tool descriptions `:307`, `:337`, `place_paper_order` `:453`, test `:646-652`.
- `src/mcp/paper/mod.rs`: role / source text `:~125-130`, `:~329`; `PaperPositionInfo` `:199-240`;
  `PaperOrderInfo` `:242-275`; `PaperFillInfo` `:306-335`; the trade info struct (grep `gross_pnl`).
- `src/host/mcp/paper.rs` (`place_paper_order` `:333`, where position infos are built).
- `src/mcp/tests/paper.rs`.

Steps:
1. `paper_source`: refuses only what `supports_paper_trading` refuses (CoinMarketCap); its doc line
   and error text name CoinMarketCap only. Replace the test: BinanceUsdm and Binance accepted,
   CoinMarketCap refused.
2. `PlaceOrderParams.leverage: Option<u32>`, doc "Binance Futures (source `binanceusdm`) only: 1 to
   125. Default: the leverage last used on that market, else the account's perpetual default (20). An
   open position keeps its own leverage; another value is refused." Given for another source →
   `INVALID` "leverage applies to Binance Futures perpetuals only"; outside 1-125 → `INVALID`. Passed
   into the request as `leverage: Some(n as f64)`.
3. Infos (new fields omitted when `None`, false or 0): `PaperPositionInfo.perpetual: Option<PaperPerpetualInfo>`
   with `leverage`, `margin_mode` (`"isolated"`), `isolated_margin`, `maintenance_margin`,
   `liquidation_price`, `mark_price`, `funding_paid`, `funding_rate`, `next_funding_time` (RFC 3339
   like the other times), from `host.perpetual_figures`; `PaperOrderInfo.leverage: Option<f64>`;
   `PaperFillInfo.liquidity: Option<String>` (`"maker"` / `"taker"`); trade info
   `funding: Option<f64>`, `liquidated: Option<bool>`. Role `"liquidation"` and price source
   `"mark_price"` were forced in P1: check them.
4. Tool descriptions: `degenview_get_paper_account` adds "A Binance Futures position also has
   `perpetual`: leverage, isolated margin, estimated liquidation price, mark price and funding.";
   `degenview_place_paper_order` adds "Binance Futures orders need a fresh mark price, which an open
   chart of the market provides."
4a. MCP orders and the mark (N8): `place_paper_order` and `check_order` for a perpetual call
    `host.want_marks(key, symbol)` first, so an agent with no chart drawn starts the feed; while no fresh
    mark exists the error is the `NoMarkPrice` text plus "Retry in a few seconds."
5. Tests (`mcp/tests/paper.rs`): a `binanceusdm` market order with `leverage: 10` and a mark present
   (`host.process_mark(PaperMark { …, timestamp: now_ms(), received_ms: now_ms() }, true)`) succeeds and
   the position info has `perpetual.leverage == 10` and a liquidation price; without a mark the first
   call is refused with the `NoMarkPrice` text and "retry", the mark then arrives, and the second call
   succeeds (N8); `leverage` on a `binance` order is `INVALID`;
   `leverage: 200` is `INVALID`; a spot position's JSON has no `perpetual` key; schema snapshots (if
   the suite keeps any) updated.

Must NOT: write paper state outside `PaperHost::{submit, modify, cancel, close_position}`; mention
`degenview_brokers` or `host::broker` under `src/mcp/`; loosen a permission.

Check: `cargo test --locked --lib mcp && cargo test --locked --lib host::mcp`
Done: check green; `git grep -n "does not support Binance Futures" src/mcp` prints nothing;
`git grep -n "margin_mode" src/mcp/paper/mod.rs` hits.
Commit: `Trade Binance Futures perpetuals on paper over MCP`.

### P10: docs and changelog

Extra reading: `changes/README.md`, `docs/agent-guides/releases-updates.md` (release notes part).

Files and anchors:
- New `docs/paper-perpetuals.md`: the feature reference.
- `AGENTS.md` "Required reading" table: one row.
- `docs/agent-guides/market-data.md`: "Paper-trading quotes" `:248-259`; the Binance Futures live-data
  note `:~186` (only if P5 used the `/ws/` fallback).
- `docs/icloud-sync.md`: "Newer versions" table (after the `binance_usdm` row `:193`); "Never synced"
  list `:42-43` (live paper quotes → add "mark prices").
- `docs/architecture/modules.md`: `model/` paper row (`:92`), host table, service table, `trading/`.
- `docs/agent-guides/mcp.md`: the paper-writes bullet `:207-210` (leverage is part of the order).
- New `changes/perp-paper-trading.md` (D18).

Steps:
1. `docs/paper-perpetuals.md`, plain sections: what trades as a perpetual (Binance Futures only;
   TradingView `.P` stays spot-style); leverage (per market, remembered, locked while open, bracket
   cap); fees (maker/taker rule); margin (isolated, one-way, formulas, the worked example); the two
   bracket tables with their date and why they are bundled (401 / placeholder findings) and whether each table is verified or unverified (P2 step 1a); mark prices
   (feed, demand, 10 s freshness from the local receive time); liquidation (trigger, price, −M outcome, notice); funding (history,
   15 s delay, state-driven retries, quantity held at the funding time, formula, odd milliseconds and the
    second-floored sort key); catch-up (when, last-price bars for stop-loss and take-profit and mark bars for liquidation, bar sizes, hit order, what never
   fills retroactively); persistence and older builds (D13, D14); geo-block (D15); MCP fields;
   "Verified" vs "Decided" list (verified: the endpoint answers in Context; decided: D3-D13).
2. `AGENTS.md` row: `| Paper trading of perpetual futures: leverage, isolated margin, mark prices, funding, liquidation, catch-up | [Paper perpetuals](docs/paper-perpetuals.md) |`,
   placed after the "Live trading" row.
3. `market-data.md` "Paper-trading quotes": one bullet "Binance Futures positions are valued and
   liquidated on Binance's mark price (`host::perpetual`, `<s>@markPrice@1s`), and funding comes from
   `/fapi/v1/fundingRate`; fills still use the chart price. See [Paper perpetuals](../paper-perpetuals.md)."
4. `icloud-sync.md` "Newer versions" row: "| Perpetual paper trading (`asset_class: perpetual`, margin
   state on positions, `leverage` on orders, funding on trades) | Checked at v0.5.1, v0.6.0-rc.34 and
   `edd801b4` with `git show`: every row holding a perpetual fails the strict paper read, so the older
   build shows the paper load error and saves nothing; an iCloud bundle with such rows waits in the
   inbox. An account without perpetual rows decodes; re-saving it drops the remembered leverages and
   perpetual fees (back to defaults). |" (wording adjusted to what P11 step 6 found).
5. `modules.md`: name `model/paper/perpetual/`, `model/paper/engine/`, `service/perpetual/`,
   `host/perpetual/` in their tables, one clause each.
6. `mcp.md`: in the paper-writes bullet, "a Binance Futures order may carry `leverage`; the engine,
   not the tool, checks it".
7. `changes/perp-paper-trading.md`: exactly the D18 line. Look in `changes/` first: no other fragment
   covers paper perpetuals.

Must NOT: edit `CHANGELOG.md`; restyle docs beyond these mentions; run `tools/release.sh`.

Check: `tools/changelog.sh check` (if it runs on this machine; else `cat changes/perp-paper-trading.md`
shows one `new:` line), `cargo test --locked --lib layout_tests` (docs links are not tested; open each
changed link target with `test -f`).
Done: `git grep -n "paper-perpetuals.md" AGENTS.md docs` hits at least twice; the fragment has one line.
Commit: `Document perpetual paper trading`.

### P11: verification

Runs in the worktree after P1-P10 are committed. Agents never launch the app.

Steps:
1. `cargo fmt --check` (exit 0; on failure `rustfmt --edition 2024` the listed files and commit into
   the packet that owns them).
2. `cargo clippy --all-targets --all-features --locked -- -D warnings` (CI's form).
3. `cargo test --locked` (fast suite; the Pine corpus is untouched); summary only (pass/fail counts,
   failing names).
4. `git diff main -- Cargo.toml Cargo.lock` is empty; `cargo deny check` if installed (it was not on
   this machine before: say so).
5. Live, once from the helper's network: `cargo test --locked --lib service::perpetual -- --ignored`
   (a 451/403 means a blocked network, not a failure: say so).
6. Older builds (R2, D14): with `git show` read the paper decode path at `v0.5.1`
   (`src/model/paper.rs`, `src/store/paper.rs`, `src/paper_host.rs`), `v0.6.0-rc.34` and `edd801b4`
   (`src/model/paper/mod.rs`, `src/store/paper.rs`, `src/host/paper/mod.rs`,
   `src/sync/engine/apply/paper.rs`): confirm `PaperAssetClass` has no `perpetual` there, the read is
   strict, `load_error` blocks every save, and the sync apply keeps an undecodable bundle. Also check
   the MCP background agent and any other reader of `paper_*` tables in those builds
   (`git grep -n "paper_trading()" <tag> -- src`). If any path would decode leniently and re-save,
   STOP and escalate. Record the result for P10's `icloud-sync.md` row.
7. Confirm the sync safety test from P1 step 12 exists and passes (`cargo test --locked --lib sync`);
   do not add it here (this packet commits nothing).
8. Plan audit: each D1-D22 has code or a test (list file:line per D); `git diff main --stat` touches
   no file outside the packets; `git grep -n "TODO\|FIXME" $(git diff main --name-only)` is empty.
9. Hand to the user for the visual check (they open the app): (a) open Binance Futures `BTCUSDT`;
   the order sheet shows Leverage (20×), Margin and "Liq. price (est.)"; (b) buy 0.01 at market at
   20×: the position shows "LONG 20×", Mark, Liq. price, Margin, Funding 0, and a dashed "Liq." line
   on the chart; (c) the leverage dropdown is locked while the position is open; (d) set a stop-loss
   between entry and liquidation; quit for longer than a funding time, reopen: the journal shows
   "Funding paid/received" and "Caught up …"; (e) the account sheet's "Perpetual futures" section;
   (f) TradingView `BINANCE:BTCUSDT.P` still trades spot-style (no leverage row); (g) MCP
   `degenview_get_paper_account` shows the `perpetual` object. Picture of the opened leverage menu
   (fits its rows).

Check: steps 1-4 exit 0.
Done: green checks, the live-test report, the older-build finding, the audit list, and the user's
"okay" on step 9.
Commit: none (fixes found here go into the packet they belong to, as a new commit).

### Dependency matrix

| Packet | Needs | Blocks | Size (one Sonnet helper) |
| --- | --- | --- | --- |
| P1 model types | none | all | 4 real files + ~20 files of one-line E0063/E0004 fixes |
| P2 perpetual math | P1 | P3, P5 | 5 new pure files |
| P3 engine core | P2 | P4 | `engine/mod.rs` (moved; read by anchor) |
| P4 engine events | P3 | P6a | `engine/perpetual.rs` + small edits in 2 files |
| P5 service | P2 | P6a | 2 new files + 1 line |
| P6a paper host side | P4, P5 | P6b | 3 files (new `host/paper/perpetual.rs`, `mod.rs`, tests) |
| P6b PerpetualHost and app | P6a | P7 | 5 files (new `host/perpetual/mod.rs`, `host/mod.rs`, `app/mod.rs`, `app/background.rs`, `workspace/trade/paper.rs`) |
| P7 sheet, ticket, backend, gate | P6b | P8, P9 | 9 files, small edits |
| P8 paper UI | P7 | P10 | 6 files |
| P9 MCP | P7 | P10 | 4 files |
| P10 docs, changelog | P8, P9 | P11 | 6 docs + 1 new doc + 1 fragment |
| P11 verification | P10 | done | commands, older-build check, audit, user check |

## Risks

- **R1 Bracket tables drift.** Binance changes its brackets; Tables A and B are bundled. Liquidation
  prices can differ from Binance's by a fraction of a percent (Table B is provisional and tier 1 is
  deliberately tight; P2 step 1a verifies or marks each table "unverified"). Mitigation: the
  "(est.)" label, the tables' date in their doc comment and in `docs/paper-perpetuals.md`; a refresh
  is a one-file edit.
- **R2 Older-build safety rests on strict decoding.** An older build that decoded perpetual rows
  leniently and re-saved them would strip the margin state (a position with M = 0 liquidates at
  once). Mitigation: P11 step 6 reads v0.5.1, v0.6.0-rc.34 and `edd801b4`; the sync round-trip test;
  release candidate first.
- **R3 Catch-up ambiguity.** One bar cannot order two hits. Mitigation: the adverse-first rule (D12),
  1 m bars for gaps up to a day, documented.
- **R4 Two price sources.** Fills and stop-loss / take-profit (live and catch-up, F5) on the last price,
  liquidation and P&L on the mark: a position can show a small
  loss right after its fill when the two differ. Accepted (Binance shows the same); documented.
- **R5 Socket count.** One mark socket per symbol; dozens of perpetuals open dozens of sockets
  (Binance allows 300 connections per 5 min per IP). Mitigation: leases close unused ones; a combined
  stream is future work.
- **R6 Funding publication delay.** Binance lists the event a few seconds after `T`. Mitigation: the
  15 s delay and a state rule (due while `oldest_funded_ms < due`, normal backoff, no try cap); anything
  missed is fetched from `funded_through_ms` by the next job (history is cumulative).
- **R7 No frames, no ticks.** Marks are drained on the app's frame tick; a hidden app may tick rarely.
  Mitigation: the 10 s catch-up rule (D12) covers every gap.
- **R8 Geo-blocked with open positions.** Positions wait (D15) and the panel says why; a user who
  never regains access cannot close them (closing needs a Binance Futures price). Accepted for v1
  (Open question 6).
- **R9 Literal churn in P1.** ~80 struct literals gain fields. Mitigation: compiler-driven, one line
  each, nothing else in those files.
- **R10 Engine move.** `engine.rs` → `engine/mod.rs` makes the P3 diff look large. Mitigation: the
  move is a pure `git mv` at the start of P3; reviewers read `git diff -M`.
- **R11 Original checkout.** It holds unrelated uncommitted work. Mitigation: a separate worktree;
  nothing there is stashed, staged or committed.

## Out of scope

- Cross margin, hedge (dual-side) mode, adding or removing isolated margin, reduce-only and post-only
  orders, auto-deleveraging, the insurance fund, multi-asset margin.
- COIN-M (`dapi`) and dated futures; other venues' perpetuals; TradingView `.P` charts as perpetuals.
- Live (real) futures trading.
- Exchange lot-size, tick and minimum-notional filters (D19); exact brackets through an API key.
- Entry orders filling while the app is closed (unchanged paper rule).
- Settlement of a delisted contract.
- A combined mark stream; mark-price or funding series on charts; a separate funding history table
  (funding is in the journal, positions, trades and MCP).

## Open questions (default applied)

1. Margin mode: **isolated only** (default) vs cross as well. Cross is a follow-up plan.
2. Default leverage: **20×** (Binance's default for a new symbol) vs 10×.
3. TradingView `BINANCE:X.P` paper trading: **keep it spot-style** (default) vs refuse paper there.
4. Venue lot-size and minimum-notional filters: **not enforced** (default).
5. Liquidation price source: **bundled tables** (default) vs an optional user API key for exact brackets.
6. Geo-blocked user with open positions: **positions wait** (default) vs offering "Close at last known mark".
7. Funding history as its own table: **no** (default; journal, positions, trades and MCP show it).
8. Release: **next MINOR release candidate** (`0.6.0-rc.N`), per the AGENTS.md table (store schema,
   possible data loss); never promoted, the final version is a fresh tag.
