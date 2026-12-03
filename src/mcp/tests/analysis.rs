//! `degenview_chart_features` and `degenview_elliott_check` over a real loopback socket. The stub
//! app serves thirty daily bars from 2025-10-20 for workspace 1, chart 2.

use super::{Harness, call, error_code, rpc, tool_names};
use crate::model::mcp::Permission;
use serde_json::{Value, json};

const CANDLES: &[Permission] = &[Permission::ChartsCandlesRead];
const ALL: &[Permission] = &[
    Permission::ChartsCandlesRead,
    Permission::ChartsRead,
    Permission::DrawingsRead,
    Permission::DrawingsWrite,
];
const READ_ONLY: &[Permission] = &[Permission::ChartsRead];
const FEATURES: &str = "degenview_chart_features";
const ELLIOTT: &str = "degenview_elliott_check";
const PROJECT: &str = "degenview_elliott_projections";
const PLAN: &str = "degenview_plan_elliott_drawings";

fn chart() -> Value {
    json!({"workspace_id": "1", "chart_id": "2"})
}

fn with(extra: Value) -> Value {
    let mut args = chart();
    args.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    args
}

/// The JSON a successful call wrote as text.
fn text(result: &Value) -> Value {
    assert_eq!(result["isError"], json!(false), "{result}");
    serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
}

fn rejected(url: &str, token: &str, name: &str, arguments: Value) -> bool {
    let reply = rpc(
        url,
        Some(token),
        "tools/call",
        json!({"name": name, "arguments": arguments}),
    );
    let json = reply.json();
    json.get("error").is_some() || json["result"]["isError"] == json!(true)
}

#[test]
fn both_tools_are_listed_with_the_candles_permission_only() {
    let harness = Harness::start(&[("c", "c-tok", CANDLES), ("r", "r-tok", READ_ONLY)]);
    let url = harness.url();
    for name in [FEATURES, ELLIOTT] {
        assert!(
            tool_names(&url, "c-tok").contains(&name.to_owned()),
            "{name}"
        );
        assert!(
            !tool_names(&url, "r-tok").contains(&name.to_owned()),
            "{name}"
        );
    }
    let denied = call(&url, "r-tok", FEATURES, chart());
    assert_eq!(error_code(&denied), "PERMISSION_DENIED");
    let denied = call(
        &url,
        "r-tok",
        ELLIOTT,
        with(json!({"pattern": "zigzag", "points": [{"time": 0, "price": 1.0}]})),
    );
    assert_eq!(error_code(&denied), "PERMISSION_DENIED");
}

#[test]
fn the_features_come_back_as_compact_json_with_no_bars() {
    let harness = Harness::start(&[("a", "tok", ALL)]);
    let url = harness.url();
    let result = call(
        &url,
        "tok",
        FEATURES,
        with(json!({"pivot": {"mode": "percent", "percent": 2.0}})),
    );
    let out = text(&result);
    for key in [
        "meta",
        "pivots",
        "levels",
        "fibConfluence",
        "provisional",
        "structure",
        "divergences",
        "pairs",
        "indicators",
        "drawings",
        "drawingsOmitted",
        "notes",
    ] {
        assert!(out.get(key).is_some(), "{key} in {out}");
    }
    assert_eq!(out["meta"]["symbol"], "BTCUSDT");
    assert_eq!(out["meta"]["resolution"], "1D");
    assert_eq!(out["meta"]["barCount"], 30);
    assert_eq!(out["meta"]["first"], "2025-10-20");
    assert!(
        !out["pivots"]["rows"].as_array().unwrap().is_empty(),
        "{out}"
    );
    assert!(
        out["pivots"]["columns"]
            .as_array()
            .unwrap()
            .contains(&json!("Osc.line"))
    );
    assert_eq!(out["indicators"][0]["name"], "Osc");
    assert!(out.get("bars").is_none() && out.get("candles").is_none());
    assert_eq!(out["meta"]["detector"]["version"], "1");
    assert_eq!(out["meta"]["detector"]["pivot"]["mode"], "percent");
    assert_eq!(out["meta"]["detector"]["alignWindow"], 2);
    assert!(out.get("patterns").is_none(), "patterns are off by default");
}

