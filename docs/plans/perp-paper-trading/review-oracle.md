# Oracle review: perp paper trading plan (design correctness and risk)

Scope: margin/liquidation/funding maths, D8 tables, funding catch-up (D11-D13), liquidation cost,
fresh-mark checks, geo-block, old-build data safety (D14), MCP surface. Code claims checked on `main`.

Verified OK: isolated LP formulas and worked example (lines 88-94) match Binance's one-way isolated
formula with TMM=UPNL=0; D10 commission = max(M+gross,0) makes the liquidation leg cost exactly the
remaining M (at LP, M+gross = Q*LP*r - cum = maintenance margin).

## Findings

### F1 FAIL: catch-up merge puts the funding event after its own bar (plan 538-539, D12 217)
Problem: funding times are odd milliseconds (`...200003`, line 69) while mark bars open on the
round second (`...200000`). "A funding event first when it shares a bar's millisecond" therefore
never fires: the 08:00 bar (1 m, or a whole hour at 1 h) is walked before the 08:00 funding. A stop,
take-profit or liquidation inside that bar closes the position first and the funding it owed at
08:00:00.003 is never charged; with 1 h bars that is a whole hour of price action reordered.
Fix: merge on a sort key `funding_key = time_ms - time_ms.rem_euclid(1000)` (or "funding before
every bar with `open_ms >= floor_to_minute(time_ms)`"), funding first on ties. Add a test with
funding at `open_ms + 3` and a stop hit in that bar: funding is charged, then the stop fills.

### F2 FAIL: funding uses the quantity at settlement time, not at the funding time (D11 207-213, P4 532-536, P6 688)
Problem: the live job runs 15 s to ~10 min after T and charges `signed_qty` of the position as it is
then. A close in that window loses the charge (the position is gone; `apply_position` already
moved `funding_paid` to the trade); an add is charged on quantity that was not open at T; a
reversal resets `funded_through_ms` to the fill time (> T) so the event is skipped. Binance charges
the position held at T. D11's "only positions open at the funding timestamp pay" is not what P4 does.
Fix: when a fresh mark's `E` (or the host's clock) passes T, the engine records on each owned
position a `pending_funding: Vec<(time_ms, signed_qty)>` snapshot (serde default, skip-if-empty;
also add it for the catch-up path when a fill lands between T and settlement). `apply_funding`
settles snapshots by time: cash/realized P&L always; `funding_paid`/M only if the position still
exists, else add the amount to the closed trade that ended it (or the account journal). Test: close
5 s after T, funding arrives later and is charged on the closed trade.

### F3 FAIL: a failed or exhausted funding job can drop an event forever (D11 210-211, D12 216, P6 678-688)
Problem: the catch-up job fetches funding from `oldest_checked_ms`, not from `oldest_funded_ms`.
Live marks keep advancing `checked_through_ms` while the funding job fails (REST and socket are
independent; `fundingRate` has its own 500/5 min/IP limit). After 20 tries the host "waits for the
next due time"; nothing then fetches the gap `(funded_through, checked_through]`, so the event is
skipped unless the next live job happens to start at `oldest_funded_ms`, which P5/P6 never say.
Fix: every funding fetch (live job and catch-up) uses `after_ms = min(oldest_funded_ms)` over the
symbol's owned positions; catch-up fetches bars from `oldest_checked_ms` but funding from
`min(oldest_funded_ms, oldest_checked_ms)`. Replace "at most 20 tries" with a state rule: a job is
due whenever `oldest_funded_ms < due_funding[symbol]` and `now >= due + 15 s`, with the normal backoff.

