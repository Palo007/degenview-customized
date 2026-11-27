# Phase 1 plan: Claude Code (subscription) in the Pine Studio assistant

Branch: feat/pine-studio-claude-code (from main 2a5b984f). Owner picked option A1 in docs/plans/pine-strategy-lab/pine-strategy-lab.html.
Rule change from the owner (2026-11-25): Pine Studio may use the Claude Code CLI. The API-key path stays beside it.

## Goal
In Pine Studio's assistant panel, the model menu offers "Claude Code (your subscription)". With it chosen, Ask / Plan / Edit, Manual / Auto, proposals, the review sheet and Apply work as with an API key, and the model can call the same tools (read_script, compile, profile, edit_script, write_script, submit_plan) on the request's private draft. No API key is needed.

## Facts (verified)
- Pine agent loop: src/pine_studio/ai/agent.rs `run(provider: &dyn LlmProvider, request, setup: Option<&AgentSetup>, cancel, emit: FnMut(Progress)) -> Result<Ended, LlmError>`. Progress = Text, Said, ToolStarted{id,name,label}, ToolDone{id,summary,ok,content}. Ended{text,truncated,limit,tools_refused,plan}. HTTP loop emits Text deltas while streaming, then Said(text) when a round ends in tool calls.
- Tools: src/pine_studio/ai/tools.rs `ToolBox::new(mode, source, compile).with_bars(feed)`, `specs() -> Vec<ToolSpec>` (mode-filtered), `label(&ToolCall)`, `run(&ToolCall, &AtomicBool) -> Outcome{content,is_error,summary,plan}`, `draft() -> &Draft` (Arc<Mutex<String>>).
- Request start: src/pine_studio/ai/host.rs:278 `ai_send` builds HttpProvider from prefs.provider, ToolBox, ChatRequest{model, system: prompt::agent_system_prompt(mode), messages: prompt::build_messages(..), max_tokens, tools}, calls `self.ai.start_agent(Box<provider>, request, Some(setup), typed, source, mode, wake)`.
- Provider list for the menu: host.rs:78-116 `ai_setup` (ProviderKind::ALL, enabled if key), models menu src/pine_studio/ai/models.rs. ProviderKind (src/service/llm/mod.rs:34) = OpenAi, Anthropic, Compatible: HTTP providers only. Do NOT add Claude Code to ProviderKind (Settings and HttpProvider iterate it).
- Prefs: src/service/llm/prefs.rs AiPrefs (provider, models, auto_apply, claude_code_model, claude_code_path, copilot_*). Stored local setting ai.prefs, never syncs.
- CLI backend: src/service/llm/claude_code/mod.rs ClaudeCodeBackend::new(exe) with_effort/with_web_tools/with_helpers/with_workflows/with_run_log/with_replies; implements AgentBackend::run_turn(AgentTurn{model, system, messages, mcp: Option<McpLink>, resume}, cancel, emit: FnMut(AgentEvent)). AgentEvent in src/model/copilot/mod.rs:287 (TextDelta, ToolStart{call_id,name,input}, ToolResult{call_id,preview,error}, Session, Usage, ...). Exe found by claude_code::locate::locate(prefs.claude_code_path) (see src/workspace/copilot.rs:352).
- MCP link for a run: src/host/copilot/tools.rs `connect(shared, SessionOptions, cancel, wake) -> ChartTools{link: McpLink, _grant}` grants COPILOT_CLIENT_NAME with copilot_permissions(), waits for the server on loopback, link.allowed_tools = tools_allowed_by(perms).
- MCP sessions: src/mcp/session/mod.rs SessionOptions{owner, allowed}, SessionEntry, Sessions (MAX_SESSIONS 8), grant_session_for. Server: src/mcp/tools.rs DegenViewMcp::run_tool (permission check via required_permission, fail closed), list_tools (filters router by permission), call_tool (audit guard).

## Design
### A. Run-scoped tools on the MCP server (src/mcp)
1. New file src/mcp/session/run_tools.rs:
   `pub trait RunTools: Send + Sync { fn specs(&self) -> Vec<ToolSpec>; fn call(&self, name: &str, input: Value, cancel: &AtomicBool) -> RunToolAnswer; }`, `pub struct RunToolAnswer { pub content: String, pub is_error: bool }`. ToolSpec = crate::service::llm::ToolSpec (check layout_tests allows mcp -> service; if not, define a local spec struct).
2. SessionOptions gets `run_tools: Option<Arc<dyn RunTools>>` (manual Debug that prints names only). SessionEntry keeps it. Add `McpShared::run_tools(client_id) -> Option<Arc<dyn RunTools>>`.
3. Grant refuses run-tool names that clash with a routed tool name (DegenViewMcp::routed_tool_names) — error string.
4. list_tools: routed tools filtered as now, plus the session's run tools converted to rmcp Tool (name, description, input_schema object), through with_standard_formats.
5. run_tool: first, if the client's session has run tools and one is named request.name, run it with tokio::task::spawn_blocking, passing an Arc<AtomicBool> that is set when hung_up or cancelled fires (select as for routed tools); answer CallToolResult text content with is_error. Otherwise the existing permission path, unchanged. Audit unchanged (call_tool wraps it).
6. New constant PINE_ASSISTANT_CLIENT_NAME = "Pine Studio assistant"; its grants use an EMPTY PermissionSet: the run sees only its own draft tools, nothing of the user's charts, alerts or trading.
7. Tests (src/mcp/session/tests.rs or src/mcp/tests): run tools listed only for their token; a call runs and returns content and is_error; another session and a user client do not see or reach them; dropping the grant removes them; clash refused; a cancelled call sets the flag.

