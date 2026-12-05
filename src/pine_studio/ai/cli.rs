//! Runs a request through the Claude Code CLI instead of an HTTP provider.
//!
//! The CLI is the agent loop: it calls the model, and the model's tool calls come back to the app
//! over its own MCP server (`mcp::session`), where [`PineRunTools`] answers them on the request's
//! private draft, exactly as the HTTP loop in `agent` would. This file turns what the CLI reports
//! into the same [`Progress`] and [`Ended`] the panel already understands.

use super::agent::{Ended, Progress};
use super::plan::Plan;
use super::prompt::{self, Mode};
use super::tools::{Draft, Outcome, ToolBox};
use crate::host::copilot::tools::{Rights, connect_as};
use crate::mcp::session::{
    PINE_ASSISTANT_CLIENT_NAME, RunToolAnswer, RunTools, SessionOptions, pine_assistant_permissions,
};
use crate::mcp::state::McpShared;
use crate::model::copilot::{AgentEvent, Effort, TurnUsage};
use crate::model::mcp::PermissionSet;
use crate::service::llm::backend::{AgentBackend, AgentTurn};
use crate::service::llm::prefs::PINE_AUTO_MODEL;
use crate::service::llm::{LlmError, ToolCall, ToolSpec};
use degenview_market_core::lock::lock;
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// What the CLI is told about its tools, after the prompt the HTTP providers get. That prompt names
/// the tools bare; the CLI lists them under the server's name.
const CLI_TOOLS: &str = "\n\nThe tools named above are provided by the \"degenview\" server. You have \
no other tools: you cannot run commands, read files or browse the web. When a choice is the \
user's to make and you cannot reasonably decide it yourself (two valid designs, a value only they \
know), ask with AskUserQuestion instead of guessing; otherwise do not ask.";

/// The system prompt of a request through the CLI.
pub fn system_prompt(mode: Mode) -> String {
    let mut prompt = prompt::agent_system_prompt(mode);
    prompt.push_str(CLI_TOOLS);
    prompt
}

/// The model and effort of a request in `mode`, from the model the user picked. Auto asks Sonnet
/// to answer and to edit (low and medium effort) and Opus, thinking harder, to plan. Any other
/// pick keeps its model and gets the same per-mode effort when it can think at one: Sonnet and
/// Opus always, others when `supports_effort` (what the CLI's model list says of them) is true.
pub fn cli_model(
    picked: &str,
    mode: Mode,
    supports_effort: Option<bool>,
    chosen: Option<Effort>,
) -> (String, Option<Effort>) {
    let effort = chosen.unwrap_or(match mode {
        Mode::Ask => Effort::Low,
        Mode::Edit => Effort::Medium,
        Mode::Plan => Effort::High,
    });
    let picked = picked.trim();
    if picked == PINE_AUTO_MODEL {
        let model = if mode == Mode::Plan { "opus" } else { "sonnet" };
        return (model.to_owned(), Some(effort));
    }
    (
        picked.to_owned(),
        effort_applies(picked, supports_effort).then_some(effort),
    )
}

/// Whether the model `picked` can think at an effort level, so the effort chip is offered: Auto
/// (it picks Sonnet or Opus), Sonnet and Opus always, any other when the CLI's model list says so.
pub fn effort_applies(picked: &str, supports: Option<bool>) -> bool {
    let picked = picked.trim();
    picked == PINE_AUTO_MODEL || matches!(picked, "sonnet" | "opus") || supports == Some(true)
}

/// The tools of one request as the app's MCP server serves them: the request's [`ToolBox`], and
/// what the panel needs to know of its calls that the CLI does not report.
pub struct PineRunTools {
    tools: ToolBox,
    next_call: AtomicU64,
    seen: Mutex<Seen>,
}

#[derive(Default)]
struct Seen {
    /// The line the panel shows for each finished call, by tool, in the order the calls finished.
    summaries: HashMap<String, VecDeque<String>>,
    plan: Option<Plan>,
}

impl PineRunTools {
    pub fn new(tools: ToolBox) -> Self {
        Self {
            tools,
            next_call: AtomicU64::new(0),
            seen: Mutex::new(Seen::default()),
        }
    }

    /// The request's private copy of the script.
    pub fn draft(&self) -> &Draft {
        self.tools.draft()
    }

    /// The plan the model submitted, if it did.
    fn plan(&self) -> Option<Plan> {
        lock(&self.seen).plan.clone()
    }

    /// The summary of the oldest finished call of `tool` that no result has claimed yet.
    fn take_summary(&self, tool: &str) -> Option<String> {
        lock(&self.seen).summaries.get_mut(tool)?.pop_front()
    }
}

