# AI assistant

Lets a user prompt an LLM from the Pine Studio to change the open Pine script, using **their
own API key** or **their Claude subscription** (through the Claude Code CLI). This page records what exists, why it is shaped this way, and what is not verified.

## Status

| Part | State |
| --- | --- |
| `service/llm`: providers, streaming, errors | Done (phase 1) |
| `service/keychain_ai_keys`: per-provider key store | Done (phase 1) |
| Settings ▸ AI Assistant: provider, model, key, Test Connection | Done (phase 1) |
| Assistant panel under the editor, proposal diff, accept as one undo step | Done (phase 2) |
| Tool use in `service/llm` (wire formats, `stream_turn`); nothing calls a tool yet | Done (agent PR 1) |
| Agent loop, private draft, `read_script`/`compile`/`edit_script`/`write_script`, tool steps in the panel | Done (agent PR 2) |
| `profile` tool (profile the draft on frozen bars) | Done (agent PR 3) |
| `backtest` tool (backtest the draft on frozen bars, with Properties) | Done (Strategy Lab phase 2). Live check by the owner |
| `run_history` tool (read the open script's stored runs and compare two) and recording of `backtest` and `optimize` runs | Done (Strategy Lab phase 4). Live check by the owner |
| Plan mode (`submit_plan`, plan card with Approve / Revise / Discard) | Done (agent PR 4) |
| Manual and Auto: apply a clean change without a review click | Done (agent PR 5) |
| Compile-and-repair loop, runtime-error context, selection edits | Superseded by the agent loop |
| Pine Studio assistant on a Claude subscription through the Claude Code CLI: the model menu's "Claude Code" section, the same tools on the request's draft over the app's MCP server | Done (Pine Studio on Claude Code, phase 1). Live check by the owner |
| Saved chats, usage row, queue, compaction, model and effort per chat, questions, run logs in the Pine panel (phase 5) | Done; live check of questions by the owner. Not yet used in a real window |
| Chart co-pilot on a Claude subscription through the Claude Code CLI | In progress: chat through the CLI works, with the chart tools over the app's own MCP server (per-run in-memory credential, deletes ask in the app); protocol captured (`tests/fixtures/claude_cli/`) |

## Why a user-supplied key, and the Claude Code CLI

- OpenAI and Anthropic API access is key-based. Neither offers "sign in and bill my account" OAuth
  to a third-party desktop app. DegenView never reads, stores or sends a subscription login token
  (ChatGPT Plus, Claude Pro) itself, and never builds its own OAuth flow for one.
- A Claude subscription is reached only through the official Claude Code CLI, by the owner's
  decision. The chart co-pilot spawns `claude` and talks to it in stream-json over stdin and stdout;
  the CLI signs in, holds the credentials and calls Anthropic. DegenView's tools reach the CLI through
  its own MCP server (`--mcp-config` with a bearer token minted per run), so permissions, audit and
  confirmations stay the same. The API key stays as the second backend. Design:
  `docs/plans/openchart-ai-port/openchart-ai-port.md`; captured protocol and findings:
  `tests/fixtures/claude_cli/` and `docs/plans/openchart-ai-port/phase0-findings.md`.
- OpenRouter offers an OAuth PKCE flow that returns a key. That could be a later "one-click" option;
  it needs a loopback listener, which only the MCP server has today.
- A hosted proxy would be the smoothest UX but means running a backend and billing. Out of scope.
- There is no DegenView server in the path: requests go from the user's Mac to the provider.

## The Claude Code card

Settings ▸ AI opens with **Chart co-pilot ▸ Claude Code**: whether the CLI is installed and signed in
(plan name only, never an email or organisation), where it was found and a path override
(`claude_code_path`, saved as typed), **Sign in** (runs `claude auth login` in the app, with the output,
an **Auth code** field and Cancel), the model pull-down (`claude_code_model`) and the 5-hour and weekly
usage meters, then **Conversations** (clear the co-pilot's saved chats, with a confirm step). The API-key provider sections below it are headed **Pine Studio assistant**: only Pine
Studio uses them. Details: [Chart co-pilot](copilot.md#the-claude-code-card-settings--ai). The co-pilot pane's own usage row and limit banner: [Usage and the limit banner](copilot.md#usage-and-the-limit-banner-4b). Long chats: [/compact, automatic compaction and the send queue](copilot.md#compaction-and-the-send-queue-4c). The composer's slash pop-up, model and effort buttons (per chat; the Settings model is only the default): [Composer](copilot.md#composer-slash-pop-up-model-and-effort).

## Claude Code in Pine Studio

The assistant's model menu starts with a **Claude Code · your subscription** section (Opus, Sonnet,
Haiku and the other models a check of the CLI listed, as in the co-pilot's composer). Choosing one
sets `AiPrefs.pine_backend` (`PineBackend::ClaudeCode`, default `Api`, so an old `ai.prefs` loads
unchanged) and `pine_claude_code_model` (default `auto`, see "Claude Code: saving usage"; an older saved
`sonnet` stays; the co-pilot's `claude_code_model` is a
separate setting); choosing an API provider sets `Api` again. The chip reads "Claude Code · Auto",
the line under the composer "Sent to Claude Code (your subscription)", and no API-key card shows. The CLI is
`claude_code_path`/`locate` as for the co-pilot; if it is missing or signed out, the error card offers
**Open AI settings** (`Notice::needs_setup`). `ProviderKind` does not gain a variant: the Settings
page and `HttpProvider` iterate it, and Claude Code is not an HTTP provider.

Ask, Plan and Edit, Manual and Auto, the proposal, the review sheet and Apply work as with a key,
because only the runner differs (`Assistant::start_cli` beside `start_agent`, both on `Assistant::begin`).
The CLI is the agent loop, with no helpers, web tools or workflows, and none of its own built-in
tools. It does have the user's replies: the model may ask with AskUserQuestion (see "Chats in the Pine
panel"). The model's tools are the same `read_script`, `outline_script`, `find_in_script`, `compile`, `profile`, `edit_script`,
`write_script` and `submit_plan` (by the request's mode), served by the app's own MCP server as
**run-scoped tools** (`mcp::session::RunTools`, implemented by `ai::cli::PineRunTools` over the request's
`ToolBox`): they work on the request's private draft, so the draft is read when the request ends or is
stopped exactly as before. `ai::cli::run_cli` turns the CLI's events into the `Progress` and `Ended`
the panel already reads; a submitted plan is the reply text (`Plan::markdown`), so Approve keeps it in the
conversation. A request continues the CLI conversation with `--resume` when it can, and replays the last
turns otherwise (next section).

### Claude Code: saving usage

- **Resume.** `Ended.cli_session` carries the CLI's session id (`AgentEvent::Session`). When a request
  ends well, `Assistant.cli_chat` (`ai::resume::CliChat`, memory only) remembers { id, model, turns
  covered, hash of the script as the model last saw it, script id }. The next request sets
  `AgentTurn.resume` only if script id, model and turn count all match (nothing removed, edited or
  switched); a failed or stopped request, Clear, a retry or edit of the last message, another script,
  restored history and switching to an API provider all forget it. The backend then sends only the last
  message and, if the CLI refuses the session, starts fresh in the same turn from the whole `messages`.
- **Unchanged script.** While resuming, if the script hashes to what the model last saw, the last
  message is `prompt::unchanged_turn` (a sentence pointing to `read_script`, `outline_script` and
  `find_in_script`, plus the request) instead of the script and diagnostics. A request in which the model
  changed its draft stores no hash, so the next one carries the whole script; so does any edit or applied
  change.
- **Auto, per mode.** `pine_claude_code_model = "auto"` (`PINE_AUTO_MODEL`, the default; the chip reads
  "Auto") means `cli::cli_model`: Ask Sonnet at low effort, Edit Sonnet at medium, Plan Opus at high. A
  model picked by name keeps it, with the same per-mode effort for Sonnet, Opus and any model the CLI's
  list says supports effort; Haiku gets none. Effort goes through `ClaudeCodeBackend::with_effort`. A mode
  change under Auto from Ask or Edit to Plan changes the model, so it starts a fresh session.
  **Per chat.** The header's `Effort: Auto` chip (Claude Code, and only for a model that takes an effort:
  `cli::effort_applies`; Haiku and the API path have none) opens a menu: Auto (low to ask, medium to edit, high
  to plan) or Low, Medium, High, Extra high, Max. A chosen effort replaces the mode's, under Auto too (Auto
  still picks Opus to plan). The model and the effort are saved with the chat (`Chat.model`, `Chat.effort`)
  and restored when it is opened; a new chat starts from the default (the model last picked in the menu,
  Auto before any pick, and no effort). Picking a model sets the open chat's and the default of the chats
  that follow. A draft's pick is written with its first message. A saved effort this version does not know
  opens as Auto. Both are locked while a request or a summary runs.
- **Usage row and limit banner.** `Ended.usage` (`TurnUsage`) is added to `Assistant.usage` (the open
  chat's `UsageTotals`, saved with the chat). Under the header, the co-pilot's own row
  (`kit::usage_strip`): `Context 45.2k / 1.0M · Sonnet 80.1k · ≈$0.12 (reference)`, amber with the
  new-chat hint above 200 000 context tokens, a click opens the per-model table. Claude Code only: an API
  key reports no usage, so there is no row. A usage-limit warning (`AgentEvent::RateLimit`, `Progress::Limit`)
  shows as the co-pilot's banner (amber warning, red rejection, reset time) until a request ends without one;
  it is not saved. The cost is the CLI's reference estimate, a subscription has no per-token bill.

What leaves the computer: the script, the compiler's diagnostics, the earlier turns of this
conversation and the request, through the CLI to Anthropic under the user's subscription. The model reaches the
app only over its MCP server on loopback, with a credential minted for this request
(`PINE_ASSISTANT_CLIENT_NAME`) that holds an **empty permission set**: it sees none of the user's charts,
scripts, alerts or trading, only its own draft tools. The credential is revoked when the request ends.

## Providers

`ProviderKind` is `OpenAi`, `Anthropic` and `Compatible` (any host that copies OpenAI's chat
completions API: OpenRouter, Ollama, LM Studio, Groq, ...).

- OpenAI: `POST {base}/chat/completions`, `Authorization: Bearer`, `max_completion_tokens` (its
  reasoning models reject `max_tokens`).
- Compatible: the same, with `max_tokens`, and the key is optional (a local server has none).
- Anthropic: `POST {base}/v1/messages`, `x-api-key`, `anthropic-version: 2023-06-01`, top-level
  `system`.
- Both stream server-sent events. `sse::read_events` frames them; `openai::OpenAiDecoder` and
  `anthropic::AnthropicDecoder` turn frames into text. A stream that ends without the provider's
  closing frame is an error, never a half reply that looks complete.
- Test Connection calls the models list (`GET /models`, `GET /v1/models`), which spends no tokens.

## Rules

- **Keys are Keychain-only** (`AiKeyStore`, service `es.nico.degenview.ai`, one account per
  provider). Never put one in `ai.prefs`, a saved layout, a log, or an error message.
  `HttpProvider` replaces the key with `[key]` in every error it returns.
- `DEGENVIEW_OPENAI_KEY`, `DEGENVIEW_ANTHROPIC_KEY` and `DEGENVIEW_LLM_KEY` stand in when nothing is
  saved (developer convenience, like the other providers' variables).
- **Off macOS** the key is in the Secret Service on Linux ([Flatpak](flatpak.md)) and in Windows
  Credential Manager on Windows ([Windows secret storage](flatpak.md#windows-secret-storage)). Where
  the write still fails (no Secret Service running), the store keeps the key for the session and the
  page says it is not saved for later.
- **`ai.prefs`** (provider, models, compatible server URL, and the Manual/Auto switch) is a local `setting`; it is in the
  never-sync test in `sync::record::policy` because it names the user's own account and server.
- **Base URLs** must be `https://`, or `http://` to `localhost`, `127.0.0.1` or `::1`
  (`validate_base_url`). A user name in the URL is rejected so `http://localhost@evil.example`
  cannot pass.
- **No redirects** are followed, so a redirect cannot carry the key to another host.
- Blocking `ureq` on a worker thread, no async runtime (core guide). `cancel` is an `AtomicBool`
  checked between SSE lines; a connection that stalls mid-line ends at the read timeout, so the UI
  should also detach from the worker when the user presses Stop.
- The first time the assistant is used, the user must be told the script and prompt are sent to the
  provider (the Settings page already says so).

## Tool use

`ChatRequest::tools` (`ToolSpec`: name, description, JSON Schema) lets a model call functions, and
`LlmProvider::stream_turn` returns a `TurnReply { text, calls, stop }` instead of text alone. A provider
that only chats keeps the default `stream_turn`, which wraps `stream_chat` and never calls a tool.
`HttpProvider` implements both over the same decoders. The agent loop (next section) is the caller.

- **Messages carry blocks.** `ChatMessage` keeps its `content` string and gains `tool_calls` (on an
  assistant message) and `tool_results` (on the user message that answers them). A message with neither
  is built exactly as before, and a request with no tools has no `tools` field.
- **Anthropic**: `tools[].input_schema`; a `tool_use` block arrives as `content_block_start` (its `input`
  is a placeholder, ignored) and `input_json_delta` fragments, joined per block index; results are
  `tool_result` blocks first in a user message, with `is_error` set when the call failed.
- **OpenAI and compatible hosts**: `tools[].function.parameters`; `delta.tool_calls` fragments joined by
  `index` (a host that sends each whole call at index 0 with a new id is split, and a missing id is
  made up as `call_N`); results are one `role: "tool"` message each, with a failure marked "Error: "
  in its text because the format has no flag. Arguments are a string of JSON there.
- **Arguments** are parsed when the turn ends. Empty means `{}` (a tool with no arguments streams
  nothing); text that is not a JSON object leaves `ToolCall::malformed` set so the caller answers the
  model with an error instead of failing the request.
- **A turn of calls only is a reply** (`run_turn`); one with neither text nor calls is an error. A
  turn that stopped at the token limit returns `Stop::MaxTokens` and **no calls**: their arguments are
  cut off and cannot be trusted.
- Anthropic extended thinking is off. With it on, the thinking blocks of a tool turn would have to be
  sent back unchanged, which nothing here does.
- Tests: hand-written frames for both formats (fragments, two calls, no arguments, bad arguments,
  placeholder input), the request bodies, and a real `HttpProvider` against a loopback server that
  streams a call.

## Helper agents and run logs of the co-pilot

A turn with chart tools or web tools may hand bulk work to two Haiku helpers, `chart-reader` (read-only chart tools) and `news-scout` (web search), defined with `--agents`; they never draw or change anything, and the pane shows each as a task card with its model. Switch: `AiPrefs.copilot_helpers` (default on). Every run also writes a local log (`<data dir>/copilot-logs/<day>/<chat>-<run>.ndjson`: argv, every line in and out, the exit; the run's credential redacted; 5 MB per file, newest 50 of 14 days), switch `AiPrefs.copilot_run_logs` (default on). Both are local settings and never sync. Details: [Chart co-pilot](copilot.md#helper-agents-the-model-chip-and-run-logs).

The co-pilot can ask you a question with buttons (Claude Code's AskUserQuestion), and an approval can be saved as an "Always allow" rule for a tool that is easy to undo. Details: [Chart co-pilot](copilot.md#questions-and-always-allow).

## What the co-pilot sees of the chart

The co-pilot's system prompt is the same on every turn. The chart in front of the user comes with each message instead: a short block at the end of the latest user message, labelled as context data, not instructions. It holds the ids, market, timeframe, chart type, the visible time range, the last price, the loaded bars, the indicator names, the selected drawing ids and the replay state. It holds no bars and no pictures. The model reads those with the tools, and every claim it makes about a divergence, a level or a wave must come from a tool result of that turn. The block is not saved in the chat and not shown in the bubble. Details: [Chart co-pilot](copilot.md#tool-rows--window-and-web-tools-w).

Each turn continues the chat's Claude Code session with `--resume` when it still matches the chat, and replays the chat as text otherwise (`docs/copilot.md`, "Chat continuation").

## Web tools of the co-pilot

The Claude Code backend can let a turn use the CLI's own `WebSearch` (allowed) and `WebFetch` (asked through the permission handler, which applies the URL guard in `service/llm/claude_code/web.rs`: http and https only, never this computer or a private network). The switch is `AiPrefs.copilot_web_tools` in Settings ▸ AI ▸ Chart co-pilot, on by default; the title and compact jobs never get web tools. Known limit: the guard reads the name and does not resolve it, so a DNS name that points at a private address is not caught. Rows, chips and the rest: [Chart co-pilot](copilot.md#tool-rows--window-and-web-tools-w).

## The agent loop

A request is no longer one reply. `ai_agent::run` asks the model, runs the tools it calls, gives it the
answers and asks again until it stops calling. It runs on the request's own thread, so `ai.rs` (state),
`ai_host` (builds the request) and `ai_panel` (draws it) are as before.

- **The assistant never touches the editor.** `ai_send` copies the open script into a `Draft`
  (`ai_tools`); every tool reads or changes that copy. When the request ends the draft is compared with
  the script the request started from and becomes the usual `Proposal`: summary card, review sheet, Apply
  as one undo step, refused if the editor no longer holds `proposal.base`. In Manual (the default),
  "nothing changes until Apply" and "Ask never edits" are unchanged; Auto (below) is the one way a change
  reaches the editor without that click, and only for a clean result.
- **Tools** (`ToolBox::new(mode, …)` offers and runs only the mode's own): `read_script(start?, end?)` (numbered
  lines of the draft, 400 at a time), `compile()` (the draft's diagnostics, as the compiler words them),
  and in Edit `edit_script(old, new)` and `write_script(text)`. A call to a tool the mode does not have is
  an error *result* (the model is told), never an edit, so Ask cannot write even if the model tries.
- **`edit_script` is an exact, unique match.** No match, or more than one (it lists the lines), is an
  error the model reads and corrects. A change answers with whether the draft still compiles
  ("Now: 1 error." and the first problems), so the model does not need a `compile` call to find out. The
  draft is held with `\n` endings whatever the file uses, because the model writes `\n`;
  `match_line_endings` puts the file's own back when the proposal is built.
- **Limits are in the loop, not the prompt**: 12 calls to the model (`MAX_ROUNDS`; each resends the whole
  conversation, so this bounds cost), a call repeated with the same arguments three times ends the
  request, a tool answer is cut at 8,000 characters, `cancel` is checked between rounds and calls.
- **Work is not thrown away.** When a request ends without finishing (the step limit, a repeated call, a
  provider failure part-way) or the user presses Stop, and the draft differs from the script, it is
  offered as a proposal with a `note` ("Incomplete. It used all 12 steps without finishing.", "Stopped
  before it finished.") shown in orange on the card. It still goes through review. A failure still puts the
  message back and shows the provider's error; Stop still restores the message (to the box when it is
  empty, else to the front of the send queue, held; see "Chats in the Pine panel").
- **A server that refuses tools** (HTTP 400/404/422 on the first request, as a local server that does not
  know them may answer) is asked once more without tools and with the whole-script prompt
  (`ai_prompt::system_prompt`), and the user is told. That path (a fenced script in the reply) is the
  one that existed before and is unchanged. A request that fails a second time is the error.
- **Two prompts.** `agent_system_prompt` (draft, tools, finish with one to three sentences and do not
  paste the script) and `system_prompt` (the fallback). Both share `push_reference`, the list of what
  this interpreter does not implement.
- **What the panel shows.** Between a message and its reply, one line per tool call: a spinner while it
  runs, then a check or a cross and what it came to ("Edited lines 12–14 · No problems"), which
  opens to what the model was told; the text the model said before calling is shown muted. The trail sits
  under the co-pilot's working header (`kit::working_header`): "Working… 5s" with the candle indicator while
  it runs, "Worked for 12s · Sonnet 5.5" after. The block is open while the request runs and after a failure
  or a Stop, closed when it went well; a click changes that. Through Claude Code the model's reasoning
  (`AgentEvent::ReasoningDelta`, `Progress::Reasoning`) is a muted note inside it, joined into one entry until
  the next tool; the model's name comes from `AgentEvent::Model` (`model_title`), and on the API path it is
  the configured model id as typed. The time is `Assistant::work` ({ started, ended, model, ok }); the host
  repaints once a second while a request runs so the seconds count. This trail is for the latest exchange only
  and is not saved. **History keeps the words**, so the prompt tells the model to say what it found in its
  final reply.
- Ask has the reading tools (it can look, not change), `profile` included. That makes an Ask turn able to
  take several rounds; "why is this slow?" is the reason.

### Long scripts

Both backends take a script up to `MAX_SOURCE_CHARS` (the MCP server's 1,000,000 characters; `ai_send`
refuses more). Up to `INLINE_SOURCE_CHARS` (40,000) the script is pasted into the last message as before.
Over it `prompt::user_turn` sends an **overview** instead (`ai/outline.rs`: the declaration line, lines and
characters, order and plot call counts with their lines, functions, methods, types and enums with line
ranges, inputs; built from the `SymbolTable` and the lexer, so it works on broken code; each list is cut
with "… N more"), the compiler diagnostics, and a sentence telling the model to use the tools below. Two
read tools exist in every mode (so for Claude Code too, through `toolbox.specs()`): `outline_script()`,
the same outline for the current draft, and `find_in_script(query, max?)`, the lines containing the text
(exact, case-sensitive, one line, 40 listed by default, 80 at most) with the total number of matching
lines. `write_script` is refused on a draft over the threshold: the model uses `edit_script`. A server
that refuses tools gets no whole-script fallback for such a script (`AgentSetup::fallback_system` is
`None`): the request fails with "This script is too long for a model without tools". Not done: a
"sent in parts" line under the composer.

### The `backtest` tool

`ai::backtest::BacktestTool` (`Kind::Read`, so Ask has it too), modelled on `profile`: it runs the **draft**
(after a compile check; errors are listed instead) on the same frozen copy of the preview chart's bars
(`ToolBox::with_bars` feeds both tools) through `host::pine::run_strategy`. Nothing on the chart, no
alerts, no orders are touched. **It cannot be stopped mid-run**: Stop is checked before and after the
run only.

- **Arguments** (all optional): `inputs` (variable name to value, over the preview's inputs),
  `initial_capital`, `order_size` + `order_size_type` (`fixed` | `cash` | `percent_of_equity`),
  `commission` + `commission_type` (`percent` | `cash_per_order` | `cash_per_contract`), `slippage` (ticks),
  `pyramiding`, `from` / `to` (`YYYY-MM-DD`, UTC, `to` exclusive). `properties_from` parses them.
- **Defaults are the user's saved Properties** (`ToolBox::with_properties`, `BacktestTool::with_saved`, wired in
  `host.rs`): the model sees what the user sees in the Report tab. A call's own arguments win
  (`saved.merged(args)`). The script's own `strategy()` values apply where neither sets a field.
- **What the model is told** (capped by `cap`): the key figures from `pine::strategy::metrics` (net profit,
  trades, win rate, profit factor, drawdown, Sharpe, Sortino, buy and hold), the Properties in force, and
  a short trade summary (first and last `TRADES_HEAD` / `TRADES_TAIL` trades). Never the whole list.
- **Refused as an answer**: no bars, a library, errors in the draft, a script that fails when it runs, a
  script that is not a strategy.
- **What leaves the Mac**: the figures above. The bars never do.
- Tests: `cargo test --lib pine_studio::ai` (the tool, the tool lists, the prompt text).

### The `optimize` tool

`ai::optimize::run` (`Kind::Read`), next to `backtest`: grid or random search over the draft's inputs on the frozen bars and saved Properties, through `host::pine::optimize::run`. Same options as the Optimizer tab (metric, minimum trades, in-sample percent, samples). It compiles first, returns the top 10 rows, counts, timing and the best inputs as JSON to pass to `backtest`, and changes nothing in the editor or the tab. Stop cancels it mid-run.

### The `run_history` tool

`ai::run_history::run` (`Kind::Read`), after `optimize`: `action: "list"` (newest runs, `limit` up to 30) or `action: "compare"` (two run ids) over the open script's stored runs (`pine_studio::run_history`), as text with the figures, inputs and what differs. It reads through the preview's `HistoryLink`; with no script it says there is no history. `backtest` and `optimize` add their runs to the same store (origins Assistant and AssistantOptimizer, source hash of the draft, so they show as edited until applied). The tool changes nothing. Runs live in `script_preview_history/<script>.json`; Delete in the History view has no undo and no confirm; worst case about 4.5 MB per script. See [Pine](agent-guides/pine.md#strategy-run-history).

### The `profile` tool

`ai_profile::ProfileTool`, offered in every mode. It runs the **draft** (not the editor's text) through
the engine's profiler (`pine::profile::ProfileSession`, [Pine profiler](pine-profiler.md)) on a frozen
copy of the preview chart's bars, taken when the request was sent (`preview.debug_feed`, so at most 500
candles, with the preview's inputs, symbol and timeframe). It is a session of its own on its own thread:
no alerts, orders, preview or chart are touched. It is **not** the UI's `Profiler`, so it never draws on
the editor's Profile column or tab and a profile the user made is not disturbed.

- **What the model is told**: totals, the ten hottest lines by their own time (share, own time, time with
  everything under it, executions, the line's source), the hottest block and function, time in no line,
  time waiting for `request.security()` data, and how to read it (shares are meaningful, absolute times
  are of that run, per statement not per expression, the clock's resolution, the profiler's cost). The
  words are `ProfileMarks`' (`duration`, `percent`, `count`), so the model and the user see the same
  figures.
- **A second profile in the same request is compared with the first**: total time and measured
  executions, with the change as a percentage. Executions are exact and do not vary; times do, and the
  text says not to read a small difference in time as a result. Only complete profiles are compared.
- **Refused as an answer, not a failure**: the draft has errors (they are listed), it is a library, the
  preview had no bars, the script fails when it runs (a failure has no profile, as in the Profile tab), or
  the request was stopped (the run is asked to stop; if it will not within three seconds the tool gives
  up).
- **What leaves the Mac**: the words above, including trimmed source lines (the script is sent anyway).
  The bars never do.
- **`security_data`** is the app's `KlineSecurityDataProvider`, as the Profile tab uses: a script that
  reads another symbol may fetch its candles over the network, and that time is reported as waiting.
- Tests: a real profile of a small loop (executions exact: 1,500 for a 50-iteration body on 30 bars),
  the comparison, a failing script, no bars, a library, a stopped request, and the whole window in Ask.
- Tests: the tools and the loop against the scripted provider (call, answer, final; several calls in a
  turn; a failed call; Ask refused; step cap; repeat guard; cancel; refused tools; no tools = one request),
  the draft becoming a proposal (CRLF kept, nothing changed, failure and Stop and step limit keep the work),
  and the whole window (an edit through tools, Apply, the trail drawing at a small size).
  Pictures: `pine_studio::ai::gallery` (scenes "tools", "tools-incomplete").

## The panel (phase 2)

- `ai_panel` (view), `ai_host` (`impl PineStudio`), `ai` (state), `ai_prompt` (pure text rules).
  The sparkles button on the editor's rail toggles it (`prefs.ai_open`, `ai_height`); it sits under the editor
  and the debugger's panel, in an outer split.
- **One chat open per script.** Opening another script, or New chat, leaves the open chat (saved) and stops
  any request that was running. Only the last six turns are resent, with earlier scripts replaced by a marker; the
  current script and its compiler diagnostics are always in the last message.
- **The model returns the whole script** in one fenced block, never a patch. `ai_prompt::split_reply`
  picks the block that looks like a script (a `//@version` or a declaration), or the only block.
  A block still open when the stream ends, or a `length` stop, is refused: a cut-off script is never
  offered. A script equal to the current one (ignoring line endings and trailing blank space) is
  "nothing to change".
- **Nothing changes until Apply (in Manual, the default).** A finished reply becomes a `Proposal` (base text, script, diff,
  and the error and warning counts from compiling it off-screen). `ai_accept` refuses if the editor
  no longer holds exactly `proposal.base`, so typing made while the model wrote is never overwritten.
  Apply goes through `editor::apply_script`, which shares `apply_undoable` with the change-marker
  revert: one undo step, caret on the first changed line. Never use `replace_source` for this; it
  leaves no undo entry. A proposal that does not compile can still be applied ("Apply anyway").
- A request runs on its own `std::thread` (not a `WorkQueue` lane, so a stalled connection never
  holds up the next request). Stop detaches at once and restores the typed message; the thread ends
  when its connection next yields. A failed request puts the message back in the box.
- The line endings of the user's file are kept (`match_line_endings`).
- Enter sends and Shift-Enter adds a line; Enter is left alone while an input method is composing.
- The panel says what it sends ("Sent to OpenAI: this script and your message") above the Send
  button, and a missing key shows a setup card with Open Settings.
- Pictures for a person to look at: `DEGENVIEW_GALLERY_DIR=… cargo test --lib
  pine_studio::ai::gallery -- --ignored` (both themes, wide and narrow).

## Manual and Auto

An Edit request ends in a `Proposal` either way. The **Manual | Auto** switch (composer, shown in Edit
only, disabled while a request runs) decides who applies it.

- **Manual** (the default): the user reviews and applies, as described above.
- **Auto**: when the request finishes, a *clean* proposal is applied to the editor straight away, through
  the same `apply_proposal` the Apply button uses (`ai_host`): one undo step, caret on the first changed
  line, a compile requested, **not saved** (the editor is dirty, as after Apply). The notice says what
  happened: "Applied automatically · 2 changes (+3 −1). Undo brings the old script back."
- **Clean** is one pure rule, `ai::auto_apply_check`: the request finished normally (the proposal has no
  note: not "Incomplete", not "Stopped"), the result has **no compile errors** (warnings do not hold it),
  and the editor still holds exactly the text the request started from. Anything else stays a proposal
  on the card exactly as in Manual, and its note gains "Not applied automatically: it has 2 compile
  errors." / "…it did not finish." / "…the script changed while the assistant worked." Text typed
  meanwhile is never overwritten (a manual Apply would be refused as well).
- **The setting is read when the request is sent** (`Run.auto`, `Assistant::auto_requested`): flipping the
  switch cannot change a request already running. It is the local `ai.prefs` setting (`autoApply`,
  absent reads as Manual) and **never syncs**: it is a safety choice about this user's scripts on this
  Mac.
- **Only Edit proposes**, so Ask and Plan are unaffected. **Approve and implement** on a plan is still a
  click; the Edit request it starts follows the switch, so with Auto on a plan ends applied.
- **What Auto trades**: the pause in which a person could notice a bad change. It is opt-in, never
  applies what does not compile, is one undo, and the editor's change markers (gutter) still show what
  differs from the saved file. A script comment that talks the model into a harmful edit would be applied
  without a look (prompt injection through script text); that is the cost of the switch.
- Tests cover the rule, the window (apply, one undo restores it, held for errors /
  incomplete / typed meanwhile, saved and reloaded, locked while running, Ask and Plan untouched, a plan
  that ends applied) and pictures (`ai_gallery`: `auto-on`, `auto-applied`, `auto-held`).

## Ask, Plan and Edit modes

- A new conversation starts in **Ask**, and so does opening another script. The Ask | Plan | Edit switch
  sits in the composer; it is locked while a request runs or a proposal or plan waits, so Ask can never
  sit beside an Apply button. New chat keeps the mode; opening a saved chat starts in Ask.
- **Ask and Plan never change the script, in code and not only in the prompt.** `Assistant::finish` makes
  no `Proposal` for either, even if the model returns a whole script; `ai_accept` and the review sheet
  refuse unless the mode is Edit; and neither mode is offered a writing tool (`ToolBox` offers and runs
  only the mode's own, so a call to `edit_script` in Ask or Plan is an error answer, never an edit).
- **Ask** answers questions and may look: `read_script`, `outline_script`, `find_in_script`, `compile`, `profile`. A script the model writes
  in Ask shows as a code block with a Copy button. `ai_prompt::agent_system_prompt(Ask)` tells it to
  answer, or give a short numbered plan, and to keep any snippet under about 15 lines. An Ask reply with
  two or more numbered steps (`looks_like_plan`) still gets an **Implement this plan** button.
- **Plan** is for "what should we do about this?" It has the same three reading tools and one more,
  `submit_plan(summary, steps[{title, detail, lines?}], expected_effect?)` (`ai_plan`). The model looks
  and measures, then calls it once; that **ends the request** (the loop returns at once, nothing more is
  asked of the model). A plan is validated (a summary, 1 to 12 steps each with a title; long text is cut,
  not refused); a plan that is not accepted is answered with why and the model may try again. A model
  that answers in prose instead (nothing to change, or it cannot be done here) is a plain reply.
- **The plan card** (`ai.plan`, like `proposal`, kept in memory only) sits under the plan, which is the
  reply (its Markdown is the assistant turn, so it is in history and the transcript). **Approve and
  implement** switches to Edit and sends `IMPLEMENT_MESSAGE` with the plan already in history, so the
  Edit request makes those changes on a draft and ends in the usual proposal; **Revise** returns to the
  box with "Revise the plan: " and stays in Plan; **Discard** drops it. The mode switch is locked while a
  plan waits.
- A plan is not saved across a restart: the conversation is (the plan's words, as a Plan reply), the card
  is not. After a restart ask for the changes in Edit mode ("implement the plan above").
- **Saved mode names**: `Plan` is stored as `"planning"`. `"plan"` was Ask's name before Plan mode
  existed and still loads as Ask.
- Each assistant `Turn` keeps the mode it was made in. History resent to the model drops an Edit reply's
  script (the current one is resent) but keeps an Ask or Plan reply whole.
- The user's message shows from the moment it is sent (`Assistant::pending_request`), not only
  when the reply ends, and the transcript scrolls to the end when a request starts or finishes.

## The review sheet

A proposal is a whole new script, but it is reviewed as separate changes. The panel's card is a
summary (counts, whether it compiles, up to three changes) with **Review changes**, **Apply all** and
**Discard**. Review changes opens a large sheet (`ai_review_view`, drawn by `sheets_ui`):

- A list of changes on the left (hidden under about 760 pt of sheet width) with an accept box each,
  and the whole file's diff on the right: old and new line numbers, syntax colour, the changed words
  marked, and unchanged stretches folded (three lines of context; a fold must hide at least four).
- Each change can be accepted or rejected. **Apply N of M** applies only the accepted ones
  (`diff::merge_selected`) as one undo step through `editor::apply_script`, refused if the editor no
  longer holds `proposal.base`. The footer says whether *the current selection* compiles, recompiled on
  every toggle. With nothing selected Apply does nothing.
- Keys: ↑ ↓ or K J move between changes, Space toggles the current one, ⌘↩ applies, Esc closes (the
  proposal stays). The editor and composer give up the keyboard when the sheet opens, because they
  draw before it and would otherwise get those keys.
- `ai_review` is pure (rows, folds, `Review` state); `diff::word_ranges` marks words with
  `capture_diff_slices` on tokens (no new `similar` feature), skipped for lines over 300 characters and
  for lines that changed almost entirely.
- Dimming a rejected change must scale the tint's alpha (`gamma_multiply`), not replace it: the diff
  backgrounds are already translucent, and `theme::with_alpha` replaces alpha. This went wrong once,
  and only the light theme showed it.

## The panel, history and the model menu

- **Layout**: the header has the sparkles icon, the chat's title with its menu (New chat, the script's chats,
  Rename, Delete chat, Copy run log path; the old trash button is gone), the model chip (provider and model;
  it opens the model menu), the effort chip and the close button; user
  messages are right-aligned bubbles; replies are full width with Copy and Ask again under the last
  one; the composer holds the box, the Ask | Edit switch and Send in one frame; the line under it
  names what a request sends (`Sent to OpenAI · Ask never edits · Bollinger Squeeze · 42 lines ·
  No problems`). What leaves the Mac comes first, because a narrow panel cuts the end of the line.
- **Errors** are a card (`ui::kit::error_notice`, shared by the panel, the model menu and Settings) with **Try again**
  (the message is back in the box), **Copy details** and a dismiss button. The card shows an
  `ErrorReport` (`service::llm::report`): a headline, up to 400 characters of the provider's message, and the
  request id. `LlmError::report()` builds it from the *structure* of the error (the variant, the HTTP status,
  the body's `error.message`, the `x-request-id` / `request-id` response header), never by reading the message's
  prose, so a provider can reword, translate or add errors and the screens still hold. Do not turn an `LlmError`
  into a string before it reaches a screen: `Notice::failure`, `ModelList::Failed` and `StatusMessage::failure`
  carry the report. The only exact-text rule is dropping a closing "(… request ID <id> …)" note when it contains
  the very id the header gave. Layout tests run every shape in `service::llm::sample` (short, empty, one huge
  word, many lines, non-ASCII, no id), not a pasted provider message. Copy gives the whole report. The model menu
  is fixed at `MENU_WIDTH` whatever the error says. Settings footers (`settings_window::footer_row`, also
  Alpaca, CoinMarketCap, Snapshots and Webhooks) lay the buttons out first and cut the status to one line with
  an ellipsis (hover shows all), so a long error can never push Save out of the bar; the AI page also shows the
  report as a card at the top.
- **Retry and Edit** work on the last exchange only (`Assistant::rewind_last`): Retry sends the message
  again in the mode it was asked in; Edit puts it in the box.
- **Model menu** (`ai_models`): the providers (one without a key opens Settings) and the current
  provider's models from its key's model list, fetched when the menu opens and kept for the session.
  OpenAI's list is filtered to chat models (embedding, speech, image and moderation ids are hidden); a
  filter box narrows the list, and typing a name the list does not show offers "Use …". The choice is
  saved to `ai.prefs`, which Settings reads. The Settings page re-reads its draft when the saved
  prefs change under it, and the host re-reads the prefs every second, so neither can put an old
  choice back. A text field inside a menu must not ask for infinite width, or the menu grows to fill the
  window.
- **Saved chats**: see "Chats in the Pine panel" below.

### Other saved scripts and images

The assistant has read-only tools for the other saved scripts: `list_saved_scripts`, `read_saved_script` and `find_in_saved_script`. It changes only the open script. A message can carry pictures (paperclip, drag-and-drop, Ctrl+V; up to 4, long side 1568 px, 5 MB each, saved in `<data dir>/attachments`, not synced). See `docs/copilot.md`, "Images".

## Chats in the Pine panel

The Pine Studio assistant keeps several chats per script, as the chart co-pilot does per tab
(`docs/copilot.md`). The shared widgets live in `ui/kit/chat/`; the pure chat library in `ai/history/`.

- **Storage** (`ai::history`, only `history/store.rs` touches the setting): the local setting `ai.history`
  holds `{"chats":[{id, script_id, title, created_ms, updated_ms, opened_ms, turns, usage, pending, model,
  effort}]}`. A turn is `user`, `assistant` (with its mode), `interrupted` or `summary` (a compaction marker). Capped: 60 chats by last update, 40 turns,
  40k characters a turn, 120k a chat, 1M in all; the oldest turns go first and a chat never starts with a
  reply. Local, never syncs (`sync/record/policy.rs`). Every write reads the setting again under the
  store's lock, so what Settings cleared is not brought back by a copy in memory; the panel re-reads its
  listing only when `store::epoch()` moved, never every frame. Settings > AI Assistant has **Clear saved
  conversations**; a chat that is open then becomes a draft on the next frame.
- **Migration.** The first version kept one conversation per script under `conversations`. It is read and
  turned into chats with the id `legacy-<script id>` (idempotent), and never written again. An older build
  reads the new shape as empty (accepted before a release).
- **Per script.** Every request sends the open script, so a chat belongs to one script. The menu lists the
  open script's chats; opening a script reopens the chat opened last (`opened_ms`); deleting a script deletes
  its chats.
- **Draft, save.** A new chat is a draft until its first message is sent; the chat is created when the
  request has started, with that message as `pending`. When the request ends or is stopped the turns and the
  usage are saved and `pending` cleared. A first request that fails or is stopped leaves a draft and no saved
  chat; a script change while a request runs saves first, so nothing is left pending.
- **Interrupted replies.** A `pending` left by a closed app becomes `User` + `Interrupted` on the first
  store read of the next run. The panel draws "Interrupted: degenview closed before the reply finished."
  with an Ask again button; the model is told the same in a short assistant message. Partial streamed text
  is not checkpointed.
- **The header.** The sparkles icon, the chat's title (the word "Assistant" for a draft) with a chevron
  menu (`kit::chats_title`: New chat, the 30 newest chats of this script with the open one checked, Rename,
  Delete chat; the rows are disabled while a request or a summary runs), the model chip, the effort chip
  (Claude Code), a "+" for a new chat and the close button. Rename is inline. The chips shorten to the room left; the effort chip gives way first.
- **Titles.** After the first reply of a chat with the default title: through Claude Code a Haiku job
  (`host::copilot::title::spawn`, with the executable the request ran with) names it, and the first question
  cleaned by `normalize_title` is the fallback; an API chat takes the cleaned first question at once. A name
  the person chose always wins.
- **Slash pop-up.** Typing `/` in the box opens the co-pilot's pop-up above it (`kit::slash_keys`,
  `slash_popup`): Up and Down move, Tab completes, Enter completes a half-typed command (and runs an exact
  one), Esc closes it for that text. `panel::commands(backend)` lists `/compact` and `/new` through Claude
  Code and only `/new` through an API key; the co-pilot's chart workflows are not offered. `/new` starts a
  draft (refused with a notice while a reply or a summary runs; the text stays). An unknown command, or one
  the backend does not have, stays in the box with "Unknown command. Available: …". The pop-up is as wide
  as its longest command and description need (not capped like a pull-down), so a name is never cut.
- **The send queue** (both backends, memory only: a message is about the script as it is when sent, so it
  is not replayed after a restart). The box is always enabled. Enter while a reply runs adds the message to
  `Assistant::queue` with the mode it was typed in; each shows as a "Queued" bubble with a cross, in order
  after the reply. When nothing runs, no change or plan waits (a new request would drop them) and the queue
  is not held, the host sends the front (`ai_pump`, each frame). Stop and an error **hold** the queue
  (`queue_held`; bubbles read "Not sent"): the message that was not answered goes back to the box when it
  is empty, else to the front of the queue, so no typed text is lost; Send, with text or with an empty box,
  goes on. A message that cannot start (no key, no CLI: a notice says why) goes back to the front, held,
  so the refusal is not met again every frame. Opening a chat, New chat, `/new`, Delete chat and a script
  switch clear the queue. Ask again, Implement and an approved plan send at once and skip the queue.
- **Compaction (Claude Code only).** `/compact`, or automatically before the next message when the chat's
  context is over 150 000 tokens (`AUTO_COMPACT_TOKENS`), summarises the earlier turns. Through an API key
  only the last six exchanges are sent, so a chat there stays small: `/compact` answers with a notice and
  is not in the pop-up. The point is the co-pilot's rule (`compaction_point`; `ai::compaction::point`): the
  last two exchanges stay out of the summary when more than four turns follow the previous marker. A one-shot
  Claude Code job (`host::copilot::compact::Compaction`, no tools, the chat's own model with no effort,
  `PINE_COMPACT_SYSTEM`) writes the summary from the turns as the model reads them (edit scripts left out;
  the script itself is not sent, it goes with every request anyway). `Turn::Summary` is the marker: the
  whole chat stays visible, with "Earlier messages summarised" (opens to the summary); `build_messages`
  sends `Summary of the earlier conversation (from degenview):`, the summary, then only the turns after
  the marker, in front of the first user message. While it runs the panel says "Summarising earlier
  messages…" and Stop cancels it. A marker goes in only if the chat still has the turns it started with.
  Success resets the context counter and forgets the CLI session (the next request starts a fresh one from
  the summary). A failure keeps everything, shows the error and holds the queue; so does a CLI that cannot
  be found (it is not searched for again every frame); Stop holds it too.
- **The model asks you (Claude Code only).** The backend carries the user's replies
  (`ai_cli_job`: `.with_replies(Some(Assistant.replies))`) and `CLI_TOOLS` tells the model to ask with
  AskUserQuestion only when a choice is the user's to make. `AgentEvent::Ask` becomes `Progress::Ask` and
  `Entry::Ask { request_id, questions, reply }` in the trail. While `reply` is none the panel draws the
  co-pilot's card (`kit::ask_card(ui, "ai", …)`: an option per button, check marks and Send for multiple
  choice, "Other…", Skip) under the working header, above the streaming text; the answer is
  `PanelAction::AnswerAsk` → `Assistant::answer`, which sets the entry's reply and puts it in `Replies` under
  the request id, where the waiting backend takes it. An answered entry is the quiet record
  (`kit::ask_answered`) inside the working block. Stop, the end of a request and Clear mark open questions
  skipped (the backend declines them itself on Stop). `AskUserQuestion` is not in `--allowedTools` and the
  Pine credential has no permission. Questions and answers live in the trail and the CLI session, not in the
  saved chat. An API provider has no questions.
- **Run logs per chat.** `AiPrefs.copilot_run_logs` ("Keep Claude Code run logs" in Settings, one switch
  for the co-pilot and this panel) writes one file per Claude Code run as
  `<data>/copilot-logs/<day>/<chat id>-<run>.ndjson`. `Assistant.run_log` holds the chat id and path of the
  latest one (set by `ai_cli_job`, cleared when a run keeps none); the chat menu shows **Copy run log path**
  when `has_run_log()` (a comparison of ids, no file-system call per frame). Choosing it copies the path
  when the file exists and says "Run log path copied.", else "This run kept no log."
- **Not done**: the send queue is not saved; questions and answers are not saved in the chat; partial
  replies are not checkpointed; compaction, the usage row and questions need Claude Code; there is no
  search or archive of chats; chats are per script only. Not saved either: proposals, plans, the trail of
  tool steps.

## Reply rendering

`ui/kit/markdown_view.rs` renders replies: paragraphs, headings, bullet and numbered items, quotes,
fenced code (pine code is syntax-coloured; each block has Copy) and inline bold, italic, `code`
and http(s) links. It is a small parser, not CommonMark: it never fails and never waits, so a fence
still open while streaming is an open code block, and a `**` with nothing to close it is two
stars. Underscores are never emphasis (`plot_color` stays `plot_color`). Only http(s) links are
made clickable.

## Verified and not

Verified by tests: SSE framing; both wire formats against hand-written frames; request bodies and
headers; a real `HttpProvider` against a loopback server (key header, streamed reply, 401 scrubbed,
redirect refused, model list); key store behaviour including the refusing-Keychain case; the form
rules on the Settings page.

Also verified headlessly: a scripted provider driving the whole window (reply to proposal, accept,
stale refusal, discard, switching scripts, a failed request, a missing key), and the applied script
as one undo step and redo in the editor.

Phase 5 (chats in the Pine panel), verified by tests: the chat library and store (migration, caps,
recovery of an interrupted reply), saving, opening, renaming and deleting through the host, titles, the
usage row and limit banner, the working block, the slash pop-up and the queue, compaction (a stand-in
backend runs the summary), model and effort per chat, the question card (drawing at the small size, a click
answers through `Replies`, Stop skips it) and run-log naming and the copy action. Pictures of every scene
are written by `gallery_of_the_assistant`, `gallery_of_the_chats` and `gallery_of_the_chat_features`.
**None of it was used in a real window**, and the live check of questions
(`cargo test --lib pine_claude_code_live_ask -- --ignored --nocapture`, a signed-in CLI) is the owner's.

**Not verified**: the review sheet in a real window (clicking rows and toggles, scrolling a very long
file, a very small window); clicking a link or the Copy button in a real window (the character-under-pointer
mapping for links is tested, the click itself is not); using the panel in a real window (typing, Enter to send, focus, scroll feel, the
Keychain prompt on Send); the suggested default model names (`gpt-5`, `claude-sonnet-5-5`) may need updating;
the Settings page in a real
window (layout, the eye button, the spinner); the Keychain path on a signed build.
