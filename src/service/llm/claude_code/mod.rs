//! The chart co-pilot's backend on a Claude subscription: it drives the official `claude` CLI
//! (Claude Code) as a child process and speaks stream-json with it over stdin and stdout. The CLI
//! signs in, holds the credentials and calls Anthropic; the app never reads a token, and the
//! child's environment cannot point it at an API key (see [env]). Protocol and captures:
//! `docs/plans/openchart-ai-port/phase0-findings.md`.
//!
//! One turn is one process: initialize, one user message, then events until the result. The CLI
//! has no tools of its own. A turn may bring the app's chart tools ([McpLink]): the CLI reaches
//! them over HTTP with the run's own credential, and a permission question is allowed only for
//! those tools and denied for anything else.

#[cfg(test)]
mod ask_tests;
pub mod check;
mod env;
#[cfg(test)]
mod helper_tests;
mod helpers;
mod history;
pub mod locate;
pub mod login;
pub mod models;
mod probe;
mod process;
mod protocol;
pub mod runlog;
pub mod status;
#[cfg(test)]
mod tests;
mod translate;
pub mod usage;
pub mod web;

use super::backend::{AgentBackend, AgentTurn, McpLink, Replies};
use super::{ChatMessage, LlmError};
use crate::model::copilot::{AgentEvent, Effort, Reply};
use process::Process;
use protocol::Inbound;
use serde_json::Value;
use status::AuthStatus;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};
use translate::Translator;

/// The model alias asked for when none is chosen.
pub const DEFAULT_MODEL: &str = "sonnet";

/// How long the CLI has to answer `initialize`.
const START_TIMEOUT: Duration = Duration::from_secs(30);
/// How long an interrupted CLI has to end the turn before it is killed.
const INTERRUPT_GRACE: Duration = Duration::from_secs(3);
/// How often the cancel flag is looked at.
const POLL: Duration = Duration::from_millis(100);
/// What the CLI calls the app's MCP server; its tools read `mcp__degenview__<tool>`.
const SERVER: &str = "degenview";
const INIT_ID: &str = "dv-init";
const INTERRUPT_ID: &str = "dv-interrupt";

pub struct ClaudeCodeBackend {
    exe: PathBuf,
    /// What `--effort` is given; none passes no flag and leaves the CLI's default.
    effort: Option<Effort>,
    /// Whether the CLI's `WebSearch` and `WebFetch` are on for the turn.
    web_tools: bool,
    /// Whether the Haiku helper agents are offered (see [helpers]).
    helpers: bool,
    /// Whether the agents of the slash commands (researcher, summariser, advocate, critic) are
    /// defined too: only for a turn that runs such a command.
    workflows: bool,
    /// Where this run's log is written (see [runlog]); none keeps no log.
    run_log: Option<PathBuf>,
    /// Where the user's answers to the model's questions arrive; without it the model cannot
    /// ask any.
    replies: Option<Replies>,
}

impl ClaudeCodeBackend {
    /// A backend that runs the CLI at `exe` (see [locate::locate]).
    pub fn new(exe: PathBuf) -> Self {
        Self {
            exe,
            effort: None,
            web_tools: false,
            helpers: false,
            workflows: false,
            run_log: None,
            replies: None,
        }
    }

    /// Lets the model ask the user questions (AskUserQuestion); the answers come through
    /// `replies`.
    pub fn with_replies(mut self, replies: Option<Replies>) -> Self {
        self.replies = replies;
        self
    }

    /// Lets the model hand data reading and news search to Haiku helper agents; off unless asked.
    pub fn with_helpers(mut self, on: bool) -> Self {
        self.helpers = on;
        self
    }

    /// Defines the agents of the slash commands for the turn; they only exist with the helpers on.
    pub fn with_workflows(mut self, on: bool) -> Self {
        self.workflows = on;
        self
    }

    /// Writes this run's log at `path`, `<root>/<day>/<file>.ndjson` (see [runlog::next_path]);
    /// none keeps no log.
    pub fn with_run_log(mut self, path: Option<PathBuf>) -> Self {
        self.run_log = path;
        self
    }

    /// Lets the model search the web and read public pages (see [web]); off unless asked.
    pub fn with_web_tools(mut self, on: bool) -> Self {
        self.web_tools = on;
        self
    }

    /// Asks the model to think at `effort`; none leaves the CLI's own default.
    pub fn with_effort(mut self, effort: Option<Effort>) -> Self {
        self.effort = effort;
        self
    }