#[test]
fn patterns_come_only_when_asked_for() {
    let harness = Harness::start(&[("a", "tok", ALL)]);
    let url = harness.url();
    let out = text(&call(
        &url,
        "tok",
        FEATURES,
        with(json!({"include": ["patterns"]})),
    ));
    assert_eq!(
        out["patterns"]["columns"],
        json!(["i", "t", "name", "side", "note"])
    );
    assert!(out["patterns"]["rows"].as_array().unwrap().len() <= 20);
    assert_eq!(out["meta"]["detector"]["patternBars"], 20);
    assert!(out.get("levels").is_none() && out.get("fibConfluence").is_none());
    let both = text(&call(
        &url,
        "tok",
        FEATURES,
        with(json!({"include": ["levels", "fib", "patterns"]})),
    ));
    assert!(both.get("levels").is_some() && both.get("fibConfluence").is_some());
}

#[test]
fn a_window_and_the_extras_can_be_chosen() {
    let harness = Harness::start(&[("a", "tok", ALL)]);
    let url = harness.url();
    let out = text(&call(
        &url,
        "tok",
        FEATURES,
        with(json!({
            "from": "2025-10-25T00:00:00Z",
            "to": "2025-11-10T00:00:00Z",
            "include": ["levels"],
            "include_indicators": false,
            "max_pivots": 5,
            "align_window": 0
        })),
    ));
    assert_eq!(out["meta"]["barCount"], 16);
    assert_eq!(out["meta"]["first"], "2025-10-25");
    assert_eq!(out["meta"]["last"], "2025-11-09");
    assert!(out.get("levels").is_some());
    assert!(out.get("fibConfluence").is_none());
    assert_eq!(out["indicators"], json!([]));
    let newest = text(&call(
        &url,
        "tok",
        FEATURES,
        with(json!({"count_back": 10})),
    ));
    assert_eq!(newest["meta"]["barCount"], 10);
    assert_eq!(newest["meta"]["last"], "2025-11-18");
}

#[test]
fn what_is_behind_a_missing_grant_is_left_out() {
    let harness = Harness::start(&[("a", "all", ALL), ("c", "cand", CANDLES)]);
    let url = harness.url();
    let line = json!({"time": "2025-10-22T00:00:00Z", "price": 104.0});
    let line_b = json!({"time": "2025-10-30T00:00:00Z", "price": 108.0});
    let drawn = call(
        &url,
        "all",
        "degenview_add_drawings",
        with(json!({"drawings": [{"tool": "trend_line", "a": line, "b": line_b}]})),
    );
    assert_eq!(drawn["isError"], json!(false), "{drawn}");
    let full = text(&call(&url, "all", FEATURES, chart()));
    assert_eq!(full["drawings"].as_array().unwrap().len(), 1, "{full}");
    assert_eq!(full["drawings"][0]["type"], "trend_line");
    assert_eq!(full["indicators"].as_array().unwrap().len(), 1);
    let trimmed = text(&call(&url, "cand", FEATURES, chart()));
    assert_eq!(trimmed["drawings"], json!([]));
    assert_eq!(trimmed["indicators"], json!([]));
    assert!(
        !trimmed["pivots"]["columns"]
            .as_array()
            .unwrap()
            .contains(&json!("Osc.line"))
    );
}

#[test]
fn bad_arguments_are_refused_with_invalid_argument() {
    let harness = Harness::start(&[("a", "tok", ALL)]);
    let url = harness.url();
    for bad in [
        json!({"count_back": 0}),
        json!({"count_back": 2001}),
        json!({"align_window": 11}),
        json!({"max_pivots": 4}),
        json!({"max_pivots": 101}),
        json!({"pivot": {"mode": "atr", "multiple": 0.0}}),
        json!({"pivot": {"mode": "atr", "period": 0}}),
        json!({"pivot": {"mode": "percent", "percent": -1.0}}),
        json!({"pivot": {"mode": "percent"}}),
        json!({"pivot": {"mode": "renko"}}),
        json!({"include": ["levels", "fib", "patterns", "levels"]}),
        json!({"include": ["volume"]}),
        json!({"from": "2025-11-01T00:00:00Z", "to": "2025-10-01T00:00:00Z"}),
        json!({"from": "yesterday"}),
        json!({"bars": 5}),
    ] {
        assert!(rejected(&url, "tok", FEATURES, with(bad.clone())), "{bad}");
    }
    let wrong = call(
        &url,
        "tok",
        FEATURES,
        json!({"workspace_id": "x", "chart_id": "2"}),
    );
    assert_eq!(error_code(&wrong), "INVALID_ARGUMENT");
    let missing = call(
        &url,
        "tok",
        FEATURES,
        json!({"workspace_id": "1", "chart_id": "9"}),
    );
    assert_eq!(error_code(&missing), "NOT_FOUND");
}

