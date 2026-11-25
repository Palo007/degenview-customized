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
use crate::lock::lock;
use crate::mcp::session::{
    PINE_ASSISTANT_CLIENT_NAME, RunToolAnswer, RunTools, SessionOptions, pine_assistant_permissions,
};
use crate::mcp::state::McpShared;
use crate::model::copilot::AgentEvent;
use crate::model::mcp::PermissionSet;
use crate::service::llm::backend::{AgentBackend, AgentTurn};
use crate::service::llm::{LlmError, ToolCall, ToolSpec};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// What the CLI is told about its tools, after the prompt the HTTP providers get. That prompt names
/// the tools bare; the CLI lists them under the server's name.
const CLI_TOOLS: &str = "\n\nThe tools named above are provided by the \"degenview\" server. You have \
no other tools: you cannot run commands, read files or browse the web.";

/// The system prompt of a request through the CLI.
pub fn system_prompt(mode: Mode) -> String {
    let mut prompt = prompt::agent_system_prompt(mode);
    prompt.push_str(CLI_TOOLS);
    prompt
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
    })
}

fn first_line(text: &str) -> String {
    text.lines().next().unwrap_or_default().trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pine::syntax::token::Diagnostic;
    use crate::pine_studio::ai::{Assistant, Entry, Notice, Turn};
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
                "compile",
                "profile"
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
        let tools = Arc::new(PineRunTools::new(ToolBox::new(mode, SCRIPT, clean)));
        let mut assistant = Assistant::default();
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
        assistant.finish(finished, &|_| Vec::new());
        assistant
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

    #[test]
    fn stopping_through_the_cli_keeps_the_message_and_says_so() {
        let assistant = through_the_assistant(Mode::Ask, |_, _, _| Err(LlmError::Cancelled));
        assert_eq!(assistant.input, "make it 20");
        assert!(assistant.notice.is_some_and(|notice| !notice.error));
    }
}
