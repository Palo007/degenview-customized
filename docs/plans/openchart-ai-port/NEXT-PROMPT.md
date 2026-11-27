# Next session: co-pilot follow-ups (backlog items 8, 10, 11, 1, 2 and 4)

Paste this file's path into a new Claude Code session in `C:\Backup\CoDiNG\Trading\degenview`:
"Read docs/plans/openchart-ai-port/NEXT-PROMPT.md and do it."

## Context

- Branch `feat/copilot-port`, commit `f68cdab1` "Add the chart co-pilot on the Claude Code subscription". Not pushed. Work on this branch.
- The co-pilot port (OpenChart AI co-pilot into degenview, Rust 2024, egui 0.36) is done through guide Phase 6. Read `docs/copilot.md` and `docs/ai-assistant.md` first; they describe what exists.
- Guide: `docs/plans/openchart-ai-port/openchart-ai-port.md`. It is large: grep, then read by line ranges only. Never read it whole. Never read the `.html` copy.
- Required reading per `AGENTS.md`: `docs/agent-guides/core.md`, plus the AI assistant, Chart co-pilot, MCP, Storage and sync, and UI style guides when you touch those areas.

## Rules (from the owner, all still apply)

- Subscription only. The co-pilot runs the official `claude` CLI. No Anthropic API key billing. Pine Studio keeps its own API-key path.
- Never read, copy, print or send Claude OAuth tokens or credential files.
- The co-pilot reaches tools only through degenview's MCP server. Async code only inside `src/mcp/`. Agent threads never touch `ChartWorkspace`.
- Destructive tools always ask for confirmation.
- Each slice passes build, tests and clippy. Do not commit, push or change files outside degenview without asking the owner.
- Delegate bulk work to subagents (`general-purpose` + `model: "sonnet"`, brief with exact paths; reports of at most 15 lines). Tell each helper to log one start and one finish line to `C:\Users\user\.claude-account2\state\quota-run\progress.md` as `HH:MM <slice>: <text>`.
- Report to the owner in ELI5 plus ASD-STE100 Simplified Technical English: short sentences, exact paths, at most 2 options with a recommendation.

## Build

```bash
export PATH="/c/Users/user/.tools/w64devkit/bin:$HOME/.cargo/bin:$PATH"
export RUSTFLAGS="-L native=C:/Users/user/.tools/mingw-shim"
cargo test --lib            # ~8661 pass
cargo clippy --all-targets
```

- Never run `cargo fmt`. Use `rustfmt --edition 2024 <file>` on files you touched.
- Prefer `cargo check` and `cargo test`. `cargo build` fails while the app runs, because `target\debug\degenview.exe` is locked.
- Pictures: tests use `src/ui/render_tests.rs` `Screen::image` with `DEGENVIEW_GALLERY_DIR=<new dir>` (mkdir it first). Gallery tests are `#[ignore]`, so run them with `--ignored`. Look at each picture before you finish.
- Live CLI tests are `#[ignore]` and named `co_pilot_live_*` or `claude_code_live_*`. They use the owner's subscription. Run them only with the haiku model, and only when needed.

### Known failures to ignore

- Tests: `host::broker::tests::the_screens_never_hold_a_brokers_runtime`, `service::net::proxy::tests::no_agent_is_built_without_the_proxy_setting`, and 2 `workspace::chart::snapshot::studio` timing tests.
- Clippy, in these files:
  - `src/model/drawings/folders.rs`
  - `src/service/net/ws.rs`
  - `src/service/update/archive.rs`
  - `src/service/update/install/portable_binary.rs`
  - `src/ui/chart/card/crosshair.rs`
  - `src/ui/chart/object_tree/mod.rs` (the collapsible-if warning)
  - `src/ui/keyboard/mod.rs`
  - `src/workspace/chart/mod.rs`
  - `src/host/pine/chart/worker.rs`

## Tasks (in this order, one slice each, report after each)

The full backlog (11 items) is the table "Backlog after Phase 6" in the guide (grep for it). This session does items 8, 10, 11, 1, 2 and 4, in that order. Report after each. Items 8, 10 and 11 come first: they are the owner's priority. Item 9 (drawings on indicator panes) is postponed: do not start it. When an item is done, mark it done in that table.

