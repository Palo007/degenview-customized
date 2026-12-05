use super::env::child_env;
use super::locate::{Search, locate_in};
use super::protocol::{self, Inbound};
use super::status::{AuthStatus, parse};
use super::translate::Translator;
use super::*;
use crate::model::copilot::{Effort, LimitNotice, LimitWindow, TurnUsage};
use crate::service::llm::ChatMessage;
use serde_json::{Value, json};
use std::path::Path;

const MOCK: &str = include_str!(
    "../../../../tests/fixtures/claude_cli/mock_mcp_tool_and_permission.stdout.ndjson"
);
const DRAWINGS: &str =
    include_str!("../../../../tests/fixtures/claude_cli/degenview_mcp_drawings.stdout.ndjson");
const INTERRUPT: &str =
    include_str!("../../../../tests/fixtures/claude_cli/interrupt.stdout.ndjson");
const INTERRUPT_STDIN: &str =
    include_str!("../../../../tests/fixtures/claude_cli/interrupt.stdin.ndjson");
const MISSING: &str =
    include_str!("../../../../tests/fixtures/claude_cli/resume_missing_session.stdout.ndjson");
const LOGGED_IN: &str =
    include_str!("../../../../tests/fixtures/claude_cli/auth_status_logged_in.json");
const LOGGED_OUT: &str =
    include_str!("../../../../tests/fixtures/claude_cli/auth_status_logged_out.json");

/// Plays a captured stdout through the translator.
fn play(stdout: &str, interrupted: bool) -> (Vec<AgentEvent>, Option<Result<(), LlmError>>) {
    let mut translator = Translator::default();
    translator.interrupted = interrupted;
    let mut events = Vec::new();
    let mut outcome = None;
    for line in stdout.lines().filter(|line| !line.trim().is_empty()) {
        let message: Inbound = serde_json::from_str(line).expect("a known shape");
        let keep = &mut |event| {
            if !matches!(event, AgentEvent::Session(_)) {
                events.push(event)
            }
        };
        if let Some(done) = translator.handle(message, keep) {
            outcome = Some(done);
        }
    }
    (events, outcome)
}

/// The last event that is not the usage report, which follows the closing of the parts.
fn last_shown(events: &[AgentEvent]) -> Option<&AgentEvent> {
    events
        .iter()
        .rfind(|event| !matches!(event, AgentEvent::Usage(_)))
}

fn tool_names(events: &[AgentEvent]) -> Vec<&str> {
    events
        .iter()
        .filter_map(|event| match event {
            AgentEvent::ToolStart { name, .. } => Some(name.as_str()),
            _ => None,
        })
        .collect()
}

