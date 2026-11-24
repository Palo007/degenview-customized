# Notes E: what degenview already has that the AI co-pilot port can reuse

Scope: read-only survey of C:/Backup/CoDiNG/Trading/degenview (egui/eframe 0.36, edition 2024, rust-version 1.95, version 0.6.0-rc.30).
Paths are relative to the degenview root. Line numbers are from the checked-out tree and will drift.
"Rust port notes" subsections say where new code should go.

## 0. Executive summary (the five things that matter)

1. **degenview already has a working LLM client with streaming and tool use** (`src/service/llm/`: blocking `ureq`, SSE, Anthropic Messages + OpenAI chat + OpenAI-compatible, tool-call assembly, a `MockProvider`). It is the right base. It authenticates Anthropic with an **API key only** (`x-api-key`, `anthropic-version: 2023-06-01`). There is **no OAuth / subscription (Bearer) path** and **no image content** in messages or tool results. docs/ai-assistant.md line about 20 even says "consumer subscription logins ... are not for third-party apps. Do not build on them" - that is a stated project policy the user's goal contradicts; the fork owner must consciously override it.
2. **A complete agent loop and chat panel already exist, but only for Pine Studio** (`src/pine_studio/ai/{agent,tools,panel,mod,host,prompt}.rs`). The loop (`agent::run`) is generic over `LlmProvider` and a `ToolBox` and is about 150 lines; the panel is egui code coupled to `PineStudio` state (`Assistant`). Both are good templates; the loop can be lifted nearly as-is, the panel needs re-hosting as a chart-workspace right-side `egui::Panel`.
3. **An MCP server already exposes 58 tools that read charts and modify drawings** (src/mcp/**, src/host/mcp/**, rmcp 3.5). Reads: workspaces, charts, candles, indicator values, session stats, chart snapshot PNG, drawings list, Pine reports, quotes, any-market candles, watchlists, portfolio, paper account. Writes to drawings: `degenview_add_drawings` (11 tool kinds, <=25/call, one undo step), `degenview_update_drawing`, `degenview_delete_drawings` (gated by user confirmation). Confirmation (`mcp/confirm.rs`), permissions (35 `Permission` values), and an audit log (`mcp/audit.rs`) are all done. The co-pilot should call these **in-process through `mcp::bridge`**, not over HTTP.
4. **Threading contract is strict**: no async runtime outside src/mcp (tokio current-thread only on the `mcp-server` thread); everything else is `std::thread` + `std::sync::mpsc` + `ctx.request_repaint()`; all chart/workspace state is touched **only on the UI thread** (MCP requests are queued and run in `DegenViewApp::tick_mcp`, 8 per frame). Agent threads must never lock a `ChartWorkspace`.
5. **Drawing model is rich (`Drawing` enum, `Geometry` with about 48 variants) but the MCP surface only creates 11 tool kinds**; the rest are list-only/deletable. Drawings are keyed by market (`MarketDrawings`), anchored in (time_ms, price), applied via `DrawingCommand` batches = one undo step. Adding more AI-drawable tools means extending `McpDrawingTool` + `mcp/chart/data.rs::plan_add` (see section 9).

Biggest gaps for the port (detail in section 14): Anthropic subscription OAuth, image/vision tool results (snapshot tool returns a PNG over MCP but `ToolResult.content` is a `String`), an in-process (non-HTTP) blocking MCP caller with its own permission identity, a chart-workspace co-pilot panel/state/history, a system prompt for chart analysis, support-resistance / swing / pattern helper tools, and a persisted conversation store keyed by chart rather than by script.

---

## 1. Repository rules that constrain the port (read first)

Source: AGENTS.md (root, 159 lines), docs/agent-guides/core.md, docs/agent-guides/mcp.md, docs/architecture.md.

- **Layers** (core.md "Architecture"): `model/` pure domain; `service/` providers/networking/keychain; `ui/` egui rendering; `store/` SQLite; `host/` (one dir per domain) bridges stateful components; `workspace/` chart workspaces; `app/` coordinator; `mcp/` + `host/mcp/` MCP.
- **`src/layout_tests.rs` enforces**: `model/` and `pine/` import no I/O/coordinator/view; `service/`, `store/`, `sync/` do not import `host/`, `ui/`, `app/`, `workspace/`; nothing outside view layers may use `egui::Ui`/windows/panels; one directory per domain with no 3 files sharing a prefix (so `ai_*` files must become a directory); `foo/mod.rs` not `foo.rs` + `foo/`. Debt lists "only shrink".
- **Background work**: "Outside `src/mcp/`, threads and `std::sync::mpsc`, no async runtimes." Single-answer jobs use `service::work_queue::Pending` (`start`, `SNAPSHOTS.start` for things that wait on the user, e.g. Keychain prompts). Long streaming requests use a dedicated `std::thread` ("not a WorkQueue lane, so a stalled connection never holds up the next request", ai-assistant.md).
- **Locks**: `crate::lock::{lock, read, write}` (poison-recovering); never `.expect("poisoned")`.
- **Errors**: per-layer `thiserror` enums; decide on variants, never on message text.
- **Frame performance**: nothing reached from `update`/`ui` may parse JSON, make blocking system calls (Keychain!) or query SQLite beyond cheap checks.
- **Secrets**: only via keychain stores (`service::keychain::*`); never SQLite, files, logs, error messages.
- **UI style** (docs/agent-guides/ui-style.md, AGENTS.md): no blue accent/links (gray underlined links), flat surfaces, menus via `kit::fitted_menu`, settings save as entered (no Save button), icons bare.
- **Quality bar**: no stubs/TODO/dead code; "Decouple even when it costs a bigger change". Tests: `cargo test`, `cargo clippy --all-targets --all-features -D warnings`, `cargo fmt --check`. Supply chain: no git deps, `cargo deny` clean, `--locked`; **adding a crate needs justification** (e.g. base64/url/webbrowser are absent; see 5).
- **Dependencies present** (Cargo.toml): eframe 0.36.2, serde/serde_json, `ureq 3.5.1 (socks-proxy)`, `rmcp 3.5.1`, `tokio 1.53 (rt, net, sync, macros, time; NO rt-multi-thread, NO io-util)`, axum 0.8, hyper, schemars 1.2 (JSON schema derive), sha2, hmac, getrandom 0.4, subtle, thiserror 2, similar 3.2 (diff), rusqlite (bundled), tungstenite (ws), windows-sys (Credentials feature) on Windows, `oo7` on Linux. **No** reqwest, base64 crate (own `model::encoding::{base64_encode, base64_decode}` at src/model/encoding/mod.rs - standard alphabet, check whether url-safe variant is needed for PKCE), url, webbrowser (use `ctx.open_url(egui::OpenUrl::new_tab(url))` as src/app/commands.rs:69 does), tokio-stream, futures.

**Rust port note**: do not introduce reqwest/tokio-heavy code. Keep the co-pilot on blocking `ureq` in `std::thread` exactly like `service/llm`. Use `schemars` (already a dep) to generate tool JSON schemas.

---

## 2. Existing LLM client: src/service/llm/

Files: mod.rs (1324 lines incl. tests), anthropic.rs (417), openai.rs (520), sse.rs (158), prefs.rs (141), report.rs (223), sample.rs (76). Doc: docs/ai-assistant.md (356 lines) - authoritative status table.

### 2.1 Types (mod.rs)

```rust
pub enum ProviderKind { OpenAi, Anthropic, Compatible }          // serde camelCase; ALL; key()="openai"|"anthropic"|"compatible"
  title(), env_var() = DEGENVIEW_OPENAI_KEY | DEGENVIEW_ANTHROPIC_KEY | DEGENVIEW_LLM_KEY,
  default_base_url() = https://api.openai.com/v1 | https://api.anthropic.com | "",
  default_model() = "gpt-5" | "claude-sonnet-5-5" | "", needs_key() (false only for Compatible)
pub enum Role { User, Assistant }
pub struct ToolSpec  { name: String, description: String, schema: serde_json::Value /*JSON Schema object*/ }
pub struct ToolCall  { id: String, name: String, input: Value, malformed: Option<String> }
pub struct ToolResult{ id: String, content: String, is_error: bool }          // TEXT ONLY
pub struct ChatMessage { role: Role, content: String, tool_calls: Vec<ToolCall>, tool_results: Vec<ToolResult> }
   ctors: user(), assistant(), assistant_calling(text, calls), tool_results(results)
pub struct ChatRequest { model, system: String, messages: Vec<ChatMessage>, max_tokens: u32, tools: Vec<ToolSpec> }
pub enum Stop { End, ToolUse, MaxTokens }
pub struct TurnReply { text: String, calls: Vec<ToolCall>, stop: Stop }
pub struct Done { truncated: bool }
pub enum LlmError { Cancelled, Auth{message,request_id}, RateLimited{..}, Http{status,message,request_id},
                    Network(String), Protocol(String), Config(String) }   // thiserror; 401/403 => Auth, 429 => RateLimited
