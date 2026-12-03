use super::*;
use crate::mcp::session::{COPILOT_CLIENT_NAME, copilot_permissions};
use degenview_market_core::lock::lock;
use std::net::TcpStream;

fn port_of(host: &McpHost) -> u16 {
    match host.shared.status() {
        McpStatus::Running { port } => port,
        other => panic!("not running: {other:?}"),
    }
}

#[test]
fn a_listener_runs_for_the_co_pilot_while_a_grant_is_alive_and_the_server_is_off() {
    let store = store();
    let mut host = host(&store);
    assert!(!host.settings().enabled);
    host.tick();
    assert_eq!(host.shared.status(), McpStatus::Disabled);

    let shared = host.shared();
    let grant = shared
        .grant_session(COPILOT_CLIENT_NAME, copilot_permissions())
        .unwrap();
    host.tick();
    let port = port_of(&host);
    assert!(TcpStream::connect(("127.0.0.1", port)).is_ok());
    assert!(shared.bind_loopback());
    // The user's server is off, and the page says so.
    assert!(!host.settings().enabled);
    assert_eq!(host.status(), McpStatus::Disabled);
    // Another tick does not start a second listener.
    host.tick();
    assert_eq!(port_of(&host), port);

    drop(grant);
    host.tick();
    assert_eq!(host.shared.status(), McpStatus::Disabled);
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
    assert!(!host.settings().enabled);
}

#[test]
fn the_co_pilot_never_changes_what_is_saved() {
    let store = store();
    let mut host = host(&store);
    let before = lock(&store).mcp_settings().unwrap();
    let grant = host
        .shared()
        .grant_session(COPILOT_CLIENT_NAME, copilot_permissions())
        .unwrap();
    host.tick();
    drop(grant);
    host.tick();
    assert_eq!(lock(&store).mcp_settings().unwrap(), before);
    assert!(lock(&store).mcp_clients().unwrap().is_empty());
}

#[test]
fn a_server_the_user_switched_on_is_reused_and_stays_on_after_the_grant() {
    let store = store();
    let mut host = host(&store);
    enable_on_free_port(&mut host, &store);
    let port = port_of(&host);
    let grant = host
        .shared()
        .grant_session(COPILOT_CLIENT_NAME, copilot_permissions())
        .unwrap();
    host.tick();
    assert_eq!(port_of(&host), port);
    assert!(matches!(host.status(), McpStatus::Running { .. }));
    drop(grant);
    host.tick();
    assert_eq!(port_of(&host), port);
    assert!(host.settings().enabled);
}

#[test]
fn switching_the_server_on_while_the_co_pilot_runs_takes_the_listener_over() {
    let store = store();
    let mut host = host(&store);
    let _grant = host
        .shared()
        .grant_session(COPILOT_CLIENT_NAME, copilot_permissions())
        .unwrap();
    host.tick();
    assert_eq!(host.status(), McpStatus::Disabled);
    enable_on_free_port(&mut host, &store);
    assert!(matches!(host.status(), McpStatus::Running { .. }));
    host.apply(McpAction::SetEnabled(false));
    host.tick();
    // Off for the user, but the co-pilot's run still has a listener.
    assert!(!host.settings().enabled);
    assert!(matches!(host.shared.status(), McpStatus::Running { .. }));
    assert_eq!(host.status(), McpStatus::Disabled);
}

#[test]
fn the_private_listener_takes_only_session_credentials_and_the_users_own_takes_clients() {
    let store = store();
    let mut host = host(&store);
    host.apply(McpAction::CreateClient("Claude Desktop".into()));
    let client_token = host.fresh_token().unwrap().token.clone();
    let shared = host.shared();
    assert!(shared.authenticate(&client_token).is_some());

    let mut grant = shared
        .grant_session(COPILOT_CLIENT_NAME, copilot_permissions())
        .unwrap();
    let session_token = grant.take_token().unwrap();
    host.tick();
    // The listener is the co-pilot's: a persisted client's token is refused on it, and the
    // session's is not.
    assert!(shared.sessions_only());
    assert!(shared.authenticate(&client_token).is_none());
    assert!(shared.authenticate(&session_token).is_some());

    // The user switches their server on: the same listener serves their clients again.
    enable_on_free_port(&mut host, &store);
    assert!(!shared.sessions_only());
    assert!(shared.authenticate(&client_token).is_some());
    assert!(shared.authenticate(&session_token).is_some());

    // And the mark is gone when the private listener closes.
    host.apply(McpAction::SetEnabled(false));
    host.tick();
    drop(grant);
    host.tick();
    assert!(!shared.sessions_only());
    assert!(shared.authenticate(&client_token).is_some());
}