### B. Connecting a run (src/host)
8. Generalize src/host/copilot/tools.rs connect: `connect_as(shared, name, permissions, options, cancel, wake)`; McpLink.allowed_tools = tools_allowed_by(perms) + run tool names; Pine gets an empty read_tools. Note: translate.rs:73 already strips the mcp__…__ prefix. Keep the co-pilot's call site behaviour identical. Check how claude_code `offered_tools` / `command_all` turn allowed_tools into CLI names (mcp__<server>__<name>) and that built-in CLI tools (Bash, Read, Edit, Write, ...) stay off; with replies none, helpers false, web false, workflows false.
   Respect layout_tests: if pine_studio may not import host, put the Pine runner's connect call where the layering allows (pine_studio already imports host? check) — do not add to the debt lists.

### C. Pine Studio (src/pine_studio/ai)
9. AiPrefs: add `pine_backend: PineBackend` (enum Api | ClaudeCode, serde default Api so an old ai.prefs loads unchanged) and `pine_claude_code_model: String` (default claude_code DEFAULT_MODEL). Prefs test for old JSON.
10. Model menu (models.rs + ai_setup): a first section "Claude Code · your subscription" with the CLI's model aliases (the same list the co-pilot composer offers; reuse, do not copy), then the API providers as today. Choosing one sets pine_backend and saves. Header chip shows "Claude Code · Sonnet". The setup card for a missing key must not show when ClaudeCode is chosen.
11. New file src/pine_studio/ai/cli.rs: `run_cli(backend: &dyn AgentBackend, turn: AgentTurn, tools: &PineRunTools, cancel, emit: FnMut(Progress)) -> Result<Ended, LlmError>`. Maps events: TextDelta -> Progress::Text (and accumulate); ToolStart -> if accumulated text non-empty emit Progress::Said(it) and clear; then ToolStarted{id: call_id, name: stripped of the mcp__…__ prefix, label: ToolBox::label}; ToolResult -> ToolDone{id, summary (the Outcome.summary the matching run-tool call recorded, else first line of preview), ok: error.is_none(), content: preview}. Ended.text = plan.markdown() when PineRunTools captured a plan (as agent.rs:168-174 does; ApprovePlan needs the plan in the conversation), otherwise the text after the last tool; plan = the plan captured by PineRunTools; test that Turn::Assistant holds the plan Markdown; limit None; tools_refused false; truncated false.
12. PineRunTools (cli.rs): impl RunTools over a ToolBox clone: specs = toolbox.specs(); call builds ToolCall{id: generated, name, input, malformed: None}, runs toolbox.run, records summary (FIFO by tool name for ToolDone) and captures Outcome.plan in Arc<Mutex<Option<Plan>>>. After submit_plan succeeds the answer tells the model the plan is with the user and to end its turn with no more text.
13. Assistant::start_agent: generalize the runner to `enum Runner { Http{provider, request, setup}, ClaudeCode{exe, model, system, messages, tools, mcp_shared, run_log} }`; the thread for ClaudeCode: connect (step 8) with SessionOptions{run_tools: Some(Arc<PineRunTools>)}, build ClaudeCodeBackend::new(exe) (no replies/helpers/web/workflows; run log as copilot_run_logs), AgentTurn{model, system: prompt::agent_system_prompt(mode) + one paragraph naming the tools as the degenview server's tools, messages: prompt::build_messages(..), mcp: Some(link), resume: None}, run_cli. The draft/proposal path after the run is the existing one (toolbox.draft()). Stop = cancel flag, as today.
14. ai_send branch on prefs.pine_backend. Locate the exe with claude_code::locate::locate(prefs.claude_code_path); not found -> the existing error card (LlmError NotInstalled/SignedOut reports) with Open AI settings. How the Pine Studio window reaches Arc<McpShared>: find how the co-pilot gets it (workspace/copilot.rs) and pass it the same way; never a global.
15. The line under the composer: "Sent to Claude Code (your subscription) · …".
16. Tests: run_cli with a stand-in AgentBackend that emits events and calls PineRunTools directly as the MCP server would (edit -> proposal; Plan -> plan card; error -> notice; Stop -> cancelled); prefs back-compat; menu entries; a whole-window test choosing Claude Code and getting a proposal with a stand-in backend if the window tests allow injecting one.

### D. Docs and changelog
17. docs/ai-assistant.md: status row, a "Claude Code in Pine Studio" section (what leaves the computer: the script and messages, through the CLI to Anthropic; tools only over the app's MCP server with an empty permission set). docs/copilot.md line "Pine Studio keeps its own key path" updated. docs/agent-guides/mcp.md: run-scoped tools.
18. changes/pine-studio-claude-code.md: `new: The Pine Studio assistant can use your Claude subscription through Claude Code, with no API key.`

## Review notes (momus, 2026-11-25)
- Arc<McpShared> reaches the co-pilot via app/window.rs:350 `chart_tools: self.mcp.shared()` -> app/tabs.rs:100 `workspace.set_chart_tools`. Add `PineStudio::set_chart_tools` and call it where Pine Studio tabs are built (app/pine.rs:39, app/mod.rs:366) and in the tabs.rs:100 loop.
- MAX_SESSIONS error text (session/mod.rs:110) says "chart co-pilot runs": make it neutral ("Too many AI runs are open at once.").

## Out of scope
Backtest/optimizer tools (phase 2+). AskUserQuestion in Pine Studio. --resume continuation (each Pine request replays the last turns as today).

## Done when
cargo test --lib passes (except known snapshot-studio failures on main), cargo clippy --all-targets clean on touched code, rustfmt --edition 2024 on touched files, docs and fragment added. Live check by the owner.