### A. (= backlog 8) Strategy work in the co-pilot

- Today the co-pilot cannot touch Pine. `COPILOT_PERMISSIONS` in `src/mcp/session/mod.rs` has no Pine rights. The test `src/mcp/session/tests.rs` (~line 170) asserts that `degenview_save_pine_script` is not allowed; change it on purpose.
- Tools already exist in `src/mcp/pine/tools.rs`: `list_pine_scripts`, `get_pine_script`, `update_pine_script` (draft only), `compile_pine_script`, `save_pine_script`, `add_pine_script_to_chart`, `get_pine_inputs`, `list_chart_pine_instances`, `get_pine_instance`, `update_pine_instance` (inputs), `get_pine_report` (backtest metrics, trades, equity) and `remove_pine_instance`.
- Goal: the co-pilot runs the loop write, compile, fix, apply, read the report, improve, all in the pane.
  - Reading and draft edits need no question.
  - Saving a script, adding it to a chart, changing inputs and removing an instance ask the user first, through the existing approval card.
  - Removing never gets "Allow for this chat" or "Always allow".
  - No trading, alerts or webhooks.
- Helpers (`HELPER_PERMISSIONS`) get Pine read only.
- Prompt (`src/host/copilot/prompt.rs`):
  - Compile before applying.
  - Read `get_pine_report` before you claim any result, and quote only its numbers.
  - Show the settings it ran with.
  - Warn about overfitting, too few trades and lookahead or repainting (`request.security` without `lookahead_off`, `barstate`).
  - A backtest is not a forecast.
- Pane: friendly labels and chips for the Pine tools. A compile-error card (line, message). A compact report card (net profit, profit factor, max drawdown, trades, win rate), built from the tool result.
- Read `docs/agent-guides/pine.md` and `docs/agent-guides/mcp.md` first.
- Tests: the permission set, each approval path, the prompt text, and the cards.
- Do one live haiku test: write a tiny SMA-cross strategy, compile it, apply it after approval, and read the report.

### B. (= backlog 10) Slash commands: OpenChart's set plus /elliott

**Today:** degenview has `/compact` and `/new`. The pop-up and catalog are in `src/model/copilot/composer.rs` and `src/ui/copilot/composer.rs`, and `/compact` is wired in `src/host/copilot/compact.rs`.

**OpenChart's commands.** The source is `C:\Backup\CoDiNG\Trading\openchart\docs\architecture\commands.md` (118 lines). The definitions are in `server/agent/command/commands/*.ts`, and the workflows in `server/agent/workflow/templates/*.workflow.ts`. Read those files for the exact prompts and limits; do not read the HTML docs.

| Command | Arguments | What it does in OpenChart |
| --- | --- | --- |
| `/compact` | none (arguments are refused) | manual compaction (exists) |
| `/dispatch <task>` | free text | cheap agents gather facts in parallel; the selected model writes the answer (at most 4 subtasks) |
| `/best-of-n <n> <question>` | n > 0, question | n fresh researchers answer independently; one summariser merges |
| `/multi-turn-debate <rounds> <topic>` | rounds > 0, topic | two agents argue for and against in turns; a fresh summariser judges the whole debate |
| `/multi-angle-research <request>` | a market plus focus, horizon, limits | macro, sector and company researchers in parallel, then a summariser with dated sources and stated uncertainty |
| `/thesis-killer <thesis>` | free text | splits the thesis into 1 to 5 critical assumptions, attacks each one, and lists observable invalidation conditions |
| `/hypothesis-race <question>` | free text | competing explanations, each checked; may run one deciding follow-up question |
| `/find-laggers <request>` | a move or catalyst, market, horizon | verifies the catalyst, finds beneficiaries, checks their exposure and price response, and reviews counter-evidence; "unresolved" is a valid result |

**How to port them.** Degenview has no workflow engine, so do not build one. Each command is a catalog entry, `{name, description, argument_hint, template, kind}`, with the same argument rules as OpenChart:
- `$1`, `$2` and `$ARGUMENTS`. Quotes group words into one argument.
- Missing or invalid arguments keep the draft and show the hint.
- The command must be at the very start of the draft.

