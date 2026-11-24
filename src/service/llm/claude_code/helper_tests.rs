//! The helper agents: the command line, what a helper may use, and how a captured run with one
//! (`subagent_news_scout`) is told.

use super::protocol::{self, Inbound};
use super::translate::{Translator, helper_report};
use super::*;
use crate::service::llm::backend::McpLink;
use serde_json::{Value, json};

const NEWS_SCOUT: &str =
    include_str!("../../../../tests/fixtures/claude_cli/subagent_news_scout.stdout.ndjson");

fn link(allowed: &[&str], read: &[&str]) -> McpLink {
    McpLink {
        url: "http://127.0.0.1:8791/mcp".into(),
        token: "dvmcp_secret".into(),
        allowed_tools: allowed.iter().map(|tool| (*tool).to_owned()).collect(),
        read_tools: read.iter().map(|tool| (*tool).to_owned()).collect(),
    }
}

fn after(args: &[String], flag: &str) -> String {
    let at = args.iter().position(|arg| arg == flag).expect(flag);
    args[at + 1].clone()
}

fn agents_of(args: &[String]) -> serde_json::Map<String, Value> {
    serde_json::from_str::<Value>(&after(args, "--agents"))
        .unwrap()
        .as_object()
        .unwrap()
        .clone()
}

const CHART: [&str; 4] = [
    "degenview_get_candles",
    "degenview_chart_features",
    "degenview_add_drawings",
    "degenview_delete_drawings",
];

#[test]
fn without_helpers_the_command_line_is_what_it_was() {
    let mcp = link(&CHART, &CHART[..2]);
    let off = command_with("sonnet", None, Some(&mcp), true, false);
    assert_eq!(off, command("sonnet", None, Some(&mcp), true));
    assert!(
        !off.iter()
            .any(|arg| arg == "--agents" || arg == "--disallowedTools")
    );
    assert_eq!(after(&off, "--tools"), "WebSearch,WebFetch");
}

#[test]
fn helpers_add_the_agent_tool_the_agents_and_the_rules_that_confine_them() {
    let mcp = link(&CHART, &CHART[..2]);
    let args = command_with("sonnet", None, Some(&mcp), true, true);
    assert_eq!(after(&args, "--tools"), "WebSearch,WebFetch,Agent");
    let allowed = after(&args, "--allowedTools");
    assert!(allowed.contains("Agent(chart-reader)") && allowed.contains("Agent(news-scout)"));
    assert!(!allowed.split(',').any(|rule| rule == "Agent"), "{allowed}");
    let denied = after(&args, "--disallowedTools");
    for built_in in ["general-purpose", "Explore", "Plan", "claude", "web-fetch"] {
        assert!(denied.contains(&format!("Agent({built_in})")), "{built_in}");
    }
    let agents = agents_of(&args);
    assert_eq!(agents.len(), 2);
    for (name, agent) in &agents {
        assert_eq!(agent["model"], "haiku", "{name}");
        assert!(!agent["description"].as_str().unwrap().is_empty());
        assert!(!agent["prompt"].as_str().unwrap().is_empty());
    }
    assert_eq!(
        agents["chart-reader"]["tools"],
        json!([
            "mcp__degenview__degenview_get_candles",
            "mcp__degenview__degenview_chart_features"
        ])
    );
    assert_eq!(
        agents["news-scout"]["tools"],
        json!(["WebSearch", "WebFetch"])
    );
}

#[test]
fn no_helper_gets_a_tool_that_changes_anything_or_one_of_the_clis_own() {
    let mcp = link(&CHART, &CHART[..2]);
    let args = command_with("sonnet", None, Some(&mcp), true, true);
    let allowed_for_main = after(&args, "--allowedTools");
    for (name, agent) in agents_of(&args) {
        for tool in agent["tools"].as_array().unwrap() {
            let tool = tool.as_str().unwrap();
            assert!(
                matches!(tool, "WebSearch" | "WebFetch") || tool.starts_with("mcp__degenview__"),
                "{name}: {tool}"
            );
            for write in [
                "add", "delete", "remove", "update", "set_", "create", "place",
            ] {
                assert!(!tool.contains(write), "{name}: {tool}");
            }
            for builtin in [
                "Bash", "Read", "Edit", "Write", "Agent", "Task", "Glob", "Grep",
            ] {
                assert_ne!(tool, builtin, "{name}");
            }
        }
    }
    // The chart reader's tools are among those the turn offers at all.
    assert!(allowed_for_main.contains("mcp__degenview__degenview_get_candles"));
}

#[test]
fn a_read_tool_the_turn_does_not_offer_is_dropped() {
    let mcp = link(
        &["degenview_get_candles"],
        &["degenview_get_candles", "degenview_other"],
    );
    let args = command_with("sonnet", None, Some(&mcp), false, true);
    assert_eq!(
        agents_of(&args)["chart-reader"]["tools"],
        json!(["mcp__degenview__degenview_get_candles"])
    );
    // Without web tools there is no news scout, and the CLI's tools are the agent tool alone.
    assert_eq!(agents_of(&args).len(), 1);
    assert_eq!(after(&args, "--tools"), "Agent");
}

