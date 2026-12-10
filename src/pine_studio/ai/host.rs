//! Connects the assistant to the Pine Studio: builds a request from the open script, applies an
//! accepted proposal to the editor, and follows the open script around. The state and the rules
//! about replies live in `ai`; the words sent to the model in `ai::prompt`.

use super::agent::AgentSetup;
use super::cli::{self, CliJob};
use super::compaction;
use super::history::{self, Pending, store};
use super::models::ModelList;
use super::panel::{self, PanelAction, Setup};
use super::prompt::{self, IMPLEMENT_MESSAGE, MAX_SOURCE_CHARS, Mode, Turn};
use super::resume;
use super::review::Review;
use super::review_view::{self, ReviewAction};
use super::tools::{SavedScript, ToolBox};
use super::{Notice, Queued, auto_apply_check};
use crate::clock::now_ms;
use crate::host::copilot::compact::Compaction;
use crate::i18n::{tr, tr_n};
use crate::model::copilot::{
    AUTO_COMPACT_TOKENS, Command, Effort, ModelOption, main_models, model_label, parse_command,
};
use crate::pine::compiler;
use crate::pine::syntax::token::{Diagnostic, Limits};
use crate::pine_studio::drawer;
use crate::pine_studio::{PineStudio, PineStudioAction, editor};
use crate::service::keychain::ai_keys::{self, AiKeyStore};
use crate::service::llm::backend::{AgentBackend, AgentTurn};
use crate::service::llm::claude_code::{
    ClaudeCodeBackend, locate, models as claude_models, runlog,
};
use crate::service::llm::prefs::{AiPrefs, PINE_AUTO_MODEL, PineBackend};
use crate::service::llm::{
    ChatMessage, ChatRequest, HttpProvider, LlmError, LlmProvider, ProviderKind,
};
use crate::store::scripts::registry::LibraryRegistry;
use crate::ui::theme;
use eframe::egui;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Room for a whole script and for a reasoning model's thinking, which counts against the limit.
const MAX_REPLY_TOKENS: u32 = 16_000;
/// How often the saved provider and model are read again while the panel is open, so a change
/// made in Settings shows without reopening it.
const PREFS_REFRESH: Duration = Duration::from_millis(1500);

pub(in crate::pine_studio) fn diagnostics_of(script: &str) -> Vec<Diagnostic> {
    compiler::compile(script, Limits::default(), &LibraryRegistry).diagnostics
}

/// Where the next Claude Code run of chat `chat_id` is logged, under `root`.
pub(in crate::pine_studio) fn run_log_path(
    root: &std::path::Path,
    chat_id: &str,
    now_ms: i64,
) -> PathBuf {
    runlog::next_path(root, chat_id, now_ms)
}

/// The models the menu offers for Claude Code: Opus, Sonnet and Haiku, named as the CLI names them
/// once a check has listed them, then the other models of that list, as in the co-pilot's composer.
fn claude_options() -> Vec<ModelOption> {
    let known: Vec<ModelOption> = claude_models::loaded()
        .into_iter()
        .map(|choice| ModelOption::new(&choice.value, &choice.name))
        .collect();
    let main = main_models();
    let mut options: Vec<ModelOption> = main
        .iter()
        .map(|model| ModelOption::new(&model.value, &model_label(&model.value, &known)))
        .collect();
    options.extend(
        known
            .into_iter()
            .filter(|model| !main.iter().any(|main| main.value == model.value)),
    );
    options
}

fn key_available(kind: ProviderKind) -> bool {
    AiKeyStore::shared().is_configured(kind) || kind.env_key_present()
}