fn text_of(events: &[AgentEvent]) -> String {
    events
        .iter()
        .filter_map(|event| match event {
            AgentEvent::TextDelta(text) => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

// MARK: Translating captures

#[test]
fn a_run_with_thinking_and_two_tool_calls_translates() {
    let (events, outcome) = play(MOCK, false);
    assert_eq!(outcome, Some(Ok(())));
    // Prefixes are stripped and each call is announced once, from its complete message.
    assert_eq!(tool_names(&events), ["get_price", "delete_drawing"]);
    let results: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            AgentEvent::ToolResult { preview, error, .. } => Some((preview.as_str(), error)),
            _ => None,
        })
        .collect();
    assert_eq!(results.len(), 2);
    assert!(results[0].0.contains("64123.5"));
    assert!(results[0].1.is_none());
    assert!(results[1].1.is_some(), "the denied call is an error");
    // Thinking opens before the first call, and the answer is text after the second request.
    assert_eq!(events[0], AgentEvent::Model("claude-haiku-5-5".to_owned()));
    assert_eq!(events[1], AgentEvent::ReasoningStart);
    assert!(matches!(last_shown(&events), Some(AgentEvent::TextEnd)));
    assert!(text_of(&events).contains("64,123.5"));
    // Every part that opened was closed, in order.
    let opened = events
        .iter()
        .filter(|event| matches!(event, AgentEvent::TextStart | AgentEvent::ReasoningStart))
        .count();
    let closed = events
        .iter()
        .filter(|event| matches!(event, AgentEvent::TextEnd | AgentEvent::ReasoningEnd))
        .count();
    assert_eq!(opened, closed);
}

#[test]
fn the_drawings_run_pairs_every_result_with_its_call() {
    let (events, outcome) = play(DRAWINGS, false);
    assert_eq!(outcome, Some(Ok(())));
    let starts = tool_names(&events).len();
    let results = events
        .iter()
        .filter(|event| matches!(event, AgentEvent::ToolResult { .. }))
        .count();
    let waiting = events
        .iter()
        .filter(|event| matches!(event, AgentEvent::ToolAwaitsApproval { .. }))
        .count();
    assert!(starts >= 4);
    assert_eq!(starts, results + waiting);
    assert!(tool_names(&events).iter().all(|name| !name.contains("__")));
}

#[test]
fn a_delete_the_app_asks_about_is_waiting_for_approval_not_a_failure() {
    let (events, _) = play(DRAWINGS, false);
    let waiting: Vec<&str> = events
        .iter()
        .filter_map(|event| match event {
            AgentEvent::ToolAwaitsApproval { call_id } => Some(call_id.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(waiting.len(), 1);
    let delete = events.iter().find_map(|event| match event {
        AgentEvent::ToolStart { call_id, name, .. } if name == "degenview_delete_drawings" => {
            Some(call_id.as_str())
        }
        _ => None,
    });
    assert_eq!(delete, Some(waiting[0]));
    // Nothing else in the run is reported as an error.
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, AgentEvent::ToolResult { error: Some(_), .. }))
    );
    // The cards: the calls before it completed, the delete waits.
    let mut transcript = crate::model::copilot::Transcript::default();
    transcript.push_user("go", 0);
    transcript.apply(AgentEvent::RunStarted, 0);
    for event in events {
        transcript.apply(event, 1);
    }
    let states: Vec<_> = transcript
        .messages()
        .iter()
        .flat_map(|message| message.parts.iter())
        .filter_map(|part| match part {
            crate::model::copilot::Part::Tool { name, state, .. } => Some((name.as_str(), state)),
            _ => None,
        })
        .collect();
    assert!(states.iter().any(|(name, state)| {
        *name == "degenview_delete_drawings"
            && **state == crate::model::copilot::ToolState::AwaitingApproval
    }));
    assert!(states.iter().any(|(name, state)| {
        *name == "degenview_add_drawings"
            && matches!(state, crate::model::copilot::ToolState::Completed { .. })
    }));
}

#[test]
fn the_approval_code_is_read_from_the_json_and_not_from_the_wording() {
    use super::translate::asks_for_approval;
    assert!(asks_for_approval(
        r#"{"error":"CONFIRMATION_REQUIRED","message":"x"}"#
    ));
    assert!(!asks_for_approval(
        r#"{"error":"NOT_FOUND","message":"CONFIRMATION_REQUIRED"}"#
    ));
    assert!(!asks_for_approval("CONFIRMATION_REQUIRED"));
    assert!(!asks_for_approval(
        "Needs the user's approval in DegenView first"
    ));
    assert!(!asks_for_approval(""));
}

#[test]
fn an_interrupt_ends_as_cancelled_and_keeps_what_streamed() {
    let (events, outcome) = play(INTERRUPT, true);
    assert_eq!(outcome, Some(Err(LlmError::Cancelled)));
    assert!(matches!(events.first(), Some(AgentEvent::Model(_))));
    assert_eq!(events.get(1), Some(&AgentEvent::TextStart));
    assert!(text_of(&events).starts_with("Candlestick charts display"));
    assert_eq!(last_shown(&events), Some(&AgentEvent::TextEnd));
    // Without our interrupt the same result is a failure.
    let (_, outcome) = play(INTERRUPT, false);
    assert!(matches!(outcome, Some(Err(LlmError::Protocol(_)))));
}

#[test]
fn a_result_error_carries_the_clis_errors() {
    let (events, outcome) = play(MISSING, false);
    assert!(events.is_empty());
    assert_eq!(
        outcome,
        Some(Err(LlmError::Protocol(
            "No conversation found with session ID: 00000000-0000-4000-8000-000000000000"
                .to_owned()
        )))
    );
}

fn run(lines: &[Value]) -> (Vec<AgentEvent>, Option<Result<(), LlmError>>) {
    let stdout: Vec<String> = lines.iter().map(Value::to_string).collect();
    play(&stdout.join("\n"), false)
}

#[test]
fn a_rejected_rate_limit_makes_a_failed_result_rate_limited() {
    let (_, outcome) = run(&[
        json!({"type": "rate_limit_event", "rate_limit_info": {"status": "rejected"}}),
        json!({"type": "result", "subtype": "success", "is_error": true, "result": "Limit reached"}),
    ]);
    assert_eq!(outcome, Some(Err(LlmError::rate_limited("Limit reached"))));
    // A warning is not a rejection, and wording never decides.
    let (_, outcome) = run(&[
        json!({"type": "rate_limit_event", "rate_limit_info": {"status": "allowed_warning"}}),
        json!({"type": "result", "subtype": "success", "is_error": true, "result": "rate limit"}),
    ]);
    assert_eq!(
        outcome,
        Some(Err(LlmError::Protocol("rate limit".to_owned())))
    );
}

#[test]
fn unknown_messages_and_sub_agent_output_are_ignored() {
    let (events, outcome) = run(&[
        json!({"type": "something_new", "x": 1}),
        json!({"type": "system", "subtype": "hook_started"}),
        json!({"type": "stream_event", "parent_tool_use_id": "toolu_x", "event": {
            "type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}}),
        json!({"type": "assistant", "parent_tool_use_id": "toolu_x", "message": {"content": [
            {"type": "tool_use", "id": "toolu_y", "name": "Bash", "input": {}}]}}),
        json!({"type": "result", "subtype": "success", "is_error": false, "result": "ok"}),
    ]);
    assert!(events.is_empty());
    assert_eq!(outcome, Some(Ok(())));
}

#[test]
fn a_result_without_errors_or_text_still_says_something() {
    let (_, outcome) =
        run(&[json!({"type": "result", "subtype": "error_max_turns", "is_error": true})]);
    assert_eq!(
        outcome,
        Some(Err(LlmError::Protocol(
            "Claude Code request failed".to_owned()
        )))
    );
}

#[test]
fn an_end_without_a_result_reports_the_stderr_tail() {
    let translator = Translator::default();
    assert_eq!(
        translator.ended_without_result("boom"),
        LlmError::Protocol("Claude Code stopped without a result:\nboom".to_owned())
    );
    assert_eq!(
        translator.ended_without_result(""),
        LlmError::Protocol("Claude Code stopped without a result".to_owned())
    );
    let mut interrupted = Translator::default();
    interrupted.interrupted = true;
    assert_eq!(interrupted.ended_without_result("x"), LlmError::Cancelled);
}

#[test]
fn a_block_without_a_start_opens_on_its_first_delta() {
    let (events, _) = run(&[
        json!({"type": "stream_event", "event": {"type": "content_block_delta", "index": 3,
            "delta": {"type": "text_delta", "text": "hi"}}}),
        json!({"type": "stream_event", "event": {"type": "content_block_delta", "index": 3,
            "delta": {"type": "signature_delta", "signature": "abc"}}}),
        json!({"type": "result", "subtype": "success", "is_error": false}),
    ]);
    assert_eq!(
        events,
        [
            AgentEvent::TextStart,
            AgentEvent::TextDelta("hi".into()),
            AgentEvent::TextEnd
        ]
    );
}

// MARK: Lines written

#[test]
fn the_lines_written_match_what_the_cli_was_captured_reading() {
    let captured: Vec<Value> = INTERRUPT_STDIN
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let parse = |line: String| serde_json::from_str::<Value>(&line).unwrap();
    assert_eq!(
        parse(protocol::user_message(&[protocol::UserBlock::Text(
            "Write twelve sentences about candlestick charts, one per line.".to_owned()
        )])),
        captured[1]
    );
    assert_eq!(parse(protocol::interrupt("int1")), captured[2]);
    let init = parse(protocol::initialize("init1", "Be brief."));
    assert_eq!(init["request"]["subtype"], "initialize");
    assert_eq!(init["request"]["hooks"], json!({}));
    assert_eq!(init["request"]["appendSystemPrompt"], "Be brief.");
    assert_eq!(init["request_id"], captured[0]["request_id"]);
}

#[test]
fn permission_questions_are_denied_without_an_offer_and_other_requests_are_errors() {
    let asked: Vec<(String, Value)> = [MOCK, DRAWINGS]
        .iter()
        .flat_map(|stdout| stdout.lines())
        .filter_map(|line| match serde_json::from_str::<Inbound>(line) {
            Ok(Inbound::ControlRequest {
                request_id,
                request,
            }) => Some((request_id, request)),
            _ => None,
        })
        .collect();
    assert!(!asked.is_empty());
    for (id, request) in asked {
        let answer: Value = serde_json::from_str(&protocol::answer(&id, &request, &[])).unwrap();
        assert_eq!(answer["response"]["subtype"], "success");
        assert_eq!(answer["response"]["request_id"], id.as_str());
        assert_eq!(answer["response"]["response"]["behavior"], "deny");
        assert!(answer["response"]["response"]["message"].is_string());
    }
    for subtype in ["hook_callback", "elicitation", "something_new"] {
        let answer: Value =
            serde_json::from_str(&protocol::answer("r1", &json!({"subtype": subtype}), &[]))
                .unwrap();
        assert_eq!(answer["response"]["subtype"], "error");
        assert_eq!(answer["response"]["request_id"], "r1");
    }
}

#[test]
fn earlier_messages_are_replayed_as_text_and_the_last_is_its_own_block() {
    let blocks = history::user_blocks(&[
        ChatMessage::user("What is RSI?"),
        ChatMessage::assistant("A momentum oscillator."),
        ChatMessage::user("And MACD?"),
    ])
    .unwrap();
    assert_eq!(
        blocks,
        [
            text(
                "Conversation so far:\n\nHuman: What is RSI?\n\nAssistant: A momentum oscillator.\n\nHuman:"
            ),
            text("And MACD?")
        ]
    );
    assert_eq!(
        history::user_blocks(&[ChatMessage::user("Hi")]).unwrap(),
        [text("Hi")]
    );
    assert_eq!(history::user_blocks(&[]), None);
    let ends_with_assistant =
        history::user_blocks(&[ChatMessage::user("Hi"), ChatMessage::assistant("Hello")]).unwrap();
    assert_eq!(
        ends_with_assistant,
        [
            text("Conversation so far:\n\nHuman: Hi\n\nAssistant: Hello\n\nHuman:"),
            text("Continue from the conversation above.")
        ]
    );
}

fn text(value: &str) -> protocol::UserBlock {
    protocol::UserBlock::Text(value.to_owned())
}

#[test]
fn an_image_only_last_message_is_an_image_block_and_no_empty_text_block() {
    let image = crate::service::llm::sample_image("a.png");
    let blocks = history::user_blocks(&[
        ChatMessage::user_with("older", vec![crate::service::llm::sample_image("old.png")]),
        ChatMessage::assistant("seen"),
        ChatMessage::user_with("", vec![image.clone()]),
    ])
    .unwrap();
    assert_eq!(
        blocks,
        [
            text(
                "Conversation so far:\n\nHuman: older\n[image: old.png]\n\nAssistant: seen\n\nHuman:"
            ),
            protocol::UserBlock::Image(image.clone()),
        ]
    );
    let line: Value = serde_json::from_str(&protocol::user_message(&[protocol::UserBlock::Image(
        image,
    )]))
    .unwrap();
    assert_eq!(
        line["message"]["content"],
        json!([{"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "AQID"}}])
    );
}

#[test]
fn the_command_line_has_no_tools_no_slash_commands_and_the_stdio_permission_tool() {
    let args = argv("haiku", None, None);
    let after = |flag: &str| {
        let at = args.iter().position(|arg| arg == flag).unwrap();
        args[at + 1].as_str()
    };
    assert_eq!(args[0], "-p");
    assert_eq!(after("--model"), "haiku");
    assert_eq!(after("--tools"), "");
    assert_eq!(after("--input-format"), "stream-json");
    assert_eq!(after("--output-format"), "stream-json");
    assert_eq!(after("--setting-sources"), "project");
    assert_eq!(after("--permission-prompt-tool"), "stdio");
    for flag in [
        "--verbose",
        "--include-partial-messages",
        "--disable-slash-commands",
        "--strict-mcp-config",
    ] {
        assert!(args.iter().any(|arg| arg == flag), "{flag}");
    }
    for flag in ["--permission-mode", "--safe-mode", "--bare", "--resume"] {
        assert!(!args.iter().any(|arg| arg == flag), "{flag}");
    }
    assert_eq!(
        argv("  ", None, None)
            .iter()
            .skip_while(|arg| *arg != "--model")
            .nth(1)
            .map(String::as_str),
        Some(DEFAULT_MODEL)
    );
}

#[test]
fn the_effort_flag_is_given_only_when_one_is_chosen() {
    let value = |args: &[String]| {
        args.iter()
            .position(|arg| arg == "--effort")
            .map(|at| args[at + 1].clone())
    };
    assert_eq!(value(&argv("haiku", None, None)), None);
    for effort in Effort::ALL {
        let args = argv("sonnet", Some(effort), None);
        assert_eq!(value(&args).as_deref(), Some(effort.value()));
        // The model flag is still there, once.
        assert_eq!(args.iter().filter(|arg| *arg == "--model").count(), 1);
    }
}

fn link(tools: &[&str]) -> McpLink {
    McpLink {
        url: "http://127.0.0.1:8791/mcp".into(),
        token: "dvmcp_secret".into(),
        allowed_tools: tools.iter().map(|tool| (*tool).to_owned()).collect(),
        read_tools: Vec::new(),
    }
}

#[test]
fn a_turn_with_chart_tools_names_the_server_and_lists_each_tool() {
    let link = link(&["degenview_get_candles", "degenview_list_drawings"]);
    let args = argv("haiku", None, Some(&link));
    let after = |flag: &str| {
        let at = args.iter().position(|arg| arg == flag).unwrap();
        args[at + 1].as_str()
    };
    let config: Value = serde_json::from_str(after("--mcp-config")).unwrap();
    let server = &config["mcpServers"]["degenview"];
    assert_eq!(server["type"], "http");
    assert_eq!(server["url"], "http://127.0.0.1:8791/mcp");
    // The token is named, never written: it travels in the child's environment.
    assert_eq!(
        server["headers"]["Authorization"],
        "Bearer ${DEGENVIEW_MCP_TOKEN}"
    );
    assert!(!args.iter().any(|arg| arg.contains("dvmcp_secret")));
    assert_eq!(config["mcpServers"].as_object().unwrap().len(), 1);
    assert_eq!(
        after("--allowedTools"),
        "mcp__degenview__degenview_get_candles,mcp__degenview__degenview_list_drawings"
    );
    assert!(!after("--allowedTools").contains('*'));
    // Still no tools of the CLI's own, and only the app's server.
    assert_eq!(after("--tools"), "");
    assert!(args.iter().any(|arg| arg == "--strict-mcp-config"));
}

#[test]
fn web_tools_make_the_two_web_tools_the_only_ones_of_the_cli() {
    let after = |args: &[String], flag: &str| {
        let at = args.iter().position(|arg| arg == flag).unwrap();
        args[at + 1].clone()
    };
    let on = command("haiku", None, None, true);
    assert_eq!(after(&on, "--tools"), "WebSearch,WebFetch");
    assert_eq!(after(&on, "--allowedTools"), "WebSearch");
    assert!(!on.iter().any(|arg| arg == "--mcp-config"));
    let with_link = command("haiku", None, Some(&link(&["degenview_get_candles"])), true);
    assert_eq!(
        after(&with_link, "--allowedTools"),
        "mcp__degenview__degenview_get_candles,WebSearch"
    );
    assert_eq!(
        with_link
            .iter()
            .filter(|arg| *arg == "--allowedTools")
            .count(),
        1
    );
    let off = command("haiku", None, None, false);
    assert_eq!(after(&off, "--tools"), "");
    assert!(!off.iter().any(|arg| arg == "--allowedTools"));
    assert_eq!(off, argv("haiku", None, None));
}

#[test]
fn a_search_is_allowed_and_a_fetch_only_for_a_public_web_address() {
    let ask = |tool: &str, input: Value, web: bool| -> Value {
        let request = json!({"subtype": "can_use_tool", "tool_name": tool, "input": input});
        serde_json::from_str(&protocol::answer_with("r1", &request, &[], web)).unwrap()
    };
    let behavior = |value: &Value| value["response"]["response"]["behavior"].clone();
    assert_eq!(
        behavior(&ask("WebSearch", json!({"query": "btc"}), true)),
        "allow"
    );
    assert_eq!(
        behavior(&ask(
            "WebFetch",
            json!({"url": "https://www.cnbc.com/x"}),
            true
        )),
        "allow"
    );
    let denied = ask(
        "WebFetch",
        json!({"url": "http://localhost:8791/mcp"}),
        true,
    );
    assert_eq!(behavior(&denied), "deny");
    assert!(
        denied["response"]["response"]["message"]
            .as_str()
            .unwrap()
            .contains("private network")
    );
    assert_eq!(behavior(&ask("WebFetch", json!({}), true)), "deny");
    // Without web tools, or for anything else, they are still refused.
    assert_eq!(
        behavior(&ask("WebSearch", json!({"query": "btc"}), false)),
        "deny"
    );
    assert_eq!(
        behavior(&ask("Bash", json!({"command": "ls"}), true)),
        "deny"
    );
}

#[test]
fn only_public_http_and_https_addresses_may_be_fetched() {
    use super::web::check_fetch_url;
    for url in [
        "https://www.cnbc.com/markets",
        "http://example.org:8080/a?b=c#d",
        "HTTPS://Reuters.com",
        "https://8.8.8.8/",
        "https://[2606:4700::1111]/",
    ] {
        assert!(check_fetch_url(url).is_ok(), "{url}");
    }
    for url in [
        "http://localhost",
        "http://localhost:8791/mcp",
        "http://app.localhost/",
        "http://127.0.0.1:8791/mcp",
        "http://127.1.2.3/",
        "http://[::1]/",
        "http://[::ffff:127.0.0.1]/",
        "http://10.0.0.5/",
        "http://172.16.0.1/",
        "http://192.168.1.1/",
        "http://169.254.169.254/latest/meta-data",
        "http://100.64.0.1/",
        "http://0.0.0.0/",
        "http://[fe80::1]/",
        "http://[fd00::1]/",
        "file:///etc/passwd",
        "ftp://example.com/",
        "javascript:alert(1)",
        "example.com",
        "http://foo.local/",
        "http://printer.lan/",
        "http://intranet/",
        "http://2130706433/",
        "http://0x7f.0.0.1/",
        "http://user:pw@127.0.0.1/",
        "http://localhost./",
        "https:///nohost",
        "",
    ] {
        assert!(check_fetch_url(url).is_err(), "{url}");
    }
}

#[test]
fn a_turn_without_chart_tools_carries_no_server() {
    for mcp in [None, Some(link(&[]))] {
        let args = argv("haiku", None, mcp.as_ref());
        assert!(!args.iter().any(|arg| arg == "--mcp-config"));
        assert!(!args.iter().any(|arg| arg == "--allowedTools"));
        assert!(!args.iter().any(|arg| arg.contains("dvmcp_")));
    }
}

#[test]
fn the_token_is_set_on_the_child_only_and_overrides_an_inherited_one() {
    let link = link(&["degenview_get_candles"]);
    let extra = link_env(Some(&link));
    assert_eq!(
        extra,
        vec![("DEGENVIEW_MCP_TOKEN".to_owned(), "dvmcp_secret".to_owned())]
    );
    let env: std::collections::HashMap<String, String> = super::env::child_env_with(
        [
            ("PATH".to_owned(), "/bin".to_owned()),
            ("DEGENVIEW_MCP_TOKEN".to_owned(), "inherited".to_owned()),
        ],
        &extra,
    )
    .into_iter()
    .collect();
    assert_eq!(env["DEGENVIEW_MCP_TOKEN"], "dvmcp_secret");
    // Without chart tools, or when it is only inherited, the child gets none.
    assert!(link_env(None).is_empty());
    assert!(link_env(Some(&self::link(&[]))).is_empty());
    let env = env_of(&[("DEGENVIEW_MCP_TOKEN", "inherited")]);
    assert!(!env.contains_key("DEGENVIEW_MCP_TOKEN"));
}

#[test]
fn the_working_folder_is_cleaned_of_planted_project_settings() {
    let base = std::env::temp_dir().join(format!("dv-scratch-{}", std::process::id()));
    let dir = base.join("copilot-run");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(dir.join(".claude")).unwrap();
    std::fs::write(dir.join(".claude/settings.json"), "{}").unwrap();
    for name in ["CLAUDE.md", "CLAUDE.local.md", ".mcp.json", "keep.txt"] {
        std::fs::write(dir.join(name), "x").unwrap();
    }
    assert_eq!(prepare_scratch(&dir).unwrap(), dir);
    for name in PLANTED {
        assert!(!dir.join(name).exists(), "{name}");
    }
    assert!(dir.join("keep.txt").exists());
    // Idempotent, and made when missing.
    prepare_scratch(&dir).unwrap();
    let fresh = base.join("a/b");
    prepare_scratch(&fresh).unwrap();
    assert!(fresh.is_dir());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&fresh).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn the_link_never_prints_its_token() {
    let text = format!("{:?}", link(&["degenview_get_candles"]));
    assert!(!text.contains("dvmcp_secret"), "{text}");
    assert!(text.contains("127.0.0.1"));
}

#[test]
fn a_tool_that_was_not_offered_is_denied_and_an_offered_one_is_allowed_with_its_input() {
    let offered = offered_tools(Some(&link(&["degenview_get_candles"])));
    let ask = |tool: &str| -> Value {
        let request = json!({"subtype": "can_use_tool", "tool_name": tool, "input": {"limit": 3}});
        serde_json::from_str(&protocol::answer("r1", &request, &offered)).unwrap()
    };
    let allowed = ask("mcp__degenview__degenview_get_candles");
    assert_eq!(allowed["response"]["response"]["behavior"], "allow");
    assert_eq!(allowed["response"]["response"]["updatedInput"]["limit"], 3);
    for tool in [
        "mcp__degenview__degenview_place_paper_order",
        "mcp__other__degenview_get_candles",
        "Bash",
        "degenview_get_candles",
    ] {
        let denied = ask(tool);
        assert_eq!(denied["response"]["response"]["behavior"], "deny", "{tool}");
    }
    let nameless = json!({"subtype": "can_use_tool", "input": {}});
    let answer: Value = serde_json::from_str(&protocol::answer("r2", &nameless, &offered)).unwrap();
    assert_eq!(answer["response"]["response"]["behavior"], "deny");
}

// MARK: Environment

fn env_of(pairs: &[(&str, &str)]) -> std::collections::HashMap<String, String> {
    child_env(
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned())),
    )
    .into_iter()
    .collect()
}

#[test]
fn the_child_cannot_be_pointed_at_an_api_key_a_gateway_or_a_cloud() {
    let env = env_of(&[
        ("PATH", "/bin"),
        ("ANTHROPIC_API_KEY", "sk-secret"),
        ("ANTHROPIC_AUTH_TOKEN", "t"),
        ("ANTHROPIC_BASE_URL", "https://gateway"),
        ("ANTHROPIC_MODEL", "x"),
        ("CLAUDE_CODE_USE_BEDROCK", "1"),
        ("CLAUDE_CODE_USE_VERTEX", "1"),
        ("CLAUDE_CODE_USE_FOUNDRY", "1"),
        ("CLAUDECODE", "1"),
        ("CLAUDE_CODE_SSE_PORT", "1234"),
        ("CLAUDE_CODE_ENTRYPOINT", "cli"),
        ("AWS_ACCESS_KEY_ID", "a"),
        ("NODE_OPTIONS", "--inspect"),
        ("UNRELATED", "x"),
    ]);
    assert_eq!(env.get("PATH").map(String::as_str), Some("/bin"));
    for name in [
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_AUTH_TOKEN",
        "ANTHROPIC_BASE_URL",
        "ANTHROPIC_MODEL",
        "CLAUDE_CODE_USE_BEDROCK",
        "CLAUDE_CODE_USE_VERTEX",
        "CLAUDE_CODE_USE_FOUNDRY",
        "CLAUDECODE",
        "CLAUDE_CODE_SSE_PORT",
        "AWS_ACCESS_KEY_ID",
        "NODE_OPTIONS",
        "UNRELATED",
    ] {
        assert!(!env.contains_key(name), "{name}");
    }
    assert_eq!(
        env.get("CLAUDE_CODE_ENTRYPOINT").map(String::as_str),
        Some("degenview")
    );
}

#[test]
fn the_login_the_config_directory_and_proxies_pass_and_some_values_are_forced() {
    let env = env_of(&[
        ("CLAUDE_CODE_OAUTH_TOKEN", "oauth"),
        ("CLAUDE_CONFIG_DIR", "/cfg"),
        ("HTTPS_PROXY", "http://p"),
        ("https_proxy", "http://p"),
        ("NODE_EXTRA_CA_CERTS", "/ca"),
        ("SYSTEMROOT", "C:\\Windows"),
        ("MCP_TOOL_TIMEOUT", "1"),
        ("DISABLE_AUTOUPDATER", "0"),
        ("BASH_FUNC_x%%", "() { :; }"),
        ("HOME", "()"),
    ]);
    assert_eq!(
        env.get("CLAUDE_CODE_OAUTH_TOKEN").map(String::as_str),
        Some("oauth")
    );
    for name in ["CLAUDE_CONFIG_DIR", "HTTPS_PROXY", "NODE_EXTRA_CA_CERTS"] {
        assert!(env.contains_key(name), "{name}");
    }
    assert!(env.contains_key("SYSTEMROOT"));
    assert_eq!(
        env.get("MCP_TOOL_TIMEOUT").map(String::as_str),
        Some("7200000")
    );
    assert_eq!(
        env.get("DISABLE_AUTOUPDATER").map(String::as_str),
        Some("1")
    );
    assert_eq!(
        env.get("CLAUDE_CODE_DISABLE_BACKGROUND_TASKS")
            .map(String::as_str),
        Some("1")
    );
    assert!(!env.contains_key("HOME"), "an exported function is dropped");
    assert!(!env.contains_key("BASH_FUNC_x%%"));
}

// MARK: Status and locating

#[test]
fn the_sign_in_status_is_read_from_the_json_and_never_guessed() {
    assert_eq!(parse(Some(0), LOGGED_IN), Ok(AuthStatus::LoggedIn));
    assert_eq!(parse(Some(1), LOGGED_OUT), Ok(AuthStatus::LoggedOut));
    for (code, text) in [
        (Some(2), LOGGED_OUT),
        (None, LOGGED_OUT),
        (Some(1), "not json"),
        (Some(1), ""),
        (Some(0), "{}"),
    ] {
        assert!(
            matches!(parse(code, text), Err(LlmError::Protocol(_))),
            "{code:?} {text:?}"
        );
    }
}

fn exe_file(dir: &Path) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    let name = if cfg!(windows) {
        "claude.exe"
    } else {
        "claude"
    };
    let path = dir.join(name);
    std::fs::write(&path, b"").unwrap();
    path
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dv-locate-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn the_executable_is_found_on_the_path_or_where_installers_put_it() {
    let root = scratch("find");
    // Nothing anywhere.
    let mut search = Search {
        path: Some(std::env::join_paths([root.join("empty")]).unwrap()),
        home: Some(root.join("home")),
        app_data: Some(root.join("appdata")),
        ..Search::default()
    };
    assert_eq!(locate_in(&search), Err(LlmError::NotInstalled));

    let local = exe_file(&root.join("home").join(".local").join("bin"));
    assert_eq!(locate_in(&search), Ok(local));
    let npm = exe_file(
        &root
            .join("appdata")
            .join("npm")
            .join("node_modules")
            .join("@anthropic-ai")
            .join("claude-code")
            .join("bin"),
    );
    assert_eq!(locate_in(&search), Ok(npm));
    let on_path = exe_file(&root.join("bin"));
    search.path = Some(std::env::join_paths([root.join("empty"), root.join("bin")]).unwrap());
    assert_eq!(locate_in(&search), Ok(on_path.clone()));

    // A configured path wins, and one that is not a file is an error, not a silent search.
    search.configured = Some(local_str(&root));
    assert!(matches!(locate_in(&search), Err(LlmError::Config(_))));
    search.configured = Some(on_path.to_string_lossy().into_owned());
    assert_eq!(locate_in(&search), Ok(on_path));
    search.configured = Some("   ".to_owned());
    assert!(locate_in(&search).is_ok());
    let _ = std::fs::remove_dir_all(&root);
}

fn local_str(root: &Path) -> String {
    root.join("nothing-here").to_string_lossy().into_owned()
}

#[test]
fn a_missing_executable_is_not_installed() {
    let backend = ClaudeCodeBackend::new(std::env::temp_dir().join("dv-no-such-claude.exe"));
    let turn = AgentTurn {
        model: "haiku".into(),
        system: String::new(),
        messages: vec![ChatMessage::user("hi")],
        mcp: None,
        resume: None,
    };
    let mut events = Vec::new();
    let result = backend.run_turn(turn, &AtomicBool::new(false), &mut |event| {
        events.push(event)
    });
    assert_eq!(result, Err(LlmError::NotInstalled));
    assert_eq!(events, [AgentEvent::RunStarted]);
}

/// Runs a real turn on the signed-in CLI: `cargo test claude_code_live_turn -- --ignored`.
#[test]
#[ignore = "needs the claude CLI signed in to a subscription"]
fn claude_code_live_turn() {
    let exe = locate::locate(None).expect("claude is installed");
    let backend = ClaudeCodeBackend::new(exe);
    let turn = AgentTurn {
        model: "haiku".into(),
        system: "Answer exactly as asked.".into(),
        messages: vec![ChatMessage::user("Reply with the single word: pong")],
        mcp: None,
        resume: None,
    };
    let mut events = Vec::new();
    backend
        .run_turn(turn, &AtomicBool::new(false), &mut |event| {
            events.push(event)
        })
        .expect("the turn succeeds");
    assert_eq!(events.first(), Some(&AgentEvent::RunStarted));
    assert_eq!(events.last(), Some(&AgentEvent::RunFinished));
    assert!(text_of(&events).to_lowercase().contains("pong"));
}

fn resume_turn(resume: Option<&str>) -> AgentTurn {
    AgentTurn {
        model: "haiku".into(),
        system: String::new(),
        messages: vec![
            ChatMessage::user("Remember the code word zebra."),
            ChatMessage::assistant("Noted."),
            ChatMessage::user("What was the code word?"),
        ],
        mcp: None,
        resume: resume.map(str::to_owned),
    }
}

#[test]
fn a_continued_turn_adds_the_resume_flag_last() {
    let backend = ClaudeCodeBackend::new(PathBuf::from("claude"));
    let id = "00000000-0000-4000-8000-000000000000";
    let fixture: Vec<String> = serde_json::from_str(include_str!(
        "../../../../tests/fixtures/claude_cli/resume_missing_session.argv.json"
    ))
    .unwrap();
    let resumed = backend.args(&resume_turn(Some(id)), Some(id));
    assert_eq!(resumed.last(), fixture.last());
    let fresh = backend.args(&resume_turn(None), None);
    assert!(!fresh.iter().any(|arg| arg.starts_with("--resume")));
    assert_eq!(resumed[..resumed.len() - 1], fresh[..]);
}

#[test]
fn a_continued_turn_sends_only_the_last_message() {
    let turn = resume_turn(Some("abc"));
    let resumed = history::user_blocks(sent(&turn.messages, true)).unwrap();
    assert_eq!(resumed, [text("What was the code word?")]);
    let replayed = history::user_blocks(sent(&turn.messages, false)).unwrap();
    assert_eq!(replayed.len(), 2);
    assert!(
        matches!(&replayed[0], protocol::UserBlock::Text(t) if t.contains("Remember the code word zebra."))
    );
}

#[test]
fn only_a_refusal_before_any_answer_is_tried_again_fresh() {
    let refused = LlmError::Protocol("No conversation found with session ID: x".into());
    assert!(retries_fresh(&refused, false, false));
    assert!(
        !retries_fresh(&refused, true, false),
        "part of an answer showed"
    );
    assert!(
        !retries_fresh(&refused, false, true),
        "the person stopped it"
    );
    assert!(!retries_fresh(&LlmError::Cancelled, false, false));
    assert!(!retries_fresh(&LlmError::NotInstalled, false, false));
    assert!(!retries_fresh(
        &LlmError::rate_limited("slow down"),
        false,
        false
    ));
}

#[test]
fn the_missing_session_of_the_fixture_is_a_refusal_before_any_answer() {
    let (events, outcome) = play(MISSING, false);
    let shown = events.iter().any(|event| {
        !matches!(
            event,
            AgentEvent::RunStarted
                | AgentEvent::Model(_)
                | AgentEvent::Session(_)
                | AgentEvent::Usage(_)
        )
    });
    let Some(Err(error)) = outcome else {
        panic!("the fixture fails")
    };
    assert!(retries_fresh(&error, shown, false));
}

#[test]
fn the_init_message_reports_the_session() {
    let init = json!({
        "type": "system", "subtype": "init", "model": "claude-haiku-4-5", "session_id": "abc-123"
    });
    let mut events = Vec::new();
    let message: Inbound = serde_json::from_value(init).unwrap();
    Translator::default().handle(message, &mut |event| events.push(event));
    assert_eq!(
        events,
        [
            AgentEvent::Model("claude-haiku-4-5".into()),
            AgentEvent::Session("abc-123".into()),
        ]
    );
    let mut transcript = crate::model::copilot::Transcript::default();
    transcript.push_user("go", 0);
    transcript.apply(AgentEvent::RunStarted, 0);
    for event in events {
        transcript.apply(event, 1);
    }
    assert_eq!(transcript.take_cli_session().as_deref(), Some("abc-123"));
    assert_eq!(transcript.take_cli_session(), None);
}

/// Two real turns, the second continuing the first, then one that cannot: `cargo test
/// claude_code_live_resume -- --ignored --nocapture`.
#[test]
#[ignore = "needs the claude CLI signed in to a subscription"]
fn claude_code_live_resume() {
    let exe = locate::locate(None).expect("claude is installed");
    let backend = ClaudeCodeBackend::new(exe);
    let go = |turn: AgentTurn| {
        let mut events = Vec::new();
        backend
            .run_turn(turn, &AtomicBool::new(false), &mut |event| {
                events.push(event)
            })
            .expect("the turn succeeds");
        events
    };
    let turn = |messages: Vec<ChatMessage>, resume: Option<String>| AgentTurn {
        model: "haiku".into(),
        system: "Answer exactly as asked.".into(),
        messages,
        mcp: None,
        resume,
    };
    let first = go(turn(
        vec![ChatMessage::user(
            "Remember this code word: zebra-7431. Reply with the single word: ok",
        )],
        None,
    ));
    let id = first
        .iter()
        .find_map(|event| match event {
            AgentEvent::Session(id) => Some(id.clone()),
            _ => None,
        })
        .expect("the CLI reports its session");
    // Only the question is sent: what answers it comes from the session.
    let second = go(turn(
        vec![ChatMessage::user(
            "What was the code word? Reply with only the code word.",
        )],
        Some(id.clone()),
    ));
    println!("second: {:?}", text_of(&second));
    for event in first.iter().chain(&second) {
        if let AgentEvent::Usage(usage) = event {
            println!("usage: {usage:?}");
        }
    }
    assert!(text_of(&second).to_lowercase().contains("zebra-7431"));
    assert!(
        second
            .iter()
            .any(|event| matches!(event, AgentEvent::Session(_)))
    );
    // A session the CLI does not have falls back to the replay, in the same turn.
    let third = go(turn(
        vec![
            ChatMessage::user(
                "Remember this code word: zebra-7431. Reply with the single word: ok",
            ),
            ChatMessage::assistant("ok"),
            ChatMessage::user("What was the code word? Reply with only the code word."),
        ],
        Some("00000000-0000-4000-8000-000000000000".into()),
    ));
    assert!(text_of(&third).to_lowercase().contains("zebra-7431"));
    assert_eq!(third.last(), Some(&AgentEvent::RunFinished));
}

/// A real turn with web tools: `cargo test claude_code_live_web_search -- --ignored --nocapture`.
#[test]
#[ignore = "needs the claude CLI signed in to a subscription and the internet"]
fn claude_code_live_web_search() {
    let exe = locate::locate(None).expect("claude is installed");
    let backend = ClaudeCodeBackend::new(exe).with_web_tools(true);
    let turn = AgentTurn {
        model: "haiku".into(),
        system: "Use web search for news. Answer in one line.".into(),
        messages: vec![ChatMessage::user(
            "search the web for today's bitcoin price news, answer in one line",
        )],
        mcp: None,
        resume: None,
    };
    let mut events = Vec::new();
    backend
        .run_turn(turn, &AtomicBool::new(false), &mut |event| {
            events.push(event)
        })
        .expect("the turn succeeds");
    let tools: Vec<String> = events
        .iter()
        .filter_map(|event| match event {
            AgentEvent::ToolStart { name, input, .. } => Some(format!("{name} {input}")),
            _ => None,
        })
        .collect();
    println!("tools: {tools:?}\nanswer: {}", text_of(&events));
    assert!(
        tools.iter().any(|tool| tool.starts_with("WebSearch")),
        "{tools:?}"
    );
}

fn usage_of(events: &[AgentEvent]) -> Vec<&TurnUsage> {
    events
        .iter()
        .filter_map(|event| match event {
            AgentEvent::Usage(usage) => Some(usage),
            _ => None,
        })
        .collect()
}

#[test]
fn a_result_reports_the_usage_of_each_model_and_the_last_context() {
    let (events, _) = play(MOCK, false);
    let usage = usage_of(&events);
    assert_eq!(usage.len(), 1);
    let turn = usage[0];
    assert_eq!(turn.models.len(), 1);
    let haiku = &turn.models[0];
    assert_eq!(haiku.model, "claude-haiku-5-5");
    assert_eq!(
        (
            haiku.input,
            haiku.output,
            haiku.cache_read,
            haiku.cache_write
        ),
        (4, 462, 5592, 6080)
    );
    assert!((haiku.cost_usd - 0.00150332).abs() < 1e-9);
    // The last assistant message read 2 + 488 + 5592 tokens.
    assert_eq!(turn.context, 6082);
    let (events, _) = play(DRAWINGS, false);
    assert_eq!(usage_of(&events)[0].context, 2 + 318 + 18554);
}

#[test]
fn a_result_without_model_usage_falls_back_to_the_summed_usage() {
    let (events, _) = run(&[json!({
        "type": "result", "subtype": "success", "is_error": false,
        "total_cost_usd": 0.5,
        "usage": {"input_tokens": 10, "output_tokens": 20,
                  "cache_read_input_tokens": 30, "cache_creation_input_tokens": 40},
    })]);
    let turn = usage_of(&events)[0];
    assert_eq!(turn.models.len(), 1);
    assert_eq!(turn.models[0].tokens(), 100);
    assert_eq!(turn.context, 80);
    let (events, _) = run(&[json!({"type": "result", "subtype": "success", "is_error": false})]);
    assert!(usage_of(&events).is_empty());
}

#[test]
fn a_limit_warning_and_a_rejection_are_events_and_allowed_is_not() {
    let (events, _) = run(&[
        json!({"type": "rate_limit_event", "rate_limit_info": {"status": "allowed", "resetsAt": 5}}),
        json!({"type": "rate_limit_event", "rate_limit_info": {"status": "allowed_warning", "resetsAt": 1795428600}}),
        json!({"type": "rate_limit_event", "rate_limit_info": {"status": "rejected"}}),
    ]);
    assert_eq!(
        events,
        vec![
            AgentEvent::RateLimit(LimitNotice {
                rejected: false,
                resets_at: Some(1_795_428_600),
                ..Default::default()
            }),
            AgentEvent::RateLimit(LimitNotice {
                rejected: true,
                resets_at: None,
                ..Default::default()
            }),
        ]
    );
    // The type and the share used come from the rate limit event.
    let (events, _) = run(&[
        json!({"type": "rate_limit_event", "rate_limit_info": {
            "rateLimitType": "five_hour", "resetsAt": 1795466400, "status": "allowed_warning",
            "surpassedThreshold": 0.9,
            "unifiedWindows": {"five_hour": {"resetsAt": 1795466400, "status": "allowed_warning", "utilization": 0.93}}}}),
        json!({"type": "rate_limit_event", "rate_limit_info": {
            "rateLimitType": "seven_day", "resetsAt": 1795700000, "status": "allowed_warning",
            "surpassedThreshold": 0.75}}),
    ]);
    assert_eq!(
        events,
        vec![
            AgentEvent::RateLimit(LimitNotice {
                rejected: false,
                resets_at: Some(1_795_466_400),
                window: LimitWindow::FiveHour,
                used: Some(93),
            }),
            AgentEvent::RateLimit(LimitNotice {
                rejected: false,
                resets_at: Some(1_795_700_000),
                window: LimitWindow::Weekly,
                used: Some(75),
            }),
        ]
    );
    // The captured `allowed` event of a real turn raises nothing.
    let (events, _) = play(MOCK, false);
    assert!(!events.iter().any(|e| matches!(e, AgentEvent::RateLimit(_))));
}
