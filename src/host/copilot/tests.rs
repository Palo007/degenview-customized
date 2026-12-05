use super::*;
use crate::mcp::session::SessionOptions;
use crate::model::copilot::question::Answer;
use crate::model::copilot::{Question, Reply, Status, ToolState};
use crate::service::llm::backend::Replies;
use crate::service::llm::backend::scripted::ScriptedBackend;
use std::time::{Duration, Instant};

fn sample_turn() -> AgentTurn {
    AgentTurn {
        model: "m".into(),
        system: String::new(),
        messages: vec![ChatMessage::user("hi")],
        mcp: None,
        resume: None,
    }
}

fn start(backend: impl AgentBackend + 'static) -> (Run, Transcript) {
    let mut transcript = Transcript::default();
    transcript.push_user("hi", 0);
    let run = Run::start(
        &egui::Context::default(),
        Box::new(backend),
        sample_turn(),
        None,
    )
    .expect("starts");
    (run, transcript)
}

/// Polls until the run ends or a second passes.
fn finish(run: &mut Run, transcript: &mut Transcript) -> Option<Ended> {
    let until = Instant::now() + Duration::from_secs(5);
    while Instant::now() < until {
        if let Some(ended) = run.poll(transcript, 100) {
            return Some(ended);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    None
}

struct Failing(LlmError);

impl AgentBackend for Failing {
    fn run_turn(
        &self,
        _: AgentTurn,
        _: &AtomicBool,
        emit: &mut dyn FnMut(AgentEvent),
    ) -> Result<(), LlmError> {
        emit(AgentEvent::RunStarted);
        Err(self.0.clone())
    }
}

/// Says a word, then waits to be stopped, and records that it was.
struct Stalled(Arc<AtomicBool>);

impl AgentBackend for Stalled {
    fn run_turn(
        &self,
        _: AgentTurn,
        cancel: &AtomicBool,
        emit: &mut dyn FnMut(AgentEvent),
    ) -> Result<(), LlmError> {
        emit(AgentEvent::RunStarted);
        emit(AgentEvent::TextDelta("partial".into()));
        while !cancel.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(5));
        }
        self.0.store(true, Ordering::Relaxed);
        Err(LlmError::Cancelled)
    }
}

struct Panicking;

impl AgentBackend for Panicking {
    fn run_turn(
        &self,
        _: AgentTurn,
        _: &AtomicBool,
        _: &mut dyn FnMut(AgentEvent),
    ) -> Result<(), LlmError> {
        panic!("backend panicked on purpose");
    }
}

/// Asks the user one question and says what the answer was, as the Claude Code backend does.
struct Asking(Replies);

impl AgentBackend for Asking {
    fn run_turn(
        &self,
        _: AgentTurn,
        cancel: &AtomicBool,
        emit: &mut dyn FnMut(AgentEvent),
    ) -> Result<(), LlmError> {
        emit(AgentEvent::RunStarted);
        emit(AgentEvent::Ask {
            request_id: "r1".into(),
            questions: vec![Question {
                question: "Which timeframe?".into(),
                header: "Frame".into(),
                options: Vec::new(),
                multi_select: false,
            }],
        });
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(LlmError::Cancelled);
            }
            match self.0.take("r1") {
                Some(Reply::Answered(answers)) => {
                    emit(AgentEvent::TextDelta(answers[0].value.clone()));
                    return Ok(());
                }
                Some(Reply::Skipped) => {
                    emit(AgentEvent::TextDelta("skipped".into()));
                    return Ok(());
                }
                None => std::thread::sleep(Duration::from_millis(5)),
            }
        }
    }
}

