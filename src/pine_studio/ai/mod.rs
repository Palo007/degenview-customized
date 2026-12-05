//! The assistant's state: the conversation about the open script, the request in flight, and the
//! change it proposed. No egui and no store; `ai::host` connects it to the Pine Studio and
//! `ai::panel` draws it.
//!
//! A reply streams on its own thread and arrives over a channel, so the UI never waits on the
//! network. Nothing here changes the script: a finished reply becomes a [`Proposal`] that the user
//! accepts or discards, and accepting goes through the editor as one undo step.

pub(in crate::pine_studio) mod agent;
pub(in crate::pine_studio) mod backtest;
pub(in crate::pine_studio) mod cli;
pub(in crate::pine_studio) mod compaction;
#[cfg(test)]
pub(in crate::pine_studio) mod gallery;
pub mod history;
pub(in crate::pine_studio) mod host;
pub(in crate::pine_studio) mod models;
pub(in crate::pine_studio) mod optimize;
pub(in crate::pine_studio) mod outline;
pub(in crate::pine_studio) mod panel;
pub(in crate::pine_studio) mod plan;
pub(in crate::pine_studio) mod profile;
pub(in crate::pine_studio) mod prompt;
pub(in crate::pine_studio) mod resume;
pub(in crate::pine_studio) mod review;
pub(in crate::pine_studio) mod review_view;
pub(in crate::pine_studio) mod run_history;
#[cfg(test)]
pub(in crate::pine_studio) mod studio_tests;
pub(in crate::pine_studio) mod tools;

use super::editor::diff::DiffSnapshot;
use crate::clock::now_ms;
use crate::host::copilot::compact::Compaction;
use crate::i18n::{tr, tr_n};
use crate::mcp::state::McpShared;
use crate::model::copilot::{LimitNotice, Pick, Question, Reply, UsageTotals, model_title};
use crate::model::pine::script::ScriptId;
use crate::pine::syntax::token::{Diagnostic, DiagnosticSeverity};
use crate::service::llm::backend::Replies;
use crate::service::llm::prefs::AiPrefs;
use crate::service::llm::report::ErrorReport;
use crate::service::llm::{ChatRequest, LlmError, LlmProvider, ProviderKind};
use crate::service::work_queue::Pending;
use agent::{AgentSetup, Ended, Progress};
use cli::CliJob;
use eframe::egui;
use models::ModelList;
use plan::Plan;
use prompt::{Mode, Turn};
use resume::CliChat;
use review::Review;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Instant;
use tools::Draft;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Notice {
    /// What the notice says; for a provider's failure, its headline.
    pub text: String,
    pub error: bool,
    /// A provider's failure, with its detail and request id.
    pub report: Option<ErrorReport>,
    /// What is wrong is in the settings (Claude Code is missing or signed out), so the notice
    /// offers to open them.
    pub needs_setup: bool,
}

impl Notice {
    pub fn error(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            error: true,
            report: None,
            needs_setup: false,
        }
    }

    /// An error from a provider, whole.
    pub fn failure(report: ErrorReport) -> Self {
        Self {
            text: report.headline.clone(),
            error: true,
            report: Some(report),
            needs_setup: false,
        }
    }

    /// Why a request could not be made or ended, as a provider's failure. Claude Code missing or
    /// signed out is fixed in the settings, so the notice offers to open them.
    pub fn from_error(error: &LlmError) -> Self {
        Self {
            needs_setup: matches!(error, LlmError::NotInstalled | LlmError::SignedOut),
            ..Self::failure(error.report())
        }
    }

    /// The error as a report: the provider's own, or a plain message of ours.
    pub fn error_report(&self) -> ErrorReport {
        self.report
            .clone()
            .unwrap_or_else(|| ErrorReport::message(self.text.clone()))
    }

    pub fn info(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            error: false,
            report: None,
            needs_setup: false,
        }
    }
}

/// A whole script the model wrote, waiting for the user.
#[derive(Clone, Debug)]
pub struct Proposal {
    /// The script as it was when the request was made. Accepting is refused if the editor no
    /// longer holds exactly this, so a change is never applied over typing it knew nothing of.
    pub base: String,
    pub script: String,
    pub changes: DiffSnapshot,
    pub errors: usize,
    pub warnings: usize,
    /// Set when the work is not all of what was asked: the assistant stopped, ran out of steps or
    /// failed part-way. The changes are still reviewed before anything is applied.
    pub note: Option<String>,
}