It expands to a visible user line, for example "/thesis-killer …", plus a hidden task part, using the same mechanism as Explain range (`Message.hidden`). The hidden part tells the main model how to orchestrate. It names the Agent tool with custom agents passed by `--agents`, such as `researcher`, `summariser`, `advocate` and `critic`, on Haiku or Sonnet as the command needs. It also sets the limits OpenChart enforces in code: maximum subtasks, maximum rounds, and structured sections in the final answer. Web tools must be on for research commands; when they are off, the command says so and stops.

Register the agents in `src/service/llm/claude_code/helpers.rs` the way `chart-reader` and `news-scout` are registered. Helpers only read: never MCP write tools. Show each command's helpers as task cards (they exist). Tests cover:
- the argument parser, including OpenChart's edge cases
- the catalog
- the hidden part
- the argv for the agents

Run one live haiku test, `/best-of-n 2 …`.

**New: `/elliott [focus]`, an expert Elliott wave analysis.** Optional focus examples are "weekly", "since the 2022 low" or "4h only".

1. **Data from 3 timeframes.**
   - Use the higher timeframe (HTF), a middle one (MTF) and the chart's own timeframe, picked from the chart's timeframe. Examples: 1h → 1D, 4h, 1h. 1D → 1W, 1D, 4h.
   - `degenview_chart_features` needs a `timeframe` argument for this. The host fetches candles of that resolution for the chart's market, read-only, without changing the chart. Add it and its tests. This is part of backlog item 5.
   - The chart-reader helper may fetch the HTF and MTF data, to save tokens.
2. **Counts proposed by the model, checked by code.**
   - For each timeframe the model proposes the wave points from the pivot table.
   - `degenview_elliott_check` validates every count. Only valid counts survive, and each comes with its guideline score.
   - The counts must agree across degrees: a wave on the HTF contains the MTF waves.
3. **Projections computed by code.**
   - A new pure function in `src/model/analysis/` (an `elliott_projections` MCP tool, or a mode of `elliott_check`) turns a valid count into target zones. Examples: wave 3 at 1.618 × wave 1; wave 5 equal to wave 1, or 0.618 × (wave 1 to wave 3); C equal to A, or 1.618 × A; a triangle's thrust. It also gives time windows from Fibonacci time ratios.
   - It gives the hard invalidation price from the rules: below the start of wave 1 for wave 2, inside wave 1's range for wave 4, and so on. It also gives a time invalidation: "if price has not done X by date Y, this scenario is unlikely".
   - The model never computes these numbers itself.
4. **2 to 4 scenarios.**
   - A primary scenario and 1 to 3 alternates, ranked.
   - Each one has a reason from the rules, the guidelines, the fib fit, the structure and the divergences, with the tool numbers quoted.
   - A probability is given as a stated judgement with its reasons, never as false precision.
   - Each one has: the path, the targets, the invalidation price and time, and "what confirms it next".
5. **A clean chart. This is a hard requirement.**
   - Make one folder per run, named "Elliott · <SYMBOL> <TF> · <date>". Everything is AI-tagged, so one click hides or deletes it.
   - Budget: at most about 14 drawings in total.
   - The primary count is drawn solid with the Elliott tools and the right degree.
   - Alternates are dashed and fainter, and show only their projected path (a `path` or `polyline` into the future) and their end labels.
   - Each scenario has one short invalidation ray at its price, with a label like "B invalid < 58,200 or after 12 Dec".
   - One colour per scenario, the same colour in the text, and a legend in the answer.
   - Before drawing, run a label overlap check, and nudge or drop labels that collide. Build this as a small pure function over planned label boxes; the outstanding "overlap check" item is folded in here.
   - Ask once for approval of the whole set; the ghost preview shows it.
6. **An answer that teaches.**
   - Order: Big picture (HTF) → Middle (MTF) → Now → Scenarios table → "Why these rules" → a short glossary (impulse, correction, degree, alternation, diagonal, truncation, extension).
   - Plain words, and each term explained once.
   - Every rule the answer uses is named and shown on this chart: "Rule: wave 2 never goes below the start of wave 1. Here wave 2 stopped at 61,400, above 58,200."
   - The answer ends with the caveat that Elliott counts are interpretations, the analysis is not a forecast, and you should check the invalidation levels.
