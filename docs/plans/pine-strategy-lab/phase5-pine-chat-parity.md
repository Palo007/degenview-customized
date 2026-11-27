# Phase 5: the co-pilot's chat features in the Pine Studio assistant

Owner's request (2026-11-25): "implement also in Pine Studio the ability to open previous
conversations and all the other elements from the copilot pane". This plan is decision-complete:
a worker executes one slice at a time, in order, with no further questions. Nothing here is code.

## TL;DR

- **What**: saved chats (several per script, menu, rename, delete, titles, restart recovery), the
  co-pilot's usage row, popover and limit banner, the slash pop-up with `/new` and `/compact`,
  compaction, the send queue, a per-chat model and effort, the model's questions (AskUserQuestion),
  the "Worked for Ns · model" working block with reasoning, and run logs per chat with "Copy run log
  path", all in the Pine Studio assistant panel.
- **How**: first move the co-pilot's reusable view pieces into `ui/kit/chat/` and generalise three
  co-pilot helpers (compaction point, summary job, title job) without changing the co-pilot's
  behaviour; then build the Pine features on them, one slice per feature.
- **Slices**: 11 (S1 to S11), strictly sequential (each builds on the previous one's types).
- **Effort**: large (11 commits; S1, S2 and S6 are the biggest).
- **Critical path**: S1 -> S2 -> S3 -> S4 -> S5 -> S6 -> S7 -> S8 -> S9 -> S10 -> S11.

## Context

### Ground truth (read before any slice)

- `AGENTS.md`, `docs/agent-guides/core.md`, `docs/agent-guides/ui-style.md`, `docs/copilot.md`
  (the reference for every feature ported here), `docs/ai-assistant.md` (the Pine panel as it is),
  `src/layout_tests.rs` (`pine_studio` may import every layer; `host`, `model`, `service` may not
  draw; `model` imports no I/O).
- Branch `feat/pine-studio-claude-code`, with the uncommitted S1 to S3 savings work present
  (`src/pine_studio/ai/resume.rs`, `src/pine_studio/ai/usage.rs`, `Ended.cli_session`,
  `Ended.usage`, `cli::cli_model`). Treat it as the starting point.

### The Pine panel today (verified)

- `src/pine_studio/ai/mod.rs`: `Assistant` (state: `script_id`, `turns: Vec<Turn>`, `mode`,
  `input`, `streaming`, `steps: Vec<Entry>`, `proposal`, `plan`, `review`, `notice`, `prefs`,
  `cli_chat`, `last_usage`, `chat_usage`, private `run: Option<Run>`), `Run`, `Finished`,
  `Assistant::{reset, clear, set_mode, rewind_last, start_agent, start_cli, begin, stop, poll, end,
  finish, propose}`. The text box is disabled while a request runs (`panel.rs` composer,
  `add_enabled(!ai.is_running(), …)`).
- `src/pine_studio/ai/prompt.rs`: `Mode` (serde: `ask`, `planning`, `edit`; `plan` is an alias of
  Ask), `Turn { User(String), Assistant { text, mode } }` (not serde), `build_messages` resends only
  the last `HISTORY_TURNS` = 6 turns and the current script.
- `src/pine_studio/ai/history.rs`: setting `ai.history` =
  `{"conversations":[{"script_id","used_ms","turns":[{"role":"user","text"},{"role":"assistant","text","mode"}]}]}`,
  one conversation per script; caps 30 conversations, 40 turns, 40k chars a turn, 120k a
  conversation, 1M total. Used by `ai/host.rs` (`ai_restore_history`, `ai_persist_history`,
  `ai_forget_history`), by `src/host/settings/mod.rs:255-265` (Settings ▸ AI ▸ Clear saved
  conversations) and by `studio_tests.rs` (`saved_turns` and the tests at lines 778-863).
  `ai.history` is listed as local-only in `src/sync/record/policy.rs:350`.
- `src/pine_studio/ai/host.rs`: `ai_begin_frame`, `ai_setup`, `ai_action` (all `PanelAction`s),
  `ai_send` (builds `ToolBox`, messages, then `start_agent` or `start_cli`), `ai_cli_model`,
  `ai_cli_job` (already writes a run log at `runlog::next_path(&root, "pine-studio", now)` when
  `prefs.copilot_run_logs`). `src/pine_studio/commands.rs:325` calls `ai_forget_history(id)` when a
  script is deleted.
- `src/pine_studio/ai/cli.rs`: `run_cli` maps only `TextDelta`, `ToolStart`, `ToolResult`,
  `Session`, `Usage`; every other `AgentEvent` is dropped (`_ => {}`). `ClaudeCodeBackend::new(exe)`
  is built without `with_replies`, so the model cannot ask. `cli_model(picked, mode,
  supports_effort)`: Auto = Ask Sonnet low, Edit Sonnet medium, Plan Opus high.
- `src/pine_studio/ai/agent.rs`: `Progress { Text, Said, ToolStarted, ToolDone }` (derives `Eq`),
  `Ended`. The HTTP loop has no reasoning, no usage, no questions.
- `src/pine_studio/ai/panel.rs`: `Setup`, `PanelAction` (derives `Eq`), `show` (header 38 pt, body,
  composer 128 pt), `header_bar` ("Assistant" label, model chip, trash "Start over", close),
  `transcript`, `steps_view`, `tool_step`, `thinking`, `assistant_message`, `reply_actions`,
  `composer` (box, Ask|Plan|Edit segmented, Manual/Auto chip, Send/Stop, the "Sent to …" line and
  the S3 usage line under it).
- `src/pine_studio/workspace.rs:296` draws the panel:
  `ai_panel::show(ui, &mut assistant, ai.setup, ai.script_name)`.
- `PineStudio.shared` is a `SharedStore` (`Arc<Mutex<Store>>`); `crate::model::pine::script::now_ms()`
  gives epoch ms.

### Co-pilot pieces reused (verified)

- `model::copilot`: `SessionSummary { id, title, updated_ms }`, `DEFAULT_TITLE` ("New chat"),
  `session::INTERRUPTED` ("Interrupted: degenview closed before the reply finished."),
  `session::MAX_TITLE_CHARS` (80), `normalize_title`, `title_request`, `TITLE_SYSTEM`,
  `UsageTotals` (serde, `add`, `context`, `reset_context`, `is_empty`), `TurnUsage`, `LimitNotice`
  (Copy, Eq), `model_title`, `Pick { model: Option<String>, effort: Option<Effort> }`, `Effort`
  (`ALL`, `value`, `label`, `parse`), `Question`, `Reply` (Eq), `Command`, `parse_command`,
  `SUMMARY_PREFIX`, `AUTO_COMPACT_TOKENS` (150 000; re-exported only under `cfg(test)` today),
  `SlashCommand`, `slash_matches(text)`, `is_exact_command(text)`, `completion`, `SLASH_COMMANDS`
  (10 commands, re-exported only under `cfg(test)` today). Name clash to mind:
  `model::copilot::Draft` (ask picks) vs `pine_studio::ai::tools::Draft` (the script copy); import
  the former by path.
- `host::copilot::compact::{Compaction::start(ctx, backend, model, earlier, point), Compaction::poll,
  Compaction.point, serialise, summarise(backend, model, earlier, cancel, limit), TIMEOUT}`;
  `host::copilot::title::{spawn(ctx, backend, store, id, user, reply), generate, TITLE_MODEL}`;
  `host::copilot::history::new_id()` (128-bit hex).
- `service::llm::backend::Replies` (`Clone`, `give`, `take`), `ClaudeCodeBackend::{with_replies,
  with_effort, with_run_log}`; `service::llm::claude_code::runlog::{root, next_path}`.
- Views, all `pub(super)` in `ui/copilot/` and tied to its `View`/`Action`:
  `usage.rs` (`show`, `banner_text`, `table`, `row`, `popover`, `grid`, `FOOTER`), `ask.rs` (`card`
  pushes `Action::AnswerAsk`, `answered`, `rect_id`, `OTHER`/`SKIP`/`SEND`), `composer.rs`
  (`Slash`, `slash_keys`, `slash_popup`, `complete`, `pickers`, `chip`), `mod.rs` (`SHOWN_TITLE`,
  `shown`, `header_bar` with the inline rename field, `session_menu`), `transcript.rs`
  (`working_label`, `working_block`, `compaction_marker`, `queued`, `note`, `ROW_HEIGHT`,
  `TRACE_INDENT`, `INDICATOR`). Tests in `ui/copilot/tests.rs` read the egui ids
  `"copilot-usage-row"`, `("copilot-chip", name)`, `("copilot-ask-other", id, 0usize)`,
  `.with(("trace-open", running))`, `ask::rect_id`, `usage::banner_text`, `usage::table`,
  `transcript::working_label`; no test reads the slash pop-up's ids.
- Co-pilot call sites to rewrite in S1: `workspace/copilot.rs:350` (`title::spawn`), `:552`
  (`Compaction::start`), `ui/copilot/composer.rs:35,157` (`is_exact_command`, `slash_matches`),
  `host/copilot/compact.rs` tests (lines 246-298), `host/copilot/tests.rs:667` and
  `model/copilot/compaction_tests.rs` (`compaction_point`, unchanged API).

### Decisions made (with the reason)

1. **Chats are per script, not global.** Every request sends the open script; a chat about another
   script would hand the model the wrong script mid-conversation, the CLI resume is keyed to the
   script, and a deleted script's chats must go with it. The menu lists the open script's chats
   only; opening a script reopens the chat of that script that was opened last (`opened_ms`).
2. **Storage stays in the one local setting `ai.history`**, new shape (`chats`). The old
   `conversations` field is read, migrated and never written again. No new key, so
   `sync/record/policy.rs` and Settings' clear keep their meaning. Migrated chats get the
   deterministic id `legacy-<script_id>` (idempotent if read twice before a write). Downgrade: an
   older build reads the new shape as empty and only loses data if it then writes, acceptable
   before a release.
3. **Pine keeps its own `Turn` model** (text plus mode, with the proposal and plan logic around it)
   instead of the co-pilot's `Message`/`Part` transcript; porting the panel to `Transcript` is a
   rewrite with no user benefit. `Turn` gains `Interrupted { mode }` (S2) and `Summary(String)`
   (S7). The pure chat library lives beside `Turn` in `pine_studio/ai/history/` (as `history.rs`
   does today), because `model/` may not import `pine_studio`.
4. **Shared views move to `src/ui/kit/chat/`** (today `ui/kit/chat.rs`, already "shared with the
   Pine Studio assistant"): usage strip, ask card, slash pop-up, chat title menu, working header,
   summary divider, queued bubble. Each takes an id `prefix` ("copilot" or "ai"); ids are built with
   `format!("{prefix}-…")`, which hashes exactly like the old `&str` literals, so the co-pilot's
   egui ids and its tests stay identical. No `pub use … as old_name`; every call site is rewritten.
5. **Claude-Code-only features** (the UI and docs say so, the API path degrades cleanly): usage row
   and limit banner (the API path reports no usage: the strip is absent), `/compact` and automatic
   compaction (the API path resends only six exchanges; `/compact` there answers with a notice and
   is not in the pop-up), the model's questions, reasoning text, the effort chip, the haiku title
   job (the API path names a chat from its first question, locally), run logs. Saved chats, the
   menu, `/new`, the send queue and the "Worked for" header work on both paths.
6. **Run logs reuse `AiPrefs.copilot_run_logs`** (no Pine twin): one switch, relabelled "Keep
   Claude Code run logs" with a caption naming both users. Pine logs are named by chat id instead
   of `pine-studio`.
7. **Per-chat pick**: `model` and `effort` saved with the chat, both optional. No model = the
   default `AiPrefs.pine_claude_code_model` (default `auto`, so Auto per mode stays the default); no
   effort = the mode's effort ("Auto"). Picking a Claude Code model in the menu sets the chat's
   pick and also the default for new chats (what the menu does today, kept).
8. **The send queue is memory only** (the co-pilot saves its queue per tab): a Pine message is
   about the script as it is when sent, and replaying it after a restart against a changed script
   would surprise. Each queued item keeps the mode it was typed in.
9. **The queue waits while a proposal or a plan waits** for the user: sending would drop them
   (`begin` clears `proposal` and `plan`). It goes on once they are applied, discarded or approved.
10. **Interrupted replies**: the message is saved as `pending` when a request starts; on the first
    store read of a process a leftover `pending` becomes `User(text)` + `Interrupted { mode }`,
    drawn with `session::INTERRUPTED` and an "Ask again" button. Partial streamed text is not
    checkpointed (the trail was never saved).
11. **Compaction for Pine**: a `Turn::Summary` marker; `build_messages` puts
    `SUMMARY_PREFIX + "\n" + summary + "\n\n"` in front of the first user message of the replayed
    window. The summary job gets a Pine-specific system prompt and the chat's model (Auto resolves
    to Sonnet), no effort. The point rule is the co-pilot's, shared through one pure function.

### Self-review (gap analysis; the Metis sub-agent was not available to this planner)

- **Contradiction resolved**: "New chat is a draft until first send" vs "run log named by chat id":
  `ai_send` mints the id before it builds the job and writes the chat only when the request starts.
- **Lost-text bug found and fixed**: today a failed request puts its message back only when the box
  is empty (`mod.rs:584`), and Stop overwrites the box (`mod.rs:477`). With typing allowed during a
  run, both now put the message at the front of the queue, held, when the box is not empty (S6).
- **Frame performance**: the chat menu never parses JSON per frame; the host re-reads the listing
  only when `history::store::epoch()` moved or the script changed (S2). No `Path::exists` per frame
  for the run log (S10).
- **Static recovery flag in tests**: `recover_once` runs once per process, so tests call
  `history::store::recover_stored` directly (as `host/copilot/history.rs` tests do).
- **AskUserQuestion with an empty permission set**: the backend answers `can_use_tool` for the ask
  itself (`claude_code/mod.rs:300-320`), independent of MCP permissions; a live check is added (S9).
- **First request of a chat that fails or is stopped**: the chat has no turns; it is deleted and the
  panel is a draft again (the message is back in the box or the queue), so no empty chat lingers.
- **Scope creep refused**: chart tools, helpers, workflows, web tools (see Must NOT have).

## Work Objectives

### Core objective

The Pine Studio assistant panel offers the conversation features of the chart co-pilot pane,
adapted to Pine requests, on both backends where the backend allows, without changing the
co-pilot's behaviour.

### Deliverables

- `src/ui/kit/chat/` (shared chat widgets) with the co-pilot rewired to them.
- `src/pine_studio/ai/history/` (saved chats, migration, recovery, store access).
- Pine panel: chat title menu, usage strip, working header, queue, slash pop-up, compaction,
  effort chip, ask cards, "Copy run log path".
- Docs: `docs/ai-assistant.md` (new section "Chats in the Pine panel" and edits), `docs/copilot.md`
  (Files table), one fragment `changes/pine-assistant-chats.md`.

### Definition of done

- `cargo check --all-targets` clean.
- `cargo test --lib` passes (corpus excluded).
- `cargo clippy --all-targets -- -D warnings` clean.
- `rustfmt --edition 2024 --check <file>` clean for every changed `.rs` file. Never `cargo fmt`.
- Gallery pictures looked at: `DEGENVIEW_GALLERY_DIR=<dir> cargo test --lib pine_studio::ai::gallery -- --ignored`
  and `DEGENVIEW_GALLERY_DIR=<dir> cargo test --lib copilot -- --ignored`.

### Must have

- Old `ai.history` data loads into chats without loss; Settings' clear empties it; nothing syncs.
- Every co-pilot test passes with only import paths changed.
- Every state drawn: empty, draft, running, queued, held, compacting, failed, interrupted, long
  title, narrow panel, light and dark.

### Must NOT have (with the reason)

- **Chart tools and approval cards**: a Pine request's credential has an empty permission set
  (`pine_assistant_permissions`); it reaches only its draft tools, so nothing ever asks approval.
- **Helper agents**: they read charts and news for the co-pilot; a Pine request has no chart or web
  tools to hand them.
- **Chart workflows** (`/dispatch`, `/best-of-n`, `/elliott`, …): chart and research tasks built on
  helpers and web tools.
- **Drawings, ghost, Explain range, news notes**: chart-only surfaces.
- **The view block**: a Pine request already carries the script and its diagnostics.
- **Web tools**: not offered to Pine runs; a possible later item ("look up Pine documentation"),
  needs the owner's yes.
- No new crates, no `Cargo.toml`/`Cargo.lock` change, no `cargo fmt`, no `pub use … as old_name`,
  no guessed menu widths (`kit::fitted_menu` only), no blue, no gradients or shadows outside
  menus and popovers, no `egui::Spinner` (use `kit::loading::LoadingIndicator`).

## Verification Strategy

Zero human intervention: every check is a command or a picture the worker reads itself.

- Window and unit tests through the existing rigs: `pine_studio/ai/studio_tests.rs` (`Rig`,
  scripted HTTP provider), `pine_studio/ai/cli.rs` tests (`StandIn` backend emitting `AgentEvent`s,
  `through_the_assistant`), `ui/copilot/tests.rs` (screen harness, ids unchanged).
- Pictures: the Pine gallery (`pine_studio/ai/gallery.rs`, `Scene::save(label)`) and the co-pilot
  galleries. The worker opens the PNGs with the Read tool and checks: menus end one row inset after
  their longest label, no blue, flat surfaces, nothing clipped at the narrow width.
- Never launch the app (owner's rule). Live CLI checks are `#[ignore]` tests the owner runs.

## Execution Strategy

Strictly sequential; one slice = one commit. After each slice: `cargo check --all-targets`, the
slice's test filter, `cargo clippy --all-targets -- -D warnings`, `rustfmt --edition 2024` on the
changed files, then commit. Docs for a slice are part of its commit; the changelog fragment is S11.

| Slice | Depends on | Size | Status |
| --- | --- | --- | --- |
| S1 Shared chat widgets and generalised helpers (no behaviour change) | none | L | Done (in the working tree, not yet committed) |
| S2 Saved chats: data, migration, recovery, host wiring | S1 | L | Done (in the working tree, not yet committed) |
| S3 Chat menu: New chat, open, rename, delete, titles | S2 | M | Done (in the working tree, not yet committed) |
| S4 Usage row, popover and limit banner, saved per chat | S3 | M | Done (in the working tree, not yet committed) |
| S5 Working block: reasoning, "Worked for Ns · model" | S4 | M | Done (in the working tree, not yet committed) |
| S6 Composer: slash pop-up, `/new`, send queue | S5 | L | Done (in the working tree, not yet committed) |
| S7 Compaction: `/compact` and automatic | S6 | M | Done (in the working tree, not yet committed) |
| S8 Model and effort per chat | S7 | M | Done (in the working tree, not yet committed) |
| S9 The model asks you (AskUserQuestion card) | S8 | M | Done (in the working tree, not yet committed) |
| S10 Run logs per chat, "Copy run log path" | S9 | S | Done (in the working tree, not yet committed) |
| S11 Docs pass, gallery review, changelog fragment | S10 | S | Done (in the working tree, not yet committed) |

## TODOs

### S1. Shared chat widgets and generalised helpers (no visible change)

**What to do**

1. `git mv src/ui/kit/chat.rs src/ui/kit/chat/mod.rs`. Keep `user_bubble`, `take_send_key`,
   `mono_block` there. Add private children `usage`, `ask`, `slash`, `chats`, `working`, re-exported
   from `chat/mod.rs`; extend `src/ui/kit/mod.rs:53` (`pub use chat::{…}`) with every new public
   name below, so callers write `kit::usage_strip`, `kit::ask_card`, and so on.
2. `src/ui/kit/chat/usage.rs` (moved from `src/ui/copilot/usage.rs`, which is deleted):
   - `pub fn usage_strip(ui: &mut Ui, prefix: &str, usage: &UsageTotals, limit: Option<&LimitNotice>)`
     (the old `show`: banner when `limit` is some, row when `!usage.is_empty()`).
   - `pub fn usage_banner_text(limit: &LimitNotice, utc_offset_secs: i64) -> String` (old
     `banner_text`), `pub fn usage_table(usage: &UsageTotals) -> Vec<[String; 5]>` (old `table`).
     `row_job`, `section`, `row`, `popover`, `grid`, `FOOTER`, `HEADINGS` stay private.
   - The row's rect id becomes `egui::Id::new(format!("{prefix}-usage-row"))` (same hash as
     `"copilot-usage-row"` for the co-pilot).
   - Co-pilot `ui/copilot/mod.rs:163`: `kit::usage_strip(&mut strip_ui, "copilot", view.transcript.usage(), view.transcript.limit().as_ref())`.
3. `src/ui/kit/chat/ask.rs` (moved from `src/ui/copilot/ask.rs`, deleted):
   - `pub const ASK_OTHER`, `ASK_SKIP`, `ASK_SEND` (old `OTHER`, `SKIP`, `SEND`).
   - `pub fn ask_rect_id(prefix: &str, part_id: u64, label: &str) -> Id` =
     `Id::new((format!("{prefix}-ask-rect"), part_id, label.to_owned()))`.
   - `pub fn ask_card(ui: &mut Ui, prefix: &str, part_id: u64, questions: &[Question]) -> Option<Reply>`:
     the old `card` minus `request_id` and `actions`; it returns the reply instead of pushing
     `Action::AnswerAsk`. Every `Id::new(("copilot-ask…", …))` inside becomes
     `Id::new((format!("{prefix}-ask…"), …))` with the same tuple shape (grep the file for
     `"copilot-` and convert each one).
   - `pub fn ask_answered(ui: &mut Ui, questions: &[Question], reply: &Reply)` (old `answered`).
   - Co-pilot `ui/copilot/transcript.rs`: where `ask::card(…)` was called, call
     `kit::ask_card(ui, "copilot", part_id, questions)` and push
     `Action::AnswerAsk(request_id.to_owned(), reply)` when it returns `Some`; `ask::answered` ->
     `kit::ask_answered`.
4. `src/ui/kit/chat/slash.rs` (moved out of `src/ui/copilot/composer.rs`):
   - `pub struct SlashOpen { pub matches: Vec<SlashCommand>, pub selected: usize }` (old `Slash`).
   - `pub fn slash_keys(ui: &mut Ui, draft: &mut String, input: Id, commands: &[SlashCommand]) -> Option<SlashOpen>`
     (old `slash_keys`; reads `focused` itself from `input`).
   - `pub fn slash_lock(ui: &mut Ui, input: Id)` (the `set_focus_lock_filter` block,
     `composer.rs:106-119`).
   - `pub fn slash_popup(ui: &Ui, input: Id, above: Rect, open: &SlashOpen) -> Option<usize>`.
   - `pub fn slash_complete(ctx: &egui::Context, draft: &mut String, input: Id, command: &SlashCommand)`
     (old `complete`).
   - Ids derive from the input: `input.with("slash-selected")`, `input.with("slash-dismissed")`,
     Area `input.with("slash-popup")` (no test reads the old ones).
   - `ui/copilot/composer.rs` keeps `show`, `can_send`, `pickers`, `model_options`, `chip` and calls
     the kit functions with `&SLASH_COMMANDS`.
5. `src/model/copilot/composer.rs`:
   - `pub const COMPACT_COMMAND: SlashCommand` and `pub const NEW_COMMAND: SlashCommand` (the two
     existing literals); `SLASH_COMMANDS` starts `[COMPACT_COMMAND, NEW_COMMAND, …]`.
   - `pub fn slash_matches(commands: &[SlashCommand], text: &str) -> Vec<SlashCommand>` and
     `pub fn is_exact_command(commands: &[SlashCommand], text: &str) -> bool` (a list parameter,
     same rules). The file's tests pass `&SLASH_COMMANDS`.
   - `src/model/copilot/mod.rs`: re-export `SLASH_COMMANDS`, `COMPACT_COMMAND`, `NEW_COMMAND` and
     `AUTO_COMPACT_TOKENS` without `#[cfg(test)]`.
6. `src/ui/kit/chat/chats.rs` (moved out of `src/ui/copilot/mod.rs`):
   - `pub struct ChatsMenu<'a> { pub prefix: &'a str, pub placeholder: &'a str, pub chats: &'a [SessionSummary], pub current: Option<&'a SessionSummary>, pub idle: bool, pub has_run_log: bool }`
     (`placeholder`: the header word for a draft, "Co-pilot" for the co-pilot).
   - `pub enum ChatsAction { New, Open(String), Rename(String), Delete, CopyRunLogPath }`.
   - `pub struct ChatsTitle { pub action: Option<ChatsAction>, pub renaming: bool }`.
   - `pub fn chats_title(ui: &mut Ui, menu: &ChatsMenu<'_>) -> ChatsTitle`: the left part of the old
     `header_bar` (inline rename field, or title label plus the chevron `icons::button` and
     `session_menu`), ids `Id::new((format!("{prefix}-rename"), &current.id))` and
     `Id::new((format!("{prefix}-rename-edit"), &current.id))`. `SHOWN_TITLE`, `shown` and
     `session_menu` move here, private. Rows and order unchanged.
   - Co-pilot `header_bar` calls it, maps `ChatsAction` to its `Action`s (`New`->`NewChat`,
     `Open`->`OpenSession`, `Rename`->`RenameSession`, `Delete`->`DeleteSession`,
     `CopyRunLogPath`->`CopyRunLogPath`) and returns early when `renaming`, as today.
7. `src/ui/kit/chat/working.rs` (moved out of `src/ui/copilot/transcript.rs`):
   - `pub const CHAT_ROW_HEIGHT`, `CHAT_TRACE_INDENT`, `CHAT_INDICATOR` (the values of
     `ROW_HEIGHT`, `TRACE_INDENT`, `INDICATOR` in `transcript.rs`, which then uses these and drops
     its own).
   - `pub fn working_label(running: bool, worked_ms: i64) -> String` (moved as is).
   - `pub fn working_header(ui: &mut Ui, id: Id, running: bool, worked_ms: i64, model: Option<&str>, default_open: bool) -> bool`:
     the header row of the old `working_block` (chevron, candle indicator while running, label,
     "· model"); the open choice stays under `id.with(("trace-open", running))`; returns whether the
     block is open. `working_block` keeps drawing the trace and calls it with
     `default_open = running || message.status != Status::Done`,
     `model = message.model.as_deref().map(model_title)` (as `String`, passed `as_deref()`).
   - `pub fn chat_note(ui: &mut Ui, text: &str, color: Color32)` (old `note`).
   - `pub fn summary_divider(ui: &mut Ui, id: Id, summary: &str)` (old `compaction_marker` body;
     open state under `id.with("open")`; the co-pilot passes `Id::new(("copilot-compaction", message_id))`).
   - `pub fn queued_bubble(ui: &mut Ui, text: &str, held: bool) -> bool` (old `queued`; true when
     the cross was clicked; the co-pilot then pushes `Action::Unqueue(index)`).
8. `src/model/copilot/compaction.rs`: `pub enum TurnKind { User, Reply, Marker }` and
   `pub fn compaction_point(kinds: &[TurnKind]) -> Option<usize>` (the body of today's
   `Transcript::compaction_point` without the running check; `KEEP_TURNS`, `KEEP_ABOVE` unchanged).
   `Transcript::compaction_point` returns `None` while running, else the free function over its
   messages (User for user messages, Marker when `compaction()` is some, Reply otherwise).
   Re-export `TurnKind` and `compaction_point` from `model/copilot/mod.rs`.
9. `src/host/copilot/compact.rs`: `Compaction::start(ctx, backend, model, system: &'static str, earlier, point)`
   and `summarise(backend, model, system: &str, earlier, cancel, limit)`; `AgentTurn.system` is
   `system.to_owned()`. Thread name `chat-compact`. `workspace/copilot.rs:552` and the file's tests
   pass `COMPACT_SYSTEM`.
10. `src/host/copilot/title.rs`:
    `pub fn spawn(ctx: &egui::Context, backend: Box<dyn AgentBackend>, user: String, reply: String, fallback: Option<String>, write: impl FnOnce(&str) -> bool + Send + 'static)`.
    `Ok(title)` -> `write(&title)`; `Err` -> log `"DegenView: could not title a chat: {error}"`, then
    `write(&fallback)` when `fallback` is some; repaint when `write` returned true.
    `workspace/copilot.rs:350` passes `None` and `move |title| history::set_generated_title(&store, &id, title)`.
11. `src/model/copilot/title.rs`: `pub const MAX_TITLE_CHARS: usize = 80` (moved from
    `session.rs`, which imports it) and `pub fn clean_title(text: &str) -> String` (whitespace
    collapsed to single spaces, cut to `MAX_TITLE_CHARS` chars; the code inside `Library::rename`,
    which now calls it). Grep `MAX_TITLE_CHARS` and fix every use.
12. Docs, `docs/copilot.md`: the Files row `src/ui/copilot/usage.rs` becomes `src/ui/kit/chat/`
    "Shared chat widgets (also used by the Pine Studio assistant): usage strip and popover, limit
    banner, ask card, slash pop-up, chat title menu, working header, summary divider, queued
    bubble, `user_bubble`, `mono_block`, `take_send_key`"; drop the `src/ui/kit/chat.rs` row; at
    line 325 write `ui/kit/chat/usage.rs` for `ui/copilot/usage.rs`.

**Must NOT do**: change a pixel, text, id, row order or behaviour of the co-pilot; widen
`ui/copilot` visibility; leave a `foo.rs` beside `foo/`.

**References**: `src/ui/copilot/{usage.rs, ask.rs, composer.rs:1-227, mod.rs:158-329, transcript.rs:187-417}`,
`src/ui/kit/chat.rs`, `src/ui/kit/mod.rs:12,53`,
`src/model/copilot/{composer.rs, compaction.rs, title.rs, session.rs:23,246-261, mod.rs:35-50}`,
`src/host/copilot/{compact.rs, title.rs}`, `src/workspace/copilot.rs:350,552`,
`src/ui/copilot/tests.rs` (imports lines 1 and 100, uses at 535-567 and 926-1054).

**Tests**
- Existing `cargo test --lib copilot` and `cargo test --lib layout` pass with only import paths
  changed (`ui/copilot/tests.rs` imports `kit::{working_label, usage_banner_text, usage_table,
  ask_rect_id, ASK_SEND, ASK_OTHER, ASK_SKIP}`; `ask_rect_id("copilot", part_id, label)`).
- New, `model/copilot/compaction_tests.rs`: `the_point_rule_works_on_bare_turn_kinds`
  (`[User, Reply, User, Reply, User, Reply]` -> `Some(2)`; `[User, Reply]` -> `Some(2)`;
  `[User, Reply, Marker]` -> `None`; `[]` -> `None`).
- New, `model/copilot/composer.rs`: `a_shorter_list_offers_only_its_commands`
  (`slash_matches(&[NEW_COMMAND], "/")` names `["/new"]`; `is_exact_command(&[NEW_COMMAND], "/compact")` is false).
- New, `model/copilot/title.rs`: `clean_title_collapses_spaces_and_cuts_at_80`.
- New, `host/copilot/title.rs`: `a_failed_title_writes_the_fallback_and_none_writes_nothing`
  (a backend returning `Err`; `write` sends what it got on a channel; with `Some("Local")` the
  channel yields "Local" within 2 s, with `None` it yields nothing within 300 ms).

**Acceptance criteria**
- `cargo check --all-targets`, `cargo test --lib copilot`, `cargo test --lib layout`,
  `cargo clippy --all-targets -- -D warnings` pass; `rustfmt --edition 2024 --check` on changed files.
- `test ! -e src/ui/copilot/usage.rs && test ! -e src/ui/copilot/ask.rs && test ! -e src/ui/kit/chat.rs`.
- `grep -rn '"copilot-' src/ui/kit/chat` finds nothing (ids come from the prefix).
- Co-pilot pictures (`gallery_of_the_copilot`, `gallery_of_the_composer`, both `-- --ignored` with
  `DEGENVIEW_GALLERY_DIR`) rendered before and after the slice look the same (open
  `copilot_done_dark`, the slash and usage pictures side by side).

**QA scenarios**
- Happy: in the co-pilot harness, "/c" shows the pop-up with "/compact" only, Tab completes
  "/compact ", the usage row opens its popover (existing tests).
- Failure: an ask card answered with Skip makes the co-pilot push
  `Action::AnswerAsk(request_id, Reply::Skipped)` (existing skip test).

**Commit**: "Share the co-pilot's chat widgets so the Pine Studio assistant can use them".

### S2. Saved chats: data, migration, recovery, host wiring

User-visible result: several chats per script exist in storage; opening a script reopens its last
chat; a reply cut by a restart shows as interrupted. The UI keeps today's header (trash "Start
over" now deletes the open chat and leaves a draft); the menu comes in S3.

**What to do**

1. `git mv src/pine_studio/ai/history.rs src/pine_studio/ai/history/mod.rs`; add
   `history/store.rs` and `history/tests.rs` (`#[cfg(test)] mod tests;`; move the old inline tests
   there and adapt them). `pub mod history;` in `ai/mod.rs` stays.
2. `prompt.rs`: `Turn` gains `Interrupted { mode: Mode }` ("the app closed before the reply").
   `build_messages` maps it to `ChatMessage::assistant(INTERRUPTED.to_owned())`
   (`crate::model::copilot::session::INTERRUPTED`) so roles keep alternating.
3. `history/mod.rs` (pure; no store, no egui). Data shape, all `#[serde(default)]`:
   ```
   Library { chats: Vec<Chat>, #[serde(skip_serializing)] conversations: Vec<Legacy> }
   Legacy  { script_id: String, used_ms: i64, turns: Vec<Stored> }          // the old shape
   Chat    { id, script_id, title: String, created_ms, updated_ms, opened_ms: i64,
             turns: Vec<Stored>,
             #[serde(skip_serializing_if = "Option::is_none")] pending: Option<Pending> }
   Pending { text: String, mode: Mode, started_ms: i64 }
   Stored  (tag "role", lowercase): User { text } | Assistant { text, mode } | Interrupted { mode }
   ```
   `pub const KEY: &str = "ai.history"` (unchanged). Caps: `MAX_CHATS` 60 (by `updated_ms`, newest
   kept), `MAX_TURNS` 40, `MAX_TURN_CHARS` 40 000, `MAX_CHAT_CHARS` 120 000, `MAX_TOTAL_CHARS`
   1 000 000, title through `clean_title`. Functions on `Library`:
   - `pub fn settle(&mut self)`: migrate then trim. Migration: each `Legacy` with turns and no chat
     of id `legacy-<script_id>` becomes `Chat { id: "legacy-"+script_id, title:
     local_title(first user text).unwrap_or(DEFAULT_TITLE), created/updated/opened_ms: used_ms,
     turns, pending: None }`; `conversations` cleared.
   - `pub fn chat(&self, id) -> Option<&Chat>`; `pub fn latest(&self, script_id) -> Option<&Chat>`
     (largest `(opened_ms, updated_ms, id)` of that script); `pub fn summaries(&self, script_id,
     limit) -> Vec<SessionSummary>` (that script's chats, newest `updated_ms` first).
   - `pub fn create(&mut self, id, script_id, pending: Pending, now) -> bool` (title
     `DEFAULT_TITLE`; no-op if the id exists); `pub fn begin(&mut self, id, pending, now) -> bool`
     (sets `pending`, `opened_ms`); `pub fn save(&mut self, id, turns: &[Turn], now) -> bool`
     (turns, `pending = None`, `updated_ms`, trim; false when gone); `pub fn opened(&mut self, id,
     now) -> bool`; `pub fn rename(&mut self, id, title) -> bool` (`clean_title`, empty refused);
     `pub fn set_generated_title(&mut self, id, title) -> bool` (only while `DEFAULT_TITLE`);
     `pub fn remove(&mut self, id) -> bool`; `pub fn remove_script(&mut self, script_id)`;
     `pub fn retain_scripts(&mut self, exists: &dyn Fn(&str) -> bool)`; `pub fn recover(&mut self)
     -> bool` (each `pending` becomes `Stored::User { text }` + `Stored::Interrupted { mode }`,
     `pending = None`, `updated_ms = started_ms` if larger).
   - Trim rules: clip each text to `MAX_TURN_CHARS` ("…" appended), drop oldest turns over
     `MAX_TURNS`/`MAX_CHAT_CHARS`, then drop leading `Assistant`/`Interrupted` turns (a chat opens
     with the user); drop chats with no turns and no `pending`; sort by `updated_ms` desc, keep 60,
     then cut by `MAX_TOTAL_CHARS`.
   - `impl Chat { pub fn turns(&self) -> Vec<Turn> }`; `From<&Turn> for Stored` and back cover the
     new variant.
   - `pub fn local_title(question: &str) -> Option<String>`: `normalize_title` of the first
     non-empty line of the question.
4. `history/store.rs` (the only code that reads or writes `ai.history`; modelled on
   `host/copilot/history.rs`): a `static EPOCH: AtomicU64` (starts at 1) and
   `static RECOVERED: AtomicBool`; `read(&Store) -> Library` (`store.setting(KEY).unwrap_or_default()`
   then `settle()`); `write(&Store, &Library)` (removes the key when empty, bumps `EPOCH`);
   `update(store: &SharedStore, change)` under `crate::lock::lock`, calling `recover_once` first.
   Public: `epoch() -> u64`; `recover_stored(&Store) -> bool`;
   `pub struct Listing { pub chats: Vec<SessionSummary>, pub current: Option<SessionSummary> }`
   (`Default`, `Clone`, `PartialEq`); `listing(store, script_id, current: Option<&str>) -> Listing`
   (`MENU_LIMIT` = 30 rows); `latest(store, script_id) -> Option<Chat>`; `load(store, id) ->
   Option<Chat>`; `create`, `begin`, `save`, `opened`, `rename`, `set_generated_title`, `delete`,
   `delete_script`, `retain_scripts(store, known: &[String])` as thin wrappers returning `bool`;
   `clear(store: &Store) -> Result<(), String>` (removes the key, bumps `EPOCH`).
5. `ai/mod.rs` `Assistant` gains `pub chat_id: Option<String>` (none = a draft) and
   `pub chats: history::store::Listing`, `pub chats_epoch: u64`. `clear()` also sets
   `chat_id = None`. `rewind_last` accepts `[.., User, Interrupted]` like `[.., User, Assistant]`
   (mode from the `Interrupted` turn).
6. `ai/host.rs`:
   - Replace `ai_restore_history`, `ai_persist_history`, `ai_forget_history` with:
     `ai_open_latest()` (on a script change, after `self.ai.reset(open_id)`: load
     `store::latest`, set `turns`, `chat_id`, call `store::opened`), `ai_refresh_chats()`
     (`store::listing(&self.shared, script, chat_id)`, store `chats` and `chats_epoch`; if
     `chat_id` is some and `current` is none, the chat was deleted or cleared elsewhere:
     `self.ai.clear()` stops any run and the panel is a draft), `ai_save_chat()` (see below) and
     `ai_delete_script_chats(script_id)` (`store::delete_script`; `commands.rs:325` calls it).
   - `ai_begin_frame`: after the script check, `if history::store::epoch() != self.ai.chats_epoch
     { self.ai_refresh_chats() }` (no store read otherwise).
   - `ai_send`: before building the request, `let chat_id = self.ai.chat_id.clone()
     .unwrap_or_else(crate::host::copilot::history::new_id)`. Only after `start_agent`/`start_cli`
     succeeded (the assistant `is_running()`): `Pending { text: typed, mode, started_ms: now }`,
     then `store::create(…)` + `self.ai.chat_id = Some(chat_id)` for a draft, else `store::begin(…)`.
   - After `self.ai.finish(…)` (every outcome, not only when turns changed): `ai_save_chat()`:
     with turns, `store::save(id, &turns, now)` and `store::retain_scripts(known)` when the script
     list is non-empty (today's rule); with no turns (a first request that failed or stopped),
     `store::delete(id)` and `chat_id = None`.
   - Retry and EditLast keep calling `ai_save_chat()` after `rewind_last`.
   - `PanelAction::Clear` ("Start over"): if a chat is open, `store::delete(id)`; then
     `self.ai.clear()`.
7. `panel.rs` `transcript`: `Turn::Interrupted { .. }` draws a row: `Icon::Xmark` 12 pt in
   `theme::text_tertiary()` and `session::INTERRUPTED` in `kit::size::SUBHEADLINE`,
   `text_secondary`; when it is the last turn and nothing runs, the same "Ask again" icon button
   `reply_actions` draws (`icons::button(ui, Icon::Repeat, 22.0, theme::text_tertiary(), "Ask again")`)
   pushes `PanelAction::Retry` (no Copy button: there is no reply to copy).
8. `src/host/settings/mod.rs:255-265`: `ClearHistory` calls
   `crate::pine_studio::ai::history::store::clear(store)`; messages unchanged.
9. Docs, `docs/ai-assistant.md` "The panel, history and the model menu": replace the "Saved
   history" bullet with the new storage (shape, per script, caps, migration, recovery, local, never
   syncs) and point to the new section "Chats in the Pine panel" (created here, extended by later
   slices): storage, reopen last chat, interrupted replies.

**Must NOT do**: write the store from a frame without a user action or a finished request; read
the store every frame; keep the old `History` type or a second key; sync anything.

**References**: `src/pine_studio/ai/history.rs` (whole file: caps, `clip`, trim order, tests),
`src/host/copilot/history.rs` (epoch, `recover_once`, `update`, `Listing`, `new_id`),
`src/model/copilot/session.rs:280-315` (recover pattern), `src/pine_studio/ai/host.rs:70-96,294-336,338-432`,
`src/pine_studio/ai/mod.rs:246-307`, `src/pine_studio/ai/prompt.rs:57-64,259-293`,
`src/pine_studio/commands.rs:325`, `src/host/settings/mod.rs:255-265`,
`src/pine_studio/ai/studio_tests.rs:778-863`.

**Tests**
- `history/tests.rs` (pure):
  `an_old_one_per_script_history_becomes_one_chat_per_script` (the old JSON literal with two
  scripts -> two chats `legacy-s1`, `legacy-s2`, same turns and modes, titles from the first
  question, `serde_json::to_string` of the result has no `"conversations"`);
  `migrating_twice_changes_nothing`; `a_chat_round_trips_with_modes_interrupted_turns_and_pending`;
  `turns_and_characters_are_capped_oldest_first_and_a_chat_never_starts_with_a_reply`;
  `the_least_recently_updated_chats_go_first_over_the_count_and_the_total`;
  `a_pending_request_left_by_a_closed_app_becomes_an_interrupted_exchange`;
  `latest_is_the_chat_opened_last_for_that_script_only`;
  `summaries_list_only_the_scripts_chats_newest_first`;
  `saving_into_a_chat_that_is_gone_does_not_bring_it_back`;
  `a_generated_title_never_replaces_a_chosen_one`; `an_empty_rename_is_refused`.
- `history/store.rs` inline tests: `clear_removes_the_key_and_moves_the_epoch`,
  `recover_stored_marks_pending_requests_once` (second call returns false).
- `prompt.rs`: `an_interrupted_turn_is_replayed_as_a_short_assistant_message`.
- `studio_tests.rs` (rewrite the old history tests on `store::latest`/`store::load`; helper
  `saved_turns(rig)` reads `store::latest(&rig.shared, &script_id).map(|c| c.turns())`):
  `a_finished_reply_is_saved_and_comes_back_for_that_script_only`,
  `a_restarted_app_reopens_the_last_chat_of_the_script`,
  `start_over_deletes_the_open_chat_and_leaves_a_draft`,
  `deleting_a_script_deletes_its_chats`,
  `a_chat_cleared_in_settings_becomes_a_draft_on_the_next_frame`,
  `a_first_request_that_fails_leaves_a_draft_and_no_saved_chat`,
  `a_request_cut_by_a_restart_shows_interrupted_and_ask_again_sends_it`
  (write a chat with `pending` through `store`, call `store::recover_stored`, open the script:
  the last turns are `User("…")` and `Interrupted`, `Retry` starts a request with that text),
  `the_store_is_not_read_while_nothing_changes` (two frames with the same epoch leave
  `chats_epoch` unchanged and do not call `listing`; assert through `chats_epoch`).

**Acceptance criteria**
- `cargo test --lib pine_studio::ai` and `cargo test --lib settings` pass; check, clippy, rustfmt.
- `grep -rn "History::load\|ai_persist_history\|ai_restore_history" src` finds nothing.
- `grep -n '"ai.history"' src/sync/record/policy.rs` still matches (unchanged).

**QA scenarios**
- Happy: script A, ask "explain" (scripted reply "It plots RSI."); open script B; open A again: the
  exchange is back; `store::latest` has 2 turns and `pending` none.
- Failure: the old JSON `{"conversations":[{"script_id":"s","used_ms":5,"turns":[{"role":"assistant","text":"x","mode":"ask"},{"role":"user","text":"why?"},{"role":"assistant","text":"because","mode":"planning"}]}]}`
  loads as one chat `legacy-s` with turns `[User("why?"), Assistant{"because", Plan}]` (the leading
  reply dropped, `planning` read as Plan).

**Commit**: "Keep several Pine Studio assistant chats per script and mark replies cut by a restart".

### S3. Chat menu: New chat, open, rename, delete, titles

**What to do**

1. `panel.rs` `PanelAction`: remove `Clear`; add `NewChat`, `OpenChat(String)`,
   `RenameChat(String)`, `DeleteChat`, `CopyRunLogPath` (the last is wired in S10; until then the
   menu never offers it because `has_run_log` is false).
2. `panel.rs` `header_bar`, left to right: 12 pt space, the sparkles icon (as today), then
   `kit::chats_title(ui, &ChatsMenu { prefix: "ai", placeholder: "Assistant", chats:
   &ai.chats.chats, current: ai.chats.current.as_ref(), idle: !ai.is_running(), has_run_log:
   false })`, mapping `ChatsAction` to the new `PanelAction`s. When `renaming`, draw only the close
   button on the right and return. Otherwise the model chip (as today), then on the right: close
   (`Icon::Xmark`, "Hide the assistant") and, when `!ai.is_running()` and (`!ai.turns.is_empty()`
   or `ai.notice.is_some()`), `icons::button(ui, Icon::Plus, 24.0, theme::text_secondary(),
   "New chat")` pushing `NewChat`. The trash button goes.
3. `host.rs` `ai_action`:
   - `NewChat`: ignored while running; `self.ai.clear()` (keeps mode and input: "a new chat keeps
     the mode", as Start over did), `focus_input = true`, `ai_refresh_chats()`.
   - `OpenChat(id)`: ignored while running or when `id` is open; `store::load`; on `Some(chat)`:
     `self.ai.clear()`, `turns = chat.turns()`, `chat_id`, `mode = Mode::Ask`, `store::opened`,
     `scroll_to_end = true`, `ai_refresh_chats()`.
   - `RenameChat(title)`: `store::rename(open id, title)`.
   - `DeleteChat`: ignored while running; `store::delete(open id)`, `self.ai.clear()`.
   - Opening a chat or a new chat forgets `cli_chat` (already in `clear`).
4. Titles. `Run` and `Finished` gain `cli_exe: Option<PathBuf>`; `ai_cli_job` returns
   `Result<(CliJob, PathBuf), LlmError>` (the located exe); `Assistant::start_cli` takes
   `exe: PathBuf` and stores it in `Run`. After `finish` and `ai_save_chat()`, when the request
   ended well, the open chat's listing title is `DEFAULT_TITLE` and `turns` holds exactly one
   `User` turn and one `Assistant` turn:
   - local = `history::local_title(user text)`;
   - Claude Code (`cli_exe` some): `title::spawn(ctx, Box::new(ClaudeCodeBackend::new(exe)), user,
     reply, local, move |title| history::store::set_generated_title(&shared, &id, title))`
     (`shared` = a clone of `self.shared`);
   - API: `store::set_generated_title(id, local)` at once when `local` is some.
   The listing refreshes through the epoch on the next frame.
5. `studio_tests.rs` updates: `start_over_clears_the_conversation` becomes
   `new_chat_starts_a_draft_and_keeps_the_old_chat_in_the_menu`; tests that pushed
   `PanelAction::Clear` push `NewChat` (or `DeleteChat` where deletion was the point); gallery
   calls to `ai.clear()` stay (it is still the reset).
6. Docs, "Chats in the Pine panel": the header (title, chevron menu: New chat, the 30 newest chats
   of this script with the open one checked, Rename, Delete chat; disabled while a request runs;
   the "+" button), New chat as a draft until its first send, opening a chat starts in Ask, titles
   (haiku through Claude Code after the first reply, else or on failure the first question cleaned
   by `normalize_title`; a rename always wins). In "Ask, Plan and Edit modes" replace "Start over
   keeps the mode" with "New chat keeps the mode".

**Must NOT do**: allow switching, deleting or a new chat while a request runs; locate the CLI on
the frame a request ends (the exe comes from the run); put a confirm on Delete (the co-pilot has
none).

**References**: `src/ui/copilot/mod.rs:208-263` (the co-pilot's header as the model),
`src/workspace/copilot.rs:330-360,800-818` (title trigger, rename, delete),
`src/pine_studio/ai/panel.rs:167-207`, `src/pine_studio/ai/host.rs:174-256,404-466`,
`src/pine_studio/ai/mod.rs:157-187,393-413`.

**Tests**
- `studio_tests.rs`: `new_chat_starts_a_draft_and_keeps_the_old_chat_in_the_menu`;
  `a_draft_is_saved_only_when_its_first_message_is_sent`;
  `opening_a_chat_restores_its_turns_in_ask_mode`;
  `rename_changes_the_menu_and_delete_leaves_a_draft`;
  `switching_and_deleting_are_ignored_while_a_request_runs`;
  `an_api_chat_is_named_from_its_first_question` (ask "explain the rsi length please" ->
  title "Explain the Rsi Length Please" or what `normalize_title` gives; assert equality with
  `normalize_title`'s own output);
  `switching_scripts_opens_that_scripts_last_chat`;
  `the_menu_lists_only_the_open_scripts_chats`.
- `cli.rs` tests: `a_claude_code_request_keeps_the_exe_it_ran_for_the_title_job` (the `Finished`
  of a `start_cli` carries the exe given).
- Drawing: extend `the_panel_draws_in_every_state_at_a_small_size` with a renaming header and two
  saved chats.

**Acceptance criteria**
- `cargo test --lib pine_studio::ai` passes; check, clippy, rustfmt.
- `grep -n "PanelAction::Clear" -r src` finds nothing.
- Gallery scenes added and looked at: `chats-menu` (open menu with three chats, one checked, a
  60-character title cut with an ellipsis) and `rename` (the inline field); the menu ends one row
  inset after its longest row; light and dark, wide and narrow.

**QA scenarios**
- Happy: send "a" (reply "A"), New chat, send "b" (reply "B"): the menu lists two chats, the open
  one checked; open the first: its turns are `["a", "A"]`.
- Failure: a request runs; `OpenChat(other)` and `DeleteChat` change nothing (`chat_id` and turns
  unchanged, the store unchanged).

**Commit**: "Open, rename and delete earlier Pine Studio assistant chats from the panel's header".

### S4. Usage row, popover and limit banner, saved per chat (Claude Code)

**What to do**

1. `agent.rs` `Progress` gains `Limit(LimitNotice)`. `cli.rs` `run_cli`:
   `AgentEvent::RateLimit(notice) => emit(Progress::Limit(notice))`.
2. `ai/mod.rs` `Assistant`: replace `last_usage` and `chat_usage` with `pub usage: UsageTotals`
   (the open chat's) and `pub limit: Option<LimitNotice>`, plus private `limit_seen: bool`
   (reset in `begin`). `poll`: `Progress::Limit(n)` -> `limit = Some(n)`, `limit_seen = true`.
   `finish` `Ok`: `usage.add(&turn)` when reported; `if !limit_seen { limit = None }`. `clear()`
   resets both.
3. `history`: `Chat.usage: UsageTotals` (serde default: old saves load with none);
   `Library::save(id, turns, usage, now)` and `store::save(…, usage, …)` store it; opening a chat
   (S2 `ai_open_latest`, S3 `OpenChat`) restores `self.ai.usage = chat.usage`. The character caps
   ignore usage (it is a few numbers).
4. `panel.rs` `show`: between the header line and the body, as `ui/copilot/mod.rs:158-175` does:
   a child ui over the area from the header's bottom to the composer's top with
   `item_spacing.y = 0`, `kit::usage_strip(&mut strip_ui, "ai", &ai.usage, ai.limit.as_ref())`,
   and the body starts at `strip_ui.min_rect().bottom()` (clamped between header bottom and
   composer top). Remove the usage line under the composer (`panel.rs:1135-1149`).
5. Delete `src/pine_studio/ai/usage.rs` and `mod usage;` (its tests go with it; the co-pilot's
   `model/copilot/usage_tests.rs` covers the formatting).
6. Docs: "Claude Code: saving usage" replaces the "Usage line" bullet: the co-pilot's usage row
   under the header (`Context 45.2k / 1.0M · Sonnet 80.1k · ≈$0.12 (reference)`, amber and the
   new-chat hint above 200 000 context tokens, popover with the per-model table), saved per chat,
   Claude Code only (an API key reports no usage, so there is no row); the limit banner (amber
   warning, red rejection, reset time, until a turn finishes without one; not saved).

**Must NOT do**: compute cost locally; show a row on the API path; save the banner.

**References**: `src/ui/kit/chat/usage.rs` (S1), `src/ui/copilot/mod.rs:158-175`,
`src/model/copilot/usage.rs:40-120,257-290`, `src/pine_studio/ai/mod.rs:224-230,255-267,616-619`,
`src/pine_studio/ai/panel.rs:132-165,1135-1149`, `src/pine_studio/ai/cli.rs:194-265`.

**Tests**
- `cli.rs`: `a_rate_limit_warning_reaches_the_panel_and_a_clean_turn_clears_it` (stand-in emits
  `RateLimit(LimitNotice::from_status("allowed_warning", Some(1_800_000_000)).unwrap())`: after
  finish `limit` is some; a second request with no such event clears it).
- `studio_tests.rs`: `usage_is_saved_with_the_chat_and_restored_when_it_is_opened` (CLI stand-in
  with `Usage(TurnUsage{…})`; New chat has empty usage; opening the first chat brings it back);
  `the_usage_row_shows_only_after_a_claude_code_turn` (API path: no `ai-usage-row` rect stored).
- `history/tests.rs`: `an_old_chat_without_usage_loads_with_none`.

**Acceptance criteria**
- `cargo test --lib pine_studio::ai` passes; check, clippy, rustfmt.
- `test ! -e src/pine_studio/ai/usage.rs`; `grep -rn "last_usage\|chat_usage" src/pine_studio` empty.
- Gallery scenes `usage` (row closed), `usage-open` (popover: click the rect stored under
  `Id::new("ai-usage-row")`), `usage-long` (context 230 000: amber row), `limit-warning`, looked at.

**QA scenarios**
- Happy: one CLI turn with context 45 200 and window 1 000 000: the row reads
  `Context 45.2k / 1.0M · …`.
- Failure: a `rejected` limit event and the request failing with `LlmError::RateLimited`: the red
  banner shows above the row and the error card shows in the transcript.

**Commit**: "Show the co-pilot's usage row and limit banner in the Pine Studio assistant".

### S5. Working block: reasoning and "Worked for Ns · model"

**What to do**

1. `agent.rs` `Progress` gains `Reasoning(String)` and `Model(String)`. `cli.rs` `run_cli`:
   `ReasoningDelta(text) => emit(Progress::Reasoning(text))`, `Model(id) => emit(Progress::Model(id))`.
2. `ai/mod.rs`: `Entry` gains `Reasoning(String)`. `poll`: `Progress::Reasoning(t)` appends to the
   last entry when it is `Reasoning`, else pushes a new one (does not clear `streaming`).
   `pub struct Work { pub started_ms: i64, pub ended_ms: Option<i64>, pub model: Option<String>, pub ok: bool }`
   and `pub work: Option<Work>` on `Assistant`: set in `begin` (`started_ms` now, `ok` true; model:
   the API path passes `Some(request.model.clone())` through `start_agent`, the CLI path `None`);
   `Progress::Model(id)` sets `model = Some(model_title(&id))`; `end()` sets `ended_ms`; `finish`
   sets `ok = false` on `Err`, `stop()` sets `ended_ms` and `ok = false`. `clear()` and
   `rewind_last` drop it (like `steps`).
3. `host.rs` `ai_begin_frame`: while running, `ctx.request_repaint_after(Duration::from_secs(1))`
   so the seconds count.
4. `panel.rs`:
   - New `fn working(ui, ai, id) -> bool` used where `steps_view` is called today (latest exchange
     only): when `ai.work` is some and (running or `!ai.steps.is_empty()`), draw
     `kit::working_header(ui, id, running, worked_ms, work.model.as_deref(), running || !work.ok)`;
     when open, draw the steps inside a `Frame` with left margin `kit::CHAT_TRACE_INDENT`.
   - `steps_view` draws `Entry::Reasoning(text)` with `kit::chat_note(ui, text, theme::text_tertiary())`.
   - While running, `assistant_message` for the streaming reply skips `thinking()` when the text is
     empty (the header's candle indicator already says it works); the Edit "Writing the script…"
     row is unchanged.
5. Docs, `docs/ai-assistant.md` "The agent loop" ▸ "What the panel shows": the trail now sits under
   a "Working… 5s" / "Worked for 12s · Sonnet 5.5" header (open while running or after a failure,
   closed when done), reasoning text through Claude Code only; still the latest exchange only.

**Must NOT do**: save steps or reasoning; show the header on older exchanges; invent a model name on
the API path (it is the configured model id as typed).

**References**: `src/ui/kit/chat/working.rs` (S1), `src/ui/copilot/transcript.rs:320-417`,
`src/pine_studio/ai/panel.rs:415-447,616-748`, `src/pine_studio/ai/mod.rs:124-147,418-468,492-553`.

**Tests**
- `cli.rs`: `reasoning_joins_one_entry_until_a_tool_and_the_model_names_the_work`
  (Reasoning "a", "b", ToolStart, Reasoning "c" -> entries `[Reasoning("ab"), Tool, Reasoning("c")]`;
  `Model("claude-sonnet-5-5")` -> `work.model == Some(model_title(…))`).
- `studio_tests.rs`: `the_work_is_timed_and_marked_failed_after_an_error`;
  `a_stopped_request_leaves_the_block_open`; drawing at the small size with a running and a done
  block.
- Gallery scenes `working` (running, two tools, reasoning) and `worked` (done, closed).

**Acceptance criteria**: `cargo test --lib pine_studio::ai`; check, clippy, rustfmt; pictures
looked at (the header's model text is tertiary gray, no accent).

**QA scenarios**
- Happy: a CLI run with reasoning and two tools ends: the header reads "Worked for Ns · Sonnet 5.5",
  closed; a click opens it.
- Failure: an API request that fails after one tool: header "Worked for Ns · <model id>", open,
  the failed tool with its red cross.

**Commit**: "Show the assistant's reasoning and working time in Pine Studio".

### S6. Composer: slash pop-up, `/new`, send queue (both backends)

**What to do**

1. `ai/mod.rs`: `pub struct Queued { pub text: String, pub mode: Mode }`; `Assistant` gains
   `pub queue: Vec<Queued>` and `pub queue_held: bool` (true after Stop or an error: the queue
   waits for Send). `clear()` empties the queue and sets `queue_held = false`.
   - `stop()`: the stopped message goes back to the box when the box is empty, else to the front
     of the queue (`Queued { text, mode: run.mode }`); `queue_held = true`.
   - `finish` `Err` (not `Cancelled`): same rule (box when empty, else queue front);
     `queue_held = true`. `Cancelled` follows `stop()`'s rule.
   - `pub fn queue_ready(&self) -> bool` = `!is_running() && !queue_held && proposal.is_none()
     && plan.is_none() && !queue.is_empty()`.
2. `panel.rs`:
   - `PanelAction::Send` stays (the host reads `ai.input`); add `Unqueue(usize)`.
   - `fn commands(backend: PineBackend) -> &'static [SlashCommand]`: in S6 `&[NEW_COMMAND]` for both
     backends (S7 adds `/compact` on Claude Code).
   - `composer`: the text box is always enabled (no `add_enabled`). Before the box:
     `let slash = kit::slash_keys(ui, &mut ai.input, id, commands(setup.backend))`; Enter
     (`kit::take_send_key`) completes a half-typed command when the pop-up is open and the text is
     not `is_exact_command`, else sends when sendable. `sendable` = `setup.problem.is_none()` and
     (`!ai.input.trim().is_empty()` or (`!ai.is_running()` and `ai.queue_held` and
     `!ai.queue.is_empty()`)). Buttons on the right: while running, Stop then Send (enabled when
     the box has text, hover "Enter: queue it"); idle, Send (hover "Enter"). After the frame,
     `kit::slash_lock` when open and `kit::slash_popup(ui, id, frame_rect, &open)` -> complete.
   - `transcript`: after the streaming reply (or after the last turn when idle), each queued item
     as `kit::queued_bubble(ui, &item.text, ai.queue_held || !ai.is_running())`; a cross pushes
     `Unqueue(index)`. Labels come from the widget: "Queued" while something runs, "Not sent" when
     held or waiting for a proposal or plan.
3. `host.rs`:
   - `PanelAction::Send` -> `ai_submit(ctx)`: `text = input.trim()`; match
     `parse_command(&text)`:
     - `Some(Command::New)`: running -> `Notice::info("Stop the reply before starting a new chat.")`,
       text stays; else the `NewChat` handling (S3) and `input.clear()`.
     - `Some(Command::Unknown(_))` or a command not in `commands(backend)` (in S6 that includes
       `/compact`): `Notice::info(format!("Unknown command. Available: {}", names.join(", ")))`
       with the names of `commands(backend)`; text stays.
     - else: `input.clear()`; non-empty text -> `queue.push(Queued { text, mode: ai.mode })`;
       `queue_held = false`; `ai_pump(ctx)`.
   - `ai_pump(ctx)`: when `queue_ready()`: take the front, `self.ai.set_mode(front.mode)`, then
     `ai_send_text(ctx, front.text)`; when no request started (a notice was set), put it back at
     the front and set `queue_held = true`.
   - Refactor `ai_send` into `ai_send_text(ctx, typed: String)` (the body, with `typed` given;
     the refusals keep the text where it was: the caller decides). Retry, EditLast, Implement and
     ApprovePlan call it with their text directly (no detour through `input`, no queue).
   - `ai_begin_frame`: after `finish`/auto-apply, and each frame when `queue_ready()`: `ai_pump`.
     This also sends the queue once a proposal is applied or discarded, or a plan resolved.
   - `PanelAction::Unqueue(i)`: remove when in range.
   - Opening a chat, New chat, `/new`, Delete chat and a script switch clear the queue (through
     `clear()`).
4. Docs, "Chats in the Pine panel": slash pop-up (Up/Down, Tab, Enter, Esc, `/new`), the queue
   (typing while a reply runs, Queued/Not sent bubbles with a cross, held after Stop or an error
   until Send, waits while a change or plan waits, memory only, keeps each message's mode).

**Must NOT do**: send a queued message while a proposal or plan waits; lose a typed message on Stop
or an error; save the queue; list chart workflows in the pop-up.

**References**: `src/workspace/copilot.rs:449-526,673-700,820-833` (submit, pump, stop, retry),
`src/ui/copilot/composer.rs:25-135`, `src/ui/kit/chat/{slash.rs,working.rs}` (S1),
`src/pine_studio/ai/panel.rs:989-1150`, `src/pine_studio/ai/host.rs:174-256,338-432`,
`src/pine_studio/ai/mod.rs:470-489,557-592`.

**Tests**
- `studio_tests.rs` (scripted provider, a reply held open with a channel where needed):
  `a_message_typed_while_a_reply_runs_is_queued_and_sent_when_it_ends`;
  `queued_messages_go_in_order_and_keep_their_mode`;
  `stop_keeps_the_queue_and_send_with_an_empty_box_goes_on`;
  `an_error_holds_the_queue_and_keeps_both_messages` (box non-empty at failure: the failed message
  is the queue's front);
  `the_queue_waits_for_a_proposal_and_goes_on_after_discard`;
  `the_cross_removes_a_queued_message`;
  `slash_new_starts_a_draft_and_is_refused_while_running`;
  `an_unknown_command_stays_in_the_box_with_the_available_ones`.
- Panel drawing: Tab completes "/n" to "/new ", Esc closes the pop-up for that text, the pop-up
  lists only `/new` (screen harness as in `ui/copilot/tests.rs` composer tests).

**Acceptance criteria**: `cargo test --lib pine_studio::ai`; check, clippy, rustfmt; gallery scenes
`queued` (running + two queued), `held` (after Stop) and `slash` (pop-up open) looked at.

**QA scenarios**
- Happy: during a reply type "add an input" + Enter, then "and a plot" + Enter: two Queued bubbles;
  when the reply ends the first goes, then the second.
- Failure: Stop with "draft text" in the box: the stopped message becomes the front "Not sent"
  bubble, the box keeps "draft text", nothing is sent until Send.

**Commit**: "Queue messages and add the slash pop-up to the Pine Studio assistant".

### S7. Compaction: `/compact` and automatic (Claude Code)

**What to do**

1. `prompt.rs`:
   - `Turn::Summary(String)`.
   - `pub const PINE_COMPACT_SYSTEM: &str` = "You write a compact, factual summary of a
     conversation between a Pine Script author and a coding assistant, so that the conversation can
     continue from the summary alone. Output only the summary, as short plain paragraphs or
     bullets, no preamble. Keep the script's name, every function, variable, input and plot name,
     line number, setting, value and constraint the user stated, the changes that were made or
     proposed and whether they were applied, compile errors still open, the decisions taken and
     the questions still open. Say what was done, what is in progress and what comes next. Do not
     invent anything and do not call tools."
   - `build_messages`: find the last `Summary` at `k`; the window is `history[k+1..]` cut to the
     last `HISTORY_TURNS` (no summary: as today); after dropping leading assistant messages, prefix
     `format!("{SUMMARY_PREFIX}\n{summary}\n\n")` to the first user message of the window, or to
     the final `user_turn` message when the window has none.
   - `pub fn summary_source(turns: &[Turn]) -> Vec<ChatMessage>`: every turn up to the point as the
     model would read it (User as is; Edit replies through `without_script`; Ask and Plan replies as
     is; `Interrupted` skipped; a `Summary` as a user message `SUMMARY_PREFIX + "\n" + text`).
2. `ai/compaction.rs` (new, pure): `pub fn point(turns: &[Turn]) -> Option<usize>` =
   `model::copilot::compaction_point` over kinds (User; Assistant and Interrupted = Reply;
   Summary = Marker). `pub fn insert(turns: &mut Vec<Turn>, point: usize, summary: &str) -> bool`
   (false when `point > len` or the trimmed summary is empty).
3. `history`: `Stored::Summary { text }` (role `summary`); trimming keeps a leading `Summary`
   (only `Assistant`/`Interrupted` are dropped from the front); chars count the summary.
4. `ai/mod.rs` `Assistant`: `pub compaction: Option<host::copilot::compact::Compaction>` and
   private `compaction_len: usize` (turn count when it started). `pub fn is_busy(&self) -> bool` =
   running or compacting; every guard that used `is_running()` to refuse switching, `/new`, mode
   changes, the menus and `queue_ready` uses `is_busy()`. Stop drops the compaction (cancels it).
5. `panel.rs` `commands`: Claude Code -> `&[COMPACT_COMMAND, NEW_COMMAND]`, API -> `&[NEW_COMMAND]`.
   Transcript: `Turn::Summary(text)` draws `kit::summary_divider(ui, Id::new(("ai-compaction", index)), text)`;
   while compacting, a row with `LoadingIndicator::new().size(16.0)` and "Summarising earlier
   messages…" (subheadline, secondary) after the last turn. Stop is shown while compacting.
6. `host.rs`:
   - `ai_submit`: `Some(Command::Compact)` on the API path ->
     `Notice::info("/compact needs Claude Code. With an API key only the last six exchanges are sent, so a long chat stays small.")`,
     box cleared; on Claude Code -> queued like a message (`Queued { text: "/compact", mode }`).
   - `ai_pump`: a front `/compact` -> remove it, `ai_compact(ctx)`. Before sending any other
     front item on Claude Code: when `self.ai.usage.context() > AUTO_COMPACT_TOKENS` and
     `compaction::point(&turns)` is some -> `ai_compact(ctx)` first (the message stays queued).
   - `ai_compact(ctx) -> bool`: no point -> `Notice::info("Nothing to compact yet.")`, false;
     locate the CLI (`locate::locate(prefs.claude_code_path)`; an error -> `Notice::from_error`);
     model = `cli::cli_model(&effective_model, Mode::Ask, supports, None).0` (`effective_model` =
     the chat's pick or the default; in S7 before S8 it is `prefs.pine_claude_code_model`);
     `earlier = prompt::summary_source(&turns[..point])`;
     `Compaction::start(ctx, Box::new(ClaudeCodeBackend::new(exe)), &model, PINE_COMPACT_SYSTEM, earlier, point)`;
     `Err(report)` -> `Notice::failure(report)`.
   - `ai_begin_frame`: poll the compaction (`repaint_after(100 ms)` while it runs). `Ok(summary)`
     with `turns.len() == compaction_len` -> `compaction::insert`, `usage.reset_context()`,
     `cli_chat = None`, `ai_save_chat()`; then the queue may go on. `Err(Cancelled)` -> nothing.
     Other `Err` -> `Notice::from_error(&error)`, turns unchanged, `queue_held = true`.
7. Docs, "Chats in the Pine panel": `/compact` and automatic compaction (Claude Code only, why not
   on the API path, the marker "Earlier messages summarised", what is kept out of the summary, the
   150 000-token threshold, the summary's model, failure keeps everything, the next request starts
   a fresh CLI session).

**Must NOT do**: compact on the API path; insert a marker when the turns changed meanwhile; send
the script in the summary request (it is resent with every request anyway).

**References**: `src/model/copilot/compaction.rs` (S1 free function), `src/host/copilot/compact.rs`,
`src/workspace/copilot.rs:264-286,537-565`, `src/ui/copilot/transcript.rs:187-243` (now
`kit::summary_divider`), `src/pine_studio/ai/prompt.rs:259-293`.

**Tests**
- `ai/compaction.rs` inline: `the_point_keeps_the_last_two_exchanges_out`,
  `nothing_to_compact_after_a_fresh_marker`, `insert_refuses_an_empty_summary_or_a_bad_point`.
- `prompt.rs`: `the_summary_leads_the_first_replayed_user_message`,
  `a_summary_with_no_turns_after_it_leads_the_new_request`, `summary_source_drops_edit_scripts`.
- `history/tests.rs`: `a_summary_round_trips_and_may_open_a_chat`.
- `studio_tests.rs` (stand-in CLI backend for the job, as `host/copilot/compact.rs` tests do; add a
  test seam `Assistant::compact_backend: Option<Box<dyn Fn() -> Box<dyn AgentBackend>>>` behind
  `#[cfg(test)]`, mirroring `CopilotPane::test_backend`): `slash_compact_inserts_the_marker`,
  `a_long_context_compacts_before_the_next_message_is_sent`,
  `a_failed_summary_changes_nothing_and_holds_the_queue`,
  `stop_cancels_the_summary`, `slash_compact_on_the_api_path_explains`.

**Acceptance criteria**: `cargo test --lib pine_studio::ai`; check, clippy, rustfmt; gallery scenes
`compacting` and `compacted` (divider closed and open) looked at.

**QA scenarios**
- Happy: six exchanges (12 turns), `/compact`, the job answers "Gist.": the turns become the
  first eight turns, `Summary("Gist.")`, then the last two exchanges (the whole chat stays
  visible); the next request's first user message starts with
  "Summary of the earlier conversation (from degenview):" + newline + "Gist.".
- Failure: the job returns `Err(LlmError::Protocol("x"))`: an error card, turns identical, a
  queued message stays held.

**Commit**: "Compact long Pine Studio assistant chats with /compact and automatically".

### S8. Model and effort per chat (Claude Code)

**What to do**

1. `history`: `Chat.model: Option<String>`, `Chat.effort: Option<String>` (serde default,
   skipped when none); `Library::set_pick(id, &Pick) -> bool`, `Chat::pick() -> Pick` (unknown
   effort values dropped through `Effort::parse`, blank model dropped), and `create` takes the
   draft's `&Pick`. `store::set_pick`.
2. `ai/mod.rs`: `pub pick: Pick` on `Assistant` (`clear()` resets it to `Pick::default()`; opening
   a chat sets `chat.pick()`). `pub fn effective_model(&self) -> String` =
   `pick.model.clone().unwrap_or_else(|| prefs.pine_claude_code_model.clone())`.
3. `cli.rs` `cli_model(picked, mode, supports_effort, chosen: Option<Effort>)`: Auto -> model by
   mode as today, effort `chosen.unwrap_or(mode effort)`; a named model that thinks -> `chosen` or
   the mode's effort; one that does not -> none. `pub fn effort_applies(picked: &str, supports: Option<bool>) -> bool`
   (Auto, `sonnet`, `opus`, or `supports == Some(true)`). `host::ai_cli_model(mode)` passes
   `self.ai.effective_model()` and `self.ai.pick.effort`; S7's compaction passes `None`.
4. `panel.rs`:
   - `Setup` gains `effort: Option<Effort>` and `effort_applies: bool` (host fills them from the
     pick and `effort_applies`); the Claude Code chip label uses the effective model.
   - `PanelAction::SetEffort(Option<Effort>)`.
   - Header: after the model chip, only on Claude Code and when `effort_applies`, a quiet chip
     (same look as the model chip, `model_chip` reused with a different id) labelled
     `"Effort: Auto"` or `"Effort: High"`, opening `kit::fitted_menu` (anchor bottom start) with the
     rows "Auto" (shortcut text "Low to ask, Medium to edit, High to plan"), then `Effort::ALL`
     labels; the current one `current`. Disabled while busy (hover "Wait for the reply to finish").
   - The model menu's Claude Code rows mark the effective model as current.
5. `host.rs`:
   - `SetClaudeModel(model)`: as today (backend, default `pine_claude_code_model`, save prefs) plus
     `self.ai.pick.model = Some(model)` and `store::set_pick` when a chat is open.
   - `SetEffort(effort)`: ignored while busy; `self.ai.pick.effort = effort`; `store::set_pick`
     when a chat is open.
   - A draft's pick is written by `store::create` on its first send.
6. Docs: "Claude Code: saving usage" ▸ "Auto, per mode": the effort chip (Auto or a fixed level),
   per chat with the model, the menu's pick is also the default for new chats, old chats load with
   the defaults, Haiku has no effort chip.

**Must NOT do**: change the Auto rule; save a pick for a draft before its first send; offer effort
on the API path.

**References**: `src/pine_studio/ai/cli.rs:40-61,561-591`, `src/pine_studio/ai/host.rs:104-164,204-214,434-442`,
`src/ui/copilot/composer.rs:229-311` (effort menu rows), `src/model/copilot/session.rs:77-84,200-208`
(pick round trip), `src/workspace/copilot.rs` (`effort_for`, `effort_supported`).

**Tests**
- `cli.rs`: `a_chosen_effort_replaces_the_modes_effort_where_the_model_thinks`
  (Auto+High in Ask -> ("sonnet", High); "haiku"+High -> ("haiku", None)); `effort_applies_rules`.
- `history/tests.rs`: `a_pick_round_trips_and_unknown_values_are_dropped`.
- `studio_tests.rs`: `the_model_and_effort_are_kept_per_chat` (chat 1 opus+max, New chat starts
  from the default, reopening chat 1 restores opus+max); `a_drafts_pick_is_saved_with_its_first_message`;
  `the_effort_chip_is_hidden_for_haiku_and_on_the_api_path`.

**Acceptance criteria**: `cargo test --lib pine_studio::ai`; check, clippy, rustfmt; gallery scene
`effort-menu` (menu fits its rows) looked at.

**QA scenarios**
- Happy: pick Opus and Effort Max in chat 1, send: the turn's argv has `--model opus --effort max`
  (assert on the stand-in's received `AgentTurn.model` and the backend's effort through
  `ai_cli_model`).
- Failure: a saved chat with `"effort":"turbo"` opens with Effort Auto.

**Commit**: "Choose the model and effort per Pine Studio assistant chat".

### S9. The model asks you (AskUserQuestion, Claude Code)

**What to do**

1. `agent.rs` `Progress::Ask { request_id: String, questions: Vec<Question> }`. `cli.rs`
   `run_cli`: `AgentEvent::Ask { request_id, questions } => emit(Progress::Ask { … })`.
   `CLI_TOOLS` gains the sentence: "When a choice is the user's to make and you cannot reasonably
   decide it yourself (two valid designs, a value only they know), ask with AskUserQuestion
   instead of guessing; otherwise do not ask."
2. `ai/mod.rs`: `Entry::Ask { request_id: String, questions: Vec<Question>, reply: Option<Reply> }`;
   `Assistant.replies: Replies` (created once, `Default`); `poll` pushes the entry;
   `pub fn answer(&mut self, request_id: &str, reply: Reply)` sets the entry's reply and
   `self.replies.give(request_id, reply)`; `stop()`, `end()` and `clear()` mark open entries
   `Some(Reply::Skipped)` (the backend declines open questions itself on Stop).
3. `host.rs` `ai_cli_job`: `.with_replies(Some(self.ai.replies.clone()))`.
   `PanelAction::AnswerAsk(String, Reply)` -> `self.ai.answer(…)`.
4. `panel.rs`: open asks (reply none, running) draw below the working block and above the
   streaming text, each `kit::ask_card(ui, "ai", part_id, questions)` with
   `part_id = egui::Id::new(("ai-ask", request_id)).value()`; `Some(reply)` pushes `AnswerAsk`.
   Answered entries draw inside the working block with `kit::ask_answered`.
5. Live test (`#[ignore]`, in `cli.rs` tests beside the others that run the real CLI, if any; else
   in `studio_tests.rs`): `pine_claude_code_live_ask` runs haiku in Ask mode with the prompt "Ask me
   with AskUserQuestion whether to use RSI or MACD, then say which I picked", answers the first
   option through `Replies`, and checks the reply names it. Owner runs:
   `cargo test --lib pine_claude_code_live_ask -- --ignored --nocapture`.
6. Docs: "Claude Code in Pine Studio": the CLI now has the user's replies (AskUserQuestion); the
   card, Skip, Stop marks open questions skipped; questions and answers live in the trail and the
   CLI session, not in the saved chat; the API path has no questions.

**Must NOT do**: add AskUserQuestion to `--allowedTools`; give the Pine credential any permission;
save questions in `ai.history`.

**References**: `src/service/llm/claude_code/mod.rs:93-98,200-330`, `src/service/llm/backend.rs:36-49`,
`src/ui/kit/chat/ask.rs` (S1), `docs/copilot.md` "Questions and Always allow",
`tests/fixtures/claude_cli/ask_user_question.*`, `src/pine_studio/ai/cli.rs:28-38,194-265`.

**Tests**
- `cli.rs`: `a_question_reaches_the_panel_and_the_answer_goes_back_under_its_id` (stand-in emits
  `Ask`, then loops until `replies.take(id)` is some and emits the reply's label as text);
  `stop_marks_an_open_question_skipped`.
- `studio_tests.rs`: drawing a pending card at the small size; clicking the first option of a
  single-choice question (rect from `kit::ask_rect_id("ai", part_id, label)`) pushes `AnswerAsk`.

**Acceptance criteria**: `cargo test --lib pine_studio::ai`; check, clippy, rustfmt;
`grep -n "with_replies" src/pine_studio/ai/host.rs` matches; gallery scenes `ask` and `asked`
looked at.

**QA scenarios**
- Happy: two-option question, click "RSI": the stand-in receives `Reply::Answered` with "RSI" and
  the reply text arrives; the card turns into the quiet record.
- Failure: Stop while the card is open: the entry reads Skipped, the request is stopped.

**Commit**: "Let the Pine Studio assistant ask you questions through Claude Code".

### S10. Run logs per chat and "Copy run log path" (Claude Code)

**What to do**

1. `host.rs` `ai_cli_job(turn, effort, tools, chat_id: &str)`: the log path is
   `runlog::next_path(&root, chat_id, now_ms())` (was `"pine-studio"`), still only when
   `prefs.copilot_run_logs`. `ai_send_text` passes the id minted in S2.
2. `ai/mod.rs`: `pub run_log: Option<(String, PathBuf)>` (chat id, path), set when a CLI job with a
   log path starts; not cleared by `clear()` (it is keyed by chat id). `pub fn has_run_log(&self) -> bool`
   = the pair's chat id equals `chat_id` (no file-system call).
3. `panel.rs` header: `ChatsMenu.has_run_log = ai.has_run_log()`; `ChatsAction::CopyRunLogPath`
   -> `PanelAction::CopyRunLogPath`.
4. `host.rs`: `CopyRunLogPath` -> when the path exists, `ctx.copy_text(path.display().to_string())`
   and `Notice::info("Run log path copied.")`; else `Notice::info("This run kept no log.")`.
5. `src/ui/settings/claude_code.rs` `logs_row`: title "Keep Claude Code run logs"; caption "One
   file per run of the co-pilot or the Pine Studio assistant, with every message between DegenView
   and Claude Code, for troubleshooting. They stay on this computer, never sync, and the newest 50
   from the last 14 days are kept." Doc comment of `logs_row` likewise.
6. Docs: `docs/copilot.md` "Helper agents, the model chip and run logs": the switch's new name and
   that Pine runs log too (`<chat id>-<run>.ndjson`); `docs/ai-assistant.md` "Chats in the Pine
   panel": run logs and the menu row.

**Must NOT do**: add a second switch; call `Path::exists` per frame; log the MCP token (the backend
already redacts it).

**References**: `src/service/llm/claude_code/runlog.rs:25-83`, `src/pine_studio/ai/host.rs:444-466`,
`src/workspace/copilot.rs:436-442,640-650,919-924`, `src/ui/settings/claude_code.rs:484-498`.

**Tests**
- `studio_tests.rs`: `a_claude_code_run_logs_under_its_chat_id` (assert the `run_log` path's file
  name starts with the chat id; use a temp data dir if `runlog::root` needs one, else assert on
  `next_path` with a temp root through a small pure helper `run_log_path(root, chat_id, now)`);
  `copy_run_log_path_is_offered_only_for_the_open_chats_run`.
- Settings gallery or test that reads the label, if one exists (`grep -rn "Keep co-pilot run logs" src`
  must find nothing after the slice).

**Acceptance criteria**: `cargo test --lib pine_studio::ai` and `cargo test --lib settings`; check,
clippy, rustfmt; `grep -rn '"pine-studio"' src/pine_studio` finds nothing.

**QA scenarios**
- Happy: a CLI request in chat `abc…` with logs on: the menu has "Copy run log path"; choosing it
  puts `<data>/copilot-logs/<day>/abc…-1.ndjson` on the clipboard.
- Failure: logs off: no path, the row is absent.

**Commit**: "Keep Pine Studio assistant run logs per chat and copy their path from the chat menu".

### S11. Docs pass, gallery review, changelog fragment

**What to do**

1. `changes/pine-assistant-chats.md`, one line:
   `new: The Pine Studio assistant keeps several chats per script that you can reopen, rename and delete, and gains the co-pilot's usage row, message queue, /compact, model and effort per chat, and questions from Claude.`
   (Check `changes/` first: no fragment about this change exists today; `pine-studio-claude-code.md`
   and `pine-assistant-long-scripts.md` are other changes and stay as they are.)
2. `docs/ai-assistant.md`:
   - Status table: a row "Saved chats, usage row, queue, compaction, model and effort per chat,
     questions, run logs in the Pine panel (phase 5)" | "Done; live check of questions by the owner".
   - "Claude Code in Pine Studio": drop "with no replies" (questions exist now); keep "no helpers,
     web tools or workflows".
   - "The panel, history and the model menu": the header now shows the chat title and menu; the
     trash is gone.
   - The new section "Chats in the Pine panel" complete (written across S2 to S10), with a "Not
     done" list: the queue is not saved; questions and answers are not saved in the chat; partial
     replies are not checkpointed; compaction and usage need Claude Code; no search or archive of
     chats; chats are per script only.
   - "Verified and not": the new tests, and that none of it was used in a real window.
3. `docs/plans/pine-strategy-lab/phase5-pine-chat-parity.md`: mark each slice "Done (commit …)"
   in the Execution table.
4. Render both galleries in light and dark, wide and narrow; look at every Pine scene added in
   S3 to S10 and at the co-pilot's pictures; fix what looks wrong in the slice that introduced it.

**Acceptance criteria**: `ls changes/ | grep -c pine-assistant-chats` is 1;
`tools/release.sh <next> --dry-run` (read-only) lists the line; the whole fast suite
`cargo test --lib` passes; clippy and rustfmt clean.

**QA scenarios**
- Happy: the dry run's section shows the new line under "New".
- Failure: a second fragment for the same change is refused in review (one change, one fragment).

**Commit**: "Document the Pine Studio assistant's chats and add the changelog line".

## Risks

| Risk | Where | Mitigation |
| --- | --- | --- |
| The widget move changes the co-pilot (an id, a margin) | S1 | Ids built from the prefix hash like the old literals; co-pilot tests unchanged; pictures compared before and after |
| Old history lost on migration | S2 | Pure migration tested on the old JSON literal; deterministic ids; the key is only rewritten after a successful read |
| A downgraded build reads the new shape as empty | S2 | Accepted before release; noted in the docs' "Not done" |
| Store read every frame | S2 | Epoch-gated refresh; a test asserts no refresh without a change |
| A queued message drops a waiting proposal or plan | S6 | `queue_ready` requires neither; tested |
| Stop or an error overwrites typed text | S6 | Box when empty, else front of the queue, held; tested |
| A marker inserted into a changed chat | S7 | `compaction_len` check; tested |
| Compaction or title job blocks a frame | S3, S7 | The exe comes from the run (titles) or is located on a user action (`/compact`, Send) |
| AskUserQuestion refused for a run with an empty permission set | S9 | Handled by the backend's `can_use_tool` path, not MCP; live check `pine_claude_code_live_ask` |
| Effort flag rejected by a model | S8 | `effort_applies` mirrors `cli_model`'s `thinks`; Haiku gets no flag |
| `PanelAction` derives `Eq`; new variants must too | S6, S9 | `Reply`, `Question`, `Effort` are `Eq` (verified) |
| Panel crowded at the narrow width | S3, S8 | Title cut at 32 chars by `chats_title`; chips truncate; small-size draw tests and narrow pictures |

## Final Verification Wave

- **F1 Plan compliance**: walk every slice's Acceptance Criteria against its commit's diff; any
  unmet item reopens the slice.
- **F2 Code quality**: read the whole branch diff as a reviewer (naming, leftovers, visibility
  widened only where needed, `src/pine_studio/ai/usage.rs` gone, no `allow(dead_code)`, no
  copy-pasted widget code between `ui/copilot` and `pine_studio/ai/panel.rs`), then
  `cargo clippy --all-targets -- -D warnings` and `rustfmt --edition 2024 --check` on every
  changed file.
- **F3 Real QA (headless)**: `cargo test --lib` (whole fast suite) and both galleries; look at every
  new Pine picture in light and dark, wide and narrow; compare the co-pilot pictures with a set
  rendered before S1 (no visible difference expected).
- **F4 Scope fidelity**: nothing from Must NOT have; `git diff --stat` on the branch lists no
  `Cargo.toml`, `Cargo.lock`, `.github/`, `tools/` change; `changes/` gained exactly one file.

Present the four results to the owner and wait for an explicit okay before calling the work done.

## Commit Strategy

One commit per slice, with the message given in the slice (an imperative sentence about what the
user gets, as the repository's log does), ending with
`Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. Never push, never tag. Commit only when
the owner asked for commits.

## Success Criteria

- In Pine Studio a person keeps several chats per script, reopens, renames and deletes them, finds
  the last one after a restart, sees an interrupted reply marked, and has the co-pilot's usage row,
  queue, slash commands, compaction, model and effort choice, questions and working block on Claude
  Code; with an API key everything the API path can support works and the rest is absent or
  explained.
- The co-pilot looks and behaves exactly as before.
- Release type when it ships (AGENTS.md table): a new feature touching saved data shape
  (`ai.history`) -> MINOR as a release candidate first.

## Amendments after the momus review (2026-11-25) — these override the slices above
1. S2: a stopped or abandoned run must not leave `pending`. In S2 step 6 add: `PanelAction::Stop` → `self.ai.stop(..)` then `ai_save_chat()`. In `ai_begin_frame`, when the script changes while a request runs, call `ai_save_chat()` before `reset`. Test: `a_stopped_first_request_leaves_a_draft_and_no_pending`.
2. S7: when the automatic `ai_compact` returns false (CLI not found, job did not start), set `queue_held = true` and keep the message queued, so the CLI is not located again every frame. Test: a locate failure holds the queue.
3. S2 store.rs: `listing`, `latest` and `load` call `recover_once` first, as host/copilot/history.rs:105-115 does.
4. S2 `ai_save_chat`: delete a chat for "no turns" only when the stored chat has no turns either (Retry or EditLast on a one-exchange chat keeps its id, title and pick).
