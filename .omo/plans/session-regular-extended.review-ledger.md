# session-regular-extended — Review Ledger & Decision Knowledge Base

> Companion to `docs/plans/session-regular-extended.md`. Purpose: stop review cycles from re-litigating settled decisions. Every future Metis/Momus/Oracle run must check this ledger first; a finding that contradicts a `LOCKED` decision is a reviewer error, not a plan defect — unless new evidence (code change, failed acceptance) proves the decision wrong.

**Project:** DegenView (C:\Backup\CoDiNG\Trading\degenview) — session-regular-extended
**Plan slug:** `session-regular-extended`
**Created:** 2026-11-19
**Status:** ACTIVE — 0 review cycles completed; REVIEW-CLOSED holds
**Line count:** 173

---

## Placeholder Contract

| Placeholder | Meaning | Example |
|---|---|---|
| `session-regular-extended` | Short identifier for feature under review | `my-feature` |
| `Supertonic TTS (C:\Backup\Tools\TTS)` | Project name and root path | `My Project (C:\path\to\project)` |
| `docs/plans/session-regular-extended.md` | Path to the implementation plan | `.omo/plans/my-feature.md` |
| `.omo/plans/session-regular-extended.review-ledger.md` | Path to this review ledger | `.omo/plans/my-feature.review-ledger.md` |
| `173` | Approximate line count of the plan | `170` |
| `2026-11-19` | Date of creation or review cycle | `2026-01-15` |
| `0` | Number of locked decisions D1-D[N] | `12` |
| `| D1 | **Decision 1: pending** — awaiting first review cycle | TBD | Cycle 1 | — | — |` | Filled D-rows for §2 | `D1...D12 rows` |

---

## 1. Why this ledger exists

First review of this plan. The ledger keeps settled points settled across cycles.

| Cycle | When | Reviewers | Verdict | What happened next | Novelty |
|-------|------|-----------|---------|--------------------|---------|
| 0 — Draft + research | 2026-11-19 | Owner draft + 3 research agents | Research answers written into plan | User locked D1-D2 | Baseline |
| 1 — First review | 2026-11-19 | Metis + Momus + Oracle | REJECT → patched | D8-D14 locked, plan Phases rewritten | Genuine latent-defect discovery |

**Rule:** Before any review, read §2 and treat LOCKED decisions as constraints; do not re-open them without new code evidence. Report any contradiction as LT-1.

---

## 2. Locked decisions (do not re-litigate)

| # | Decision | Rationale (with citation) | Locked since | Reversible? | If you want to change it, you must… |
|---|----------|---------------------------|--------------|-------------|-------------------------------------|
| D1 | Session switch lives in chart settings **and** the toolbar | User choice 2026-11-19; plan "Decisions" section | Cycle 0 | Yes | Ask the user |
| D2 | Pre/post bars shown by a **tinted background** (faint neutral, not blue), not dimmed candles | User choice 2026-11-19; AGENTS.md "Never blue", "Flat style" | Cycle 0 | Yes | Ask the user |
| D3 | No new field on `Kline` | Plan "Facts already known"; Kline built in ~115 files | Cycle 0 | No | Show a cheaper path is impossible |
| D4 | Reuse `MarketSessions` (`src/pine/time/trading_session.rs:103`); no second window table | Research answer 7 | Cycle 0 | Yes | Show it cannot hold source-given windows |
| D5 | 1D and above always request regular data | Research 2 (Yahoo daily identical), 5 | Cycle 0 | Yes | Live TradingView evidence that daily differs and the user wants it |
| D6 | First version covers TradingView and Yahoo only; Alpaca out of scope | Plan Goal; research 3 (IEX only) | Cycle 0 | Yes | Ask the user |
| D7 | No keyboard shortcut | Plan Phase 3; TradingView has none | Cycle 0 | Yes | Ask the user |
| D8 | Mode travels as new default trait methods `fetch_klines_session`/`_range_session` returning `(Vec<Kline>, Option<MarketSessions>)`; only TradingView and Yahoo override; never store mode on the `&'static` sources | Cycle 1: Metis C1, Momus M1, Oracle M2 (`service/mod.rs:179`, `tradingview/mod.rs:26`) | Cycle 1 | Yes | Show a cheaper race-free path |
| D9 | Session windows come only from the source; none = no switch, no tint, Regular. No `for_kind("stock")` fallback for TV/Yahoo | Cycle 1: Metis C3, Momus M2, Oracle C1 (`ui/chart/card/body.rs:36-47` maps TV/Yahoo to "crypto") | Cycle 1 | Yes | Evidence a source gives no windows for a stock that needs a tint |
| D10 | `MarketSessions` stays in `pine/time`; add `classify` + source constructor; zone via `timezone::canonical` to a `&'static` name | Cycle 1: Oracle m7, M4; Momus m5 (`trading_session.rs:104`) | Cycle 1 | Yes | Show the move is cheap |
| D11 | `LiveFeed` identity includes the mode; updates route by (symbol, mode) | Cycle 1: Metis C2, Momus M1, Oracle M5 (`workspace/chart/live.rs:18-46`) | Cycle 1 | No | — |
| D12 | Per-chart `session` follows the `scale_mode` pattern (PersistedChart, ChartConfig, ChartContext), not ChartCanvas, not templates; tint on/off is a canvas look setting | Cycle 1: Metis M5, Oracle M6 (`chart-canvas.md:150-155`) | Cycle 1 | Yes | Ask the user |
| D13 | Callers other than the chart (overlays v1, other-symbol Pine security, Pine Studio preview, portfolio, watchlist, MCP) pass Regular | Cycle 1: Metis M8, M9 | Cycle 1 | Yes | Ask the user |
| D14 | Below 1D follows the mode; a bar's kind is its open time's kind | Cycle 1: Metis M7 | Cycle 1 | Yes | Ask the user |

