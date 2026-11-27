# Momus review: perp-paper-trading/plan.md

Reviewer: Momus (opus), 2026-11-26. Question: can a Sonnet helper execute each packet with no
questions? Anchors spot-checked on `main` (`edd801b4`). Findings appended as found.

## Context anchors

- NOTE (L34-41): spot-checked `source.rs:234-238`, `PaperAssetClass` `mod.rs:32-38`, `leverage` `:159-169`,
  engine.rs 1807 lines and fn anchors `submit :180`, `try_accept :239`, `metrics :430`, `evaluate :502`,
  `fill :586`, `apply_position :672`, `rebalance_protection :895`, `liquidation_price :1167`,
  `commission :1271`, `now_ms :1315`: all exact. main HEAD = `edd801b4`.

## Findings

### P1
- NOTE (L360-362): Check modules `store::paper`, `sync`, `model::paper` exist on main (`src/lib.rs` `mod sync`, `src/store/paper.rs`). `skip_serializing_if` count on main is 0, so the ">= 7" Done grep is meaningful (7 new attrs listed in steps 3-5). `PaperAccountSettings` is `Clone` not `Copy`, so a `BTreeMap` field compiles; `PaperTradingSnapshot` derives `PartialEq`+`Default`, so `marks: HashMap<String, PaperMark>` with `PartialEq` on `PaperMark` compiles. OK.
- NOTE (L376-395): Bracket arithmetic re-derived: Table A amounts 0/300/1,500/12,000/132,000/482,000/2,982,000 correct; `rate < 1/max_leverage` holds for every tier of A and B; worked LP 57,228.9157 / 62,749.0040 correct. OK.

### P3
- NOTE (L447-453): `liquidation_price` callers on main are exactly `metrics` (:453) and `unrealized_pnl` (:489); `leverage` :1072, `funds_needed` :1083, `check_fill_funds` :1122 exist. `fill` signature on main is `(order, quantity, price, source, bracket)`, so the P4 call `fill(order, qty, price, MarkPrice, None, liquidity, at_ms)` matches P3 step 5's appended params. OK.
- NOTE (L511-512, P4): `pub(super)` on `fill`/`apply_position`/`event`/... is unnecessary: `engine/perpetual.rs` is a child module of `engine` and already sees the parent's private items. Harmless; a helper may skip it. No fix required (optionally: "no visibility change needed; child module sees private items").
- NOTE (L524-530, P4): `fill` returns early when `!order.status.is_working()` and calls `check_fill_funds`; the plan correctly routes the liquidation fill through `apply_position` directly (order already `Filled`), so the helper must replicate `fill`'s cash/realized-P&L update by hand. Fix (optional): name the exact lines in `fill` (:586-670) that move cash and realized P&L so the helper copies them.

