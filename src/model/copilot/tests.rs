use super::*;
use serde_json::json;

fn run(events: Vec<AgentEvent>) -> Transcript {
    let mut transcript = Transcript::default();
    transcript.push_user("hi", 0);
    for (index, event) in events.into_iter().enumerate() {
        transcript.apply(event, 1000 + index as i64);
    }
    transcript
}

fn start(call_id: &str) -> AgentEvent {
    AgentEvent::ToolStart {
        call_id: call_id.to_owned(),
        name: "read".to_owned(),
        input: json!({ "query": call_id }),
    }
}

fn result(call_id: &str, preview: &str, error: Option<&str>) -> AgentEvent {
    AgentEvent::ToolResult {
        call_id: call_id.to_owned(),
        preview: preview.to_owned(),
        error: error.map(str::to_owned),
    }
}

fn assistant(transcript: &Transcript) -> &Message {
    transcript.messages().last().expect("a message")
}

fn tool_states(message: &Message) -> Vec<ToolState> {
    message
        .parts
        .iter()
        .filter_map(|part| match part {
            Part::Tool { state, .. } => Some(state.clone()),
            _ => None,
        })
        .collect()
}

fn helper_start(call_id: &str) -> AgentEvent {
    AgentEvent::HelperStart {
        call_id: call_id.to_owned(),
        agent: "chart-reader".to_owned(),
        title: "Last 50 candles".to_owned(),
        task: "Fetch the last 50 candles".to_owned(),
    }
}

fn nested(parent: &str, call_id: &str) -> AgentEvent {
    AgentEvent::SubToolStart {
        parent: parent.to_owned(),
        call_id: call_id.to_owned(),
        name: "degenview_get_candles".to_owned(),
        input: json!({ "count": 50 }),
    }
}

fn helper(message: &Message) -> &Part {
    message
        .parts
        .iter()
        .find(|part| matches!(part, Part::Helper { .. }))
        .expect("a helper")
}