impl RunTools for PineRunTools {
    fn specs(&self) -> Vec<ToolSpec> {
        self.tools.specs()
    }

    fn call(&self, name: &str, input: Value, cancel: &AtomicBool) -> RunToolAnswer {
        let call = ToolCall {
            id: format!("cli-{}", self.next_call.fetch_add(1, Ordering::Relaxed)),
            name: name.to_owned(),
            input,
            malformed: None,
        };
        let Outcome {
            content,
            is_error,
            summary,
            plan,
        } = self.tools.run(&call, cancel);
        let mut seen = lock(&self.seen);
        seen.summaries
            .entry(call.name)
            .or_default()
            .push_back(summary);
        if plan.is_some() {
            seen.plan = plan;
        }
        RunToolAnswer { content, is_error }
    }
}

/// Everything a request through the CLI needs, handed to its thread.
pub struct CliJob {
    backend: Box<dyn AgentBackend>,
    /// The turn to ask for, without the link to the tools, which the thread adds once it has one.
    turn: AgentTurn,
    tools: Arc<PineRunTools>,
    shared: Arc<McpShared>,
}

impl CliJob {
    pub fn new(
        backend: Box<dyn AgentBackend>,
        turn: AgentTurn,
        tools: ToolBox,
        shared: Arc<McpShared>,
    ) -> Self {
        Self {
            backend,
            turn,
            tools: Arc::new(PineRunTools::new(tools)),
            shared,
        }
    }

    /// The request's private copy of the script.
    pub fn draft(&self) -> &Draft {
        self.tools.draft()
    }
}

/// Connects the request to the app's MCP server with a credential of its own, then runs it. The
/// credential holds no permission: the request reaches its own tools and nothing of the user's
/// charts, alerts or trading. It is revoked when this returns.
pub fn run_through_cli(
    job: CliJob,
    cancel: &AtomicBool,
    wake: &dyn Fn(),
    emit: &mut dyn FnMut(Progress),
) -> Result<Ended, LlmError> {
    let CliJob {
        backend,
        mut turn,
        tools,
        shared,
    } = job;
    let rights = Rights {
        name: PINE_ASSISTANT_CLIENT_NAME,
        permissions: pine_assistant_permissions(),
        reads: PermissionSet::none(),
    };
    let options = SessionOptions {
        run_tools: Some(tools.clone()),
        ..SessionOptions::default()
    };
    let connected = connect_as(&shared, rights, options, cancel, wake)?;
    turn.mcp = Some(connected.link.clone());
    run_cli(&*backend, turn, &tools, cancel, emit)
}

/// Runs `turn` on `backend`, whose model reaches `tools` through the link in `turn`. What
/// happens is reported through `emit`; the request ends when the CLI does.
pub fn run_cli(
    backend: &dyn AgentBackend,
    turn: AgentTurn,
    tools: &PineRunTools,
    cancel: &AtomicBool,
    emit: &mut dyn FnMut(Progress),
) -> Result<Ended, LlmError> {
    // What the model has said since its last tool call: the reply, when no tool follows.
    let mut said = String::new();
    let mut session = None;
    let mut usage: Option<TurnUsage> = None;
    let mut calling: HashMap<String, String> = HashMap::new();
    backend.run_turn(turn, cancel, &mut |event| match event {
        AgentEvent::TextDelta(text) => {
            said.push_str(&text);
            emit(Progress::Text(text));
        }
        AgentEvent::ToolStart {
            call_id,
            name,
            input,
        } => {
            let before = std::mem::take(&mut said);
            if !before.trim().is_empty() {
                emit(Progress::Said(before));
            }
            let label = ToolBox::label(&ToolCall {
                id: call_id.clone(),
                name: name.clone(),
                input,
                malformed: None,
            });
            emit(Progress::ToolStarted {
                id: call_id.clone(),
                name: name.clone(),
                label,
            });
            calling.insert(call_id, name);
        }
        AgentEvent::ToolResult {
            call_id,
            preview,
            error,
        } => {
            let summary = calling
                .remove(&call_id)
                .and_then(|name| tools.take_summary(&name))
                .unwrap_or_else(|| first_line(&preview));
            emit(Progress::ToolDone {
                id: call_id,
                summary,
                ok: error.is_none(),
                content: preview,
            });
        }
        AgentEvent::Session(id) => session = Some(id),
        AgentEvent::Usage(turn) => usage = Some(turn),
        AgentEvent::RateLimit(notice) => emit(Progress::Limit(notice)),
        AgentEvent::ReasoningDelta(text) => emit(Progress::Reasoning(text)),
        AgentEvent::Model(id) => emit(Progress::Model(id)),
        AgentEvent::Ask {
            request_id,
            questions,
        } => emit(Progress::Ask {
            request_id,
            questions,
        }),
        _ => {}
    })?;
    let plan = tools.plan();
    // The plan's words are the reply, as in the HTTP loop: they are what Approve carries forward.
    let text = plan.as_ref().map_or(said, Plan::markdown);
    Ok(Ended {
        text,
        truncated: false,
        limit: None,
        tools_refused: false,
        plan,
        cli_session: session,
        usage,
    })
}