fn count(pattern: &str, points: Value) -> Value {
    with(json!({"pattern": pattern, "points": points}))
}

#[test]
fn a_count_is_checked_against_the_rules() {
    let harness = Harness::start(&[("c", "tok", CANDLES)]);
    let url = harness.url();
    // The stub's swing lows sit on days 5, 15 and 25: a zigzag down and up is only a candidate.
    let points = json!([
        {"time": "2025-10-20T00:00:00Z", "price": 100.0},
        {"time": "2025-10-25T00:00:00Z", "price": 96.0},
        {"time": "2025-10-28T00:00:00Z", "price": 104.0},
        {"time": "2025-11-04T00:00:00Z", "price": 92.0}
    ]);
    let out = text(&call(&url, "tok", ELLIOTT, count("zigzag", points)));
    assert_eq!(out["meta"]["symbol"], "BTCUSDT");
    assert_eq!(out["mapped"].as_array().unwrap().len(), 4);
    assert!(out["result"]["valid"].is_boolean(), "{out}");
    assert!(out["result"]["hardRules"].is_array());
    assert!(out["result"]["verdict"].is_string());
    // Too few points for an impulse is a verdict, not an error.
    let short = text(&call(
        &url,
        "tok",
        ELLIOTT,
        count(
            "impulse",
            json!([{"time": "2025-10-20T00:00:00Z", "price": 100.0}]),
        ),
    ));
    assert_eq!(short["result"]["valid"], json!(false));
}

#[test]
fn a_count_that_cannot_be_read_is_refused_in_words() {
    let harness = Harness::start(&[("c", "tok", CANDLES)]);
    let url = harness.url();
    let outside = call(
        &url,
        "tok",
        ELLIOTT,
        count(
            "zigzag",
            json!([
                {"time": "2024-01-01T00:00:00Z", "price": 100.0},
                {"time": "2025-10-25T00:00:00Z", "price": 96.0},
                {"time": "2025-10-28T00:00:00Z", "price": 104.0},
                {"time": "2025-11-04T00:00:00Z", "price": 92.0}
            ]),
        ),
    );
    assert_eq!(error_code(&outside), "INVALID_ARGUMENT");
    let message = outside["structuredContent"]["message"].as_str().unwrap();
    assert!(
        message.contains("Point 0") && message.contains("outside the loaded bars"),
        "{message}"
    );
    for bad in [
        count("wave", json!([{"time": 0, "price": 1.0}])),
        count("zigzag", json!([])),
        count("zigzag", json!([{"time": "later", "price": 1.0}])),
        count("zigzag", json!([{"time": 0, "price": "high"}])),
        count("zigzag", json!([{"time": 0, "price": 1.0, "note": "x"}])),
        count(
            "impulse",
            Value::Array((0..7).map(|n| json!({"time": n, "price": 1.0})).collect()),
        ),
    ] {
        assert!(rejected(&url, "tok", ELLIOTT, bad.clone()), "{bad}");
    }
}

#[test]
fn a_window_is_cut_by_time_then_by_count() {
    use crate::mcp::chart::analysis::{AnalysisWindow, window_range};
    let times: Vec<i64> = (0..10).map(|i| i * 10).collect();
    let w = |from, to, count_back| AnalysisWindow {
        from,
        to,
        count_back,
    };
    assert_eq!(window_range(&times, &w(None, None, 4)), Some((6, 10)));
    assert_eq!(
        window_range(&times, &w(Some(20), Some(60), 300)),
        Some((2, 6))
    );
    assert_eq!(window_range(&times, &w(None, Some(35), 2)), Some((2, 4)));
    // A from that leaves fewer than two bars falls back to the newest count_back.
    assert_eq!(window_range(&times, &w(Some(95), None, 3)), Some((7, 10)));
    assert_eq!(window_range(&times, &w(None, Some(0), 3)), None);
    assert_eq!(window_range(&[], &w(None, None, 3)), None);
}