#[test]
fn a_helper_runs_works_and_reports() {
    let transcript = run(vec![
        AgentEvent::RunStarted,
        AgentEvent::Model("claude-sonnet-5-5".into()),
        helper_start("h1"),
        AgentEvent::HelperModel {
            call_id: "h1".into(),
            model: "claude-haiku-5-5".into(),
        },
        nested("h1", "c1"),
        result("c1", "50 bars", None),
        AgentEvent::HelperProgress {
            call_id: "h1".into(),
            tokens: 900,
            tool_uses: 1,
        },
        AgentEvent::HelperDone {
            call_id: "h1".into(),
            report: "Closes 61k to 64k".into(),
            tokens: 1200,
            tool_uses: 1,
        },
        result("h1", "Closes 61k to 64k", None),
        AgentEvent::TextDelta("Done".into()),
        AgentEvent::RunFinished,
    ]);
    let message = assistant(&transcript);
    assert_eq!(message.model.as_deref(), Some("claude-sonnet-5-5"));
    let Part::Helper {
        agent,
        model,
        state,
        report,
        tokens,
        tool_uses,
        started_ms,
        ended_ms,
        ..
    } = helper(message)
    else {
        unreachable!()
    };
    assert_eq!(agent, "chart-reader");
    assert_eq!(model.as_deref(), Some("claude-haiku-5-5"));
    assert!(matches!(state, ToolState::Completed { .. }));
    assert_eq!(report, "Closes 61k to 64k");
    assert_eq!((*tokens, *tool_uses), (1200, 1));
    assert!(ended_ms.unwrap() > *started_ms);
    // The nested call is its own part, tied to the helper, and settled by its own id.
    let calls: Vec<_> = message
        .parts
        .iter()
        .filter_map(|part| match part {
            Part::Tool { parent, state, .. } => Some((parent.clone(), state.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0.as_deref(), Some("h1"));
    assert!(matches!(calls[0].1, ToolState::Completed { .. }));
    // Helpers and their calls are working; the reply starts after them.
    assert_eq!(message.answer().len(), 1);
}

#[test]
fn a_helper_that_fails_or_is_stopped_ends_as_such_with_its_calls() {
    let failed = run(vec![
        AgentEvent::RunStarted,
        helper_start("h1"),
        nested("h1", "c1"),
        result("h1", "", Some("The helper failed")),
        AgentEvent::RunFinished,
    ]);
    let message = assistant(&failed);
    assert!(matches!(
        helper(message),
        Part::Helper { state: ToolState::Failed { error }, .. } if error == "The helper failed"
    ));
    // The call it was making was cut short with the run.
    assert_eq!(tool_states(message), [ToolState::Cancelled]);

    let mut stopped = run(vec![
        AgentEvent::RunStarted,
        helper_start("h2"),
        nested("h2", "c2"),
    ]);
    stopped.finish_cancelled(5000);
    let message = assistant(&stopped);
    assert!(matches!(
        helper(message),
        Part::Helper {
            state: ToolState::Cancelled,
            ended_ms: Some(5000),
            ..
        }
    ));
    assert_eq!(tool_states(message), [ToolState::Cancelled]);
}

#[test]
fn a_helper_part_survives_saving_and_an_old_tool_part_still_reads() {
    let transcript = run(vec![
        AgentEvent::RunStarted,
        helper_start("h1"),
        nested("h1", "c1"),
    ]);
    let json = serde_json::to_string(assistant(&transcript)).unwrap();
    let back: Message = serde_json::from_str(&json).unwrap();
    assert_eq!(&back, assistant(&transcript));
    // A tool part saved before helpers existed has no parent, and a message no model.
    let old = r#"{"id":1,"role":"Assistant","parts":[{"Tool":{"id":2,"call_id":"c","name":"n","input":null,"state":"Running"}}],"created_ms":0,"completed_ms":null,"status":"Running"}"#;
    let message: Message = serde_json::from_str(old).unwrap();
    assert!(matches!(&message.parts[0], Part::Tool { parent: None, .. }));
    assert_eq!(message.model, None);
}

#[test]
fn a_model_reads_with_its_version() {
    assert_eq!(model_title("claude-haiku-5-5"), "Haiku 5.5");
    assert_eq!(model_title("claude-sonnet-5-5[1m]"), "Sonnet 5.5");
    assert_eq!(model_title("claude-3-5-sonnet-20241022"), "Sonnet 3.5");
    assert_eq!(model_title("opus"), "Opus");
    assert_eq!(model_title(""), "Claude");
}

#[test]
fn text_streams_into_one_part() {
    let transcript = run(vec![
        AgentEvent::RunStarted,
        AgentEvent::TextStart,
        AgentEvent::TextDelta("Hel".into()),
        AgentEvent::TextDelta("lo".into()),
        AgentEvent::TextEnd,
        AgentEvent::RunFinished,
    ]);
    let message = assistant(&transcript);
    assert_eq!(message.text(), "Hello");
    assert_eq!(message.parts.len(), 1);
    assert_eq!(message.status, Status::Done);
    assert!(message.completed_ms.is_some());
    assert!(!transcript.is_running());
}

#[test]
fn a_delta_without_a_start_opens_a_part() {
    let transcript = run(vec![
        AgentEvent::RunStarted,
        AgentEvent::TextDelta("a".into()),
        AgentEvent::ReasoningDelta("b".into()),
        AgentEvent::TextDelta("c".into()),
    ]);
    assert_eq!(assistant(&transcript).parts.len(), 3);
}

#[test]
fn results_pair_by_call_id_not_by_position() {
    let transcript = run(vec![
        AgentEvent::RunStarted,
        start("a"),
        start("b"),
        result("b", "second", None),
        result("a", "first", Some("boom")),
    ]);
    assert_eq!(
        tool_states(assistant(&transcript)),
        vec![
            ToolState::Failed {
                error: "boom".into()
            },
            ToolState::Completed {
                preview: "second".into()
            },
        ]
    );
}

#[test]
fn a_result_for_an_unknown_call_or_a_second_result_changes_nothing() {
    let transcript = run(vec![
        AgentEvent::RunStarted,
        start("a"),
        result("a", "one", None),
        result("a", "two", None),
        result("zzz", "x", None),
    ]);
    assert_eq!(
        tool_states(assistant(&transcript)),
        vec![ToolState::Completed {
            preview: "one".into()
        }]
    );
}

#[test]
fn a_preview_is_cut_to_the_limit() {
    let long = "x".repeat(PREVIEW_LIMIT + 50);
    let transcript = run(vec![
        AgentEvent::RunStarted,
        start("a"),
        result("a", &long, None),
    ]);
    let ToolState::Completed { preview } = &tool_states(assistant(&transcript))[0] else {
        panic!("completed");
    };
    assert_eq!(preview.chars().count(), PREVIEW_LIMIT);
}

#[test]
fn stopping_cancels_running_tools_and_is_not_an_error() {
    let mut transcript = run(vec![
        AgentEvent::RunStarted,
        AgentEvent::ReasoningStart,
        AgentEvent::ReasoningDelta("hm".into()),
        start("a"),
        result("a", "ok", None),
        start("b"),
        AgentEvent::TextDelta("partial".into()),
    ]);
    transcript.finish_cancelled(5000);
    let message = assistant(&transcript);
    assert_eq!(message.status, Status::Stopped);
    assert_eq!(message.completed_ms, Some(5000));
    assert_eq!(
        tool_states(message),
        vec![
            ToolState::Completed {
                preview: "ok".into()
            },
            ToolState::Cancelled
        ]
    );
    assert_eq!(message.text(), "partial");
    // Late events from the stopped run go nowhere.
    transcript.apply(AgentEvent::TextDelta("late".into()), 6000);
    assert_eq!(assistant(&transcript).text(), "partial");
}

#[test]
fn a_call_waiting_for_the_user_is_neither_failed_nor_cancelled_when_the_run_ends() {
    let transcript = run(vec![
        AgentEvent::RunStarted,
        start("a"),
        AgentEvent::ToolAwaitsApproval {
            call_id: "a".into(),
        },
        AgentEvent::TextDelta("Approve it in DegenView.".into()),
        AgentEvent::RunFinished,
    ]);
    assert_eq!(
        tool_states(assistant(&transcript)),
        vec![ToolState::AwaitingApproval]
    );
    assert_eq!(assistant(&transcript).status, Status::Done);
}

#[test]
fn stopping_with_nothing_running_changes_nothing() {
    let mut transcript = Transcript::default();
    transcript.push_user("hi", 0);
    let before = transcript.messages().to_vec();
    transcript.finish_cancelled(10);
    assert_eq!(transcript.messages(), before.as_slice());
}

#[test]
fn an_error_fails_the_message_and_its_running_tools() {
    let transcript = run(vec![
        AgentEvent::RunStarted,
        start("a"),
        AgentEvent::RunError {
            message: "no network".into(),
        },
    ]);
    let message = assistant(&transcript);
    assert_eq!(message.status, Status::Failed("no network".into()));
    assert!(matches!(tool_states(message)[0], ToolState::Failed { .. }));
}

#[test]
fn events_before_a_run_starts_are_ignored() {
    let transcript = run(vec![AgentEvent::TextDelta("x".into())]);
    assert_eq!(transcript.messages().len(), 1);
}

#[test]
fn the_answer_is_the_text_after_the_last_piece_of_work() {
    let transcript = run(vec![
        AgentEvent::RunStarted,
        AgentEvent::TextDelta("Let me look.".into()),
        AgentEvent::TextEnd,
        AgentEvent::ReasoningDelta("think".into()),
        start("a"),
        result("a", "ok", None),
        AgentEvent::TextDelta("Done.".into()),
        AgentEvent::RunFinished,
    ]);
    let message = assistant(&transcript);
    assert_eq!(message.trace().len(), 3);
    assert_eq!(message.answer().len(), 1);
    assert!(matches!(&message.answer()[0], Part::Text { text, .. } if text == "Done."));
}

#[test]
fn a_reply_without_work_has_no_trace() {
    let transcript = run(vec![
        AgentEvent::RunStarted,
        AgentEvent::TextDelta("Hi".into()),
        AgentEvent::RunFinished,
    ]);
    assert!(assistant(&transcript).trace().is_empty());
}

#[test]
fn worked_time_runs_until_the_end() {
    let transcript = run(vec![AgentEvent::RunStarted]);
    let message = assistant(&transcript);
    assert_eq!(message.worked_ms(4000), 3000);
    let finished = run(vec![AgentEvent::RunStarted, AgentEvent::RunFinished]);
    assert_eq!(assistant(&finished).worked_ms(99_000), 1);
}

#[test]
fn thinking_hint_follows_the_reasoning() {
    let started = run(vec![AgentEvent::RunStarted]);
    assert_eq!(
        assistant(&started).thinking_hint().as_deref(),
        Some("Thinking")
    );
    let reasoning = run(vec![
        AgentEvent::RunStarted,
        AgentEvent::ReasoningDelta("## Plan\n\nFirst, **check**   the\ntrend.".into()),
    ]);
    assert_eq!(
        assistant(&reasoning).thinking_hint().as_deref(),
        Some("First, check the trend.")
    );
    let working = run(vec![AgentEvent::RunStarted, start("a")]);
    assert_eq!(assistant(&working).thinking_hint(), None);
    let done = run(vec![AgentEvent::RunStarted, AgentEvent::RunFinished]);
    assert_eq!(assistant(&done).thinking_hint(), None);
}

#[test]
fn retracting_takes_back_the_last_exchange() {
    let mut transcript = run(vec![
        AgentEvent::RunStarted,
        AgentEvent::RunError {
            message: "x".into(),
        },
    ]);
    assert_eq!(transcript.retract_last_turn().as_deref(), Some("hi"));
    assert!(transcript.is_empty());
    let mut running = run(vec![AgentEvent::RunStarted]);
    assert_eq!(running.retract_last_turn(), None);
}

#[test]
fn part_ids_are_unique() {
    let transcript = run(vec![
        AgentEvent::RunStarted,
        AgentEvent::TextDelta("a".into()),
        start("a"),
        AgentEvent::TextDelta("b".into()),
    ]);
    let mut ids: Vec<u64> = transcript
        .messages()
        .iter()
        .flat_map(|message| message.parts.iter())
        .map(|part| match part {
            Part::Text { id, .. }
            | Part::Reasoning { id, .. }
            | Part::Tool { id, .. }
            | Part::Helper { id, .. }
            | Part::Compaction { id, .. }
            | Part::Ask { id, .. }
            | Part::Image { id, .. } => *id,
        })
        .collect();
    let count = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), count);
}

#[test]
fn a_hidden_part_is_not_in_the_text_of_the_message() {
    let mut transcript = Transcript::default();
    transcript.push_user_with("Explain this range", Some("secret facts".to_owned()), 1);
    let message = &transcript.messages()[0];
    assert_eq!(message.text(), "Explain this range");
    assert_eq!(message.hidden.as_deref(), Some("secret facts"));
    assert!(
        message
            .parts
            .iter()
            .all(|part| !format!("{part:?}").contains("secret"))
    );
    assert_eq!(
        transcript.last_user_hidden().as_deref(),
        Some("secret facts")
    );
}

#[test]
fn retracting_leaves_the_hidden_part_to_be_read_before() {
    let mut transcript = Transcript::default();
    transcript.push_user_with("Explain", Some("facts".to_owned()), 1);
    let hidden = transcript.last_user_hidden();
    assert_eq!(transcript.retract_last_turn().as_deref(), Some("Explain"));
    assert_eq!(hidden.as_deref(), Some("facts"));
    assert_eq!(transcript.last_user_hidden(), None);
}

#[test]
fn steps_are_the_last_lines_and_the_tools_of_the_running_reply() {
    let mut transcript = Transcript::default();
    transcript.push_user("q", 1);
    assert!(transcript.steps(3).is_empty(), "no reply yet");
    transcript.apply(AgentEvent::RunStarted, 2);
    assert!(transcript.steps(3).is_empty(), "nothing said yet");
    transcript.apply(AgentEvent::TextStart, 2);
    transcript.apply(
        AgentEvent::TextDelta("First line\nSecond line\n\n".to_owned()),
        2,
    );
    transcript.apply(AgentEvent::TextEnd, 2);
    transcript.apply(start("a"), 2);
    transcript.apply(nested("a", "inner"), 2);
    transcript.apply(start("b"), 2);
    transcript.apply(AgentEvent::TextStart, 3);
    transcript.apply(AgentEvent::TextDelta("Last words".to_owned()), 3);
    assert_eq!(
        transcript.steps(3),
        vec![
            Step::Used("read".to_owned()),
            Step::Used("read".to_owned()),
            Step::Said("Last words".to_owned()),
        ]
    );
    assert_eq!(
        transcript.steps(1),
        vec![Step::Said("Last words".to_owned())]
    );
    transcript.apply(AgentEvent::RunFinished, 4);
    assert!(
        transcript.steps(3).is_empty(),
        "a finished reply has no progress"
    );
}