/// One tool call in the transcript: what it is doing, and what it came to.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ToolStep {
    pub id: String,
    pub label: String,
    pub outcome: Option<StepOutcome>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StepOutcome {
    pub summary: String,
    pub ok: bool,
    /// What the model was told.
    pub detail: String,
}

/// What happened between a message and its reply, in order. Shown for the latest exchange only and
/// never saved: history keeps the words.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Entry {
    /// What the model said before calling tools.
    Said(String),
    Tool(ToolStep),
    /// What the model thought, through Claude Code only.
    Reasoning(String),
    /// What the model asked the user, through Claude Code only. While `reply` is none the run
    /// waits for the answer. Memory only, like the rest of the trail.
    Ask {
        request_id: String,
        questions: Vec<Question>,
        reply: Option<Reply>,
    },
}

/// How long the latest request worked and who did the work, for the header over its trail. Memory
/// only, like the trail.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Work {
    pub started_ms: i64,
    /// When the request ended or was stopped; none while it runs.
    pub ended_ms: Option<i64>,
    /// The model as shown: a title once Claude Code names it, the configured id on the API path.
    pub model: Option<String>,
    /// False once the request failed or was stopped.
    pub ok: bool,
}

impl Work {
    /// Milliseconds worked as of `now_ms`.
    pub fn worked_ms(&self, now_ms: i64) -> i64 {
        (self.ended_ms.unwrap_or(now_ms) - self.started_ms).max(0)
    }
}

/// A message typed while a reply ran (or waited on), with the mode it was typed in. Memory only: it
/// is about the script as it is when it is sent.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Queued {
    pub text: String,
    /// Images that go with it; already stored on disk.
    pub images: Vec<crate::model::attachment::Attachment>,
    pub mode: Mode,
}

enum Event {
    Progress(Progress),
    Done(Result<Ended, LlmError>),
}

/// The answer to a model-list request: the ids, or why they could not be had.
type ModelsPending = Pending<Result<Vec<String>, ErrorReport>>;

/// A request in flight. Dropping it asks the thread to stop.
struct Run {
    rx: Receiver<Event>,
    cancel: Arc<AtomicBool>,
    base: String,
    typed: String,
    /// The images sent with `typed`.
    images: Vec<crate::model::attachment::Attachment>,
    mode: Mode,
    /// The assistant's working copy, if it has tools; read when the request is stopped.
    draft: Option<Draft>,
    /// Auto was on when the request was sent. Flipping the switch while it runs changes nothing.
    auto: bool,
    /// The model a request through Claude Code asked for; none for an API provider.
    cli_model: Option<String>,
    /// The Claude Code executable the request ran with, kept for the job that names the chat.
    cli_exe: Option<PathBuf>,
}

