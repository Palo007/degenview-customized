# MCP guidance

## Threads and authorization

- Only `src/mcp/` may use async: one current-thread Tokio runtime on the `mcp-server` thread for
  rmcp/axum. Keep it egui-free; `host/mcp/mod.rs` bridges stateful workspace access.
- Tools validate and enqueue `mcp::bridge::Request`; `DegenViewApp::tick_mcp` hands it to its
  domain's `host::mcp::<domain>::run` on the app thread. Tool/HTTP threads never lock
  `TabSlot`/`ChartWorkspace` or write SQLite. A domain gets the parts of the app it reaches (an
  `McpTabs` view of the tabs, a store, a host), never `DegenViewApp`.
- Authorize each call from fresh `McpShared` state. Map every tool in `tools::required_permission`
  and test direct-call denial. Unmapped routed tools never run (`call_tool` fails closed;
  `every_routed_tool_has_a_permission_and_an_unmapped_name_is_not_run` fails the build), and
  `the_tool_list_and_its_permissions_are_pinned` holds the whole list.

- `tools/list` returns every tool with a permission mapping, whatever the credential holds: a stateless
  server cannot tell a client that kept the list that a grant changed it. Never filter it by
  permission again. The call is what is authorized (`run_tool`), and `with_permission` marks each
  tool with the permission it needs (description, `_meta.degenview`). A new tool needs no extra step.
  See [implementation](../mcp-implementation.md#as-built-every-tool-is-listed).
- Parse tool timeframes through `chart::control::parse_timeframe` / `Timeframe::parse`.
  Keep the legacy `1H` spelling readable. Return `INVALID_ARGUMENT` with the parse message
  and `TIMEFRAME_GRAMMAR` (also in descriptions), and write result labels with
  `Timeframe::label`. See [Market data](market-data.md#timeframes).

## Adding a tool

In its domain (`chart`, `alert`, `pine`, `paper`, `portfolio`, `market` for watchlists, `replay`,
`snapshot`):

1. Name and permission: a `const` with the domain's other names (`mcp/tools.rs` or
   `mcp/<domain>/tools.rs`), its arm in `tools::required_permission` (a new `Permission` if no
   grant fits) and its row in `the_tool_list_and_its_permissions_are_pinned`.
2. The handler in the domain's `#[tool_router]`: it takes `Caller(client): Caller` beside its
   `Parameters`, checks every argument, then `self.bridge.call(&client, permission,
   <Domain>Command::…, REQUEST_TIMEOUT)`. A tool that needs no app thread (search, quotes) skips the
   bridge.
3. The command: a variant of the domain's command enum (`mcp::<domain>`) and its arm in that
   enum's `Confirm::gate` (see Confirmation).
4. The app-thread work: its arm in `host::mcp::<domain>::run`; reuse an `McpReply` variant or add one.
5. Results: a field that takes a closed set of words (a status, a kind) is an enum
   (`wire_words!` in `mcp::types`, snake_case), never a `String` set from a literal.

Both matches are exhaustive, so a missing step does not compile. `app/mcp.rs` and
`mcp/bridge.rs` change only for a new domain: an `McpCommand` variant (and its `from_domain!`
entry and `McpCommand::domain` arm), its arms in the app's `run_mcp_command` and
`confirmation_summary`, and its router in `DegenViewMcp::new`.
- Persist before publishing shared state. Store/log only SHA-256 token verifiers, never tokens.
  `McpShared::authenticate` carries a match across its lock gap as the client id, re-checking the
  verifier; never a list index.
- Settings holds the store lock: its MCP UI returns `McpAction`s for `McpHost::queue`; never call
  `McpHost::apply` inside the Settings closure.

## Sealed trust state

- `mcp.settings`, `mcp.permissions` and every `mcp_client` row are HMAC-sealed under a Keychain key
  (`mcp::transport::seal`, `keychain::mcp_seal`); a bare verifier would let anyone who can write the SQLite file
  add a credential.
- Write them only via `McpHost::persist` (`Store::save_mcp_state`: all three plus `mcp.seal` in one
  savepoint, rewritten from memory, never patched). Never `set_mcp_settings`,
  `set_mcp_global_permissions` or `replace_mcp_clients` for a trust change. `last_used_ms` is
  unsealed on purpose, so the usage save may use `replace_mcp_clients`.
- New access-deciding field: add to `mcp::transport::seal::Sealed` plus a case in `every_trust_field_is_covered`.
- The co-pilot's session credential (`mcp::session`, `McpShared::grant_session`) is deliberately
  not sealed and not persisted: it lives in memory only, holds only a verifier, is never in
  `clients()`, the Settings list or `take_usage_update`, and dies with its `SessionGrant` (the end
  of the run) or the process. With nothing written there is nothing for a SQLite writer to forge,
  so the seal does not apply. It is checked by the same `authenticate_from`, accepted from a local
  peer only (never `remote`), holds the fixed `COPILOT_PERMISSIONS` whatever the global cap, and
  `needs_approval` always asks it about `Gate::Ask` and `Gate::AskRemote` commands, except a Pine
  script draft write (`degenview_update_pine_script`), which runs unasked. Never add a way to make one
  persistent, listable or remote.
- A session may bring **run-scoped tools** (`SessionOptions.run_tools`, `mcp::session::RunTools`): tools
  that work on something only that run owns (the Pine Studio assistant's private draft). They are
  listed and called through the same server with the run's own token and by no other credential, need no
  permission (their credential may hold none: `pine_assistant_permissions()` is empty, so the run
  sees nothing of the user's charts, alerts or trading), run on a blocking thread, and get a flag set
  when the client hangs up or cancels. `grant_session_for` refuses a name that a routed tool has. The
  audit and rate limits apply as for any call. `host::copilot::tools::connect_as` mints the
  credential and adds their names to the link's `allowed_tools`.
- Sealing is off in tests, every debug build (new code identity per rebuild = Keychain prompt every
  launch), and `--release --features dev-unsealed-mcp` builds started with `DEGENVIEW_NO_KEYCHAIN`;
  other release builds ignore that variable, never rely on it there. Test with
  `McpHost::load_with_keys` and a shared `MemoryBackend`. See
  [Sealed credentials](../mcp-implementation.md#sealed-credentials).

## Cancellation, audit, limits

- A dropped bridge call cancels its queued `Request` (`CancelOnDrop`); keep it in
  `BridgeClient::call`. rmcp keeps a handler alive after the client leaves, so keep `call_tool`'s
  race against `context.ct`; never spawn work outliving the tool's future without a drop guard.
  Stateless `notifications/cancelled` arrives as a separate POST: `call_tool` registers calls in
  `McpShared::calls()`, `cancel::honour_cancellations` cancels them. That layer sits outside the
  concurrency cap, inside the bearer check.
- `AuditGuard` in `call_tool` (`mcp/audit.rs`) records every `tools/call`; any new way to end a call
  goes through it. Rows hold only what `audit.rs` allows (id-shaped ids, a code), never an argument
  value or `McpError::message()`. `McpHost::tick` writes the log, not request threads; Settings and
  the activity sheet read `McpHost::activity()`, never SQLite. Filtering/paging: `model::mcp::activity`
  (pure, tested); a new outcome or row kind needs a `McpActivityStatus` there. `mcp_audit` is
  local-only in `sync::record::policy`.
- Rate limits: `mcp/transport/limits.rs`, applied in `require_bearer`. Bad tokens may get 429; a valid token
  is never refused for others' failures. `transport::serve` (not `axum::serve`) accepts connections
  so header, time and connection limits hold; add limits there.

## Confirmation

- Classify each new command in its domain's `Confirm::gate` (`mcp::<domain>`, an exhaustive match;
  `Gate::Ask` and `Gate::AskRemote` carry the tool's name for the log). If it asks: describe it in
  `host::mcp::<domain>::describe` with a summary from `host::mcp::confirmation`, from what the app
  knows of the target, never agent text (missing target: own error, unasked); add its tool to
  `confirm::GATED_TOOLS`; say so in the tool description.
- A summary names its action with a `model::mcp::operation::Operation`, never a string:
  `Operation::wire` is the English line a client is told and the log keeps, `label` and `question`
  are the user's words in the language in use. The target and note are written with `tr!` by whoever
  builds the summary; a new command adds a variant with all three.
- The gate runs on the app thread before dispatch, never waits: it answers `CONFIRMATION_REQUIRED`
  and the agent repeats the call. Exception: a session credential (the co-pilot) does not repeat;
  `BridgeClient::call` waits for the answer and re-issues the call itself (see `docs/copilot.md`).
  "Allow for this chat" never covers `Gate::Ask` commands. "Always allow" (the co-pilot's saved rules, `copilot.allowRules`) is the same allowance kept on this Mac: it reaches a run only through `SessionOptions.allowed`, so only `needs_approval`'s session branch of `Gate::AskRemote` reads it. Never read a rule for `Gate::Ask`, for a remote credential or for an outside client. An approval is consumed by its call; never widen it beyond the
  exact command and client. An "all" command records what it resolved to in `Summary::with_scope`,
  so approval never covers later additions. Only `Summary::client_line` (the action) may reach a
  client's response; target text can name things the credential may not read.
- Approval is decided by `confirm::needs_approval(shared, client_id, command)`, never `gate` alone.
  `remote_allowed` credential: asked about every change (`Gate::Ask`, `Gate::AskRemote`), "ask before
  high-impact requests" setting ignored. Local: `Gate::Ask` only, never with the setting off. An
  `AskRemote` command also needs a `Confirm::plain_summary` (read through `confirm::remote_summary`),
  else it is refused, not run unasked. Turning the setting off drains only local questions
  (`ConfirmationBook::drain_where`).

## Tools

- Price alerts: plan against `AlertHost` in `host/mcp/alert.rs`, enqueue `AlertRuntimeCommand`; never
  write alert tables or reimplement the sheet's rules (build a `model::alert::draft::PriceAlertDraft`,
  as the sheet does). The snapshot is up to 1 s old and shared per frame, so commands carry an
  `AlertPrecondition` (`Create`: id free, below the cap, no identical alert; `Unchanged`: alert still
  matches the planned base) checked by `AlertEngine::apply`. Refusals land in `rejected_commands`
  and surface as `CONFLICT` via `AlertCommand::CommandOutcome`. Never use snapshot `revision` as
  a precondition (moves on every quote and delivery). An unqueueable save is an error, never "queued".
- Read saved scripts through `mcp::pine` with `ScriptStore` and compiler on a worker. Read
  chart-private state via `ChartWorkspace::pine_instance_views` on the app thread.
  `degenview_list_pine_alerts` shows stored `state` and runtime `cannot_run` when an active
  script failed. Absence can mean it hasn't run. Reports and alert history require real results.
- Apply validated saved scripts and inputs via `ChartWorkspace::{insert_script,
  edit_script}` for undo, never `add_script` (it asks a person for `confirm` inputs). Drafts stay in the editor.
- Run revision-checked `mcp::pine::{update_draft, save_script}` on the app thread via
  `McpTabs::find_in_pine_studios`, then `PineStudio::adopt_external_text`. Saves compare
  `open_disk_state` with disk via `ScriptStore::save_if_unchanged` and refuse unresolved
  external conflicts. Keep live revision checks and script file writes on the app thread.

- Read-only script tools: `mcp/pine/tools.rs` and `mcp/pine/scripts.rs` with `ScriptStore` and compiler
  on a worker; chart-private Pine state via `ChartWorkspace::pine_instance_views` on the app
  thread. Never invent reports or alert history.
- `degenview_list_pine_alerts` reports `state` as stored and, beside it, `cannot_run` from
  `PineSubscriptionHost::failure` for an active alert whose script does not compile or stopped with
  a runtime error. Absent also means the app has not run it yet (its chart not open since launch).
- Scripts on charts: `ChartWorkspace::{add_pine_instance_to,
  change_pine_instance,remove_pine_instance_from}` (take the undo step); validate scripts and inputs
  with `mcp::pine` before queuing; apply only saved text, never the draft.
- Pine edits: revision-checked `mcp::pine::{update_draft,save_script}` on the app thread
  (`host::mcp::pine`, reaching the Pine Studio through `McpTabs::find_in_pine_studios`), then
  `PineStudio::adopt_external_text`. Never bypass the live editor revision or write script files
  from a worker. Saves compare the file with what the editor last read
  (`PineStudio::open_disk_state`, `ScriptStore::save_if_unchanged`) and are refused during an
  unresolved external-change conflict; never `ScriptStore::save` from MCP.
- Drawings: a chart's drawings are the set of the market it shows (each market has its own, see
  `docs/drawing-tools.md`), so the tools list, add, edit and remove on that market. Plan from `ChartWorkspace::chart_data` with `mcp::chart::data`, commit via
  `apply_planned_drawings` (pointer's path, one undo step); tool threads never read `Chart.drawings`
  or `Chart.candles`. Validate in `mcp::chart::drawings` before queueing; never edit a locked drawing.
  `degenview_add_drawings` draws 34 tools (`McpDrawingTool`): the one- and two-point lines, boxes and
  text, plus the three-point Fibonacci extension and channel, parallel/flat/disjoint channels and the four
  pitchforks, and the five Elliott waves (4 to 6 points, the app's own `WaveKind::points`), and the
  ellipse, circle (centre and edge point), triangle, curve (two ends and a control point), polyline and path
  (2 to `MAX_OPEN_POINTS` = 32 points, `McpDrawingTool::accepts`), anchored VWAP, fixed range volume profile
  and anchored volume profile. Points come as
  `a`/`b` (old form) or as `points` (exact count, refused otherwise); the app's own constructors
  (`Drawing::build`) make the geometry, so no new drawing kind exists. A profile has no line: `color` sets its up and down bars (`style.profile.up/down`, alpha kept unless given), `width` its longest bar's share of the range in percent (5 to 60, `style.profile.width`), and `dash` (`solid`, `dashed` or `dotted`) styles its point of control and value area lines together
  (`style.profile.poc_dash` and `value_area_dash`; a listing shows it as `style.dash`)
  (`McpDrawingTool::is_profile`). `closed` (polyline only, 3 or more points, add and update) joins the last point to the first; a path has no closed flag; listings carry `closed` (null for other tools). `degree` sets an Elliott wave's
  labels (`style.pattern.degree`); `color` sets the stroke and, for text, a box's label and a wave, the text
  colour too; `text_color` overrides the text colour. `degenview_update_drawing` moves points with `a`/`b` (one or two
  points) or `points` (any drawing; exactly the count it has, checked against the rebuilt geometry,
  `DrawingEdit::points`). Same gate as every drawing write (`drawings.write`).
  Script panes: `NewDrawingArg.pane` is an instance id from the chart's `panes` (`degenview_list_charts`; `ChartData.panes`, the panes the card drew last). `plan_add_panes` files the drawing with `pane = instance.pane_ref()`; in a pane `price` is the indicator's value (any finite number) and `price_from` is refused; an unknown pane lists the chart's. `degenview_list_drawings` returns `pane: {instance_id, name}` (null on the price chart); `degenview_update_drawing` never changes a pane. The co-pilot's ghosts stay main-only.
- AI mark: `plan_add` and `plan_add_news` set `Drawing::set_ai(true)` on everything a client adds
  (`Label::ai`, see `docs/drawing-tools.md`). `degenview_list_drawings` returns `ai` per drawing and takes
  `only_ai`. `degenview_clear_ai_drawings` (`ChartCommand::ClearAiDrawings`, `drawings.delete`) removes every
  unlocked AI drawing as one undo step and is `Gate::Ask`, so it asks of everyone and never offers "Allow for this
  chat". Its question lists the count and the locked ones that stay, and its scope is the ids it would remove.
- Ghost preview: `describe` for `AddDrawings` and `EditDrawing` runs the same `plan_add`/`plan_edit` the call
  will run (a drawing that cannot be placed is refused unasked) and attaches `Summary::ghost`
  (`model::drawings::ghost::Ghost`: workspace id, chart id, the planned drawings under ids from
  `GHOST_ID_BASE`), plain data built on the app thread. `ConfirmationHost::ghosts` lists those of the open
  questions; `app::mcp::show_ghosts` hands them to each workspace every frame (`ChartWorkspace::set_ghosts`) and
  `DrawingFrame::with_ghost` paints them at 40% opacity over the chart's own, out of reach of the pointer. They go
  when the question is answered or runs out, because nothing else holds them.
- `degenview_elliott_projections` (same params as `elliott_check`, `model::analysis::elliott_forecast`): takes
  a count IN PROGRESS (2 to `n-1` points; a finished count is refused), checks the prefix against the
  hard rules its finished waves decide, and only if valid adds `projection` (targets, time marks, price
  and time invalidation from `elliott_projections::project_elliott`). `degenview_plan_elliott_drawings`
  (`mcp::chart::elliott_plan`, `model::analysis::elliott_plan`) takes 1 to 4 scenarios and returns the
  `folder` name plus the `drawings` for ONE `add_drawings` call (read-only, nothing drawn, at most 14);
  its `add_drawings_arguments` is `{folder, drawings}`, ready to send unchanged. `degenview_add_drawings` takes
  an optional `folder` (a name, cleaned to 60 characters): the whole set is filed in the chart's folder of
  that name, or in a new one when there is none (`data::plan_add_in`), AI-tagged, in the same one undo step
  and one approval (`ChartCommand::AddDrawings.folder`, also in the ghost preview).
  Both need `charts.candles.read`, so they sit in the co-pilot's and the helpers' read sets already.
- `degenview_chart_features` and `degenview_elliott_check` (`mcp::chart::analysis`, pure maths in
  `model::analysis`) read the market's own candles like `get_candles`: the app thread only plans
  plain values (`ChartCommand::AnalysisData`, `host::mcp::chart::analysis_data`), the analysis runs on the
  tool thread. Both need `charts.candles.read`; drawings are added only with `drawings.read` and script
  outputs only with `charts.read` (re-checked after the call), so nothing behind a missing grant
  is returned. Script plots are never read from a constructed chart's bars (reported per indicator).
  `chart_features` takes an optional `timeframe` (`1W`, `1D`, `4h`, any Timeframe text; a bad one is
  refused naming the grammar): the app thread answers `ChartCommand::AnalysisTarget` (market, chart
  timeframe, replay position; it never fetches) and the tool thread fetches that timeframe through
  `shared.candle_fetch()` on the provider's work lane, like `get_market_candles`. The chart's series
  and timeframe are untouched; indicators and drawings are left out (`fetched_data`). The newest
  `count_back` bars (or up to 2000 with `from`/`to`) are read, cut at replay. `model::analysis::timeframes::analysis_timeframes`
  picks the higher, middle and lower timeframes of a chart's (1h: 1D, 4h, 1h; 1D: 1W, 1D, 4h).
  `chart_features` puts `meta.detector` in every answer: the rules version (`"1"`, bumped whenever a rule or
  default changes what an input reports) and the effective parameters, so the same input gives the same
  JSON. `include: ["patterns"]` adds candlestick candidates (`model::analysis::candles`): a capped table
  `{i, t, name, side, note: "candidate"}` over the newest 20 bars, off by default to keep the answer small.
  Pivots, structure labels and divergences are tested not to change when later bars arrive
  (`model/analysis/lookahead_tests.rs`).
  Some of that list is shared with other charts: each drawing function calls
  `follow_shared_drawings` first (the app refreshes tabs after the MCP tick), `DrawingInfo::sync`
  reports the mode, new drawings take the user's setting, and removal questions say what other
  charts lose. See [Shared drawings](../drawing-tools.md#shared-drawings).
- `degenview_get_candles` returns the market's own candles, not constructed bars. Indicator readings
  use the drawn bars (`ChartWorkspace::constructed_bars` for Heikin Ashi, Renko etc.), never raw
  candles.
- Search/quotes (`mcp/market/tools.rs`) run on tool threads, no bridge: `McpShared::market_search`;
  a `QuoteLease` on the app's quote feed (`attach_quotes`), released on drop. Watchlist tools use the
  bridge and `WatchlistStore::edit_list`; never write watchlist rows from a tool thread. Second
  permissions (`get_watchlist` with `include_quotes`): `McpShared::allows`.
- Company data (`mcp/fundamentals`): the tool thread asks `FundamentalsHost::ask` and polls `peek`;
  never `view`/`known`, which register an egui window for repaints. Wait with a deadline, ask once
  (the service re-asks on its own schedule; asking again after an error repeats it), and re-check the
  grant afterwards. Advice for a missing key or SEC contact is written in `build`, not taken from
  `degenview_fundamentals::Error`. A figure not reported is `null`, never zero.
- `degenview_get_fear_greed` (CoinMarketCap's index) is no market: no `McpSource`, no bridge. It reads
  through `McpShared::fear_greed_fetch` on CoinMarketCap's lane and fails whole when its history fails.
- Live trading is unreachable: nothing under `src/mcp/` may mention `degenview_brokers` or
  `host::broker` (`host::broker::tests` fails the build). A tool reaching a real broker needs its
  own design, permission and confirmation, not a new arm here. See [Live trading](../broker-trading.md).
- Paper writes (`mcp/paper/tools.rs`, `host::mcp::paper::place_paper_order` and friends): only via
  `PaperHost::{submit,modify,cancel,close_position}`, `tradable_account` checked first (another
  Mac's account is never changed over MCP), each new write behind its own off-by-default permission.
  A paper `request_id` is bound to its order (another order under it: `CONFLICT`).
- Write tools never return data behind a read grant the caller lacks: paper writes drop the account
  without `paper.read` (re-checked after the write). Anything waited on is re-checked afterwards for
  every permission covering the final payload.

## Remote access

- The co-pilot reaches the server on loopback only. `McpHost::tick` keeps a loopback listener
  (port 0, never saved, `settings.enabled` untouched) while a session grant is alive and the
  user's server is off, and closes it when none is left; `McpHost::status` says Disabled meanwhile.
  A server the user bound to a network interface (TLS) is not used: the co-pilot reports "switch
  Remote connections off". No second bind path. That private listener is `sessions_only`
  (`McpShared::set_sessions_only`): a user's client token is refused on it. If it cannot bind the
  status is `Failed(reason)` (never `Disabled`) so the co-pilot's wait fails at once.

- Non-loopback: `BindMode::Interface(ip)`, one named address, TLS only, never `0.0.0.0` or `::`
  (`BindMode::interface` rejects them; a stored one fails the load). Sole gate: `Listen::check` in
  `McpServer::start_listening`, refusing before a socket opens any address `BindMode::interface`
  would refuse (the variant can be built directly), a missing certificate, or one for another
  address. Never add a bind path around it. `bind` is sealed but written only when not loopback, so
  old seals keep verifying.
- Certificate: `mcp::transport::tls` (`mcp-tls.pem` in the data directory; owner-only on Unix, DPAPI on Windows
  via `mcp::transport::tls_protect`). Only through `AtRest`: repaired on load, written via a fresh temp file,
  held to naming its recorded address, created under the `mcp-tls.lock` lock so processes share one
  identity; new steps go inside `load_or_create_locked`. `Host` list: `BindMode::allowed_hosts`, not
  the port. See "Remote access" in [implementation](../mcp-implementation.md).
- Origin: `McpShared::authenticate_from(token, peer)`, from the socket peer `transport::serve_with`
  records as `PeerAddr`, never a header. Credentials are local-only unless `McpClient::remote_allowed`
  (then anywhere, or only `allowed_cidrs` if set). Local = `Peer.local`: loopback or the address the
  connection arrived on (this Mac via the bound LAN address counts); use `Peer::of_connection`, never
  `is_loopback()`. A refused address looks like an unknown token (401, failed-auth bucket), records
  no use. No peer = remote. Never add a second way to authenticate.
- `McpClient::effective(global, remote_ceiling)` caps a `remote_allowed` client by
  `McpSettings::remote_ceiling` (default: every read-only permission), wherever it calls from. These
  client, settings and ceiling fields are sealed and omitted from the stored form while default, so
  old rows and seals read back unchanged.
- A queued `Request` carries its `Origin` (peer, `remote`, from `ClientIdentity`): pass the identity
  to `BridgeClient::call`, never a bare client id. `Request::run` re-checks the address
  (`accepts_origin`) and gives the origin to the gate (`needs_approval(.., remote_origin, ..)`);
  never decide "remote" at execution from the credential's current state alone.
- Remote failed sign-ins hit the address's own bucket first (`RateLimiter::failed_auth(peer, now)`,
  bounded table), then the shared one; one `AuthRefused` row per address per minute. Audit rows
  carry `peer` (empty for this machine), never a token or request content.
- Security card "Remote connections" (`ui/settings/mcp/security.rs`) saves nothing until `SetBind` is sent
  with an address `parse_interface` accepted. Fingerprint from `McpHost::tls_fingerprint`, never
  computed in the page. `detect_local_address` is a system call: on click only, never per frame.

## Verifying

`127.0.0.1:<port>/mcp` with seeded `mcp.settings`/`mcp_client` rows, throwaway `HOME`,
`DEGENVIEW_NO_KEYCHAIN=1` (seeded rows only load unsealed: debug build or
`cargo build --release --features dev-unsealed-mcp`), `Authorization: Bearer ...`.

See [implementation](../mcp-implementation.md) and [remaining work](../mcp-remaining-work.md).
