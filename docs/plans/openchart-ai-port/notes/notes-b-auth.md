# OpenChart: Anthropic subscription / API-key authentication and request path

Research notes for porting to degenview (Rust). Read-only study of C:/Backup/CoDiNG/Trading/openchart.
Line numbers refer to the repo at the time of reading (git HEAD fa723a9 plus working-tree edits).

## 0. Executive summary (the five facts that matter)

1. OpenChart does NOT implement Anthropic OAuth, PKCE, token refresh or API-key handling for Claude at all. There is no
   api.anthropic.com HTTP client for the "claude-code" provider. The subscription is used by spawning the official
   Claude Code CLI binary (claude / claude.exe) through the official @anthropic-ai/claude-agent-sdk (TypeScript), which
   itself spawns the CLI with --input-format stream-json / --output-format stream-json and speaks NDJSON over stdin/stdout.
   Grep for pkce, code_challenge, refresh_token, anthropic-beta, CLAUDE_CODE_OAUTH, .credentials.json across server/, app/src,
   common/, platform/ finds nothing relevant. Credentials stay in the CLI's own store (CLAUDE_CONFIG_DIR / ~/.claude, OS keychain).
2. Login = run "<managed claude> auth login" as a child process with piped stdin/stdout; the UI shows its output (which contains the
   browser URL), the user finishes in the browser and pastes an "Auth Code" which the app writes to the child's stdin.
   "Logged in" detection = run "<claude> auth status --json" (exit 1 + JSON body {"loggedIn":false} when logged out).
3. The app's tools (chart drawing tools, indicator tools, data tools, etc.) are exposed to Claude as ONE in-process MCP server
   named "openchart" using the SDK's SDK-MCP mechanism: no port, no HTTP. MCP JSON-RPC messages are tunnelled inside the stream-json
   control channel as control_request{subtype:"mcp_message"}. The CLI passes the model's tool_use id in the MCP request _meta
   ("claudecode/toolUseId"). In Rust there is no SDK, so you must either re-implement that tunnel (small) or point the CLI at an
   MCP server over HTTP via --mcp-config (degenview already has an rmcp streamable-HTTP server).
4. Plan quota ("5-hour", "weekly", per-model buckets, extra-usage spend) comes from an experimental control request on a CLI
   process that never receives a user message (control_request subtype "get_usage"); rate-limit events also arrive in-stream as
   type:"rate_limit_event". Models come from the control request "initialize" response's models / SDK supportedModels().
5. Terms of use: the code uses the subscription only through the unmodified, app-pinned, checksum-verified official Claude Code
   binary, downloaded from npm (@anthropic-ai/claude-agent-sdk-<platform>-<arch> tarballs). It never reads, copies or transmits OAuth tokens.
   See section 12 for the factual statement. A Rust port that talks to api.anthropic.com with a subscription OAuth token directly
   would be a different (and, by Anthropic's published consumer terms, not permitted) thing; the recommended design is to spawn the CLI.

---

## 1. Architecture map (who owns what)

Layered, with strict import rules (architecture.test.ts):

- common/models/src/providers/claude-code/adapter/*  : "owned Claude Agent SDK adapter". Implements the AI-SDK LanguageModelV4 over
  one SDK query() per request. Imports only provider-protocol, continuation, generate and utils.
- common/models/src/providers/claude-code/binding.ts : product policy. Exposes a NativeProvider object { id, sdkKey, createModelProvider,
  requestOptions, normalizeMessages }. Discovery, quota translation, permission mapping, tier table (tiers.ts).
- common/models/src/{model-provider.ts, native-provider.ts, model-tiers.ts, provider-quota.ts, provider-permission.ts, provider-tools.ts, provider-protocol.ts, protocol.md}
  : provider-agnostic contracts. Root never imports providers/.
- common/models/src/providers/executable.ts : hasExecutable(absPath) - only checks the host-supplied absolute path; NEVER searches PATH.
- server/models/ : registry (model-registry.ts), service (models.ts), settings schema (config.ts), tRPC router (router.ts),
  onboarding/ (manifest.ts, installation.ts, onboarding.ts, setup-job.ts, setup-state.ts): download/verify/install the CLI and run login.
- server/agent/llm/llm.ts : builds the ProviderTools map from the agent's tool definitions and calls provider.requestOptions({...}) per request (lines ~250-393).
- app/src/app/routes/settings/native-provider.tsx (+ provider-quota.tsx), app/src/app/trellis/workflows/starter/connect-agents-page.tsx,
  app/src/lib/agent/queries.ts : UI for install / sign in / auth-code paste / quota meters.
- platform/desktop/src/server-options.ts:41: models: { installOnStartup: true }. server/runtime.ts:120: runtimeDirectory = <root>/model-providers.

Not involved in Anthropic auth (checked): server/access/credential/* (JWE-encrypted DB storage for integration credentials:
TradingView, OpenChart cloud/Clerk), server/access/integration/* (OAuth for those integrations), server/config/provider.ts (settings.json
reader/atomic writer). None of them handle an Anthropic secret. model-tiers.ts has MODEL_PROVIDER_IDS = [codex, claude-code, antigravity, grok];
there is no "anthropic API key" provider in the current tree (llm.ts:534 only special-cases model.providerID === "anthropic" for a User-Agent header
on a generic API path that is not wired to a provider in MODEL_PROVIDER_IDS).

Consequence for the user's question "API keys": OpenChart has no API-key path of its own. The CLI itself honors ANTHROPIC_API_KEY (and Bedrock/Vertex env),
because the adapter forwards env vars starting with ANTHROPIC_ / CLAUDE_ / AWS_ / GOOGLE_ (section 5.1). When the CLI is API-key authenticated the usage read
returns rate_limits_available:false and the binding maps it to quota status "not_applicable". In degenview the API-key path already exists
(src/service/llm/anthropic.rs) and should stay separate (section 13).

---

## 2. Installation of the Claude Code binary (managed runtime)

### 2.1 Manifest (server/models/onboarding/manifest.ts, lines 1-134)

~~~ts
interface RuntimeArtifact { version: string; url: string; integrity: string /* "sha512-<base64>" */;
  layout: "npm" | "flat"; executable: string; compression?: "brotli" }
PROVIDER_MANIFEST["claude-code"]["win32-x64"] = {
  version: "2.1.284",
  url: "https://registry.npmjs.org/@anthropic-ai/claude-agent-sdk-win32-x64/-/claude-agent-sdk-win32-x64-0.3.284.tgz",
  integrity: "sha512-VGaFRDCOPloj5IjvJTyy5JsSl9sE2HR3W+A6f/cjgh23/7Y5vK7/ka+1JQD+AkoGO9tbHqP2O6god3IBrLvOaw==",
  layout: "npm", executable: "claude.exe" }
~~~

Platforms pinned: darwin-arm64, darwin-x64, linux-arm64, linux-x64, win32-arm64, win32-x64 (key = "<process.platform>-<process.arch>").
Executable name: "claude" (unix) or "claude.exe" (win32), at the tarball root after stripping "package/". The npm package version (0.3.284) is the
Agent SDK package; the CLI version it embeds is 2.1.284 (the manifest "version" is what "--version" must print). Rule in onboarding/AGENTS.md:
"update both Claude SDK package dependencies with its native artifact version" (SDK JS package and native tarball must move together; the SDK JS
speaks a protocol version-matched to the CLI).

### 2.2 Install algorithm (server/models/onboarding/installation.ts, lines 71-239)