impl Drop for Run {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// How a request ended.
pub struct Finished {
    result: Result<Ended, LlmError>,
    base: String,
    typed: String,
    images: Vec<crate::model::attachment::Attachment>,
    mode: Mode,
    draft: Option<Draft>,
    auto: bool,
    cli_model: Option<String>,
    /// The Claude Code executable the request ran with; none for an API provider.
    pub cli_exe: Option<PathBuf>,
}

#[derive(Default)]
pub struct Assistant {
    /// The script this conversation is about; a different open script starts a new one.
    pub script_id: Option<ScriptId>,
    pub turns: Vec<Turn>,
    /// Whether a request may propose a change. Ask, until the user switches to Edit.
    pub mode: Mode,
    /// The message being typed.
    pub input: String,
    /// The images waiting to go with it.
    pub tray: crate::ui::kit::Tray,
    /// The images of the request about to start: `begin` takes them into the request in flight.
    pub outgoing: Vec<crate::model::attachment::Attachment>,
    /// The reply so far, while one streams.
    pub streaming: String,
    /// The tools the latest request called, and what the model said between them.
    pub steps: Vec<Entry>,
    /// How long the latest request worked, for the header over `steps`.
    pub work: Option<Work>,
    /// The summary of the earlier turns being written, while it is.
    pub compaction: Option<Compaction>,
    /// How many turns the chat had when the summary was started: a marker goes in only if the chat
    /// is still exactly that.
    compaction_len: usize,
    /// Messages waiting to be sent, in order.
    pub queue: Vec<Queued>,
    /// After Stop or an error the queue waits for Send instead of going on by itself.
    pub queue_held: bool,
    pub proposal: Option<Proposal>,
    /// The request that made `proposal` was sent with Auto on, so the host may apply it.
    pub auto_requested: bool,
    /// The plan waiting for the user to approve, revise or discard it. Like a proposal it is kept in
    /// memory only; the plan's words are in the conversation either way.
    pub plan: Option<Plan>,
    /// The review sheet over `proposal`, while it is open.
    pub review: Option<Review>,
    pub notice: Option<Notice>,
    /// The input box takes the keyboard on the next frame.
    pub focus_input: bool,
    /// The transcript scrolls to its end on the next frame (a request started or ended).
    pub scroll_to_end: bool,
    /// The provider and model, read from the store while the panel is open.
    pub prefs: AiPrefs,
    pub prefs_loaded_at: Option<Instant>,
    /// The models each provider's key can use, filled when the model menu opens.
    pub models: HashMap<ProviderKind, ModelList>,
    /// What is typed in the model menu's filter.
    pub model_filter: String,
    models_rx: Option<(ProviderKind, ModelsPending)>,
    run: Option<Run>,
    /// The Claude Code conversation the open chat last ran in. Memory only: forgotten whenever the
    /// chat or the model stops being what it holds.
    pub cli_chat: Option<CliChat>,
    /// The saved chat that is open; none for a draft, which is saved when its first message is sent.
    pub chat_id: Option<String>,
    /// The open script's chats for the menu, as the store listed them at `chats_epoch`.
    pub chats: history::store::Listing,
    pub chats_epoch: u64,
    /// What every request of the open chat through Claude Code used.
    pub usage: UsageTotals,
    /// The model and effort the open chat is asked with, when the person chose. A draft's is saved
    /// with its first message.
    pub pick: Pick,
    /// The usage limit Claude Code warned of during the latest request, until a request ends without
    /// one. Not saved.
    pub limit: Option<LimitNotice>,
    /// A limit event arrived during the request in flight.
    limit_seen: bool,
    /// Where the user's answers wait for the request that asked. The backend holds a clone.
    pub replies: Replies,
    /// The chat id and path of the log the latest request through Claude Code writes, when it
    /// writes one. Kept by chat id, so a new chat does not offer the path of another.
    pub run_log: Option<(String, PathBuf)>,
    /// The app's MCP server, which a request through Claude Code reaches its tools on.
    server: Option<Arc<McpShared>>,
    /// What an API request uses in place of the network, in the tests that send through the host.
    #[cfg(test)]
    pub test_provider: Option<Arc<dyn Fn() -> Box<dyn LlmProvider> + Send + Sync>>,
    /// What the summary job runs on in place of Claude Code, in the tests.
    #[cfg(test)]
    pub compact_backend:
        Option<Arc<dyn Fn() -> Box<dyn crate::service::llm::backend::AgentBackend> + Send + Sync>>,
}

impl Assistant {
    pub fn is_running(&self) -> bool {
        self.run.is_some()
    }

    /// A reply is being written (or, for a longer script, a summary), so nothing else may start.
    pub fn is_busy(&self) -> bool {
        self.is_running() || self.compaction.is_some()
    }

    /// Makes `compaction` the summary being written for the chat as it is now.
    pub fn begin_compaction(&mut self, compaction: Compaction) {
        self.compaction_len = self.turns.len();
        self.compaction = Some(compaction);
    }

    /// Whether the open chat's latest request through Claude Code kept a log. Only the chat id is
    /// compared: whether the file is still there is looked at when the path is copied.
    pub fn has_run_log(&self) -> bool {
        match (&self.run_log, &self.chat_id) {
            (Some((chat, _)), Some(open)) => chat == open,
            _ => false,
        }
    }

    /// Whether the chat is still as it was when the summary was started.
    pub fn compaction_current(&self) -> bool {
        self.turns.len() == self.compaction_len
    }

    /// What the user sent, while its reply is still coming. It joins the history only when the
    /// reply ends, but it has to be on screen from the moment it is sent.
    pub fn pending_request(&self) -> Option<&str> {
        self.run.as_ref().map(|run| run.typed.as_str())
    }