### P5
- NOTE (L580-582): templates exist on main: `service/taker_flow/binance.rs` (`Keepalive::Frame` :28, `max_data_silence` :27 is 600 s there; plan's 30 s is a deliberate choice for a 1 s stream, fine), `LiquidationFeed` `service/liquidation/mod.rs:18`, `http::Error::Status(u16)` `net/http.rs:63-65`. OK.

### P6
- NOTE (L645-646): `app/mod.rs` `liquidations` init :410, ticks :457-458, `paper: Arc<Mutex<PaperHost>>` field :138 (so `&self.paper` derefs to `&Mutex<PaperHost>`), `background.rs` `tick_paper_sound` :63, `work_queue::start_for(source, repaint: Option<&egui::Context>, job)` :281 (note: takes `Some(ctx)`, not `ctx`), `host/paper/tests.rs` exists. OK.
- NOTE (L702-704): in `sync_paper_quotes` the first filter (:25 on main) is `!chart.is_market() || !Self::supports_paper_trading(chart.source)`, which still excludes `BinanceUsdm` until P7 flips the gate. "Before the panel_visible / tracks filter" is ambiguous about the source filter. Fix: say "after the `is_market`/`supports_paper_trading` check and before the `panel_visible`/`tracks` check (:29); it takes effect once P7 opens the gate". P6 tests target the host, so P6 still passes.
- NOTE (L705-710): "`perpetual_watch` ... drops it after 3 s" needs controllable time; `want_marks` "stamps now" with `Instant`. Fix: add "give `want_marks` an internal `want_marks_at(key, symbol, Instant)` (or make the 3 s check take `now: Instant`) so the test does not sleep".

### P7
- NOTE (L741-743): `TicketCaps` derives `Clone, Debug, Eq, PartialEq` (`trading/model.rs:115`), 8 literals on main. `LeverageCaps` must derive the same four (Vec<u32>/u32/Option<String> allow `Eq`). Fix: add "`#[derive(Clone, Debug, Eq, PartialEq)]`" to the `LeverageCaps` line.
- NOTE (L780): Done grep `"CoinMarketCap | Self::BinanceUsdm"` matches main's `Self::CoinMarketCap | Self::BinanceUsdm` (source.rs:238), so it is meaningful. OK.

### P8
- NOTE (L820-821): `account_sheet.rs:20` on main already has a local `pub const LEVERAGE_PRESETS: [f64; 7] = [1, 2, 5, 10, 20, 50, 100]` (and `MAX_LEVERAGE = 1000.0`), which differ from P2's `perpetual::LEVERAGE_PRESETS: [u32; 11]` and `MAX_LEVERAGE = 125`. A helper editing that file will pick the local one. Fix: write "`crate::model::paper::perpetual::LEVERAGE_PRESETS` (not the sheet's own `LEVERAGE_PRESETS`)" in step 5.
- NOTE (size): P6 (7 files, new `PerpetualHost` + app wiring + tests) and P8 (tables.rs 946 + chart_trading + account_sheet 688 + galleries) are the heaviest packets; both are read-by-anchor and should fit <100k, but if a helper runs short, split P6 into 6a (`PaperHost` side, steps 1-2, 6 host tests) and 6b (`PerpetualHost` + app + `sync_paper_quotes`), and P8 into tables/panel vs chart line/account sheet.

### P9
- NOTE (L874-878): MCP tests get the real `PaperHost` through `harness.paper()` (`mcp/tests/paper.rs:47-70` seeds quotes with `process_quote`), so "a mark present" is `host.process_mark(PaperMark{.., timestamp: now_ms()}, true)` after P6. Executable. Done grep "does not support Binance Futures" exists on main (`mcp/paper/tools.rs:174`), so meaningful. `PaperHost::{submit, modify, cancel, close_position}` exist (:309, :340, :335, :440). OK.

### P10 / P11
- NOTE (L932): `tools/changelog.sh` exists on main. Tags `v0.5.1`, `v0.6.0-rc.34` exist; `v0.5.1:src/paper_host.rs` and `v0.5.1:src/model/paper.rs` exist (P11 step 6 paths valid). Sync fns `split_bundle` (`sync/record/paper.rs:71`), `bundle_value` (:60), `decodes` (`sync/engine/apply/paper.rs:21`) exist. OK.
- NOTE (L960-961): the sync round-trip test (perpetual rows through `split_bundle`/`decodes`/`bundle_value`, byte-identical) is the main old-build/iCloud safety test but sits in P11 ("add it here if P1 did not"), while P11 says "Commit: none". Fix: move it into P1 step 12 (P1 already runs `cargo test --lib sync`) and keep P11 step 7 as "confirm it exists".
- NOTE (L943): `cargo fmt --check` does not write, so it does not conflict with the "never `cargo fmt`" rule; fine.

## Verdict

OKAY. 0 FAIL, 11 NOTE. Every spot-checked anchor on `main` (`edd801b4`) is real and at the
stated line; packets have concrete steps, runnable Check commands and meaningful Done greps;
dependency order is right (P2 before P5 for `FundingEvent`/`MarkBar`; P6 after P4+P5; P9 after P7).
Tests, docs, changelog fragment, MCP and older-build safety are all covered. The notes above are
optional clarifications that save a helper a guess (top three: P8 preset constant, P6 `want_marks`
placement vs the gate, sync round-trip test into P1).
