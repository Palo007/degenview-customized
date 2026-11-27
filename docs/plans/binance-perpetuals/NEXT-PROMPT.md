# Execution prompt: Binance USDⓈ-M perpetuals (native source)

Paste everything below the line into a fresh Claude Code session opened in
`C:\Backup\CoDiNG\Trading\degenview` (the main checkout).

---

/dispatch Execute the reviewed plan `docs/plans/binance-perpetuals/plan.md`: add Binance USDⓈ-M
perpetuals as a native chart source (`DataSource::BinanceUsdm`, shown as "Binance Futures"),
with TradingView kept as the fallback.

## Ground rules

- Read `AGENTS.md` and the guides it requires for this work first: `docs/agent-guides/core.md`,
  `docs/agent-guides/market-data.md`, `docs/symbol-picker.md`, `docs/agent-guides/storage.md`,
  `docs/icloud-sync.md`, `docs/market-flow.md`, `docs/agent-guides/ui-style.md`, `changes/README.md`.
- The plan is decision-complete and was reviewed by Momus and Oracle. Its decisions (D1–D18) are
  settled. Do not reopen them. If the code contradicts a decision, stop that packet and ask me.
- The plan's last open question is answered: the display name is "Binance Futures" (the plan's
  default). Treat it as settled, like the D-decisions.
- Work in a new worktree on a new branch from `main`. Use the command in the plan's
  "Branch and worktree" section (`feat/binance-perpetuals`). The main checkout has unrelated
  uncommitted Pine work: do not touch it, and do not stash it.
- The worktree builds into its own `target/`. Never share `CARGO_TARGET_DIR` with another worktree.
- Never launch DegenView and never move the mouse. When the code is done, give me the in-app
  checklist from P7 and I will run the app myself.
- No new crates, no git dependencies, `--locked`, `cargo deny check` must stay clean.
- No network in the default `cargo test`. Live tests stay `#[ignore]`. Run them once in P7 and
  report the results. If one fails with HTTP 451/403, that is a geo-block: report it, it is not a bug.

## How to run it

- Run one packet at a time, in the order of the plan's dependency matrix:
  P1 → P2 → (P3, P4, P5) → P6 → P7.
  Run P3, P4 and P5 in parallel only if their file lists do not overlap. If they overlap, run them
  one after another.
- Give each packet to one `general-purpose` helper with `model: "sonnet"`. Paste that packet's
  full text from the plan into the brief, together with the D-decisions it names. Keep each helper
  under ~100k tokens. If a helper reports "NOT done", send the rest to a fresh helper as a new packet.
- After each packet, you (the main session) run its check command and its Done grep yourself.
  Then commit, using the commit message the plan gives for that packet. Do not go on while a check fails.
- P1 leaves `TODO(Pn)` stand-ins. Each later packet's Done check must grep its own TODOs away.
  Before P7, `rg "TODO\(P[0-9]\)"` must find nothing.
- P7 also does the data-safety step. Read the layout and watchlist decode paths at `v0.5.1`.
  If an older build would overwrite a saved row that it cannot decode, STOP and tell me before you go on.
- After P7, run `/code-review medium` on the branch diff. Fix the real findings.
- Do not push and do not open a pull request until I say so.

## Report to me at the end (short, plain words)

1. What was built, packet by packet, with the commits.
2. Test, clippy, fmt and deny results, and the live-test results.
3. The result of the v0.5.1 data-safety check.
4. The in-app checklist for me to run.
5. Release advice from the AGENTS.md table. A new source touches saved data, so I expect a
   MINOR release candidate. Do not run `tools/release.sh`.