pub trait LlmProvider: Send + Sync {
    fn stream_chat(&self, req:&ChatRequest, cancel:&AtomicBool, on_text:&mut dyn FnMut(&str)) -> Result<Done, LlmError>;
    fn stream_turn(&self, req, cancel, on_text) -> Result<TurnReply, LlmError>;   // default wraps stream_chat, never calls tools
    fn list_models(&self) -> Result<Vec<String>, LlmError>;                        // GET /models, spends no tokens (also used as "Test connection")
}
```

- Streaming: **yes**. `HttpProvider::stream_turn` (mod.rs about 667) builds the wire request, `send()` (584) returns the open `ureq::Body`, wraps it in `BufReader` capped at `MAX_STREAM_BYTES = 32 MiB`, and `run_turn` (436) drives `sse::read_events` through a `Decoder` (`AnthropicDecoder` / `OpenAiDecoder`). `on_text` is called per text delta; `cancel: &AtomicBool` is checked **between SSE lines** (a stalled socket ends only at the read timeout; UI therefore detaches from the thread on Stop).
- Tool use: **yes**, both formats (details in 2.3). Arguments parsed at end of turn (`parse_arguments`, mod.rs 381): empty => `{}`; non-object/invalid JSON => `ToolCall::malformed = Some(reason)` so the loop answers the model with an error instead of failing. A turn that stops at `max_tokens` returns `Stop::MaxTokens` **and no calls**. A turn with neither text nor calls is `LlmError::Protocol("The model returned no text.")`.
- Timeouts (mod.rs 495-500): connect 15 s, first byte 180 s (reasoning models), body 15 min, stream cap 32 MiB, error body cap 64 KiB.
- Security: base URL must be `https://` or `http://` to `localhost/127.0.0.1/::1` (`validate_base_url` rejects userinfo tricks like `http://localhost@evil`); **no redirects** (`max_redirects(0)`) so a key cannot follow a 30x; every error string passes through `scrub()` replacing the key with `[key]`.
- Proxy: agent is a `FollowingAgent` (src/service/net/agent.rs) that rebuilds when Settings proxy changes (`service::net::proxy`; docs/network-proxy.md). Reuse it for any new HTTP call (OAuth token endpoint too).
- `error_for_status(status, body)` (mod.rs 725) maps to `LlmError`; `request_id` read from `x-request-id` / `request-id` headers.
- `mod mock` (mod.rs 767): `MockProvider::turns(vec![Ok(Scripted::say("..").then_call(id,name,json)), ...])` records `requests`; used by every agent test. **Reuse for co-pilot tests.**

### 2.2 Anthropic wire format (anthropic.rs)

- `build(base_url, api_key, &ChatRequest) -> WireRequest {url, headers, body}`: POST `{base}/v1/messages` body:
```json
{"model":"claude-sonnet-5-5","max_tokens":16000,"system":"...","stream":true,
 "messages":[{"role":"user","content":"..."},
             {"role":"assistant","content":[{"type":"text","text":"..."},{"type":"tool_use","id":"toolu_1","name":"x","input":{}}]},
             {"role":"user","content":[{"type":"tool_result","tool_use_id":"toolu_1","content":"...","is_error":true},{"type":"text","text":"..."}]}],
 "tools":[{"name":"x","description":"..","input_schema":{...}}]}
```
  Results are placed **first** in the user message (API requirement). `system` is a plain string (no cache_control, no blocks).
- `headers()` (anthropic.rs about 85): exactly `content-type`, `x-api-key`, `anthropic-version: 2023-06-01`. **This single function is where a subscription/OAuth path would add `Authorization: Bearer <access_token>` and the beta header** (the `anthropic-beta` value and any required system-prompt prefix must be copied from the OpenChart notes; not derivable from degenview).
- `AnthropicDecoder`: keyed by content-block **index** in a `BTreeMap`: `content_block_start` (type `tool_use` -> records id, name; its `input` is a placeholder `{}` and ignored), `content_block_delta` with `delta.text` -> `Step::Text`, `delta.partial_json` -> appended to that block's argument string, `message_delta` `stop_reason` (`tool_use` / `max_tokens` / `end_turn`), `message_stop` -> `Step::End`. `error` events -> `LlmError::Http` w/o status. Reads `type` from the JSON data, not the `event:` name (survives proxies that strip it).
- Extended thinking: **off**. Thinking blocks of tool turns would need to be echoed back unchanged; nothing does. (Gap if you want thinking.)
- No prompt caching, no `cache_control`, no images, no `anthropic-beta` headers, no token usage parsing (the Pine panel shows none), no `stop_sequences`, `temperature` unset.
- Models list: GET `{base}/v1/models` with same headers; ids sorted.

### 2.3 OpenAI / compatible (openai.rs)
POST `{base}/chat/completions`, `Authorization: Bearer`, `max_completion_tokens` (OpenAI) vs `max_tokens` (Compatible), `tools[].function.parameters`, `delta.tool_calls` fragments joined by `index` (a host that resends a whole call at index 0 with a new id is split; missing ids invented as `call_N`), results as one `role:"tool"` message each, errors prefixed "Error: " (no flag in the format). Irrelevant for an Anthropic-only port except as the multi-provider seam.

### 2.4 sse.rs
`read_events(reader, cancel, on_event) -> Result<(), LlmError>`, frames on blank line, joins `data:` lines with `\n`, `Event{name: Option<String>, data}`, `Flow::{Continue, Stop}`. 158 lines, dependency-free; reuse unchanged.

### 2.5 prefs.rs and persistence
`AiPrefs { provider, openai_model, anthropic_model, compatible_model, compatible_base_url, auto_apply }` serde camelCase, `#[serde(default)]`; stored as local setting `ai.prefs` via `store.setting::<T>(KEY)` / `store.set_setting(KEY,&value)` (src/store/mod.rs 420/445). `sync::record::policy::setting_policy("ai.prefs") == Local` (never iCloud-synced; a test pins it). Any new co-pilot setting key (e.g. `copilot.prefs`, `copilot.history`) **must be added to that policy** and its never-sync test.

### 2.6 Error report (report.rs)
`ErrorReport { headline, detail (<=400 chars), request_id }` built from the **structure** of `LlmError` (`LlmError::report()`), shown by `ui::kit::error_notice::{ErrorNotice::new(id,&report).retry("Try again").dismissable(), show(ui,&notice) -> Option<ErrorEvent>}` (Retry, Copy details, Dismiss). Rule: never stringify an `LlmError` before the UI. `sample.rs` has shapes for layout tests.

### Rust port notes (2)
- Keep `service/llm` as the single client. Extend, do not fork:
  1. `ChatMessage`/`ToolResult`: add content blocks, e.g. `enum Block { Text(String), Image{media_type, base64} }` or add `images: Vec<Image>` on `ToolResult` (Anthropic accepts `{"type":"tool_result","content":[{"type":"text",..},{"type":"image","source":{"type":"base64","media_type":"image/png","data":".."}}]}`). OpenAI-format tool messages cannot carry images: send the image in a following user message or drop it for `Compatible`.
  2. Add `Credential` enum to `HttpProvider::new`: `ApiKey(String)` | `OAuth{access_token, ...}` so `anthropic::headers` chooses `x-api-key` vs `Authorization: Bearer` (+ OAuth beta header). `scrub()` must replace both tokens.
  3. Parse `usage` (`message_start.message.usage`, `message_delta.usage`) into `TurnReply.usage` for a token/usage bar (there is already a /dispatch-era "session usage bar" in git history "Agent: session usage bar" is in OpenChart, not here).
  4. Optional: `cache_control` on system + last tool for cheaper loops; thinking blocks if desired.
- New unit tests: hand-written SSE frames (pattern in mod.rs tests 970-1150) + `serve_once` loopback server (mod.rs 1155) for the header assertion.

---

## 3. Key storage: src/service/keychain/ai_keys.rs (199 lines)

