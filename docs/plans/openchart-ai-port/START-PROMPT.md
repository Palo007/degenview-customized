# Task: port the OpenChart AI co-pilot into degenview — start with Phase 0, then Phase 1

You work in C:\Backup\CoDiNG\Trading\degenview (Rust 2024, egui/eframe 0.36).
Read AGENTS.md first and follow it.

## Source of truth
The porting guide is docs/plans/openchart-ai-port/openchart-ai-port.md (1680 lines, 185 KB).
(openchart-ai-port.html is the same text for humans. Do not read the HTML.)
Never read the guide whole. Read only the section you need, by line range:
- §2 Decisions 33-67 · §3 Policy 68-76 · §4 Pane 77-374 · §5 Auth/CLI 375-798
- §6 Runtime 799-1096 · §7 Tools/drawings 1097-1465 · §8 Plan 1466-1625 · §9 Open items 1626-1668
To find a subsection, grep for its heading, e.g. grep -n "^### 5.15" <guide>.
The deeper notes are in docs/plans/openchart-ai-port/notes/*.md. Grep them; do not read them whole.
The OpenChart source is at C:\Backup\CoDiNG\Trading\openchart. Read it only when the guide says "verify".

## Decisions (already made, do not re-open)
- Subscription = spawn the official `claude` CLI (stream-json over stdin/stdout). Never read, copy or send Claude OAuth tokens yourself.
- Keep src/service/llm/anthropic.rs (API key) as the second backend.
- Tools reach the CLI through degenview's existing rmcp server (--mcp-config + bearer token).
- Pane <-> agent: an in-process AgentEvent enum over mpsc + ctx.request_repaint() + a cancel flag. No HTTP between them.
- Agent threads never touch ChartWorkspace. They queue requests that the UI thread drains (tick_mcp pattern).
- No async outside src/mcp/. No "full access" default. Destructive tools use the existing confirmation system.
- Update docs/ai-assistant.md (line ~23, "no subscription logins") to describe the CLI-spawn design.

## Work order
1. Phase 0 (guide §8.4 + §9.1): a capture spike. Run the real `claude` CLI with stream-json
   and DEBUG_CLAUDE_AGENT_SDK=1 if useful. Save real samples of: the exact argv, the initialize
   request/response, an assistant stream with a tool call, a control_request, a result message,
   the rate_limit_event, the logged-out `claude auth status --json`, and an MCP call through
   --mcp-config to degenview's server. Put them in tests/fixtures/claude_cli/ (redact any
   account data). Write one short findings file that corrects every "verify" item in the guide.
2. Stop and show me the findings (≤15 lines) before Phase 1.
3. Phase 1 (§8.4): pane skeleton with a mock backend. Use the trait seam from §5.15 and the
   data model and event enum from §4.2-4.3. Dock it like the existing egui::Panel::right panels.

## How to work
- Small vertical slices. Each slice compiles, has tests, and passes:
  cargo build, cargo test (targeted crate/module first), cargo clippy -- -D warnings.
  Run these in a script and return only the summary and the failures.
- Use the guide's file placement map (§8.3) and layering rules (§8.2).
- Delegate bulk or multi-file mechanical work to a subagent (sonnet; haiku for exact-string edits)
  with exact paths and line numbers. Keep raw file text out of the main thread.
- Golden tests: the OpenChart *.test.ts files next to each algorithm (server/agent/chart-features/)
  give the expected cases for Phase 3. Port them as Rust tests then.
- Do not commit, push or change files outside degenview without asking me.
- After each phase: report what changed, test results, and what is next (≤15 lines).