7. **Grounding.**
   - The hidden prompt carries a compact rule sheet: the three rules, the guidelines, the patterns (zigzag 5-3-5, flat 3-3-5, triangle 3-3-3-3-3, leading and ending diagonals, double and triple threes), the degree names, and typical fib relationships.
   - Base it on Frost and Prechter, *Elliott Wave Principle*, and on what `docs/pattern-tools.md` and `src/model/analysis/elliott.rs` already encode. Keep it consistent with the code's rules.
   - If no count passes on a timeframe, say so plainly. Do not force a count.
8. **Improvements to propose to the owner (do not build without a yes).**
   - Save the scenarios with the run. Each scenario gets a status badge in the pane: alive, confirmed or invalidated. The status updates when price crosses an invalidation level.
   - A `/elliott-review` command checks old runs against what happened.
9. **Tests:**
   - projections (each rule and target)
   - the overlap check
   - the folder and budget
   - the scenario ordering
   - the prompt text
   - one live haiku run on a fixture chart

   Make a gallery picture of a finished analysis on a chart, and look at it: it must be readable and uncluttered.

### C. (= backlog 11) Object tree like TradingView: multi-select, drag and drop, folders, rename by press and hold

**Today:** this is described in `docs/chart-context-menu.md` lines ~105-125.
- Click selects one drawing, and double-click opens its settings.
- Folders exist, one level deep (`model::drawings::folders`).
- Rename goes through the row menu.
- There is no drag and drop and no multi-select in the tree.
- Code: `src/ui/chart/object_tree/mod.rs`, `src/model/chart/object_tree.rs`, `src/model/drawings/folders.rs`.
- The workspace selection is `(chart_id, Vec<u64>)`; check whether the chart already supports several selected drawings.

**Goal: the TradingView behaviour.** Keep the existing menus.
- **Multi-select:**
  - Ctrl-click (Cmd on macOS) toggles a row.
  - Shift-click selects the range from the anchor row.
  - Ctrl+A in the focused tree selects all.
  - Escape clears.
  - The selection highlights on the chart too.
  - The row buttons and Delete act on all selected rows, as one undo step. Locked drawings are spared, as today.
- **Drag and drop:**
  - Drag one or more selected rows. A drop line shows between rows; a highlight shows over a folder.
  - Drop between rows to reorder (the stacking order, as Reorder does today).
  - Drop onto a folder to file the rows in it. Drop onto the Drawings heading or outside any folder to take them out.
  - Drag a folder to move it with its members.
  - The view auto-scrolls near the edges. Escape cancels the drag.
  - Each drop is one `apply_drawing_commands` step, so it is one undo.
- **New folder from a selection:** "Group into folder" in the row menu and Ctrl+G. It creates a folder from the selected rows and opens its name for typing. TradingView calls this "Create a group of objects".
- **Rename by press and hold:**
  - Press and hold a row's name for about 0.8 s without moving: the name becomes a text field.
  - A second slow click on an already selected row's name does the same, the TradingView style.
  - Enter keeps the name, Escape cancels, and the same 60-character rule applies.
  - Works for drawings and folders, and for indicators and scripts if they have names.
  - The right-click menu stays exactly as it is.
- Check `docs/agent-guides/ui-style.md`: flat style, never blue.
- Add the shortcuts to the F1 sheet (`src/ui/keyboard/catalog.rs`) and `docs/keyboard-shortcuts.md`.
- **Tests:**
  - selection logic (ctrl, shift, anchor, clear)
  - drop target maths
  - reorder and file-in-folder commands, one undo each
  - press-and-hold timing
  - locked drawings

  Make gallery pictures of a drag in progress and of a press-and-hold rename, and look at them.
- **Docs:** `docs/chart-context-menu.md` (Object tree section).

### 1. (= backlog 1) Reopen the last chat and keep the queue across a restart