    /// The images of that message.
    pub fn pending_images(&self) -> &[crate::model::attachment::Attachment] {
        self.run.as_ref().map_or(&[], |run| run.images.as_slice())
    }

    /// Starts a new conversation about another script: the old one is forgotten, any request
    /// stops, and the mode goes back to Ask. The typed message stays.
    pub fn reset(&mut self, script_id: Option<ScriptId>) {
        self.script_id = script_id;
        self.mode = Mode::Ask;
        self.clear();
    }

    /// Forgets this conversation and stops any request, keeping the script and the mode.
    pub fn clear(&mut self) {
        self.skip_open_questions();
        self.run = None;
        self.compaction = None;
        self.pick = Pick::default();
        self.cli_chat = None;
        self.chat_id = None;
        self.usage = UsageTotals::default();
        self.limit = None;
        self.limit_seen = false;
        self.turns.clear();
        self.streaming.clear();
        self.steps.clear();
        self.work = None;
        self.queue.clear();
        self.queue_held = false;
        self.proposal = None;
        self.plan = None;
        self.review = None;
        self.notice = None;
    }

    /// The model requests of this chat go to: the chat's own pick, else the default of the menu.
    pub fn effective_model(&self) -> String {
        self.pick
            .model
            .clone()
            .unwrap_or_else(|| self.prefs.pine_claude_code_model.clone())
    }

    /// Whether the next queued message may be sent: nothing runs, nothing was stopped or failed
    /// (the queue then waits for Send), and no change or plan waits for the user, which a new
    /// request would drop.
    pub fn queue_ready(&self) -> bool {
        !self.is_busy()
            && !self.queue_held
            && self.proposal.is_none()
            && self.plan.is_none()
            && !self.queue.is_empty()
    }

    /// Gives a message that was not answered back to the person: to the box when it is empty, else
    /// to the front of the queue, and the queue waits for Send either way.
    fn put_back(
        &mut self,
        text: String,
        images: Vec<crate::model::attachment::Attachment>,
        mode: Mode,
    ) {
        if self.input.trim().is_empty() && self.tray.is_empty() {
            self.input = text;
            self.tray.restore(images);
        } else {
            self.queue.insert(0, Queued { text, images, mode });
        }
        self.queue_held = true;
    }

    /// Switches mode. Refused while a request is running or a proposal or plan waits, so Ask can
    /// never sit beside an Apply button.
    pub fn set_mode(&mut self, mode: Mode) -> bool {
        if self.is_busy() || self.proposal.is_some() || self.plan.is_some() {
            return false;
        }
        self.mode = mode;
        true
    }

    /// Takes back the last exchange so it can be sent again or edited: its message is returned, the
    /// reply and any proposal over it are dropped, and the mode returns to the one it was made in.
    /// Only the last exchange, and never while a request runs.
    pub fn rewind_last(&mut self) -> Option<String> {
        let dir = crate::service::attachment::dir();
        let (text, images) = self.rewind_with_images(dir.as_deref())?;
        if !images.is_empty() {
            self.tray.restore(images);
        }
        Some(text)
    }

    /// Like `rewind_last`, but the images of the message are returned (read from `dir`; one that
    /// is gone is left out) and not put in the tray.
    pub fn rewind_with_images(
        &mut self,
        dir: Option<&std::path::Path>,
    ) -> Option<(String, Vec<crate::model::attachment::Attachment>)> {
        if self.is_busy() {
            return None;
        }
        let at = match self.turns.as_slice() {
            [
                ..,
                Turn::User(_) | Turn::UserWith { .. },
                Turn::Assistant { .. } | Turn::Interrupted { .. },
            ] => self.turns.len() - 2,
            [.., Turn::User(_) | Turn::UserWith { .. }] => self.turns.len() - 1,
            _ => return None,
        };
        let mode = match self.turns.last() {
            Some(Turn::Assistant { mode, .. } | Turn::Interrupted { mode }) => *mode,
            _ => self.mode,
        };
        let (text, refs) = match self.turns[at].clone() {
            Turn::User(text) => (text, Vec::new()),
            Turn::UserWith { text, images } => (text, images),
            _ => return None,
        };
        let images: Vec<crate::model::attachment::Attachment> = dir
            .map(|dir| {
                refs.iter()
                    .filter_map(|reference| crate::service::attachment::load(dir, reference).ok())
                    .collect()
            })
            .unwrap_or_default();
        self.turns.truncate(at);
        self.cli_chat = None;
        self.steps.clear();
        self.work = None;
        self.proposal = None;
        self.plan = None;
        self.review = None;
        self.notice = None;
        self.mode = mode;
        Some((text, images))
    }

