use super::*;
use crate::mcp::tools::{required_permission, tools_allowed_by};
use crate::mcp::transport::auth::verifier_hex;
use std::net::IpAddr;

fn local() -> Option<Peer> {
    Some(Peer::from_ip(IpAddr::from([127, 0, 0, 1])))
}

fn lan() -> Option<Peer> {
    Some(Peer::from_ip("192.168.1.9".parse().unwrap()))
}

fn granted(shared: &Arc<McpShared>) -> (String, SessionGrant) {
    let mut grant = shared
        .grant_session(COPILOT_CLIENT_NAME, copilot_permissions())
        .unwrap();
    let token = grant.take_token().unwrap();
    (token, grant)
}

#[test]
fn a_grant_authenticates_until_it_is_dropped() {
    let shared = McpShared::new();
    let (token, grant) = granted(&shared);
    let identity = shared.authenticate_from(&token, local()).unwrap();
    assert_eq!(identity.name, COPILOT_CLIENT_NAME);
    assert_eq!(identity.id, grant.id());
    assert!(!identity.remote);
    assert_eq!(shared.session_count(), 1);
    drop(grant);
    assert_eq!(shared.session_count(), 0);
    assert!(shared.authenticate_from(&token, local()).is_none());
}

#[test]
fn the_token_comes_out_once_and_only_its_verifier_is_kept() {
    let shared = McpShared::new();
    let mut grant = shared
        .grant_session(COPILOT_CLIENT_NAME, copilot_permissions())
        .unwrap();
    let token = grant.take_token().unwrap();
    assert!(grant.take_token().is_none());
    assert!(!format!("{grant:?}").contains(&token));
    let entries = lock(&shared.sessions.entries);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].verifier, verifier_hex(&token));
    assert!(!entries[0].verifier.contains(&token));
}

#[test]
fn a_session_is_not_a_client_and_is_never_listed_or_saved() {
    let shared = McpShared::new();
    let (token, grant) = granted(&shared);
    assert!(shared.clients().is_empty());
    assert!(shared.take_usage_update().is_none());
    shared.authenticate_from(&token, local()).unwrap();
    // Using it records no "last used" for the Settings list to save.
    assert!(shared.take_usage_update().is_none());
    assert!(shared.client_ids().contains(&grant.id().to_owned()));
    // Replacing the user's clients leaves the session alone.
    shared.replace(Vec::new(), PermissionSet::none());
    assert!(shared.authenticate_from(&token, local()).is_some());
}

#[test]
fn a_session_is_accepted_from_this_machine_only() {
    let shared = McpShared::new();
    let (token, _grant) = granted(&shared);
    assert!(shared.authenticate_from(&token, lan()).is_none());
    assert!(shared.authenticate_from(&token, None).is_none());
    assert!(shared.authenticate_from("not-the-token", local()).is_none());
    assert!(shared.authenticate_from(&token, local()).is_some());
}

#[test]
fn a_queued_request_of_a_session_is_judged_by_where_it_came_from_again() {
    let shared = McpShared::new();
    let (_token, grant) = granted(&shared);
    let origin = |peer: Option<Peer>| crate::mcp::state::Origin {
        peer: peer.unwrap(),
        remote: false,
    };
    assert!(shared.accepts_origin(grant.id(), &origin(local())));
    assert!(!shared.accepts_origin(grant.id(), &origin(lan())));
}

#[test]
fn a_session_holds_its_own_fixed_set_whatever_the_global_cap_says() {
    let shared = McpShared::new();
    let (_token, grant) = granted(&shared);
    shared.replace(Vec::new(), PermissionSet::none());
    let effective = shared.effective(grant.id());
    assert_eq!(effective, copilot_permissions());
    assert!(shared.allows(grant.id(), Permission::DrawingsDelete));
    assert!(!shared.allows(grant.id(), Permission::PaperOrdersPlace));
    assert!(!shared.is_remote_client(grant.id()));
}

#[test]
fn the_co_pilot_may_do_exactly_this() {
    let ids: Vec<&str> = COPILOT_PERMISSIONS.iter().map(|p| p.id()).collect();
    assert_eq!(
        ids,
        [
            "charts.read",
            "charts.candles.read",
            "charts.snapshot.read",
            "drawings.read",
            "drawings.write",
            "drawings.delete",
            "charts.indicators.write",
            "markets.read",
            "pine.scripts.list",
            "pine.scripts.read",
            "pine.scripts.write",
            "pine.scripts.save",
            "pine.diagnostics.read",
            "pine.inputs.read",
            "pine.reports.read",
            "charts.pine_instances.write",
        ]
    );
}

