//! The model asking the user (AskUserQuestion): how the request is read, how the answer is
//! written, and what the command line says. The capture is a real run on Haiku.

use super::protocol::{self, Inbound};
use super::translate::Translator;
use super::*;
use crate::model::copilot::question::Answer;
use serde_json::{Value, json};

const CAPTURE: &str =
    include_str!("../../../../tests/fixtures/claude_cli/ask_user_question.stdout.ndjson");
const WRITTEN: &str =
    include_str!("../../../../tests/fixtures/claude_cli/ask_user_question.stdin.ndjson");

/// The CLI's permission question for the tool, as captured: its id and body.
fn captured() -> (String, Value) {
    CAPTURE
        .lines()
        .filter_map(|line| serde_json::from_str::<Inbound>(line).ok())
        .find_map(|message| match message {
            Inbound::ControlRequest {
                request_id,
                request,
            } if protocol::asked(&request).is_some() => Some((request_id, request)),
            _ => None,
        })
        .expect("the capture has the question")
}

fn after(args: &[String], flag: &str) -> Option<String> {
    let at = args.iter().position(|arg| arg == flag)?;
    Some(args[at + 1].clone())
}

#[test]
fn the_captured_question_is_read_with_its_header_and_options() {
    let (_, request) = captured();
    let questions = protocol::asked(&request).unwrap();
    assert_eq!(questions.len(), 1);
    assert_eq!(questions[0].question, "Which timeframe should I chart?");
    assert_eq!(questions[0].header, "Frame");
    assert!(!questions[0].multi_select);
    let labels: Vec<&str> = questions[0]
        .options
        .iter()
        .map(|option| option.label.as_str())
        .collect();
    assert_eq!(labels, ["Daily", "Weekly"]);
    assert_eq!(questions[0].options[1].description, "Chart data by week");
}

#[test]
fn the_answer_is_the_captured_input_plus_the_chosen_label_under_the_question() {
    let (request_id, request) = captured();
    let questions = protocol::asked(&request).unwrap();
    let reply = Reply::Answered(vec![Answer {
        question: questions[0].question.clone(),
        value: "Weekly".to_owned(),
    }]);
    let line: Value =
        serde_json::from_str(&protocol::answer_questions(&request_id, &request, &reply)).unwrap();
    // What the host wrote in the capture, which the CLI accepted and told the model about.
    let written: Value = WRITTEN
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|line| line["type"] == "control_response")
        .unwrap();
    assert_eq!(
        line["response"]["response"], written["response"]["response"],
        "the same updatedInput"
    );
    assert_eq!(line["response"]["request_id"], json!(request_id));
    assert_eq!(
        line["response"]["response"]["updatedInput"]["answers"]["Which timeframe should I chart?"],
        "Weekly"
    );
}

#[test]
fn several_chosen_labels_are_one_comma_joined_answer_and_skipping_is_a_deny() {
    let (request_id, request) = captured();
    let many = Reply::Answered(vec![Answer {
        question: "Which timeframe should I chart?".to_owned(),
        value: "Daily, Weekly".to_owned(),
    }]);
    let line: Value =
        serde_json::from_str(&protocol::answer_questions(&request_id, &request, &many)).unwrap();
    assert_eq!(
        line["response"]["response"]["updatedInput"]["answers"]["Which timeframe should I chart?"],
        "Daily, Weekly"
    );
    let skipped: Value = serde_json::from_str(&protocol::answer_questions(
        &request_id,
        &request,
        &Reply::Skipped,
    ))
    .unwrap();
    assert_eq!(skipped["response"]["response"]["behavior"], "deny");
    assert!(
        skipped["response"]["response"]["message"]
            .as_str()
            .unwrap()
            .contains("skipped these questions")
    );
}

#[test]
fn only_the_ask_tool_with_something_to_ask_is_a_question() {
    let other = json!({"subtype": "can_use_tool", "tool_name": "Bash", "input": {"questions": [{"question": "q"}]}});
    assert!(protocol::asked(&other).is_none());
    let empty = json!({"subtype": "can_use_tool", "tool_name": "AskUserQuestion", "input": {"questions": []}});
    assert!(protocol::asked(&empty).is_none());
    let blank = json!({"subtype": "can_use_tool", "tool_name": "AskUserQuestion", "input": {"questions": [{"question": "  "}]}});
    assert!(protocol::asked(&blank).is_none());
}