    /// The turn, continuing the chat's CLI conversation when it has one to continue. A
    /// continuation the CLI refuses before anything came of it (the session is gone, or it
    /// fails at once) is tried again, once, as a fresh conversation that replays the chat: the
    /// person sees one turn.
    fn drive(
        &self,
        turn: &AgentTurn,
        cancel: &AtomicBool,
        emit: &mut dyn FnMut(AgentEvent),
    ) -> Result<(), LlmError> {
        let Some(id) = turn.resume.as_deref() else {
            return self.attempt(turn, None, cancel, emit);
        };
        let mut shown = false;
        let outcome = self.attempt(turn, Some(id), cancel, &mut |event| {
            shown |= !matches!(
                event,
                AgentEvent::RunStarted
                    | AgentEvent::Model(_)
                    | AgentEvent::Session(_)
                    | AgentEvent::Usage(_)
            );
            emit(event);
        });
        match outcome {
            Err(error) if retries_fresh(&error, shown, cancel.load(Ordering::Relaxed)) => {
                self.attempt(turn, None, cancel, emit)
            }
            other => other,
        }
    }

    /// One start of the CLI for `turn`: with `resume` it sends only the last message.
    fn attempt(
        &self,
        turn: &AgentTurn,
        resume: Option<&str>,
        cancel: &AtomicBool,
        emit: &mut dyn FnMut(AgentEvent),
    ) -> Result<(), LlmError> {
        let blocks = history::user_blocks(sent(&turn.messages, resume.is_some()))
            .ok_or_else(|| LlmError::Protocol("There is nothing to send.".to_owned()))?;
        let plan = self.helper_plan(turn.mcp.as_ref());
        let log = self.run_log.as_ref().and_then(|path| {
            let root = path.parent()?.parent()?;
            let secrets = turn.mcp.iter().map(|link| link.token.clone()).collect();
            runlog::RunLog::open(root, path, secrets)
        });
        if let Some(log) = &log {
            log.note(&format!("helpers: {:?}", plan.names()));
            log.note(&match (resume, &turn.resume) {
                (Some(_), _) => "session: resumed".to_owned(),
                (None, Some(_)) => "session: fresh, after the resume failed".to_owned(),
                (None, None) => "session: fresh".to_owned(),
            });
        }
        let args = self.args(turn, resume);
        let mut process = Process::spawn(
            &self.exe,
            &args,
            &link_env(turn.mcp.as_ref()),
            &scratch_dir()?,
            log,
        )?;
        let outcome = self.converse(turn, &blocks, &plan, cancel, emit, &mut process);
        process.log_exit(&match &outcome {
            Ok(()) => "finished".to_owned(),
            Err(LlmError::Cancelled) => "cancelled".to_owned(),
            Err(error) => format!("error: {error:?}"),
        });
        outcome
    }

    /// The command line of an attempt: the turn's, and `--resume` when it continues a session.
    fn args(&self, turn: &AgentTurn, resume: Option<&str>) -> Vec<String> {
        let mut args = command_all(
            &turn.model,
            self.effort,
            turn.mcp.as_ref(),
            self.web_tools,
            self.helpers,
            self.replies.is_some(),
            self.workflows,
        );
        if let Some(id) = resume {
            args.push(resume_arg(id));
        }
        args
    }

    /// The helpers a turn has: the read-only chart tools for the chart reader, the web tools for
    /// the news scout. None when helpers are off.
    fn helper_plan(&self, mcp: Option<&McpLink>) -> helpers::Plan {
        helpers::Plan::for_turn(self.helpers, mcp, self.web_tools).with_workflows(self.workflows)
    }