1. Target dir: <runtimeDirectory>/<providerID>/<platform>/<sha256(JSON.stringify(artifact))>/ ; "completed" marker file ".installed" containing the identity.
2. installed() = marker exists AND executable exists.
3. install(): mkdir parent; mkdtemp ".download-XXXX"; fetch(url) (Node fetch) streamed to runtime.tgz; abort > 512 MiB;
   hash sha512 while streaming; compare "sha512-"+base64(digest) with artifact.integrity, else error "Provider download checksum did not match the app manifest."
4. Validate the whole tar before extracting (tar.t strict): reject entries not starting with "package/" (npm layout), absolute paths, ".." segments,
   backslashes, ":" , non File/Directory types (no symlinks/hardlinks), cumulative size > 2 GiB.
5. Extract with strip=1 into temp/payload, chmod 0755 the binary.
6. Run "<binary> --version" (10 s timeout, maxBuffer 16 KiB, env + DISABLE_AUTOUPDATER=1) and require regex /\d+\.\d+\.\d+\S*/ first match === artifact.version.
7. Write ".installed", atomically rename payload -> root (if root exists but is incomplete, delete it first; if rename races and another install completed, accept).
8. Never runs npm, never calls the CLI's own updater, never resolves PATH or a Desktop-bundled CLI. Old completed versions are left in place.
9. Startup: platform/desktop sets installOnStartup:true; makeProviderSetup forks install jobs for every provider that is not installed (even disabled ones),
   non-blocking. Job state is in memory only: {status: idle|running|succeeded|failed|cancelled, id: uuid, action: "install"|"login", output: string (last 32 KiB, ANSI stripped)}.
   Job deadline: 15 minutes (runSetupJob, setup-job.ts:44-57).

### 2.3 Rust port notes (install)
- Crates: ureq 3 (already in degenview) or reqwest for the download; sha2 + base64 for SRI; flate2 + tar for .tgz; semver not needed (regex on --version).
- Where: new module e.g. src/service/llm/claude_code/install.rs. Keep the pin table in a const array (url, sha512 base64, executable name). Store under the app data dir
  <data>/model-providers/claude-code/<platform>/<hash>/.
- Alternative: let the user point at an existing "claude" (ClaudeCodeSettings.executable_path) - much less code, but then you cannot guarantee version/protocol match.
  A reasonable MVP: setting "Path to claude executable", validate by running "<path> --version" and "<path> auth status --json".
- Validate tar entries manually (tar crate: entry.path(), reject absolute/..; only EntryType::Regular/Directory).

---

## 3. Login flow and logged-in detection

### 3.1 Detection (adapter/provider.ts lines 45-67)

~~~
spawn: <claude> auth status --json     (env = sanitized env, timeout 10 s)
stdout (exit 0):   {"loggedIn": true, ...other fields ignored}
stdout (exit 1):   {"loggedIn": false, ...}          // logged out is exit code 1 WITH a JSON body
any other failure (spawn error, timeout, exit != 0/1, unparsable JSON) -> reject (NOT treated as logged out)
~~~
Only {loggedIn: boolean} is parsed (zod). Both the success and exit-1 bodies are parsed; exit 1 with loggedIn:true or an unparsable body is rethrown.

### 3.2 Discovery state machine (binding.ts 208-243, model-provider.ts 165-198)

~~~
discover():
  if !hasExecutable(path)                 -> {status:"not_installed"}
  native = provider.discoverModels()      // internally: isLoggedIn() then control read supportedModels()
  if native === undefined                 -> {status:"authentication_required", login:{executable, args:["auth","login"]}}
  else                                    -> {status:"ready", provider:{id:"claude-code", name:"Claude Code", models: classifyModels(tiers, enriched)}}
~~~
Results are cached by the registry per provider for 1 hour on success, 0 on failure (model-registry.ts:91-94). After install/login the binding is disposed and recreated
and the cache entry invalidated (refreshProvider, model-registry.ts:96-104), then discovery is re-run ("Recheck auth after both install and login", models.ts:227).

### 3.3 Login job (setup-job.ts 59-85; onboarding.ts 93-149; router.ts)

- UI calls tRPC models.startSetup({providerID:"claude-code", action:"login"}). Server first re-discovers; if status != authentication_required -> error "Sign-in is no longer required. Check the provider again.".
- Spawns: ChildProcess.make(executable, ["auth","login"], { extendEnv: true, env: { DISABLE_AUTOUPDATER: "1" }, stdin: Stream.fromQueue(job.input), forceKillAfter: "2 seconds" }).
  Note extendEnv:true here (full host env + CLAUDE_CONFIG_DIR etc.), unlike the runtime env allowlist.
- stdout+stderr are merged ("process.all"), decoded as text, appended to job.state.output (ANSI-stripped via stripVTControlCharacters, trimmed to last 32768 chars).
- The CLI prints an authorization URL and opens the browser itself. The UI text: "Complete sign-in in your browser. Keep this operation running."
  and offers an input labelled "Auth Code" (native-provider.tsx 283-311). On submit -> models.writeSetup({providerID,id,text}) (max 4096 chars) -> server writes text+"\n" to the child's stdin (queue capacity 16).
  (This is the Claude Code "paste the code from the browser" fallback of claude auth login.)
- Exit code != 0 -> SetupFailed("Sign-in exited with code N."). Success (0) -> status "succeeded", then refresh(providerID) (dispose binding, drop cache, re-discover) and publish models.changed.
- Cancel: models.cancelSetup interrupts the fiber (process killed, SIGKILL after 2 s), then refresh.
- UI polling: queries.ts:106-138: setupState refetchInterval while running (5000 ms for the card). "Check again" calls models.refresh.
- Security: RPC accepts provider+action only (never a command line); input is the only thing that can reach stdin; output is bounded and never persisted or logged.

### 3.4 Where credentials live
Entirely inside the CLI: ~/.claude / %USERPROFILE%\.claude (or CLAUDE_CONFIG_DIR), plus the OS credential store the CLI chooses. OpenChart never reads or copies them
("Credentials stay with the native CLI and inherited HOME/CODEX_HOME/CLAUDE_CONFIG_DIR. Never log tokens." - onboarding/AGENTS.md). The system init message reports
"apiKeySource": "ANTHROPIC_API_KEY" | "apiKeyHelper" | "/login managed key" | "none" ("none" = claude.ai OAuth login, which is the subscription case).