#[test]
fn a_turn_with_nothing_for_a_helper_to_do_has_none() {
    let none = command_with("sonnet", None, None, false, true);
    assert_eq!(none, command("sonnet", None, None, false));
    let web_only = command_with("sonnet", None, None, true, true);
    assert_eq!(
        agents_of(&web_only).keys().collect::<Vec<_>>(),
        ["news-scout"]
    );
    let empty = link(&["degenview_get_candles"], &[]);
    let args = command_with("sonnet", None, Some(&empty), false, true);
    assert!(!args.iter().any(|arg| arg == "--agents"));
    assert_eq!(after(&args, "--tools"), "");
}

#[test]
fn only_the_helpers_may_be_started_when_the_cli_asks() {
    let allowed = vec![helpers::rule("chart-reader")];
    let ask = |kind: &str| {
        let line = protocol::answer_with(
            "r1",
            &json!({"subtype": "can_use_tool", "tool_name": "Agent", "input": {"subagent_type": kind, "prompt": "x"}}),
            &allowed,
            false,
        );
        serde_json::from_str::<Value>(&line).unwrap()["response"]["response"]["behavior"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    assert_eq!(ask("chart-reader"), "allow");
    assert_eq!(ask("general-purpose"), "deny");
    assert_eq!(ask("news-scout"), "deny");
    assert_eq!(ask(""), "deny");
}

fn play(stdout: &str) -> Vec<AgentEvent> {
    let mut translator = Translator::default();
    let mut events = Vec::new();
    for line in stdout.lines().filter(|line| !line.trim().is_empty()) {
        let message: Inbound = serde_json::from_str(line).expect("a known shape");
        translator.handle(message, &mut |event| {
            if !matches!(event, AgentEvent::Session(_)) {
                events.push(event)
            }
        });
    }
    events
}

#[test]
fn a_captured_helper_run_is_told_as_a_task_with_its_own_calls_nested() {
    let events = play(NEWS_SCOUT);
    assert_eq!(events[0], AgentEvent::Model("claude-sonnet-5-5".to_owned()));
    let start = events
        .iter()
        .find_map(|event| match event {
            AgentEvent::HelperStart {
                call_id,
                agent,
                title,
                task,
            } => Some((call_id.clone(), agent.clone(), title.clone(), task.clone())),
            _ => None,
        })
        .expect("the helper starts");
    let (call_id, agent, title, task) = start;
    assert_eq!(agent, "news-scout");
    assert_eq!(title, "Find recent Bitcoin headline");
    assert!(task.starts_with("Find one recent news headline"));
    // The helper is not also a plain tool row.
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, AgentEvent::ToolStart { name, .. } if name == "Agent"))
    );
    assert!(events.contains(&AgentEvent::HelperModel {
        call_id: call_id.clone(),
        model: "claude-haiku-5-5".to_owned()
    }));
    let nested: Vec<(&str, &str)> = events
        .iter()
        .filter_map(|event| match event {
            AgentEvent::SubToolStart { parent, name, .. } => Some((parent.as_str(), name.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(
        nested,
        [
            (call_id.as_str(), "WebSearch"),
            (call_id.as_str(), "WebSearch")
        ]
    );
    // Each nested call is answered by its own id.
    let nested_ids: Vec<&str> = events
        .iter()
        .filter_map(|event| match event {
            AgentEvent::SubToolStart { call_id, .. } => Some(call_id.as_str()),
            _ => None,
        })
        .collect();
    for id in nested_ids {
        assert!(events.iter().any(|event| matches!(
            event,
            AgentEvent::ToolResult { call_id, error: None, .. } if call_id == id
        )));
    }
    assert!(events.iter().any(|event| matches!(
        event,
        AgentEvent::HelperProgress {
            tokens: 4122,
            tool_uses: 2,
            ..
        }
    )));
    let done = events
        .iter()
        .find_map(|event| match event {
            AgentEvent::HelperDone {
                report,
                tokens,
                tool_uses,
                ..
            } => Some((report.clone(), *tokens, *tool_uses)),
            _ => None,
        })
        .expect("the helper is done");
    assert_eq!((done.1, done.2), (5414, 2));
    assert!(done.0.starts_with("No headline dated"), "{}", done.0);
    // The call's own result is the report without the CLI's frame.
    let answer = events
        .iter()
        .find_map(|event| match event {
            AgentEvent::ToolResult {
                call_id: id,
                preview,
                ..
            } if *id == call_id => Some(preview),
            _ => None,
        })
        .expect("the task is answered");
    assert!(
        !answer.contains("Subagent hand-back") && !answer.contains("agentId"),
        "{answer}"
    );
    assert!(answer.starts_with("No headline dated"));
    // Both models are in the usage of the turn.
    let models: Vec<&str> = events
        .iter()
        .find_map(|event| match event {
            AgentEvent::Usage(usage) => {
                Some(usage.models.iter().map(|m| m.model.as_str()).collect())
            }
            _ => None,
        })
        .expect("usage");
    assert!(models.contains(&"claude-sonnet-5-5") && models.contains(&"claude-haiku-5-5"));
}

#[test]
fn what_a_helper_says_outside_its_tasks_is_not_the_conversation() {
    let events = play(
        &[
            json!({"type": "assistant", "parent_tool_use_id": "toolu_other", "message": {"content": [
                {"type": "tool_use", "id": "toolu_y", "name": "Bash", "input": {}}]}}),
            json!({"type": "system", "subtype": "task_progress", "tool_use_id": "toolu_other",
                "usage": {"total_tokens": 5, "tool_uses": 1}}),
        ]
        .map(|line| line.to_string())
        .join("\n"),
    );
    assert!(events.is_empty(), "{events:?}");
}

#[test]
fn the_frame_around_a_report_is_removed() {
    let framed = "  <tools-used-before-summary>WebSearch</tools-used-before-summary>\n  \n[Subagent hand-back] The text below is the final report. The report follows:\n  line one\n  line two\nagentId: abc\n<usage>subagent_tokens: 5</usage>";
    assert_eq!(helper_report(framed), "line one\nline two");
    assert_eq!(helper_report("plain text"), "plain text");
}

fn workflow_plan(read: &[&str], web: bool) -> helpers::Plan {
    helpers::Plan {
        read_tools: read.iter().map(|tool| (*tool).to_owned()).collect(),
        web,
        workflows: false,
    }
}

#[test]
fn the_command_agents_exist_only_for_a_turn_that_runs_a_command() {
    let plan = workflow_plan(&["mcp__degenview__degenview_get_candles"], true);
    assert_eq!(plan.names(), ["chart-reader", "news-scout"]);
    let on = plan.clone().with_workflows(true);
    assert_eq!(
        on.names(),
        [
            "chart-reader",
            "news-scout",
            "researcher",
            "summariser",
            "advocate",
            "critic"
        ]
    );
    let agents = on.agents().unwrap();
    for name in ["researcher", "summariser", "advocate", "critic"] {
        let agent = &agents[name];
        let tools: Vec<&str> = agent["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool.as_str().unwrap())
            .collect();
        assert_eq!(
            tools,
            [
                "mcp__degenview__degenview_get_candles",
                "WebSearch",
                "WebFetch"
            ],
            "{name}"
        );
        assert!(
            !tools.contains(&"Agent") && !tools.contains(&"Bash"),
            "{name}"
        );
    }
    assert_eq!(agents["researcher"]["model"], "haiku");
    assert_eq!(agents["summariser"]["model"], "sonnet");
    assert!(on.allowed().contains(&"Agent(researcher)".to_owned()));
    assert!(!plan.allowed().contains(&"Agent(researcher)".to_owned()));
    // Nothing to read and no web: no command agent either, so none could inherit every tool.
    assert!(workflow_plan(&[], false).with_workflows(true).is_empty());
    // The built-in agents stay denied with them.
    let args = command_all("haiku", None, None, true, true, false, true);
    assert!(agents_of(&args).contains_key("researcher"));
    assert!(after(&args, "--disallowedTools").contains("Agent(general-purpose)"));
    let plain = command_all("haiku", None, None, true, true, false, false);
    assert!(!agents_of(&plain).contains_key("researcher"));
}

/// A real turn that runs "/best-of-n 2 ...": two researchers on Haiku and one summariser, and
/// nothing else started: `cargo test co_pilot_live_best_of_n -- --ignored --nocapture`.
#[test]
#[ignore = "needs the claude CLI signed in to a subscription"]
fn co_pilot_live_best_of_n() {
    use crate::model::copilot::{AgentEvent, Transcript, commands};
    use crate::service::llm::backend::AgentBackend;
    use std::sync::atomic::AtomicBool;

    let built = commands::build(
        "/best-of-n 2 What is the boiling point of water at sea level in Celsius?",
        commands::Env {
            web: true,
            helpers: true,
        },
    )
    .expect("a command")
    .expect("builds");
    let backend = ClaudeCodeBackend::new(locate::locate(None).expect("claude is installed"))
        .with_web_tools(true)
        .with_helpers(true)
        .with_workflows(true);
    let mut transcript = Transcript::default();
    transcript.push_user_with(&built.visible, Some(built.hidden), 0);
    let mut turn = crate::host::copilot::turn(&transcript, "haiku".into(), None);
    turn.system = crate::host::copilot::with_web(turn.system);
    let mut events = Vec::new();
    backend
        .run_turn(turn, &AtomicBool::new(false), &mut |event| {
            events.push(event)
        })
        .expect("the turn succeeds");
    let started: Vec<String> = events
        .iter()
        .filter_map(|event| match event {
            AgentEvent::HelperStart { agent, .. } => Some(agent.clone()),
            _ => None,
        })
        .collect();
    println!("helpers started: {started:?}");
    let count = |name: &str| started.iter().filter(|agent| *agent == name).count();
    assert_eq!(count("researcher"), 2, "{started:?}");
    assert_eq!(count("summariser"), 1, "{started:?}");
    assert_eq!(started.len(), 3, "{started:?}");
    assert_eq!(events.last(), Some(&AgentEvent::RunFinished));
}
