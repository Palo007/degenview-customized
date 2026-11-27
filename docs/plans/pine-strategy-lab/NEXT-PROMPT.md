# Next session: Pine Strategy Lab + Claude Code (written 2026-11-25)

## Paste this as the first prompt of the new session

> Read docs/plans/pine-strategy-lab/NEXT-PROMPT.md and continue from "Order of work".
> Work in packets (each helper under ~100k context; the hook ~/.claude/hooks/context_budget.py
> warns at 105k and stops at 125k). Give me the progress file path first, then start with step 1.

## Where things stand
- Repo: C:/Backup/CoDiNG/Trading/degenview. Branch: feat/pine-strategy-lab-backtest
  (made from 2d70ea78 on feat/pine-studio-claude-code). Nothing is pushed.
- Committed on feat/pine-studio-claude-code:
  - ff00bb3d: Claude Code (subscription) in Pine Studio.
  - 0256ca76: long scripts.
  - 2d70ea78: saved chats, co-pilot parity, --resume, Auto model, usage line.
- NOT committed (phase 2, built and tested on 2026-11-25: 9225 tests pass, clippy clean):
  - Plan: docs/plans/pine-strategy-lab/phase2-backtest.md (packets P1a..P7, all done).
  - New files: src/pine/strategy/{metrics,properties}.rs, src/pine_studio/ai/backtest.rs,
    src/pine_studio/drawer/{performance,properties}.rs, src/pine_studio/properties.rs,
    changes/strategy-lab-backtest.md. About 35 edited files (git diff --stat).
  - What it does: the Report tab has Overview / Performance / Properties views; the AI has a
    `backtest` tool that uses the saved Properties as defaults.
  - Decisions: Sharpe/Sortino follow TradingView (UTC monthly returns, 2 %/year risk-free rate,
    not annualised). The date range blocks only new entries; the script runs on all bars.
- Not ours, do not stage: docs/plans/fundamentals/, docs/plans/openchart-ai-port/*,
  docs/plans/binance-perpetuals/, docs/research/, run-debug.bat, scratch.log, watchlist-import.txt.

## Order of work
1. Commit phase 2 on feat/pine-strategy-lab-backtest. Ask the owner first in one line, unless they
   already said "commit". Message: "Strategy Lab: backtest tool, Performance and Properties views".
   Run cargo test --lib and cargo clippy --all-targets first (the other session may have changed files).
2. Banner fix (one packet). Plan: docs/plans/copilot-limit-banner.md.
   - Owner report: the co-pilot banner says "Resets at 03:00". The weekly limit is close and it
     resets Sat 03:00. The fix shows which limit (5-hour/weekly), the percent and the day.
   - Same packet: in the Properties view, the From/To boxes show a cut hint
     ("From (YYYY-MM-..."). Make the hint "YYYY-MM-DD" (src/pine_studio/drawer/properties.rs).
   - It gets its own commit and a changes/ fragment ("fixed: ...").
3. Ask the owner for a live check in the app. Never launch the app yourself.
   - Pine Studio with a strategy: Report tab > Performance and Properties. Change capital; the run
     updates and the value is kept after a restart.
   - Ask the assistant to "backtest with commission 0.1%".
   - Chats menu, usage line, /compact, queue, effort chip (from 2d70ea78).
4. Phase 3: the optimizer (B4). See pine-strategy-lab.html section 5:
   - Optimizer tab: pick inputs and ranges (from minval/maxval/step), the metric, grid or random
     search, minimum trades, in-sample / out-of-sample split.
   - Runs on threads. Results table, heatmap for 2 inputs, "Apply these inputs", Monte Carlo on the pick.
   - AI tool `optimize` with the same options.
   - Route: prometheus writes docs/plans/pine-strategy-lab/phase3-optimizer.md in packets. It must
     write the file in appends under 8k characters: in phase 2 the planner ran out of context
     before saving. Then momus reviews the plan, and sonnet packets build it ONE AT A TIME (they
     share one target/). Hand-off notes go in a scratchpad file that each packet reads and appends to.
   - New branch from the phase 2 branch.
5. Phase 4 (later): run history (B5), longer history / date range loading (B6).
6. Release: the strategy runtime changed (overrides, date range) and saved data changed (chats).
   So the release is a MINOR release candidate first (AGENTS.md table). Never run tools/release.sh
   without the owner's pick. Never push a tag.

## Rules that bit before
- Build env (Git Bash): export PATH="/c/Users/user/.tools/w64devkit/bin:$HOME/.cargo/bin:$PATH";
  export RUSTFLAGS="-L native=C:/Users/user/.tools/mingw-shim".
- Never cargo fmt; only rustfmt --edition 2024 <edited files>. No new crates; no Cargo.toml/lock edits.
- Do not run the gallery filter "copilot" with --ignored: it starts the real CLI (co_pilot_live_*).
- Gallery pictures: DEGENVIEW_GALLERY_DIR=<dir> cargo test --lib gallery_of_the_strategy -- --ignored.
- Report to the owner in ELI5 + ASD-STE100 Simplified English, at most 2 options, with a pick.
- Async helpers report back via messages. Launch the next packet only after the last one reports.