- Today a restart opens a draft (empty chat) in each tab, and queued messages (the "Queued" bubbles) are lost.
- Goal: each tab reopens its last chat. Queued messages that were not sent survive a restart and are offered again; they are never sent automatically after a restart.
- Where:
  - `src/model/copilot/session.rs`: saved sessions, caps, recovery of a turn that was cut off.
  - `src/host/copilot/history.rs`: the setting `copilot.history`, which never syncs. It is re-read before each write.
  - `src/workspace/copilot.rs`: the pane state, `submit`, `send`, the queue and `pump`.
  - The tab table in `PersistedWorkspace` already keeps the pane open state and width (see `docs/agent-guides/tabs-state.md`).
- Store the tab-to-chat link in local state, never synced. Check `src/sync/record/policy.rs` and its never-sync tests if you add a setting key.
- A chat that was deleted or capped away falls back to a draft.
- Tests:
  - a restart round trip
  - a missing chat
  - a queue that survives and is not auto-sent
  - an older save without the new fields

### 2. (= backlog 2) Chat continuation with `--resume`

- Today each turn spawns the CLI and replays the whole chat as text (`host::copilot::replay`). This costs more tokens on long chats.
- Read guide §5.14 "Session reuse (resume) and replay" (grep it, about 10 lines) and §6.2 "Replay shaping".
- Fixtures: `tests/fixtures/claude_cli/resume_missing_session.*`, which hold the exact error for a missing session. The CLI session id is in the `init` and `result` lines.
- Backend: `src/service/llm/claude_code/` (`process.rs`, `protocol.rs`, `translate.rs`, the argv builder, and `history.rs`).
- Goal:
  - Save the CLI session id per chat, next to the messages.
  - On the next turn, pass `--resume <id>` and send only the new user message, with its hidden view block or range part.
  - Fall back to the full replay when:
    - the session is missing or the CLI reports an error
    - the model changed
    - a compaction marker is newer than the session
    - the chat was edited
  - Keep `/compact` and auto-compaction working, and keep the usage numbers right.
- Check the CLI's flag in `claude --help`, which is captured in the phase 0 findings (`docs/plans/openchart-ai-port/phase0-findings.md`).
- Tests:
  - the argv with and without resume
  - each fallback reason
  - a missing session, using the fixture
- Add one live haiku test: two turns, where the second one uses resume.

### 3. (= backlog 4) Small drawing gaps

- A polyline cannot be closed over MCP. Add `closed: bool` to the add and update arguments for `polyline` (and `path` if the model has it).
- A volume profile's colour, width and dash cannot be set. Map the profile's own style fields in `apply_patch`; read what the model offers first.
- Where:
  - `src/mcp/chart/drawings.rs`
  - `src/mcp/chart/data.rs` (`plan_add`, `plan_edit`, `apply_patch`, `drawing_info`)
  - `src/mcp/chart/tools.rs`
  - `src/mcp/types.rs`
  - tests in `src/mcp/tests/drawing_tools.rs`
  - docs: `docs/agent-guides/mcp.md` and `docs/forecast-tools.md`
- Tests: a round trip (add, list, update) and one undo step.

### 5. (new, owner 2026-11-24) Maximize a pane by double-click, like TradingView

- Double-click on empty space in any pane (the price pane or an indicator pane) maximizes that pane. All other panes hide.
- Another double-click on the maximized pane returns the previous layout (same pane heights).
- "Empty space" means: not on a drawing, a label, the price or time axis, a legend, or a button. A double-click on a drawing still opens its settings, as today. Check what a double-click on empty chart space does today, and keep anything that must stay.
- The hidden panes keep running; only their display hides. The state is per chart, and it is not saved across a restart (TradingView resets it too), unless the code already persists pane layout in a simple way.
- Escape does not need to restore. Removing the maximized pane restores the others.
- Tests: the toggle, the restore of heights, a click on a drawing does not toggle, a removed pane. Make a gallery picture of a maximized indicator pane and of a maximized price pane, and look at them.
- Docs: `docs/chart-navigation.md` or `docs/chart-canvas.md` (where panes are described), and the F1 sheet if gestures are listed there.

## Done means

- Build, tests and clippy are clean, apart from the known failures above.
- Docs are updated in short plain sentences.
- The owner gets a report: what changed, the test counts, and what to try in the app (close the app, run `run-debug.bat`).
- No commit until the owner says so.
- Release note: news notes made a release candidate necessary. Suggest `-rc.1` when asked.
