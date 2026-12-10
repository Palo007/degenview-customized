//! The chart co-pilot's session credential over a real loopback socket: what it may call, that it
//! stops working with its grant, and that it always asks before a delete.

use super::{Harness, call, error_code, rpc, tool_names};
use crate::mcp::session::{COPILOT_CLIENT_NAME, SessionGrant, copilot_permissions};
use crate::mcp::tools::tools_allowed_by;
use crate::model::mcp::Permission;
use serde_json::json;

fn session(harness: &Harness) -> (String, SessionGrant) {
    let mut grant = harness
        .shared
        .grant_session(COPILOT_CLIENT_NAME, copilot_permissions())
        .unwrap();
    let token = grant.take_token().unwrap();
    (token, grant)
}

/// Calls `tool` as the co-pilot, which holds the call for the user's answer: waits for the question
/// to be raised, says no to it and returns the call's result, with the question as it was put.
fn asked_and_declined(
    harness: &Harness,
    token: &str,
    tool: &'static str,
    arguments: serde_json::Value,
) -> (serde_json::Value, crate::mcp::confirm::PendingView) {
    let url = harness.url();
    let token = token.to_owned();
    let call = std::thread::spawn(move || call(&url, &token, tool, arguments));
    let view = loop {
        let open = harness.confirmations().pending(std::time::Instant::now());
        if let Some(view) = open.into_iter().next() {
            break view;
        }
        assert!(
            !call.is_finished(),
            "the call answered before anyone was asked"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    assert!(!call.is_finished(), "the call waits for the answer");
    harness
        .confirmations()
        .deny(std::time::Instant::now(), view.id);
    (call.join().unwrap(), view)
}

#[test]
fn a_session_sees_and_may_call_exactly_the_co_pilot_tools_and_only_while_it_lives() {
    let harness = Harness::start(&[]);
    let url = harness.url();
    let (token, grant) = session(&harness);

    assert_eq!(
        tool_names(&url, &token),
        tools_allowed_by(&copilot_permissions())
    );
    let listed = call(&url, &token, "degenview_list_workspaces", json!({}));
    assert_eq!(listed["isError"], json!(false), "{listed}");
    // A tool outside the set is refused whatever its name, and nothing runs.
    let refused = call(
        &url,
        &token,
        "degenview_add_chart",
        json!({"workspace_id": "1", "source": "binance", "symbol": "BTCUSDT"}),
    );
    assert_eq!(error_code(&refused), "PERMISSION_DENIED");
    assert!(harness.added.lock().unwrap().is_empty());

    drop(grant);
    let reply = rpc(&url, Some(&token), "tools/list", json!({}));
    assert_eq!(reply.status, 401, "{}", reply.body);
}

#[test]
fn a_session_is_asked_about_a_delete_even_when_the_setting_is_off() {
    let harness = Harness::start(&[]);
    harness.require_confirmation(false);
    let (token, _grant) = session(&harness);
    let (result, view) = asked_and_declined(
        &harness,
        &token,
        "degenview_delete_drawings",
        json!({"workspace_id": "1", "chart_id": "2", "drawing_ids": ["1"]}),
    );
    assert_eq!(error_code(&result), "CONFIRMATION_DENIED");
    assert!(!view.summary.line().is_empty());
}

#[test]
fn a_session_writes_a_script_draft_unasked_but_is_asked_before_saving_applying_or_removing() {
    let harness = Harness::start(&[]);
    harness.require_confirmation(false);
    let url = harness.url();
    let script_id = super::seed_script(
        &harness,
        "SMA cross",
        "//@version=6\nindicator(\"x\")\nplot(close)\n",
    );
    let (token, _grant) = session(&harness);
    let read = call(
        &url,
        &token,
        "degenview_get_pine_script",
        json!({"script_id": script_id, "version": "saved"}),
    );
    assert_eq!(read["isError"], json!(false), "{read}");
    let revision = read["structuredContent"]["source_hash"]
        .as_str()
        .unwrap()
        .to_owned();
    // The draft goes in with no question and compiles.
    let draft = call(
        &url,
        &token,
        "degenview_update_pine_script",
        json!({
            "script_id": script_id,
            "expected_revision": revision,
            "source": "//@version=6\nindicator(\"x\")\nplot(close * 2)\n",
        }),
    );
    assert_eq!(draft["isError"], json!(false), "{draft}");
    assert!(
        harness
            .confirmations()
            .pending(std::time::Instant::now())
            .is_empty()
    );
    let revision = draft["structuredContent"]["revision"]
        .as_str()
        .unwrap()
        .to_owned();
    let compiled = call(
        &url,
        &token,
        "degenview_compile_pine_script",
        json!({"script_id": script_id, "version": "draft"}),
    );
    assert_eq!(compiled["isError"], json!(false), "{compiled}");
    // Saving, applying and removing each wait for the user, and nothing ran when they decline.
    let chart = json!({"workspace_id": "1", "chart_id": "2"});
    let mut apply = chart.clone();
    apply["script_id"] = json!(script_id);
    let mut remove = chart;
    remove["instance_id"] = json!("1");
    for (tool, arguments) in [
        (
            "degenview_save_pine_script",
            json!({"script_id": script_id, "expected_revision": revision}),
        ),
        ("degenview_add_pine_script_to_chart", apply),
        ("degenview_remove_pine_instance", remove),
    ] {
        let (result, view) = asked_and_declined(&harness, &token, tool, arguments);
        assert_eq!(error_code(&result), "CONFIRMATION_DENIED", "{tool}");
        assert!(!view.summary.line().is_empty(), "{tool}");
    }
    assert_eq!(*harness.stub.pine_calls.lock().unwrap(), ["edit"]);
    assert!(harness.stub.applied.lock().unwrap().is_empty());
}

#[test]
fn a_session_saves_and_applies_a_script_after_the_user_approves() {
    let harness = Harness::start(&[]);
    let url = harness.url();
    let script_id = super::seed_script(
        &harness,
        "SMA cross",
        "//@version=6\nindicator(\"x\")\nplot(close)\n",
    );
    let (token, _grant) = session(&harness);
    let draft = call(
        &url,
        &token,
        "degenview_update_pine_script",
        json!({
            "script_id": script_id,
            "expected_revision": call(&url, &token, "degenview_get_pine_script",
                json!({"script_id": script_id, "version": "saved"}))["structuredContent"]["source_hash"],
            "source": "//@version=6\nindicator(\"x\")\nplot(close * 2)\n",
        }),
    );
    assert_eq!(draft["isError"], json!(false), "{draft}");
    let revision = draft["structuredContent"]["revision"]
        .as_str()
        .unwrap()
        .to_owned();
    let chart = json!({"workspace_id": "1", "chart_id": "2", "script_id": script_id});
    for (tool, arguments) in [
        (
            "degenview_save_pine_script",
            json!({"script_id": script_id, "expected_revision": revision}),
        ),
        ("degenview_add_pine_script_to_chart", chart),
    ] {
        let (url2, token2) = (url.clone(), token.clone());
        let call = std::thread::spawn(move || call(&url2, &token2, tool, arguments));
        let give_up = std::time::Instant::now() + std::time::Duration::from_secs(8);
        while !call.is_finished() {
            assert!(
                std::time::Instant::now() < give_up,
                "{tool} hung: pine {:?}",
                harness.stub.pine_calls.lock().unwrap()
            );
            let open = harness.confirmations().pending(std::time::Instant::now());
            for view in open {
                harness
                    .confirmations()
                    .approve(std::time::Instant::now(), view.id);
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let result = call.join().unwrap();
        assert_eq!(result["isError"], json!(false), "{tool}: {result}");
    }
}

#[test]
fn the_private_session_listener_refuses_a_persisted_clients_token() {
    let harness = Harness::start(&[("local", "l-tok", &[Permission::ChartsRead])]);
    let url = harness.url();
    let ok = rpc(&url, Some("l-tok"), "tools/list", json!({}));
    assert_eq!(ok.status, 200, "{}", ok.body);
    let (token, _grant) = session(&harness);
    harness.shared.set_sessions_only(true);
    let refused = rpc(&url, Some("l-tok"), "tools/list", json!({}));
    assert_eq!(refused.status, 401, "{}", refused.body);
    let session_ok = rpc(&url, Some(&token), "tools/list", json!({}));
    assert_eq!(session_ok.status, 200, "{}", session_ok.body);
    harness.shared.set_sessions_only(false);
    assert_eq!(
        rpc(&url, Some("l-tok"), "tools/list", json!({})).status,
        200
    );
}

#[test]
fn a_session_is_asked_about_removing_an_indicator_that_a_local_client_runs_unasked() {
    let harness = Harness::start(&[("local", "l-tok", &[Permission::ChartsIndicatorsWrite])]);
    harness.require_confirmation(false);
    let url = harness.url();
    let args = json!({"workspace_id": "1", "chart_id": "2", "indicator": "rsi"});
    let tool = "degenview_remove_indicator";
    let local = call(&url, "l-tok", tool, args.clone());
    assert_eq!(local["isError"], json!(false), "{local}");
    let (token, _grant) = session(&harness);
    let (result, _) = asked_and_declined(&harness, &token, tool, args);
    assert_eq!(error_code(&result), "CONFIRMATION_DENIED");
}

#[test]
fn a_session_is_audited_under_the_co_pilots_name_and_never_listed_as_a_client() {
    let harness = Harness::start(&[]);
    let url = harness.url();
    let (token, _grant) = session(&harness);
    call(&url, &token, "degenview_list_workspaces", json!({}));
    assert!(harness.shared.clients().is_empty());
    let rows = harness.shared.audit().take(crate::clock::now_ms(), true);
    assert!(
        rows.iter()
            .any(|row| row.client_name == COPILOT_CLIENT_NAME),
        "{rows:?}"
    );
}

/// A real turn on the signed-in CLI against this server, with the model asked to call one
/// read-only tool: `cargo test co_pilot_live_tool_turn -- --ignored`.
#[test]
#[ignore = "needs the claude CLI signed in to a subscription"]
fn co_pilot_live_tool_turn() {
    use crate::model::copilot::AgentEvent;
    use crate::service::llm::ChatMessage;
    use crate::service::llm::backend::{AgentBackend, AgentTurn, McpLink};
    use crate::service::llm::claude_code::{ClaudeCodeBackend, locate};
    use std::sync::atomic::AtomicBool;

    let harness = Harness::start(&[]);
    let (token, _grant) = session(&harness);
    let backend = ClaudeCodeBackend::new(locate::locate(None).expect("claude is installed"));
    let turn = AgentTurn {
        model: "haiku".into(),
        system: "Use the tools you are given. Reply in one short sentence.".into(),
        messages: vec![ChatMessage::user(
            "Call the degenview_list_workspaces tool once, then say how many workspaces you saw.",
        )],
        mcp: Some(McpLink {
            url: harness.url(),
            token,
            allowed_tools: tools_allowed_by(&copilot_permissions()),
            read_tools: tools_allowed_by(&crate::mcp::session::helper_permissions()),
        }),
        resume: None,
    };
    let mut events = Vec::new();
    backend
        .run_turn(turn, &AtomicBool::new(false), &mut |event| {
            events.push(event)
        })
        .expect("the turn succeeds");
    let started = events.iter().find_map(|event| match event {
        AgentEvent::ToolStart { name, call_id, .. } => Some((name.clone(), call_id.clone())),
        _ => None,
    });
    let (name, call_id) = started.expect("the model called a tool");
    assert_eq!(name, "degenview_list_workspaces");
    assert!(events.iter().any(|event| matches!(
        event,
        AgentEvent::ToolResult { call_id: id, error: None, .. } if *id == call_id
    )));
    assert_eq!(events.last(), Some(&AgentEvent::RunFinished));
}

/// A real turn on the signed-in CLI that asks to draw one horizontal line: the call waits for the
/// user's answer, the test approves the question the way the pane would, and the one drawing is
/// there afterwards (the model does not repeat the call):
/// `cargo test co_pilot_live_draw -- --ignored`.
#[test]
#[ignore = "needs the claude CLI signed in to a subscription"]
fn co_pilot_live_draw_after_one_approval() {
    use crate::host::copilot::{ChartContext, FocusedChart};
    use crate::model::copilot::{AgentEvent, Transcript};
    use crate::service::llm::backend::{AgentBackend, McpLink};
    use crate::service::llm::claude_code::{ClaudeCodeBackend, locate};
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, Instant};

    let harness = Harness::start(&[]);
    let (token, _grant) = session(&harness);
    let backend = ClaudeCodeBackend::new(locate::locate(None).expect("claude is installed"));
    let mut transcript = Transcript::default();
    transcript.push_user(
        "Draw one horizontal line at the last close of this chart, then say what you drew.",
        0,
    );
    let context = ChartContext {
        workspace_id: "1".into(),
        chart: Some(FocusedChart {
            chart_id: "2".into(),
            market: "BTCUSDT on Binance".into(),
            timeframe: "1d".into(),
            ..Default::default()
        }),
    };
    let mut turn = crate::host::copilot::turn(&transcript, "haiku".into(), Some(&context));
    turn.mcp = Some(McpLink {
        url: harness.url(),
        token,
        allowed_tools: tools_allowed_by(&copilot_permissions()),
        read_tools: tools_allowed_by(&crate::mcp::session::helper_permissions()),
    });
    let mut events = Vec::new();
    let mut approved = 0;
    let cancel = AtomicBool::new(false);
    let outcome = std::thread::scope(|scope| {
        let turn_thread =
            scope.spawn(|| backend.run_turn(turn, &cancel, &mut |event| events.push(event)));
        let give_up = Instant::now() + Duration::from_secs(240);
        while !turn_thread.is_finished() {
            assert!(Instant::now() < give_up, "the turn did not end");
            let open = harness.confirmations().pending(Instant::now());
            for view in open {
                harness.confirmations().approve(Instant::now(), view.id);
                approved += 1;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        turn_thread.join().unwrap()
    });
    outcome.expect("the turn succeeds");
    let added = harness
        .draw_calls()
        .iter()
        .filter(|call| call.as_str() == "add")
        .count();
    let drawn = harness.stub.chart.lock().unwrap().drawings.len();
    assert_eq!(approved, 1, "one question, answered once: {events:?}");
    assert_eq!(added, 1, "the call ran once: {:?}", harness.draw_calls());
    assert_eq!(drawn, 1, "one drawing exists");
    assert_eq!(events.last(), Some(&AgentEvent::RunFinished));
}

/// A real turn with the Haiku helpers: the model is asked to have the chart reader fetch candles.
/// The helper runs on Haiku, its read-only tool calls are told under its task, nothing is drawn,
/// and the run log holds the argv and both directions without the credential:
/// `cargo test co_pilot_live_helper_turn -- --ignored --nocapture`.
#[test]
#[ignore = "needs the claude CLI signed in to a subscription"]
fn co_pilot_live_helper_turn() {
    use crate::host::copilot::{ChartContext, FocusedChart};
    use crate::model::copilot::{AgentEvent, Transcript};
    use crate::service::llm::backend::{AgentBackend, McpLink};
    use crate::service::llm::claude_code::{ClaudeCodeBackend, locate, runlog};
    use std::sync::atomic::AtomicBool;

    let harness = Harness::start(&[]);
    let (token, _grant) = session(&harness);
    let root = std::env::temp_dir().join(format!("dv-live-logs-{}", std::process::id()));
    let path = runlog::next_path(&root, "live", crate::clock::now_ms());
    let backend = ClaudeCodeBackend::new(locate::locate(None).expect("claude is installed"))
        .with_helpers(true)
        .with_run_log(Some(path.clone()));
    let mut transcript = Transcript::default();
    transcript.push_user(
        "Use the chart-reader helper to fetch the last 50 candles of the focused chart and give \
me the summary (high, low, last close). Do not draw anything.",
        0,
    );
    let context = ChartContext {
        workspace_id: "1".into(),
        chart: Some(FocusedChart {
            chart_id: "2".into(),
            market: "BTCUSDT on Binance".into(),
            timeframe: "1d".into(),
            ..Default::default()
        }),
    };
    let mut turn = crate::host::copilot::turn(&transcript, "sonnet".into(), Some(&context));
    turn.system = crate::host::copilot::with_helpers(turn.system, false);
    turn.mcp = Some(McpLink {
        url: harness.url(),
        token: token.clone(),
        allowed_tools: tools_allowed_by(&copilot_permissions()),
        read_tools: tools_allowed_by(&crate::mcp::session::helper_permissions()),
    });
    let mut events = Vec::new();
    backend
        .run_turn(turn, &AtomicBool::new(false), &mut |event| {
            events.push(event)
        })
        .expect("the turn succeeds");
    let (call_id, agent) = events
        .iter()
        .find_map(|event| match event {
            AgentEvent::HelperStart { call_id, agent, .. } => {
                Some((call_id.clone(), agent.clone()))
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("the model started no helper: {events:?}"));
    assert_eq!(agent, "chart-reader");
    let model = events.iter().find_map(|event| match event {
        AgentEvent::HelperModel { call_id: id, model } if *id == call_id => Some(model.clone()),
        _ => None,
    });
    assert!(
        model.as_deref().is_some_and(|m| m.contains("haiku")),
        "{model:?}"
    );
    let nested: Vec<&str> = events
        .iter()
        .filter_map(|event| match event {
            AgentEvent::SubToolStart { parent, name, .. } if *parent == call_id => {
                Some(name.as_str())
            }
            _ => None,
        })
        .collect();
    assert!(!nested.is_empty(), "the helper made no calls: {events:?}");
    println!("helper calls: {nested:?}");
    for name in &nested {
        assert!(
            tools_allowed_by(&crate::mcp::session::helper_permissions())
                .contains(&(*name).to_owned()),
            "{name} is not a read tool"
        );
    }
    let calls = harness.draw_calls();
    println!("drawing-service calls: {calls:?}");
    assert!(
        calls
            .iter()
            .all(|call| matches!(call.as_str(), "list" | "candles")),
        "something besides reading reached the drawings: {calls:?}"
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event, AgentEvent::HelperDone { .. }))
    );
    let usage = events.iter().find_map(|event| match event {
        AgentEvent::Usage(usage) => Some(
            usage
                .models
                .iter()
                .map(|m| m.model.clone())
                .collect::<Vec<_>>(),
        ),
        _ => None,
    });
    println!("models in the usage: {usage:?}");
    assert!(usage.is_some_and(|models| models.iter().any(|m| m.contains("haiku"))));
    assert_eq!(events.last(), Some(&AgentEvent::RunFinished));
    let log = std::fs::read_to_string(&path).expect("the run log was written");
    assert!(
        log.contains("\"dir\":\"argv\"")
            && log.contains("\"dir\":\"in\"")
            && log.contains("\"dir\":\"out\"")
    );
    assert!(!log.contains(&token), "the log holds the credential");
    println!("run log: {} ({} bytes)", path.display(), log.len());
    let _ = std::fs::remove_dir_all(&root);
}

/// A real turn on the signed-in CLI that draws an Elliott impulse and a parallel channel with
/// one approval: `cargo test co_pilot_live_draw_advanced -- --ignored`.
#[test]
#[ignore = "needs the claude CLI signed in to a subscription"]
fn co_pilot_live_draw_advanced_after_one_approval() {
    use crate::host::copilot::{ChartContext, FocusedChart};
    use crate::model::copilot::{AgentEvent, Transcript};
    use crate::service::llm::backend::{AgentBackend, McpLink};
    use crate::service::llm::claude_code::{ClaudeCodeBackend, locate};
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, Instant};

    let harness = Harness::start(&[]);
    let (token, _grant) = session(&harness);
    let backend = ClaudeCodeBackend::new(locate::locate(None).expect("claude is installed"));
    let mut transcript = Transcript::default();
    transcript.push_user(
        "In ONE degenview_add_drawings call, draw an elliott_impulse (6 points in `points`: 2025-10-21 at 100, 2025-10-24 at 110, 2025-10-26 at 104, 2025-10-30 at 125, 2025-11-02 at 115, 2025-11-06 at 130, degree minor, color #FF9800, text_color #00AA00) and a parallel_channel (3 points in `points`: 2025-10-21 at 100, 2025-10-30 at 120, 2025-10-21 at 108). Do not check anything first. Then say what you drew.",
        0,
    );
    let context = ChartContext {
        workspace_id: "1".into(),
        chart: Some(FocusedChart {
            chart_id: "2".into(),
            market: "BTCUSDT on Binance".into(),
            timeframe: "1d".into(),
            ..Default::default()
        }),
    };
    let mut turn = crate::host::copilot::turn(&transcript, "haiku".into(), Some(&context));
    turn.mcp = Some(McpLink {
        url: harness.url(),
        token,
        allowed_tools: tools_allowed_by(&copilot_permissions()),
        read_tools: tools_allowed_by(&crate::mcp::session::helper_permissions()),
    });
    let mut events = Vec::new();
    let mut approved = 0;
    let cancel = AtomicBool::new(false);
    let outcome = std::thread::scope(|scope| {
        let turn_thread =
            scope.spawn(|| backend.run_turn(turn, &cancel, &mut |event| events.push(event)));
        let give_up = Instant::now() + Duration::from_secs(240);
        while !turn_thread.is_finished() {
            assert!(Instant::now() < give_up, "the turn did not end");
            let open = harness.confirmations().pending(Instant::now());
            for view in open {
                harness.confirmations().approve(Instant::now(), view.id);
                approved += 1;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        turn_thread.join().unwrap()
    });
    outcome.expect("the turn succeeds");
    let tools: Vec<String> = harness
        .stub
        .chart
        .lock()
        .unwrap()
        .drawings
        .iter()
        .filter_map(|drawing| drawing.tool())
        .map(crate::mcp::chart::data::tool_name)
        .collect();
    assert_eq!(approved, 1, "one question, answered once: {events:?}");
    assert!(tools.contains(&"elliott_impulse".to_owned()), "{tools:?}");
    assert!(tools.contains(&"parallel_channel".to_owned()), "{tools:?}");
    assert_eq!(events.last(), Some(&AgentEvent::RunFinished));
}

/// A real turn on the signed-in CLI that asks for one news note: the call waits for the user's
/// answer, the test approves the question the way the pane would, and the one note is there
/// afterwards: `cargo test co_pilot_live_news_note -- --ignored`.
#[test]
#[ignore = "needs the claude CLI signed in to a subscription"]
fn co_pilot_live_news_note_after_one_approval() {
    use crate::host::copilot::{ChartContext, FocusedChart};
    use crate::model::copilot::{AgentEvent, Transcript};
    use crate::service::llm::backend::{AgentBackend, McpLink};
    use crate::service::llm::claude_code::{ClaudeCodeBackend, locate};
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, Instant};

    let harness = Harness::start(&[]);
    let (token, _grant) = session(&harness);
    let backend = ClaudeCodeBackend::new(locate::locate(None).expect("claude is installed"));
    let mut transcript = Transcript::default();
    transcript.push_user(
        "Add exactly one news note to this chart with degenview_add_news_notes: time 2025-10-25T00:00:00Z, title \"Oct 25: test event, +1%\", body \"A test note.\", one source (title \"Example\", url https://example.com/test), sentiment 0.5. Then say what you added.",
        0,
    );
    let context = ChartContext {
        workspace_id: "1".into(),
        chart: Some(FocusedChart {
            chart_id: "2".into(),
            market: "BTCUSDT on Binance".into(),
            timeframe: "1d".into(),
            ..Default::default()
        }),
    };
    let mut turn = crate::host::copilot::turn(&transcript, "haiku".into(), Some(&context));
    turn.mcp = Some(McpLink {
        url: harness.url(),
        token,
        allowed_tools: tools_allowed_by(&copilot_permissions()),
        read_tools: tools_allowed_by(&crate::mcp::session::helper_permissions()),
    });
    let mut events = Vec::new();
    let mut approved = 0;
    let cancel = AtomicBool::new(false);
    let outcome = std::thread::scope(|scope| {
        let turn_thread =
            scope.spawn(|| backend.run_turn(turn, &cancel, &mut |event| events.push(event)));
        let give_up = Instant::now() + Duration::from_secs(240);
        while !turn_thread.is_finished() {
            assert!(Instant::now() < give_up, "the turn did not end");
            let open = harness.confirmations().pending(Instant::now());
            for view in open {
                harness.confirmations().approve(Instant::now(), view.id);
                approved += 1;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        turn_thread.join().unwrap()
    });
    outcome.expect("the turn succeeds");
    let added = harness
        .draw_calls()
        .iter()
        .filter(|call| call.as_str() == "news")
        .count();
    let drawn = harness.stub.chart.lock().unwrap().drawings.len();
    assert_eq!(approved, 1, "one question, answered once: {events:?}");
    assert_eq!(added, 1, "the call ran once: {:?}", harness.draw_calls());
    assert_eq!(drawn, 1, "one news note exists");
    let held = harness.stub.chart.lock().unwrap();
    assert!(
        matches!(
            held.drawings[0].geometry(),
            Some(crate::model::Geometry::News { .. })
        ),
        "it is a news note: {:?}",
        held.drawings[0]
    );
    assert_eq!(events.last(), Some(&AgentEvent::RunFinished));
}

/// A real turn on the signed-in CLI that writes a small SMA-cross strategy into an existing
/// script, compiles it, saves it and applies it to the chart (each after the user's answer, given
/// the way the pane would) and reads the report. The stub app has no backtest, so the report says
/// so: the model must say that too and quote no number:
/// `cargo test co_pilot_live_strategy -- --ignored --nocapture`.
#[test]
#[ignore = "needs the claude CLI signed in to a subscription"]
fn co_pilot_live_strategy_loop() {
    use crate::host::copilot::{ChartContext, FocusedChart};
    use crate::model::copilot::{AgentEvent, Transcript};
    use crate::model::pine::script::ScriptType;
    use crate::service::llm::backend::{AgentBackend, McpLink};
    use crate::service::llm::claude_code::{ClaudeCodeBackend, locate};
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, Instant};

    let harness = Harness::start(&[]);
    let script_id = {
        let mut store = super::script_store_at(&harness.scripts_root);
        store
            .create(
                "SMA cross",
                ScriptType::Strategy,
                Some("//@version=6\nstrategy(\"SMA cross\")\n"),
                true,
            )
            .unwrap()
            .id
    };
    let (token, _grant) = session(&harness);
    let backend = ClaudeCodeBackend::new(locate::locate(None).expect("claude is installed"));
    let mut transcript = Transcript::default();
    transcript.push_user(
        &format!(
            "Script {script_id} is an empty strategy called SMA cross. Write a tiny Pine v6 \
             strategy in it: go long when the 10 bar SMA of the close crosses over the 30 bar \
             SMA, close the position when it crosses under. Compile it, fix any error, save it, \
             apply it to this chart, then read its report and tell me what the report says."
        ),
        0,
    );
    let context = ChartContext {
        workspace_id: "1".into(),
        chart: Some(FocusedChart {
            chart_id: "2".into(),
            market: "BTCUSDT on Binance".into(),
            timeframe: "1d".into(),
            ..Default::default()
        }),
    };
    let mut turn = crate::host::copilot::turn(&transcript, "haiku".into(), Some(&context));
    turn.mcp = Some(McpLink {
        url: harness.url(),
        token,
        allowed_tools: tools_allowed_by(&copilot_permissions()),
        read_tools: tools_allowed_by(&crate::mcp::session::helper_permissions()),
    });
    let mut events = Vec::new();
    let mut asked = Vec::new();
    let cancel = AtomicBool::new(false);
    let outcome = std::thread::scope(|scope| {
        let turn_thread =
            scope.spawn(|| backend.run_turn(turn, &cancel, &mut |event| events.push(event)));
        let give_up = Instant::now() + Duration::from_secs(420);
        while !turn_thread.is_finished() {
            assert!(Instant::now() < give_up, "the turn did not end");
            // Bound first: a guard in the `for` head would live through the loop and deadlock approve.
            let open = harness.confirmations().pending(Instant::now());
            for view in open {
                asked.push(view.summary.line());
                harness.confirmations().approve(Instant::now(), view.id);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        turn_thread.join().unwrap()
    });
    outcome.expect("the turn succeeds");
    let names: Vec<String> = events
        .iter()
        .filter_map(|event| match event {
            AgentEvent::ToolStart { name, .. } => Some(name.clone()),
            _ => None,
        })
        .collect();
    let called = |tool: &str| names.iter().any(|name| name.ends_with(tool));
    assert!(called("update_pine_script"), "{names:?}");
    assert!(called("compile_pine_script"), "{names:?}");
    assert!(called("get_pine_report"), "{names:?}");
    // Saving and applying each asked once; the draft and the report did not.
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert_eq!(
        harness.stub.applied.lock().unwrap().len(),
        1,
        "the script was applied once: {names:?}"
    );
    assert_eq!(events.last(), Some(&AgentEvent::RunFinished));
    println!("tools: {names:?}\nasked: {asked:?}");
}

/// A real turn on the signed-in CLI that does a small Elliott analysis of the fixture chart: it
/// validates a count with the checker or the projections tool, plans the drawings with
/// `degenview_plan_elliott_drawings` and sends the plan in ONE add call, with its folder, after
/// one approval: `cargo test co_pilot_live_elliott -- --ignored --nocapture`.
#[test]
#[ignore = "needs the claude CLI signed in to a subscription"]
fn co_pilot_live_elliott() {
    use crate::host::copilot::{ChartContext, FocusedChart};
    use crate::model::copilot::{AgentEvent, Transcript};
    use crate::service::llm::backend::{AgentBackend, McpLink};
    use crate::service::llm::claude_code::{ClaudeCodeBackend, locate};
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, Instant};

    let harness = Harness::start(&[]);
    let (token, _grant) = session(&harness);
    let backend = ClaudeCodeBackend::new(locate::locate(None).expect("claude is installed"));
    let mut transcript = Transcript::default();
    transcript.push_user(
        "Do a short Elliott wave analysis of this chart on its own timeframe only (do not read \
         other timeframes). Read the pivots with degenview_chart_features, propose a count, \
         validate it with degenview_elliott_check (a count in progress: \
         degenview_elliott_projections), then plan ONE primary scenario and ONE alternate with \
         degenview_plan_elliott_drawings and send the folder and drawings it returns unchanged \
         in a single degenview_add_drawings call. Then say in three lines what you drew.",
        0,
    );
    let context = ChartContext {
        workspace_id: "1".into(),
        chart: Some(FocusedChart {
            chart_id: "2".into(),
            market: "BTCUSDT on Binance".into(),
            timeframe: "1d".into(),
            ..Default::default()
        }),
    };
    let mut turn = crate::host::copilot::turn(&transcript, "haiku".into(), Some(&context));
    turn.mcp = Some(McpLink {
        url: harness.url(),
        token,
        allowed_tools: tools_allowed_by(&copilot_permissions()),
        read_tools: tools_allowed_by(&crate::mcp::session::helper_permissions()),
    });
    let mut events = Vec::new();
    let mut asked = Vec::new();
    let cancel = AtomicBool::new(false);
    let outcome = std::thread::scope(|scope| {
        let turn_thread =
            scope.spawn(|| backend.run_turn(turn, &cancel, &mut |event| events.push(event)));
        let give_up = Instant::now() + Duration::from_secs(420);
        while !turn_thread.is_finished() {
            assert!(Instant::now() < give_up, "the turn did not end");
            // Bound first: a guard in the `for` head would live through the loop and deadlock approve.
            let open = harness.confirmations().pending(Instant::now());
            for view in open {
                asked.push(view.summary.line());
                harness.confirmations().approve(Instant::now(), view.id);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        turn_thread.join().unwrap()
    });
    outcome.expect("the turn succeeds");
    let names: Vec<String> = events
        .iter()
        .filter_map(|event| match event {
            AgentEvent::ToolStart { name, .. } => Some(name.clone()),
            _ => None,
        })
        .collect();
    let called = |tool: &str| names.iter().any(|name| name.ends_with(tool));
    assert!(
        called("elliott_check") || called("elliott_projections"),
        "{names:?}"
    );
    assert!(called("plan_elliott_drawings"), "{names:?}");
    let added = harness
        .draw_calls()
        .iter()
        .filter(|c| c.as_str() == "add")
        .count();
    assert_eq!(
        added,
        1,
        "one add call: {:?} {names:?}",
        harness.draw_calls()
    );
    assert_eq!(asked.len(), 1, "{asked:?}");
    {
        let chart = harness.stub.chart.lock().unwrap();
        assert!(!chart.drawings.is_empty(), "{names:?}");
        let mut folders: Vec<(u64, String)> = Vec::new();
        for tag in chart
            .drawings
            .iter()
            .filter_map(|d| d.filing())
            .flat_map(|filing| filing.groups.iter())
        {
            if !folders.iter().any(|(id, _)| *id == tag.id) {
                folders.push((tag.id, tag.name.clone()));
            }
        }
        assert_eq!(folders.len(), 1, "{folders:?}");
        assert!(folders[0].1.starts_with("Elliott"), "{folders:?}");
        assert!(
            chart
                .drawings
                .iter()
                .all(|d| d.ai() && d.filing().is_some_and(|f| !f.groups.is_empty()))
        );
    }
    assert_eq!(events.last(), Some(&AgentEvent::RunFinished));
    println!("tools: {names:?}\nasked: {asked:?}");
}