    /// The conversation with the started CLI: initialize, the user's message, then the events.
    fn converse(
        &self,
        turn: &AgentTurn,
        blocks: &[protocol::UserBlock],
        plan: &helpers::Plan,
        cancel: &AtomicBool,
        emit: &mut dyn FnMut(AgentEvent),
        process: &mut Process,
    ) -> Result<(), LlmError> {
        let mut offered = offered_tools(turn.mcp.as_ref());
        offered.extend(plan.allowed());
        let mut translator = Translator::default();
        let started = Instant::now();
        let mut asked = false;
        let mut interrupted_at: Option<Instant> = None;
        // The model's questions the user has not answered yet, with the request each came in.
        let mut waiting: Vec<(String, Value)> = Vec::new();

        if process
            .send(&protocol::initialize(INIT_ID, &turn.system))
            .is_err()
        {
            return Err(translator.ended_without_result(&process.stderr_tail()));
        }
        loop {
            if cancel.load(Ordering::Relaxed) && interrupted_at.is_none() {
                if !asked {
                    return Err(LlmError::Cancelled);
                }
                translator.interrupted = true;
                interrupted_at = Some(Instant::now());
                for (request_id, request) in waiting.drain(..) {
                    let _ = process.send(&protocol::answer_questions(
                        &request_id,
                        &request,
                        &Reply::Skipped,
                    ));
                }
                // A write that fails here means the CLI is gone: its end shows below.
                let _ = process.send(&protocol::interrupt(INTERRUPT_ID));
            }
            if interrupted_at.is_some_and(|at| at.elapsed() > INTERRUPT_GRACE) {
                process.kill();
                return Err(LlmError::Cancelled);
            }
            if !asked && started.elapsed() > START_TIMEOUT {
                return Err(LlmError::Protocol(
                    "Claude Code did not start in time.".to_owned(),
                ));
            }
            if let Some(replies) = &self.replies {
                waiting.retain(|(request_id, request)| {
                    let Some(reply) = replies.take(request_id) else {
                        return true;
                    };
                    // A failed write ends the CLI, seen below.
                    let _ = process.send(&protocol::answer_questions(request_id, request, &reply));
                    false
                });
            }
            match process.recv(POLL) {
                Ok(Inbound::ControlResponse { response })
                    if !asked && response.request_id == INIT_ID =>
                {
                    if let Some(error) = response.error {
                        return Err(LlmError::Protocol(error));
                    }
                    if process.send(&protocol::user_message(blocks)).is_err() {
                        return Err(translator.ended_without_result(&process.stderr_tail()));
                    }
                    asked = true;
                }
                Ok(Inbound::ControlRequest {
                    request_id,
                    request,
                }) => {
                    if self.replies.is_some()
                        && let Some(questions) = protocol::asked(&request)
                    {
                        emit(AgentEvent::Ask {
                            request_id: request_id.clone(),
                            questions,
                        });
                        waiting.push((request_id, request));
                        continue;
                    }
                    // Not answering would stall the CLI; a failed write ends it, seen below.
                    let _ = process.send(&protocol::answer_with(
                        &request_id,
                        &request,
                        &offered,
                        self.web_tools,
                    ));
                }
                Ok(message) => {
                    if let Some(outcome) = translator.handle(message, emit) {
                        return outcome;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(translator.ended_without_result(&process.stderr_tail()));
                }
            }
        }
    }

    /// A turn that failed in the CLI may be a sign-in that ran out: ask it, and say so when it is.
    /// A check that cannot be made leaves the original error.
    fn explain(&self, error: LlmError) -> LlmError {
        if !matches!(error, LlmError::Protocol(_)) {
            return error;
        }
        match status::check(&self.exe) {
            Ok(AuthStatus::LoggedOut) => LlmError::SignedOut,
            _ => error,
        }
    }
}

impl AgentBackend for ClaudeCodeBackend {
    fn run_turn(
        &self,
        turn: AgentTurn,
        cancel: &AtomicBool,
        emit: &mut dyn FnMut(AgentEvent),
    ) -> Result<(), LlmError> {
        emit(AgentEvent::RunStarted);
        match self.drive(&turn, cancel, emit) {
            Ok(()) => {
                emit(AgentEvent::RunFinished);
                Ok(())
            }
            Err(error) => Err(self.explain(error)),
        }
    }
}

/// The tools of the app's server a turn offers, by the names the CLI uses.
fn offered_tools(mcp: Option<&McpLink>) -> Vec<String> {
    mcp.map(|link| {
        link.allowed_tools
            .iter()
            .map(|tool| format!("mcp__{SERVER}__{tool}"))
            .collect()
    })
    .unwrap_or_default()
}

/// What a failed continuation is tried again for: the CLI refused it (an error of its own, as
/// a session that is gone is) before anything of the answer showed, and the person did not stop it.
fn retries_fresh(error: &LlmError, shown: bool, cancelled: bool) -> bool {
    matches!(error, LlmError::Protocol(_)) && !shown && !cancelled
}

/// The messages an attempt sends: a continued session knows the chat, so only the last one.
fn sent(messages: &[ChatMessage], resume: bool) -> &[ChatMessage] {
    if resume {
        &messages[messages.len().saturating_sub(1)..]
    } else {
        messages
    }
}

/// The flag that continues the CLI conversation `id`.
fn resume_arg(id: &str) -> String {
    format!("--resume={id}")
}

/// The command line of a turn without web tools.
fn argv(model: &str, effort: Option<Effort>, mcp: Option<&McpLink>) -> Vec<String> {
    command(model, effort, mcp, false)
}

/// The command line of a turn. The chart tools are an explicit list, never a wildcard. With
/// `web_tools` the CLI's `WebSearch` and `WebFetch` are the only tools it has of its own;
/// `WebSearch` is allowed outright, and `WebFetch` is left to the permission question, which
/// checks the address (see [web]).
fn command(
    model: &str,
    effort: Option<Effort>,
    mcp: Option<&McpLink>,
    web_tools: bool,
) -> Vec<String> {
    command_with(model, effort, mcp, web_tools, false)
}

/// [command], with the helper agents when `helpers` is on and the turn has something for one to
/// do: `--agents` defines them, `Agent` joins the CLI's tools (the only tool of its own besides
/// the web tools), only the helpers' own names are allowed and the CLI's built-in agents denied.
fn command_with(
    model: &str,
    effort: Option<Effort>,
    mcp: Option<&McpLink>,
    web_tools: bool,
    helpers: bool,
) -> Vec<String> {
    command_all(model, effort, mcp, web_tools, helpers, false, false)
}

/// [command_with], and with `ask` the CLI's AskUserQuestion in its tools: it is left out of
/// `--allowedTools`, so each call reaches the permission question and from there the user.
fn command_all(
    model: &str,
    effort: Option<Effort>,
    mcp: Option<&McpLink>,
    web_tools: bool,
    helpers: bool,
    ask: bool,
    workflows: bool,
) -> Vec<String> {
    let plan = helpers::Plan::for_turn(helpers, mcp, web_tools).with_workflows(workflows);
    let tools = [
        web_tools.then_some(web::TOOLS_ARG),
        (!plan.is_empty()).then_some(helpers::AGENT),
        ask.then_some(protocol::ASK),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(",");
    let model = model.trim();
    let mut args: Vec<String> = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--model",
        if model.is_empty() {
            DEFAULT_MODEL
        } else {
            model
        },
        "--tools",
        &tools,
        "--disable-slash-commands",
        "--setting-sources",
        "project",
        "--strict-mcp-config",
        "--permission-prompt-tool",
        "stdio",
    ]
    .map(str::to_owned)
    .to_vec();
    if let Some(effort) = effort {
        args.extend(["--effort".to_owned(), effort.value().to_owned()]);
    }
    if let Some(link) = mcp.filter(|link| !link.allowed_tools.is_empty()) {
        let config = serde_json::json!({"mcpServers": {SERVER: {
            "type": "http",
            "url": link.url,
            // The CLI expands the variable; the token itself is set on the child's environment only.
            "headers": {"Authorization": format!("Bearer ${{{}}}", env::TOKEN_VAR)},
        }}});
        args.extend(["--mcp-config".to_owned(), config.to_string()]);
    }
    if let Some(agents) = plan.agents() {
        args.extend(["--agents".to_owned(), agents.to_string()]);
    }
    let mut allowed = offered_tools(mcp);
    if web_tools {
        allowed.push(web::WEB_SEARCH.to_owned());
    }
    allowed.extend(plan.allowed());
    if !allowed.is_empty() {
        args.extend(["--allowedTools".to_owned(), allowed.join(",")]);
    }
    if !plan.is_empty() {
        args.extend(["--disallowedTools".to_owned(), helpers::disallowed()]);
    }
    args
}

/// What a turn adds to the child's environment: the run's credential, for the config to name.
fn link_env(mcp: Option<&McpLink>) -> Vec<(String, String)> {
    mcp.filter(|link| !link.allowed_tools.is_empty())
        .map(|link| vec![(env::TOKEN_VAR.to_owned(), link.token.clone())])
        .unwrap_or_default()
}

/// What the CLI reads from its working directory as project settings, and so must never be there
/// but by the CLI's own doing: hooks, instructions and servers a planted file would run.
const PLANTED: [&str; 4] = [".claude", "CLAUDE.md", "CLAUDE.local.md", ".mcp.json"];

/// The directory the CLI runs in: the app's own, under the user's data folder, never a shared
/// temp path that another local user could write to.
fn scratch_dir() -> Result<PathBuf, LlmError> {
    let base = crate::paths::data_dir()
        .ok_or_else(|| LlmError::Protocol("Could not find the app's data folder.".to_owned()))?;
    prepare_scratch(&base.join("copilot-run"))
}

/// Creates `dir` (owner-only on Unix) and removes whatever project settings it holds, so the CLI
/// starts with none. The folder is the app's private one: nothing of the user's lives there.
fn prepare_scratch(dir: &Path) -> Result<PathBuf, LlmError> {
    let fail = |what: &str, error: std::io::Error| {
        LlmError::Protocol(format!("Could not {what} the co-pilot's folder: {error}"))
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(|error| fail("prepare", error))?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|error| fail("secure", error))?;
    }
    #[cfg(not(unix))]
    std::fs::create_dir_all(dir).map_err(|error| fail("prepare", error))?;
    for name in PLANTED {
        let path = dir.join(name);
        let removed = match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(&path),
            Ok(_) => std::fs::remove_file(&path),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        };
        removed.map_err(|error| fail("clean", error))?;
    }
    Ok(dir.to_path_buf())
}