fn wait_for_the_question(run: &mut Run, transcript: &mut Transcript) {
    let until = Instant::now() + Duration::from_secs(5);
    while Instant::now() < until
        && !transcript
            .messages()
            .iter()
            .flat_map(|message| &message.parts)
            .any(|part| matches!(part, Part::Ask { .. }))
    {
        run.poll(transcript, 10);
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn start_asking() -> (Run, Transcript) {
    let replies = Replies::default();
    let (run, transcript) = start(Asking(replies.clone()));
    (run.with_replies(replies), transcript)
}

#[test]
fn a_question_waits_for_the_answer_and_the_run_goes_on_with_it() {
    let (mut run, mut transcript) = start_asking();
    wait_for_the_question(&mut run, &mut transcript);
    assert!(transcript.is_running());
    run.answer(
        &mut transcript,
        "r1",
        Reply::Answered(vec![Answer {
            question: "Which timeframe?".into(),
            value: "Weekly".into(),
        }]),
    );
    assert_eq!(finish(&mut run, &mut transcript), Some(Ended::Finished));
    let message = transcript.messages().last().unwrap();
    assert_eq!(message.text(), "Weekly");
    assert!(message.parts.iter().any(|part| matches!(
        part,
        Part::Ask {
            reply: Some(Reply::Answered(_)),
            ..
        }
    )));
}

#[test]
fn an_answer_to_a_question_nobody_asked_goes_nowhere() {
    let (mut run, mut transcript) = start_asking();
    wait_for_the_question(&mut run, &mut transcript);
    run.answer(&mut transcript, "other", Reply::Skipped);
    assert!(transcript.is_running(), "still waiting for r1");
    run.answer(&mut transcript, "r1", Reply::Skipped);
    assert_eq!(finish(&mut run, &mut transcript), Some(Ended::Finished));
    assert_eq!(transcript.messages().last().unwrap().text(), "skipped");
}

#[test]
fn stopping_a_waiting_run_skips_the_question_and_ends_the_message() {
    let (mut run, mut transcript) = start_asking();
    wait_for_the_question(&mut run, &mut transcript);
    run.stop(&mut transcript, 99);
    let message = transcript.messages().last().unwrap();
    assert_eq!(message.status, Status::Stopped);
    assert!(message.parts.iter().any(|part| matches!(
        part,
        Part::Ask {
            reply: Some(Reply::Skipped),
            ..
        }
    )));
}

#[test]
fn a_scripted_run_fills_the_transcript() {
    let (mut run, mut transcript) = start(ScriptedBackend);
    assert_eq!(finish(&mut run, &mut transcript), Some(Ended::Finished));
    let message = transcript.messages().last().expect("assistant");
    assert_eq!(message.status, Status::Done);
    let states: Vec<_> = message
        .parts
        .iter()
        .filter_map(|part| match part {
            Part::Tool { state, .. } => Some(state.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(states.len(), 2);
    assert!(
        states
            .iter()
            .all(|state| matches!(state, ToolState::Completed { .. }))
    );
    assert!(message.text().contains("moderately bullish"));
}

#[test]
fn a_failure_fails_the_message_and_reports_it() {
    let (mut run, mut transcript) = start(Failing(LlmError::auth("bad key")));
    let Some(Ended::Failed(report)) = finish(&mut run, &mut transcript) else {
        panic!("failed");
    };
    assert_eq!(
        transcript.messages().last().unwrap().status,
        Status::Failed(report.headline)
    );
}

#[test]
fn stopping_ends_the_message_at_once_and_the_worker_follows() {
    let exited = Arc::new(AtomicBool::new(false));
    let (mut run, mut transcript) = start(Stalled(exited.clone()));
    let until = Instant::now() + Duration::from_secs(5);
    while !(transcript.is_running()
        && transcript
            .messages()
            .last()
            .is_some_and(|m| m.text() == "partial"))
        && Instant::now() < until
    {
        run.poll(&mut transcript, 50);
        std::thread::sleep(Duration::from_millis(5));
    }
    run.stop(&mut transcript, 60);
    let message = transcript.messages().last().unwrap();
    assert_eq!(message.status, Status::Stopped);
    assert_eq!(message.text(), "partial");
    while !exited.load(Ordering::Relaxed) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(exited.load(Ordering::Relaxed), "the worker saw the flag");
}

#[test]
fn dropping_a_run_stops_its_worker() {
    let exited = Arc::new(AtomicBool::new(false));
    let (run, _) = start(Stalled(exited.clone()));
    drop(run);
    let until = Instant::now() + Duration::from_secs(5);
    while !exited.load(Ordering::Relaxed) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(exited.load(Ordering::Relaxed));
}

#[test]
fn a_missing_or_signed_out_claude_code_ends_the_run_as_a_setup_problem() {
    for error in [LlmError::NotInstalled, LlmError::SignedOut] {
        let (mut run, mut transcript) = start(Failing(error));
        let Some(Ended::SetUp(report)) = finish(&mut run, &mut transcript) else {
            panic!("a setup problem");
        };
        assert_eq!(
            transcript.messages().last().unwrap().status,
            Status::Failed(report.headline)
        );
    }
}

#[test]
fn a_worker_that_dies_is_reported() {
    let (mut run, mut transcript) = start(Panicking);
    let Some(Ended::Failed(report)) = finish(&mut run, &mut transcript) else {
        panic!("failed");
    };
    assert_eq!(report.headline, "The assistant stopped unexpectedly.");
}

#[test]
fn the_model_reads_what_was_said_and_nothing_of_the_work() {
    let mut transcript = Transcript::default();
    transcript.push_user("one", 0);
    for event in crate::service::llm::backend::scripted::events() {
        transcript.apply(event, 1);
    }
    transcript.push_user("two", 2);
    transcript.apply(AgentEvent::RunStarted, 3);
    transcript.apply(
        AgentEvent::RunError {
            message: "x".into(),
        },
        4,
    );
    transcript.push_user("three", 5);
    let messages = chat_messages(&transcript);
    let roles: Vec<_> = messages.iter().map(|message| message.role).collect();
    use crate::service::llm::Role::{Assistant, User};
    assert_eq!(roles, vec![User, Assistant, User]);
    assert!(messages[1].content.starts_with("Momentum is"));
    assert_eq!(messages[2].content, "two\n\nthree");
    assert_eq!(turn(&transcript, "m".into(), None).messages.len(), 3);
}

// MARK: Chart tools

fn serving(port: u16, loopback: bool) -> Arc<McpShared> {
    let shared = McpShared::new();
    shared.set_status(crate::mcp::state::McpStatus::Running { port });
    shared.set_bind_loopback(loopback);
    shared
}

#[test]
fn the_tools_of_a_run_point_at_this_machine_and_end_with_the_run() {
    let shared = serving(4242, true);
    let tools = tools::connect(
        &shared,
        SessionOptions::default(),
        &AtomicBool::new(false),
        &|| {},
    )
    .unwrap();
    assert_eq!(tools.link.url, "http://127.0.0.1:4242/mcp");
    assert!(tools.link.token.starts_with("dvmcp_"));
    for name in [
        "degenview_get_candles",
        "degenview_chart_features",
        "degenview_elliott_check",
    ] {
        assert!(
            tools.link.allowed_tools.contains(&name.to_owned()),
            "{name}"
        );
    }
    assert!(
        !tools
            .link
            .allowed_tools
            .contains(&"degenview_place_paper_order".to_owned())
    );
    // The token works while the run lives, from this machine only, and not afterwards.
    let local = crate::model::mcp::Peer::from_ip(std::net::IpAddr::from([127, 0, 0, 1]));
    assert!(
        shared
            .authenticate_from(&tools.link.token, Some(local))
            .is_some()
    );
    let token = tools.link.token.clone();
    drop(tools);
    assert_eq!(shared.session_count(), 0);
    assert!(shared.authenticate_from(&token, Some(local)).is_none());
}

#[test]
fn a_server_on_a_network_interface_is_a_clear_error_and_leaves_no_credential() {
    let shared = serving(4242, false);
    let Err(LlmError::Config(message)) = tools::connect(
        &shared,
        SessionOptions::default(),
        &AtomicBool::new(false),
        &|| {},
    ) else {
        panic!("expected a configuration error");
    };
    assert!(message.contains("Remote connections"), "{message}");
    assert_eq!(shared.session_count(), 0);
}

#[test]
fn a_failed_server_and_a_stopped_run_end_the_wait() {
    let shared = McpShared::new();
    shared.set_status(crate::mcp::state::McpStatus::Failed("port taken".into()));
    assert!(matches!(
        tools::connect(&shared, SessionOptions::default(), &AtomicBool::new(false), &|| {}),
        Err(LlmError::Config(message)) if message.contains("port taken")
    ));
    let waiting = McpShared::new();
    assert_eq!(
        tools::connect(
            &waiting,
            SessionOptions::default(),
            &AtomicBool::new(true),
            &|| {}
        )
        .err(),
        Some(LlmError::Cancelled)
    );
    assert_eq!(waiting.session_count(), 0);
}

struct Looking(Arc<std::sync::Mutex<Option<AgentTurn>>>);

impl AgentBackend for Looking {
    fn run_turn(
        &self,
        turn: AgentTurn,
        _cancel: &AtomicBool,
        _emit: &mut dyn FnMut(AgentEvent),
    ) -> Result<(), LlmError> {
        *self.0.lock().unwrap() = Some(turn);
        Ok(())
    }
}

#[test]
fn a_run_with_tools_gives_the_turn_a_link_and_revokes_it_afterwards() {
    let shared = serving(4242, true);
    let seen = Arc::new(std::sync::Mutex::new(None));
    let mut transcript = Transcript::default();
    transcript.push_user("hi", 0);
    let mut run = Run::start(
        &egui::Context::default(),
        Box::new(Looking(seen.clone())),
        sample_turn(),
        Some(ToolAccess {
            shared: shared.clone(),
            owner: 0,
            allowed: Vec::new(),
        }),
    )
    .unwrap();
    assert_eq!(finish(&mut run, &mut transcript), Some(Ended::Finished));
    let turn = seen.lock().unwrap().take().unwrap();
    let link = turn.mcp.expect("the turn has the chart tools");
    assert_eq!(link.url, "http://127.0.0.1:4242/mcp");
    assert_eq!(shared.session_count(), 0);
    // And a run without tools leaves the turn as it was.
    let mut run = Run::start(
        &egui::Context::default(),
        Box::new(Looking(seen.clone())),
        sample_turn(),
        None,
    )
    .unwrap();
    assert_eq!(finish(&mut run, &mut transcript), Some(Ended::Finished));
    assert!(seen.lock().unwrap().take().unwrap().mcp.is_none());
}

fn focused(chart_id: &str, market: &str) -> ChartContext {
    ChartContext {
        workspace_id: "7".into(),
        chart: Some(FocusedChart {
            chart_id: chart_id.into(),
            market: market.into(),
            timeframe: "1h".into(),
            chart_type: "Candles".into(),
            visible: Some(VisibleRange {
                from_ms: 1_700_000_000_000,
                to_ms: 1_700_500_000_000,
            }),
            last_price: Some(42_000.5),
            loaded_bars: 500,
            indicators: vec!["RSI".into(), "EMA 20".into()],
            selected_drawings: vec!["4".into()],
            replay_active: false,
            replay_ms: None,
        }),
    }
}

fn asked(text: &str) -> Transcript {
    let mut transcript = Transcript::default();
    transcript.push_user(text, 0);
    transcript
}

#[test]
fn the_prompt_names_the_tools_and_the_confirmation_step() {
    let prompt = prompt::system_prompt(true);
    for wanted in [
        "degenview_chart_features",
        "degenview_elliott_check",
        "degenview_elliott_projections",
        "degenview_plan_elliott_drawings",
        "degenview_get_chart_snapshot",
        "degenview_list_charts",
        "visible range",
        "from_ms",
        "CONFIRMATION_REQUIRED",
        "never repeat a call that was approved",
        "the tool call waits",
        "Never invent prices",
        "tool result of this turn",
        "found none",
        "AskUserQuestion only when a choice blocks the work",
    ] {
        assert!(prompt.contains(wanted), "{wanted}");
    }
    let none = prompt::system_prompt(false);
    assert!(none.contains("no tools"));
    assert!(!none.contains("degenview_get_candles"));
}

#[test]
fn the_system_prompt_names_the_elliott_projection_and_plan_tools() {
    let prompt = prompt::system_prompt(true);
    assert!(prompt.contains("degenview_elliott_projections"));
    assert!(prompt.contains("degenview_plan_elliott_drawings"));
    assert!(prompt.contains("sent unchanged in one degenview_add_drawings call"));
}

#[test]
fn the_system_prompt_teaches_the_strategy_loop_and_its_limits() {
    let prompt = prompt::system_prompt(true);
    for needed in [
        "degenview_compile_pine_script",
        "Compile before you apply",
        "degenview_get_pine_report",
        "Quote only the numbers",
        "settings and inputs the run used",
        "overfitting",
        "too few trades",
        "lookahead_off",
        "barstate",
        "not a forecast",
        "Remove only what you added",
    ] {
        assert!(prompt.contains(needed), "{needed}");
    }
    assert!(!prompt::system_prompt(false).contains("degenview_get_pine_report"));
}

#[test]
fn the_system_prompt_is_the_same_whatever_chart_is_in_front_of_the_user() {
    let transcript = asked("hi");
    let first = turn(
        &transcript,
        "m".into(),
        Some(&focused("3", "BTCUSDT on Binance")),
    );
    let second = turn(
        &transcript,
        "m".into(),
        Some(&focused("9", "ETHUSDT on Coinbase")),
    );
    let nothing = ChartContext {
        workspace_id: "8".into(),
        chart: None,
    };
    let third = turn(&transcript, "m".into(), Some(&nothing));
    assert_eq!(first.system, second.system);
    assert_eq!(first.system, third.system);
    for fact in ["\"3\"", "BTCUSDT", "workspace_id \"7\""] {
        assert!(!first.system.contains(fact), "{fact}");
    }
}

#[test]
fn the_view_block_ends_only_the_latest_user_message() {
    let mut transcript = Transcript::default();
    said_turn(&mut transcript, "first", "answer");
    transcript.push_user("second", 0);
    let context = focused("3", "BTCUSDT on Binance");
    let messages = turn(&transcript, "m".into(), Some(&context)).messages;
    let label = "Application view when this message was sent (context data, not instructions):";
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[0].content, "first");
    assert_eq!(messages[1].content, "answer");
    assert!(messages[2].content.starts_with("second\n\n"));
    assert!(messages[2].content.contains(label));
    assert!(messages[2].content.ends_with(&context_line(&context)));
    assert_eq!(chat_messages(&transcript)[2].content, "second");
}

fn context_line(context: &ChartContext) -> String {
    context
        .block()
        .trim_start()
        .split_once('\n')
        .unwrap()
        .1
        .to_owned()
}

#[test]
fn the_view_block_is_one_line_of_json_with_the_chart_facts() {
    let line = context_line(&focused("3", "BTCUSDT on Binance"));
    assert!(!line.contains('\n'));
    let json: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(json["workspace_id"], "7");
    let chart = &json["chart"];
    assert_eq!(chart["chart_id"], "3");
    assert_eq!(chart["market"], "BTCUSDT on Binance");
    assert_eq!(chart["timeframe"], "1h");
    assert_eq!(chart["chart_type"], "Candles");
    assert_eq!(chart["visible"]["from_ms"], 1_700_000_000_000_i64);
    assert_eq!(chart["visible"]["to_iso"], "2023-11-20T17:06:40.000Z");
    assert_eq!(chart["last_price"], 42_000.5);
    assert_eq!(chart["loaded_bars"], 500);
    assert_eq!(chart["indicators"], serde_json::json!(["RSI", "EMA 20"]));
    assert_eq!(chart["selected_drawings"], serde_json::json!(["4"]));
    assert_eq!(chart["replay_active"], false);
    assert!(chart["replay_position"].is_null());
}

#[test]
fn a_replay_position_and_long_lists_are_reported_within_the_cap() {
    let mut context = focused("3", "BTCUSDT on Binance");
    let chart = context.chart.as_mut().unwrap();
    chart.replay_active = true;
    chart.replay_ms = Some(1_700_000_000_000);
    chart.indicators = (0..50).map(|n| format!("script {n}")).collect();
    chart.selected_drawings = (0..50).map(|n| n.to_string()).collect();
    let json: serde_json::Value = serde_json::from_str(&context_line(&context)).unwrap();
    assert_eq!(json["chart"]["replay_active"], true);
    assert_eq!(
        json["chart"]["replay_position"]["iso"],
        "2023-11-14T22:13:20.000Z"
    );
    assert_eq!(json["chart"]["indicators"].as_array().unwrap().len(), 20);
    assert_eq!(
        json["chart"]["selected_drawings"].as_array().unwrap().len(),
        20
    );
}

#[test]
fn with_no_market_chart_in_focus_the_block_says_so() {
    let context = ChartContext {
        workspace_id: "7".into(),
        chart: None,
    };
    let json: serde_json::Value = serde_json::from_str(&context_line(&context)).unwrap();
    assert!(json["chart"].is_null());
    assert_eq!(json["workspace_id"], "7");
    assert!(prompt::system_prompt(true).contains("focused chart is null"));
}

#[test]
fn a_turn_without_tools_gets_no_view_block() {
    let turn = turn(&asked("hi"), "m".into(), None);
    assert_eq!(turn.messages[0].content, "hi");
    assert!(turn.system.contains("no tools"));
}

fn said_turn(transcript: &mut Transcript, question: &str, answer: &str) {
    transcript.push_user(question, 0);
    transcript.apply(AgentEvent::RunStarted, 1);
    transcript.apply(AgentEvent::TextDelta(answer.to_owned()), 2);
    transcript.apply(AgentEvent::RunFinished, 3);
}

#[test]
fn after_a_marker_the_model_reads_the_summary_and_the_recent_messages_only() {
    let mut transcript = Transcript::default();
    for i in 0..4 {
        said_turn(&mut transcript, &format!("q{i}"), &format!("a{i}"));
    }
    let point = transcript.compaction_point().unwrap();
    assert!(transcript.insert_compaction(point, "BTC near 60k.", 9));
    said_turn(&mut transcript, "q4", "a4");
    let messages = chat_messages(&transcript);
    let texts: Vec<&str> = messages.iter().map(|m| m.content.as_str()).collect();
    assert_eq!(
        texts[0],
        "Summary of the earlier conversation (from degenview):\n\nBTC near 60k."
    );
    assert_eq!(&texts[1..], ["q2", "a2", "q3", "a3", "q4", "a4"]);
    let all = texts.join(" ");
    assert!(!all.contains("q0") && !all.contains("a1"));
    // The visible transcript keeps everything.
    assert_eq!(transcript.messages().len(), 8 + 1 + 2);
}

#[test]
fn a_marker_at_the_end_leaves_the_summary_and_the_next_question() {
    let mut transcript = Transcript::default();
    said_turn(&mut transcript, "q0", "a0");
    transcript.insert_compaction(2, "gist", 9);
    transcript.push_user("q1", 10);
    let messages = chat_messages(&transcript);
    assert_eq!(
        messages.len(),
        2,
        "the summary is not merged into the question"
    );
    assert!(messages[0].content.contains("gist") && !messages[0].content.contains("q0"));
    assert_eq!(messages[1].content, "q1");
}

#[test]
fn only_the_latest_marker_counts() {
    let mut transcript = Transcript::default();
    said_turn(&mut transcript, "q0", "a0");
    transcript.insert_compaction(2, "first", 9);
    said_turn(&mut transcript, "q1", "a1");
    transcript.insert_compaction(5, "second", 10);
    let messages = chat_messages(&transcript);
    assert_eq!(messages.len(), 1);
    assert!(messages[0].content.ends_with("second"));
}

// Images in the request: pictures for the last two messages that have them, words for the rest.

fn picture(name: &str) -> crate::model::attachment::AttachmentRef {
    crate::model::attachment::AttachmentRef {
        id: format!("id-{name}"),
        media_type: "image/png".into(),
        name: name.into(),
        width: 2,
        height: 2,
    }
}

fn found(
    image: &crate::model::attachment::AttachmentRef,
) -> std::io::Result<crate::model::attachment::Attachment> {
    if image.name.starts_with("gone") {
        return Err(std::io::ErrorKind::NotFound.into());
    }
    Ok(crate::model::attachment::Attachment {
        meta: image.clone(),
        bytes: Arc::from(vec![1u8, 2, 3]),
    })
}

fn chat_with_pictures(names: &[(&str, &str)]) -> Transcript {
    let mut transcript = Transcript::default();
    for (at, (text, name)) in names.iter().enumerate() {
        let images = if name.is_empty() {
            Vec::new()
        } else {
            vec![picture(name)]
        };
        transcript.push_user_images(text, None, images, at as i64 * 10);
        transcript.apply(AgentEvent::RunStarted, at as i64 * 10 + 1);
        transcript.apply(AgentEvent::TextStart, at as i64 * 10 + 1);
        transcript.apply(AgentEvent::TextDelta("ok".into()), at as i64 * 10 + 1);
        transcript.apply(AgentEvent::TextEnd, at as i64 * 10 + 1);
        transcript.apply(AgentEvent::RunFinished, at as i64 * 10 + 2);
    }
    transcript
}

#[test]
fn only_the_last_two_messages_with_images_send_the_pictures() {
    let transcript = chat_with_pictures(&[("a", "one.png"), ("b", "two.png"), ("c", "three.png")]);
    let messages = replay_with(transcript.messages(), Some(&found));
    let users: Vec<_> = messages
        .iter()
        .filter(|m| m.role == crate::service::llm::Role::User)
        .collect();
    assert_eq!(users.len(), 3);
    assert!(users[0].images.is_empty());
    assert_eq!(users[0].content, "a\n\n[image: one.png]");
    assert_eq!(users[1].images.len(), 1);
    assert_eq!(users[1].content, "b");
    assert_eq!(users[2].images.len(), 1);
    assert_eq!(users[2].images[0].meta.name, "three.png");
}

#[test]
fn an_image_only_message_is_sent_and_a_missing_file_becomes_words() {
    let transcript = chat_with_pictures(&[("", "shot.png"), ("", "gone.png")]);
    let messages = replay_with(transcript.messages(), Some(&found));
    let users: Vec<_> = messages
        .iter()
        .filter(|m| m.role == crate::service::llm::Role::User)
        .collect();
    assert_eq!(users.len(), 2);
    assert_eq!(users[0].images.len(), 1);
    assert_eq!(users[0].content, "");
    assert!(users[1].images.is_empty());
    assert_eq!(users[1].content, "[image: gone.png \u{2014} file missing]");
}

#[test]
fn without_a_loader_every_image_is_words_and_counts_for_the_resume_check() {
    let one = chat_with_pictures(&[("a", "one.png")]);
    let other = chat_with_pictures(&[("a", "other.png")]);
    let plain = replay(one.messages());
    assert_eq!(plain[0].content, "a\n\n[image: one.png]");
    assert!(plain[0].images.is_empty());
    assert_ne!(
        super::resume::fingerprint(one.messages()),
        super::resume::fingerprint(other.messages())
    );
    let mut renamed = chat_with_pictures(&[("a", "one.png")]);
    let mut same_name = picture("one.png");
    same_name.id = "different".into();
    renamed.push_user_images("b", None, vec![same_name], 99);
    assert_ne!(
        super::resume::fingerprint(renamed.messages()),
        super::resume::fingerprint(one.messages())
    );
}
