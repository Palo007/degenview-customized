use super::pine::{Card, card, digest};
use super::*;
use serde_json::json;

fn report_text() -> String {
    json!({
        "workspace_id": "1", "chart_id": "2", "instance_id": "1",
        "available": true, "reason": null,
        "context": {
            "kind": "chart_instance", "script_id": "s", "script_name": "SMA cross",
            "source_hash": "h", "script_status": "unchanged", "instrument": "BTCUSDT",
            "timeframe": "1d", "bar_count": 500,
            "inputs": {"fast": 10, "slow": 30, "padding": "x".repeat(900)},
        },
        "metrics": {
            "net_profit": 1234.5, "closed_trades": 17, "win_rate": 0.41,
            "profit_factor": 1.8, "max_drawdown": 310.0, "open_trades": 0,
        },
        "trades": [], "trades_total": 17, "trades_offset": 0, "open_trades": [],
        "equity_curve": [], "equity_points_total": 0,
    })
    .to_string()
}

fn compile_text() -> String {
    json!({
        "success": false, "version": "draft", "source_hash": "h", "error_count": 1,
        "warning_count": 1, "diagnostics_truncated": false,
        "diagnostics": [
            {"severity": "error", "code": "PINE3050", "category": "semantic",
             "message": "Undeclared variable 'fastt'", "line": 7, "column": 12,
             "end_line": 7, "end_column": 17},
            {"severity": "warning", "code": "PINE1001", "category": "syntax",
             "message": "Unused", "line": 2, "column": 1, "end_line": 2, "end_column": 4},
        ],
    })
    .to_string()
}

#[test]
fn a_report_is_cut_down_to_its_headline_numbers() {
    let text = report_text();
    assert!(text.chars().count() > PREVIEW_LIMIT);
    let Some(Card::Report(report)) = card(&digest("degenview_get_pine_report", &text).unwrap())
    else {
        panic!("a report card");
    };
    assert!(report.available);
    assert_eq!(report.script.as_deref(), Some("SMA cross"));
    assert_eq!(report.market.as_deref(), Some("BTCUSDT"));
    assert_eq!(report.timeframe.as_deref(), Some("1d"));
    assert_eq!(report.net_profit, Some(1234.5));
    assert_eq!(report.profit_factor, Some(1.8));
    assert_eq!(report.max_drawdown, Some(310.0));
    assert_eq!(report.closed_trades, Some(17));
    assert_eq!(report.win_rate, Some(0.41));
}

#[test]
fn a_missing_report_says_why() {
    let text = json!({"available": false, "reason": "No report yet"}).to_string();
    let Some(Card::Report(report)) = card(&digest("get_pine_report", &text).unwrap()) else {
        panic!("a report card");
    };
    assert!(!report.available);
    assert_eq!(report.reason.as_deref(), Some("No report yet"));
    assert_eq!(report.net_profit, None);
}

#[test]
fn a_compile_lists_its_errors_with_their_lines() {
    let Some(Card::Compile(compile)) =
        card(&digest("degenview_compile_pine_script", &compile_text()).unwrap())
    else {
        panic!("a compile card");
    };
    assert!(!compile.success);
    assert_eq!((compile.errors, compile.warnings), (1, 1));
    assert_eq!(compile.items.len(), 2);
    assert!(compile.items[0].error);
    assert_eq!(compile.items[0].line, 7);
    assert_eq!(compile.items[0].message, "Undeclared variable 'fastt'");
    assert!(!compile.items[1].error);
}

#[test]
fn a_draft_edit_shows_the_compile_of_what_it_wrote() {
    let edit = json!({"script_id": "s", "status": "updated", "compile": serde_json::from_str::<Value>(&compile_text()).unwrap()});
    let kept = digest("degenview_update_pine_script", &edit.to_string()).unwrap();
    assert!(matches!(card(&kept), Some(Card::Compile(_))));
    let none = json!({"script_id": "s", "compile": null}).to_string();
    assert_eq!(digest("degenview_save_pine_script", &none), None);
}

#[test]
fn other_tools_and_other_text_have_no_card() {
    assert_eq!(digest("degenview_get_candles", &report_text()), None);
    assert_eq!(digest("degenview_get_pine_report", "not json"), None);
    assert_eq!(digest("degenview_get_pine_report", "{}"), None);
    assert_eq!(card("48 candles"), None);
}

#[test]
fn a_finished_pine_call_keeps_its_card_and_other_calls_keep_the_start_of_their_text() {
    let mut transcript = Transcript::default();
    transcript.push_user("test it", 0);
    for (index, event) in [
        AgentEvent::RunStarted,
        AgentEvent::ToolStart {
            call_id: "r".into(),
            name: "degenview_get_pine_report".into(),
            input: json!({}),
        },
        AgentEvent::ToolResult {
            call_id: "r".into(),
            preview: report_text(),
            error: None,
        },
        AgentEvent::ToolStart {
            call_id: "c".into(),
            name: "degenview_get_candles".into(),
            input: json!({}),
        },
        AgentEvent::ToolResult {
            call_id: "c".into(),
            preview: "x".repeat(PREVIEW_LIMIT + 50),
            error: None,
        },
    ]
    .into_iter()
    .enumerate()
    {
        transcript.apply(event, index as i64);
    }
    let kept: Vec<String> = transcript
        .messages()
        .last()
        .unwrap()
        .parts
        .iter()
        .filter_map(|part| match part {
            Part::Tool {
                state: ToolState::Completed { preview },
                ..
            } => Some(preview.clone()),
            _ => None,
        })
        .collect();
    assert!(matches!(card(&kept[0]), Some(Card::Report(_))));
    assert_eq!(kept[1].chars().count(), PREVIEW_LIMIT);
}
