//! The co-pilot pane of a chart workspace: a docked column on the right with a conversation.
//! State lives here; drawing is `ui::copilot`, and the work of a request is `host::copilot`.

use super::chart::{Chart, displayed_candles};
use super::{ChartWorkspace, WorkspaceAction};
use crate::clock::now_ms;
use crate::host::copilot::compact::Compaction;
use crate::host::copilot::history::{self, Listing};
use crate::host::copilot::range as explain_text;
use crate::host::copilot::resume;
use crate::host::copilot::rules;
use crate::host::copilot::title;
use crate::host::copilot::{
    self, ChartContext, Ended, FocusedChart, Run, ToolAccess, VisibleRange,
};
use crate::mcp::state::McpShared;
use crate::model::analysis::FeatureBar;
use crate::model::analysis::range::{RangeSource, summarize_range};
use crate::model::attachment::AttachmentRef;
use crate::model::copilot::commands;
use crate::model::copilot::{
    COMPACT_SYSTEM, CliSession, Command, DEFAULT_TITLE, Effort, ModelOption, Pick, RangeBinding,
    Role, SessionSummary, Step, Transcript, parse_command,
};
use crate::service::attachment;
use crate::service::llm::LlmError;
use crate::service::llm::backend::{AgentBackend, Replies};
use crate::service::llm::claude_code::models::{self, ModelChoice};
use crate::service::llm::claude_code::{ClaudeCodeBackend, locate, runlog};
use crate::service::llm::prefs::AiPrefs;
use crate::service::llm::report::ErrorReport;
use crate::store::SharedStore;
use crate::ui::chart::ai_band::{AiRunBand, MAX_LINES};
use crate::ui::copilot::{
    Action, Approval, Choice, DEFAULT_WIDTH, MAX_WIDTH, MIN_WIDTH, Notice, Picker, View, tool_label,
};
use crate::ui::kit::Tray;
use degenview_market_core::lock::lock;
use eframe::egui;
use eframe::egui::containers::panel::PanelState;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What a saved tab remembers of the pane. Its conversations are kept apart (`host::copilot::history`).
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct PersistedCopilot {
    pub open: bool,
    pub width: f32,
    /// The chat the tab had open, to reopen after a restart. A chat that is gone (deleted, or
    /// capped away) reopens as a draft. Device-local: the `tab` table never syncs. Old rows have none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// Messages that were queued and not yet sent. Offered again after a restart as "Not sent",
    /// never sent by themselves. Old rows have none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub queue: Vec<String>,
}

impl Default for PersistedCopilot {
    fn default() -> Self {
        Self {
            open: false,
            width: DEFAULT_WIDTH,
            session: None,
            queue: Vec::new(),
        }
    }
}

impl PersistedCopilot {
    /// A tab that never opened the pane saves nothing about it.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// A width the pane can have: inside its limits, and the default for one that is not a number.
fn clamped(width: f32) -> f32 {
    if width.is_finite() {
        width.clamp(MIN_WIDTH, MAX_WIDTH)
    } else {
        DEFAULT_WIDTH
    }
}

pub struct CopilotPane {
    open: bool,
    width: f32,
    transcript: Transcript,
    draft: String,
    /// The images attached to the draft, which go with the next message.
    tray: Tray,
    run: Option<Run>,
    /// A summary being written for a compaction. Never together with `run`.
    compaction: Option<Compaction>,
    /// Messages sent while a request or a compaction ran, oldest first. Saved with the tab, but
    /// after a restart they wait for Send: nothing is sent by itself.
    queue: Vec<String>,
    /// The images of each queued message, in step with `queue` (see [Self::queue_sync]). They
    /// are saved files; only their references wait here, and a restart forgets them.
    queue_images: Vec<Vec<AttachmentRef>>,
    /// The chat to reopen, from the saved tab, until the first frame with the store reads it.
    restore: Option<String>,
    /// The work that was running ended well: the next queued message may go.
    pump_due: bool,
    /// Tests only: the backend every request uses, instead of the installed CLI.
    #[cfg(test)]
    test_backend: Option<fn() -> Box<dyn AgentBackend>>,
    notice: Option<Notice>,
    /// The app's MCP state, which the chart tools of a run are granted from. Handed over by the
    /// window that shows the tab; a pane without it chats with no tools.
    tools: Option<Arc<McpShared>>,
    /// Names this pane to the app, which puts the questions of its runs on the board under it.
    owner: u64,
    /// The tools the user chose "Allow for this chat" for. Memory only: a new chat, another chat or
    /// a restart asks again.
    allowed: Vec<String>,
    /// The saved conversation this pane is writing to; none for a draft, which is saved when its
    /// first message is sent.
    session: Option<String>,
    /// The saved conversations the session menu lists, newest first.
    sessions: Vec<SessionSummary>,
    /// The open conversation as last read from the store.
    current: Option<SessionSummary>,
    /// The store's write count when `sessions` was read.
    seen_epoch: u64,
    /// The model and effort the person picked for this chat. A draft carries it into the session
    /// when its first message is sent.
    pick: Pick,
    /// The model of Settings ▸ AI, read now and then (not every frame), for a chat with no pick.
    default_model: Option<(Instant, String)>,
    /// The log of the latest run, with the chat it belongs to.
    last_log: Option<(String, PathBuf)>,
    /// The name and range of an "Explain range" chat: set when it starts, or read back with the
    /// saved chat. A draft that carries it is saved under that name with the range bound.
    explain: Option<(String, RangeBinding)>,
    /// The CLI conversation of this chat, to continue with `--resume` (see `host::copilot::resume`).
    cli: Option<CliSession>,
    /// The model the running turn was asked with, for the conversation it leaves.
    sent_model: String,
}

/// The first message of an "Explain range" chat, ready to send.
pub(super) struct ExplainStart {
    pub title: String,
    pub binding: RangeBinding,
    /// What the bubble says.
    pub visible: String,
    /// What the model is told besides (never shown).
    pub hidden: String,
}

impl Default for CopilotPane {
    fn default() -> Self {
        Self::restored(PersistedCopilot::default())
    }
}

impl CopilotPane {
    pub fn restored(saved: PersistedCopilot) -> Self {
        Self {
            open: saved.open,
            width: clamped(saved.width),
            transcript: Transcript::default(),
            draft: String::new(),
            tray: Tray::default(),
            run: None,
            compaction: None,
            queue: saved.queue,
            queue_images: Vec::new(),
            restore: saved.session,
            #[cfg(test)]
            test_backend: None,
            pump_due: false,
            notice: None,
            tools: None,
            owner: crate::model::watchlist::new_id(),
            allowed: Vec::new(),
            session: None,
            sessions: Vec::new(),
            current: None,
            seen_epoch: 0,
            pick: Pick::default(),
            default_model: None,
            last_log: None,
            explain: None,
            cli: None,
            sent_model: String::new(),
        }
    }

