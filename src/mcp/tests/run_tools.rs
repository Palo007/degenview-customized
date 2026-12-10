//! The tools a run brings itself, over a real loopback socket: only its own credential lists or
//! reaches them, they answer as tools do, and a call that is given up on tells the tool.

use super::hardening::{cancel_message, start_call, wait_for_calls};
use super::{Harness, call, error_code, post, rpc, tool_names};
use crate::mcp::session::{
    PINE_ASSISTANT_CLIENT_NAME, RunToolAnswer, RunTools, SessionGrant, SessionOptions,
    pine_assistant_permissions,
};
use crate::model::mcp::Permission;
use crate::service::llm::ToolSpec;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Three tools: one that answers, one that fails, one that waits until it is told to stop.
#[derive(Default)]
struct Draft {
    told_to_stop: AtomicBool,
}

fn spec(name: &str) -> ToolSpec {
    ToolSpec {
        name: name.to_owned(),
        description: format!("The {name} tool."),
        schema: json!({"type": "object", "properties": {"text": {"type": "string"}}}),
    }
}

impl RunTools for Draft {
    fn specs(&self) -> Vec<ToolSpec> {
        ["draft_echo", "draft_fail", "draft_wait"]
            .map(spec)
            .to_vec()
    }

    fn call(&self, name: &str, input: Value, cancel: &AtomicBool) -> RunToolAnswer {
        match name {
            "draft_echo" => RunToolAnswer {
                content: format!("echo: {}", input["text"].as_str().unwrap_or_default()),
                is_error: false,
            },
            "draft_wait" => {
                let give_up = Instant::now() + Duration::from_secs(5);
                while !cancel.load(Ordering::Relaxed) && Instant::now() < give_up {
                    std::thread::sleep(Duration::from_millis(5));
                }
                self.told_to_stop
                    .store(cancel.load(Ordering::Relaxed), Ordering::Relaxed);
                RunToolAnswer {
                    content: "stopped".to_owned(),
                    is_error: false,
                }
            }
            _ => RunToolAnswer {
                content: "it failed".to_owned(),
                is_error: true,
            },
        }
    }
}

const USER: &[(&str, &str, &[Permission])] = &[("c1", "user-token", &Permission::ALL)];

fn run_session(harness: &Harness, tools: Arc<Draft>) -> (String, SessionGrant) {
    let mut grant = harness
        .shared
        .grant_session_for(
            PINE_ASSISTANT_CLIENT_NAME,
            pine_assistant_permissions(),
            SessionOptions {
                run_tools: Some(tools),
                ..SessionOptions::default()
            },
        )
        .unwrap();
    let token = grant.take_token().unwrap();
    (token, grant)
}

#[test]
fn a_run_lists_only_its_own_tools_and_they_answer() {
    let harness = Harness::start(USER);
    let url = harness.url();
    let (token, _grant) = run_session(&harness, Arc::new(Draft::default()));

    assert_eq!(
        tool_names(&url, &token),
        ["draft_echo", "draft_fail", "draft_wait"]
    );
    let listed = rpc(&url, Some(&token), "tools/list", json!({})).json();
    let echo = listed["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == json!("draft_echo"))
        .unwrap();
    assert_eq!(echo["description"], json!("The draft_echo tool."));
    assert_eq!(echo["inputSchema"]["type"], json!("object"));

    let answer = call(&url, &token, "draft_echo", json!({"text": "hi"}));
    assert_eq!(answer["isError"], json!(false), "{answer}");
    assert_eq!(answer["content"][0]["text"], json!("echo: hi"));
    let failed = call(&url, &token, "draft_fail", json!({}));
    assert_eq!(failed["isError"], json!(true), "{failed}");
    assert_eq!(failed["content"][0]["text"], json!("it failed"));
}

#[test]
fn a_run_with_no_permission_reaches_nothing_of_the_users() {
    let harness = Harness::start(USER);
    let url = harness.url();
    let (token, _grant) = run_session(&harness, Arc::new(Draft::default()));
    let refused = call(&url, &token, "degenview_list_workspaces", json!({}));
    assert_eq!(error_code(&refused), "PERMISSION_DENIED");
    let refused = call(
        &url,
        &token,
        "degenview_add_chart",
        json!({"workspace_id": "1", "source": "binance", "symbol": "BTCUSDT"}),
    );
    assert_eq!(error_code(&refused), "PERMISSION_DENIED");
    assert!(harness.added.lock().unwrap().is_empty());
}

#[test]
fn nobody_else_sees_or_reaches_a_runs_tools() {
    let harness = Harness::start(USER);
    let url = harness.url();
    let (token, _grant) = run_session(&harness, Arc::new(Draft::default()));
    let (other, _other_grant) = {
        let mut grant = harness
            .shared
            .grant_session(PINE_ASSISTANT_CLIENT_NAME, pine_assistant_permissions())
            .unwrap();
        (grant.take_token().unwrap(), grant)
    };
    assert_ne!(token, other);

    for stranger in ["user-token", other.as_str()] {
        assert!(
            tool_names(&url, stranger)
                .iter()
                .all(|name| !name.starts_with("draft_")),
            "{stranger} lists a run's tool"
        );
        let reply = rpc(
            &url,
            Some(stranger),
            "tools/call",
            json!({"name": "draft_echo", "arguments": {"text": "hi"}}),
        );
        assert!(
            reply.json()["error"]["message"]
                .as_str()
                .is_some_and(|message| message.contains("Unknown tool")),
            "{}",
            reply.body
        );
    }
}

#[test]
fn a_runs_tools_end_with_its_grant() {
    let harness = Harness::start(USER);
    let url = harness.url();
    let (token, grant) = run_session(&harness, Arc::new(Draft::default()));
    assert_eq!(tool_names(&url, &token).len(), 3);
    let id = grant.id().to_owned();
    assert!(harness.shared.run_tools(&id).is_some());
    drop(grant);
    let reply = rpc(&url, Some(&token), "tools/list", json!({}));
    assert_eq!(reply.status, 401, "{}", reply.body);
    assert!(harness.shared.run_tools(&id).is_none());
}

#[test]
fn a_call_that_is_cancelled_sets_the_flag_the_tool_watches() {
    let harness = Harness::start(USER);
    let url = harness.url();
    let tools = Arc::new(Draft::default());
    let (token, _grant) = run_session(&harness, tools.clone());
    let body = json!({
        "jsonrpc": "2.0", "id": 4, "method": "tools/call",
        "params": {"name": "draft_wait", "arguments": {}}
    })
    .to_string();
    let waiting = start_call(&url, &token, body);
    wait_for_calls(&harness, 1);
    let reply = post(
        &url,
        Some(&token),
        &[super::PROTOCOL],
        &cancel_message(json!(4)),
    );
    assert_eq!(reply.status, 202, "{}", reply.body);
    let _ = waiting.join().unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while !tools.told_to_stop.load(Ordering::Relaxed) {
        assert!(Instant::now() < deadline, "the tool was never told to stop");
        std::thread::sleep(Duration::from_millis(10));
    }
}
