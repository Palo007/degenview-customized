# Claude Code CLI fixtures

Real captures from `claude` 2.1.330 (stream-json), made for the chart co-pilot port.
Findings: `docs/plans/openchart-ai-port/phase0-findings.md`.

Per run: `<name>.argv.json` (the command line), `<name>.stdin.ndjson` (what the host wrote),
`<name>.stdout.ndjson` (what the CLI wrote, one message per line). `run_exits.json` holds exit codes.

| Run | Shows |
| --- | --- |
| `mock_mcp_tool_and_permission` | initialize, thinking, two MCP tool calls, `can_use_tool` answered deny, `rate_limit_event`, result. `.http.ndjson` is the CLI's HTTP side. |
| `degenview_mcp_drawings` | degenview's own MCP server: add chart, candles, add drawing, list, delete answered `CONFIRMATION_REQUIRED`. |
| `interrupt` | `interrupt` during streaming and the aborted result. |
| `subagent_news_scout` | A helper agent (`--agents`, model haiku) started by the `Agent` tool under a sonnet main: `task_started`, `task_progress`, the helper's own `WebSearch` calls (assistant and user messages with `parent_tool_use_id`, its model), `task_notification` with the report and usage, the framed hand-back as the call's result, and a `modelUsage` with both models. Run with `CLAUDE_CODE_DISABLE_BACKGROUND_TASKS=1` (otherwise the call returns at once and the report arrives in a later turn). Tool results and the init message are trimmed. |
| `ask_user_question` | `AskUserQuestion` enabled in `--tools` only (haiku): the `can_use_tool` request with `questions`, the host's allow with `updatedInput.answers`, the tool result the model reads and its reply. Account, agents and paths are trimmed. |
| `get_usage` | `get_usage` with `skip_behaviors` and its answer. |
| `resume_missing_session` | `--resume` of a session that does not exist. |
| `safe_mode_drops_mcp` | `--safe-mode` removes the `--mcp-config` servers (do not use it). |
| `auth_status_logged_out.json`, `auth_status_logged_in.json` | `claude auth status --json`. |

Redacted: email, organization, local paths, the user's skill and command lists (`<trimmed: N entries ...>`),
bearer tokens (`<minted-token>`).