#[test]
fn the_co_pilot_has_the_pine_loop_and_nothing_that_trades_or_alerts() {
    let tools = tools_allowed_by(&copilot_permissions());
    for wanted in [
        "degenview_list_pine_scripts",
        "degenview_get_pine_script",
        "degenview_update_pine_script",
        "degenview_compile_pine_script",
        "degenview_save_pine_script",
        "degenview_add_pine_script_to_chart",
        "degenview_get_pine_inputs",
        "degenview_list_chart_pine_instances",
        "degenview_get_pine_instance",
        "degenview_update_pine_instance",
        "degenview_get_pine_report",
        "degenview_remove_pine_instance",
    ] {
        assert!(tools.iter().any(|t| t == wanted), "{wanted}");
    }
    for refused in ["degenview_list_pine_alerts", "degenview_get_pine_styles"] {
        assert!(!tools.iter().any(|t| t == refused), "{refused}");
    }
}

#[test]
fn the_helpers_may_only_read() {
    let ids: Vec<&str> = HELPER_PERMISSIONS.iter().map(|p| p.id()).collect();
    assert_eq!(
        ids,
        [
            "charts.read",
            "charts.candles.read",
            "charts.snapshot.read",
            "drawings.read",
            "markets.read",
            "pine.scripts.list",
            "pine.scripts.read",
            "pine.inputs.read",
            "pine.reports.read",
        ]
    );
    let tools = tools_allowed_by(&helper_permissions());
    assert!(
        tools.contains(&"degenview_get_candles".to_owned()),
        "{tools:?}"
    );
    let all = tools_allowed_by(&copilot_permissions());
    for name in &tools {
        assert!(all.contains(name), "{name}");
        for write in [
            "add_", "delete", "remove", "update", "set_", "create", "place", "cancel", "save",
            "clear", "move", "edit",
        ] {
            assert!(!name.contains(write), "{name}");
        }
    }
    assert!(!tools.iter().any(|name| name == "degenview_add_drawings"));
    for read in ["degenview_get_pine_report", "degenview_get_pine_script"] {
        assert!(tools.iter().any(|name| name == read), "{read}");
    }
    for write in [
        "degenview_update_pine_script",
        "degenview_save_pine_script",
        "degenview_add_pine_script_to_chart",
    ] {
        assert!(!tools.iter().any(|name| name == write), "{write}");
    }
}

#[test]
fn the_tools_a_session_may_call_come_from_the_permission_map() {
    let tools = tools_allowed_by(&copilot_permissions());
    assert!(!tools.is_empty());
    for name in &tools {
        assert!(
            copilot_permissions().contains(required_permission(name).unwrap()),
            "{name}"
        );
    }
    for wanted in [
        "degenview_get_candles",
        "degenview_list_drawings",
        "degenview_chart_features",
        "degenview_elliott_check",
        "degenview_elliott_projections",
        "degenview_plan_elliott_drawings",
        "degenview_add_drawings",
        "degenview_delete_drawings",
        "degenview_search_symbols",
    ] {
        assert!(tools.iter().any(|t| t == wanted), "{wanted}");
    }
    for refused in [
        "degenview_place_paper_order",
        "degenview_create_price_alert",
        "degenview_add_chart",
        "degenview_remove_chart",
        "degenview_set_timeframe",
        "degenview_get_portfolio_holdings",
        "degenview_create_watchlist",
    ] {
        assert!(!tools.iter().any(|t| t == refused), "{refused}");
    }
    assert!(tools.iter().all(|t| !t.contains('*')));
}

#[test]
fn the_number_of_open_sessions_is_bounded() {
    let shared = McpShared::new();
    let grants: Vec<_> = (0..MAX_SESSIONS).map(|_| granted(&shared)).collect();
    assert!(
        shared
            .grant_session(COPILOT_CLIENT_NAME, copilot_permissions())
            .is_err()
    );
    drop(grants);
    assert!(
        shared
            .grant_session(COPILOT_CLIENT_NAME, copilot_permissions())
            .is_ok()
    );
}