impl PineStudio {
    /// Once a frame: a different open script starts a new conversation, and whatever the model has
    /// written since the last frame is taken in.
    pub(in crate::pine_studio) fn ai_begin_frame(&mut self, ctx: &egui::Context) {
        let open_id = self.open.as_ref().map(|open| open.id.clone());
        if self.ai.script_id != open_id {
            // A request that is dropped with the old script must not leave its message pending.
            if self.ai.is_running() {
                self.ai_save_chat();
            }
            self.ai.reset(open_id);
            self.ai_open_latest();
        }
        if store::epoch() != self.ai.chats_epoch {
            self.ai_refresh_chats();
        }
        self.ai.poll_models();
        if self.ai.is_running() {
            // The seconds in the working header count.
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        if let Some(finished) = self.ai.poll() {
            let exe = finished.cli_exe.clone();
            self.ai.finish(finished, &diagnostics_of);
            self.ai_save_chat();
            self.ai_name_chat(ctx, exe);
            if self.ai.auto_requested && self.ai.proposal.is_some() {
                self.ai_auto_apply(ctx);
            }
        }
        self.ai_poll_compaction(ctx);
        // The queue goes on once nothing runs and no change or plan waits.
        self.ai_pump(ctx);
        let stale = self
            .ai
            .prefs_loaded_at
            .is_none_or(|at| at.elapsed() > PREFS_REFRESH);
        if self.prefs.ai_open && stale {
            self.ai_reload_prefs();
        }
    }

    fn ai_reload_prefs(&mut self) {
        if let Ok(store) = self.shared.lock() {
            self.ai.prefs = AiPrefs::load(&store);
        }
        self.ai.prefs_loaded_at = Some(Instant::now());
    }

    /// What the panel shows about the provider, and why a request cannot be made yet.
    pub(in crate::pine_studio) fn ai_setup(&self) -> Setup {
        let prefs = &self.ai.prefs;
        let kind = prefs.provider;
        let using_claude = prefs.pine_backend == PineBackend::ClaudeCode;
        let claude_options = claude_options();
        // The chat's own model when it has one, else the one the menu last chose.
        let claude_model = self.ai.effective_model();
        // Claude Code needs no key, and the CLI's own absence is reported when a request is sent.
        let model = if using_claude {
            if claude_model == PINE_AUTO_MODEL {
                "Auto".to_owned()
            } else {
                model_label(&claude_model, &claude_options)
            }
        } else {
            prefs.model(kind)
        };
        let problem = if using_claude {
            None
        } else if kind.needs_key() && !key_available(kind) {
            Some(tr!(
                "Add your {provider} API key to start",
                provider = kind.title()
            ))
        } else if kind == ProviderKind::Compatible && prefs.base_url(kind).is_empty() {
            Some(tr!("Enter your server's address to start").to_owned())
        } else if model.is_empty() {
            Some(tr!("Choose a model to start").to_owned())
        } else {
            None
        };
        // What a request would send, so it is never a surprise.
        let context = self
            .open
            .as_ref()
            .map(|open| {
                let lines = open.editor.source.lines().count();
                format!(
                    "{} · {} · {}",
                    open.name,
                    tr_n!(lines, "{count} line", "{count} lines"),
                    drawer::problems_summary(&open.editor.diagnostics)
                )
            })
            .unwrap_or_default();
        Setup {
            provider: if using_claude {
                "Claude Code".to_owned()
            } else {
                kind.title().to_owned()
            },
            model,
            backend: prefs.pine_backend,
            claude_models: claude_options,
            effort_applies: using_claude
                && cli::effort_applies(&claude_model, self.ai_supports_effort(&claude_model)),
            effort: self.ai.pick.effort,
            claude_model,
            problem,
            context,
            providers: ProviderKind::ALL
                .into_iter()
                .map(|kind| (kind, !kind.needs_key() || key_available(kind)))
                .collect(),
            current: kind,
        }
    }

    pub(in crate::pine_studio) fn ai_toggle_panel(&mut self) {
        self.prefs.ai_open = !self.prefs.ai_open;
        if self.prefs.ai_open {
            self.ai_reload_prefs();
            self.ai.focus_input = true;
        }
    }

    pub(in crate::pine_studio) fn ai_action(&mut self, action: PanelAction, ctx: &egui::Context) {
        match action {
            PanelAction::Send => self.ai_submit(ctx),
            PanelAction::Unqueue(index) => {
                if index < self.ai.queue.len() {
                    self.ai.queue.remove(index);
                }
            }
            PanelAction::Stop => {
                self.ai.stop(&diagnostics_of);
                self.ai_save_chat();
            }
            PanelAction::Accept => self.ai_accept(ctx),
            PanelAction::Discard => {
                self.ai.proposal = None;
                self.ai.review = None;
            }
            PanelAction::Review => self.ai_open_review(ctx),
            PanelAction::NewChat => self.ai_new_chat(),
            PanelAction::OpenChat(id) => self.ai_open_chat(&id),
            PanelAction::RenameChat(title) => {
                if let Some(id) = self.ai.chat_id.clone() {
                    store::rename(&self.shared, &id, &title);
                }
            }
            PanelAction::DeleteChat => {
                if !self.ai.is_busy()
                    && let Some(id) = self.ai.chat_id.clone()
                {
                    store::delete(&self.shared, &id);
                    self.ai.clear();
                    self.ai_refresh_chats();
                }
            }
            // The menu offers it once a request keeps a run log.
            PanelAction::CopyRunLogPath => {
                // The file is looked for now, once, and not every frame the menu is drawn.
                let path = self
                    .ai
                    .run_log
                    .as_ref()
                    .filter(|(chat, _)| self.ai.chat_id.as_ref() == Some(chat))
                    .map(|(_, path)| path.clone())
                    .filter(|path| path.exists());
                self.ai.notice = Some(Notice::info(match path {
                    Some(path) => {
                        ctx.copy_text(path.display().to_string());
                        "Run log path copied."
                    }
                    None => "This run kept no log.",
                }));
            }
            PanelAction::AnswerAsk(request_id, reply) => self.ai.answer(&request_id, reply),
            PanelAction::DismissNotice => self.ai.notice = None,
            PanelAction::Retry => {
                let dir = crate::service::attachment::dir();
                if let Some((text, images)) = self.ai.rewind_with_images(dir.as_deref()) {
                    self.ai_save_chat();
                    self.ai_send_or_keep(ctx, text, images);
                }
            }
            PanelAction::EditLast => {
                if let Some(text) = self.ai.rewind_last() {
                    self.ai.input = text;
                    self.ai.focus_input = true;
                    self.ai_save_chat();
                }
            }
            PanelAction::LoadModels => self.ai_load_models(ctx),
            PanelAction::SetModel(model) => {
                let kind = self.ai.prefs.provider;
                self.ai.prefs.set_model(kind, &model);
                self.ai_save_prefs();
            }
            PanelAction::SetClaudeModel(model) => {
                self.ai.prefs.pine_backend = PineBackend::ClaudeCode;
                // The chat is asked with it from now on, and so are the chats that follow.
                self.ai.pick.model = Some(model.clone());
                self.ai.prefs.pine_claude_code_model = model;
                self.ai.model_filter.clear();
                self.ai_save_prefs();
                self.ai_save_pick();
            }
            PanelAction::SetEffort(effort) => {
                // The request in flight was sent with the old one.
                if !self.ai.is_busy() {
                    self.ai.pick.effort = effort;
                    self.ai_save_pick();
                }
            }
            PanelAction::SetProvider(kind) => {
                self.ai.prefs.pine_backend = PineBackend::Api;
                self.ai.cli_chat = None;
                self.ai.prefs.provider = kind;
                self.ai.model_filter.clear();
                self.ai_save_prefs();
                self.ai_load_models(ctx);
            }
            PanelAction::SetAuto(on) => {
                // The request in flight was sent under the old setting and keeps it.
                if !self.ai.is_busy() {
                    self.ai.prefs.auto_apply = on;
                    self.ai_save_prefs();
                }
            }
            PanelAction::SetMode(mode) => {
                self.ai.set_mode(mode);
            }
            PanelAction::ApprovePlan => {
                // The plan is in the conversation, so the next request carries it.
                if self.ai.plan.take().is_some() && self.ai.set_mode(Mode::Edit) {
                    self.ai_send_or_keep(ctx, IMPLEMENT_MESSAGE.to_owned(), Vec::new());
                }
            }
            PanelAction::RevisePlan => {
                if self.ai.plan.take().is_some() {
                    "Revise the plan: ".clone_into(&mut self.ai.input);
                    self.ai.focus_input = true;
                }
            }
            PanelAction::DiscardPlan => self.ai.plan = None,
            PanelAction::Implement => {
                if self.ai.can_implement() && self.ai.set_mode(Mode::Edit) {
                    self.ai_send_or_keep(ctx, IMPLEMENT_MESSAGE.to_owned(), Vec::new());
                }
            }
            PanelAction::OpenSettings => self.actions.push(PineStudioAction::OpenAiSettings),
            PanelAction::Close => self.prefs.ai_open = false,
        }
    }

    /// Saves the model and effort of the open chat. A draft has none saved: its pick goes with its
    /// first message.
    fn ai_save_pick(&mut self) {
        if let Some(id) = self.ai.chat_id.clone() {
            store::set_pick(&self.shared, &id, &self.ai.pick);
        }
    }

    /// Saves the provider and model the panel just chose, where Settings reads them too.
    fn ai_save_prefs(&mut self) {
        if let Ok(store) = self.shared.lock() {
            let _ = self.ai.prefs.save(&store);
        }
        self.ai.prefs_loaded_at = Some(Instant::now());
    }

    /// Asks the current provider which models its key can use. Reading the key is where the
    /// Keychain may ask; the user just opened the menu.
    fn ai_load_models(&mut self, ctx: &egui::Context) {
        if self.ai.prefs.pine_backend == PineBackend::ClaudeCode {
            return;
        }
        let kind = self.ai.prefs.provider;
        if matches!(
            self.ai.models.get(&kind),
            Some(ModelList::Loading | ModelList::Ready(_))
        ) {
            return;
        }
        let provider = HttpProvider::new(kind, self.ai.prefs.base_url(kind), ai_keys::key(kind));
        match provider {
            Ok(provider) => self
                .ai
                .begin_model_fetch(kind, Box::new(provider), Some(ctx)),
            Err(error) => {
                self.ai
                    .models
                    .insert(kind, ModelList::Failed(error.report()));
            }
        }
    }

    /// Opens the chat of the open script that was opened last, if it has one. Read from the store
    /// each time, so chats cleared in Settings stay cleared.
    fn ai_open_latest(&mut self) {
        if let Some(script) = self.ai.script_id.clone()
            && let Some(chat) = store::latest(&self.shared, &script)
        {
            store::opened(&self.shared, &chat.id, now_ms());
            self.ai.turns = chat.turns();
            self.ai.usage = chat.usage.clone();
            self.ai.pick = chat.pick();
            self.ai.chat_id = Some(chat.id);
        }
        self.ai_refresh_chats();
    }

    /// Opens a saved chat of the open script, in Ask mode. Not while a request runs.
    fn ai_open_chat(&mut self, id: &str) {
        if self.ai.is_busy() || self.ai.chat_id.as_deref() == Some(id) {
            return;
        }
        let Some(chat) = store::load(&self.shared, id) else {
            return;
        };
        self.ai.clear();
        self.ai.mode = Mode::Ask;
        self.ai.turns = chat.turns();
        self.ai.usage = chat.usage.clone();
        self.ai.pick = chat.pick();
        self.ai.chat_id = Some(chat.id.clone());
        self.ai.scroll_to_end = true;
        store::opened(&self.shared, &chat.id, now_ms());
        self.ai_refresh_chats();
    }

    /// Reads the menu's chats again. A chat that is open but no longer saved (deleted, or cleared
    /// in Settings) leaves a draft.
    fn ai_refresh_chats(&mut self) {
        let epoch = store::epoch();
        let Some(script) = self.ai.script_id.clone() else {
            self.ai.chats = store::Listing::default();
            self.ai.chats_epoch = epoch;
            return;
        };
        let mut listing = store::listing(&self.shared, &script, self.ai.chat_id.as_deref());
        if self.ai.chat_id.is_some() && listing.current.is_none() {
            self.ai.clear();
            listing = store::listing(&self.shared, &script, None);
        }
        self.ai.chats = listing;
        self.ai.chats_epoch = epoch;
    }

    /// Saves the open chat after a request ended or was stopped, and forgets the chats of scripts
    /// that are gone. A first request that came to nothing leaves no chat: the panel is a draft.
    pub(in crate::pine_studio) fn ai_save_chat(&mut self) {
        let Some(id) = self.ai.chat_id.clone() else {
            return;
        };
        let now = now_ms();
        if self.ai.turns.is_empty() {
            // A chat rewound to ask again keeps its id, title and pick: it is only dropped when it
            // never had an exchange.
            let never_answered =
                store::load(&self.shared, &id).is_none_or(|chat| chat.turns.is_empty());
            if never_answered {
                store::delete(&self.shared, &id);
                self.ai.chat_id = None;
                self.ai_refresh_chats();
            }
            return;
        }
        store::save(&self.shared, &id, &self.ai.turns, &self.ai.usage, now);
        let known: Vec<String> = self
            .scripts
            .iter()
            .map(|script| script.id.clone())
            .collect();
        if !known.is_empty() {
            store::retain_scripts(&self.shared, &known);
        }
        self.ai_refresh_chats();
    }

    /// A deleted script's chats go with it.
    pub(in crate::pine_studio) fn ai_delete_script_chats(&mut self, script_id: &str) {
        store::delete_script(&self.shared, script_id);
    }

    /// Names the open chat after its first exchange: Claude Code writes a title (the first question
    /// cleaned up when it cannot), an API chat takes the cleaned first question at once. Only a
    /// chat that still has the default title is named, and a name the person chose always wins.
    fn ai_name_chat(&mut self, ctx: &egui::Context, exe: Option<PathBuf>) {
        let (Some(id), [first, Turn::Assistant { text: reply, .. }]) =
            (self.ai.chat_id.clone(), self.ai.turns.as_slice())
        else {
            return;
        };
        let (Turn::User(user) | Turn::UserWith { text: user, .. }) = first else {
            return;
        };
        let unnamed = store::load(&self.shared, &id)
            .is_some_and(|chat| chat.title == crate::model::copilot::DEFAULT_TITLE);
        if !unnamed {
            return;
        }
        let local = history::local_title(user);
        match exe {
            Some(exe) => {
                let shared = self.shared.clone();
                crate::host::copilot::title::spawn(
                    ctx,
                    Box::new(ClaudeCodeBackend::new(exe)),
                    user.clone(),
                    reply.clone(),
                    local,
                    move |title| store::set_generated_title(&shared, &id, title),
                );
            }
            None => {
                if let Some(title) = local {
                    store::set_generated_title(&self.shared, &id, &title);
                }
            }
        }
    }

    /// Notes in the store that the request just started is waiting for its answer, and creates the
    /// chat when it is a draft's first.
    pub(in crate::pine_studio) fn ai_note_request(
        &mut self,
        chat_id: String,
        typed: &str,
        mode: Mode,
    ) {
        if !self.ai.is_running() {
            return;
        }
        let now = now_ms();
        let pending = Pending {
            text: typed.to_owned(),
            mode,
            started_ms: now,
        };
        if self.ai.chat_id.is_some() {
            store::begin(&self.shared, &chat_id, pending, now);
        } else if let Some(script) = self.ai.script_id.clone() {
            store::create(&self.shared, &chat_id, &script, pending, now, &self.ai.pick);
            self.ai.chat_id = Some(chat_id);
        }
    }

    /// Starts a new chat, as a draft. Not while a request runs.
    fn ai_new_chat(&mut self) {
        if !self.ai.is_busy() {
            self.ai.clear();
            self.ai.focus_input = true;
            self.ai_refresh_chats();
        }
    }

    /// What Send does with the box: a slash command runs, a message joins the queue (and goes at
    /// once when nothing runs), and an empty box goes on with a queue that Stop or an error held.
    fn ai_submit(&mut self, ctx: &egui::Context) {
        let text = self.ai.input.trim().to_owned();
        if text.is_empty() && self.ai.tray.is_empty() {
            if self.ai.queue_held && !self.ai.queue.is_empty() {
                self.ai.queue_held = false;
                self.ai_pump(ctx);
            }
            return;
        }
        let backend = self.ai.prefs.pine_backend;
        match parse_command(&text) {
            Some(Command::New) => {
                if self.ai.is_busy() {
                    self.ai.notice =
                        Some(Notice::info("Stop the reply before starting a new chat."));
                } else {
                    self.ai.input.clear();
                    self.ai_new_chat();
                }
                return;
            }
            // Through the API only the last six exchanges are sent, so a long chat stays small.
            Some(Command::Compact) if backend == PineBackend::Api => {
                self.ai.input.clear();
                self.ai.notice = Some(Notice::info(
                    "/compact needs Claude Code. With an API key only the last six exchanges are sent, so a long chat stays small.",
                ));
                return;
            }
            // Queued like a message: it runs once what runs now has ended.
            Some(Command::Compact) => {}
            Some(Command::Unknown(_)) => {
                let names: Vec<&str> = panel::commands(backend)
                    .iter()
                    .map(|command| command.name)
                    .collect();
                self.ai.notice = Some(Notice::info(format!(
                    "Unknown command. Available: {}",
                    names.join(", ")
                )));
                return;
            }
            None => {}
        }
        // Pictures go to disk first: the chat keeps them as files, and a failure sends nothing.
        if !self.ai.tray.is_empty() {
            let stored = crate::service::attachment::dir().is_some_and(|dir| {
                self.ai
                    .tray
                    .items
                    .iter()
                    .all(|image| crate::service::attachment::store(&dir, image).is_ok())
            });
            if !stored {
                self.ai.notice = Some(Notice::error(tr!(
                    "The picture could not be saved, so the message was not sent."
                )));
                return;
            }
        }
        let images = self.ai.tray.take();
        self.ai.input.clear();
        let mode = self.ai.mode;
        self.ai.queue.push(Queued { text, images, mode });
        self.ai.queue_held = false;
        self.ai_pump(ctx);
    }

    /// Sends the front of the queue when it may go. A message that could not start (a notice says
    /// why) goes back to the front and the queue waits for Send, so the same refusal is not met
    /// again every frame.
    fn ai_pump(&mut self, ctx: &egui::Context) {
        if !self.ai.queue_ready() {
            return;
        }
        if self.ai.prefs.pine_backend == PineBackend::ClaudeCode {
            let front_is_compact = parse_command(&self.ai.queue[0].text) == Some(Command::Compact);
            if front_is_compact {
                self.ai.queue.remove(0);
                // "Nothing to compact yet" and a CLI that cannot be found are told in a notice.
                self.ai_compact(ctx);
                return;
            }
            // A long conversation is summarised before the next message goes, which stays queued.
            if self.ai.usage.context() > AUTO_COMPACT_TOKENS
                && compaction::point(&self.ai.turns).is_some()
            {
                if !self.ai_compact(ctx) {
                    self.ai.queue_held = true;
                }
                return;
            }
        }
        let front = self.ai.queue.remove(0);
        self.ai.set_mode(front.mode);
        if !self.ai_send_text(ctx, front.text.clone(), &front.images) {
            self.ai.queue.insert(0, front);
            self.ai.queue_held = true;
        }
    }

    /// Starts summarising the earlier turns of the open chat. False, with a notice, when it
    /// cannot: nothing to summarise yet, or Claude Code is not there to do it.
    fn ai_compact(&mut self, ctx: &egui::Context) -> bool {
        let Some(point) = compaction::point(&self.ai.turns) else {
            self.ai.notice = Some(Notice::info("Nothing to compact yet."));
            return false;
        };
        let backend = match self.ai_compact_backend() {
            Ok(backend) => backend,
            Err(error) => {
                self.ai.notice = Some(Notice::from_error(&error));
                return false;
            }
        };
        // The chat's own model; its effort is for requests, not for a summary.
        let picked = self.ai.effective_model();
        let supports = self.ai_supports_effort(&picked);
        let (model, _) = cli::cli_model(&picked, Mode::Ask, supports, None);
        let earlier = prompt::summary_source(&self.ai.turns[..point]);
        match Compaction::start(
            ctx,
            backend,
            &model,
            prompt::PINE_COMPACT_SYSTEM,
            earlier,
            point,
        ) {
            Ok(compaction) => {
                self.ai.begin_compaction(compaction);
                true
            }
            Err(report) => {
                self.ai.notice = Some(Notice::failure(report));
                false
            }
        }
    }

    /// Claude Code, as the summary job runs it. Looking for the CLI is where the disk is searched;
    /// the user just pressed Send.
    fn ai_compact_backend(&self) -> Result<Box<dyn AgentBackend>, LlmError> {
        #[cfg(test)]
        if let Some(make) = &self.ai.compact_backend {
            return Ok(make());
        }
        let exe = locate::locate(self.ai.prefs.claude_code_path.as_deref())?;
        Ok(Box::new(ClaudeCodeBackend::new(exe)))
    }

    /// Whether the CLI's own list says model `picked` can think at an effort level.
    fn ai_supports_effort(&self, picked: &str) -> Option<bool> {
        claude_models::loaded()
            .into_iter()
            .find(|choice| choice.value == picked)
            .map(|choice| choice.supports_effort)
    }

    /// Takes in the summary that arrived: the marker goes in unless the chat changed meanwhile.
    fn ai_poll_compaction(&mut self, ctx: &egui::Context) {
        let Some(compaction) = self.ai.compaction.as_mut() else {
            return;
        };
        let point = compaction.point;
        let Some(result) = compaction.poll() else {
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        };
        self.ai.compaction = None;
        match result {
            Ok(summary) => {
                if self.ai.compaction_current()
                    && compaction::insert(&mut self.ai.turns, point, &summary)
                {
                    // The next request starts a fresh CLI conversation from the summary.
                    self.ai.usage.reset_context();
                    self.ai.cli_chat = None;
                    self.ai_save_chat();
                }
            }
            Err(LlmError::Cancelled) => {}
            Err(error) => {
                self.ai.notice = Some(Notice::from_error(&error));
                self.ai.queue_held = true;
            }
        }
    }

    /// Sends `text` at once (Ask again, Implement, an approved plan); when it cannot start, it goes
    /// back in the box.
    fn ai_send_or_keep(
        &mut self,
        ctx: &egui::Context,
        text: String,
        images: Vec<crate::model::attachment::Attachment>,
    ) {
        if !self.ai_send_text(ctx, text.clone(), &images) && self.ai.input.trim().is_empty() {
            self.ai.input = text;
            if self.ai.tray.is_empty() {
                self.ai.tray.restore(images);
            }
        }
    }

    /// The saved scripts the assistant may read, as saved. A script over 200 KB is left out.
    fn saved_scripts_for_tools(&mut self, open_id: &str) -> Vec<SavedScript> {
        const MAX_SAVED_BYTES: usize = 200 * 1024;
        let Some(store) = self.script_store.as_mut() else {
            return Vec::new();
        };
        let Ok(scripts) = store.all_scripts() else {
            return Vec::new();
        };
        scripts
            .into_iter()
            .filter(|script| script.source.len() <= MAX_SAVED_BYTES)
            .map(|script| SavedScript {
                open: script.id == open_id,
                kind: script.script_type.display_name().to_owned(),
                id: script.id,
                name: script.name,
                source: script.source,
            })
            .collect()
    }

    /// Sends `typed` with the open script and says whether a request started. Nothing in the
    /// editor changes. Where the text goes when it did not start is the caller's to decide.
    fn ai_send_text(
        &mut self,
        ctx: &egui::Context,
        typed: String,
        images: &[crate::model::attachment::Attachment],
    ) -> bool {
        let Some(open) = self.open.as_ref() else {
            return false;
        };
        let typed = typed.trim().to_owned();
        if (typed.is_empty() && images.is_empty()) || self.ai.is_busy() {
            return false;
        }
        let source = open.editor.source.clone();
        let open_id = open.id.clone();
        if source.chars().count() > MAX_SOURCE_CHARS {
            self.ai.notice = Some(Notice::error(tr!(
                "This script is too long to send to the assistant."
            )));
            return false;
        }
        self.ai_reload_prefs();
        // Compiled now, not read from the editor, which may still be waiting out its typing pause.
        let diagnostics = diagnostics_of(&source);
        let mode = self.ai.mode;
        // A draft gets its id now; it is saved once the request has started.
        let chat_id = self
            .ai
            .chat_id
            .clone()
            .unwrap_or_else(crate::host::copilot::history::new_id);
        let sent = typed.clone();
        // The assistant works on a copy of what is in the editor now; the editor itself is not
        // touched until the user applies a proposal.
        let feed = self
            .preview
            .debug_feed(crate::clock::now_ms(), theme::is_light());
        // Taken here, on the UI thread: the worker never touches the store.
        let library = self.saved_scripts_for_tools(&open_id);
        let tools = ToolBox::new(mode, &source, diagnostics_of)
            .with_library(library)
            .with_bars(feed)
            .with_properties(self.preview.strategy_properties())
            .with_history(self.preview.history_link());
        let dir = crate::service::attachment::dir();
        let load = |reference: &crate::model::attachment::AttachmentRef| {
            dir.as_deref()
                .and_then(|dir| crate::service::attachment::load(dir, reference).ok())
        };
        let mut messages = prompt::build_messages_with(
            &self.ai.turns,
            &source,
            &typed,
            &diagnostics,
            images,
            &load,
        );
        let repaint = ctx.clone();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || repaint.request_repaint());
        match self.ai.prefs.pine_backend {
            PineBackend::Api => {
                let kind = self.ai.prefs.provider;
                // Reading the key is where the Keychain may ask; the user just pressed Send.
                let provider = match self.ai_provider(kind) {
                    Ok(provider) => provider,
                    Err(error) => {
                        self.ai.notice = Some(Notice::failure(error.report()));
                        return false;
                    }
                };
                let request = ChatRequest {
                    model: self.ai.prefs.model(kind),
                    system: prompt::agent_system_prompt(mode),
                    messages,
                    max_tokens: MAX_REPLY_TOKENS,
                    tools: tools.specs(),
                };
                let setup = AgentSetup {
                    tools,
                    // A server that refuses tools is asked again with the whole-script prompt, which a
                    // long script cannot have.
                    fallback_system: (!prompt::is_long(&source))
                        .then(|| prompt::system_prompt(mode)),
                };
                self.ai.outgoing = images.to_vec();
                self.ai
                    .start_agent(provider, request, Some(setup), typed, source, mode, wake);
                self.ai_note_request(chat_id, &sent, mode);
                self.ai.is_running()
            }
            PineBackend::ClaudeCode => {
                let (model, effort) = self.ai_cli_model(mode);
                // Continue the CLI's conversation when it holds exactly this chat: it then needs only
                // the new message, and not the script again if the script is the one it last saw.
                let resumed = resume::plan(
                    self.ai.cli_chat.as_ref(),
                    self.ai.script_id.as_ref(),
                    &model,
                    self.ai.turns.len(),
                    &source,
                );
                if resumed.as_ref().is_some_and(|resumed| resumed.unchanged) {
                    let kept = messages.pop().map(|last| last.images).unwrap_or_default();
                    let asked = if typed.is_empty() && !kept.is_empty() {
                        prompt::IMAGE_ONLY_REQUEST
                    } else {
                        typed.as_str()
                    };
                    messages.push(ChatMessage::user_with(prompt::unchanged_turn(asked), kept));
                }
                let turn = AgentTurn {
                    model: model.clone(),
                    system: cli::system_prompt(mode),
                    messages,
                    mcp: None,
                    resume: resumed.map(|resumed| resumed.id),
                };
                match self.ai_cli_job(turn, effort, tools, &chat_id) {
                    Ok((job, exe)) => {
                        self.ai.outgoing = images.to_vec();
                        self.ai
                            .start_cli(job, exe, model, typed, source, mode, wake);
                        self.ai_note_request(chat_id, &sent, mode);
                        self.ai.is_running()
                    }
                    Err(error) => {
                        self.ai.notice = Some(Notice::from_error(&error));
                        false
                    }
                }
            }
        }
    }