    /// Starts asking `provider` for the models its key can use.
    pub fn begin_model_fetch(
        &mut self,
        kind: ProviderKind,
        provider: Box<dyn LlmProvider>,
        repaint: Option<&egui::Context>,
    ) {
        self.models.insert(kind, ModelList::Loading);
        self.models_rx = Some((kind, models::fetch(provider, repaint)));
    }

    /// Takes in a model list that has arrived.
    pub fn poll_models(&mut self) {
        let Some((kind, pending)) = &mut self.models_rx else {
            return;
        };
        let kind = *kind;
        let answer = pending.poll_or(|| {
            Err(ErrorReport::message(tr!(
                "The model list stopped unexpectedly."
            )))
        });
        let list = match answer {
            Some(Ok(ids)) => ModelList::Ready(models::usable_chat_models(kind, &ids)),
            Some(Err(report)) => ModelList::Failed(report),
            None => return,
        };
        self.models.insert(kind, list);
        self.models_rx = None;
    }

    /// Whether the last reply is a plan that the Implement button can carry out.
    pub fn can_implement(&self) -> bool {
        !self.is_busy()
            && matches!(
                self.turns.last(),
                Some(Turn::Assistant { text, mode: Mode::Ask }) if prompt::looks_like_plan(text)
            )
    }

    /// Keeps the app's MCP state the first time it is given; it is the same one for the app's life.
    pub fn set_server(&mut self, shared: &Arc<McpShared>) {
        if self.server.is_none() {
            self.server = Some(Arc::clone(shared));
        }
    }

    /// The app's MCP state, once the app has handed it over.
    pub fn server(&self) -> Option<&Arc<McpShared>> {
        self.server.as_ref()
    }

    /// Starts a request on its own thread. `wake` repaints the UI when text arrives.
    #[cfg(test)]
    pub fn start(
        &mut self,
        provider: Box<dyn LlmProvider>,
        request: ChatRequest,
        typed: String,
        base: String,
        mode: Mode,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) {
        self.start_agent(provider, request, None, typed, base, mode, wake);
    }

    /// Starts a request that may call tools (`setup`), or an ordinary one (`None`).
    #[allow(clippy::too_many_arguments)]
    pub fn start_agent(
        &mut self,
        provider: Box<dyn LlmProvider>,
        request: ChatRequest,
        setup: Option<AgentSetup>,
        typed: String,
        base: String,
        mode: Mode,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) {
        let draft = setup.as_ref().map(|setup| setup.tools.draft().clone());
        let model = request.model.clone();
        self.begin(draft, typed, base, mode, None, wake, move |cancel, emit| {
            agent::run(&*provider, request, setup.as_ref(), cancel, emit)
        });
        // The configured id as typed: the API path never learns a better name.
        if let Some(work) = self.work.as_mut() {
            work.model = Some(model);
        }
    }

    /// Starts a request that Claude Code answers (`exe` runs it), calling the tools of `job` over
    /// the app's MCP server.
    #[allow(clippy::too_many_arguments)]
    pub fn start_cli(
        &mut self,
        job: CliJob,
        exe: PathBuf,
        model: String,
        typed: String,
        base: String,
        mode: Mode,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) {
        let draft = Some(job.draft().clone());
        let waker = wake.clone();
        self.begin(
            draft,
            typed,
            base,
            mode,
            Some((model, exe)),
            wake,
            move |cancel, emit| cli::run_through_cli(job, cancel, &*waker, emit),
        );
    }