---

## 3. Work history

- 2026-11-19: Plan drafted by owner. Three research agents answered research paths 1-7 (plan "Research answers"). User locked D1-D2.
- Files touched: `docs/plans/session-regular-extended.md`, this ledger. No product code yet.

---

## 4. How to use this ledger (for you + future reviewers)

### For you (owner)

- **When a new review flags a CRITICAL, check column "Locked since" first.** If it's in D1-D14, the reviewer is likely re-litigating. Ask: "Does this contradict D[N]? If so, is there new evidence (failing test, code change) or is it a repeat?"
- **To change a LOCKED decision** — say so explicitly (e.g., "change D1 to [new value]") and update the ledger + plan + all affected acceptances atomically. Don't let a reviewer silently flip it.
- **To stop a review storm** — if 2 consecutive cycles find no new CRITICALs and only MINORs, declare "review closed" and proceed to `$start-work`. This plan reaches that point after the current patch.

### For reviewers (Metis/Momus/Oracle — copy into their prompt)

> Before auditing, read `.omo/plans/session-regular-extended.review-ledger.md` §2. Treat D1-D14 as constraints. If your finding contradicts a LOCKED decision, label it `LT-1 (ledger tension)` and justify with new code evidence; do not count it as a plan defect otherwise. Check §3 for prior cycles to avoid duplicate findings. Report findings grouped by `NEW` vs `LT-1`.

### Stop rule for this plan (applied now)

- **After this patch, the plan is REVIEW-CLOSED.** Next step is `$start-work session-regular-extended` (or `--worktree`). Any further review must be triggered explicitly and must cite new evidence, not re-raise D1-D14.
- If you still want another review, run it with the ledger in the prompt — it will be ~5× faster and should return `PASS` or only `LT-1` tensions.

---

## 5. Change log (ledger-tracked)

| Date (UTC) | Change | Reason | Plan lines affected |
|------------|--------|--------|---------------------|
| 2026-11-19 | Decisions D1-D2 recorded (both placements; tinted background) | User | Decisions |
| 2026-11-19 | Phases 0-6 rewritten: trait default methods, source-only windows, LiveFeed mode identity, scale_mode-style setting, Regular for other callers, cache task dropped, dim-candles line removed, tests and Done-when extended | Cycle 1 C×3 / M×9 (merged) | Phases, Done when |

---

## 6. Open questions

- ~~TradingView subsession ids and session string format~~ ANSWERED 2026-11-20 (live capture, NASDAQ:AAPL 5m,
  `"session":"extended"`, ignored test `live_symbol_resolved_for_an_extended_read`): `symbol_resolved` has
  `timezone:"America/New_York"`, `has_extended_hours:true`, top-level `session`/`session_display` = `"0400-2000"`
  (the extended span, NOT the regular hours), `subsession_id:"extended"`, and `subsessions[]` with ids `night`
  (2000-0400, private), `24h` (2000-2000), `premarket` (0400-0930, private), `regular` (0930-1600),
  `postmarket` (1600-2000, private), `extended` (0400-2000). Session strings carry no day suffix (read as all
  seven days); `session-correction` holds early closes. Parser reads `regular`/`premarket`/`postmarket` ids.
- `ta.vwap` reset logic: read in Phase 5.

---

## 7. What to do next

- Start Phase 1 of `docs/plans/session-regular-extended.md`.
- REVIEW-CLOSED rule: one more cycle with 0 new CRITICAL closes review; further cycles only on new code evidence.