#[test]
fn at_most_four_questions_of_four_options_are_asked() {
    let option = |n: usize| json!({"label": format!("o{n}"), "description": "d"});
    let question = |n: usize| json!({"question": format!("q{n}?"), "header": "h", "options": (0..6).map(option).collect::<Vec<_>>(), "multiSelect": true});
    let request = json!({"subtype": "can_use_tool", "tool_name": "AskUserQuestion",
        "input": {"questions": (0..6).map(question).collect::<Vec<_>>()}});
    let questions = protocol::asked(&request).unwrap();
    assert_eq!(questions.len(), 4);
    assert!(
        questions
            .iter()
            .all(|q| q.options.len() == 4 && q.multi_select)
    );
}

#[test]
fn without_a_place_for_answers_the_tool_is_refused_like_any_other() {
    let (request_id, request) = captured();
    let line: Value =
        serde_json::from_str(&protocol::answer_with(&request_id, &request, &[], true)).unwrap();
    assert_eq!(line["response"]["response"]["behavior"], "deny");
}

#[test]
fn the_question_has_its_own_card_so_the_tool_call_and_its_result_are_not_shown() {
    let mut translator = Translator::default();
    let mut events = Vec::new();
    for line in CAPTURE.lines().filter(|line| !line.trim().is_empty()) {
        let message: Inbound = serde_json::from_str(line).expect("a known shape");
        translator.handle(message, &mut |event| events.push(event));
    }
    assert!(
        !events.iter().any(|event| matches!(
            event,
            AgentEvent::ToolStart { .. } | AgentEvent::ToolResult { .. }
        )),
        "{events:?}"
    );
    let said: String = events
        .iter()
        .filter_map(|event| match event {
            AgentEvent::TextDelta(text) => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(said, "You chose Weekly for the chart timeframe.");
}

#[test]
fn the_tool_is_enabled_only_for_a_turn_that_can_ask_and_never_allowed_outright() {
    let on = command_all("haiku", None, None, false, false, true, false);
    assert_eq!(after(&on, "--tools").as_deref(), Some("AskUserQuestion"));
    assert_eq!(after(&on, "--allowedTools"), None);
    let off = command_all("haiku", None, None, false, false, false, false);
    assert_eq!(after(&off, "--tools").as_deref(), Some(""));
    let with_web = command_all("haiku", None, None, true, true, true, false);
    assert_eq!(
        after(&with_web, "--tools").as_deref(),
        Some("WebSearch,WebFetch,Agent,AskUserQuestion")
    );
    assert!(
        !after(&with_web, "--allowedTools")
            .unwrap()
            .contains("AskUserQuestion")
    );
}

/// Asks the model to question the user and answers for them, on the signed-in CLI:
/// §cargo test claude_code_live_ask_question -- --ignored§.
#[test]
#[ignore = "needs the claude CLI signed in to a subscription"]
fn claude_code_live_ask_question() {
    let replies = Replies::default();
    let backend = ClaudeCodeBackend::new(locate::locate(None).expect("claude is installed"))
        .with_replies(Some(replies.clone()));
    let turn = AgentTurn {
        model: "haiku".into(),
        system: "Use the AskUserQuestion tool when asked to.".into(),
        messages: vec![crate::service::llm::ChatMessage::user(
            "Use the AskUserQuestion tool to ask me which timeframe to chart: header Frame, options \
             Daily and Weekly. Then say what I chose in one short sentence.",
        )],
        mcp: None,
        resume: None,
    };
    let mut events = Vec::new();
    backend
        .run_turn(
            turn,
            &std::sync::atomic::AtomicBool::new(false),
            &mut |event| {
                if let AgentEvent::Ask {
                    request_id,
                    questions,
                } = &event
                {
                    replies.give(
                        request_id,
                        Reply::Answered(vec![Answer {
                            question: questions[0].question.clone(),
                            value: "Weekly".to_owned(),
                        }]),
                    );
                }
                events.push(event);
            },
        )
        .expect("the turn succeeds");
    assert!(
        events
            .iter()
            .any(|event| matches!(event, AgentEvent::Ask { .. }))
    );
    let said: String = events
        .iter()
        .filter_map(|event| match event {
            AgentEvent::TextDelta(text) => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(said.contains("Weekly"), "{said}");
}