#[test]
fn a_default_read_of_a_long_chart_stays_small() {
    use crate::model::analysis::{
        FeatureBar, FeaturesInput, FeaturesMeta, FeaturesOptions, chart_features,
    };
    let bars: Vec<FeatureBar> = (0..2000)
        .map(|i| {
            let x = i as f64;
            let mid = 100.0 + 12.0 * (x / 17.0).sin() + 5.0 * (x / 5.3).sin() + x * 0.01;
            FeatureBar::new(1_700_000_000_000 + i * 3_600_000, mid + 1.5, mid - 1.5, mid)
        })
        .collect();
    let output = chart_features(FeaturesInput {
        bars,
        indicators: Vec::new(),
        drawings: Vec::new(),
        options: FeaturesOptions::default(),
        meta: FeaturesMeta {
            resolution: "1h".into(),
            ..FeaturesMeta::default()
        },
    });
    let size = serde_json::to_string(&output).unwrap().len();
    println!("chart_features output for 2000 bars: {size} bytes");
    assert!(size < 20_000, "{size}");
}

fn weekly_bar(week: i64) -> degenview_market_core::Kline {
    let open_time = 1_760_918_400_000 + week * 7 * 86_400_000;
    let base = 100.0 + (week % 5) as f64 * 3.0;
    degenview_market_core::Kline {
        open_time,
        close_time: open_time + 7 * 86_400_000 - 1,
        open: base,
        high: base + 4.0,
        low: base - 4.0,
        close: base + 1.0,
        volume: 10.0,
    }
}