- `AiKeyStore { backend: Box<dyn KeyBackend>, keys: Mutex<HashMap<ProviderKind, Arc<CachedSecret>>> }`; `AiKeyStore::shared()` (OnceLock singleton, `default_backend()`).
- Service `"es.nico.degenview.ai"` (rename for the fork if desired), account `"{provider}-key-v1"`, `Scope{service, shared_group:false}`.
- API: `key(kind) -> Option<String>` (may prompt, **never on the UI thread**), `is_configured(kind) -> bool` (no prompt; called every frame so it must never wait on another key's save; test `asking_whether_a_key_is_saved_does_not_wait...`), `save(kind, &str) -> Result<(), SecretStoreError>` (trims; empty removes; if the platform store refuses the key is **still kept for the session** and the Err says "not saved for good"), `remove(kind)`.
- `ai_keys::key(kind)` = saved key else `DEGENVIEW_*_KEY` env var (`key_with` for tests).
- Backends: macOS Keychain, Linux Secret Service (`oo7`, secret_service.rs), **Windows Credential Manager** (windows_credentials.rs, 471 lines; `windows-sys` `Win32_Security_Credentials`) - so this works on the user's Windows machine. Tests disable the keychain; dev builds: `DEGENVIEW_NO_KEYCHAIN=1`. `MemoryBackend` and `gated_backend::gated` (test doubles) exist.
- Sibling secret stores to copy structure from: api_keys.rs (563), broker_secrets.rs (246, OAuth-ish broker tokens), webhook_secrets.rs (568; defines `Scope`), mcp_seal.rs.

### Rust port notes (3) - subscription tokens
- Store the OAuth bundle (access, refresh, expires_at_ms, account label) as **one JSON secret** in a new `AiKeyStore`-style item (e.g. account `"anthropic-oauth-v1"`) via `CachedSecret` - never in `ai.prefs`/SQLite/logs. `is_configured` must stay prompt-free; keep a non-secret `signed_in: bool` + expiry hint in prefs so the panel can render without reading the secret on a frame.
- Refresh happens on the **agent worker thread** just before a request when `now >= expires_at - skew`, then writes back through the store (serialize with a `Mutex` so two threads do not refresh twice; refresh tokens are often single-use).
- Add `ProviderKind::AnthropicSubscription` (or `Credential` enum, see 2) and mirror env var support for dev.

---

## 4. Sign-in plumbing available for OAuth (none exists for Anthropic)

- No OAuth client in the tree. Closest: `broker_secrets.rs` (stored tokens), the **MCP loopback listener** (src/mcp/transport/mod.rs `serve`, axum/hyper on the `mcp-server` thread) and the docs statement "OpenRouter OAuth PKCE ... needs a loopback listener, which only the MCP server has today."
- Browser launch: `ctx.open_url(egui::OpenUrl::new_tab(url))` (needs an `egui::Context`, UI thread).
- Crypto primitives available: `sha2` (PKCE S256), `getrandom` (verifier/state), `model::encoding::base64_encode` (it is **standard padded base64 only**, src/model/encoding/mod.rs line 4: add a small `base64url_encode` (no padding, `-_`) beside it for PKCE).
- HTTP for the token exchange: `ureq` POST via `FollowingAgent` (JSON or form body, mind `max_redirects(0)`).

### Rust port notes (4) - flow
`service/llm/oauth.rs` (pure: PKCE pair, authorize-URL builder, token request/response structs, refresh) with a **paste-code** flow as the baseline (UI shows an input; no listener, works under Flatpak/Windows firewall) and an optional one-shot `std::net::TcpListener` on about 127.0.0.1:0` for the redirect (do NOT reuse the MCP axum server; it is gated by MCP credentials and rate limits). Start the exchange through `work_queue::SNAPSHOTS.start(Some(ctx), || ...)` so the UI polls a `Pending<Result<TokenSet, ErrorReport>>` (same shape as Settings "Test" in ui/settings/ai.rs:195-204). The concrete endpoints, client id, scopes, beta header and system-prompt requirement are in the OpenChart notes; none of them exist in degenview.

---

## 5. The agent loop: src/pine_studio/ai/agent.rs (510 lines, about 190 non-test)

Pure, egui-free, store-free. Entry:
```rust
pub fn run(provider:&dyn LlmProvider, mut request:ChatRequest, setup:Option<&AgentSetup>,
           cancel:&AtomicBool, emit:&mut dyn FnMut(Progress)) -> Result<Ended, LlmError>
pub struct AgentSetup { tools: ToolBox, fallback_system: String }
pub enum Progress { Text(String), Said(String), ToolStarted{id,name,label}, ToolDone{id,summary,ok,content} }
pub struct Ended { text, truncated, limit: Option<Limit /*Rounds|Repeating*/>, tools_refused, plan: Option<Plan> }
```
Algorithm (agent.rs 80-170):
```
for _ in 0..MAX_ROUNDS(=12):
    if cancel -> Err(Cancelled)
    reply = provider.stream_turn(&request, cancel, |t| emit(Text(t)))
       on HTTP 400/404/422 on first try with tools -> tools_refused=true; request.tools.clear(); request.system=fallback_system; continue   (one-shot downgrade)
    if reply.stop != ToolUse -> return Ended{text, truncated: stop==MaxTokens}
    if reply.text non-empty -> emit(Said(text))               // text before calls belongs to the trail, not the reply
    push ChatMessage::assistant_calling(reply.text, reply.calls)
    for call in calls:
        if cancel -> Err(Cancelled)
        key = name + NUL + input.to_string(); if ++seen[key] >= MAX_REPEATS(3) -> return Ended{limit: Repeating}
        emit(ToolStarted{id,name,label: ToolBox::label(call)})
        outcome = tools.run(call, cancel)                    // text in, text out, never panics the loop
        emit(ToolDone{id, summary, ok:!is_error, content})
        if outcome.plan -> return Ended{plan}                // submit_plan ends the request
        results.push(ToolResult{id, content, is_error})
    push ChatMessage::tool_results(results)                  // ALL results of a turn in ONE user message
after loop -> Ended{limit: Rounds}
```
Properties to keep: every tool call in a turn gets a result (order preserved); malformed args and unknown/not-allowed tools are **error results**, not request failures (tools.rs `run`, lines about 201-235); results capped at 8,000 chars with a "(cut: N more characters)" note (tools.rs `cap`, line about 451); cancel checked per round and per call; 12-round cap bounds cost because each round resends the whole conversation; 3 identical calls end the request.

`ToolBox` (src/pine_studio/ai/tools.rs, 877 lines): table `TOOLS: [Tool{name, kind: Read|Write|Plan}; 6]`, `allowed(tool, mode)` gates by **mode** (Ask: read only; Plan: read + `submit_plan`; Edit: read + write) so a write is impossible "in code and not only in the prompt"; `specs()` returns `Vec<ToolSpec>` with hand-written JSON schemas (`spec(name)` line about 460); `label(&call)` gives the in-flight text ("Reading lines 3-9"); `Outcome{content, is_error, summary, plan}`.

Tool surface today (all about a Pine script *draft*, nothing about charts): `read_script(start?,end?)`, `compile()`, `profile()`, `edit_script(old,new)` (exact unique match, errors list match lines), `write_script(text)`, `submit_plan(summary, steps[{title,detail,lines?}], expected_effect?)`.

Draft pattern (tools.rs 43-60): `Draft(Arc<Mutex<String>>)` - the agent edits a private copy, the UI shows a diff and applies as one undo step. **The chart analogue is the "proposed drawings" list**: the agent never draws directly in Manual mode; it fills a `DrawingProposal` that the user applies/discards (see Rust port notes).

### Rust port notes (5)
- Move/copy agent.rs to `src/copilot/agent.rs` (new domain dir; or `src/service/llm/agent.rs` if kept generic since it only needs `LlmProvider`+`ChatRequest`; it is egui-free, so layering allows either). Replace `ToolBox` with a trait:
```rust
pub trait ToolHost: Send {
    fn specs(&self) -> Vec<ToolSpec>;
    fn label(&self, call:&ToolCall) -> String;
    fn run(&self, call:&ToolCall, cancel:&AtomicBool) -> Outcome;     // blocking; may wait on the app thread via the bridge
}
```
  `Outcome` should gain `images: Vec<Png>` (vision) and `needs_approval: Option<PendingApproval>` (so the loop can park or return control when a gated MCP command answers CONFIRMATION_REQUIRED).
- Keep `MAX_ROUNDS` larger for analysis (e.g. 20-25) but keep the repeat guard. Add a **context budget**: truncate/summarise old tool results (candles are big) rather than resending; Pine panel resends only the last 6 turns (`prompt::HISTORY_TURNS`).
- Tests: copy the `MockProvider` based tests (agent.rs 195-510): call-then-final, several calls in one turn answered in order, failed call recoverable, mode refusal, round cap, repeat guard, cancel, refused tools.

---

## 6. The assistant panel UI (Pine Studio): reusable parts

Files: src/pine_studio/ai/{panel.rs (1117), mod.rs (625), host.rs (525), models.rs (159), history.rs (413), plan.rs (175), review_view.rs (707), gallery.rs (539, screenshot scenes)}; mounting in src/pine_studio/workspace.rs 258-302 and rail.rs 66-110; Settings page src/ui/settings/ai.rs.

### 6.1 State (mod.rs)
```rust
pub struct Assistant {                       // lives inside PineStudio (one per Pine tab)
    script_id: Option<ScriptId>, turns: Vec<Turn>, mode: Mode /*Ask|Plan|Edit*/,
    input: String, streaming: String, steps: Vec<Entry /*Said(String)|Tool(ToolStep{id,label,outcome:Option<StepOutcome{summary,ok,detail}>})*/>,
    proposal: Option<Proposal>, auto_requested: bool, plan: Option<Plan>, review: Option<Review>,
    notice: Option<Notice /*error report or info*/>, focus_input: bool, scroll_to_end: bool,
    prefs: AiPrefs, prefs_loaded_at: Option<Instant>, models: HashMap<ProviderKind, ModelList>, model_filter: String,
    models_rx: Option<(ProviderKind, Receiver<Result<Vec<String>,ErrorReport>>)>,
    run: Option<Run>,
}
struct Run { rx: Receiver<Event /*Progress(Progress)|Done(Result<Ended,LlmError>)*/>, cancel: Arc<AtomicBool>, base:String, typed:String, mode, draft:Option<Draft>, auto:bool }
impl Drop for Run { fn drop(&mut self){ self.cancel.store(true, Relaxed) } }     // dropping the run cancels the thread
```
### 6.2 Request lifecycle (the template for the co-pilot)
1. UI frame -> `PanelAction::Send` queued in `Cmd::Ai(action)` (RefCell<Vec<Cmd>> drained after drawing; views never mutate hosts mid-draw).
2. `PineStudio::ai_send(ctx)` (host.rs 278-345): trim input; refuse empty/running; **build `HttpProvider` here** (reads the key = Keychain may prompt "the user just pressed Send"); build `ToolBox`; build `ChatRequest{model, system: agent_system_prompt(mode), messages: build_messages(turns, source, typed, diagnostics), max_tokens: 16_000, tools}`; `let wake = Arc::new(move || ctx.clone().request_repaint())`; `Assistant::start_agent(...)`.
3. `start_agent` (mod.rs 324-375): `mpsc::channel`; `Arc<AtomicBool>` cancel; `std::thread::Builder::new().name("ai-assistant").spawn` running `agent::run(&*provider, request, setup, &cancel, &mut |p| { tx.send(Event::Progress(p)); wake(); })`, then `tx.send(Event::Done(result)); wake();`. Resets proposal/plan/review/notice/streaming/steps/input.
4. Each frame `ai_begin_frame` (host.rs 44-68): `ai.poll()` drains `rx.try_recv()`: `Text` appends to `streaming`; `Said` clears streaming and pushes `Entry::Said`; `ToolStarted` pushes `Entry::Tool(outcome:None)`; `ToolDone` fills the matching step by id; `Done(result)` -> `Finished` -> `Assistant::finish` turns it into a `Turn` + `Proposal/Plan/Notice`, persists history; `Disconnected` => "The assistant stopped unexpectedly."
5. Stop: `Assistant::stop` takes the `Run` (drop sets cancel), restores typed input, keeps already-made draft changes as an "incomplete" proposal. The detached thread ends at its next SSE line/timeout and its late events go nowhere (receiver dropped).
6. Model list: `begin_model_fetch(kind, provider, wake)` spawns a thread doing `provider.list_models()` -> `models_rx`; `poll_models` each frame.

### 6.2.1 Sequence (UI thread | agent thread | app thread)
```
UI: Send -> build provider+tools, spawn thread ----------------------------> agent thread: stream_turn (SSE) --text--> tx(Progress::Text) + wake()
UI frame: poll() drains rx, repaints <------------------------------------   ... Stop::ToolUse
                                                                            tools.run(call): [Pine: local compile]  [co-pilot: bridge.call -> app thread]
app thread (tick_mcp, <=8 req/frame): Request::run -> run_gated -> mcp::chart::run(...) -> McpReply  --oneshot--> agent thread
agent thread: push ToolResult, next round ... final text -> tx(Done) + wake()
UI frame: poll() -> Finished -> history persisted, proposal/notice shown
```

### 6.3 Widgets to reuse (egui)
- `panel::show(ui, &mut Assistant, &Setup, script_name) -> Vec<PanelAction>` (panel.rs 113): fixed layout with `HEADER_HEIGHT 38`, `BOTTOM_HEIGHT 128` composer, transcript scroll in between; paints background `theme::background()`, hairline `kit::hairline()`; `Setup{provider, model, problem: Option<String>, context: String, providers: Vec<(ProviderKind,bool)>, current}`.
- Pieces: `header_bar` + `model_chip`/`model_menu` (300 px menu, filter box, provider rows, "Use ..." custom id; models.rs filters OpenAI chat models); `transcript` (user bubbles right-aligned, replies full width with Copy / Ask again); `steps_view` + `tool_step` (spinner `LoadingIndicator::new().size(12.0)` while running, `Icon::Check` green / `Icon::Xmark` red afterwards, click toggles a monospace detail frame holding what the model was told, state in `ui.data temp`); `thinking()` indicator; `assistant_message` (Markdown via `kit::markdown_view::{parse(text)->Vec<Block>, show(ui,id,&blocks)}`: paragraphs, headings, lists, quotes, fenced code with Copy, inline bold/italic/code/http(s) links; robust to a fence still open while streaming); `notice_banner` (uses `kit::error_notice` with Try again/Copy details/Dismiss); `setup_card` (missing key -> "Open Settings" action); `empty_state` + `suggestion` chips (example prompts ASK_EXAMPLES/PLAN_EXAMPLES/EDIT_EXAMPLES); `plan_card` (Approve and implement / Revise / Discard); `proposal_card` (summary + Review changes / Apply all / Discard); `composer` (multiline `egui::TextEdit` in a rounded frame, Enter sends / Shift+Enter newline, IME-aware (`egui::Event::Ime` check), mode `kit::segmented` Ask|Plan|Edit locked while running or something waits, Manual/Auto `kit::value_chip`, Stop/Send `kit::sheet_button`, caption "Sent to <provider> · ... " telling the user what leaves the machine).
- Toolbar toggle: `panel_button(open, on_click)` = `bar::Button::new("ai", tip).icon(Icon::Sparkles).active(open)` (panel.rs 101); rail in pine_studio/rail.rs.
- Settings page (src/ui/settings/ai.rs): provider picker, model field, key field with eye button, "Test" -> `work_queue::SNAPSHOTS.start(repaint, move || provider.list_models().map(|m| m.len()).map_err(|e| e.report()))` -> `Pending<Result<usize, ErrorReport>>` polled per frame; autosave (`kit::Autosave`); "Clear saved conversations".
- Pictures for review: `DEGENVIEW_GALLERY_DIR=... cargo test --lib pine_studio::ai::gallery -- --ignored` (headless egui screenshots; rig in gallery.rs) - copy for a co-pilot gallery.

### 6.4 Mounting (where a chart-tab panel would go)
- Pine Studio: `editor_pane` (pine_studio/workspace.rs 258) splits vertically with `ui::kit::split::show(ui, Id::new("script-ai-split"), SplitSpec{axis:Vertical, secondary_first:false, min_primary:140, min_secondary:200, default: Points(320)}, &mut SplitState{length, visible}, primary_fn, secondary_fn)`; height persisted as `prefs.ai_height` (library/prefs.rs 62-83, `ai_open` bool).
- **Chart workspace has the right pattern for a docked pane**: `ChartWorkspace::show` (src/workspace/mod.rs about 590-700) stacks `egui::Panel::top("workspace_toolbar")`, `Panel::left("tool_rail")`, then `show_watchlist_panel` (`egui::Panel::right("watchlist").default_size(..).min_size(..).max_size(640.0).frame(Frame::new().fill(theme::chrome()).inner_margin(Margin::ZERO))`, src/workspace/watchlist.rs 114-135), liquidations, trade panels, and optional right panels `("object_tree", self.id)` 280 px, `("session_stats", self.id)` 340 px, `("pine_logs", self.id)`. Each has pane state in a struct on the workspace (`watchlist_pane`, `context.logs` = `PineLogsPane` in src/workspace/pine/logs/mod.rs with prefs setting `pineLogs.prefs` and an `outbox: Vec<WorkspaceAction>` for requests to the app). Toolbar toggle lives in src/workspace/toolbar.rs (`watchlist_visible` flag line 73, `watchlist_pane.toggle()` line 119).
- `WorkspaceAction` enum (workspace/mod.rs 73-109) is how a workspace asks the app for things (open Pine Studio, open Settings pages: `OpenAlpacaSettings` etc.). Add `OpenAiSettings` if absent.

### Rust port notes (6)
- New files (domain dir, not prefixes): `src/ui/copilot/{mod.rs (show, PanelAction), transcript.rs, composer.rs, approval_card.rs}` (egui; view layer), `src/model/copilot/{mod.rs (Conversation, Turn, Entry, ProposedDrawing), prefs.rs}` (pure), `src/host/copilot/mod.rs` (starts requests, polls, owns Run), `src/workspace/copilot.rs` (pane state + `show_copilot_panel` as `egui::Panel::right(("copilot", self.id))`).
- Lift almost verbatim: `Run`/`Event`/`start_agent`/`poll`/`stop` pattern, `steps_view`/`tool_step`, `assistant_message` (markdown), `notice_banner`, `model_menu`, `composer` (strip Edit/Plan-specific bits), `setup_card`.
- State that is per chart tab, not per script: key conversations by `(workspace_id, chart_id)` or by market key (`InstrumentId::key()`, same key `MarketDrawings` uses) so switching symbol swaps conversations.
- **Frame rule**: `is_configured` only; never `AiKeyStore::key()` on the UI thread except at Send (existing code does exactly that and accepts the prompt) - better to resolve the credential on the worker thread.

---

## 7. Threading and how background work talks to egui

- Frame loop: eframe `update` on the UI thread; `DegenViewApp::tick_mcp(ctx)` each frame runs queued MCP requests. A workspace requests periodic frames with `ctx.request_repaint_after(Duration::from_millis(250))` (workspace/mod.rs about 598).
- **Wake pattern**: a worker holds `Arc<dyn Fn() + Send + Sync>` wrapping `ctx.clone().request_repaint()` (host.rs 224, 326; `McpHost::load(store, wake)` for the bridge). `egui::Context` is `Clone + Send`. Call wake after every channel send.
- **Channels**: `std::sync::mpsc` (`Receiver::try_recv` polled in the frame). `work_queue::Pending<T>` (src/service/work_queue.rs): `start(repaint, job)` runs on shared pool, `poll()`/`poll_or`, repaint on completion, panics are caught (`catch_unwind`) and surface as "ended without answer". Lanes: `WorkQueue` pools; `SNAPSHOTS` for work that waits on the user (Keychain prompt, file dialog).
- **Shared state**: `Arc<Mutex<T>>` with `crate::lock::lock`; tabs are `Arc<Mutex<TabContent>>` (src/app/tabs.rs: `TabContent::{Chart(ChartWorkspace), Portfolio, Pine(PineStudio), ...}`, `TabSlot{content}`). **Tool/HTTP/agent threads never lock a `TabSlot`/`ChartWorkspace`** (docs/agent-guides/mcp.md): they enqueue a `Request` and the app thread runs it. The `McpTabs` trait (host/mcp/mod.rs, impl in app/mcp.rs for `TabState`): `with_workspace(id, |ws| ...)`, `each_workspace(|ws, focused| ...)`, `find_in_pine_studios`.
- **Cancellation**: `Arc<AtomicBool>` checked between SSE lines/rounds/calls; dropping the UI-side `Run` sets it. A blocking bridge call must also honour it (poll `try_recv` + check flag), see 8.5.
- **Long jobs started from a frame**: dedicated named `std::thread` ("ai-assistant") rather than the shared pool.
- **Async only in src/mcp/**: one current-thread tokio runtime on thread `mcp-server` (axum/rmcp). Tokio features enabled: `rt, net, sync, macros, time`. `tokio::sync::oneshot::Receiver::blocking_recv()` is available (feature `sync`) and works from a plain thread, which is the cheapest way to await a bridge reply without a runtime.

### Rust port notes (7)
Co-pilot worker = one `std::thread` per request. It owns: provider, cancel flag, `mpsc::Sender<Event>`, wake closure, and a `CopilotToolHost` holding a `BridgeClient` clone (+ in-process identity). It must not hold `egui::Context` except via the wake closure. UI polls `rx.try_recv()` in the host's `begin_frame`.

---

## 8. MCP server: tools, bridge, confirmation, audit

### 8.1 Architecture (docs/architecture/mcp.md, docs/mcp-implementation.md 2376 lines, docs/agent-guides/mcp.md)
```
HTTP client (Claude Code etc.) -> axum/rmcp on thread "mcp-server" (current-thread tokio)
   -> bearer check (transport/auth.rs, limits.rs rate limits, seal.rs HMAC-sealed creds) -> ClientIdentity{id,name,peer,remote}
   -> DegenViewMcp::call_tool (mcp/tools.rs about 270): AuditGuard::begin; run_tool: required_permission(name) (fail closed) -> shared.allows(client, perm)
        -> tool handler (#[tool] in mcp/<domain>/tools.rs): parse+validate args -> self.bridge.call(&client, Permission, <Domain>Command::X, REQUEST_TIMEOUT=10s).await
   -> BridgeClient (mcp/bridge.rs): sync_channel<Request>(32) + wake(); awaits tokio oneshot with timeout (+5s grace once started)
APP THREAD each frame: DegenViewApp::tick_mcp (app/mcp.rs 147): begin_frame -> host.tick() + host.take_requests(8)
   -> Request::run(shared, ...) re-checks deadline/closed/generation/permission/origin -> run_gated: needs_approval? -> McpState::gate -> host::mcp::confirmation::gate_command
   -> run_mcp_command: match McpCommand{Chart,Alert,Pine,Paper,Portfolio,Watchlist,Replay,Snapshot} -> host::mcp::<domain>::run(command, &tabs, ctx) -> Result<McpReply, McpError>
```
Key types: `McpCommand` (bridge.rs 36), `McpReply` (one variant per result type), `McpError{NotFound,InvalidArgument,Conflict,Unsupported,CompilationFailed,PermissionDenied,ResourceLimit,Timeout,AppUnavailable,ConfirmationRequired(PendingInfo),ConfirmationDenied(String)}` with `code()` (SCREAMING_SNAKE) / `message()` / `details()`. Failures are returned to MCP clients as structured result `{"error":"INVALID_ARGUMENT","message":"..."}` with `isError` (tools.rs `failure()`).

### 8.2 Complete tool list (names from src/mcp/**/tools.rs; permission from `required_permission`, src/mcp/tools.rs 62-120)
58 tools, prefix `degenview_`. R = read-only. G = may raise CONFIRMATION_REQUIRED (the 10 in `confirm::GATED_TOOLS`).

Charts / workspaces (mcp/chart/tools.rs, control.rs, indicator/tools.rs):
- `list_workspaces` (R, charts.read) - id (string), title, chart count, timeframe, active.
- `list_charts{workspace_id}` (R, charts.read) - per chart: market, provider, timeframe, chart type, indicators, pine scripts, load state.
- `get_candles{workspace_id, chart_id, limit<=MAX_CANDLES, before?}` (R, charts.candles.read) - `CandlesResult{workspace_id, chart_id, instrument, timeframe, chart_type, columns:["time","open","high","low","close","volume"], bars: rows oldest-first, count, loaded_bars, range, summary{highest high, lowest low}, has_older_loaded, older_history_available}`; times ISO-8601 UTC; about 500 bars loaded (1500 after scroll-back); cut at replay position; forming bar flagged.
- `get_indicator_values` (R, charts.candles.read) RSI(14), EMA(any), Bollinger(20,2), Supertrend trend flips aligned to bars; `list_indicators` (R); `add_indicator` / `remove_indicator` (charts.indicators.write; indicators: volume, rsi, ema, bollinger, trend_flips).
- `get_session_stats` (R, charts.candles.read) - P(outcome|conditions) over the chart's days (gap fills, weekday effects; docs/session-stats.md).
- `get_chart_snapshot{workspace_id, chart_id, scale}` (R, charts.snapshot.read) - **PNG as an MCP image content block** (base64), exactly as drawn incl. indicators, drawings, alerts, axes; <=8 MiB; polled job (src/mcp/snapshot.rs: `SnapshotCommand::{Begin,Poll}`, host/mcp/snapshot.rs `SnapshotJobs`, poll every 100 ms up to 45 s). Gold for a vision-capable analysis step.
- `add_chart`, `set_timeframe`, `set_chart_type`, `remove_chart` (G), `get_replay`, `control_replay`.
- Drawings: `list_drawings{workspace_id, chart_id}` (R, drawings.read) -> `DrawingsResult{workspace_id, chart_id, drawings:[DrawingInfo{drawing_id:String, tool, anchors:[{time,price}](first 20), anchor_count, style:Option<DrawingStyleInfo>, text, locked, hidden, editable}], total, truncated, unreadable}` (types.rs 815-841); `add_drawings{workspace_id, chart_id, drawings:[NewDrawingArg]}` (drawings.write; 1..=25 per call; chart cap 500; **one undo step**); `update_drawing` (drawings.write; move/restyle/relabel/hide; refuses locked & non-editable tools); `delete_drawings{drawing_ids<=50}` (G, drawings.delete; all-or-none).
Markets (mcp/market/tools.rs): `search_symbols`, `get_quotes (<=50, wait_ms)`, `get_market_candles{source, symbol, timeframe, limit<=1000}` (candles of any market without a chart), `list/get/create/update/delete_watchlist` (delete G).
Pine (mcp/pine/tools.rs): `list_pine_scripts, get_pine_script, update_pine_script (draft, revision-checked), save_pine_script (G), compile_pine_script, get_pine_inputs, list_chart_pine_instances, get_pine_instance, get_pine_styles, get_pine_report (backtest metrics/trades/equity), list_pine_alerts, add_pine_script_to_chart, update_pine_instance, remove_pine_instance (G)`.
Alerts (mcp/alert/tools.rs): `list/create/update/pause/resume/delete_price_alert` (delete G; create/update use the same `PriceAlertDraft` rules as the UI sheet; an `AlertPrecondition` guards stale snapshots).
Paper trading (mcp/paper/tools.rs): `list_paper_accounts, get_paper_account, list_paper_fills, list_paper_trades` (R); `place/modify/cancel_paper_orders, close_paper_positions` (all G; `request_id` idempotency via `OrderMemory`). Portfolio (R): `list_portfolios, get_portfolio_holdings, list_portfolio_transactions`.

Parameter ids are **strings** (`parse_workspace_id`/`parse_chart_id`: "must be an id returned by degenview_list_workspaces"). Timeframes: "1m,15m,4h,1D,2W,3M,1Y" (`Timeframe::parse`, `TIMEFRAME_GRAMMAR`).

### 8.3 Permissions
`model::mcp::Permission` (src/model/mcp/mod.rs 19): 35 values: ChartsRead, ChartsCreate, ChartsIndicatorsWrite, ChartsPineInstancesWrite, ChartsCandlesRead, ChartsViewWrite, ChartsDelete, ChartsReplayWrite, ChartsSnapshotRead, DrawingsRead, DrawingsWrite, DrawingsDelete, Alerts{Read,Create,Edit,Pause,Delete}, PineScripts{List,Read,Write,Save}, Pine{Diagnostics,Inputs,Styles,Reports,Alerts}Read, MarketsRead, Watchlists{Read,Write,Delete}, Paper{Read,OrdersPlace,OrdersCancel,PositionsClose}, PortfolioRead. `McpShared::allows(client_id, perm)` = `effective(client).contains(perm)` (client perms intersect global perms); `PermissionSet::of(iter)`.

### 8.4 Confirmation system (src/mcp/confirm.rs 961 lines; host/mcp/confirmation.rs 916; ui/mcp/confirmation.rs)
- `trait Confirm { fn gate(&self)->Gate; fn plain_summary(&self)->Option<(String,String)> }` implemented per domain command enum with **exhaustive matches** (`Gate::{Free, Ask(tool), AskRemote(tool)}`). Drawings: add/update are **Free** (easy to see and undo); delete asks.
- Protocol (never blocks a worker): first call -> `McpError::ConfirmationRequired(PendingInfo{id, expires_in_secs, operation})` -> client JSON `{"error":"CONFIRMATION_REQUIRED","confirmation_id":"..","expires_in_seconds":120,"operation":"Delete 2 drawings ...","next_step":"Ask the user to approve it in DegenView, then repeat this exact call."}`; user clicks Allow/Deny in a dialog drawn by `McpQuestions::show(ctx)` (focused window; also a system notification via `announce_questions`); agent **repeats the exact same call**, which then runs once. Denied -> `CONFIRMATION_DENIED` (remembered 300 s so repeats are not re-asked).
- Constants: `PENDING_TTL 120 s`, `APPROVED_TTL 120 s`, `DENIED_TTL 300 s`, `MAX_PENDING_PER_CLIENT 8`, `MAX_PENDING_TOTAL 32`, `SUMMARY_LIMIT 140`. Approval is bound to client + the exact command (any argument change asks again) and consumed by the call. The summary shown to the user is built by the app from resolved targets (never from agent text); the client only gets `Summary::client_line`.
- `needs_approval(shared, client_id, remote_origin, command)`: remote credential asks for every change regardless of setting; local asks only `Gate::Ask` and only if `shared.require_confirmation()` (Settings switch, default on).

### 8.5 Audit (src/mcp/audit.rs 762; model/mcp/activity.rs 678; store/mcp/)
`AuditGuard::begin(shared, client, tool, request_id, args)` in `call_tool`, writes a row on `finish(outcome, code)` or as Cancelled on drop. Row = tool name (<=64 chars, id-safe), outcome, code, duration, request id (<=36), target ids from a fixed key list (`workspace_id, chart_id, instance_id, alert_id, script_id, watchlist_id, account_id, order_id, portfolio_id`, <=4), peer address. **Never** argument values, error messages, tokens or scripts. Bounded in-memory queue (2000) drained once a second by `McpHost::tick` into SQLite (1,000 rows kept; local-only in `sync::record::policy`). Viewed under Settings > MCP > Recent activity.

### 8.6 Can the co-pilot call these tools in-process?
Facts: (a) rmcp tool handlers take `Caller(client)` extracted from `RequestContext.extensions` -> `http::request::Parts` -> `ClientIdentity` (tools.rs 160-185) so they are **HTTP-request-shaped**; (b) the bridge path (`BridgeClient::call`) is `async` and uses `tokio::time::timeout`, but `Request`/`BridgeInbox` are plain `sync_channel`/oneshot; (c) `Request::run` requires the `client_id` to exist in `McpShared` (perm + origin checks) - a synthetic client added at runtime is overwritten whenever the host calls `shared.replace(...)` after a Settings change; (d) the bridge drains even if the HTTP server is stopped? `take_requests` reads the inbox independent of `server`, but `Request::run` compares `generation` (bumped when the server stops) - **verify**.

Options:
- **A (recommended): in-process blocking bridge.** Add `BridgeClient::call_blocking(identity, permission, command, timeout) -> Result<McpReply, McpError>` (copy `call`: build `Request`, `try_send`, `wake()`, then poll `oneshot::Receiver::try_recv()` every about 5-10 ms until deadline, also checking the agent's cancel flag; or `blocking_recv` with a watchdog thread). Add an **internal identity**: e.g. `Origin::Internal` / `ClientIdentity::copilot()` with id `"copilot"` whose permissions come from a new co-pilot permission setting (not the MCP client table), accepted by `allows`/`accepts_origin` via a dedicated branch so MCP settings changes cannot delete it. Then a `CopilotToolHost` maps tool name -> (`Permission`, parse fn producing `ChartCommand`/..., reply->JSON). Reuse: param structs in mcp/chart/tools.rs (`AddDrawingsParams`, `UpdateDrawingParams`, `DeleteDrawingsParams`, `GetCandlesParams`, all `Deserialize+JsonSchema`, `pub`), `NewDrawingArg::check()`, `StylePatch::check`, `parse_time`, `McpReply` result structs (all `Serialize`; serialize with `serde_json::to_string` and cap), and `required_permission` for the name->permission map. Gating, undo steps, limits and audit rows all stay identical because the command goes through `run_gated` (add `McpState::gate` client name "AI co-pilot"). Tool specs: generate from the same router (`DegenViewMcp::tool_router.list_all()` gives `rmcp::model::Tool{name, description, input_schema}` - expose a `pub fn tool_specs(allowed: &dyn Fn(Permission)->bool)` beside `list_tools`, tools.rs about 340`), then drop `with_standard_formats`-style noise as already done there. This yields zero duplication of descriptions/schemas.
- B: loopback MCP client: the app creates an internal token and talks HTTP+JSON-RPC to its own server. No code in tools.rs changes, but the server must be enabled, sealed credential state is touched, rate limits/audit apply as a remote peer, and image results come back base64 inside JSON. Rejected unless time-boxed.
- C: fabricate a `RequestContext` and `block_on` the rmcp router on a private current-thread runtime. Needs rmcp internals; **unverified**.

### 8.7 Existing gaps relevant to analysis/drawing (from docs/mcp-remaining-work.md 0, 4b)
- Not exposed: change a chart's symbol, price scale mode, scroll/zoom to a time, focus a chart, layouts; hide/show indicator; creating/pausing script alerts; on-demand backtest; percentage alerts; MCP resources.
- Drawing tools beyond the 11 are listed read-only (`editable:false`), notably channels, other Fibonacci/Gann tools, pitchfork, patterns, Elliott waves, circles/ellipse/polyline/path, brush, note, price label. Fib retracement uses default levels (not settable). New drawings take tool built-in default style, not the user's templates.
- No swing/pivot, support/resistance, volatility, trend-structure helper tool; "the agent works those out from the bars". (OpenChart's co-pilot has these; they are port targets.)
- Candle history limited to what the chart holds (about 500, about 1500 after one older page); `get_market_candles` <=1000 newest bars, no time-range fetch.
- Replay/paper/portfolio write tools are gated; keep paper/portfolio **out** of the co-pilot toolset unless asked.

---

## 9. Drawings: model and how to add/modify them programmatically

### 9.1 Data model (src/model/drawings/*.rs; docs/drawing-tools.md 439 lines, annotation-tools.md 236, fibonacci-gann-tools.md, pattern-tools.md, forecast-tools.md; docs/agent-guides/charts.md)
```rust
pub struct Anchor { pub time_ms: i64, pub price: f64 }          // data-space point (survives zoom/scroll/timeframe)
pub enum Drawing {                                               // serde externally tagged; stored per market
    Brush  { id:u64, points:Vec<Anchor>, width:f32, locked, style:DrawingStyle, hidden, visibility, label },
    Ruler  { id:u64, a:Anchor, b:Anchor },                       // transient, never saved/undone
    Shape  { id:u64, geometry:Geometry, style:DrawingStyle, text:String, locked, hidden, visibility:Visibility, label:Label },
    #[serde(skip)] Unreadable(serde_json::Value),               // newer-format rows kept & written back verbatim
}
pub enum Geometry { // 48 variants, snake_case
  TrendLine{a,b} Ray{a,b} ExtendedLine{a,b} InfoLine TrendAngle HorizontalLine{..} HorizontalRay VerticalLine Crossline
  Rectangle{a,b} RotatedRectangle{a,b,width} Circle{center,edge} Ellipse{a,b} Triangle{points:[Anchor;3]} Arc Curve DoubleCurve Polyline{points,closed} Path Highlighter
  Arrow{a,b} ArrowMarker ArrowMark{at,direction} ParallelChannel Regression FlatChannel DisjointChannel Pitchfork
  Fib{..} Gann{..} Pattern Wave Cycle Position Forecast Bars(BarsPattern) Ghost Sector Vwap FixedProfile AnchoredProfile Measure
  Annotation Leader Signpost Table(TableData) Image(ImageData) Card ... }
pub struct DrawingStyle { stroke:StrokeStyle{color:Rgba,width,dash..}, fill:FillStyle, text:TextStyle, extend_left, extend_right, middle_line,
                          head_start, head_end, middle_point, price_labels, stats, pitchfork_levels, channel_levels, regression, pattern, ... }  // #[serde(default)], Copy
pub type Rgba = [u8;4];  const TREND_LINE_COLOR=[10,132,255,255]; MAX_STROKE_WIDTH=60.0; MAX_TEXT_CHARS=500; MAX_POINTS=5000
pub enum model::Tool { Cursor, TrendLine, FibRetracement, ... about 113 variants } ; Tool::default_style() ; Drawing::build(tool,id,&[Anchor],style) -> Option<Drawing>; Drawing::from_anchors/sample/from_geometry
pub enum DrawingCommand { Add(Drawing), Replace{id,drawing}, Style{id,drawing} /*merges consecutive restyles*/, Remove(u64), Reorder{id,step:i32} }
pub fn apply_commands(&mut Vec<Drawing>, Vec<DrawingCommand>) -> bool   // true => counts as one undo step
```
Per-market storage: `MarketDrawings { sets: BTreeMap<String /*InstrumentId::key()*/, Vec<Drawing>> }` (market.rs); serialises as one flat array with each drawing's body naming its market (rows without a market are dropped on read); `Chart::drawings` = the shown market's set, `Chart::parked_drawings` the others (workspace/chart/drawing_sets.rs: `drawing_market()`, `stored_drawings()`, `set_stored_drawings()`, `file_drawings(from)` on symbol change; rulers excluded from storage). Ids: u64 per chart, `Chart::next_drawing_id`, `data::next_free_id` (max(stored_id)+1). Format versioning: `DRAWING_FORMAT = 3`, `"since": N` rule for new fields (an older build treats the drawing as Unreadable instead of stripping the field and syncing it back) - see `lenient` decoding at mod.rs about 1759; iCloud sync of layouts carries drawings.

### 9.2 Applying changes (UI thread only)
- Chart workspace entry points: `ChartWorkspace::apply_planned_drawings(chart_id, Vec<DrawingCommand>, next_free_id)` (src/workspace/drawing/mod.rs 138) bumps `chart.next_drawing_id` then `apply_drawing_commands(chart_id, commands)` which runs `apply_commands` against the undo stack (workspace/undo.rs): **the whole batch is one undo step** and is saved like any edit. Only market charts (`chart.is_market()`) accept drawings.
- MCP path (the proven programmatic route): `host::mcp::chart::add_drawings(workspace, chart_id, &[NewDrawing])` (host/mcp/chart.rs 399): `data = chart_data(workspace, chart_id)` -> `next_free_id` -> `data::plan_add(existing, candles, first_id, specs)` (resolves each `AnchorSpec` to an `Anchor` via `resolve_anchor`: time snaps to the **open time of the bar it falls in** (outside loaded candles kept as given, so lines can extend into the future), `price_from: open|high|low|close` reads that bar; price must be finite and > 0) -> `Drawing::build(tool, id, points, tool.default_style() + StylePatch)` -> `DrawingCommand::Add` x N -> `apply_planned_drawings` -> `drawings_changed(...)` returns the new drawings as `DrawingInfo`. `edit_drawing` -> `plan_edit` (refuses locked, unknown id, non-editable tools; moves `a`/`b`, restyles via `DrawingCommand::Style`, sets hidden/text); `remove_drawings` -> `plan_remove` (all-or-none; ids by `stored_id` so unreadable rows can be deleted).
- Limits (mcp/chart/drawings.rs 22-31): 25 drawings per add, 500 per chart, 50 deletes per call, time <= end of year 9999, text <= 500 chars, width 0.5..60, colours `#RRGGBB` / `#RRGGBBAA` (rectangle fill without alpha => alpha 51).
- The 11 creatable tools (`McpDrawingTool`, drawings.rs 33-170): `trend_line, rectangle, ray, extended_line, arrow, fib_retracement` (two points a,b), `horizontal_line, horizontal_ray, vertical_line, crossline, text` (one point a; text needs `text`). Style knobs: `color, width, dash(solid|dashed|dotted), extend_left/right (trend_line & rectangle only), fill_color (rectangle), text (rectangle label / text label)`. `check_patch` refuses a knob a tool does not take.
- JSON the model sends (shape from `NewDrawingArg` + `AnchorArg`, deny_unknown_fields):
```json
{"workspace_id":"3","chart_id":"12","drawings":[
  {"tool":"horizontal_line","a":{"time":"2026-11-20T00:00:00Z","price":98250.5},"color":"#FF9500","width":1.5,"dash":"dashed","text":null},
  {"tool":"trend_line","a":{"time":"2026-11-02T00:00:00Z","price_from":"low"},"b":{"time":"2026-11-18T00:00:00Z","price_from":"low"},"extend_right":true,"color":"#34C759"},
  {"tool":"rectangle","a":{"time":1763500800000,"price":99000},"b":{"time":1763760000000,"price":97500},"fill_color":"#FF3B3066","text":"Supply zone"}]}
```
  Result: `DrawingsChangeResult{workspace_id, chart_id, status: added|updated|removed.., drawing_ids:[..], drawings:[DrawingInfo..], total_drawings}` (types.rs 843+).
- Reading: `data::drawings_result(workspace_id, chart_id, drawings)` names tools in snake_case (app's `Tool` names, e.g. `fib_retracement`, `brush`), first 20 anchors, `editable` flag (= tool in `McpDrawingTool::ALL` and not locked), counts `unreadable`. Every pattern/wave/cycle/forecast/volume/measurement/Fib/Gann/text-note tool is **listed by name read-only** (tests data.rs 1198-1320).
- **Not supported by MCP and thus by a naive port**: pitchfork, channels, other Fib/Gann tools, Elliott waves/patterns, positions (long/short with stop/target), forecast, volume profile, notes/callouts/price labels, brush, polyline, circle/ellipse/triangle. `Drawing::build`/`Geometry::from_anchors` (mod.rs 1032) already construct most of them from anchor lists, so extending `McpDrawingTool` + `McpDrawingTool::points()` + `data::plan_add` is mostly mapping work; per-tool settings (levels, angles) live in `DrawingStyle`.

### 9.3 Rust port notes (drawings)
- **Do not** write drawings from the agent thread. Produce `NewDrawing` values (pure) on the agent thread and send them through the bridge exactly like MCP (`ChartCommand::AddDrawings{workspace_id, chart_id, drawings}`). Undo (Ctrl+Z) then works for free.
- For a **proposal / preview** UX (Manual mode): keep `Vec<NewDrawing>` (or already-resolved `Drawing`s with temp negative-looking ids) in the co-pilot state, render them as ghost overlays through an overlay hook (look at `Geometry::Ghost` and `Drawing::preview`/`Geometry::preview(tool, anchors)` mod.rs 780, used while the user places a tool) and apply on "Accept" via the same command. "Auto" mode = add immediately (it is one undo step) - the MCP gate already treats add/update as Free and delete as Ask.
- Tag AI drawings so the user can find/remove them: `Drawing::Shape.label: Label` (name + folder, `model/drawings/label.rs`, format 3) can hold e.g. name "AI: resistance" and a folder "AI co-pilot"; `model/drawings/folders.rs` exists. Setting a label bumps that drawing to `format 3` (older builds keep them readable). This is cheaper than extending `Drawing`.
- Anchor discipline for the model: tell it to copy times from `get_candles` rows and prefer `price_from` for swing highs/lows; reject future times >N bars away in the tool layer if desired.
- Colour semantic: theme colours via `ui::theme`; model sends hex strings; `mcp::types::parse_color` parses them.

---

## 10. Persistence

- `store::Store` (SQLite via rusqlite bundled; src/store/mod.rs): `setting<T>(key)`, `set_setting(key,&T)`, `setting_strict`, `remove_setting`; documents tables (`documents`, `replace_documents`); data dir `store::data_dir()`, cache `cache_dir()` (override `DEGENVIEW_CACHE_DIR`). Frame-loop rule: no queries beyond cheap change checks; cache with `store::frame_cache` / run on worker.
- Pine assistant history: local setting `ai.history` (pine_studio/ai/history.rs, 413 lines): per script; caps 30 conversations by last use, 40 turns each, 40k chars/turn, 120k/conversation, 1M total; oldest turns dropped first, never starts with a reply; read-modify-write against the store; deleted script removes its conversation; "Clear saved conversations" in Settings; stores text only (no proposals, review, mode, tool trail). **Never syncs** (policy test). Good template for `copilot.history` keyed by chart/market.
- `ai.prefs` local; drawings per market inside the layout JSON (layouts sync via iCloud; `docs/icloud-sync.md`, `docs/agent-guides/storage.md`). New SQLite tables need schema/migration + sync policy decisions; prefer `setting` keys.
- `sync::record::policy::setting_policy(key)` must classify every new key (Local vs Synced) - a test enforces it.
- Layout/session state for pane visibility: `library/prefs.rs` pattern (`ai_open`, `ai_height`) for Pine; for charts see `watchlist_pane`/`PineLogsPane` prefs key `pineLogs.prefs`.

---

## 11. Where new code should go (layer-correct map)

| New piece | Location | Reuses / mirrors |
| --- | --- | --- |
| Anthropic OAuth (PKCE, token exchange, refresh) | `src/service/llm/oauth.rs` (+ `src/service/llm/mod.rs` `Credential`) | `FollowingAgent`, `sha2`, `getrandom`; `model::encoding` (add url-safe b64) |
| Token storage | `src/service/keychain/ai_keys.rs` (new account `anthropic-oauth-v1`) | `CachedSecret`, `KeyBackend` |
| Image blocks, usage, caching in client | `src/service/llm/{mod,anthropic}.rs` | existing decoders, `MockProvider` |
| Agent loop (generic over ToolHost) | `src/service/llm/agent.rs` or `src/copilot/agent.rs` | `pine_studio/ai/agent.rs` |
| Tool host + tool registry (chart read/draw/analysis tools) | `src/copilot/tools/{mod,chart,drawings,analysis}.rs` (new domain dir) | `mcp::chart::tools` param structs, `McpReply` |
| Blocking bridge call + internal identity | `src/mcp/bridge.rs` (+ `src/mcp/state.rs`) | `BridgeClient::call` |
| Analysis helpers (swings, S/R, volatility, trend) | `src/model/analysis/*.rs` (pure, tested) invoked from `host/mcp/chart.rs` on the UI thread over `Kline`s, or on the agent thread over a candles copy | `model::indicators`, `model::session_stats`, `model::pattern` |
| App-thread executor for new commands | `src/host/mcp/chart.rs` (or `host/copilot/`) | `run` match arms, exhaustive `Confirm::gate` |
| Conversation state, prefs, history (pure) | `src/model/copilot/{mod,prefs,history}.rs` | `AiPrefs`, `history.rs` |
| Request lifecycle host | `src/host/copilot/mod.rs` | `pine_studio/ai/{host,mod}.rs` |
| Panel UI | `src/ui/copilot/*.rs` | `panel.rs`, `kit::{markdown_view,error_notice,split,segmented,sheet_button}` |
| Dock integration | `src/workspace/copilot.rs` + toggle in `workspace/toolbar.rs` + `egui::Panel::right` in `ChartWorkspace::show` | `watchlist.rs`, `workspace/pine/logs/mod.rs` |
| Settings page extension (sign-in, usage) | `src/ui/settings/ai.rs` | existing page |
| Docs | `docs/ai-assistant.md` update, new `docs/copilot.md`, `AGENTS.md` table row | repo rule: every feature has a doc row |

Remember `layout_tests.rs`: a new top-level module (`copilot`) needs an entry in the layering rules and in docs/architecture/modules.md; if unsure, put non-UI parts under `service/llm/` and `host/copilot/`, and UI under `ui/copilot/`, and avoid a new top-level dir.

---

## 12. End-to-end sequence for the co-pilot (proposed, built from existing parts)

1. User opens the AI pane on a chart tab (toolbar sparkle button -> `Panel::right(("copilot", ws_id))`).
2. Type "Analyse support/resistance and mark the key levels". Send:
   - UI thread: `is_configured` check; build `ChatRequest{system: copilot_prompt(chart_context), messages: history + user, tools: toolhost.specs(), max_tokens}`; spawn thread; wake closure; (credential/refresh resolved on the worker).
3. Worker: round 1 -> model calls `degenview_list_workspaces`/`list_charts` (or the host pre-injects the focused chart ids in the system prompt to save a round), `get_candles(limit 300)`, `get_indicator_values`, optionally `get_chart_snapshot` (PNG to vision).
   Each tool: `call_blocking` -> app thread frame -> reply JSON (capped) -> `ToolResult` (+ image block).
4. Round N: model calls `add_drawings` with levels (<=25) -> app thread applies as one undo step; reply lists new ids. UI shows `tool_step` rows "Drew 4 drawings".
5. Final text streamed (markdown); `Done` -> history saved; panel shows "Undo" hint; if a gated call (delete) returned CONFIRMATION_REQUIRED the panel shows an inline approval card (and the global dialog also appears) and the agent is told to repeat only if approved.
6. Stop button: drop `Run` -> cancel flag -> loop ends; drawings already made stay (they are real, undoable).

Edge cases to carry over: tools refused by server (400/404/422) -> retry once without tools; `MaxTokens` drops tool calls; repeat guard; malformed args become error results; tool name not allowed in mode -> error result; user edits chart during request (drawings use time/price so remain valid; check `chart_id` still exists -> `NOT_FOUND` error result); replay active (candles cut at replay position - tell the model); chart type Renko/HA (candles are the market's own bars); loaded history about 500 bars only.

---

## 13. Suggested tool surface for the port (mapping onto what exists)

Read (reuse as-is via bridge): list_workspaces, list_charts, get_candles, get_indicator_values, get_session_stats, get_chart_snapshot, list_drawings, get_market_candles, get_quotes, search_symbols, list_pine_scripts/get_pine_report (optional), list_price_alerts.
Write (reuse): add_drawings, update_drawing, delete_drawings (gated), add_indicator/remove_indicator, set_timeframe, create_price_alert (alerts.create).
**New (to build):** `get_swings` (pivot highs/lows with lookback), `get_levels` (S/R clusters), `get_volatility` (ATR/ranges), `get_trend`, `list_my_drawings` filtered by label folder, `clear_ai_drawings`, richer `add_drawings` tools (fib extension, channel, pitchfork, long/short position, elliott/pattern), `set_symbol`, `scroll_to`. Mirror whatever OpenChart's co-pilot tools do (see OpenChart notes) but keep degenview's validate-then-bridge pattern: pure arg structs (`Deserialize+JsonSchema`), `Permission` per tool, `Confirm::gate` arm, `host::mcp::<domain>::run` arm, row in `the_tool_list_and_its_permissions_are_pinned` (docs/agent-guides/mcp.md "Adding a tool" steps 1-5; both `match`es are exhaustive so omissions do not compile).

Tool-result size discipline (Pine tools cap 8,000 chars; MCP candle replies can be tens of KB): compact rows (already column-based), summarise old rounds, set `limit` defaults (e.g. 200), and keep images to one per turn.

---

## 14. Gap table: capability | exists in degenview (file) | missing

| Capability | Exists in degenview (file) | Missing for the port |
| --- | --- | --- |
| LLM HTTP client, streaming SSE | `src/service/llm/{mod,sse,anthropic,openai}.rs` (blocking ureq, proxy-aware, no redirects, key scrubbing) | usage/token parsing, prompt caching, extended thinking |
| Tool use (function calling) | `service/llm/mod.rs` `ToolSpec/ToolCall/ToolResult/TurnReply/Stop`, both wire formats, malformed-args handling, MockProvider | image content in messages/tool results (vision) |
| Anthropic API-key auth | `anthropic.rs headers()` (`x-api-key`) + `keychain/ai_keys.rs` + Settings page `ui/settings/ai.rs` | **Subscription OAuth (PKCE, Bearer, refresh, sign-in UI, token store, beta header)**; policy text in docs/ai-assistant.md forbids it |
| Secure secret storage (Win/mac/Linux) | `service/keychain/*` (Windows Credential Manager, Keychain, Secret Service), `CachedSecret` | OAuth token bundle item + refresh locking |
| Agent loop with tools, caps, repeat guard, cancel, tool-refusal fallback | `pine_studio/ai/agent.rs` | decouple from Pine `ToolBox`; ToolHost trait; approval-aware outcome; longer round budget; context compaction |
| AI chat panel UI (transcript, markdown, tool trail, composer, errors, model menu, plan card) | `pine_studio/ai/panel.rs`, `ui/kit/{markdown_view,error_notice,split,...}` | chart-workspace docking (`egui::Panel::right`), per-chart state, drawing proposal card, approval card, usage bar |
| Conversation persistence | `pine_studio/ai/history.rs` (`ai.history` setting, capped, never syncs) | chart/market-keyed `copilot.history`, policy entry |
| Prefs (provider/model/auto) | `service/llm/prefs.rs` (`ai.prefs`) | co-pilot specific prefs (mode, auto-draw, permissions) |
| Background -> egui plumbing | `Assistant::start_agent` + mpsc + wake closure; `service/work_queue::Pending` | reuse |
| MCP tools that read charts | `mcp/chart/tools.rs, indicator/tools.rs, session_stats, snapshot.rs, market/tools.rs` | in-process caller; swing/level/volatility helpers; deeper history |
| MCP tools that modify drawings | `mcp/chart/{tools,drawings,data}.rs` + `host/mcp/chart.rs` (add/update/delete; 11 tool kinds; undoable) | the other about 100 tools (channels, pitchfork, fib ext, position, patterns, waves); custom Fib levels; labels/folders for AI drawings; ghost preview |
| Permissions | `model/mcp::Permission` (35), `mcp/tools.rs required_permission`, sealed creds | internal co-pilot identity not tied to external client table |
| Confirmation | `mcp/confirm.rs`, `host/mcp/confirmation.rs`, `ui/mcp/confirmation.rs` | in-panel approval card + auto re-issue after approval |
| Audit log | `mcp/audit.rs`, `model/mcp/activity.rs`, store/mcp | tag rows as co-pilot origin (rows never keep args) |
| Chart snapshot (PNG) | `mcp/snapshot.rs`, `host/mcp/snapshot.rs`, `model/chart/snapshot` | feeding it to the model as an image block |
| Drawing model + undo | `model/drawings/*`, `workspace/drawing/mod.rs apply_planned_drawings`, `workspace/undo.rs`, `MarketDrawings` | nothing structural; extend tool coverage |
| Threading rules | docs/agent-guides/core.md, mcp.md | dedicated co-pilot thread; blocking bridge call |
| Test doubles | `MockProvider`, `MemoryBackend`, `gated_backend`, gallery rigs | co-pilot scenario tests, gallery scenes |
| Docs / repo gates | AGENTS.md table, `docs/ai-assistant.md`, `layout_tests.rs`, `cargo deny` | doc updates; layout-test entries; any new crate review |