fn first_line(text: &str) -> String {
    text.lines().next().unwrap_or_default().trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::copilot::question::Answer;
    use crate::model::copilot::{LimitNotice, Reply};
    use crate::pine::syntax::token::Diagnostic;
    use crate::pine_studio::ai::{Assistant, Entry, Notice, Turn};
    use crate::service::llm::backend::Replies;
    use serde_json::json;
    use std::time::{Duration, Instant};

    const SCRIPT: &str = "//@version=6\nindicator(\"x\")\nlen = 14\nplot(close)\n";

    fn clean(_: &str) -> Vec<Diagnostic> {
        Vec::new()
    }

    /// The CLI, standing in: plays its script of events, calling the request's tools in between as
    /// the MCP server would when the real CLI asks for them.
    struct StandIn<F>(F);

    impl<F> AgentBackend for StandIn<F>
    where
        F: Fn(&mut dyn FnMut(AgentEvent), &AtomicBool) -> Result<(), LlmError> + Send,
    {
        fn run_turn(
            &self,
            _: AgentTurn,
            cancel: &AtomicBool,
            emit: &mut dyn FnMut(AgentEvent),
        ) -> Result<(), LlmError> {
            (self.0)(emit, cancel)
        }
    }

    fn turn() -> AgentTurn {
        AgentTurn {
            model: "sonnet".to_owned(),
            system: system_prompt(Mode::Edit),
            messages: Vec::new(),
            mcp: None,
            resume: None,
        }
    }

    /// Starts `name` the way the CLI reports it, runs it on `tools` and reports its result.
    fn use_tool(
        tools: &PineRunTools,
        emit: &mut dyn FnMut(AgentEvent),
        cancel: &AtomicBool,
        id: &str,
        name: &str,
        input: Value,
    ) {
        emit(AgentEvent::ToolStart {
            call_id: id.to_owned(),
            name: name.to_owned(),
            input: input.clone(),
        });
        let answer = tools.call(name, input, cancel);
        emit(AgentEvent::ToolResult {
            call_id: id.to_owned(),
            preview: answer.content,
            error: answer.is_error.then(|| "failed".to_owned()),
        });
    }

    fn text(piece: &str) -> AgentEvent {
        AgentEvent::TextDelta(piece.to_owned())
    }

    fn run(
        mode: Mode,
        play: impl Fn(&PineRunTools, &mut dyn FnMut(AgentEvent), &AtomicBool) -> Result<(), LlmError>
        + Send
        + Sync
        + 'static,
    ) -> (Result<Ended, LlmError>, Vec<Progress>, Arc<PineRunTools>) {
        let tools = Arc::new(PineRunTools::new(ToolBox::new(mode, SCRIPT, clean)));
        let played = tools.clone();
        let backend = StandIn(
            move |emit: &mut dyn FnMut(AgentEvent), cancel: &AtomicBool| {
                play(&played, emit, cancel)
            },
        );
        let mut seen = Vec::new();
        let result = run_cli(
            &backend,
            turn(),
            &tools,
            &AtomicBool::new(false),
            &mut |p| seen.push(p),
        );
        (result, seen, tools)
    }

    #[test]
    fn the_tools_are_the_ones_of_the_mode() {
        let names = |mode| {
            PineRunTools::new(ToolBox::new(mode, SCRIPT, clean))
                .specs()
                .into_iter()
                .map(|spec| spec.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(Mode::Ask),
            [
                "read_script",
                "outline_script",
                "find_in_script",
                "list_saved_scripts",
                "read_saved_script",
                "find_in_saved_script",
                "compile",
                "profile",
                "backtest",
                "optimize",
                "run_history"
            ]
        );
        assert!(names(Mode::Edit).contains(&"edit_script".to_owned()));
        assert!(names(Mode::Plan).contains(&"submit_plan".to_owned()));
        assert!(!names(Mode::Plan).contains(&"edit_script".to_owned()));
    }

    #[test]
    fn the_prompt_names_the_server_the_tools_come_from() {
        let prompt = system_prompt(Mode::Edit);
        assert!(prompt.starts_with(&prompt::agent_system_prompt(Mode::Edit)));
        assert!(prompt.contains("\"degenview\" server"));
    }

    #[test]
    fn a_reply_with_no_tools_is_the_text_the_model_wrote() {
        let (result, seen, _) = run(Mode::Ask, |_, emit, _| {
            emit(text("It plots "));
            emit(text("the close."));
            Ok(())
        });
        let ended = result.unwrap();
        assert_eq!(ended.text, "It plots the close.");
        assert_eq!(
            (ended.limit, ended.truncated, ended.tools_refused),
            (None, false, false)
        );
        assert_eq!(ended.plan, None);
        assert_eq!(
            seen,
            [
                Progress::Text("It plots ".to_owned()),
                Progress::Text("the close.".to_owned())
            ]
        );
    }

    #[test]
    fn a_tool_call_shows_what_was_said_before_it_and_how_it_went() {
        let (result, seen, tools) = run(Mode::Edit, |tools, emit, cancel| {
            emit(text("Making it 20."));
            use_tool(
                tools,
                emit,
                cancel,
                "c1",
                "edit_script",
                json!({"old": "len = 14", "new": "len = 20"}),
            );
            emit(text("Done."));
            Ok(())
        });
        let ended = result.unwrap();
        assert_eq!(ended.text, "Done.");
        assert!(tools.draft().text().contains("len = 20"));
        let summary = match &seen[3] {
            Progress::ToolDone { summary, ok, .. } => {
                assert!(*ok);
                summary.clone()
            }
            other => panic!("{other:?}"),
        };
        assert!(summary.starts_with("Edited"), "{summary}");
        assert_eq!(
            seen[..3],
            [
                Progress::Text("Making it 20.".to_owned()),
                Progress::Said("Making it 20.".to_owned()),
                Progress::ToolStarted {
                    id: "c1".to_owned(),
                    name: "edit_script".to_owned(),
                    label: "Editing the script".to_owned(),
                },
            ]
        );
        assert_eq!(seen[4], Progress::Text("Done.".to_owned()));
    }

    #[test]
    fn a_tool_that_failed_is_reported_as_failed_with_its_own_words() {
        let (result, seen, tools) = run(Mode::Edit, |tools, emit, cancel| {
            use_tool(
                tools,
                emit,
                cancel,
                "c1",
                "edit_script",
                json!({"old": "no such text", "new": "x"}),
            );
            Ok(())
        });
        assert!(result.is_ok());
        assert_eq!(tools.draft().text(), SCRIPT);
        let Progress::ToolDone {
            summary,
            ok,
            content,
            ..
        } = &seen[1]
        else {
            panic!("{seen:?}");
        };
        assert!(!ok);
        assert_eq!(summary, content);
    }

    #[test]
    fn a_result_with_no_matching_call_is_summed_up_by_its_first_line() {
        let (_, seen, _) = run(Mode::Ask, |_, emit, _| {
            emit(AgentEvent::ToolResult {
                call_id: "x".to_owned(),
                preview: " first line \nsecond".to_owned(),
                error: None,
            });
            Ok(())
        });
        let Progress::ToolDone { summary, .. } = &seen[0] else {
            panic!("{seen:?}");
        };
        assert_eq!(summary, "first line");
    }

    #[test]
    fn the_calls_of_one_tool_take_their_summaries_in_the_order_they_finished() {
        let (_, seen, _) = run(Mode::Ask, |tools, emit, cancel| {
            use_tool(
                tools,
                emit,
                cancel,
                "a",
                "read_script",
                json!({"start": 1, "end": 2}),
            );
            use_tool(
                tools,
                emit,
                cancel,
                "b",
                "read_script",
                json!({"start": 3, "end": 4}),
            );
            Ok(())
        });
        let summaries: Vec<&str> = seen
            .iter()
            .filter_map(|p| match p {
                Progress::ToolDone { summary, .. } => Some(summary.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            summaries,
            ["Read lines 1\u{2013}2", "Read lines 3\u{2013}4"]
        );
    }

    #[test]
    fn a_submitted_plan_is_the_reply_and_what_the_model_adds_after_it_is_not() {
        let submit = json!({"summary": "s", "steps": [{"title": "t", "detail": "d"}]});
        let (result, _, _) = run(Mode::Plan, move |tools, emit, cancel| {
            use_tool(tools, emit, cancel, "p", "submit_plan", submit.clone());
            emit(text("Anything else?"));
            Ok(())
        });
        let ended = result.unwrap();
        let plan = ended.plan.clone().expect("the plan");
        assert_eq!(plan.steps[0].title, "t");
        assert_eq!(ended.text, plan.markdown());
    }

    #[test]
    fn stopping_ends_the_request_as_cancelled() {
        let (result, _, _) = run(Mode::Ask, |_, emit, _| {
            emit(text("Thinking"));
            Err(LlmError::Cancelled)
        });
        assert!(matches!(result, Err(LlmError::Cancelled)));
    }

    #[test]
    fn auto_picks_the_model_and_effort_by_mode() {
        let auto = |mode| cli_model("auto", mode, None, None);
        assert_eq!(auto(Mode::Ask), ("sonnet".to_owned(), Some(Effort::Low)));
        assert_eq!(
            auto(Mode::Edit),
            ("sonnet".to_owned(), Some(Effort::Medium))
        );
        assert_eq!(auto(Mode::Plan), ("opus".to_owned(), Some(Effort::High)));
    }

    #[test]
    fn a_picked_model_is_kept_with_the_modes_effort_where_it_thinks_at_one() {
        assert_eq!(
            cli_model("opus", Mode::Ask, None, None),
            ("opus".to_owned(), Some(Effort::Low))
        );
        assert_eq!(
            cli_model("sonnet", Mode::Plan, Some(false), None),
            ("sonnet".to_owned(), Some(Effort::High))
        );
        assert_eq!(
            cli_model("haiku", Mode::Edit, None, None),
            ("haiku".to_owned(), None)
        );
        assert_eq!(
            cli_model("claude-x", Mode::Edit, Some(true), None),
            ("claude-x".to_owned(), Some(Effort::Medium))
        );
        assert_eq!(cli_model("claude-x", Mode::Edit, Some(false), None).1, None);
    }

    #[test]
    fn a_chosen_effort_replaces_the_modes_effort_where_the_model_thinks() {
        assert_eq!(
            cli_model("auto", Mode::Ask, None, Some(Effort::High)),
            ("sonnet".to_owned(), Some(Effort::High))
        );
        // Plan still picks Opus under Auto; the effort is the person's.
        assert_eq!(
            cli_model("auto", Mode::Plan, None, Some(Effort::Low)),
            ("opus".to_owned(), Some(Effort::Low))
        );
        assert_eq!(
            cli_model("opus", Mode::Edit, None, Some(Effort::Max)),
            ("opus".to_owned(), Some(Effort::Max))
        );
        assert_eq!(
            cli_model("haiku", Mode::Ask, None, Some(Effort::High)),
            ("haiku".to_owned(), None)
        );
        assert_eq!(
            cli_model("claude-x", Mode::Ask, Some(true), Some(Effort::XHigh)),
            ("claude-x".to_owned(), Some(Effort::XHigh))
        );
    }

    #[test]
    fn effort_applies_rules() {
        assert!(effort_applies("auto", None));
        assert!(effort_applies("sonnet", Some(false)));
        assert!(effort_applies(" opus ", None));
        assert!(effort_applies("claude-x", Some(true)));
        assert!(!effort_applies("haiku", None));
        assert!(!effort_applies("claude-x", Some(false)));
        assert!(!effort_applies("claude-x", None));
    }

    #[test]
    fn the_session_and_usage_the_cli_reports_come_back_with_the_end() {
        let (result, _, _) = run(Mode::Ask, |_, emit, _| {
            emit(AgentEvent::Session("abc-123".to_owned()));
            emit(text("Done."));
            emit(AgentEvent::Usage(TurnUsage {
                context: 10,
                ..TurnUsage::default()
            }));
            Ok(())
        });
        let ended = result.unwrap();
        assert_eq!(ended.cli_session.as_deref(), Some("abc-123"));
        assert_eq!(ended.usage.map(|usage| usage.context), Some(10));
        let (plain, _, _) = run(Mode::Ask, |_, emit, _| {
            emit(text("Hi."));
            Ok(())
        });
        let plain = plain.unwrap();
        assert!(plain.cli_session.is_none() && plain.usage.is_none());
    }

    #[test]
    fn the_assistant_keeps_the_conversation_after_a_good_request_and_drops_it_after_a_bad_one() {
        let good = |mode| {
            through_the_assistant(mode, |_, emit, _| {
                emit(AgentEvent::Session("abc-123".to_owned()));
                emit(text("Fine."));
                emit(AgentEvent::Usage(TurnUsage {
                    models: vec![crate::model::copilot::ModelUsage {
                        input: 5,
                        output: 2,
                        ..Default::default()
                    }],
                    ..TurnUsage::default()
                }));
                Ok(())
            })
        };
        let mut assistant = good(Mode::Ask);
        let chat = assistant
            .cli_chat
            .clone()
            .expect("a conversation to continue");
        assert_eq!(chat.id, "abc-123");
        assert_eq!(chat.model, "sonnet");
        assert_eq!(chat.covers, assistant.turns.len());
        assert_eq!(
            chat.source_hash,
            Some(crate::pine_studio::ai::resume::source_hash(SCRIPT))
        );
        assert_eq!(assistant.usage.total().output, 2);
        // The model changed its draft: the next request sends the whole script.
        let edited = through_the_assistant(Mode::Edit, |tools, emit, cancel| {
            emit(AgentEvent::Session("abc-123".to_owned()));
            use_tool(
                tools,
                emit,
                cancel,
                "t1",
                "replace_script",
                json!({"script": "//@version=6\nindicator(\"y\")\nplot(open)\n"}),
            );
            emit(text("Changed."));
            Ok(())
        });
        if edited.proposal.is_some() {
            assert_eq!(edited.cli_chat.map(|chat| chat.source_hash), Some(None));
        }
        // Clearing the chat forgets it.
        assistant.clear();
        assert!(assistant.cli_chat.is_none() && assistant.usage.is_empty());
        // A request that fails leaves none.
        let failed = through_the_assistant(Mode::Ask, |_, emit, _| {
            emit(AgentEvent::Session("abc-123".to_owned()));
            Err(LlmError::SignedOut)
        });
        assert!(failed.cli_chat.is_none());
    }

    #[test]
    fn reasoning_joins_one_entry_until_a_tool_and_the_model_names_the_work() {
        let mut assistant = Assistant::default();
        run_on(&mut assistant, Mode::Ask, |_, emit, _| {
            emit(AgentEvent::Model("claude-sonnet-5-5".to_owned()));
            emit(AgentEvent::ReasoningDelta("a".to_owned()));
            emit(AgentEvent::ReasoningDelta("b".to_owned()));
            emit(AgentEvent::ToolStart {
                call_id: "t1".to_owned(),
                name: "read_script".to_owned(),
                input: json!({}),
            });
            emit(AgentEvent::ToolResult {
                call_id: "t1".to_owned(),
                preview: "ok".to_owned(),
                error: None,
            });
            emit(AgentEvent::ReasoningDelta("c".to_owned()));
            emit(text("Done."));
            Ok(())
        });
        assert!(matches!(
            assistant.steps.as_slice(),
            [Entry::Reasoning(first), Entry::Tool(_), Entry::Reasoning(last)]
                if first == "ab" && last == "c"
        ));
        let work = assistant.work.expect("the request was timed");
        assert_eq!(
            work.model,
            Some(crate::model::copilot::model_title("claude-sonnet-5-5"))
        );
        assert!(work.ok && work.ended_ms.is_some());
    }

    #[test]
    fn a_failure_of_the_cli_is_the_requests_failure() {
        let (result, _, _) = run(Mode::Ask, |_, _, _| Err(LlmError::SignedOut));
        assert!(matches!(result, Err(LlmError::SignedOut)));
    }

    /// Runs the assistant's own request path over the stand-in CLI, as `start_cli` does apart from
    /// the server.
    fn through_the_assistant(
        mode: Mode,
        play: impl Fn(&PineRunTools, &mut dyn FnMut(AgentEvent), &AtomicBool) -> Result<(), LlmError>
        + Send
        + Sync
        + 'static,
    ) -> Assistant {
        let mut assistant = Assistant::default();
        run_on(&mut assistant, mode, play);
        assistant
    }

    /// One request of `assistant` over the stand-in CLI. The executable the finished request
    /// carries.
    fn run_on(
        assistant: &mut Assistant,
        mode: Mode,
        play: impl Fn(&PineRunTools, &mut dyn FnMut(AgentEvent), &AtomicBool) -> Result<(), LlmError>
        + Send
        + Sync
        + 'static,
    ) -> Option<std::path::PathBuf> {
        let tools = Arc::new(PineRunTools::new(ToolBox::new(mode, SCRIPT, clean)));
        let backend = {
            let tools = tools.clone();
            StandIn(
                move |emit: &mut dyn FnMut(AgentEvent), cancel: &AtomicBool| {
                    play(&tools, emit, cancel)
                },
            )
        };
        let job_tools = tools.clone();
        assistant.begin(
            Some(tools.draft().clone()),
            "make it 20".to_owned(),
            SCRIPT.to_owned(),
            mode,
            Some((
                "sonnet".to_owned(),
                std::path::PathBuf::from("claude-stand-in"),
            )),
            Arc::new(|| {}),
            move |cancel, emit| run_cli(&backend, turn(), &job_tools, cancel, emit),
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        let finished = loop {
            if let Some(finished) = assistant.poll() {
                break finished;
            }
            assert!(Instant::now() < deadline, "the request never finished");
            std::thread::sleep(Duration::from_millis(2));
        };
        let exe = finished.cli_exe.clone();
        assistant.finish(finished, &|_| Vec::new());
        exe
    }

    #[test]
    fn a_claude_code_request_keeps_the_exe_it_ran_for_the_title_job() {
        let mut assistant = Assistant::default();
        let exe = run_on(&mut assistant, Mode::Ask, |_, emit, _| {
            emit(text("Hi."));
            Ok(())
        });
        assert_eq!(exe, Some(std::path::PathBuf::from("claude-stand-in")));
    }

    #[test]
    fn a_rate_limit_warning_reaches_the_panel_and_a_clean_turn_clears_it() {
        let warning = LimitNotice::from_status(
            "allowed_warning",
            Some(1_800_000_000),
            Default::default(),
            None,
        )
        .unwrap();
        let mut assistant = Assistant::default();
        run_on(&mut assistant, Mode::Ask, move |_, emit, _| {
            emit(AgentEvent::RateLimit(warning));
            emit(text("Fine."));
            Ok(())
        });
        assert_eq!(assistant.limit, Some(warning));
        run_on(&mut assistant, Mode::Ask, |_, emit, _| {
            emit(text("Fine again."));
            Ok(())
        });
        assert_eq!(assistant.limit, None);
    }

    #[test]
    fn an_edit_through_the_cli_becomes_a_proposal_to_review() {
        let assistant = through_the_assistant(Mode::Edit, |tools, emit, cancel| {
            use_tool(
                tools,
                emit,
                cancel,
                "c1",
                "edit_script",
                json!({"old": "len = 14", "new": "len = 20"}),
            );
            emit(text("Set the length to 20."));
            Ok(())
        });
        let proposal = assistant.proposal.expect("a proposal");
        assert!(proposal.script.contains("len = 20"));
        assert_eq!(proposal.base, SCRIPT);
        assert!(matches!(
            assistant.turns.last(),
            Some(Turn::Assistant { text, mode: Mode::Edit }) if text == "Set the length to 20."
        ));
        let Some(Entry::Tool(step)) = assistant.steps.first() else {
            panic!("a tool step");
        };
        assert!(step.outcome.as_ref().is_some_and(|outcome| outcome.ok));
    }

    #[test]
    fn a_plan_through_the_cli_waits_for_approval_and_is_kept_in_the_conversation() {
        let submit =
            json!({"summary": "Slow loop", "steps": [{"title": "Cache it", "detail": "d"}]});
        let assistant = through_the_assistant(Mode::Plan, move |tools, emit, cancel| {
            use_tool(tools, emit, cancel, "p", "submit_plan", submit.clone());
            Ok(())
        });
        let plan = assistant.plan.clone().expect("a plan card");
        assert!(assistant.proposal.is_none());
        // Approving sends the next request with the plan in it: its words are the reply.
        assert!(matches!(
            assistant.turns.last(),
            Some(Turn::Assistant { text, mode: Mode::Plan }) if *text == plan.markdown()
        ));
    }

    #[test]
    fn a_failure_through_the_cli_is_a_notice_and_a_missing_cli_offers_the_settings() {
        let failed = through_the_assistant(Mode::Ask, |_, _, _| {
            Err(LlmError::Protocol("The CLI stopped.".to_owned()))
        });
        let notice: Notice = failed.notice.clone().expect("a notice");
        assert!(notice.error && !notice.needs_setup);
        assert_eq!(failed.input, "make it 20");

        let missing = through_the_assistant(Mode::Ask, |_, _, _| Err(LlmError::NotInstalled));
        assert!(missing.notice.is_some_and(|notice| notice.needs_setup));
    }

    fn which_indicator() -> crate::model::copilot::Question {
        use crate::model::copilot::question::QuestionOption;
        let option = |label: &str| QuestionOption {
            label: label.to_owned(),
            description: String::new(),
        };
        crate::model::copilot::Question {
            question: "Which indicator?".to_owned(),
            header: "Indicator".to_owned(),
            options: vec![option("RSI"), option("MACD")],
            multi_select: false,
        }
    }

    /// Starts a request on the stand-in CLI that asks one question, then runs frames until
    /// `until` says so (or five seconds pass).
    fn asking(
        assistant: &mut Assistant,
        play: impl Fn(&Replies, &mut dyn FnMut(AgentEvent), &AtomicBool) + Send + Sync + 'static,
        mut until: impl FnMut(&mut Assistant) -> bool,
    ) {
        let tools = Arc::new(PineRunTools::new(ToolBox::new(Mode::Ask, SCRIPT, clean)));
        let replies = assistant.replies.clone();
        let backend = StandIn(
            move |emit: &mut dyn FnMut(AgentEvent), cancel: &AtomicBool| {
                emit(AgentEvent::Ask {
                    request_id: "q1".to_owned(),
                    questions: vec![which_indicator()],
                });
                play(&replies, emit, cancel);
                Ok(())
            },
        );
        let job_tools = tools.clone();
        assistant.begin(
            None,
            "pick one".to_owned(),
            SCRIPT.to_owned(),
            Mode::Ask,
            Some((
                "sonnet".to_owned(),
                std::path::PathBuf::from("claude-stand-in"),
            )),
            Arc::new(|| {}),
            move |cancel, emit| run_cli(&backend, turn(), &job_tools, cancel, emit),
        );
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(finished) = assistant.poll() {
                assistant.finish(finished, &|_| Vec::new());
            }
            if until(assistant) {
                return;
            }
            assert!(Instant::now() < deadline, "the request never got there");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn open_question(assistant: &Assistant) -> bool {
        assistant
            .steps
            .iter()
            .any(|entry| matches!(entry, Entry::Ask { reply: None, .. }))
    }

    #[test]
    fn a_question_reaches_the_panel_and_the_answer_goes_back_under_its_id() {
        let mut assistant = Assistant::default();
        let mut answered = false;
        asking(
            &mut assistant,
            |replies, emit, _| {
                let deadline = Instant::now() + Duration::from_secs(5);
                while Instant::now() < deadline {
                    if let Some(Reply::Answered(answers)) = replies.take("q1") {
                        emit(text(&answers[0].value));
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
            },
            |assistant| {
                if open_question(assistant) && !answered {
                    answered = true;
                    let reply = Reply::Answered(vec![Answer {
                        question: "Which indicator?".to_owned(),
                        value: "RSI".to_owned(),
                    }]);
                    assistant.answer("q1", reply);
                }
                !assistant.is_running() && answered
            },
        );
        assert!(matches!(
            assistant.turns.last(),
            Some(Turn::Assistant { text, .. }) if text == "RSI"
        ));
        let Some(Entry::Ask { reply, .. }) = assistant.steps.first() else {
            panic!("the question stays in the trail");
        };
        assert!(matches!(reply, Some(Reply::Answered(_))));
    }

    #[test]
    fn stop_marks_an_open_question_skipped() {
        let mut assistant = Assistant::default();
        let mut stopped = false;
        asking(
            &mut assistant,
            |_, _, cancel| {
                let deadline = Instant::now() + Duration::from_secs(5);
                while !cancel.load(Ordering::Relaxed) && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(2));
                }
            },
            |assistant| {
                if open_question(assistant) {
                    assistant.stop(&|_| Vec::new());
                    stopped = true;
                }
                stopped
            },
        );
        assert!(!assistant.is_running());
        assert!(matches!(
            assistant.steps.first(),
            Some(Entry::Ask {
                reply: Some(Reply::Skipped),
                ..
            })
        ));
    }

    /// The model asks with AskUserQuestion, the first option is answered, and the reply names it.
    /// Run by hand: §cargo test --lib pine_claude_code_live_ask -- --ignored --nocapture§.
    #[test]
    #[ignore = "needs the claude CLI signed in to a subscription"]
    fn pine_claude_code_live_ask() {
        use crate::service::llm::claude_code::{ClaudeCodeBackend, locate};
        let replies = Replies::default();
        let backend = ClaudeCodeBackend::new(locate::locate(None).expect("claude is installed"))
            .with_replies(Some(replies.clone()));
        let tools = PineRunTools::new(ToolBox::new(Mode::Ask, SCRIPT, clean));
        let mut turn = turn();
        turn.model = "haiku".to_owned();
        turn.system = system_prompt(Mode::Ask);
        turn.messages = vec![crate::service::llm::ChatMessage::user(
            "Ask me with AskUserQuestion whether to use RSI or MACD, then say which I picked",
        )];
        let mut picked = None;
        let ended = run_cli(
            &backend,
            turn,
            &tools,
            &AtomicBool::new(false),
            &mut |progress| {
                if let Progress::Ask {
                    request_id,
                    questions,
                } = progress
                {
                    let first = &questions[0];
                    picked = Some(first.options[0].label.clone());
                    replies.give(
                        &request_id,
                        Reply::Answered(vec![Answer {
                            question: first.question.clone(),
                            value: first.options[0].label.clone(),
                        }]),
                    );
                }
            },
        )
        .expect("the turn succeeds");
        let picked = picked.expect("the model never asked");
        assert!(
            ended.text.contains(&picked),
            "{picked} is not in: {}",
            ended.text
        );
    }

    #[test]
    fn stopping_through_the_cli_keeps_the_message_and_says_so() {
        let assistant = through_the_assistant(Mode::Ask, |_, _, _| Err(LlmError::Cancelled));
        assert_eq!(assistant.input, "make it 20");
        assert!(assistant.notice.is_some_and(|notice| !notice.error));
    }
}