### F4 FAIL: mark freshness is measured against the local clock using Binance's event time (D6 174, P3 462, P4 521, P5 608, P6 683)
Problem: `MarkUpdate` carries only `event_ms` (Binance `E`) and P6 builds `PaperMark.timestamp` from
it; freshness is `now_ms() - timestamp <= 10_000`. A Mac clock 10 s behind Binance makes every mark
"fresh" for 10 s too long after the socket dies; one 10 s ahead (no NTP, VM, manual clock) makes every
mark stale: no perpetual order can be placed and no liquidation runs, silently.
Fix: `MarkUpdate` and `PaperMark` gain `received_ms` (local `now_ms()` stamped by the socket thread
when it stores the update). Freshness (`NoMarkPrice`, `process_mark`'s act gate, `mark_age_ms`) uses
`received_ms`; mark ordering and `checked_through_ms` keep the exchange `event_ms` (same clock as the
REST bars and funding times). Test: `event_ms = now + 60 s` still counts as fresh.

### F5 FAIL: catch-up fires stop-loss/take-profit on mark bars, live paper fires them on the last price (D12 217-220, P4 540-544, R4)
Problem: live protection fills from chart quotes (last price, `sync_paper_quotes`); catch-up fires
them on `markPriceKlines` high/low. Because `checked_through_ms` is saved only with a ledger change
(D13), every restart, wake, socket gap over 60 s or iCloud-triggered reload (main
`src/app/background.rs:110-113` reloads on any synced `paper_account` change, dropping unsaved
`checked_through_ms`) re-walks up to hours of already-watched time on a different price series. A
stop the last price never touched but the mark did fills retroactively and back-dated, after the
user watched it not fill.
Fix: catch-up also fetches last-price bars (`/fapi/v1/klines`, public, same paging and weight; reuse
the USDM kline fetch of `service/market/binance.rs` behind a `service::perpetual` wrapper); `hits`
takes stop-loss/take-profit from last-price bars and liquidation from mark bars, merged by bar time
(adverse-first rule unchanged). N3 shrinks the re-walked window.

## Notes

### N1 NOTE: funding can drain M to zero without liquidating (P4 534, D9 193)
`isolated_margin = (M - p).max(0.0)` lets cash fall by more than M (breaks "loses exactly M") and,
live, leaves a position whose new LP is already past the mark until the next fresh mark. Fix: in
`apply_funding`, after each event recompute LP; if the event mark is at or past it, liquidate at the
event mark with `at_ms` = event time (commission formula unchanged, so the remaining M is the loss).
Keep `.max(0.0)` only as an integrity guard. Test: funding that crosses LP liquidates at funding time.

### N2 NOTE: socket gaps between 10 s and 60 s are never re-checked (D12 214, P6 686)
A mark that touched LP during a 40 s reconnect is missed; the next fresh mark moves
`checked_through_ms` past the gap. Fix: start a catch-up when the gap since the last acted mark
exceeds `MARK_MAX_AGE_MS` (one small 1 m call), not 60 s. Likewise after `apply_catch_up`, re-run
`process_mark` on the stored latest mark with act = true (marks between `until_ms` and job completion
were stored but not acted on).

### N3 NOTE: reload drops in-memory checked_through_ms (D13 224, P6 652)
`reload` keeps `marks` but not unsaved `checked_through_ms`, so each synced change from another Mac
can trigger a catch-up and suspend live liquidation while it runs. Fix: on `reload`, for each owned
perpetual position present before and after (same account + key), keep the max of stored and
in-memory `checked_through_ms`.

### N4 NOTE: first catch-up bar includes prices from before the open or the last check (P4 539, D12 216)
Bars are kept when `close_ms > checked_through_ms`, so the bar containing the open/last check brings
in earlier highs/lows (up to an hour with 1 h bars): a stop placed after a dip fills on that dip.
Fix: always use 1 m bars for the first hour of a catch-up, act only on liquidation in a bar with
`open_ms < checked_through_ms`, and fill a gapped stop at the worse of stop price and bar open.

### N5 NOTE: bracket picked at entry notional is non-conservative for shorts near a tier cap (D8 185, P2 399)
Binance selects the bracket on mark notional. A short's LP is above entry, so notional at LP can be
in the next tier (higher rate and cum) and Binance's LP is closer. Fix: compute LP with the entry
bracket, recompute with `bracket(|Q| * LP)`, keep the tighter one (long: higher, short: lower);
`maintenance_margin` uses the bracket of the mark notional.

### N6 NOTE: D8 tables must be verified before merge; Table B is not conservative for thin symbols (P2 381-388, R1)
From memory Table A matches BTCUSDT's long-standing brackets (caps, max leverage, rates; derived cum
0/300/1,500/12,000/132,000/482,000/2,982,000 check out arithmetically). ETHUSDT has historically had
its own table, so sharing Table A is unverified. Table B (tier 1 50x / 1.00 %) is looser than Binance
for new or thin listings that start at 20x / 2.5 % or 10x / 5 %: Binance liquidates earlier there,
contradicting "errs early". How to verify (dev time only, never at runtime): (1) Binance web
Futures > Trading Rules > Leverage & Margin page (binance.com/en/futures/trading-rules/perpetual/leverage-margin),
per symbol; (2) with any read-only API key, signed `GET /fapi/v1/leverageBracket` dumps every symbol.
Record date and source in the `brackets.rs` doc comment and `docs/paper-perpetuals.md`.
Fix: a verified ETHUSDT table; Table B tier 1 no looser than common thin-symbol tiers (e.g. 20x /
2.5 %), plus optionally a Table C for the top ~20 symbols from the same snapshot.

### N7 NOTE: no "would liquidate at once" guard (P3 step 4, 460-465)
At 125x LP is ~0.4 % from entry; fills use the last price, liquidation the mark, so a divergence
larger than that liquidates a new position on the next tick. Binance refuses such orders. Fix: in P3
step 4 compute the resulting LP with `after_fill` at the reference price and refuse when the fresh
mark is at or past it (`WouldLiquidate`, "This order would be liquidated at once at the current mark price.").

### N8 NOTE: MCP perpetual orders depend on a drawn chart for the mark (P9 872, D7 179-181)
An agent with no drawn Binance Futures chart gets `NoMarkPrice` and no way to get a mark. Fix:
`place_paper_order` / `check_order` for a perpetual call `host.want_marks(key, symbol)` first, and the
MCP error adds "retry in a few seconds"; test: first call refused, mark arrives, second succeeds.
Rest of the MCP surface is fine: new fields optional and omitted, `leverage` additive under
`deny_unknown_fields`, no permission change.

### N9 NOTE: 418 is an IP ban, not "busy" (P5 590)
Honour `Retry-After` for 418 and 429 (fallback 5 min flat for 418) instead of 30 s doubling.

## Verified OK on main (no change)
- D14: `src/store/paper.rs` `paper_trading()` reads every table strictly; the only two saves
  (`src/host/paper/mod.rs:415`, `:567`) are behind `load_error` checks (`:373`, `:531`); v0.5.1
  `src/paper_host.rs` has the same guards (`:229`, `:358`). Sync identity retagging and bundles work on
  raw JSON (`src/sync/record/paper.rs`); the new fields hold no ids. Latest tag is `v0.6.0-rc.34`, so
  Open question 8 means `0.6.0-rc.35` on the open RC line.
- D15 geo-block: REST-learned block, 5 min retry, nothing charged meanwhile, gap covered by the next
  catch-up: sound once F3 fetches funding from `funded_through`.
- D10 liquidation cost and trade net P&L of -(initial M) - entry fee hold with
  `net_pnl = gross - commission - funding`, provided N1 removes the floored-M case.