### 3.5 Rust port notes (login)
- tokio::process::Command::new(exe).args(["auth","login"]).stdin(Stdio::piped()).stdout(piped).stderr(piped).kill_on_drop(true). Merge stdout/stderr lines into a bounded ring (32 KiB), strip ANSI (strip-ansi-escapes crate or a small regex).
- egui: a "Sign in" button -> spawn job; show output in a scroll area (turn URLs into hyperlinks via ui.hyperlink, only http(s)); a TextEdit "Auth Code" + Send writing to ChildStdin (line + "\n"); Cancel kills the child.
- Add tokio feature "process" and "io-util" (degenview Cargo.toml currently has tokio features rt, net, sync, macros, time only; "process" + "io-util" + "io-std" needed). Alternatively use std::process with threads (degenview's LlmProvider is blocking, ureq-based, so std::process::Command + std::thread + std::sync::mpsc fits the existing style better).
- Status check: Command::new(exe).args(["auth","status","--json"]) -> parse {"loggedIn":bool}; treat exit code 1 + valid JSON as "logged out". Use a 10 s timeout (wait_timeout crate or a watcher thread).
- Windows: set CREATE_NO_WINDOW (0x08000000) via std::os::windows::process::CommandExt::creation_flags to avoid console flashes.

---

## 4. Subprocess environment (adapter/environment.ts)

The SDK REPLACES the child env with options.env, so the adapter builds an allowlist (lines 5-73):

- Windows inherit: APPDATA COMSPEC HOMEDRIVE HOMEPATH LOCALAPPDATA PATH PATHEXT SYSTEMDRIVE SYSTEMROOT TEMP TMP USERNAME USERPROFILE WINDIR
- POSIX inherit: HOME LOGNAME PATH SHELL TERM USER LANG LC_ALL TMPDIR
- Named: CLAUDE_CONFIG_DIR HTTP_PROXY HTTPS_PROXY NO_PROXY http_proxy https_proxy no_proxy NODE_EXTRA_CA_CERTS SSL_CERT_FILE SSL_CERT_DIR GCLOUD_PROJECT CLOUD_ML_REGION
- Prefixes: ANTHROPIC_ CLAUDE_ AWS_ GOOGLE_   (so ANTHROPIC_API_KEY, ANTHROPIC_BASE_URL, CLAUDE_CODE_OAUTH_TOKEN etc. pass through if the user set them)
- Values starting with "()" (exported bash functions) are dropped.
- Overrides applied by provider.ts:80-83 and binding.ts:191-200: MCP_TOOL_TIMEOUT = "7200000" (2 h; OpenChart owns tool timeouts), CLAUDE_CODE_DISABLE_BACKGROUND_TASKS = "1"
  (a background Agent result would seal the child early; protocol.md invariant 4), DISABLE_AUTOUPDATER = "1".
- The SDK additionally: sets CLAUDE_CODE_ENTRYPOINT = "sdk-ts" if unset, CLAUDE_AGENT_SDK_VERSION, deletes NODE_OPTIONS, sets DEBUG=1 only if DEBUG_CLAUDE_AGENT_SDK is truthy (sdk.mjs ~1069800).
  For a Rust host use CLAUDE_CODE_ENTRYPOINT = "sdk-rs"? (Unknown whether the CLI validates it; keep "sdk-ts" only if you want identical telemetry; choose a distinct honest value otherwise. Not verified.)

Rust: Command::env_clear() then env() for each allowlisted var; same lists. For Windows add the ones above; keep PATHEXT/SYSTEMROOT or the CLI (and its Git-Bash lookup for the Bash tool) breaks.

---

## 5. The request path: one CLI process per model call

### 5.1 Exact command line (derived from SDK 0.3.284 sdk.mjs, "initialize()" ~offset 1067000-1070500)

~~~
<managed>/claude[.exe]
  --output-format stream-json --verbose --input-format stream-json
  [--thinking adaptive | --max-thinking-tokens N | --thinking disabled]   (not used by OpenChart)
  --effort <low|medium|high|xhigh|max>                                    (if request.effort or call.reasoning in that set)
  --permission-prompt-tool stdio                                          (because canUseTool is supplied)
  --resume=<sessionId>                                                    (only when continuing a remembered session)
  --allowedTools mcp__openchart__<tool1>,mcp__openchart__<tool2>,...      (all host tools pre-approved)
  --mcp-config '{"mcpServers":{"openchart":{...sdk server marker...}}}'   (SDK-type server entry; its tools are served over the control channel)
  --strict-mcp-config                                                     (ignore the user's own MCP servers)
  --permission-mode <default|auto|bypassPermissions|...>                  (see 5.5; omitted if undefined and resolvePermissionModeInCli)
  --allow-dangerously-skip-permissions                                    (only in full-access mode)
  --include-partial-messages
  --model <id>                                                            (e.g. sonnet, opus[1m], fable[1m], claude-sonnet-5-5)
  --json-schema '<schema>'                                                (structured output, only when responseFormat json)
  --settings <json incl. sandbox settings>                                (extraArgs.settings built by KG(): the sandbox object)
  --no-session-persistence                                                (only for control-only queries: persistSession:false)
cwd = request.cwd (the chart/project working dir resolved by the host)
~~~
Flags seen in the SDK arg builder (all exist): --add-dir --agent --allow-dangerously-skip-permissions --await-initialize --betas --continue --debug --debug-file
--effort --fallback-model --fork-session --include-hook-events --include-partial-messages --input-format --json-schema --managed-settings --max-budget-usd
--max-thinking-tokens --max-turns --mcp-config --model --no-session-persistence --output-format --permission-mode --permission-prompt-tool --permission-prompts
--plugin-dir --session-mirror --strict-mcp-config --task-budget --thinking --thinking-display --tools --verbose, plus --allowedTools/--disallowedTools/--resume=/--session-id=/--setting-sources=.
IMPORTANT: the system prompt, appended system prompt, forwardSubagentText, agents, etc. are NOT argv; they travel in the first control request ("initialize", 5.3).
Caveat: the exact ordering and the --mcp-config JSON for sdk-type servers is produced by SDK internals (ae({mcpServers:x})); capture a real argv (DEBUG_CLAUDE_AGENT_SDK=1 or the debug file) before hard-coding.
For SDK servers the config entry sent in --mcp-config is {type:"sdk", name:"openchart"}; the tools list is learned via mcp_message tools/list (5.4).

Options set by ClaudeCodeLanguageModel.doStream (adapter/language-model.ts 135-173):
~~~ts
{ model, cwd, env, pathToClaudeCodeExecutable, strictMcpConfig: true, includePartialMessages: true, forwardSubagentText: true,
  permissionMode, allowDangerouslySkipPermissions, sandbox, abortController,
  systemPrompt: { type:"preset", preset:"claude_code", append: <OpenChart system messages joined by "\n\n"> },   // only if system non-empty
  mcpServers: { openchart: <sdk server> }, allowedTools: ["mcp__openchart__<name>", ...],                        // only if host tools exist
  canUseTool, effort, resume, outputFormat: { type:"json_schema", schema } , resolvePermissionModeInCli: true }
~~~
The preset "claude_code" means Claude Code's own full system prompt (with its built-in tools Read/Bash/Edit/Task/etc.) is kept and OpenChart's system prompt is APPENDED.
No tools are disabled (no --tools flag): the model also has Claude Code's native tools (file edit, bash, web, Agent/Task, AskUserQuestion). They are governed by permission policy (5.5) and sandbox.

### 5.2 Process/IO framing
- stdin: NDJSON, one JSON object per line. stdout: NDJSON events. stderr: diagnostics (SDK keeps the last tail for error messages).
- The SDK keeps stdin OPEN for the whole turn ("streaming input") because control requests (interrupt, can_use_tool answers, mcp_message answers) flow on it. The OpenChart input generator
  yields exactly one user message then awaits inputDone, which is released when the turn settles; closing stdin then lets the CLI exit.
- Abort = control_request {subtype:"interrupt"}, then the CLI emits an error result which is mapped to "interrupted"; fallback abortController.abort() kills the process.

### 5.3 Messages written to stdin
(1) Control request "initialize" (first thing):
~~~json
{"type":"control_request","request_id":"abc123xyz","request":{
  "subtype":"initialize","hooks":{},"sdkMcpServers":["openchart"],"sdkMcpServerConfigs":{"openchart":{"timeout":7200000}},
  "systemPrompt": null, "appendSystemPrompt":"<OpenChart system prompt>", "forwardSubagentText": true, "jsonSchema": null,
  "agents": null, "title": null, "skills": null }}
~~~
(the ellipsis fields come from initConfig; the preset flag means systemPrompt is not given and appendSystemPrompt carries the app's text. Exact field handling for preset:"claude_code" should be confirmed by capture.)
Response from CLI on stdout: {"type":"control_response","response":{"subtype":"success","request_id":"abc123xyz","response":{...commands, models, account info...}}}
(2) The user message (adapter/history.ts userContent, language-model.ts 217-225):
~~~json
{"type":"user","message":{"role":"user","content":[{"type":"text","text":"Conversation so far:\n\nHuman: ...\n\nAssistant: ...\n\n[Tool call: draw_line({...})]\n\n[Tool result: draw_line -> ok]\n\nHuman:"},{"type":"text","text":"Add a fib retracement from the last swing low"},{"type":"image","source":{"type":"base64","media_type":"image/png","data":"..."}}]},"parent_tool_use_id":null,"session_id":""}
~~~
Rules (history.ts): system messages are split off (joined with "\n\n", appended to Claude Code's system prompt). The last user message becomes native content blocks: text -> {type:text}; image files ->
{type:image, source:{type:url,url} | {type:base64,media_type,data}}; non-image files -> text "[attachment: <mime>]". Everything BEFORE the last user message is replayed as plain text
("Human: ..." / "Assistant: ..." / "[Tool call: name(json)]" / "[Tool result: name -> text]"; reasoning and files are omitted) ONLY when the session is fresh (no resume) and history exists:
"Conversation so far:\n\n<replay>\n\nHuman:" is prepended as its own text block. If host work (tool messages) follows the last user message, the entire prompt is replayed and the final block is
"Continue from the conversation above.".
Rationale: OpenChart's own history is authoritative; the SDK accepts only user input messages, so history cannot be injected as assistant turns.

(3) Later control responses (written by the SDK on behalf of the host): can_use_tool answers, mcp_message answers (5.4), interrupt requests:
~~~json
{"type":"control_response","response":{"subtype":"success","request_id":"<CLI's id>","response":{"behavior":"allow","updatedInput":{...},"toolUseID":"toolu_01...","decisionClassification":"user_temporary"}}}
{"type":"control_response","response":{"subtype":"error","request_id":"<id>","error":"<message>"}}
{"type":"control_request","request_id":"r9","request":{"subtype":"interrupt"}}
{"type":"control_cancel_request","request_id":"<id>"}
~~~

### 5.4 Messages read from stdout (SDKMessage union, sdk.d.ts:5269)
Types the adapter acts on (translate.ts handle(), lines 179-197): system(init), stream_event, assistant, user, result. Everything else is ignored (progress, status, hooks, rate_limit_event,
api_retry, task_*, tool_progress, auth_status ...), but rate_limit_event is the in-stream quota signal (section 10).
~~~json
{"type":"system","subtype":"init","session_id":"2f6c...","apiKeySource":"none","claude_code_version":"2.1.284","cwd":"C:\\proj","tools":["Read","Bash","mcp__openchart__draw_line"],"mcp_servers":[{"name":"openchart","status":"connected","source":"sdk"}],"model":"claude-sonnet-5-5","permissionMode":"default","slash_commands":[],"skills":[],"plugins":[]}
{"type":"stream_event","parent_tool_use_id":null,"event":{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}},"session_id":"...","uuid":"..."}
{"type":"stream_event","parent_tool_use_id":null,"event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Drawing"}}}
{"type":"stream_event","event":{"type":"content_block_delta","index":1,"delta":{"type":"thinking_delta","thinking":"..."}}}
{"type":"stream_event","event":{"type":"content_block_stop","index":0}}
{"type":"assistant","parent_tool_use_id":null,"message":{"role":"assistant","content":[{"type":"tool_use","id":"toolu_01ABC","name":"mcp__openchart__draw_line","input":{"...":1}}]}}
{"type":"user","parent_tool_use_id":null,"message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"toolu_01ABC","content":[{"type":"text","text":"ok"},{"type":"image","source":{"type":"base64","media_type":"image/png","data":"..."}}],"is_error":false}]}}
{"type":"rate_limit_event","rate_limit_info":{"status":"allowed_warning","rateLimitType":"five_hour","utilization":0.83,"resetsAt":1790000000}}
{"type":"result","subtype":"success","is_error":false,"stop_reason":"end_turn","result":"...","usage":{"input_tokens":3,"cache_creation_input_tokens":1200,"cache_read_input_tokens":8000,"output_tokens":210,"output_tokens_details":{"thinking_tokens":40}},"total_cost_usd":0.012,"modelUsage":{...},"num_turns":2,"structured_output":null,"session_id":"..."}
{"type":"result","subtype":"error_max_turns"|"error_during_execution"|"error_max_budget_usd"|"error_max_structured_output_retries","is_error":true,"errors":["..."],"stop_reason":null,"usage":{...}}
~~~
(JSON samples are shaped from the TS types in sdk.d.ts and translate.ts; field names verified, values illustrative.)

Streaming semantics (translate.ts):
- ROOT text/thinking streams from stream_event partials, per block index. SUBAGENT (Task/Agent tool) content arrives only as whole "assistant" messages with parent_tool_use_id != null.
- Tool calls are taken from COMPLETE assistant messages' tool_use blocks (not from partial input_json_delta): emit tool-input-start, tool-input-end, tool-call (input = JSON.stringify(input)).
  Names with prefix "mcp__openchart__" are host tools: prefix stripped, marked toolExecution "provider-mcp". Others (Read, Bash, Edit, WebSearch ...) are native tools, shown with their native name.
- Tool results come from "user" messages' tool_result blocks. For host tools the adapter substitutes the EXACT outcome recorded when it ran the tool (ToolOutcome map keyed by tool_use_id);
  for native tools it converts content: string, or blocks -> text joined by "\n"; base64 images (png/jpeg/webp/gif) become attachments (data: URLs); other blocks JSON-stringified.
- Task/Agent tool_use opens a delegate (child session). Child is sealed when the matching tool_result arrives (the SDK orders all child messages before it). Depends on CLAUDE_CODE_DISABLE_BACKGROUND_TASKS=1.
  Block types "Task" and "Agent" are both recognized. Delegate call fields: description (default "Claude subagent"), prompt, subagent_type (default "claude").
- JSON mode: with outputFormat json_schema the model uses a StructuredOutput tool; root prose is suppressed and result.structured_output is emitted as a single text block.
- result: subtype "success" && !is_error -> finish reason "length" if stop_reason=="max_tokens" else "stop" (raw stop_reason ?? "end_turn"). Otherwise emits error with errors.join("\n") (or result text, or "Claude Code request failed");
  error_max_turns maps to finish "length". Usage mapping (translate.ts usageOf): inputTokens.total = input + cache_creation + cache_read; noCache = input; cacheRead; cacheWrite;
  outputTokens.total = output; reasoning = output_tokens_details.thinking_tokens; text = max(0, output - reasoning). Usage is the root loop only.
- If the iterator ends without a result: error "Claude Code stopped without a result" (unless interrupted).
- Unfinished blocks/tools/delegates are closed on termination; open tools get result {status:"interrupted"} with isError.

### 5.5 Permission mapping (binding.ts 256-411)
App permission modes: "ask" | "auto" | "full-access" (settings models.permissionMode, default "full-access").
~~~
full-access -> permissionMode:"bypassPermissions", allowDangerouslySkipPermissions:true, sandbox:{enabled:false}
auto        -> permissionMode:"auto",               sandbox:{enabled:true, failIfUnavailable:true, autoAllowBashIfSandboxed:true, allowUnsandboxedCommands:true}
ask         -> permissionMode:"default",            same sandbox as auto
canUseTool  -> async (toolName, input, {toolUseID,signal,title,displayName,description,decisionReason}) => PermissionResult
~~~
canUseTool: AskUserQuestion is routed to the app's question UI (answers returned in updatedInput.answers[questionText] = labels joined ", "; skipped -> deny with
"The user skipped these questions. Continue without assuming any answers."). In full-access mode or for tool names starting with "mcp__openchart__" -> allow. Else ask the host
(permission name: Bash->"run_command"; Edit/MultiEdit/Write/NotebookEdit->"edit"; else lowercase tool name; pattern = Bash command | file_path/notebook_path/path/url | JSON of input); resolve = allow, reject = deny{message}.
The SDK wire for this is control_request subtype "can_use_tool" {tool_name,input,tool_use_id,permission_suggestions,decision_reason,title,display_name,description,agent_id,...} answered by a PermissionResult object (allow/deny shown in 5.3).
"resolvePermissionModeInCli: true" (native-query.ts) makes the SDK omit --permission-mode so the CLI resolves settings.permissions.defaultMode (SDK issue #230); Rust equivalent: simply omit the flag when you have no explicit mode.
normalizeMessages(): tool call ids are rewritten to [a-zA-Z0-9_-] only (Claude rejects other chars in tool_use ids; ids from other providers contain e.g. "|" or "."). Do the same when replaying.

### 5.6 Session reuse ("continuation", providers/continuation.ts)
OpenChart history is authoritative. After a turn completes with status "completed" and a session id (from system/init), the adapter remembers sessionId keyed by sha256(JSON of the prompt up to and including the last user message) + a
"configuration" string (JSON of permission settings + tool names/descriptions/JSON-schemas). Next call: if the prompt equals [that prompt + assistant/tool messages + exactly one new user message] and configuration is unchanged, the entry is
CONSUMED (take deletes it) and the CLI is started with --resume=<id> sending only the new user message; the CLI replays its own saved transcript (~/.claude/projects/...). Before resuming it checks getSessionInfo(id) (session file may have been deleted)
and falls back to a fresh session + text replay. Any edit/fork/compaction/provider switch/tool or permission change => fresh session ("so prior grants cannot survive a downgrade"). Capacity 1000 entries, FIFO eviction. In-memory only (lost on restart => fresh session with replay).
Rust: HashMap<(config_hash, prefix_hash), String> in the provider; use sha2. Check <config_dir>/projects/**/<id>.jsonl existence yourself (CLAUDE_CONFIG_DIR or ~/.claude) or just let --resume fail and retry fresh (the CLI errors with a "No conversation found" style result; verify exact text).

### 5.7 How OpenChart's tools are exposed (adapter/tools.ts) - the key integration point
- Host tools: Record<name, {description, inputSchema (zod from JSON Schema), execute(input,{toolCallId,abortSignal}), toModelOutput(output), toModelMedia?(output)}> built in server/agent/llm/llm.ts:328-355.
  toModelOutput = tool result's output.value; toModelMedia = base64 images from attachments with data:image/...;base64, URLs.
- createSdkMcpServer({name:"openchart", tools:[tool(name, description, zodShape, handler)]}) registers one in-process MCP server. Tool names reach the model as mcp__openchart__<name>. HOST_TOOL_PREFIX = "mcp__openchart__".
  allowedTools = every such name (pre-approved).
- Transport = the control channel, not a socket. When the model calls a tool the CLI writes on stdout:
~~~json
{"type":"control_request","request_id":"R7","request":{"subtype":"mcp_message","server_name":"openchart","message":{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"draw_line","arguments":{...},"_meta":{"claudecode/toolUseId":"toolu_01ABC"}}}}}
~~~
  and the SDK's in-process MCP server answers by writing:
~~~json
{"type":"control_response","response":{"subtype":"success","request_id":"R7","response":{"mcp_response":{"jsonrpc":"2.0","id":5,"result":{"content":[{"type":"text","text":"<toModelOutput as string>"},{"type":"image","data":"<b64>","mimeType":"image/png"}]}}}}}
~~~
  The same channel carries initialize, notifications/initialized and tools/list (the SDK also captures a manifest at startup: "sdkMcpServerManifests" in the initialize request; a plain implementation answering tools/list on demand also works).
  Notifications (no id) are answered with {"mcp_response":{"jsonrpc":"2.0","result":{},"id":0}} (see SDK processControlRequest).
- Errors: handler catches exceptions -> result {content:[{type:"text",text:message}], isError:true} and records outcome {output:message,isError:true}.
- The handler reads extra._meta["claudecode/toolUseId"] (tools.ts:44-49) and stores outcomes in a Map by id; translate.ts takeOutcome(id) later emits the exact structured tool result (not the model-facing string) on the app's event stream. Without an id the tool still runs.
- Cancellation: SDK passes an AbortSignal; control_cancel_request {request_id} from the CLI aborts the handler. Timeout: MCP_TOOL_TIMEOUT env 2 h.
- The tool is executed in the HOST process (server), so it can mutate chart state and return screenshots/data. The CLI never sees implementation, only name/description/JSON Schema (inputSchema).
- With --strict-mcp-config the user's own ~/.claude.json / project .mcp.json servers are ignored, so only "openchart" is present.

### 5.8 Rust port notes (request path)
Pieces to build, as a module tree under src/service/llm/claude_code/:
~~~
mod.rs            ClaudeCodeProvider { exe: PathBuf, env: Vec<(String,String)>, continuation: Mutex<Continuation> } impl LlmProvider (stream_turn)
env.rs            allowlist (section 4)
process.rs        spawn + NDJSON reader/writer threads, control request id generator, pending-response map
protocol.rs       serde types: Inbound { System{subtype,session_id,..}, StreamEvent, Assistant, User, Result, ControlRequest, ControlResponse, RateLimitEvent, #[serde(other)] Other }
history.rs        convert ChatRequest -> (system_append, replay, final content blocks)
tools.rs          sdk-MCP tunnel (or HTTP MCP config) + outcome map
translate.rs      Inbound -> TurnEvent (TextDelta, ThinkingDelta, ToolCall, ToolResult, Finish)
login.rs, status.rs, usage.rs, install.rs
~~~
- Spawn (std::process, simplest and consistent with degenview's blocking LlmProvider/ureq style): Command::new(exe).args([...]).env_clear().envs(env).current_dir(cwd).stdin(piped).stdout(piped).stderr(piped); reader thread does BufReader::lines() on stdout and parses each line with serde_json::from_str::<serde_json::Value> (be lenient: unknown "type" values must be ignored, never error); stderr thread keeps the last ~8 KiB for error context.
- Writer: Arc<Mutex<ChildStdin>>; write_all(json + "\n") + flush. Keep stdin open until the result message (or until you want the CLI to exit).
- Turn loop: send initialize control_request (wait for matching control_response by request_id with a timeout ~ 30 s), send user message, then loop on lines:
  * control_request can_use_tool -> answer allow/deny (see 5.5)
  * control_request mcp_message -> route to the in-process tool server (tools.rs), answer {"mcp_response": ...}
  * stream_event -> forward text deltas to on_text(&str)
  * assistant -> collect tool_use blocks for the UI
  * result -> finish; map subtype/is_error to LlmError
- Map into degenview's trait: stream_turn returns TurnReply { text, calls: Vec<ToolCall>, stop }. NOTE the semantic mismatch: with the Claude Code provider the CLI runs the whole agent loop itself (multiple model calls + tool executions) inside ONE turn; degenview's existing loop (src/pine_studio/ai/agent.rs) executes tools itself between model calls. Two designs:
  A) "Delegated agent" provider: stream_turn blocks for the whole CLI run, tools execute inside the tunnel via a callback into the host ToolRegistry, stop = End, calls = [] (optionally report executed calls via a side event channel for UI). Recommended; mirrors OpenChart.
  B) "Model only": disable all CLI tools (--tools "" plus --disallowedTools) and give back ToolUse stops. Not supported cleanly by Claude Code (tool execution is internal); do not do this.
- Cancellation: AtomicBool cancel -> write {"type":"control_request","request_id":..,"request":{"subtype":"interrupt"}}; if no result in 3 s, child.kill().
- Process cleanup: always child.kill()/wait() in Drop; on Windows kill the process tree (the CLI may spawn bash/ripgrep) - use job objects (windows-sys) or "taskkill /T /F /PID".
- Cross-check protocol drift: the SDK is version-matched to the CLI (see manifest rule). Pin the CLI version and keep a captured transcript as a fixture test (see sdk tests claude-code.test.ts, 943 lines, for scripted message fixtures that can be ported as golden tests).

---

## 6. Model discovery, tiers and ids

### 6.1 Discovery (provider.ts 90-128, 149)
After isLoggedIn() is true, it starts a query whose prompt is an async generator that never yields (stdin stays open), options {pathToClaudeCodeExecutable, env, strictMcpConfig:true, persistSession:false, abortController},
and calls query.supportedModels() - which is a control request (the SDK reads it from the initialize response) returning ModelInfo[]:
~~~ts
ModelInfo { value: string; resolvedModel?: string; displayName: string; description: string; supportsEffort?: boolean;
  supportedEffortLevels?: ("low"|"medium"|"high"|"xhigh"|"max")[]; supportsAdaptiveThinking?: boolean; supportsFastMode?: boolean; supportsAutoMode?: boolean }
~~~
30 s overall timeout (AbortSignal.timeout(30_000)). Then query.close() (kills the process). "default" is filtered out (moving alias). Duplicate values assert-fail.
enrichModel (binding.ts 134-160): id = value, aliases = [resolvedModel], name = displayName, availableVariants = supportedEffortLevels (or [] if supportsEffort === false), capabilities.reasoning = adaptive thinking OR effort levels exist;
extra metadata (context/cost limits) is merged from the models.dev catalog entry anthropic.models[resolvedModel ?? value].
Rust: implement as a one-shot "control query": spawn CLI with --input-format stream-json --output-format stream-json --verbose --strict-mcp-config --no-session-persistence, send initialize, read the control_response, parse the models list from its payload (field name must be captured; SDK reads it from the initialize response), then kill the child. Cache for 1 hour.

### 6.2 Tier table (providers/claude-code/tiers.ts)
~~~
tier1: ["haiku","claude-haiku-4-5-20251001"]
tier2: ["sonnet","claude-sonnet-5-5","claude-sonnet-5"]
tier3: ["opus[1m]","opus","claude-opus-5-5[1m]","claude-opus-5-5","claude-opus-5[1m]","claude-opus-5"]
tier4: ["fable[1m]","fable","claude-fable-5-1","claude-fable-5-1[1m]","claude-fable-5[1m]","claude-fable-5"]
~~~
Aliases (sonnet, opus, haiku, fable, with optional [1m] 1M-context suffix) are Claude Code CLI model aliases passed verbatim to --model. Higher tier = more capable; resolveModelTier falls back downward only (tier4->tier3->tier2->tier1);
unknown discovered models are listed after classified ones and remain selectable by explicit id. Match is exact on discovered id or alias; always pass the NATIVE discovered id to --model.
Rust: static TIERS: [(&str, &[&str]); 4]; sort discovered models by (tier desc, index in list asc, discovery order).

---

## 7. Quota / usage (binding.ts 42-132; provider.ts 152-157)

Fresh read each time (never cached): isLoggedIn() then control query usage_EXPERIMENTAL_MAY_CHANGE_DO_NOT_RELY_ON_THIS_API_YET({skipBehaviors:true}) -> control_request subtype "get_usage". Response (sdk.d.ts:4206):
~~~ts
{ session:{total_cost_usd,total_api_duration_ms,total_duration_ms,total_lines_added,total_lines_removed,model_usage},
  subscription_type: "pro"|"max"|"team"|"enterprise"|null, rate_limits_available: boolean,
  rate_limits: { five_hour?:{utilization:number|null,resets_at:string|null}|null, seven_day?:{...}, seven_day_opus?:{...}, seven_day_sonnet?:{...},
                 seven_day_oauth_apps?:{...}, model_scoped?: [{display_name, utilization, resets_at}], extra_usage?: {is_enabled,monthly_limit,used_credits,utilization,currency,decimal_places} } | null }
~~~
Translation to the app's ProviderQuota:
- !rate_limits_available || rate_limits === null -> {status:"not_applicable"} (API key / Bedrock / Vertex / profile scope missing).
- meters in order: five_hour (window 300 min, scope account), seven_day (10080 min, account), model buckets (model_scoped[] named by display_name; else fixed "Opus"/"Sonnet" from seven_day_opus/sonnet; 10080 min), extra_usage when is_enabled (window month, account;
  usage = spend{used: used_credits/10^decimal_places, limit: monthly_limit/10^decimal_places, currency} if all present and limit>0, else percent from utilization). usage percent kind: {kind:"percent",usedPercent:utilization} (may exceed 100; null utilization = unknown).
  resets_at is normalised to ISO "Z" via new Date(x).toISOString() (the endpoint returns +00:00 offsets).
- Output {status:"ready", plan: subscription_type, meters:[{scope:{kind:"account"|"model",name?}, window:{kind:"duration",minutes}|{kind:"month"}, usage?, resetsAt?}]}; schema provider-quota.ts (has optional "blocked" info).
- UI: app/src/app/routes/settings/provider-quota.tsx renders meters; errors in the quota query show an inline message and never mark the provider unavailable ("Quota never feeds discovery, selection, or caches").
- During chat, SDKRateLimitEvent {type:"rate_limit_event", rate_limit_info:{status:"allowed"|"allowed_warning"|"rejected", rateLimitType:"five_hour"|"seven_day"|"seven_day_opus"|"seven_day_sonnet"|"seven_day_overage_included"|"overage", utilization?, resetsAt? (epoch seconds), overageStatus?, overageDisabledReason?, isUsingOverage?, errorCode?:"credits_required", ...}}
  is IGNORED by OpenChart's translator ("rate-limit notices carry no transcript content"). When the limit is hit, the turn ends in a "result" error whose errors[] text carries the CLI's message; it becomes a stream error -> RequestFailed. A port should surface rate_limit_event (status "rejected"/"allowed_warning") to show a banner and map it to LlmError::RateLimited.
Rust: serde structs with Option everywhere (all fields optional/nullable); chrono or time for ISO parse; egui: ProgressBar per meter with reset countdown.

---

## 8. tRPC / UI surface (for the egui panel design)

Router server/models/router.ts (all under "models."): list() -> flattened model choices; discover({providerID}) -> ProviderDiscoveryResult; quota({providerID}) -> ProviderQuota; refresh(); setupState({providerID}) -> SetupState;
startSetup({providerID,action:"login"|"install"}); writeSetup({providerID,id,text<=4096}); cancelSetup({providerID,id}). Inputs use onExcessProperty:"error".
Settings (server/models/config.ts): models.permissionMode ("ask"|"auto"|"full-access", default "full-access"), models.providers["claude-code"].enabled (default true), models.defaultModel.
UI states in native-provider.tsx lines 30-130: not_installed ("Download" / auto-install progress text), authentication_required ("Sign in with your provider account." + [Sign in] button, running => hint + Auth Code box + Send), ready (model list + quota meters + "Check again").
Native provider brands: app/src/lib/agent/native-provider-brands.tsx (names/icons only). Onboarding reuses the same hook (connect-agents-page.tsx; step is "ready" when discovery.data.status === "ready" and nothing running).
Query polling: setupState refetches every 5 s while running; models.changed server event invalidates caches.
Rust/egui mapping: a ClaudeCodeSettingsState { discovery: Option<Discovery>, setup: SetupState, quota: Option<Quota>, input: String } held in the panel; background std::thread workers post results through a channel (degenview already does this for LLM calls) and call ctx.request_repaint().

---

## 9. Error cases and handling matrix

| Situation | Where | Behaviour |
|---|---|---|
| executable missing/not executable | hasExecutable (executable.ts) | discovery {status:"not_installed"}; non-absolute path throws; ENOENT/ENOTDIR => false, other fs errors rethrown |
| not logged in | auth status exit 1 loggedIn:false | discovery -> authentication_required; readQuota rejects "Claude Code is not logged in"; control() returns undefined |
| auth status fails otherwise (timeout/spawn) | provider.ts:59-66 | rejected -> ProviderInit error; NOT treated as logged out |
| login exits non-zero | setup-job.ts:80-84 | SetupFailed "Sign-in exited with code N."; output kept; UI "Sign-in failed. Please try again." + "Error details" collapsible |
| setup running twice | onboarding.ts:97 | "Setup is already running for this provider." |
| stale job id on write/cancel | onboarding.ts:82-92 | "This setup operation has finished. Check the provider again." |
| checksum/tar/version mismatch on install | installation.ts | SetupFailed with message; old install untouched; never selects unpinned version |
| provider disposed mid-request | provider.ts assertActive | "Claude Code provider is disposed" |
| empty model id | provider.ts:133 | NoSuchModelError -> ModelNotFound |
| CLI exits with no result | translate.ts end() | error "Claude Code stopped without a result" |
| result is_error / non-success subtype | translate.ts result() | error event with errors.join("\n"); error_max_turns -> finishReason length |
| user abort | language-model.ts interrupt | interrupt control request; status "interrupted"; no error emitted; session NOT remembered |
| tool throws | tools.ts | MCP isError result + recorded outcome isError |
| abort/disposal while iterating | language-model.ts 241-254 | translator.end("interrupted") instead of surfacing the CLI's stop-as-error |
| stream consumer cancels | ReadableStream cancel | interrupt() |
| missing session file on resume | getSessionInfo | resume dropped, fresh replay |
| tool-call IDs with illegal chars | normalizeMessages | rewritten to [A-Za-z0-9_-] |
| rate limited | result error text / rate_limit_event | surfaced as RequestFailed (no special retry); no automatic backoff in the adapter. CLI has its own internal retries (api_retry system messages ignored) |
| quota read fails | models.quota -> QuotaUnavailable | shown inline; provider stays usable |
Discovery caching: success 1 h, failure 0; no timer; refresh after setup/ settings change; registry replacement may interrupt active requests.

---

## 10. Sequence diagrams

First-time setup:
~~~
App start -> installOnStartup -> installations.installed("claude-code")? no -> job(install): download npm tgz -> sha512 -> tar validate -> extract -> "claude --version"==2.1.284 -> rename -> refresh
UI: discover -> hasExecutable ok -> claude auth status --json => exit 1 {"loggedIn":false} -> authentication_required{args:["auth","login"]}
User clicks Sign in -> startSetup(login) -> spawn "claude auth login" -> output has URL -> user authorizes in browser -> pastes code -> writeSetup -> stdin line -> process exit 0
-> refresh -> auth status => loggedIn:true -> control query supportedModels -> ready (tiers sorted)
~~~
One chat turn:
~~~
llm.ts: tools map + provider.requestOptions({cwd,tools,permissionMode,askPermission,askQuestion}) -> providerOptions["claude-code"]
doStream: parse options; convertPrompt; continuation.take -> resume?; spawn claude (argv 5.1, env sec 4);
  stdin <- control_request initialize ; user message (replay + final)
  stdout -> system/init (session id) ; stream_event deltas -> UI ; assistant(tool_use mcp__openchart__X)
  stdout -> control_request mcp_message tools/call (_meta toolUseId) -> host executes tool (mutates chart) -> control_response mcp_response ; outcome saved
  stdout -> user(tool_result) ; (loop; native tools may trigger control_request can_use_tool -> askPermission/askQuestion -> control_response)
  stdout -> result success -> usage, finish; continuation.keep(prompt, config, sessionId); close stdin / process exits
~~~

---

## 11. Data structures to copy (Rust sketch)

~~~rust
#[derive(Deserialize)] #[serde(tag="type", rename_all="snake_case")]
enum Inbound {
  System { subtype: String, session_id: Option<String>, #[serde(rename="apiKeySource")] api_key_source: Option<String>, model: Option<String> },
  StreamEvent { parent_tool_use_id: Option<String>, event: serde_json::Value },
  Assistant { parent_tool_use_id: Option<String>, message: AssistantMsg },
  User { parent_tool_use_id: Option<String>, message: UserMsg },
  Result(ResultMsg),
  ControlRequest { request_id: String, request: serde_json::Value },   // subtype: can_use_tool | mcp_message | hook_callback | elicitation
  ControlResponse { response: ControlResp },
  RateLimitEvent { rate_limit_info: RateLimitInfo },
  #[serde(other)] Other,
}
struct ResultMsg { subtype: String, is_error: bool, stop_reason: Option<String>, result: Option<String>, errors: Vec<String>, usage: Usage, structured_output: Option<Value>, total_cost_usd: Option<f64> }
struct Usage { input_tokens: u64, cache_creation_input_tokens: u64, cache_read_input_tokens: u64, output_tokens: u64 } // all #[serde(default)]
enum Discovery { NotInstalled, AuthenticationRequired{ exe: PathBuf, args: Vec<String> }, Ready{ models: Vec<ModelInfo> } }
enum SetupStatus { Idle, Running, Succeeded, Failed, Cancelled }  // + id, action, output
struct QuotaMeter { scope: Scope, window: Option<Window>, usage: Option<Usage>, resets_at: Option<String> }
enum PermissionMode { Ask, Auto, FullAccess }
~~~
Content blocks: text, thinking{thinking}, tool_use{id,name,input}, tool_result{tool_use_id,content: String | [blocks], is_error}, image{source:{type:base64|url,...}}.

---

## 12. Terms of use note (facts only)

What the code does:
- It runs the official Claude Code executable (the binary shipped inside Anthropic's npm package @anthropic-ai/claude-agent-sdk-<platform>-<arch>, pinned by version and sha512, verified, unmodified) and the official @anthropic-ai/claude-agent-sdk TypeScript package as the driver. All authentication to Anthropic happens inside that binary using its own login (claude auth login) and its own credential storage.
- OpenChart code never receives, reads, stores, refreshes, forwards or logs an OAuth access/refresh token or API key for Anthropic. server/access/credential (JWE-encrypted store) and server/access/integration (OAuth) are not used for Anthropic. Setup output is bounded, in-memory, never persisted.
- OpenChart does not call api.anthropic.com, does not set anthropic-beta headers, does not spoof a Claude Code client; the binary talks to Anthropic itself. The only network calls OpenChart makes are the npm registry download of the pinned tarball and models.dev catalog metadata.
- It disables the CLI's auto-updater (DISABLE_AUTOUPDATER=1), never runs npm/native updaters, and ignores user MCP servers (--strict-mcp-config); it runs with the user's own subscription and the user's own login; the user can still sign in with an API key through the CLI's own mechanisms (env vars pass through).
- It is user-initiated (explicit Sign in click); startup only installs the binary, never logs in.
Contrast (what the code does NOT do): extract the OAuth token from ~/.claude/.credentials.json or the OS keychain, call the Messages API with it (Authorization: Bearer plus anthropic-beta oauth headers), or implement the PKCE flow against claude.ai/console.anthropic.com itself. A third-party client doing that is a different usage pattern from driving the official binary.
Caveat for the user (not legal advice): Anthropic's consumer terms and Claude Code/Agent SDK documentation govern subscription use in third-party apps; the Agent SDK docs describe API-key authentication for SDK-based products and Anthropic has stated that third-party products offering claude.ai login/rate limits need prior approval. OpenChart relies on the CLI's own login, which is the closest to the "official client" case, but whether a redistributed app that automates the CLI with a user's subscription is acceptable is for Anthropic's current terms to decide; re-check them before shipping degenview. The safest port keeps: official binary, no token handling, user-initiated login, API-key option as the first-class alternative.

---

## 13. Porting plan for degenview

Existing (verified by reading src/service/llm/mod.rs 104-349, anthropic.rs, Cargo.toml):
- trait LlmProvider { stream_chat(&ChatRequest,&AtomicBool,&mut dyn FnMut(&str)) -> Result<Done,LlmError>; stream_turn(...) -> Result<TurnReply,LlmError> (default wraps stream_chat); list_models() -> Result<Vec<String>,LlmError> } is BLOCKING and callback based.
- ChatRequest{model,system,messages:Vec<ChatMessage>,max_tokens,tools:Vec<ToolSpec>}, ChatMessage{role,content,tool_calls,tool_results}, ToolSpec{name,description,schema}, ToolCall{id,name,input,malformed}, ToolResult{id,content,is_error}, Stop{End,ToolUse,MaxTokens}, LlmError{Cancelled,Auth,RateLimited,Http,Network,Protocol,Config}.
- anthropic.rs: pure wire builder + SSE decoder for the Messages API: POST {base}/v1/messages with headers x-api-key and anthropic-version, stream:true; AnthropicDecoder consumes SSE events (content_block_start/delta, input_json_delta assembly, message_delta stop_reason, error events); models_request lists models. HttpProvider (mod.rs:502+) executes WireRequest via ureq with SSE.
- keychain/ai_keys.rs stores per-provider keys (service "es.nico.degenview.ai", account "<kind>-key-v1").
- Cargo: ureq 3.5.1, rmcp 3.5.1 (transport-streamable-http-server), tokio (rt, net, sync, macros, time), axum/hyper; MCP server in src/mcp + src/host/mcp with bearer-token auth (src/mcp/transport/auth.rs, SHA-256 verifier only).

Recommended structure:
1. Add ProviderKind::ClaudeCode (no key; needs_key() = false; default_base_url n/a). Keep Anthropic (API key) as is: HTTP path = HttpProvider + anthropic.rs. Show both in the provider picker; ClaudeCode card shows install/login/quota states (section 8).
2. New type ClaudeCodeProvider implements LlmProvider. stream_turn: spawn the CLI as in 5.8, run the whole agentic turn, forward text via on_text, return TurnReply{text, calls: vec![], stop: End/MaxTokens}. Tool execution happens via a host callback (Arc<dyn ToolHost>) invoked from the mcp_message handler; the ToolHost should be the same registry used by src/pine_studio/ai/tools.rs / src/host/mcp so that chart drawing tools are shared between the in-app agent, the external MCP server, and Claude Code.
3. list_models(): run the control query (6.1) and return value strings; fall back to static tier aliases ["haiku","sonnet","opus","opus[1m]"] if discovery fails.
4. Tool exposure choices:
   (a) SDK-style tunnel: implement a minimal MCP JSON-RPC responder over control_request/mcp_message (initialize -> {protocolVersion,capabilities:{tools:{}},serverInfo:{name:"degenview",version}}, tools/list -> [{name,description,inputSchema}], tools/call -> content blocks; ping; notifications). ~150 lines, no sockets, no auth, exactly what OpenChart does. Requires passing {"type":"sdk","name":"..."} in --mcp-config and "sdkMcpServers" in the initialize request (confirm by capturing).
   (b) HTTP: pass --mcp-config '{"mcpServers":{"degenview":{"type":"http","url":"http://127.0.0.1:<port>/mcp","headers":{"Authorization":"Bearer <ephemeral token>"}}}}' to the existing rmcp streamable-HTTP server; mint a per-run token with generate_token() and register its verifier; add --allowedTools "mcp__degenview__*" (or explicit names) and --strict-mcp-config. Reuses existing server, but exposes a localhost port and loses the tool_use_id correlation (_meta may also be present on HTTP tools/call; verify). Choose (b) as the MVP if the control-channel details prove brittle; choose (a) for parity.
5. Preserve OpenChart's safety defaults for Claude Code's built-in tools: a trading chart app should NOT run with bypassPermissions + sandbox disabled (OpenChart's default full-access does). Prefer --permission-mode default with --permission-prompt-tool stdio and answer can_use_tool by prompting in egui, or restrict built-ins with --tools "" (native tool allowlist empty; only MCP tools remain) and --disallowedTools; set cwd to a scratch dir.
6. Env allowlist, DISABLE_AUTOUPDATER=1, CLAUDE_CODE_DISABLE_BACKGROUND_TASKS=1, MCP_TOOL_TIMEOUT.
7. Session continuation (5.6) optional; start without it (always replay history as text) and add --resume later.
8. Errors: map result errors to LlmError::{Auth (not logged in / 401 text), RateLimited (rate_limit_event rejected, "usage limit" text), Protocol, Network}; add a LlmError::Config("Claude Code is not installed / not signed in") with a button action.
9. Threading: LlmProvider is sync; spawn reader thread(s) and drive a channel loop in stream_turn; check cancel flag every 100 ms using recv_timeout.
10. Testing: port the golden-transcript approach: store NDJSON fixtures of a real session (text, tool call via mcp, can_use_tool, subagent, error result) and unit-test translate.rs on them; feature-gated live test like claude-code.live.test.ts (checks resume, tool outcome, subagent, abort).

Crates summary: serde/serde_json (present), ureq or reqwest (download), sha2+base64 (SRI), flate2+tar (extract), std::process + threads (or tokio::process with features process,io-util), uuid or rand for request ids (request_id is a random base36 string; any unique string works), thiserror (present), strip-ansi-escapes (login output), dirs (config dir), windows-sys (job objects) optional.

## 14. Open items / gaps (not verified in this read-only pass)
- Exact JSON of the sdk-type entry in --mcp-config and the precise initialize payload for preset "claude_code" were derived from minified SDK code, not captured live. Capture with DEBUG_CLAUDE_AGENT_SDK=1 / --debug-file before hard-coding.
- Exact initialize response field that carries the models list (SDK's supportedModels()) and the get_usage request body were not decoded; types are from sdk.d.ts.
- CLI text of "no conversation found" for --resume and of rate-limit errors not captured.
- CLAUDE_CODE_ENTRYPOINT validation by the CLI is unknown.
- docs/architecture/models.md and access.md (referenced from AGENTS.md) were not read; they may add rationale. Live tests (claude-code.live.test.ts) were skimmed only.
