# Chart co-pilot

A docked, resizable pane on the right of every chart tab where the user talks to their own AI model.
Phase 1 of the plan in [docs/plans/openchart-ai-port](plans/openchart-ai-port/openchart-ai-port.md).

## What exists

- **The pane.** `egui::Panel::right(("copilot", workspace id))`, 320 to 800 wide, default 400,
  declared before the central panel next to the other right-hand panels
  (`workspace/copilot.rs`, `show_copilot_panel`). The toolbar's sparkle button toggles it. Open
  flag and width are saved per tab in `PersistedWorkspace::copilot` (skipped while default, so old
  rows load and untouched tabs save nothing). Conversations are saved apart, see Saved conversations.
- **The backend: Claude Code on the user's subscription.** `service::llm::claude_code::ClaudeCodeBackend`
  spawns the official `claude` CLI (never a `.cmd` shim) and speaks stream-json over stdin/stdout, one
  process per turn: `initialize` (carrying the system prompt), one user message (earlier turns are
  replayed as text in their own block), then events until `result`. The CLI runs with `--tools ""`
  (none of its own); the chart tools come over MCP (next item). Reasoning and
  text stream from `stream_event` partials. Stop sends `interrupt`, and kills the process tree after 3 s.
  The child's environment is an allowlist (`env.rs`): `ANTHROPIC_*`, `CLAUDE_CODE_USE_*`, parent
  `CLAUDE_CODE_*` (except `CLAUDE_CODE_OAUTH_TOKEN`), cloud variables are dropped, so it can only bill the
  subscription login. `AiPrefs` adds `claude_code_model` (default `sonnet`) and `claude_code_path`,
  both edited on the Claude Code card (below). Errors are variants: `NotInstalled` and `SignedOut` (a
  failed turn runs `claude auth status --json`; only a clear logged-out answer becomes `SignedOut`)
  end the run as `Ended::SetUp` and show a `Notice::SetUp`: the error card plus **Open AI settings**,
  which lands on the Claude Code card; `Config` (a bad configured path) shows **Open AI settings** too. The API-key
  `ChatBackend` is gone; the Pine Studio assistant keeps its own API-key path and can also run through
  the CLI, with run-scoped draft tools and an empty permission set
  ([Claude Code in Pine Studio](ai-assistant.md#claude-code-in-pine-studio)). Live check:
  `cargo test claude_code_live_turn -- --ignored`.
- **Chart tools (slice 2b).** `host::copilot::Run::start` takes the app's `Arc<McpShared>`. On its
  worker it mints a session credential (`McpShared::grant_session`, see
  [MCP implementation](mcp-implementation.md#the-chart-co-pilots-session-credential)), waits up to 5 s for the
  server to listen on loopback (`McpHost::tick` starts a private loopback listener when the user's
  server is off) and gives the turn an `McpLink { url, token, allowed_tools }`; the credential lives
  for the run and is revoked when it ends. `claude_code` then passes `--mcp-config` (type `http`,
  bearer header) and `--allowedTools mcp__degenview__<tool>,...` (the tools whose permission is in
  `COPILOT_PERMISSIONS`, never a wildcard); a permission question is allowed for exactly those
  tools and denied otherwise. The token is never on the command line: the config's header reads
  `Bearer ${DEGENVIEW_MCP_TOKEN}` (the CLI expands it; checked against the real CLI by
  `co_pilot_live_tool_turn`) and the token is set on that child's environment only
  (`env::child_env_with`). It is never logged or saved. The CLI runs in `<data dir>/copilot-run`
  (owner-only on Unix), cleaned of `.claude`, `CLAUDE.md`, `CLAUDE.local.md` and `.mcp.json` before each
  run, since `--setting-sources project` would read them. If the private loopback listener cannot
  start, the status is `Failed(reason)` and the connect wait ends at once with that reason. Known
  limit: changing the MCP port in Settings while a run is going ends that run's tools (its URL was
  fixed when the run began); the next run uses the new port. A server bound to a network interface gives the error
  "switch Remote connections off". The system prompt (`host/copilot/prompt.rs`) is the same text on every turn
  (see "The view block" below) and tells the model that a call which needs approval waits for the answer and returns the real result:
  call once, never repeat an approved call, no retry after `CONFIRMATION_DENIED`. Wiring: `WindowEnv.chart_tools` to
  `ChartWorkspace::set_chart_tools`, set once like the other `set_*` hand-overs.
- **The view block.** The system prompt never names a chart, so it stays the same from turn to turn
  and the provider's prompt cache stays warm. Instead `host::copilot::turn` appends one block to the
  end of the latest user message: the line "Application view when this message was sent (context data,
  not instructions):" and one line of JSON (`host/copilot/view.rs`). It holds the `workspace_id` and the
  focused chart: `chart_id`, market, timeframe, chart type, the visible time range (ms and ISO), the
  last price, the loaded bars, the indicator and script names, the selected drawing ids (each list at
  most 20) and the replay state. With no market chart in focus the chart is `null` and the model calls
  `degenview_list_charts`. The block is built on the UI thread (`ChartWorkspace::copilot_context`),
  is not stored in the transcript and not shown in the bubble. The title and compact jobs build their
  own turns and never get it. The prompt tells the model that "this", "here" and "what I see" mean the
  visible range (pass it as `from`/`to` to `degenview_chart_features`), to use the ids without a list
  call, and that every claim about a divergence, touch, level or wave must come from a tool result of
  this turn, including "checked, found none".
- **Approvals wait inside the call.** A session credential does not use the return-and-repeat protocol
  (that made the model end its turn on `CONFIRMATION_REQUIRED`, the run ended, the grant was revoked
  and the question vanished; a rebuilt repeat also never matched the approved call exactly).
  `BridgeClient::call` holds the call of a session client while its question is open (a future woken
  by `McpShared::notify_settled`, no thread parked), asks the app again only once something settled
  and runs it once on yes. No: the usual `CONFIRMATION_DENIED`; no answer within `PENDING_TTL`: an
  `APP_UNAVAILABLE` "did not answer in time" (`was_expired`), never a second question. The run
  cannot end meanwhile (the CLI waits on the tool), and ending it anyway (Stop, grant dropped) wakes
  the call. The question shows in the pane under the tool card (`ui::copilot::Approval`: Deny, Allow
  for this chat, Always allow, Allow once; flat, no accent) and in the global dialog; either answer settles both.
  The pane reads and answers through `McpShared` only (`session_questions`, `answer_question`,
  `deny_owner`; `mcp/session/approvals.rs`): `ConfirmationHost::tick` publishes the board and takes
  the answers once a frame. A pane that drew its question hides it from the dialog for ~2 s
  (`pane_shows_questions`), so the dialog is the fallback when the pane is closed or off screen. Stop
  in the pane declines the open questions (`deny_owner`) before dropping the run.
- **Allow for this chat.** Memory only (`CopilotPane.allowed`, a list of tool names), cleared on New
  chat, switching or deleting a chat and on restart; handed to each run in
  `ToolAccess.allowed` -> `SessionOptions` and updated live on the credential
  (`McpShared::session_allow`). Only `Gate::AskRemote` tools (`confirm::allowed_for_chat`): a delete,
  a saved script and paper orders (`Gate::Ask`) ask every time and the button is not offered. The
  dialog's note for a session client is `confirm::SESSION_NOTE` instead of the remote-machine text
  (`confirm::for_session`).
- **Tool cards.** `degenview_` names read as words ("Get candles"). A result whose JSON `error` is
  `CONFIRMATION_REQUIRED` becomes `AgentEvent::ToolAwaitsApproval` and `ToolState::AwaitingApproval`
  ("Waiting for your approval in DegenView", clock icon), not a failure; decided on the code, not the
  wording; a session client's calls no longer end this way (they wait), so it is for outside clients. Live
  checks with tools: `cargo test co_pilot_live -- --ignored` (a read-only turn, and a draw that the test
  approves: one question, one `add`, one drawing).
- **Events and the reducer.** `model::copilot::AgentEvent` has only what Phase 1 emits and
  consumes. `Transcript::apply` folds them into messages; a tool result is paired to its call by
  `call_id` and cut to 500 characters. Stop (`finish_cancelled`) closes open parts, cancels running
  tools and marks the message stopped, never failed.
- **The run.** `host::copilot::Run` owns a `copilot-agent` thread and a channel; dropping it sets
  the cancel flag. `poll` runs once a frame and repaints every 33 ms while a run is active. A
  channel that closes without a result reads as "The assistant stopped unexpectedly."
- **The view.** `ui/copilot/` only draws and returns `Action`s. One collapsible "Working…" /
  "Worked for Ns" block per turn holds reasoning and tool cards (open while running or after a
  failure, closed when done); the final answer is Markdown outside it. Send becomes Stop while a
  request runs; Enter sends, Shift+Enter adds a line.

## Questions and "Always allow"

- **The model asks you.** The CLI's AskUserQuestion tool is on for every chat turn (`ClaudeCodeBackend::with_replies`; in `--tools`, never in `--allowedTools`), so each call reaches `can_use_tool`. `protocol::asked` reads it (`model::copilot::question::parse`: at most 4 questions of 4 options) and the backend emits `AgentEvent::Ask`, which the transcript keeps as `Part::Ask`. The run keeps reading the CLI while it waits.
- **The card.** `ui::copilot::ask`: a header chip, the question, one row per option (the description in gray under it), checkboxes for multiple choice, "Other…" with a text field, Skip, and Send. One question with a single choice answers on the click. The picks live in `model::copilot::Draft`, kept in egui memory per part.
- **The answer.** `Action::AnswerAsk` -> `Run::answer` writes it to the transcript and to `Replies` (`service::llm::backend`), which the backend reads on its next look. It goes back as allow with the same input plus `answers: {question text: label, or labels joined by ", "}`; Skip is a deny with "The user skipped these questions. Continue without assuming any answers." The capture is `tests/fixtures/claude_cli/ask_user_question.*`. After the answer the card is a quiet record in the transcript.
- **Stop.** The backend declines the open questions before it interrupts the CLI, and the transcript marks any question left open as skipped (also when the run ends or a saved chat is read back).
- **Always allow.** The third answer on an approval card, offered only where "Allow for this chat" is (`Gate::AskRemote`): never a delete, a clear, a removal or paper money. It saves a rule `{tool, scope: any chart}` in the local setting `copilot.allowRules` (`model::copilot::AllowRules`, `host::copilot::rules`; never synced, listed in `sync/record/policy.rs`), and also allows the tool for the chat. Each run starts with the chat's allowances plus the rules (`rules::merged` -> `SessionOptions.allowed`). Rules are read for the co-pilot's session credentials only, never for an outside client. Settings ▸ AI ▸ Always allowed lists them with Remove and Remove all.

## Saved conversations

- **Storage.** One local setting, `copilot.history` (`model::copilot::Library`; never syncs, listed in
  `sync/record/policy.rs`). `host::copilot::history` does every read-modify-write under the store's
  lock, re-reading first, so Settings' clear is never undone by a pane's in-memory copy, and a save
  into a session that no longer exists is dropped, not recreated. Caps (`model/copilot/session.rs`):
  50 sessions, 200 messages each, 60 000 chars per text part, 4 000 per tool input or result, 2 000 000
  in all; the oldest sessions go first, then the oldest messages, and a session never starts with a reply.
- **Sessions are global**, not per tab. A pane holds the id of its current one (memory only; a restart
  opens a blank draft and the menu lists the saved ones). **New chat is a draft**: the session is
  created, with the default title "New chat", when the first message is sent.
- **When it saves.** After each finished part (`Run::take_checkpoint`) and when the turn ends, stops or
  fails, on the UI thread. `history::epoch()` counts writes: panes re-read their menu rows only when it
  moved, and a pane whose session vanished drops its transcript (and stops its run) on the next frame.
- **Recovery.** Once per process, before the first read, `Library::recover` marks a reply still open as
  failed "Interrupted: degenview closed before the reply finished." and running tool calls as failed
  "Execution interrupted by restart". Nothing is replayed or resent. A session opened while its reply is
  still running elsewhere is shown as stopped (`Transcript::restore`). The backend still gets the whole
  conversation as text each turn (`claude_code/history.rs`); there is no `--resume`.
- **Title.** After the first reply of a session with one user message and the default title,
  `host::copilot::title` runs a detached one-shot (`haiku` through the same CLI path, no tools, no MCP,
  60 s, errors only logged). `normalize_title` (pure, `model/copilot/title.rs`) drops `<think>`
  blocks, takes the first non-empty line, strips quotes, backticks and "Title:" style labels, applies
  Title Case (minor words lower; words with `. / \` or inner capitals untouched) and cuts to 50 (47 + "...").
  The write re-reads and happens only while the title is still the default: a rename always wins.
- **Pane header.** The title with a chevron opens a `kit::fitted_menu`: New chat, the 30 newest
  sessions (the open one checked), and for the open one Rename (inline field, Enter saves, Esc cancels)
  and Delete chat (no confirm). While a request runs the rows are disabled and the handlers ignore the
  actions: switching would drop the run.
- **Settings ▸ AI ▸ Chart co-pilot ▸ Conversations** has "Clear saved conversations", which asks first
  (Cancel / Delete all) and removes the key.

## Usage and the limit banner (4b)

- The CLI's final `result` message becomes one `AgentEvent::Usage(TurnUsage)` per turn: a row per model of `modelUsage` (input, output, cache read, cache write, `costUSD`; without `modelUsage`, one row from the summed `usage` and `total_cost_usd`), and `context` = input + cache read + cache write of the last main-conversation `assistant` message (else the summed usage). Parsed in `translate.rs` (`turn_usage`), tested with the captured fixtures.
- `Transcript` sums the turns per model (`UsageTotals`, `model/copilot/usage.rs`) and `Library::save_transcript` saves them in the session (`usage`, serde default: an old save loads with none). Opening a chat restores them; New chat clears them.
- The row sits under the header, only after a finished turn: `Context 45.2k · Sonnet 80.1k · Haiku 3.2k · ≈$0.12 (reference)`. Amber and " — long" above 200,000 context tokens. A click opens a fitted popover (Model | In | Out | Cache | Cost, a Total row, the footer "Your subscription has no per-token bill. Cost is the CLI's reference estimate.", and a new-chat hint above 200k). Cost is the CLI's number, never computed here. The quota meters stay in Settings.
- `rate_limit_event`: `allowed_warning` and `rejected` become `AgentEvent::RateLimit(LimitNotice)`; `allowed` raises nothing. The banner above the row is amber for a warning and red for a rejection, with the reset time (`resetsAt`, epoch seconds) in local time. It stays until the next turn that finishes without raising one. A rejection still ends the turn as `LlmError::RateLimited` (the failed card). Not saved with the chat.

## Compaction and the send queue (4c)

- **Compaction keeps the whole transcript visible.** It adds a marker message (`Part::Compaction { summary }`,
  role Assistant, saved with the session; old saves load unchanged). `host::copilot::replay` (behind
  `chat_messages`) replaces everything before the **latest** marker with one user message,
  "Summary of the earlier conversation (from degenview):" + the summary; later messages replay as before. The
  CLI backend (`claude_code/history.rs`) replays whatever messages it is given when a turn does not continue a session (below). In the
  pane the marker is a quiet gray divider "Earlier messages summarised" that opens to the summary.
- **Where the marker goes** (`Transcript::compaction_point`): after the previous marker, if more than 4
  messages follow, the latest 2 user turns (and their replies) stay out of the summary and the marker sits
  before them; otherwise everything is summarised. Nothing new since the last marker, or a reply running: no
  point, so nothing to compact ("Nothing to compact yet.").
- **The summary job** (`host/copilot/compact.rs`): a one-shot CLI run like the title's, no tools, no MCP, the
  session's model (`sonnet` when none), `COMPACT_SYSTEM` as the system prompt (keep symbols, timeframes,
  prices, levels, drawing ids, decisions, open questions). The input is the earlier messages as `[User]:` /
  `[Assistant]:` text, at most 200 000 characters (the oldest left out, with a line saying so); 120 s timeout;
  the pane's Stop (or dropping the job) cancels it. A failure, an empty answer or a timeout shows an error card
  (`Notice::CompactFailed`) and changes nothing. The marker is inserted, and the measured context reset, only
  when a summary came in.
- **Triggers.** The composer command `/compact` (exactly that, trimmed; never sent to the model), and
  automatically before a new message when the last turn's context (`UsageTotals::context`) is over
  `AUTO_COMPACT_TOKENS` = 150 000 and there is something to summarise. The message waits in the queue while
  the summary is written, then goes. `/new` (exactly that) starts a new chat like the header's New chat, and is refused with a notice, the text
  staying in the box, while a request runs. Another "/word" shows "Unknown command. Available: /compact, /new"
  and stays in the box; text like `/usr/bin` or `/1/2` is an ordinary message (`parse_command`).
- **Reopening the last chat.** `PersistedCopilot::session` (same table, same rule) holds the tab's chat id. The pane
  reads it on its first frame with the store (`reopen`); a chat that was deleted or capped away leaves a draft (the
  queue stays). Old rows have neither field. No new setting key, so `sync/record/policy.rs` is untouched.
- **The send queue** (`CopilotPane::queue`). Send is always allowed: while a reply or a summary
  runs, the message joins a FIFO shown as small gray "Queued" bubbles with a cross that removes one
  (`Action::Unqueue`). When a run **finishes normally**, or a summary comes in, the next queued message goes
  (`pump_due`, then `pump`). After Stop or an error the queue stays and is not sent by itself: Send (even with
  an empty box) goes on with it, oldest first; the new message joins behind. A queued `/compact` runs when its
  turn comes. Switching chats is blocked while busy and clears the queue.
  **Across a restart** the queue is saved with the tab (`PersistedCopilot::queue`, in the device-local `tab` table, so
  it never syncs) and shows again as "Not sent" bubbles; `pump_due` is false on a fresh pane, so only Send goes on.
- Tests: `model/copilot/compaction_tests.rs` (command parsing, the point, threshold, saving), `host/copilot/compact.rs`
  (the job, trimming, timeout, cancel), `host/copilot/tests.rs` (replay after a marker) and `workspace/copilot.rs`
  (queue order, Stop, error, cross, `/compact`, automatic trigger, failed summary), with stand-in backends
  (`CopilotPane::test_backend`, tests only).

## Chat continuation with `--resume`

- A turn that ends well leaves the CLI's session id (`system/init`, `AgentEvent::Session`, `Transcript::take_cli_session`).
  The pane saves it with the chat as `Session.cli` (`CliSession`: id, model, how many messages it covers, a hash of
  what the model is told of them, when it ended). A turn that fails or is stopped forgets it.
- The next turn asks `host::copilot::resume::plan`. It continues the session (`AgentTurn.resume`, argv
  `--resume=<id>` last) only when the model is the same, no compaction marker is newer than the session, the covered
  messages still hash the same, and exactly one new user message follows. The backend then sends only that message
  (with its hidden view block, range part or slash-command part); the CLI replays its own transcript. Anything else
  starts a fresh session and replays the chat as text (`Fallback`: no session, model changed, compacted, edited, not next).
  Retry and a retracted turn are "edited", so they replay. A `/compact` or an automatic compaction adds a marker, so the
  next turn replays the summary and makes a new session.
- If the CLI refuses a continuation before any answer showed (the session file is gone: "No conversation found with
  session ID", fixture `resume_missing_session`), the backend retries once as a fresh replay in the same run; the pane
  shows one turn. A rate limit, a cancel and a failure after output are not retried.
- Usage is unchanged: the `result` of a continued run counts that turn only, and the context figure is what the model
  read for its last message. Sessions live in the CLI's own store (the app's `copilot-run` folder), so they go when the
  CLI prunes them, and fall back as above. The tool set and permissions are decided per run, not by the session.
- Tests: `host/copilot/resume_tests.rs` (each fallback), `claude_code/tests.rs` (argv, only the last message sent, retry
  rule, the fixture, init session), and the ignored live test `claude_code_live_resume` (two turns on haiku, the second
  continues and remembers a fact, then a missing id falls back).

## The Claude Code card (Settings ▸ AI)

The card is how a person sees and fixes the backend without a terminal. `ui/settings/claude_code.rs`
only draws what `host/claude_code` found and returns `ClaudeCodeAction`s (`CheckAgain`, `SignIn`,
`SendCode`, `CancelSignIn`); it starts no process and tests no file.

- **Check** (`service/llm/claude_code/check.rs`, `Snapshot`): locate the CLI, `auth status --json`
  (signed in or out, plan name), then one probe CLI (`probe.rs`: `initialize` for `models`, then
  `get_usage` with `skip_behaviors`, no user message, `--no-session-persistence`, killed at the
  end). It runs on a `work_queue` worker when the AI page is first shown, when the path changes and on
  **Check again**; the result is kept in memory only. The email and organisation of the status answer
  are never read into the snapshot.
- **Models** (`models.rs`): the `models[]` of `initialize` without the `default` alias, shown by
  `displayName`; `haiku`, `sonnet`, `opus` when the CLI could not be asked. Picking one saves
  `claude_code_model` as it is picked.
- **Usage** (`usage.rs`): `five_hour` and `seven_day` `utilization` (percent, may pass 100 or be null)
  and `resets_at`; `rate_limits_available: false` is "no usage limits to show". Read leniently.
- **Sign in** (`login.rs`, `LoginJob`): `<exe> auth login` with the host's whole environment less
  `ANTHROPIC_API_KEY`/`ANTHROPIC_AUTH_TOKEN`, `DISABLE_AUTOUPDATER=1`, no console window. Output (both
  pipes, escape codes stripped, last 32 KiB, memory only, never logged) shows in the card with web
  addresses as gray links; **Auth code** writes the trimmed text and a newline; Cancel kills the process
  tree; 15 minutes at most. Exit 0 checks again; any other code shows "Sign-in exited with code N." with
  the output until Close. The tests run a stand-in program: the real `claude auth login` opens a browser
  and changes the real login, so no test starts it.
- **Live check**: `cargo test --lib probe_live -- --ignored --nocapture` asks the installed CLI for its
  models and usage (no prompt is sent).

## Composer: slash pop-up, model and effort

- **Slash pop-up** (`ui/copilot/composer.rs`, pure matching in `model/copilot/composer.rs`: `SLASH_COMMANDS`,
  `slash_matches`, `is_exact_command`, `completion`). Shown above the box (an `egui::Area`, menu look, gray
  description as the row's hint) while the box is focused and holds a "/" with no space yet. Up and Down move the
  highlight, Tab completes it (`/name `), Enter completes a half-typed command and runs an exact one, Esc closes it
  until the text changes, a click completes. The pop-up sets a focus-lock filter (Tab and Esc) so egui does not use
  them to leave the box. To add a command: a row in `SLASH_COMMANDS`, a `Command` variant in `parse_command`, and its
  handling in `CopilotPane::submit`/`pump`.
- **Model and effort buttons** in the bottom bar: quiet text buttons with a chevron, menus opened upward with
  `kit::fitted_menu`. They are disabled while a request or a summary runs (no menu opens; tooltip says why).
  - Model menu: Opus, Sonnet, Haiku (the CLI aliases) first, then, after a separator, the other models of the last
    Claude Code check. That list is never fetched by the pane: `service::llm::claude_code::models::remember` is
    called by `ClaudeCodeHost` when a check ends (Settings ▸ AI is where one runs), `models::loaded()` reads it.
    Until a check ran, only the three aliases are listed, named plainly; once loaded, they carry the CLI's own names
    ("Sonnet 5.5"). The button shows that name; the default is `AiPrefs.claude_code_model` (re-read every 2 s).
  - Effort menu: Default (no flag), Low, Medium, High, Extra high, Max (`--effort low|medium|high|xhigh|max`).
    `workspace::copilot::effort_for` drops the flag, and `effort_supported` hides the button, when the loaded list says
    the model takes no effort (or does not list that level); a model the list does not mention is trusted. Verified
    live with the installed CLI: `--effort high` and `max` run with haiku, `high` and `xhigh` with sonnet.
  - **Per chat.** `CopilotPane::pick` (`model::copilot::Pick`) is saved in the session (`Session.model`, `Session.effort`,
    both optional, so old saves load with none) by `history::set_pick` when picked inside a saved chat, and when a
    draft sends its first message. A new chat starts from the defaults, opening a chat restores its pick. Saved values
    this version does not know are dropped when read.
  - **Wiring.** `ClaudeCodeBackend::with_effort` (argv `--effort` after `--model`, only when set) rather than a field of
    `AgentTurn`. The `/compact` summary uses the chat's model and no effort; the title job keeps its own cheap model.
- Tests: `model/copilot/composer.rs` (matching, completion, effort values, labels), `session_tests.rs` (old JSON, round
  trip), `ui/copilot/tests.rs` (Tab, Enter, Esc, menus open only when idle, hidden effort), `workspace/copilot.rs`
  (`/new`, pick per chat, disabled while busy, `effort_for`), `claude_code/tests.rs` (argv). Gallery:
  `DEGENVIEW_GALLERY_DIR=<dir> cargo test gallery_of_the_composer -- --ignored` (slash, both menus, picked, running).

## Slash commands that run a task

Eight workflows live in `model/copilot/commands.rs` (`WORKFLOWS`): `/dispatch`, `/best-of-n`, `/multi-turn-debate`, `/multi-angle-research`, `/thesis-killer`, `/hypothesis-race`, `/find-laggers` and `/elliott`. Each has a name, a one-line description for the pop-up, a usage hint, a template and the helper agents it needs.

- The user sees the typed line. The model gets a hidden part that starts with `[Slash command task]` (`commands::MARKER`) and holds the task prompt built by `commands::build`. `commands::is_task` tells the host a turn runs a command, so that turn defines the helper agents.
- `/best-of-n` and `/multi-turn-debate` take a positive count or rounds first. Limits: 6 researchers, 5 rounds, 4 fact questions for `/dispatch`.
- A bad command is not sent. `CopilotPane::submit` keeps the draft and says why in the transcript. Without a count, a missing argument or a count over the limit, it shows the usage hint. A command that needs the web while web tools are off, or helpers while helper agents are off, says so (`NeedsWeb`, `NeedsHelpers`). An unknown command answers "Unknown command. Type / to see the commands."
- Helper agents for a command (`service/llm/claude_code/helpers.rs`, `Plan::with_workflows`): researcher (haiku), summariser, advocate and critic (sonnet). Their tools are the read tools plus WebSearch and WebFetch, nothing else.
- Commands that take arguments are listed in `SLASH_COMMANDS` with `takes_arguments`, so Enter completes them instead of running them bare.
- `/elliott [focus]` (`Workflow::optional_arguments`, no web needed, helper: chart-reader) is the one command that draws. Its hidden part (about 6 KB, a test caps it at 7) gives the steps: three timeframes from `analysis_timeframes` (the examples in the text are generated from it), `chart_features(timeframe)`, counts proposed from the pivot table, `elliott_check` / `elliott_projections` for every number, counts that must nest across degrees, 2 to 4 ranked scenarios, then `plan_elliott_drawings` and ONE `add_drawings` call with the plan's `folder` (one approval, one folder, one undo, ghost preview). The answer is taught in the order Big picture, Middle, Now, Scenarios table, Why these rules, glossary, and ends with the caveat. The rule sheet in it mirrors `model/analysis/elliott.rs` and `docs/pattern-tools.md`: change them together. No count that passes on a timeframe is said plainly, never forced. Picture: `DEGENVIEW_GALLERY_DIR=<dir> cargo test --lib gallery_of_an_elliott_analysis -- --ignored`. Live check: `cargo test --lib co_pilot_live_elliott -- --ignored --nocapture`.
- To add a command: one more entry in `WORKFLOWS` and in `SLASH_COMMANDS`. For an optional argument set `optional_arguments` and a `$ARGUMENTS` template.
- Live check: `cargo test --lib co_pilot_live_best_of_n -- --ignored --nocapture` (runs haiku; run it by name, never with `--include-ignored`).

## Files

| File | Holds |
| --- | --- |
| `src/model/copilot/` | `Message`, `Part`, `ToolState`, `AgentEvent`, `Transcript`; `compaction` (commands, marker point, threshold), `composer` (slash commands, `Effort`, `Pick`, model labels); `session` (`Library`, caps, recovery), `title` (`normalize_title`), `usage` (`UsageTotals`, token and cost formatting, `LimitNotice`) |
| `src/service/llm/backend.rs` | `AgentBackend`, `AgentTurn`; test-only `scripted` run |
| `src/service/llm/claude_code/` | `ClaudeCodeBackend`; `env`, `locate`, `protocol`, `history`, `translate`, `process`, `helpers` (the Haiku agents), `runlog` (run logs), `status`; the card's `check`, `probe`, `models`, `usage`, `login`; tests use `tests/fixtures/claude_cli/` |
| `src/host/claude_code/` | `ClaudeCodeHost`: the check on a worker, the sign-in job, the view the card draws |
| `src/ui/settings/claude_code.rs` | The card (status, path, sign-in panel, model pull-down, usage meters) |
| `src/host/copilot/` | `Run`, `Ended`, the conversation as chat messages; `compact` (the summary job), `prompt` (the stable system prompt), `view` (`ChartContext` and the view block), `tools` (the run's credential and server address), `history` (the saved conversations in the store), `title` (the one-shot that names a chat) |
| `src/mcp/session/` | The co-pilot's in-memory session credential, `COPILOT_PERMISSIONS` |
| `src/ui/copilot/` | `mod` (layout, `Action`, `Notice`), `transcript`, `composer`, `tests` (with the gallery) |
| `src/workspace/copilot.rs` | `CopilotPane`, its saved form, the panel |
| `src/ui/kit/chat/` | Shared chat widgets (also used by the Pine Studio assistant): usage strip and popover, limit banner, ask card, slash pop-up, chat title menu, working header, summary divider, queued bubble, `user_bubble`, `mono_block`, `take_send_key`. Each takes an id prefix ("copilot" or "ai") |

## Looking at it

`DEGENVIEW_GALLERY_DIR=<dir> cargo test --lib copilot -- --ignored` writes `copilot_empty`,
`copilot_streaming`, `copilot_tool_open`, `copilot_done`, `copilot_set_up` and `copilot_no_model`, each
`_light` and `_dark`. `DEGENVIEW_GALLERY_DIR=<dir> cargo test --lib the_claude_code_card` writes the card in
each state (`settings-claude-code-{not-installed,signed-out,signing-in,sign-in-failed,signed-in,checking,error}`).

## Analysis tools

`degenview_chart_features` (pivots, structure, levels, Fibonacci confluence, divergences, drawing checks as
compact JSON tables, plus candlestick candidates on request; `meta.detector` records the rules version) and `degenview_elliott_check` (rule check of a count the model proposes) are read-only
tools under `charts.candles.read`, so they are in the session's allowlist (`tools_allowed_by`) without a
list of their own. The system prompt (`host::copilot::prompt`) tells the model to call `chart_features` first,
draw on its pivots, use the snapshot only as a visual check, validate waves with `elliott_check` and quote
only numbers the tools returned. Details: [MCP implementation](mcp-implementation.md), `src/model/analysis/`.

## Tool rows, "/ window" and web tools (W)

- **Drawing tools the co-pilot has**: `degenview_add_drawings` draws lines, boxes, text, Fibonacci retracement,
  extension and channel, the channels, the pitchforks and the five Elliott waves (`points`, `degree`, `color`,
  `text_color`); the prompt (`host/copilot/prompt.rs`) tells it to use the Elliott tools for a checked count. The
  live test is `co_pilot_live_draw_advanced_after_one_approval` (ignored).

- **Tool rows** (`ui/copilot/transcript.rs`): the app's own tools get a friendly name (`tool_label`: `degenview_get_candles` reads "Market data", `add_drawings` "Draw on chart"; any other `degenview_x_y` becomes "X y"), and what a call was about follows as a monospace chip (`chip_of`: the search of `WebSearch`, the address of `WebFetch`, else the symbol, market, title or first text argument), faint fill and hairline, cut with an ellipsis.
- **Usage row, "/ window"**: `TurnUsage.window` is the context window the CLI reports for the model that did most of the work. The row reads `Context 237.0k / 1.0M`, the popover says "237.0k tokens now of 1.0M window."; with no window reported the "/ 1.0M" part is left out. The popover (`ui/kit/chat/usage.rs`) has the bold headings "Main session context" and "All models, subagents included", then a compact table at normal line height (Model | In | Out | Cache | Cost, a bold Total row) that spans the popover's width.
- **Web tools**: a turn may allow the CLI's `WebSearch` outright and `WebFetch` through the permission handler, which first runs the URL guard (`service/llm/claude_code/web.rs`, `check_fetch_url`): http and https only, never this computer or a private network (loopback, link-local, private ranges, `localhost`-style names, addresses in disguise such as `2130706433`). A refused address is answered to the model as a tool error. The switch is `AiPrefs.copilot_web_tools` (default on), under Settings ▸ AI ▸ Chart co-pilot ("Let the co-pilot search the web"). The title and compact jobs never get web tools (`backend(.., web: false)`); only the chat turn does, and it adds the web paragraph to the system prompt (`copilot::with_web`).
- **Known limit**: the guard reads the host name, it does not resolve it. A public DNS name that points at a private address is not caught (the CLI asks again when a fetch redirects to another host).

## Helper agents, the model chip and run logs

- **Helpers** (`service/llm/claude_code/helpers.rs`): two Haiku agents defined on the command line with `--agents`: `chart-reader` (only the read-only chart tools: the tools of `HELPER_PERMISSIONS` in `mcp/session`, handed over as `McpLink.read_tools` and intersected with what the turn offers) and `news-scout` (`WebSearch` and `WebFetch`, only with web tools on). Neither gets a tool that changes anything, a CLI tool of its own (Bash, Read, Edit, Write) or the agent tool again; the tests check the lists. The CLI's tool list calls the agent tool `Task`, but a call, `--tools` and the permission rules call it `Agent` (verified on 2.1.330). `--tools` gains `Agent`; `--allowedTools` gains `Agent(chart-reader)` and `Agent(news-scout)`; `--disallowedTools` denies the built-in agents (`claude`, `Explore`, `general-purpose`, `Plan`, `statusline-setup`, `web-fetch`), which would inherit the main model's tools, and the permission handler denies any other `Agent` question. A turn with nothing for a helper to do (no chart tools, no web) has no `--agents`. `CLAUDE_CODE_DISABLE_BACKGROUND_TASKS=1` (forced in `env.rs`) makes the call wait for the helper: without it the call returns at once, the first `result` ends the run and the report is lost. The sub-agent messages need no `--forward-subagent-text`: they arrive as whole `assistant` and `user` messages with `parent_tool_use_id`.
- **Prompt**: `copilot::with_helpers` adds the paragraph that tells the model to hand bulk data reading and news search to the helpers with exact tasks, and to analyse, draw and answer itself. Switch: `AiPrefs.copilot_helpers` (default on), Settings ▸ AI ▸ Chart co-pilot ▸ "Use Haiku helpers for data and news".
- **Events**: the `Agent` call is `HelperStart` (not a tool row); the helper's first message gives `HelperModel`; its own tool calls are `SubToolStart { parent }` and answered by the ordinary `ToolResult`; `task_progress` is `HelperProgress` (tokens, calls); `task_notification` is `HelperDone` (the report, with the CLI's frame removed by `helper_report`); the call's result ends the task. `system init` gives `Model`, which the message keeps (`Message.model`). Fixture: `subagent_news_scout`.
- **Task card** (`ui/copilot/transcript.rs`, `helper_card`): a row with the helper's name, a model chip (`model_title`: "Haiku 5.5"), the task title on one line, "2 calls · 5.4k tok · 7s" and the state (spinner, check, cross). It opens to the task, the helper's own tool rows under a faint left rule and its report (or error). Each "Worked for" header ends with the model that answered ("· Sonnet 5.5"). The usage popover already lists each model of `modelUsage`, so Haiku's tokens show under Haiku.
- **Run logs** (`service/llm/claude_code/runlog.rs`): each run writes `<data dir>/copilot-logs/<YYYY-MM-DD>/<chat id>-<run>.ndjson` (the run counts the chat's logs of that day). One JSON object per line: `{"t", "dir": "argv" | "out" | "in" | "exit" | "note", "msg"}` with the raw message as received or sent, the argv (the MCP config names `${DEGENVIEW_MCP_TOKEN}`; the environment is never logged) and the exit (outcome, code, stderr tail). Any string equal to the run's credential is replaced with `[redacted]`. A file stops at 5 MB with a marker; at the start of a run the newest 50 files of the last 14 days are kept and the rest deleted. `AiPrefs.copilot_run_logs` (default on) is "Keep Claude Code run logs" in Settings (one switch for the co-pilot and the Pine Studio assistant, whose runs log as `<chat id>-<run>.ndjson` too), with a gray "Open log folder" link; the chat menu has "Copy run log path" for the open chat's latest run. Logs are local files, not settings: they never sync.
- **Live check**: `cargo test co_pilot_live_helper_turn -- --ignored --nocapture` (a sonnet turn that has the chart reader fetch candles: the helper runs on Haiku, calls only read tools, both models are in the usage, the log has no credential). Gallery: `copilot_helpers_running` and `copilot_helpers_open` in `gallery_of_the_copilot`.

## Strategy work (Pine)

- The co-pilot can write, compile, save, apply and test Pine scripts in the pane. `COPILOT_PERMISSIONS` has eight Pine rights: list, read, draft write, save, compile (diagnostics), inputs, reports and applying scripts to charts. It has no right for alerts, styles or webhooks, and it never trades.
- Questions: reading, compiling and writing a draft (`degenview_update_pine_script`) need no question. Saving (`degenview_save_pine_script`) and removing an instance (`degenview_remove_pine_instance`) always ask and never offer "Allow for this chat" or "Always allow" (`Gate::Ask`). Applying a script and changing its inputs ask, and may be allowed for the chat (`Gate::AskRemote`). `needs_approval` skips the question for the draft tool only for a session credential.
- Helpers (`HELPER_PERMISSIONS`) get Pine read only: list, read, inputs and reports. They cannot write, compile, save or apply.
- Prompt (`host/copilot/prompt.rs`, `PINE`): compile before you apply, quote only numbers that `degenview_get_pine_report` returns, show the settings and inputs the run used, warn about overfitting, too few trades and lookahead or repainting, and say a backtest is not a forecast.
- Pane: the Pine tools have plain labels ("Compile script", "Strategy report") and a chip with the script or instance id. When a call ends, `model::copilot::pine::digest` cuts a compact card out of the whole answer (the transcript keeps only 500 characters of an answer) and keeps it as the call's preview. `ui/copilot/pine_cards.rs` draws it under the row: a compile card (headline and each error with its line and column, errors first) or a report card (net profit, profit factor, max drawdown, trades, win rate, and the script, market and timeframe). A draft write and a save show the compile of the text they wrote. Gallery: `gallery_of_the_pine_work`.
- Live check: `cargo test co_pilot_live_strategy_loop -- --ignored --nocapture` (haiku writes an SMA-cross strategy into an empty script, compiles it, saves and applies it after two approvals, and reads the report; the test app has no backtest, so the report says there is none).

## News notes

The co-pilot marks news with `degenview_add_news_notes` (see [Annotation tools](annotation-tools.md#news-notes)): one note per event, sources it found by web search, a sentiment, zero notes when it found no catalyst. The prompt paragraph is in `src/host/copilot/prompt.rs`; the approval question is the same as for any drawing.

## Richer drawings, the AI mark and the ghost

- **Kinds.** `degenview_add_drawings` also draws ellipses, circles, triangles, curves, polylines, paths, anchored
  VWAPs and fixed range and anchored volume profiles (see [MCP](agent-guides/mcp.md)). `degenview_update_drawing`
  takes `points` to move every point of a multi-point drawing, in the count it has now.
- **The AI mark.** Everything the co-pilot adds is marked AI-made (`Label::ai`). The object tree shows a small
  gray "AI" tag beside it, `degenview_list_drawings` returns `ai: true` and takes `only_ai`, and
  `degenview_clear_ai_drawings` removes just those, after the user says yes each time (never "Allow for this
  chat"). The user's own drawings and locked ones stay.
- **The ghost.** While the question to add or change drawings is open, the chart it targets paints the planned
  drawings at 40% opacity over its own (`Summary::ghost`, `DrawingFrame::with_ghost`). The question's text says how
  many and which kinds. The picture goes when the question is answered or times out. The pane's card is unchanged.
  Gallery: `gallery_the_ghost_of_a_question_to_draw` (`ui/drawing/layer/tests/ghost_tests.rs`).

## Explain range

Chart right-click menu ▸ "Explain a range with co-pilot…" (offered on a market chart of a tab whose pane has the chart tools; greyed in a replay) arms a one-shot drag on that chart
(`ChartCard::set_explain_armed`, `ui/chart/card/explain_range.rs`). A horizontal drag over the plot draws a draft band (time only, full height, with the bar count); on release the card
returns the open times of the first and last bar (`take_explained`) and `ChartWorkspace::explain_range` runs on the UI thread, before any worker. Escape, a right-click, a release over fewer
than two bars, or the card going unseen puts the mode down without starting anything. A range with no valid bar, or over 5,000 bars, opens the pane with the reason and starts nothing.

- **The brief.** `model::analysis::range::summarize_range` keeps bars with finite positive OHLC, high at or above open and close, low at or below them. It returns open, high, low, close,
  change %, and waves: the legs between the confirmed pivots of the chart-features zigzag (`pivots::zigzag_pivots`, default ATR mode; no second wave algorithm) plus the first bar's open and the
  last bar's close, at most 12 (the biggest moves, in order). Prices use min(10, max(2, ceil(-log10(min(open, close, low))) + 2)) decimals. `RangeBrief::lines` gives the Listing, Series,
  Selected range, Observed and Price waves lines; what the app does not know (currency, session, adjustment) is null.
- **The chat.** The pane starts a new chat (the old one stays saved) named "Explain <SYMBOL> <from>–<to>", saved with `Session.range` = `RangeBinding { chart_id, from_ms, to_ms }` (serde default: older saves
  load with none; a chosen name, so no generated title replaces it). The user message is "Explain this range: <from ISO> to <to ISO>". Its hidden part (`Message.hidden`, `host::copilot::range`) holds
  the chart id, the range for the chart tools (`to` is exclusive), the brief lines and the task. It is never a `Part`: not in the bubble, the title or the title request; `replay` appends it to that
  message on every turn, a retry sends it again, and a compaction summary sees it with the message.
- **The task.** One material move at a time; original sources first; when the event became public versus the move; "observed in the data" apart from "inferred cause"; never invent a catalyst, quote,
  source or volume comparison; `degenview_chart_features` with the range as from/to; one `degenview_add_news_notes` note per distinct verified event (time = verified public time, real URLs only); zero notes is
  valid and then the answer says "no qualifying evidence"; end with counts. With web tools off in Settings the task says the research step is skipped and only describes the data.
- **The band.** While the bound chat runs, the chart it was drawn on shows `AiRunBand` (`ui/chart/ai_band.rs`): the range as a neutral translucent stretch (ink tones, no accent, no shadow), a header with the chat's
  name and the last three progress lines (`Transcript::steps`: the last line of each text part and tool names as `tool_label` writes them; "Queued…" before the reply starts, "Thinking…" until it has done
  something). After a failed run it shows "Failed · Retry" (gray, underlined), which sends the same turn again. The band goes away when the run ends. State lives in the pane (`CopilotPane::band`, built
  every frame) and on the card; nothing here is saved, and no worker touches a workspace.

## Images

- Attach pictures to a message with the paperclip, by drag-and-drop or with Ctrl+V. Up to 4 per message.
- Each is scaled so its long side is at most 1568 px, and a file over 5 MB is refused.
- Images are saved on this computer in `<data dir>/attachments` and are not synced.
- In a long chat only the newest images are sent in full; older ones go as `[image: name]`.

## Other saved scripts

- The main co-pilot reaches the Pine library through the MCP tools (`degenview_list_pine_scripts`, `degenview_get_pine_script`, `degenview_update_pine_script`). `open_in_studio` and `focused` in the list say which script the user has open and is looking at; "my script" means the focused one. The prompt (`PINE`) tells it how to reuse logic from script X in script Y: read both, write Y's draft, compile, say what changed, ask to save, and never change X.
- The Pine Studio assistant gets read-only tools for the other saved scripts: `list_saved_scripts`, `read_saved_script` and `find_in_saved_script`. It changes only the open script.

## Ideas, not built

Two ideas for `/elliott` that need the owner's yes before anyone builds them. First, save the scenarios with the run and show a status badge on each in the pane (alive, confirmed or invalidated), updated when price crosses its invalidation level or its date passes. Second, a `/elliott-review` command that opens an old run's folder and its saved scenarios, checks them against what price did since and says which count held, with the numbers from the tools.

## Not done

- The view block carries facts about the chart, not data: the model reads candles, features and
  drawings through tools. No snapshot images of the chart and no feature tables in the prompt (pictures the user attaches are a separate thing: see Images).
  The `AgentEvent` enum grows when a backend needs more (tool progress, steps).
- Compaction: the summary is not streamed into the pane (a spinner row shows meanwhile); no "compacted" usage figure until the next turn finishes; no way yet to un-compact or edit a summary.
- Usage: no per-step refresh while a run is active (the row updates when a turn ends), and the banner is not saved or shown after a restart.
- Saved conversations (4a) do not remember which one a tab had open across a restart, and have no archive UI (`archived` is stored, never set), no search and no per-session model. No sessions per market.
- Markdown of a streaming answer is re-parsed each frame; cache it if long answers get slow.
- No choice of model in the pane: it uses the one chosen in Settings ▸ AI.
- Not yet looked at in the running app on macOS or Linux; the gallery pictures are Windows renders.
