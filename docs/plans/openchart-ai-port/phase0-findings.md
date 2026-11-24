# Phase 0 findings: the Claude Code CLI, captured live

Captured on 2026-11-23 with Claude Code **2.1.330** on Windows 10, a Pro subscription, model `haiku`.
Fixtures: `tests/fixtures/claude_cli/` (see its README). Each item corrects or confirms a **verify**
item in `openchart-ai-port.md` (sections 5.6-5.10 and 9.1).

## Command line (guide 5.6)

- Pass `-p`. The help says `--input-format`, `--include-partial-messages` and
  `--no-session-persistence` need it. A run without it also worked (stdin is not a TTY), but do not rely on that.
- `--permission-mode` choices are now `acceptEdits, auto, bypassPermissions, manual, dontAsk, plan`.
  `default` is still accepted and `system:init` reports `"permissionMode":"default"`. Omit the flag.
- `--permission-prompt-tool stdio` is accepted (hidden flag). New public flag:
  `--permission-prompts host|none` (`host` is the default).
- `--tools ""` removes every built-in tool and **keeps MCP tools**. Use it for an MCP-only co-pilot.
- `--forward-subagent-text` is now a CLI flag, not only an `initialize` field.
- Do **not** use `--safe-mode`: it drops the `--mcp-config` servers (`tools: []`, `mcp_servers: []`).
- Do **not** use `--bare`: it allows only `ANTHROPIC_API_KEY` auth, never the subscription login.
- `--setting-sources project` with an empty scratch cwd keeps the user's hooks and settings out.
  The user's skills and slash commands still load from the config dir: add `--disable-slash-commands`.
- Clear `CLAUDECODE` and `CLAUDE_CODE_*` inherited from a parent Claude Code session before spawn.
  `CLAUDE_CODE_ENTRYPOINT=degenview` was accepted with no error.
- Captured argv: `*.argv.json`. Proposed base:
  `claude -p --input-format stream-json --output-format stream-json --verbose --include-partial-messages
  --model <alias> --tools "" --disable-slash-commands --setting-sources project --strict-mcp-config
  --mcp-config <json> --allowedTools <list> --permission-prompt-tool stdio`.

## initialize (guide 5.7)

- The minimal request works: `{"subtype":"initialize","hooks":{},"appendSystemPrompt":"..."}`.
- Response fields: `commands, agents, output_style, models, account, pid, claude_code_version,
  current_permission_mode, session_state, capabilities, fast_mode_state` and more.
- **Model list: `response.models[]`** with `value` (alias), `resolvedModel`, `displayName`, `description`,
  `supportsEffort`, `supportedEffortLevels`, `supportsAdaptiveThinking`, `supportsThinkingOff`.
- `account`: `email, organization, subscriptionType` ("Claude Pro"), `apiProvider`. Never log email or organization.
- `capabilities` includes `get_usage_detached_v1`.

## stdout stream (guide 5.8)

- Order: `control_response(init)`, `system:init`, `system:status` ("requesting"), then
  `stream_event`s, `rate_limit_event`, `result`. New: `system:thinking_tokens` and `signature_delta`.
- One `assistant` message comes **per content block** (thinking, then each tool_use), all with the same message id.
  Merge by id. Tool calls still come from these complete messages.
- An MCP `tool_result.content` is a **plain string** (the tool's JSON text), not a block list. An MCP error
  (`CONFIRMATION_REQUIRED`) has `is_error: true`.
- `result` adds `terminal_reason` ("completed", "aborted_streaming"), `permission_denials[]`,
  `modelUsage.<model>.contextWindow`, `credential_expires_at`. Usage mapping in 5.8 holds.
- `rate_limit_event.rate_limit_info`: `status, resetsAt` (unix s), `rateLimitType`, `overageStatus`,
  `isUsingOverage`, `unifiedWindows.{five_hour,seven_day}.{utilization 0..1, resetsAt, status}`.
  One per API request.

## Control requests (guide 5.9)

- `can_use_tool` for an MCP tool: `tool_name, mcp_server{name,source}, display_name, input,
  permission_suggestions, server_policy_ask_only, tool_use_id`. No `title`, `description` or `decision_reason`.
- Minimal answers work: `{"behavior":"allow","updatedInput":{...}}` and `{"behavior":"deny","message":"..."}`.
  A deny shows in `result.permission_denials`.
- Tools in `--allowedTools` never ask. Every other exposed tool asks through `can_use_tool`.
- **interrupt**: answered `{"still_queued":[]}`; result `error_during_execution`, `is_error`,
  `terminal_reason: "aborted_streaming"`, errors `["[ede_diagnostic] ..."]`; a `user` echo
  "[Request interrupted by user]"; exit code 1. Map `aborted_streaming` after our interrupt to "cancelled".
- **get_usage**: send `{"subtype":"get_usage","skip_behaviors":true}`. Without `skip_behaviors` it scans
  seven days of transcripts, gave no answer in 15 s and blocked exit. The answer came before the turn.
  `rate_limits.five_hour/seven_day.utilization` is a **percent 0-100** (the event uses 0..1), `resets_at` is ISO.
- `hook_callback`: never sent when `initialize` has `hooks: {}`. `elicitation`: only if an MCP server elicits;
  degenview's does not. Answer both with an error `control_response`.

## --resume (guide 5.14)

- A missing session: one `result` line, `error_during_execution`, `num_turns: 0`,
  errors `["No conversation found with session ID: <id>"]`, same text on stderr, exit 1, no `system:init`.
  Detect it by `num_turns == 0` plus no init, then retry fresh with the replayed history.

## HTTP MCP (guide 5.10)

- Schema that works: `{"mcpServers":{"degenview":{"type":"http","url":"http://127.0.0.1:<port>/mcp",
  "headers":{"Authorization":"Bearer <token>"}}}}`.
- The CLI first POSTs `server/discover` (MCP 2026-07-28). On an error reply it falls back to `initialize`
  (protocolVersion 2025-11-25), `notifications/initialized`, then `GET /mcp` for SSE (405 is fine).
- `tools/call` carries `_meta: {"claudecode/toolUseId": "toolu_...", "progressToken": n}`. Present over HTTP.
- **Real degenview server** (debug build of 2026-11-19, scratch data dir, seeded credential): connected,
  13 tools listed. `tools/list` shows only what the credential's permissions allow.
- A loopback minted token is a **local** origin. `add_chart` and `add_drawings` ran without a prompt.
  `delete_drawings` returned `CONFIRMATION_REQUIRED` (`confirmation_id`, `expires_in_seconds: 120`)
  with "ask before high-impact requests" on. So the existing gate works as the guide hopes.

## auth (guide 5.3)

- `claude auth status --json` logged out: **exit 1**, `{"loggedIn":false,"authMethod":"none",...}`.
  Logged in: exit 0, `authMethod: "claude.ai"`, `subscriptionType`, `planTier`, `loginExpiresAt`.
- The CLI honours `CLAUDE_CONFIG_DIR`. degenview must not set it.
- `claude auth login` flags: `--claudeai` (default), `--console`, `--email`, `--sso`.
  **Not run live**: it opens a browser and changes the real login. Capture it in Phase 4 on a spare account.

## Still open

- `claude auth login` with piped stdio on Windows (URL, code paste, exit codes).
- The SDK's own argv (`DEBUG_CLAUDE_AGENT_SDK`): the SDK is not installed here. Not needed: degenview
  spawns the CLI itself, and the flags above are verified directly.
- Whole-tree kill on Windows after `interrupt` (Phase 4 acceptance).