    pub fn persisted(&self) -> PersistedCopilot {
        PersistedCopilot {
            open: self.open,
            width: self.width,
            session: self.session.clone().or_else(|| self.restore.clone()),
            queue: self.queue.clone(),
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn toggle(&mut self) {
        self.open = !self.open;
    }

    /// Takes what the worker has sent and saves the conversation as it settles. Keeps the frames
    /// coming while it runs, for the timer.
    fn poll(&mut self, ctx: &egui::Context, store: &SharedStore) {
        self.reopen(store);
        if self.open && history::epoch() != self.seen_epoch {
            self.refresh(store);
        }
        self.poll_compaction(ctx, store);
        let Some(run) = self.run.as_mut() else {
            return;
        };
        let ended = run.poll(&mut self.transcript, now_ms());
        let checkpoint = run.take_checkpoint();
        let finished = matches!(ended, Some(Ended::Finished));
        let over = ended.is_some();
        match ended {
            Some(Ended::Failed(report)) => {
                self.notice = Some(Notice::Failed(report));
                self.run = None;
            }
            Some(Ended::SetUp(report)) => {
                self.notice = Some(Notice::SetUp(report));
                self.run = None;
            }
            Some(Ended::Finished | Ended::Stopped) => self.run = None,
            None => ctx.request_repaint_after(Duration::from_millis(33)),
        }
        if over {
            self.settle_cli(store, finished);
        }
        if checkpoint || self.run.is_none() {
            self.persist(store);
        }
        if finished {
            self.pump_due = true;
            self.name_chat(ctx, store);
        }
    }

    /// Keeps the CLI conversation a turn that ended well reported, to continue it next time; any
    /// other end forgets it, as it holds a turn the chat may not.
    fn settle_cli(&mut self, store: &SharedStore, finished: bool) {
        let reported = self.transcript.take_cli_session();
        self.cli = reported
            .filter(|_| finished)
            .map(|id| resume::remember(id, &self.sent_model, self.transcript.messages(), now_ms()));
        if let Some(id) = &self.session {
            history::set_cli(store, id, self.cli.as_ref());
        }
    }

    /// Reopens the chat the saved tab had open, once. A chat that is gone leaves a draft. The
    /// queue that came with the tab stays, and is not sent: only Send goes on with it.
    fn reopen(&mut self, store: &SharedStore) {
        let Some(id) = self.restore.take() else {
            return;
        };
        let queue = std::mem::take(&mut self.queue);
        let images = std::mem::take(&mut self.queue_images);
        self.open_session(&id, store);
        self.queue = queue;
        self.queue_images = images;
    }

    /// Takes the outcome of a summary job: the marker goes in, or an error is shown and nothing
    /// changes. Only a summary that came in lets the queue go on.
    fn poll_compaction(&mut self, ctx: &egui::Context, store: &SharedStore) {
        let Some(job) = self.compaction.as_mut() else {
            return;
        };
        let Some(outcome) = job.poll() else {
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        };
        let point = job.point;
        self.compaction = None;
        match outcome {
            Ok(summary) => {
                if self.transcript.insert_compaction(point, &summary, now_ms()) {
                    self.persist(store);
                    self.pump_due = true;
                }
            }
            Err(LlmError::Cancelled) => {}
            Err(error) => self.notice = Some(Notice::CompactFailed(error.report())),
        }
    }

    /// Reads the menu rows again, and drops the open conversation if it is no longer saved
    /// (cleared in Settings, or deleted by another tab): a run into it is stopped.
    fn refresh(&mut self, store: &SharedStore) {
        let listing = history::listing(store, self.session.as_deref());
        self.take(listing);
    }

    fn take(&mut self, listing: Listing) {
        self.seen_epoch = history::epoch();
        self.sessions = listing.sessions;
        self.current = listing.current;
        if self.session.is_some() && self.current.is_none() {
            self.session = None;
            self.explain = None;
            self.cli = None;
            self.run = None;
            self.compaction = None;
            self.queue.clear();
            self.queue_images.clear();
            self.transcript.clear();
        }
    }

    /// Writes the conversation to its saved session, if it has one.
    fn persist(&mut self, store: &SharedStore) {
        let Some(id) = self.session.clone() else {
            return;
        };
        let listing = history::save_transcript(
            store,
            &id,
            self.transcript.messages(),
            self.transcript.usage(),
            now_ms(),
        );
        match listing {
            Some(listing) => self.take(listing),
            None => self.refresh(store),
        }
    }

    /// Asks a cheap model for the name of a conversation whose first reply has just come in.
    fn name_chat(&mut self, ctx: &egui::Context, store: &SharedStore) {
        let (Some(id), Some(current)) = (self.session.clone(), self.current.as_ref()) else {
            return;
        };
        if current.title != DEFAULT_TITLE || self.transcript.user_messages() != 1 {
            return;
        }
        let said = |role| {
            self.transcript
                .messages()
                .iter()
                .rev()
                .find(|message| message.role == role)
                .map(|message| message.text_with_images())
                .unwrap_or_default()
        };
        let (user, reply) = (said(Role::User), said(Role::Assistant));
        let prefs = AiPrefs::load(&lock(store));
        let Ok(exe) = locate::locate(prefs.claude_code_path.as_deref()) else {
            return;
        };
        let shared = store.clone();
        title::spawn(
            ctx,
            Box::new(ClaudeCodeBackend::new(exe)),
            user,
            reply,
            None,
            move |title| history::set_generated_title(&shared, &id, title),
        );
    }

    /// The backend and model for a request, read now from the settings: the chat's own pick, else
    /// the default. `effort` is what the backend is asked to think at; the title and the summary
    /// jobs pass none.
    fn backend(
        &self,
        store: &SharedStore,
        effort: Option<Effort>,
        web: bool,
        workflows: bool,
        run_log: Option<PathBuf>,
        replies: Option<Replies>,
    ) -> Result<(Box<dyn AgentBackend>, String), LlmError> {
        #[cfg(test)]
        if let Some(make) = self.test_backend {
            return Ok((make(), String::new()));
        }
        let prefs = AiPrefs::load(&lock(store));
        let exe = locate::locate(prefs.claude_code_path.as_deref())?;
        let model = self.pick.model.clone().unwrap_or(prefs.claude_code_model);
        Ok((
            Box::new(
                ClaudeCodeBackend::new(exe)
                    .with_effort(effort)
                    .with_web_tools(web && prefs.copilot_web_tools)
                    .with_helpers(web && prefs.copilot_helpers)
                    .with_workflows(workflows)
                    .with_run_log(run_log.filter(|_| prefs.copilot_run_logs))
                    .with_replies(replies),
            ),
            model,
        ))
    }

    /// The model of Settings, read again at most every two seconds.
    fn default_model(&mut self, store: &SharedStore) -> String {
        if let Some((at, model)) = &self.default_model
            && at.elapsed() < Duration::from_secs(2)
        {
            return model.clone();
        }
        let model = AiPrefs::load(&lock(store)).claude_code_model;
        self.default_model = Some((Instant::now(), model.clone()));
        model
    }

    /// The model this chat is asked with right now.
    fn model(&mut self, store: &SharedStore) -> String {
        match self.pick.model.clone() {
            Some(model) => model,
            None => self.default_model(store),
        }
    }

    /// Saves the pick with the open conversation; a draft keeps it in memory until it is sent.
    fn save_pick(&self, store: &SharedStore) {
        if let Some(id) = &self.session {
            history::set_pick(store, id, &self.pick);
        }
    }

    /// Chooses the model of this chat. Not while a request runs.
    fn set_model(&mut self, model: String, store: &SharedStore) {
        if self.busy() {
            return;
        }
        self.pick.model = Some(model);
        self.save_pick(store);
    }

    /// Chooses the effort of this chat. Not while a request runs.
    fn set_effort(&mut self, effort: Option<Effort>, store: &SharedStore) {
        if self.busy() {
            return;
        }
        self.pick.effort = effort;
        self.save_pick(store);
    }

    /// The log of the latest run of the open chat, when one was written.
    fn run_log_path(&self) -> Option<&Path> {
        let (chat, path) = self.last_log.as_ref()?;
        (self.session.as_ref() == Some(chat) && path.exists()).then_some(path.as_path())
    }

    /// A request or a compaction is in flight.
    fn busy(&self) -> bool {
        self.run.is_some() || self.compaction.is_some()
    }

    /// The composer's Send. An unknown "/" command is refused with a notice and the box keeps
    /// it. Anything else joins the queue, which goes on at once when nothing is running; with an
    /// empty `text` it only goes on with what was left waiting.
    fn submit(
        &mut self,
        ctx: &egui::Context,
        text: String,
        store: &SharedStore,
        context: &ChartContext,
    ) {
        let text = text.trim().to_owned();
        // A task command with wrong arguments, or without what it needs, keeps the draft.
        if let Some(Err(error)) = commands::build(&text, self.command_env(store)) {
            self.notice = Some(Notice::Info(error.message()));
            return;
        }
        match parse_command(&text) {
            Some(Command::Unknown(_)) if commands::find(&text).is_none() => {
                self.notice = Some(Notice::Info(
                    "Unknown command. Type / to see the commands.".to_owned(),
                ));
                return;
            }
            // Like the header's New chat: not while a request runs, and then the text stays.
            Some(Command::New) => {
                if self.busy() {
                    self.notice = Some(Notice::Info(
                        "Stop the reply before starting a new chat.".to_owned(),
                    ));
                } else {
                    self.new_chat();
                    self.draft.clear();
                }
                return;
            }
            _ => {}
        }
        let images = match self.save_tray() {
            Ok(images) => images,
            Err(message) => {
                self.notice = Some(Notice::Info(message));
                return;
            }
        };
        self.draft.clear();
        if !text.is_empty() || !images.is_empty() {
            self.enqueue(text, images);
        }
        self.pump(ctx, store, context);
    }

    /// Keeps `queue_images` as long as `queue`: a queue that came back from a restart has no
    /// images.
    fn queue_sync(&mut self) {
        self.queue_images.resize_with(self.queue.len(), Vec::new);
    }

    fn enqueue(&mut self, text: String, images: Vec<AttachmentRef>) {
        self.queue_sync();
        self.queue.push(text);
        self.queue_images.push(images);
    }

    /// Puts a message back at the front of the queue.
    fn requeue(&mut self, text: String, images: Vec<AttachmentRef>) {
        self.queue_sync();
        self.queue.insert(0, text);
        self.queue_images.insert(0, images);
    }

    /// Takes the queued message at `index` out of the queue.
    fn dequeue(&mut self, index: usize) {
        self.queue_sync();
        if index < self.queue.len() {
            self.queue.remove(index);
            self.queue_images.remove(index);
        }
    }

    /// Writes the tray's images to the images folder and returns their references. When one
    /// cannot be written the images go back to the tray, and the message says why.
    fn save_tray(&mut self) -> Result<Vec<AttachmentRef>, String> {
        let items = self.tray.take();
        if items.is_empty() {
            return Ok(Vec::new());
        }
        let Some(dir) = attachment::dir() else {
            self.tray.restore(items);
            return Err("There is no folder to keep the images in.".to_owned());
        };
        for item in &items {
            if let Err(error) = attachment::store(&dir, item) {
                let message = format!("Could not save the image {}: {error}", item.meta.name);
                self.tray.restore(items);
                return Err(message);
            }
        }
        Ok(items.into_iter().map(|item| item.meta).collect())
    }

    /// Starts the oldest queued message when nothing is running: "/compact" compacts, any other
    /// message is sent, after an automatic compaction when the context is long. A queue left
    /// behind by Stop or an error is only continued by Send.
    fn pump(&mut self, ctx: &egui::Context, store: &SharedStore, context: &ChartContext) {
        self.pump_due = false;
        if self.busy() || self.queue.is_empty() {
            return;
        }
        self.queue_sync();
        let front = self.queue[0].clone();
        let images = self.queue_images[0].clone();
        if parse_command(&front) == Some(Command::Compact) {
            self.dequeue(0);
            self.compact(ctx, store);
            return;
        }
        if self.transcript.wants_compaction() {
            self.compact(ctx, store);
            return;
        }
        // A task command: its visible line is the message, its task rides along hidden.
        let sent = match commands::build(&front, self.command_env(store)) {
            Some(Ok(built)) => self.send_with(
                ctx,
                built.visible,
                Some(built.hidden),
                images,
                store,
                context,
            ),
            Some(Err(error)) => {
                self.dequeue(0);
                self.notice = Some(Notice::Info(error.message()));
                return;
            }
            None => self.send_with(ctx, front, None, images, store, context),
        };
        if sent {
            self.dequeue(0);
        }
    }

    /// What the settings give a task command: the web tools and the helper agents.
    fn command_env(&self, store: &SharedStore) -> commands::Env {
        let prefs = AiPrefs::load(&lock(store));
        commands::Env {
            web: prefs.copilot_web_tools,
            helpers: prefs.copilot_helpers && self.tools.is_some(),
        }
    }

    /// Starts writing the summary for a compaction. False, with a notice, when it cannot start
    /// or there is nothing to summarise.
    fn compact(&mut self, ctx: &egui::Context, store: &SharedStore) -> bool {
        let Some(point) = self.transcript.compaction_point() else {
            self.notice = Some(Notice::Info("Nothing to compact yet.".to_owned()));
            return false;
        };
        let (backend, model) = match self.backend(store, None, false, false, None, None) {
            Ok(found) => found,
            Err(error) => {
                self.notice = Some(Notice::from_error(&error));
                return false;
            }
        };
        let earlier = copilot::replay(&self.transcript.messages()[..point]);
        match Compaction::start(ctx, backend, &model, COMPACT_SYSTEM, earlier, point) {
            Ok(job) => {
                self.notice = None;
                self.compaction = Some(job);
                true
            }
            Err(report) => {
                self.notice = Some(Notice::CompactFailed(report));
                false
            }
        }
    }

    /// Sends `text` and the saved `images` to Claude Code, as the next message of the
    /// conversation, with what the app tells the model besides `text` (never shown). The settings
    /// are read now, once. `context` is the chart in front of the user. False when it did not go.
    /// A first
    /// message of an "Explain range" chat creates its saved session under that chat's name, bound
    /// to the range.
    fn send_with(
        &mut self,
        ctx: &egui::Context,
        text: String,
        hidden: Option<String>,
        images: Vec<AttachmentRef>,
        store: &SharedStore,
        context: &ChartContext,
    ) -> bool {
        if self.busy() || (text.trim().is_empty() && images.is_empty()) {
            return false;
        }
        let effort = {
            let model = self.model(store);
            effort_for(&models::loaded(), &model, self.pick.effort)
        };
        let planned = self.session.clone().unwrap_or_else(history::new_id);
        let log_path = runlog::root().map(|root| runlog::next_path(&root, &planned, now_ms()));
        let replies = Replies::default();
        let (backend, model) = match self.backend(
            store,
            effort,
            true,
            hidden.as_deref().is_some_and(commands::is_task),
            log_path.clone(),
            Some(replies.clone()),
        ) {
            Ok(found) => found,
            Err(error) => {
                self.notice = Some(Notice::from_error(&error));
                return false;
            }
        };
        self.notice = None;
        self.transcript
            .push_user_images(&text, hidden, images, now_ms());
        let started = self.session.is_none();
        if started {
            let id = planned.clone();
            let messages = self.transcript.messages();
            let listing = match &self.explain {
                Some((title, binding)) => {
                    history::create_bound(store, &id, messages, title, binding, now_ms())
                }
                None => history::create(store, &id, messages, now_ms()),
            };
            self.session = Some(id);
            self.take(listing);
            if self.pick != Pick::default() {
                self.save_pick(store);
            }
        } else {
            self.persist(store);
        }
        let tools = self.tools.clone();
        let resumed = resume::plan(self.cli.as_ref(), self.transcript.messages(), &model);
        self.sent_model = model.clone();
        let mut turn = copilot::turn(&self.transcript, model, tools.as_ref().map(|_| context));
        turn.resume = resumed.ok();
        let prefs = AiPrefs::load(&lock(store));
        if prefs.copilot_web_tools {
            turn.system = copilot::with_web(turn.system);
        }
        if prefs.copilot_helpers && tools.is_some() {
            turn.system = copilot::with_helpers(turn.system, prefs.copilot_web_tools);
        }
        if prefs.copilot_run_logs
            && let Some(path) = log_path
        {
            self.last_log = Some((planned, path));
        }
        let access = tools.map(|shared| ToolAccess {
            shared,
            owner: self.owner,
            allowed: rules::merged(&self.allowed, &rules::load(&lock(store))),
        });
        match Run::start(ctx, backend, turn, access) {
            Ok(run) => {
                self.run = Some(run.with_replies(replies));
                true
            }
            Err(report) => {
                self.transcript.retract_last_turn();
                if started && let Some(id) = self.session.take() {
                    let listing = history::delete(store, &id);
                    self.take(listing);
                } else {
                    self.persist(store);
                }
                self.notice = Some(Notice::Failed(report));
                false
            }
        }
    }

    /// Stops the request or the summary. What was queued stays queued.
    fn stop(&mut self, store: &SharedStore) {
        self.compaction = None;
        if let Some(run) = self.run.take() {
            // A call waiting for an answer is declined, so it ends with the run.
            if let Some(shared) = &self.tools {
                shared.deny_owner(self.owner);
            }
            run.stop(&mut self.transcript, now_ms());
            self.settle_cli(store, false);
            self.persist(store);
        }
    }

    /// A fresh conversation: a draft, which is saved when its first message is sent. Not while a
    /// request runs.
    fn new_chat(&mut self) {
        if self.busy() {
            return;
        }
        self.leave();
    }

    fn leave(&mut self) {
        self.run = None;
        self.allowed.clear();
        self.compaction = None;
        self.queue.clear();
        self.queue_images.clear();
        self.session = None;
        self.current = None;
        self.pick = Pick::default();
        self.explain = None;
        self.cli = None;
        self.transcript.clear();
        self.notice = None;
    }

    /// The co-pilot can run on this tab: it was handed the app's chart tools.
    pub(super) fn can_run(&self) -> bool {
        self.tools.is_some()
    }

    /// Opens the pane on a new chat bound to a chart range and sends its first message. False,
    /// with a notice, when it did not go: a request is still running, or the backend would not
    /// start. The previous chat stays saved.
    pub(super) fn start_explain(
        &mut self,
        ctx: &egui::Context,
        store: &SharedStore,
        context: &ChartContext,
        start: ExplainStart,
    ) -> bool {
        self.open = true;
        if self.busy() {
            self.notice = Some(Notice::Info(
                "Stop the reply before explaining a range.".to_owned(),
            ));
            return false;
        }
        self.leave();
        self.explain = Some((start.title, start.binding));
        let sent = self.send_with(
            ctx,
            start.visible,
            Some(start.hidden),
            Vec::new(),
            store,
            context,
        );
        if !sent {
            self.explain = None;
        }
        sent
    }

    /// The band the bound chart shows while this chat's run is active, with the id of that chart;
    /// after a failed run it offers the retry. None for an ordinary chat or a finished run.
    pub(super) fn band(&self) -> Option<(String, AiRunBand)> {
        let (title, binding) = self.explain.as_ref()?;
        let failed = self.run.is_none() && matches!(self.notice, Some(Notice::Failed(_)));
        if self.run.is_none() && !failed {
            return None;
        }
        let steps = self.transcript.steps(MAX_LINES);
        let lines: Vec<String> = if steps.is_empty() {
            vec![
                if self.transcript.is_running() {
                    "Thinking…"
                } else {
                    "Queued…"
                }
                .to_owned(),
            ]
        } else {
            steps
                .into_iter()
                .map(|step| match step {
                    Step::Said(line) => line,
                    Step::Used(name) => tool_label(&name),
                })
                .collect()
        };
        Some((
            binding.chart_id.clone(),
            AiRunBand {
                from_ms: binding.from_ms,
                to_ms: binding.to_ms,
                title: self
                    .current
                    .as_ref()
                    .map_or_else(|| title.clone(), |current| current.title.clone()),
                lines,
                failed,
            },
        ))
    }

    /// Opens a saved conversation. Not while a request runs.
    fn open_session(&mut self, id: &str, store: &SharedStore) {
        if self.busy() || self.session.as_deref() == Some(id) {
            return;
        }
        if let Some(session) = history::load_session(store, id) {
            let pick = session.pick();
            self.leave();
            self.pick = pick;
            self.transcript =
                Transcript::restore(session.messages, now_ms()).with_usage(session.usage);
            self.explain = session.range.map(|range| (session.title, range));
            self.cli = session.cli;
            self.session = Some(id.to_owned());
        }
        self.refresh(store);
    }

    fn rename_session(&mut self, title: &str, store: &SharedStore) {
        if let Some(id) = self.session.clone() {
            let listing = history::rename(store, &id, title);
            self.take(listing);
        }
    }

    /// Deletes the open conversation and starts a draft. Not while a request runs.
    fn delete_session(&mut self, store: &SharedStore) {
        if self.busy() {
            return;
        }
        if let Some(id) = self.session.clone() {
            let listing = history::delete(store, &id);
            self.leave();
            self.take(listing);
        }
    }

    pub(super) fn retry(
        &mut self,
        ctx: &egui::Context,
        store: &SharedStore,
        context: &ChartContext,
    ) {
        self.notice = None;
        let hidden = self.transcript.last_user_hidden();
        let images = self.transcript.last_user_images();
        if let Some(text) = self.transcript.retract_last_turn()
            && !self.send_with(ctx, text.clone(), hidden, images.clone(), store, context)
        {
            self.requeue(text, images);
        }
    }

    /// The user's answer to the question the chart tools put in the pane. "Allow for this chat" is
    /// remembered here for the next runs and handed to the one in flight through the app.
    fn answer(&mut self, ctx: &egui::Context, id: u64, choice: Choice, store: &SharedStore) {
        let Some(shared) = &self.tools else {
            return;
        };
        // Only a question that offers "Allow for this chat" offers "Always allow": the calls that
        // delete or clear never do.
        if matches!(choice, Choice::ForChat | Choice::Always)
            && let Some(question) = shared
                .session_questions(self.owner, Instant::now())
                .into_iter()
                .find(|question| question.view.id == id && question.reusable)
        {
            if choice == Choice::Always
                && let Err(error) = rules::add(&lock(store), &question.tool)
            {
                self.notice = Some(Notice::Failed(ErrorReport::message(format!(
                    "Could not save the rule: {error}"
                ))));
            }
            if !self.allowed.contains(&question.tool) {
                self.allowed.push(question.tool);
            }
        }
        shared.answer_question(id, choice);
        // The app takes the answer on its next frame.
        ctx.request_repaint();
    }

    /// The oldest question this pane's runs are waiting on, as the pane draws it.
    fn approval(&self) -> Option<Approval> {
        let now = Instant::now();
        let question = self
            .tools
            .as_ref()?
            .session_questions(self.owner, now)
            .into_iter()
            .next()?;
        let left = question.expires_in(now);
        let summary = &question.view.summary;
        Some(Approval {
            id: question.view.id,
            action: summary.operation.label(),
            target: summary.target.clone(),
            note: summary.note.clone(),
            seconds_left: left.as_secs() + u64::from(left.subsec_nanos() > 0),
            reusable: question.reusable,
        })
    }

    fn handle(
        &mut self,
        ctx: &egui::Context,
        actions: Vec<Action>,
        store: &SharedStore,
        context: &ChartContext,
    ) -> Vec<WorkspaceAction> {
        let mut asked = Vec::new();
        for action in actions {
            match action {
                Action::Send(text) => self.submit(ctx, text, store, context),
                Action::Stop => self.stop(store),
                Action::SetModel(model) => self.set_model(model, store),
                Action::SetEffort(effort) => self.set_effort(effort, store),
                Action::Unqueue(index) => {
                    self.dequeue(index);
                }
                Action::NewChat => self.new_chat(),
                Action::OpenSession(id) => self.open_session(&id, store),
                Action::RenameSession(title) => self.rename_session(&title, store),
                Action::DeleteSession => self.delete_session(store),
                Action::Retry => self.retry(ctx, store, context),
                Action::AnswerAsk(request_id, reply) => {
                    if let Some(run) = &self.run {
                        run.answer(&mut self.transcript, &request_id, reply);
                    }
                    ctx.request_repaint();
                }
                Action::DismissNotice => self.notice = None,
                Action::OpenAiSettings => asked.push(WorkspaceAction::OpenAiSettings),
                Action::Answer(id, choice) => self.answer(ctx, id, choice, store),
                Action::CopyRunLogPath => {
                    if let Some(path) = self.run_log_path() {
                        ctx.copy_text(path.display().to_string());
                        self.notice = Some(Notice::Info("Run log path copied.".to_owned()));
                    }
                }
            }
        }
        asked
    }
}

/// Whether the CLI says `model` takes an effort. A model its list does not mention is trusted.
fn effort_supported(loaded: &[ModelChoice], model: &str) -> bool {
    loaded
        .iter()
        .find(|choice| choice.value == model)
        .is_none_or(|choice| choice.supports_effort)
}

/// The effort to pass: the pick, if the model takes efforts and, when its list names the levels,
/// that one.
fn effort_for(loaded: &[ModelChoice], model: &str, pick: Option<Effort>) -> Option<Effort> {
    let effort = pick?;
    let choice = loaded.iter().find(|choice| choice.value == model);
    match choice {
        None => Some(effort),
        Some(choice) => (choice.supports_effort
            && (choice.effort_levels.is_empty()
                || choice
                    .effort_levels
                    .iter()
                    .any(|level| level == effort.value())))
        .then_some(effort),
    }
}

impl ChartWorkspace {
    /// Gives the pane the app's MCP state, once, so a run can have the chart tools.
    pub fn set_chart_tools(&mut self, shared: &Arc<McpShared>) {
        if self.copilot.tools.is_none() {
            self.copilot.tools = Some(Arc::clone(shared));
        }
    }

    /// The chart in front of the user, in the ids the MCP chart tools take.
    fn copilot_context(&self) -> ChartContext {
        let focused = self.resolved_focused_id().and_then(|id| {
            self.charts
                .iter()
                .find(|chart| chart.id == id && chart.is_market())
        });
        ChartContext {
            workspace_id: self.id.to_string(),
            chart: focused.map(|chart| self.focused_chart(chart)),
        }
    }

    /// Starts a co-pilot chat about the bars of `chart_id` between `from_ms` and `to_ms` (the
    /// open times of the first and last bar a drag picked). A range that cannot be summarised
    /// opens the pane with the reason and starts nothing.
    pub(super) fn explain_range(
        &mut self,
        ctx: &egui::Context,
        chart_id: u64,
        from_ms: i64,
        to_ms: i64,
    ) {
        let Some(chart) = self.charts.iter().find(|chart| chart.id == chart_id) else {
            return;
        };
        let bars: Vec<FeatureBar> = displayed_candles(&chart.candles, self.replay.cut_ms())
            .iter()
            .filter(|bar| (from_ms..=to_ms).contains(&bar.open_time))
            .map(|bar| {
                FeatureBar::new(bar.open_time, bar.high, bar.low, bar.close).with_open(bar.open)
            })
            .collect();
        let brief = match summarize_range(&bars) {
            Ok(brief) => brief,
            Err(error) => {
                self.copilot.open = true;
                self.copilot.notice = Some(Notice::Info(error.to_string()));
                return;
            }
        };
        let source = RangeSource {
            provider: chart.source.display_name().to_string(),
            symbol: chart.symbol.to_string(),
            currency: None,
            resolution: self.timeframe().label().to_string(),
            session: None,
            adjustment: None,
        };
        let web = AiPrefs::load(&lock(&self.store)).copilot_web_tools;
        let chart_key = chart_id.to_string();
        let start = ExplainStart {
            title: explain_text::title(&source.symbol, from_ms, to_ms),
            visible: explain_text::visible(from_ms, to_ms),
            hidden: explain_text::hidden(&chart_key, (from_ms, to_ms), &brief, &source, web),
            binding: RangeBinding {
                chart_id: chart_key,
                from_ms,
                to_ms,
            },
        };
        let context = self.copilot_context();
        self.copilot
            .start_explain(ctx, &self.store, &context, start);
    }

    /// The band to show on each chart, set every frame.
    pub(super) fn copilot_band(&self) -> Option<(String, AiRunBand)> {
        self.copilot.band()
    }

    /// Retries the failed run of the bound chat, when its chart's retry link was clicked.
    pub(super) fn retry_copilot(&mut self, ctx: &egui::Context) {
        let context = self.copilot_context();
        self.copilot.retry(ctx, &self.store, &context);
    }

    /// What the model is told of the chart the user is looking at: cheap to read, so it is built
    /// every frame and a message is sent with the view as it is at that moment.
    fn focused_chart(&self, chart: &Chart) -> FocusedChart {
        let replay_ms = self.replay.cut_ms();
        let candles = displayed_candles(&chart.candles, replay_ms);
        let config = &chart.indicators;
        let built_in = [
            (config.show_volume && !config.hide_volume).then(|| "Volume".to_string()),
            (config.show_rsi && !config.hide_rsi).then(|| "RSI".to_string()),
            (config.show_ema && !config.hide_ema).then(|| format!("EMA {}", config.ema_period)),
            (config.show_bollinger && !config.hide_bollinger)
                .then(|| "Bollinger Bands".to_string()),
            (config.show_trend_flips && !config.hide_trend_flips)
                .then(|| "Trend flips".to_string()),
        ];
        let scripts = chart
            .chart
            .pine_instances()
            .iter()
            .map(|instance| instance.name.clone());
        let selected = self
            .tools
            .selection()
            .filter(|(chart_id, _)| *chart_id == chart.id)
            .map(|(_, ids)| ids.iter().map(ToString::to_string).collect())
            .unwrap_or_default();
        FocusedChart {
            chart_id: chart.id.to_string(),
            market: format!("{} on {}", chart.symbol, chart.source.display_name()),
            timeframe: self.timeframe().label().to_string(),
            chart_type: chart
                .chart
                .effective_chart_type(chart.source)
                .label()
                .to_string(),
            visible: chart
                .chart
                .visible_open_range(candles)
                .map(|(from_ms, to_ms)| VisibleRange { from_ms, to_ms }),
            last_price: candles.last().map(|bar| bar.close),
            loaded_bars: candles.len(),
            indicators: built_in.into_iter().flatten().chain(scripts).collect(),
            selected_drawings: selected,
            replay_active: self.replay.is_active(),
            replay_ms,
        }
    }

    /// The pane, docked at the right of the charts. Declared before the central panel, like the
    /// other right-hand panels, so the charts take what is left.
    pub(super) fn show_copilot_panel(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
    ) -> Vec<WorkspaceAction> {
        let context = self.copilot_context();
        self.copilot.poll(ctx, &self.store);
        if self.copilot.pump_due {
            self.copilot.pump(ctx, &self.store, &context);
        }
        let panel_id = egui::Id::unique(("copilot", self.id));
        let default_model = self.copilot.default_model(&self.store);
        let loaded = models::loaded();
        let offered: Vec<ModelOption> = loaded
            .iter()
            .map(|model| ModelOption::new(&model.value, &model.name))
            .collect();
        let current_model = self
            .copilot
            .pick
            .model
            .clone()
            .unwrap_or_else(|| default_model.clone());
        let effort_supported = effort_supported(&loaded, &current_model);
        let mut open = self.copilot.open;
        let approval = self.copilot.approval();
        let copilot = &mut self.copilot;
        let now = now_ms();
        let shown = egui::Panel::right(panel_id)
            .resizable(true)
            .drag_to_open(false)
            .default_size(copilot.width)
            .min_size(MIN_WIDTH)
            .max_size(MAX_WIDTH)
            .frame(
                egui::Frame::new()
                    .fill(crate::ui::theme::chrome())
                    .inner_margin(egui::Margin::ZERO),
            )
            .show_collapsible(ui, &mut open, |ui| {
                let view = View {
                    transcript: &copilot.transcript,
                    sessions: &copilot.sessions,
                    current: copilot.current.as_ref(),
                    running: copilot.busy(),
                    queue: &copilot.queue,
                    compacting: copilot.compaction.is_some(),
                    notice: copilot.notice.as_ref(),
                    approval: approval.as_ref(),
                    picker: Picker {
                        models: &offered,
                        pick: &copilot.pick,
                        default_model: &default_model,
                        effort_supported,
                    },
                    now_ms: now,
                    has_run_log: copilot.run_log_path().is_some(),
                };
                crate::ui::copilot::show(ui, &mut copilot.draft, &mut copilot.tray, &view)
            });
        copilot.open = open;
        let Some(shown) = shown else {
            return Vec::new();
        };
        // The width the user dragged it to, read from the panel itself: while it slides in or
        // out the rect shown is only part of it.
        if open && let Some(state) = PanelState::load(ctx, panel_id) {
            copilot.width = clamped(state.size().x);
        }
        self.copilot.handle(ctx, shown.inner, &self.store, &context)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::copilot::Role;
    use crate::workspace::test_support::empty_workspace;

    #[test]
    fn an_untouched_pane_saves_nothing() {
        assert!(CopilotPane::default().persisted().is_default());
        let mut pane = CopilotPane::default();
        pane.toggle();
        assert!(!pane.persisted().is_default());
    }

    #[test]
    fn a_saved_width_is_kept_inside_the_limits() {
        for (saved, expected) in [
            (10.0, MIN_WIDTH),
            (5000.0, MAX_WIDTH),
            (512.0, 512.0),
            (f32::NAN, DEFAULT_WIDTH),
        ] {
            let pane = CopilotPane::restored(PersistedCopilot {
                open: true,
                width: saved,
                ..PersistedCopilot::default()
            });
            assert_eq!(pane.persisted().width, expected);
            assert!(pane.is_open());
        }
    }

    #[test]
    fn a_row_without_the_pane_loads_closed() {
        let saved: PersistedCopilot = serde_json::from_str("{}").unwrap();
        assert_eq!(saved, PersistedCopilot::default());
        let partial: PersistedCopilot = serde_json::from_str(r#"{"open":true}"#).unwrap();
        assert_eq!(partial.width, DEFAULT_WIDTH);
    }

    #[test]
    fn the_pane_is_saved_and_restored_with_the_workspace() {
        let mut workspace = empty_workspace(3);
        workspace.copilot = CopilotPane::restored(PersistedCopilot {
            open: true,
            width: 480.0,
            ..PersistedCopilot::default()
        });
        let saved = workspace.persisted();
        let json = serde_json::to_string(&saved).unwrap();
        let back: super::super::PersistedWorkspace = serde_json::from_str(&json).unwrap();
        assert_eq!(back.copilot.width, 480.0);
        assert!(back.copilot.open);
        let closed = empty_workspace(4).persisted();
        assert!(!serde_json::to_string(&closed).unwrap().contains("copilot"));
    }

    #[test]
    fn an_older_save_without_the_chat_and_queue_loads_a_draft() {
        let saved: PersistedCopilot = serde_json::from_str(r#"{"open":true,"width":400}"#).unwrap();
        assert!(saved.session.is_none() && saved.queue.is_empty());
        let json = serde_json::to_string(&saved).unwrap();
        assert!(!json.contains("session") && !json.contains("queue"));
        let pane = CopilotPane::restored(saved);
        assert!(pane.restore.is_none() && pane.queue.is_empty());
    }

    #[test]
    fn a_restart_reopens_the_last_chat_and_keeps_the_queue_unsent() {
        let workspace = empty_workspace(60);
        let (store, context) = (&workspace.store, workspace.copilot_context());
        let mut before = saved_pane(store, "s-back", "what is RSI");
        before.queue = vec!["later".into(), "/compact".into()];
        let json = serde_json::to_string(&before.persisted()).unwrap();
        let mut after = CopilotPane::restored(serde_json::from_str(&json).unwrap());
        // Nothing is read until a frame has the store; the tab still saves what it holds.
        assert_eq!(after.persisted().session.as_deref(), Some("s-back"));
        let ctx = egui::Context::default();
        after.poll(&ctx, store);
        assert_eq!(after.session.as_deref(), Some("s-back"));
        assert_eq!(after.transcript.messages().len(), 1);
        assert_eq!(after.queue, ["later", "/compact"]);
        // Frames go by and nothing is sent.
        after.poll(&ctx, store);
        assert!(!after.pump_due && !after.busy() && after.run.is_none());
        assert_eq!(after.queue.len(), 2);
        assert_eq!(after.persisted().queue, ["later", "/compact"]);
        let _ = context;
    }

    #[test]
    fn a_chat_that_is_gone_reopens_as_a_draft_and_keeps_the_queue() {
        let workspace = empty_workspace(61);
        let store = &workspace.store;
        let mut pane = CopilotPane::restored(PersistedCopilot {
            open: true,
            session: Some("s-gone".into()),
            queue: vec!["kept".into()],
            ..PersistedCopilot::default()
        });
        pane.poll(&egui::Context::default(), store);
        assert!(pane.session.is_none() && pane.transcript.is_empty());
        assert_eq!(pane.queue, ["kept"]);
        let saved = pane.persisted();
        assert!(saved.session.is_none(), "the dead link is not kept");
    }

    #[test]
    fn new_chat_clears_the_conversation_and_the_notice() {
        let mut pane = CopilotPane::default();
        pane.transcript.push_user("hi", 0);
        pane.notice = Some(Notice::NoModel("x".into()));
        pane.new_chat();
        assert!(pane.transcript.is_empty());
        assert!(pane.notice.is_none());
    }

    fn saved_pane(store: &SharedStore, id: &str, question: &str) -> CopilotPane {
        let mut transcript = Transcript::default();
        transcript.push_user(question, 1);
        history::create(store, id, transcript.messages(), 1);
        let mut pane = CopilotPane::default();
        pane.open_session(id, store);
        pane
    }

    #[test]
    fn a_draft_is_not_saved_and_opening_a_session_loads_its_transcript() {
        let workspace = empty_workspace(20);
        let store = &workspace.store;
        let mut pane = CopilotPane::default();
        pane.new_chat();
        pane.refresh(store);
        assert!(pane.session.is_none() && pane.sessions.is_empty());
        let opened = saved_pane(store, "s-open", "what is RSI");
        assert_eq!(opened.session.as_deref(), Some("s-open"));
        assert_eq!(opened.transcript.messages().len(), 1);
        assert_eq!(opened.current.as_ref().unwrap().title, DEFAULT_TITLE);
    }

    #[test]
    fn switching_chats_is_blocked_while_a_request_runs() {
        use crate::service::llm::backend::scripted::ScriptedBackend;
        let workspace = empty_workspace(21);
        let store = &workspace.store;
        let mut pane = saved_pane(store, "s-a", "one");
        let mut other = Transcript::default();
        other.push_user("two", 1);
        history::create(store, "s-b", other.messages(), 2);
        let ctx = egui::Context::default();
        let turn = copilot::turn(&pane.transcript, String::new(), None);
        pane.run = Some(Run::start(&ctx, Box::new(ScriptedBackend), turn, None).unwrap());
        pane.open_session("s-b", store);
        pane.new_chat();
        pane.delete_session(store);
        assert_eq!(pane.session.as_deref(), Some("s-a"));
        assert!(history::load_session(store, "s-a").is_some());
        pane.run = None;
        pane.open_session("s-b", store);
        assert_eq!(pane.session.as_deref(), Some("s-b"));
    }

    #[test]
    fn a_session_cleared_in_settings_is_dropped_by_the_pane_on_its_next_frame() {
        let workspace = empty_workspace(22);
        let store = &workspace.store;
        let mut pane = saved_pane(store, "s-clear", "hi");
        pane.open = true;
        history::clear(&degenview_market_core::lock::lock(store)).unwrap();
        pane.poll(&egui::Context::default(), store);
        assert!(pane.session.is_none() && pane.transcript.is_empty());
        assert!(pane.sessions.is_empty());
    }

    #[test]
    fn deleting_the_open_chat_starts_a_draft_and_renaming_keeps_it() {
        let workspace = empty_workspace(23);
        let store = &workspace.store;
        let mut pane = saved_pane(store, "s-del", "hi");
        pane.rename_session("Plan", store);
        assert_eq!(pane.current.as_ref().unwrap().title, "Plan");
        pane.delete_session(store);
        assert!(pane.session.is_none() && pane.transcript.is_empty());
        assert!(history::listing(store, None).sessions.is_empty());
    }

    #[test]
    fn open_ai_settings_is_passed_up_and_dismiss_clears_the_notice() {
        let workspace = empty_workspace(5);
        let mut pane = CopilotPane {
            notice: Some(Notice::NoModel("x".into())),
            ..CopilotPane::default()
        };
        let ctx = egui::Context::default();
        let asked = pane.handle(
            &ctx,
            vec![Action::OpenAiSettings, Action::DismissNotice],
            &workspace.store,
            &workspace.copilot_context(),
        );
        assert_eq!(asked, vec![WorkspaceAction::OpenAiSettings]);
        assert!(pane.notice.is_none());
    }

    #[test]
    fn the_context_names_the_tab_and_has_no_chart_in_an_empty_one() {
        let context = empty_workspace(9).copilot_context();
        assert_eq!(context.workspace_id, "9");
        assert_eq!(context.chart, None);
    }

    #[test]
    fn the_chart_tools_are_handed_over_once_and_a_pane_without_them_has_none() {
        let mut workspace = empty_workspace(10);
        assert!(workspace.copilot.tools.is_none());
        let first = McpShared::new();
        workspace.set_chart_tools(&first);
        workspace.set_chart_tools(&McpShared::new());
        assert!(Arc::ptr_eq(
            workspace.copilot.tools.as_ref().unwrap(),
            &first
        ));
    }

    #[test]
    fn the_pane_draws_in_a_workspace_and_reports_its_width() {
        let mut workspace = empty_workspace(6);
        workspace.copilot.toggle();
        let mut screen = crate::ui::render_tests::Screen::new(egui::vec2(1200.0, 700.0));
        let paper = std::sync::Arc::new(std::sync::Mutex::new(
            crate::host::paper::PaperHost::load(workspace.store.clone()),
        ));
        for _ in 0..4 {
            screen.run(Vec::new(), |ui| {
                workspace.ui(ui, &paper);
            });
        }
        let width = workspace.copilot.persisted().width;
        assert!((MIN_WIDTH..=MAX_WIDTH).contains(&width));
    }

    // The queue and compaction, driven with stand-in backends so no CLI is started.

    use crate::model::copilot::{AgentEvent, COMPACT_SYSTEM, TurnUsage};
    use crate::service::llm::backend::AgentTurn;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// Answers at once: "gist" to the summary job, "ok" to a chat turn.
    struct Echo;
    /// Answers after a pause, long enough to queue behind.
    struct Slow;
    /// Runs until it is stopped.
    struct Hangs;
    /// Fails.
    struct Breaks;

    fn answer(turn: &AgentTurn, emit: &mut dyn FnMut(AgentEvent)) {
        emit(AgentEvent::RunStarted);
        let text = if turn.system == COMPACT_SYSTEM {
            "gist"
        } else {
            "ok"
        };
        emit(AgentEvent::TextDelta(text.to_owned()));
        emit(AgentEvent::RunFinished);
    }

    impl AgentBackend for Echo {
        fn run_turn(
            &self,
            turn: AgentTurn,
            _cancel: &AtomicBool,
            emit: &mut dyn FnMut(AgentEvent),
        ) -> Result<(), LlmError> {
            answer(&turn, emit);
            Ok(())
        }
    }

    impl AgentBackend for Slow {
        fn run_turn(
            &self,
            turn: AgentTurn,
            _cancel: &AtomicBool,
            emit: &mut dyn FnMut(AgentEvent),
        ) -> Result<(), LlmError> {
            std::thread::sleep(Duration::from_millis(80));
            answer(&turn, emit);
            Ok(())
        }
    }

    impl AgentBackend for Hangs {
        fn run_turn(
            &self,
            _turn: AgentTurn,
            cancel: &AtomicBool,
            emit: &mut dyn FnMut(AgentEvent),
        ) -> Result<(), LlmError> {
            emit(AgentEvent::RunStarted);
            while !cancel.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(LlmError::Cancelled)
        }
    }

    impl AgentBackend for Breaks {
        fn run_turn(
            &self,
            _turn: AgentTurn,
            _cancel: &AtomicBool,
            emit: &mut dyn FnMut(AgentEvent),
        ) -> Result<(), LlmError> {
            emit(AgentEvent::RunStarted);
            Err(LlmError::Network("down".into()))
        }
    }

    fn with_backend(make: fn() -> Box<dyn AgentBackend>) -> CopilotPane {
        CopilotPane {
            test_backend: Some(make),
            ..CopilotPane::default()
        }
    }

    /// A conversation of `turns` finished exchanges whose last turn used `context` tokens.
    fn talked(pane: &mut CopilotPane, turns: usize, context: u64) {
        for i in 0..turns {
            pane.transcript.push_user(&format!("q{i}"), 0);
            pane.transcript.apply(AgentEvent::RunStarted, 1);
            pane.transcript
                .apply(AgentEvent::TextDelta(format!("a{i}")), 2);
            pane.transcript.apply(
                AgentEvent::Usage(TurnUsage {
                    models: Vec::new(),
                    context,
                    window: 0,
                }),
                3,
            );
            pane.transcript.apply(AgentEvent::RunFinished, 4);
        }
    }

    /// Frames until nothing runs and nothing is due.
    fn settle(pane: &mut CopilotPane, store: &SharedStore, context: &ChartContext) {
        let ctx = egui::Context::default();
        let start = std::time::Instant::now();
        loop {
            pane.poll(&ctx, store);
            if pane.pump_due {
                pane.pump(&ctx, store, context);
            }
            if !pane.busy() && !pane.pump_due {
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "still busy");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn said(pane: &CopilotPane, role: Role) -> Vec<String> {
        pane.transcript
            .messages()
            .iter()
            .filter(|message| message.role == role && message.compaction().is_none())
            .map(|message| message.text())
            .collect()
    }

    #[test]
    fn messages_sent_while_a_reply_runs_are_queued_and_sent_in_order() {
        let workspace = empty_workspace(40);
        let (store, context) = (&workspace.store, workspace.copilot_context());
        let ctx = egui::Context::default();
        let mut pane = with_backend(|| Box::new(Slow));
        pane.submit(&ctx, "one".into(), store, &context);
        pane.submit(&ctx, "two".into(), store, &context);
        pane.submit(&ctx, " three ".into(), store, &context);
        assert!(pane.run.is_some());
        assert_eq!(pane.queue, ["two", "three"]);
        assert_eq!(said(&pane, Role::User), ["one"]);
        settle(&mut pane, store, &context);
        assert!(pane.queue.is_empty());
        assert_eq!(said(&pane, Role::User), ["one", "two", "three"]);
        assert_eq!(said(&pane, Role::Assistant), ["ok", "ok", "ok"]);
    }

    #[test]
    fn a_stop_keeps_the_queue_and_only_send_goes_on() {
        let workspace = empty_workspace(41);
        let (store, context) = (&workspace.store, workspace.copilot_context());
        let ctx = egui::Context::default();
        let mut pane = with_backend(|| Box::new(Hangs));
        pane.submit(&ctx, "a".into(), store, &context);
        pane.submit(&ctx, "b".into(), store, &context);
        pane.stop(store);
        settle(&mut pane, store, &context);
        assert_eq!(pane.queue, ["b"]);
        assert_eq!(said(&pane, Role::User), ["a"]);
        assert!(!pane.busy());
        // Send with an empty box goes on with what was left.
        pane.submit(&ctx, String::new(), store, &context);
        assert!(pane.queue.is_empty() && pane.run.is_some());
        assert_eq!(said(&pane, Role::User), ["a", "b"]);
        pane.stop(store);
    }

    #[test]
    fn a_failed_reply_keeps_the_queue_unsent() {
        let workspace = empty_workspace(42);
        let (store, context) = (&workspace.store, workspace.copilot_context());
        let ctx = egui::Context::default();
        let mut pane = with_backend(|| Box::new(Breaks));
        pane.submit(&ctx, "a".into(), store, &context);
        pane.submit(&ctx, "b".into(), store, &context);
        settle(&mut pane, store, &context);
        assert!(matches!(pane.notice, Some(Notice::Failed(_))));
        assert_eq!(pane.queue, ["b"]);
        assert_eq!(said(&pane, Role::User), ["a"]);
    }

    #[test]
    fn a_queued_message_is_removed_with_its_cross() {
        let workspace = empty_workspace(43);
        let (store, context) = (&workspace.store, workspace.copilot_context());
        let ctx = egui::Context::default();
        let mut pane = with_backend(|| Box::new(Hangs));
        for text in ["a", "b", "c"] {
            pane.submit(&ctx, text.into(), store, &context);
        }
        assert_eq!(pane.queue, ["b", "c"]);
        pane.handle(
            &ctx,
            vec![Action::Unqueue(0), Action::Unqueue(9)],
            store,
            &context,
        );
        assert_eq!(pane.queue, ["c"]);
        pane.stop(store);
    }

    #[test]
    fn an_unknown_command_is_refused_and_stays_in_the_box() {
        let workspace = empty_workspace(44);
        let (store, context) = (&workspace.store, workspace.copilot_context());
        let ctx = egui::Context::default();
        let mut pane = with_backend(|| Box::new(Echo));
        pane.draft = "/help".into();
        pane.submit(&ctx, "/help".into(), store, &context);
        assert_eq!(
            pane.notice,
            Some(Notice::Info(
                "Unknown command. Type / to see the commands.".into()
            ))
        );
        assert_eq!(pane.draft, "/help");
        assert!(pane.transcript.is_empty() && pane.queue.is_empty() && !pane.busy());
    }

    #[test]
    fn a_task_command_that_cannot_run_keeps_the_draft_and_says_why() {
        let workspace = empty_workspace(43);
        let (store, context) = (&workspace.store, workspace.copilot_context());
        let ctx = egui::Context::default();
        let mut pane = with_backend(|| Box::new(Echo));
        for text in ["/best-of-n 0 why", "/thesis-killer", "/best-of-n 2 why"] {
            pane.draft = text.into();
            pane.submit(&ctx, text.into(), store, &context);
            assert!(matches!(pane.notice, Some(Notice::Info(_))), "{text}");
            assert_eq!(pane.draft, text);
            assert!(pane.transcript.is_empty() && pane.queue.is_empty() && !pane.busy());
        }
    }

    #[test]
    fn new_starts_a_draft_when_idle_and_is_refused_while_a_reply_runs() {
        let workspace = empty_workspace(46);
        let (store, context) = (&workspace.store, workspace.copilot_context());
        let ctx = egui::Context::default();
        let mut pane = with_backend(|| Box::new(Echo));
        pane.submit(&ctx, "hello".into(), store, &context);
        settle(&mut pane, store, &context);
        assert!(pane.session.is_some() && !pane.transcript.is_empty());
        pane.draft = "/new".into();
        pane.submit(&ctx, "/new".into(), store, &context);
        assert!(pane.session.is_none() && pane.transcript.is_empty());
        assert_eq!(pane.draft, "");
        assert!(
            pane.queue.is_empty(),
            "a command is never sent to the model"
        );

        let mut pane = with_backend(|| Box::new(Slow));
        pane.submit(&ctx, "one".into(), store, &context);
        pane.draft = "/new".into();
        pane.submit(&ctx, "/new".into(), store, &context);
        assert!(pane.session.is_some() && pane.run.is_some());
        assert_eq!(pane.draft, "/new", "the text stays");
        assert!(matches!(pane.notice, Some(Notice::Info(_))));
        assert!(pane.queue.is_empty());
    }

    #[test]
    fn the_pick_of_a_draft_goes_into_the_session_on_the_first_send_and_comes_back() {
        let workspace = empty_workspace(47);
        let (store, context) = (&workspace.store, workspace.copilot_context());
        let ctx = egui::Context::default();
        let mut pane = with_backend(|| Box::new(Echo));
        pane.set_model("haiku".into(), store);
        pane.set_effort(Some(Effort::High), store);
        assert!(pane.session.is_none(), "picking saves nothing yet");
        pane.submit(&ctx, "hello".into(), store, &context);
        settle(&mut pane, store, &context);
        let id = pane.session.clone().unwrap();
        let saved = history::load_session(store, &id).unwrap();
        assert_eq!(
            saved.pick(),
            Pick {
                model: Some("haiku".into()),
                effort: Some(Effort::High)
            }
        );
        // A change inside the chat is saved too.
        pane.set_effort(None, store);
        assert_eq!(
            history::load_session(store, &id).unwrap().pick().effort,
            None
        );
        // Another chat starts from the default, and the first one gets its pick back.
        pane.new_chat();
        assert_eq!(pane.pick, Pick::default());
        pane.open_session(&id, store);
        assert_eq!(pane.pick.model.as_deref(), Some("haiku"));
        assert_eq!(pane.pick.effort, None);
    }

    #[test]
    fn the_pickers_do_nothing_while_a_request_runs() {
        let workspace = empty_workspace(48);
        let (store, context) = (&workspace.store, workspace.copilot_context());
        let ctx = egui::Context::default();
        let mut pane = with_backend(|| Box::new(Slow));
        pane.submit(&ctx, "one".into(), store, &context);
        assert!(pane.busy());
        pane.set_model("opus".into(), store);
        pane.set_effort(Some(Effort::Max), store);
        assert_eq!(pane.pick, Pick::default());
    }

    #[test]
    fn a_chat_with_no_pick_uses_the_default_model_of_settings() {
        let workspace = empty_workspace(49);
        let mut pane = CopilotPane::default();
        let default = AiPrefs::default().claude_code_model;
        assert_eq!(pane.model(&workspace.store), default);
        pane.set_model("opus".into(), &workspace.store);
        assert_eq!(pane.model(&workspace.store), "opus");
    }

    fn choice(value: &str, supports: bool, levels: &[&str]) -> ModelChoice {
        ModelChoice {
            value: value.into(),
            name: value.into(),
            description: String::new(),
            supports_effort: supports,
            effort_levels: levels.iter().map(|level| (*level).to_owned()).collect(),
        }
    }

    #[test]
    fn an_effort_is_kept_only_for_a_model_that_lists_it() {
        let loaded = [
            choice("sonnet", true, &["low", "high"]),
            choice("plain", false, &[]),
            choice("open", true, &[]),
        ];
        assert_eq!(effort_for(&loaded, "sonnet", None), None);
        assert_eq!(
            effort_for(&loaded, "sonnet", Some(Effort::High)),
            Some(Effort::High)
        );
        assert_eq!(effort_for(&loaded, "sonnet", Some(Effort::Max)), None);
        assert_eq!(effort_for(&loaded, "plain", Some(Effort::High)), None);
        assert_eq!(
            effort_for(&loaded, "open", Some(Effort::Max)),
            Some(Effort::Max)
        );
        // A model the list does not mention, or no list yet, is trusted.
        assert_eq!(
            effort_for(&loaded, "other", Some(Effort::Low)),
            Some(Effort::Low)
        );
        assert_eq!(
            effort_for(&[], "sonnet", Some(Effort::Low)),
            Some(Effort::Low)
        );
        assert!(!effort_supported(&loaded, "plain"));
        assert!(effort_supported(&loaded, "other") && effort_supported(&[], "x"));
    }

    #[test]
    fn compact_on_an_empty_chat_says_there_is_nothing_to_do() {
        let workspace = empty_workspace(45);
        let (store, context) = (&workspace.store, workspace.copilot_context());
        let mut pane = with_backend(|| Box::new(Echo));
        pane.submit(
            &egui::Context::default(),
            "/compact".into(),
            store,
            &context,
        );
        assert_eq!(
            pane.notice,
            Some(Notice::Info("Nothing to compact yet.".into()))
        );
        assert!(!pane.busy() && pane.queue.is_empty());
    }

    #[test]
    fn compact_adds_a_marker_and_sends_nothing_to_the_model() {
        let workspace = empty_workspace(46);
        let (store, context) = (&workspace.store, workspace.copilot_context());
        let mut pane = with_backend(|| Box::new(Echo));
        talked(&mut pane, 2, 10);
        let before = pane.transcript.messages().len();
        pane.submit(
            &egui::Context::default(),
            "/compact".into(),
            store,
            &context,
        );
        assert!(pane.compaction.is_some() && pane.run.is_none());
        settle(&mut pane, store, &context);
        assert_eq!(pane.transcript.messages().len(), before + 1);
        let marker = pane.transcript.messages().last().unwrap();
        assert_eq!(marker.compaction(), Some("gist"));
        assert_eq!(
            said(&pane, Role::User),
            ["q0", "q1"],
            "/compact is not a message"
        );
        assert!(pane.notice.is_none());
    }

    #[test]
    fn a_long_context_is_compacted_before_the_next_message_goes() {
        let workspace = empty_workspace(47);
        let (store, context) = (&workspace.store, workspace.copilot_context());
        let ctx = egui::Context::default();
        let mut pane = with_backend(|| Box::new(Echo));
        talked(&mut pane, 3, crate::model::copilot::AUTO_COMPACT_TOKENS + 1);
        pane.submit(&ctx, "next".into(), store, &context);
        assert!(pane.compaction.is_some(), "the summary comes first");
        assert_eq!(pane.queue, ["next"]);
        assert_eq!(said(&pane, Role::User), ["q0", "q1", "q2"]);
        settle(&mut pane, store, &context);
        assert!(pane.queue.is_empty());
        let messages = pane.transcript.messages();
        let marker = messages
            .iter()
            .position(|m| m.compaction().is_some())
            .unwrap();
        let next = messages.iter().position(|m| m.text() == "next").unwrap();
        assert!(marker < next);
        assert_eq!(messages.last().unwrap().text(), "ok");
    }

    #[test]
    fn a_context_under_the_limit_is_not_compacted() {
        let workspace = empty_workspace(48);
        let (store, context) = (&workspace.store, workspace.copilot_context());
        let mut pane = with_backend(|| Box::new(Echo));
        talked(&mut pane, 3, crate::model::copilot::AUTO_COMPACT_TOKENS);
        pane.submit(&egui::Context::default(), "next".into(), store, &context);
        assert!(pane.compaction.is_none() && pane.run.is_some());
        settle(&mut pane, store, &context);
        assert!(
            pane.transcript
                .messages()
                .iter()
                .all(|m| m.compaction().is_none())
        );
    }

    #[test]
    fn a_failed_summary_changes_nothing_and_the_message_waits() {
        let workspace = empty_workspace(49);
        let (store, context) = (&workspace.store, workspace.copilot_context());
        let ctx = egui::Context::default();
        let mut pane = with_backend(|| Box::new(Breaks));
        talked(&mut pane, 3, crate::model::copilot::AUTO_COMPACT_TOKENS + 1);
        let before = pane.transcript.messages().to_vec();
        pane.submit(&ctx, "next".into(), store, &context);
        settle(&mut pane, store, &context);
        assert_eq!(pane.transcript.messages(), before);
        assert!(matches!(pane.notice, Some(Notice::CompactFailed(_))));
        assert_eq!(pane.queue, ["next"], "kept, not sent");
        assert!(!pane.busy());
        pane.submit(&ctx, "/compact".into(), store, &context);
        settle(&mut pane, store, &context);
        assert_eq!(pane.transcript.messages(), before);
    }

    #[test]
    fn a_stop_ends_a_summary_without_a_marker_or_an_error() {
        let workspace = empty_workspace(50);
        let (store, context) = (&workspace.store, workspace.copilot_context());
        let mut pane = with_backend(|| Box::new(Hangs));
        talked(&mut pane, 2, 10);
        let before = pane.transcript.messages().to_vec();
        pane.submit(
            &egui::Context::default(),
            "/compact".into(),
            store,
            &context,
        );
        assert!(pane.compaction.is_some());
        pane.stop(store);
        settle(&mut pane, store, &context);
        assert!(!pane.busy() && pane.notice.is_none());
        assert_eq!(pane.transcript.messages(), before);
    }

    #[test]
    fn switching_chats_is_blocked_during_a_summary_and_drops_the_queue_after() {
        let workspace = empty_workspace(51);
        let (store, context) = (&workspace.store, workspace.copilot_context());
        let mut pane = with_backend(|| Box::new(Hangs));
        talked(&mut pane, 2, 10);
        let ctx = egui::Context::default();
        pane.submit(&ctx, "/compact".into(), store, &context);
        pane.queue.push("later".into());
        pane.new_chat();
        assert!(!pane.transcript.is_empty() && pane.queue == ["later"]);
        pane.stop(store);
        pane.new_chat();
        assert!(pane.transcript.is_empty() && pane.queue.is_empty());
    }

    // Explain range.

    /// Remembers what the model was sent, then answers.
    struct Records;
    static SENT: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

    impl AgentBackend for Records {
        fn run_turn(
            &self,
            turn: AgentTurn,
            _cancel: &AtomicBool,
            emit: &mut dyn FnMut(AgentEvent),
        ) -> Result<(), LlmError> {
            if let Some(last) = turn.messages.first() {
                SENT.lock().unwrap().push(last.content.clone());
            }
            answer(&turn, emit);
            Ok(())
        }
    }

    fn explain_start() -> ExplainStart {
        ExplainStart {
            title: "Explain BTCUSDT 2024-05-01\u{2013}2024-05-09".to_owned(),
            binding: RangeBinding {
                chart_id: "3".to_owned(),
                from_ms: 1_000,
                to_ms: 9_000,
            },
            visible: "Explain this range: A to B".to_owned(),
            hidden: "HIDDEN FACTS".to_owned(),
        }
    }

    #[test]
    fn an_explain_chat_is_new_named_bound_and_its_hidden_part_reaches_only_the_model() {
        let workspace = empty_workspace(60);
        let (store, context) = (&workspace.store, workspace.copilot_context());
        let ctx = egui::Context::default();
        let mut pane = with_backend(|| Box::new(Records));
        pane.submit(&ctx, "an older chat".into(), store, &context);
        settle(&mut pane, store, &context);
        let older = pane.session.clone().expect("saved");
        assert!(pane.start_explain(&ctx, store, &context, explain_start()));
        assert!(pane.open);
        let id = pane.session.clone().expect("a new session");
        assert_ne!(id, older, "a new chat, the old one stays saved");
        settle(&mut pane, store, &context);
        let saved = history::load_session(store, &id).expect("saved");
        assert_eq!(saved.title, "Explain BTCUSDT 2024-05-01\u{2013}2024-05-09");
        assert_eq!(saved.range, Some(explain_start().binding));
        assert_eq!(said(&pane, Role::User), ["Explain this range: A to B"]);
        assert!(history::load_session(store, &older).is_some());
        assert_eq!(
            pane.current.as_ref().unwrap().title,
            saved.title,
            "no generated title replaced it"
        );
        let sent = SENT.lock().unwrap();
        assert!(
            sent.iter()
                .any(|text| text.starts_with("Explain this range: A to B")
                    && text.contains("HIDDEN FACTS"))
        );
        assert!(
            !sent
                .iter()
                .any(|text| text.starts_with("an older chat") && text.contains("HIDDEN"))
        );
        assert!(saved.messages[0].hidden.is_some());
    }

    #[test]
    fn opening_a_saved_explain_chat_binds_the_pane_again_and_a_new_chat_unbinds_it() {
        let workspace = empty_workspace(61);
        let (store, context) = (&workspace.store, workspace.copilot_context());
        let ctx = egui::Context::default();
        let mut pane = with_backend(|| Box::new(Echo));
        pane.start_explain(&ctx, store, &context, explain_start());
        settle(&mut pane, store, &context);
        let id = pane.session.clone().unwrap();
        pane.new_chat();
        assert!(pane.explain.is_none());
        pane.open_session(&id, store);
        assert_eq!(
            pane.explain
                .as_ref()
                .map(|(_, binding)| binding.chart_id.as_str()),
            Some("3")
        );
        assert!(pane.band().is_none(), "no band while nothing runs");
    }

    #[test]
    fn the_band_follows_the_run_and_goes_away_when_it_ends() {
        let workspace = empty_workspace(62);
        let (store, context) = (&workspace.store, workspace.copilot_context());
        let ctx = egui::Context::default();
        let mut pane = with_backend(|| Box::new(Hangs));
        assert!(pane.band().is_none());
        pane.start_explain(&ctx, store, &context, explain_start());
        let (chart, band) = pane.band().expect("a band while the run is active");
        assert_eq!(chart, "3");
        assert_eq!((band.from_ms, band.to_ms), (1_000, 9_000));
        assert!(band.title.starts_with("Explain BTCUSDT"));
        assert_eq!(band.lines, ["Queued\u{2026}"]);
        assert!(!band.failed);
        let until = Instant::now() + Duration::from_secs(5);
        while pane
            .band()
            .is_some_and(|(_, band)| band.lines != ["Thinking\u{2026}"])
        {
            pane.poll(&ctx, store);
            assert!(Instant::now() < until, "the reply never started");
            std::thread::sleep(Duration::from_millis(5));
        }
        pane.stop(store);
        settle(&mut pane, store, &context);
        assert!(pane.band().is_none());
    }

    #[test]
    fn a_failed_run_keeps_a_band_with_a_retry_that_sends_the_hidden_part_again() {
        let workspace = empty_workspace(63);
        let (store, context) = (&workspace.store, workspace.copilot_context());
        let ctx = egui::Context::default();
        let mut pane = with_backend(|| Box::new(Breaks));
        pane.start_explain(&ctx, store, &context, explain_start());
        settle(&mut pane, store, &context);
        let (_, band) = pane.band().expect("a failed run keeps its band");
        assert!(band.failed);
        pane.retry(&ctx, store, &context);
        assert!(pane.run.is_some(), "the retry started a run");
        assert_eq!(
            pane.transcript.last_user_hidden().as_deref(),
            Some("HIDDEN FACTS")
        );
        assert_eq!(said(&pane, Role::User), ["Explain this range: A to B"]);
        settle(&mut pane, store, &context);
        assert!(pane.band().is_some_and(|(_, band)| band.failed));
        pane.new_chat();
        assert!(pane.band().is_none());
    }

    #[test]
    fn an_explain_request_is_refused_while_a_reply_runs() {
        let workspace = empty_workspace(64);
        let (store, context) = (&workspace.store, workspace.copilot_context());
        let ctx = egui::Context::default();
        let mut pane = with_backend(|| Box::new(Hangs));
        pane.submit(&ctx, "busy".into(), store, &context);
        let session = pane.session.clone();
        assert!(!pane.start_explain(&ctx, store, &context, explain_start()));
        assert_eq!(pane.session, session);
        assert!(pane.explain.is_none());
        assert!(matches!(pane.notice, Some(Notice::Info(_))));
        pane.stop(store);
    }

    #[test]
    fn the_band_only_belongs_to_the_chart_it_was_drawn_on() {
        let workspace = empty_workspace(65);
        let (store, context) = (&workspace.store, workspace.copilot_context());
        let ctx = egui::Context::default();
        let mut pane = with_backend(|| Box::new(Hangs));
        pane.start_explain(&ctx, store, &context, explain_start());
        let (chart, _) = pane.band().expect("a band");
        assert_eq!(chart, "3");
        pane.stop(store);
    }

    #[test]
    fn always_allow_saves_a_rule_for_an_easy_change_and_never_for_a_delete() {
        use crate::mcp::confirm::{PendingView, Summary};
        use crate::mcp::session::SessionQuestion;
        let workspace = empty_workspace(66);
        let store = &workspace.store;
        let shared = McpShared::new();
        let mut pane = CopilotPane {
            tools: Some(shared.clone()),
            owner: 7,
            ..CopilotPane::default()
        };
        let question = |id, tool: &str, reusable| SessionQuestion {
            owner: 7,
            tool: tool.to_owned(),
            reusable,
            view: PendingView {
                id,
                client_name: "Chart co-pilot".into(),
                summary: Summary::new(
                    crate::model::mcp::operation::Operation::AddChart,
                    "on a chart",
                ),
                expires_in: Duration::from_secs(60),
            },
            published: Instant::now(),
        };
        shared.publish_questions(vec![
            question(1, "degenview_add_drawings", true),
            question(2, "degenview_delete_drawings", false),
        ]);
        let ctx = egui::Context::default();
        pane.answer(&ctx, 1, Choice::Always, store);
        pane.answer(&ctx, 2, Choice::Always, store);
        assert_eq!(
            rules::load(&lock(store)).tools(),
            ["degenview_add_drawings"],
            "a delete's question never saves a rule"
        );
        assert_eq!(pane.allowed, ["degenview_add_drawings"]);
        assert_eq!(shared.take_answers().len(), 2, "both answers reach the app");
        // "Allow for this chat" saves nothing.
        shared.publish_questions(vec![question(3, "degenview_set_timeframe", true)]);
        pane.answer(&ctx, 3, Choice::ForChat, store);
        assert_eq!(
            rules::load(&lock(store)).tools(),
            ["degenview_add_drawings"]
        );
        // A new chat forgets what was allowed for the chat, and the rule stays.
        pane.leave();
        assert!(pane.allowed.is_empty());
        assert_eq!(
            rules::load(&lock(store)).tools(),
            ["degenview_add_drawings"]
        );
    }
}