    /// Runs `work` on a thread of its own and makes it the request in flight. `wake` repaints the
    /// UI when something arrives.
    #[allow(clippy::too_many_arguments)]
    fn begin(
        &mut self,
        draft: Option<Draft>,
        typed: String,
        base: String,
        mode: Mode,
        cli: Option<(String, PathBuf)>,
        wake: Arc<dyn Fn() + Send + Sync>,
        work: impl FnOnce(&AtomicBool, &mut dyn FnMut(Progress)) -> Result<Ended, LlmError>
        + Send
        + 'static,
    ) {
        let images = std::mem::take(&mut self.outgoing);
        let (sender, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let spawned = std::thread::Builder::new()
            .name("ai-assistant".to_owned())
            .spawn(move || {
                let progress = sender.clone();
                let progress_wake = wake.clone();
                let result = work(&flag, &mut |piece| {
                    let _ = progress.send(Event::Progress(piece));
                    progress_wake();
                });
                let _ = sender.send(Event::Done(result));
                wake();
            });
        if spawned.is_err() {
            self.notice = Some(Notice::error(tr!("Could not start the request.")));
            return;
        }
        self.proposal = None;
        self.auto_requested = false;
        self.plan = None;
        self.review = None;
        self.notice = None;
        self.streaming.clear();
        self.steps.clear();
        self.work = Some(Work {
            started_ms: now_ms(),
            ended_ms: None,
            model: None,
            ok: true,
        });
        self.limit_seen = false;
        self.scroll_to_end = true;
        let (cli_model, cli_exe) = cli.unzip();
        self.run = Some(Run {
            rx,
            cancel,
            base,
            typed,
            images,
            mode,
            draft,
            auto: self.prefs.auto_apply,
            cli_model,
            cli_exe,
        });
    }

    /// Asks the request to stop. The panel shows it stopped at once; the thread follows when its
    /// connection next yields, and its late text goes nowhere. What the assistant had already
    /// changed in its draft is kept as a proposal, like any other, so stopping loses no work.
    pub fn stop(&mut self, compile: &dyn Fn(&str) -> Vec<Diagnostic>) {
        self.skip_open_questions();
        // Stopping a summary drops it; the message that waited for it stays, held, or it would
        // start the same summary again.
        if self.compaction.take().is_some() {
            self.queue_held = true;
        }
        if let Some(run) = self.run.take() {
            run.cancel.store(true, Ordering::Relaxed);
            self.cli_chat = None;
            self.put_back(run.typed.clone(), run.images.clone(), run.mode);
            self.streaming.clear();
            if let Some(work) = self.work.as_mut() {
                work.ended_ms = Some(now_ms());
                work.ok = false;
            }
            self.notice = Some(Notice::info(tr!("Stopped.")));
            if let Some(script) = changed_draft(run.draft.as_ref(), &run.base) {
                self.propose(
                    run.base.clone(),
                    script,
                    Some(tr!("Stopped before it finished.").to_owned()),
                    compile,
                );
            }
        }
    }

    /// Takes what has arrived. Returns the outcome when the request ended.
    pub fn poll(&mut self) -> Option<Finished> {
        let run = self.run.as_ref()?;
        loop {
            match run.rx.try_recv() {
                Ok(Event::Progress(progress)) => match progress {
                    Progress::Text(text) => self.streaming.push_str(&text),
                    Progress::Reasoning(text) => match self.steps.last_mut() {
                        Some(Entry::Reasoning(so_far)) => so_far.push_str(&text),
                        _ => self.steps.push(Entry::Reasoning(text)),
                    },
                    Progress::Ask {
                        request_id,
                        questions,
                    } => {
                        self.steps.push(Entry::Ask {
                            request_id,
                            questions,
                            reply: None,
                        });
                        // The run waits on it, so it must be in view.
                        self.scroll_to_end = true;
                    }
                    Progress::Model(id) => {
                        if let Some(work) = self.work.as_mut() {
                            work.model = Some(model_title(&id));
                        }
                    }
                    Progress::Limit(notice) => {
                        // Of two warnings in one run, the more severe stays.
                        let keep =
                            self.limit_seen && self.limit.is_some_and(|old| old.outranks(&notice));
                        if !keep {
                            self.limit = Some(notice);
                        }
                        self.limit_seen = true;
                    }
                    // What came before a tool call is part of the trail, not of the reply.
                    Progress::Said(text) => {
                        self.streaming.clear();
                        self.steps.push(Entry::Said(text));
                    }
                    Progress::ToolStarted { id, label, .. } => {
                        self.streaming.clear();
                        self.steps.push(Entry::Tool(ToolStep {
                            id,
                            label,
                            outcome: None,
                        }));
                    }
                    Progress::ToolDone {
                        id,
                        summary,
                        ok,
                        content,
                    } => {
                        let step = self.steps.iter_mut().rev().find_map(|entry| match entry {
                            Entry::Tool(step) if step.id == id => Some(step),
                            _ => None,
                        });
                        if let Some(step) = step {
                            step.outcome = Some(StepOutcome {
                                summary,
                                ok,
                                detail: content,
                            });
                        }
                    }
                },
                Ok(Event::Done(result)) => return Some(self.end(result)),
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => {
                    return Some(self.end(Err(LlmError::Protocol(
                        tr!("The assistant stopped unexpectedly.").to_owned(),
                    ))));
                }
            }
        }
    }

    /// The user's answer to the question `request_id`: the card turns into a record and the run,
    /// which waits for it, goes on.
    pub fn answer(&mut self, request_id: &str, reply: Reply) {
        for entry in &mut self.steps {
            if let Entry::Ask {
                request_id: id,
                reply: slot @ None,
                ..
            } = entry
                && id == request_id
            {
                *slot = Some(reply.clone());
            }
        }
        self.replies.give(request_id, reply);
    }

    /// Marks the questions nobody answered as skipped (the backend declines them itself when the
    /// run stops).
    fn skip_open_questions(&mut self) {
        for entry in &mut self.steps {
            if let Entry::Ask {
                reply: slot @ None, ..
            } = entry
            {
                *slot = Some(Reply::Skipped);
            }
        }
    }

    fn end(&mut self, result: Result<Ended, LlmError>) -> Finished {
        self.skip_open_questions();
        let run = self.run.take().expect("a request was running");
        self.streaming.clear();
        if let Some(work) = self.work.as_mut() {
            work.ended_ms = Some(now_ms());
        }
        Finished {
            result,
            base: run.base.clone(),
            typed: run.typed.clone(),
            images: run.images.clone(),
            mode: run.mode,
            draft: run.draft.clone(),
            auto: run.auto,
            cli_model: run.cli_model.clone(),
            cli_exe: run.cli_exe.clone(),
        }
    }

    /// Records how a request ended. `compile` reports the diagnostics a script would have, so a
    /// proposal can say whether it compiles before the user accepts it.
    pub fn finish(&mut self, finished: Finished, compile: &dyn Fn(&str) -> Vec<Diagnostic>) {
        let Finished {
            result,
            base,
            typed,
            images,
            mode,
            draft,
            auto,
            cli_model,
            cli_exe: _,
        } = finished;
        self.scroll_to_end = true;
        if result.is_err()
            && let Some(work) = self.work.as_mut()
        {
            work.ok = false;
        }
        self.auto_requested = auto && mode == Mode::Edit;
        // What the assistant changed in its draft, if anything. Only Edit has tools that write.
        let drafted = changed_draft(draft.as_ref(), &base);
        // Only a request that ended well leaves a conversation to continue.
        self.cli_chat = None;
        match result {
            Err(LlmError::Cancelled) => {
                self.put_back(typed, images, mode);
                self.notice = Some(Notice::info(tr!("Stopped.")));
                if let Some(script) = drafted {
                    let note = tr!("Stopped before it finished.").to_owned();
                    self.propose(base, script, Some(note), compile);
                }
            }
            Err(error) => {
                // The message goes back so the user can send it again.
                self.put_back(typed, images, mode);
                self.notice = Some(Notice::from_error(&error));
                if let Some(script) = drafted {
                    let note = tr!("Incomplete: the request failed before it finished.").to_owned();
                    self.propose(base, script, Some(note), compile);
                }
            }
            Ok(ended) => {
                let mut text = ended.text.clone();
                if text.trim().is_empty() {
                    text = match &ended.limit {
                        Some(limit) => limit.message(),
                        None => tr!("(No reply.)").to_owned(),
                    };
                }
                self.turns.push(if images.is_empty() {
                    Turn::User(typed)
                } else {
                    Turn::UserWith {
                        text: typed,
                        images: images.iter().map(|image| image.meta.clone()).collect(),
                    }
                });
                self.turns.push(Turn::Assistant {
                    text: text.clone(),
                    mode,
                });
                if let (Some(id), Some(model)) = (ended.cli_session.clone(), cli_model) {
                    self.cli_chat = Some(resume::remember(
                        id,
                        &model,
                        self.script_id.as_ref(),
                        self.turns.len(),
                        &base,
                        drafted.is_none(),
                    ));
                }
                if let Some(usage) = ended.usage.clone() {
                    self.usage.add(&usage);
                }
                // A warning lasts until a request ends without one.
                if !self.limit_seen {
                    self.limit = None;
                }
                if ended.tools_refused {
                    self.notice = Some(Notice::info(tr!(
                        "This server does not accept tools, so the assistant answered without them."
                    )));
                }
                if mode == Mode::Plan {
                    self.plan = ended.plan.clone();
                }
                // Ask and Plan only talk. Whatever the model wrote, no proposal comes of it.
                if mode != Mode::Edit {
                    return;
                }
                if let Some(script) = drafted {
                    let note = ended
                        .limit
                        .as_ref()
                        .map(|limit| tr!("Incomplete. {reason}", reason = limit.message()));
                    self.propose(base, script, note, compile);
                    return;
                }
                if let Some(limit) = &ended.limit {
                    self.notice = Some(Notice::error(limit.message()));
                    return;
                }
                let reply = prompt::split_reply(&text);
                let Some(script) = reply.script else {
                    return;
                };
                if ended.truncated || !reply.complete {
                    self.notice = Some(Notice::error(tr!(
                        "The reply hit the model's length limit, so the script is cut off. Ask for a smaller change."
                    )));
                    return;
                }
                let script = match_line_endings(&script, &base);
                if same_text(&script, &base) {
                    self.notice = Some(Notice::info(tr!(
                        "The script already does this. Nothing to change."
                    )));
                    return;
                }
                self.propose(base, script, None, compile);
            }
        }
    }

    /// Makes `script` the change waiting for the user.
    fn propose(
        &mut self,
        base: String,
        script: String,
        note: Option<String>,
        compile: &dyn Fn(&str) -> Vec<Diagnostic>,
    ) {
        let diagnostics = compile(&script);
        let errors = diagnostics
            .iter()
            .filter(|d| d.severity == DiagnosticSeverity::Error)
            .count();
        self.proposal = Some(Proposal {
            changes: DiffSnapshot::compute(&base, &script),
            base,
            script,
            errors,
            warnings: diagnostics.len() - errors,
            note,
        });
    }
}

/// Whether Auto may apply `proposal` to an editor holding `editor_source`, or why it must wait for
/// the user. Auto applies only what is clean: the request finished normally, the result has no
/// compile errors (warnings are fine), and the editor still holds the text it was made from (a
/// manual Apply would be refused otherwise, so there is nothing to apply). The reason finishes the
/// sentence "Not applied automatically: …".
pub fn auto_apply_check(proposal: &Proposal, editor_source: &str) -> Result<(), String> {
    if proposal.note.is_some() {
        return Err(tr!("it did not finish.").to_owned());
    }
    if proposal.errors > 0 {
        return Err(tr_n!(
            proposal.errors,
            "it has {count} compile error.",
            "it has {count} compile errors."
        ));
    }
    if editor_source != proposal.base {
        return Err(tr!("the script changed while the assistant worked.").to_owned());
    }
    Ok(())
}

/// The draft as a script in the file's own line endings, if it differs from the script the request
/// started from.
fn changed_draft(draft: Option<&Draft>, base: &str) -> Option<String> {
    let script = match_line_endings(&draft?.text(), base);
    (!same_text(&script, base)).then_some(script)
}

/// Equal apart from line endings and trailing blank space, which a model does not reproduce.
fn same_text(a: &str, b: &str) -> bool {
    a.replace("\r\n", "\n").trim_end() == b.replace("\r\n", "\n").trim_end()
}

/// The model writes `\n` and ends the script with or without a newline; the user's file may do
/// otherwise, and a change should not rewrite every line ending.
fn match_line_endings(script: &str, base: &str) -> String {
    let mut text = script.replace("\r\n", "\n");
    if base.ends_with('\n') && !text.ends_with('\n') {
        text.push('\n');
    } else if !base.ends_with('\n') {
        text.truncate(text.trim_end_matches('\n').len());
    }
    if base.contains("\r\n") {
        text = text.replace('\n', "\r\n");
    }
    text
}

#[cfg(test)]
mod tests;