    /// The API provider a request goes to.
    fn ai_provider(&self, kind: ProviderKind) -> Result<Box<dyn LlmProvider>, LlmError> {
        #[cfg(test)]
        if let Some(make) = &self.ai.test_provider {
            return Ok(make());
        }
        let provider = HttpProvider::new(kind, self.ai.prefs.base_url(kind), ai_keys::key(kind))?;
        Ok(Box::new(provider))
    }

    /// The model and effort a request in `mode` asks the CLI for, from the model picked in the menu.
    pub(in crate::pine_studio) fn ai_cli_model(&self, mode: Mode) -> (String, Option<Effort>) {
        let picked = self.ai.effective_model();
        let supports = self.ai_supports_effort(&picked);
        cli::cli_model(&picked, mode, supports, self.ai.pick.effort)
    }

    /// What a request through Claude Code needs: the CLI to run, and the app's server for its tools.
    /// Looking for the CLI is where the disk is searched; the user just pressed Send.
    fn ai_cli_job(
        &mut self,
        turn: AgentTurn,
        effort: Option<Effort>,
        tools: ToolBox,
        chat_id: &str,
    ) -> Result<(CliJob, PathBuf), LlmError> {
        let prefs = &self.ai.prefs;
        let server = self.ai.server().cloned().ok_or_else(|| {
            LlmError::Config("The assistant's tools are not ready yet. Try again.".to_owned())
        })?;
        let exe = locate::locate(prefs.claude_code_path.as_deref())?;
        let run_log = prefs
            .copilot_run_logs
            .then(runlog::root)
            .flatten()
            .map(|root| run_log_path(&root, chat_id, now_ms()));
        let backend = ClaudeCodeBackend::new(exe.clone())
            .with_run_log(run_log.clone())
            .with_replies(Some(self.ai.replies.clone()))
            .with_effort(effort);
        let job = CliJob::new(Box::new(backend), turn, tools, server);
        // Kept by chat id for the chat menu; none when this run keeps no log.
        self.ai.run_log = run_log.map(|path| (chat_id.to_owned(), path));
        Ok((job, exe))
    }