#[test]
fn a_timeframe_reads_the_market_from_the_provider_and_leaves_the_chart_alone() {
    let harness = Harness::start(&[("a", "tok", ALL)]);
    let url = harness.url();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    {
        let seen = seen.clone();
        harness.shared.set_candle_fetch(std::sync::Arc::new(
            move |source, symbol, timeframe, limit| {
                seen.lock()
                    .unwrap()
                    .push(format!("{source:?} {symbol} {timeframe} {limit}"));
                Ok((0..40).map(weekly_bar).collect())
            },
        ));
    }
    let out = text(&call(
        &url,
        "tok",
        FEATURES,
        with(json!({"timeframe": "1W"})),
    ));
    assert_eq!(*seen.lock().unwrap(), ["Binance BTCUSDT 1W 300"]);
    assert_eq!(out["meta"]["resolution"], "1W");
    assert_eq!(out["meta"]["symbol"], "BTCUSDT");
    assert_eq!(out["meta"]["barCount"], 40);
    assert!(
        out["indicators"]
            .as_array()
            .is_none_or(|list| list.is_empty()),
        "{out}"
    );
    assert!(
        out["notes"]
            .to_string()
            .contains("chart (1D) was not changed"),
        "{out}"
    );
    // Without the argument the chart's own thirty daily bars are read, and nothing was fetched.
    let own = text(&call(&url, "tok", FEATURES, chart()));
    assert_eq!(own["meta"]["resolution"], "1D");
    assert_eq!(own["meta"]["barCount"], 30);
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[test]
fn a_bad_timeframe_is_refused_naming_what_is_accepted() {
    let harness = Harness::start(&[("a", "tok", ALL)]);
    let result = call(
        &harness.url(),
        "tok",
        FEATURES,
        with(json!({"timeframe": "weekly"})),
    );
    assert_eq!(error_code(&result), "INVALID_ARGUMENT");
    let message = result.to_string();
    assert!(
        message.contains("a count and a unit") && message.contains("1W"),
        "{message}"
    );
}

#[test]
fn a_fetched_window_is_cut_like_the_chart_and_reports_replay() {
    use crate::mcp::chart::analysis::{AnalysisTarget, AnalysisWindow, fetched_data};
    use degenview_market_core::{DataSource, InstrumentId, Timeframe};
    let candles: Vec<_> = (0..10).map(weekly_bar).collect();
    let mut target = AnalysisTarget {
        instrument: InstrumentId::new(DataSource::Binance, "BTCUSDT"),
        chart_timeframe: Timeframe::DAY_1,
        replay_ms: Some(candles[6].open_time),
    };
    let window = AnalysisWindow {
        from: None,
        to: None,
        count_back: 3,
    };
    let data = fetched_data(&target, Timeframe::WEEK_1, &candles, &window, (1, 2)).unwrap();
    assert_eq!(data.bars.len(), 3);
    assert_eq!(data.bars[2].time_ms, candles[6].open_time);
    assert!(data.meta.has_more_before);
    assert!(data.notes.iter().any(|note| note.contains("Replay is on")));
    target.replay_ms = None;
    let empty = AnalysisWindow {
        from: None,
        to: Some(1),
        count_back: 3,
    };
    assert!(fetched_data(&target, Timeframe::WEEK_1, &candles, &empty, (1, 2)).is_err());
}

#[test]
fn a_valid_count_in_progress_is_projected_and_an_invalid_one_is_not() {
    let harness = Harness::start(&[("c", "tok", CANDLES), ("r", "r-tok", READ_ONLY)]);
    let url = harness.url();
    let up = json!([
        {"time": "2025-10-20T00:00:00Z", "price": 100.0},
        {"time": "2025-10-25T00:00:00Z", "price": 110.0},
        {"time": "2025-10-28T00:00:00Z", "price": 105.0},
        {"time": "2025-11-04T00:00:00Z", "price": 125.0}
    ]);
    let out = text(&call(&url, "tok", PROJECT, count("impulse", up)));
    assert_eq!(out["valid"], json!(true), "{out}");
    let projection = &out["projection"];
    assert_eq!(projection["direction"], "up");
    assert_eq!(projection["currentWave"], "4");
    assert!(!projection["targets"].as_array().unwrap().is_empty());
    assert!(projection["priceInvalidation"]["price"].is_number());
    assert!(projection["timeInvalidation"]["t"].is_string());
    assert!(out["guidelineScore"].is_number());
    // Wave 2 beyond the start of wave 1 breaks a hard rule: no projection.
    let bad = json!([
        {"time": "2025-10-20T00:00:00Z", "price": 100.0},
        {"time": "2025-10-25T00:00:00Z", "price": 110.0},
        {"time": "2025-10-28T00:00:00Z", "price": 95.0}
    ]);
    let out = text(&call(&url, "tok", PROJECT, count("impulse", bad)));
    assert_eq!(out["valid"], json!(false), "{out}");
    assert!(out.get("projection").is_none());
    assert!(
        out["verdict"]
            .as_str()
            .unwrap()
            .contains("wave2WithinWave1")
    );
    // One point, or a finished count, is refused in words.
    let one = json!([{"time": "2025-10-20T00:00:00Z", "price": 100.0}]);
    assert!(rejected(&url, "tok", PROJECT, count("impulse", one)));
    let denied = call(&url, "r-tok", PROJECT, count("impulse", json!([])));
    assert_eq!(error_code(&denied), "PERMISSION_DENIED");
}

#[test]
fn the_plan_tool_returns_the_add_calls_and_needs_no_chart() {
    let harness = Harness::start(&[("c", "tok", CANDLES), ("r", "r-tok", READ_ONLY)]);
    let url = harness.url();
    let scenario = |end: &str| {
        json!({
            "count": [{"time": 1764000000000_i64, "price": 100.0}, {"time": 1764086400000_i64, "price": 110.0}],
            "path": [{"time": 1764259200000_i64, "price": 120.0}],
            "end_label": end,
            "invalidation": {"wave": "2", "price": 95.0, "after": 1764864000000_i64}
        })
    };
    let args = json!({
        "scenarios": [scenario("3 120"), scenario("alt 118")],
        "symbol": "BTCUSDT", "timeframe": "1D", "date": "2026-11-24", "bar_seconds": 86400
    });
    let out = text(&call(&url, "tok", PLAN, args.clone()));
    assert_eq!(out["folder"], "Elliott \u{b7} BTCUSDT 1D \u{b7} 2026-11-24");
    assert_eq!(out["drawings"].as_array().unwrap().len(), 9);
    assert!(out["drawings"][0]["tool"] == "polyline");
    assert_eq!(
        error_code(&call(&url, "r-tok", PLAN, args)),
        "PERMISSION_DENIED"
    );
}