    /// Opens the review sheet over the waiting proposal. The editor and the composer let go of the
    /// keyboard first, or the sheet's keys (J, K, space) would be typed into them.
    pub(in crate::pine_studio) fn ai_open_review(&mut self, ctx: &egui::Context) {
        if self.ai.mode != Mode::Edit {
            return;
        }
        let Some(proposal) = self.ai.proposal.as_ref() else {
            return;
        };
        self.ai.review = Some(Review::open(
            &proposal.base,
            &proposal.script,
            proposal.changes.hunks(),
            proposal.errors,
            proposal.warnings,
        ));
        if let Some(open) = self.open.as_ref() {
            open.editor.surrender_focus(ctx);
        }
        ctx.memory_mut(|memory| memory.surrender_focus(egui::Id::unique("ai-input")));
    }

    /// Draws the review sheet and acts on what it reported this frame.
    pub(in crate::pine_studio) fn ai_review_sheet(&mut self, ctx: &egui::Context) {
        let (Some(review), Some(proposal)) = (self.ai.review.as_ref(), self.ai.proposal.as_ref())
        else {
            self.ai.review = None;
            return;
        };
        let mut actions = review_view::show(ctx, review, proposal);
        if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
            actions.push(ReviewAction::Close);
        }
        if let Some(review) = self.ai.review.as_mut() {
            review.scroll_to_current = false;
        }
        for action in actions {
            self.ai_review_action(action, ctx);
        }
    }

    pub(in crate::pine_studio) fn ai_review_action(
        &mut self,
        action: ReviewAction,
        ctx: &egui::Context,
    ) {
        let (Some(review), Some(proposal)) = (self.ai.review.as_mut(), self.ai.proposal.as_ref())
        else {
            return;
        };
        match action {
            ReviewAction::Select(change) => review.select(change),
            ReviewAction::Step(forward) => review.step(forward),
            ReviewAction::Toggle(change) => {
                review.toggle(change);
                Self::recount(review, proposal);
            }
            ReviewAction::SetAll(accepted) => {
                review.set_all(accepted);
                Self::recount(review, proposal);
            }
            ReviewAction::Expand(key) => {
                review.expanded.insert(key);
                review.refresh_rows(&proposal.base, &proposal.script, proposal.changes.hunks());
            }
            ReviewAction::Close => self.ai.review = None,
            ReviewAction::DiscardAll => {
                self.ai.review = None;
                self.ai.proposal = None;
            }
            ReviewAction::Apply => self.ai_apply_review(ctx),
        }
    }

    /// What the selection would compile to, for the sheet's footer.
    fn recount(review: &mut Review, proposal: &super::Proposal) {
        let merged = review.merged(&proposal.base, proposal.changes.hunks());
        let diagnostics = diagnostics_of(&merged);
        review.errors = diagnostics
            .iter()
            .filter(|d| d.severity == crate::pine::syntax::token::DiagnosticSeverity::Error)
            .count();
        review.warnings = diagnostics.len() - review.errors;
    }

    /// Applies only the accepted changes, as one undo step, unless the editor has moved on from the
    /// script the model was shown.
    fn ai_apply_review(&mut self, ctx: &egui::Context) {
        if self.ai.mode != Mode::Edit {
            return;
        }
        let (Some(review), Some(proposal), Some(open)) = (
            self.ai.review.as_ref(),
            self.ai.proposal.as_ref(),
            self.open.as_mut(),
        ) else {
            return;
        };
        let (selected, total) = (review.selected(), review.accepted.len());
        if selected == 0 {
            return;
        }
        if open.editor.source != proposal.base {
            self.ai.review = None;
            self.ai.proposal = None;
            self.ai.notice = Some(Notice::error(tr!(
                "The script changed while the assistant was writing. Ask again to base the change on the current text."
            )));
            return;
        }
        let merged = review.merged(&proposal.base, proposal.changes.hunks());
        editor::apply_script(ctx, &mut open.editor, &merged);
        open.editor.request_compile();
        self.ai.review = None;
        self.ai.proposal = None;
        self.ai.notice = Some(Notice::info(if selected == total {
            tr!("Applied all changes. Undo brings the old script back.").to_owned()
        } else {
            tr_n!(
                total,
                "Applied {selected} of {count} change. Undo brings the old script back.",
                "Applied {selected} of {count} changes. Undo brings the old script back.",
                selected = selected
            )
        }));
    }

    /// Puts the proposed script in the editor as one undo step, unless the editor has moved on
    /// from the script the model was shown.
    fn ai_accept(&mut self, ctx: &egui::Context) {
        self.apply_proposal(ctx, Applied::Manual);
    }

    /// Auto: applies the proposal that just arrived if it is clean, as Apply all would. Otherwise it
    /// waits for the user like any proposal, with the reason on its card.
    fn ai_auto_apply(&mut self, ctx: &egui::Context) {
        let (Some(proposal), Some(open)) = (self.ai.proposal.as_mut(), self.open.as_ref()) else {
            return;
        };
        match auto_apply_check(proposal, &open.editor.source) {
            Ok(()) => self.apply_proposal(ctx, Applied::Auto),
            Err(reason) => {
                let held = tr!("Not applied automatically: {reason}", reason = reason);
                proposal.note = Some(match proposal.note.take() {
                    Some(note) => format!("{note} {held}"),
                    None => held,
                });
            }
        }
    }

    /// The one place a proposal reaches the editor, for the Apply button and for Auto.
    fn apply_proposal(&mut self, ctx: &egui::Context, how: Applied) {
        // A proposal only exists after an Edit request, and the mode cannot change while one waits;
        // this guard makes "Ask never changes the script" true even if that ever slips.
        if self.ai.mode != Mode::Edit {
            return;
        }
        let (Some(proposal), Some(open)) = (self.ai.proposal.as_ref(), self.open.as_mut()) else {
            return;
        };
        if open.editor.source != proposal.base {
            self.ai.proposal = None;
            self.ai.notice = Some(Notice::error(tr!(
                "The script changed while the assistant was writing. Ask again to base the change on the current text."
            )));
            return;
        }
        let (changes, added, removed) = (
            proposal.changes.hunks().len(),
            proposal.changes.lines_added(),
            proposal.changes.lines_removed(),
        );
        editor::apply_script(ctx, &mut open.editor, &proposal.script);
        open.editor.request_compile();
        self.ai.proposal = None;
        self.ai.review = None;
        self.ai.notice = Some(Notice::info(match how {
            Applied::Manual => tr!("Applied. Undo brings the old script back.").to_owned(),
            Applied::Auto => tr_n!(
                changes,
                "Applied automatically · {count} change (+{added} −{removed}). Undo brings the old script back.",
                "Applied automatically · {count} changes (+{added} −{removed}). Undo brings the old script back.",
                added = added,
                removed = removed
            ),
        }));
    }
}

/// Who applied a proposal.
#[derive(Clone, Copy)]
enum Applied {
    Manual,
    Auto,
}
