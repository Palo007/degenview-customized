//! The wider set of drawing tools over a real loopback socket: levels, rays, arrows, Fibonacci
//! retracements and text labels, next to the trend lines and rectangles that were there first.
//! The stub chart is workspace 1, chart 2, thirty daily bars from 2025-10-20.

use super::{Harness, call, error_code, rpc};
use crate::model::mcp::Permission;
use serde_json::{Value, json};

const DRAW: &[Permission] = &[
    Permission::ChartsCandlesRead,
    Permission::DrawingsRead,
    Permission::DrawingsWrite,
    Permission::DrawingsDelete,
];

fn chart() -> Value {
    json!({"workspace_id": "1", "chart_id": "2"})
}

fn with(base: Value, extra: Value) -> Value {
    let mut out = base;
    out.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    out
}

fn add(url: &str, drawings: Value) -> Value {
    call(
        url,
        "tok",
        "degenview_add_drawings",
        with(chart(), json!({"drawings": drawings})),
    )
}

fn rejected(url: &str, name: &str, arguments: Value) -> bool {
    let reply = rpc(
        url,
        Some("tok"),
        "tools/call",
        json!({"name": name, "arguments": arguments}),
    );
    let json = reply.json();
    json.get("error").is_some() || json["result"]["isError"] == json!(true)
}

fn listed(url: &str) -> Vec<Value> {
    let result = call(url, "tok", "degenview_list_drawings", chart());
    result["structuredContent"]["drawings"]
        .as_array()
        .unwrap()
        .clone()
}

#[test]
fn every_new_tool_can_be_drawn_listed_and_is_editable() {
    let harness = Harness::start(&[("c", "tok", DRAW)]);
    let url = harness.url();
    let a = json!({"time": "2025-10-25T00:00:00Z", "price": 104.0});
    let b = json!({"time": "2025-11-05T00:00:00Z", "price": 112.0});
    let added = add(
        &url,
        json!([
            {"tool": "ray", "a": a, "b": b, "color": "#FF0000"},
            {"tool": "extended_line", "a": a, "b": b},
            {"tool": "arrow", "a": a, "b": b, "width": 3.0},
            {"tool": "fib_retracement", "a": a, "b": b},
            {"tool": "horizontal_line", "a": a, "dash": "dashed"},
            {"tool": "horizontal_ray", "a": a},
            {"tool": "vertical_line", "a": a},
            {"tool": "crossline", "a": a},
            {"tool": "text", "a": a, "text": "Breakout", "color": "#00FF00"},
        ]),
    );
    assert_eq!(added["isError"], json!(false), "{added}");
    assert_eq!(
        added["structuredContent"]["drawing_ids"]
            .as_array()
            .unwrap()
            .len(),
        9
    );

    let drawings = listed(&url);
    let tools: Vec<_> = drawings
        .iter()
        .map(|d| d["tool"].as_str().unwrap())
        .collect();
    assert_eq!(
        tools,
        [
            "ray",
            "extended_line",
            "arrow",
            "fib_retracement",
            "horizontal_line",
            "horizontal_ray",
            "vertical_line",
            "crossline",
            "text"
        ]
    );
    let anchors: Vec<_> = drawings
        .iter()
        .map(|d| d["anchor_count"].as_u64().unwrap())
        .collect();
    assert_eq!(anchors, [2, 2, 2, 2, 1, 1, 1, 1, 1]);
    assert!(
        drawings.iter().all(|d| d["editable"] == json!(true)),
        "{drawings:?}"
    );
    assert_eq!(drawings[0]["style"]["color"], "#FF0000FF");
    assert_eq!(drawings[2]["style"]["width"], 3.0);
    assert_eq!(drawings[4]["style"]["dash"], "dashed");
    assert_eq!(drawings[8]["text"], "Breakout");
    // The bar's open: the time snapped as for any drawing.
    assert_eq!(drawings[4]["anchors"][0]["time"], "2025-10-25T00:00:00Z");
    assert_eq!(drawings[4]["anchors"][0]["price"], 104.0);
}

#[test]
fn a_level_a_ray_and_a_label_can_be_moved_and_restyled() {
    let harness = Harness::start(&[("c", "tok", DRAW)]);
    let url = harness.url();
    let a = json!({"time": "2025-10-25T00:00:00Z", "price": 104.0});
    let b = json!({"time": "2025-11-05T00:00:00Z", "price": 112.0});
    add(
        &url,
        json!([
            {"tool": "horizontal_line", "a": a},
            {"tool": "ray", "a": a, "b": b},
            {"tool": "text", "a": a, "text": "One"},
        ]),
    );
    let edit = |id: &str, extra: Value| {
        call(
            &url,
            "tok",
            "degenview_update_drawing",
            with(with(chart(), json!({"drawing_id": id})), extra),
        )
    };
    let moved = edit(
        "1",
        json!({"a": {"time": "2025-10-25T00:00:00Z", "price": 130.0}}),
    );
    assert_eq!(moved["isError"], json!(false), "{moved}");
    assert_eq!(
        moved["structuredContent"]["drawings"][0]["anchors"][0]["price"],
        130.0
    );

    let recolored = edit(
        "2",
        json!({"color": "#123456", "b": {"time": "2025-11-10T00:00:00Z", "price": 90.0}}),
    );
    assert_eq!(
        recolored["structuredContent"]["drawings"][0]["style"]["color"],
        "#123456FF"
    );
    assert_eq!(
        recolored["structuredContent"]["drawings"][0]["anchors"][1]["price"],
        90.0
    );

    let relabeled = edit("3", json!({"text": "Two"}));
    assert_eq!(relabeled["structuredContent"]["drawings"][0]["text"], "Two");

    // A one-point drawing has no `b`, and a label cannot lose its text.
    let second_point = edit(
        "1",
        json!({"b": {"time": "2025-11-10T00:00:00Z", "price": 90.0}}),
    );
    assert_eq!(error_code(&second_point), "INVALID_ARGUMENT");
    let emptied = edit("3", json!({"text": ""}));
    assert_eq!(error_code(&emptied), "INVALID_ARGUMENT");
    let filled = edit("2", json!({"fill_color": "#FF0000"}));
    assert_eq!(error_code(&filled), "INVALID_ARGUMENT");
    let extended = edit("2", json!({"extend_left": true}));
    assert_eq!(error_code(&extended), "INVALID_ARGUMENT");
}

#[test]
fn a_tool_gets_only_the_points_and_styles_it_takes() {
    let harness = Harness::start(&[("c", "tok", DRAW)]);
    let url = harness.url();
    let a = json!({"time": "2025-10-25T00:00:00Z", "price": 104.0});
    let b = json!({"time": "2025-11-05T00:00:00Z", "price": 112.0});
    let one = |drawing: Value| with(chart(), json!({"drawings": [drawing]}));
    for drawing in [
        // A second point where there is one, and none where there are two.
        json!({"tool": "horizontal_line", "a": a, "b": b}),
        json!({"tool": "text", "a": a, "b": b, "text": "x"}),
        json!({"tool": "ray", "a": a}),
        json!({"tool": "fib_retracement", "a": a}),
        json!({"tool": "arrow", "a": a, "b": a}),
        // A label without text, or with only blanks.
        json!({"tool": "text", "a": a}),
        json!({"tool": "text", "a": a, "text": "   "}),
        // Styles the tool does not have.
        json!({"tool": "ray", "a": a, "b": b, "fill_color": "#FF0000"}),
        json!({"tool": "ray", "a": a, "b": b, "text": "x"}),
        json!({"tool": "arrow", "a": a, "b": b, "extend_right": true}),
        json!({"tool": "horizontal_line", "a": a, "text": "x"}),
        json!({"tool": "text", "a": a, "text": "x", "fill_color": "#FF0000"}),
        json!({"tool": "ellipse", "a": a}),
        json!({"tool": "ellipse", "a": a, "b": a}),
        json!({"tool": "polyline", "points": [a]}),
        json!({"tool": "fixed_range_volume_profile", "a": a, "b": a}),
        json!({"tool": "fib_extension", "a": a, "b": b}),
    ] {
        assert!(
            rejected(&url, "degenview_add_drawings", one(drawing.clone())),
            "{drawing}"
        );
    }
    assert!(listed(&url).is_empty(), "no refused call drew anything");
    // The old pair still needs two points and keeps its own styles.
    let ok = add(
        &url,
        json!([{"tool": "rectangle", "a": a, "b": {"time": "2025-11-05T00:00:00Z", "price": 99.0}, "text": "Zone", "fill_color": "#00FF00"}]),
    );
    assert_eq!(ok["isError"], json!(false), "{ok}");
}

#[test]
fn drawings_of_other_tools_are_still_listed_read_only() {
    let harness = Harness::start(&[("c", "tok", DRAW)]);
    {
        let mut chart = harness.stub_chart();
        let a = crate::model::Anchor {
            time_ms: 1_761_000_000_000,
            price: 100.0,
        };
        let b = crate::model::Anchor {
            time_ms: 1_762_000_000_000,
            price: 110.0,
        };
        let through = crate::model::Anchor {
            time_ms: 1_761_500_000_000,
            price: 108.0,
        };
        chart.drawings.push(
            crate::model::Drawing::build(
                crate::model::Tool::Arc,
                7,
                &[a, b, through],
                crate::model::Tool::Arc.default_style(),
            )
            .unwrap(),
        );
        chart.next_id = 8;
    }
    let url = harness.url();
    let drawings = listed(&url);
    assert_eq!(drawings[0]["tool"], "arc");
    assert_eq!(drawings[0]["editable"], json!(false));
    let edit = call(
        &url,
        "tok",
        "degenview_update_drawing",
        with(chart(), json!({"drawing_id": "7", "color": "#FF0000"})),
    );
    assert_eq!(error_code(&edit), "UNSUPPORTED");
    // Any drawing can still be deleted.
    let deleted = call(
        &url,
        "tok",
        "degenview_delete_drawings",
        with(chart(), json!({"drawing_ids": ["7"]})),
    );
    assert_eq!(deleted["isError"], json!(false), "{deleted}");
}

fn news(url: &str, notes: Value) -> Value {
    call(
        url,
        "tok",
        "degenview_add_news_notes",
        with(chart(), json!({"notes": notes})),
    )
}

fn note(title: &str, page: &str) -> Value {
    json!({
        "time": "2025-10-25T00:00:00Z",
        "title": title,
        "body": "Why it matters.",
        "sources": [{"title": "Story", "url": page, "site": "Reuters"}],
        "sentiment": 2.5
    })
}

#[test]
fn a_news_note_is_added_listed_by_its_title_and_clamped() {
    let harness = Harness::start(&[("c", "tok", DRAW)]);
    let url = harness.url();
    let added = news(
        &url,
        json!([note(
            "Oct 25: tariff pause, +3.1%",
            "https://www.reuters.com/a"
        )]),
    );
    assert_eq!(added["isError"], json!(false), "{added}");
    let drawings = listed(&url);
    assert_eq!(drawings.len(), 1);
    assert_eq!(drawings[0]["tool"], "news_note");
    assert_eq!(drawings[0]["text"], "Oct 25: tariff pause, +3.1%");
    assert_eq!(drawings[0]["editable"], json!(false));
    // The same event again is refused, not drawn twice.
    let again = news(
        &url,
        json!([note("Another title", "https://www.reuters.com/a")]),
    );
    assert_eq!(error_code(&again), "INVALID_ARGUMENT");
    assert_eq!(listed(&url).len(), 1);
}

#[test]
fn a_news_note_with_a_bad_address_or_too_long_words_changes_nothing() {
    let harness = Harness::start(&[("c", "tok", DRAW)]);
    let url = harness.url();
    for bad in [
        note("T", "javascript:alert(1)"),
        note("T", "file:///etc/passwd"),
        note("T", "http://127.0.0.1/x"),
        note(&"t".repeat(81), "https://example.com/a"),
    ] {
        let reply = news(&url, json!([bad]));
        assert!(
            reply["isError"] == json!(true)
                || rejected(
                    &url,
                    "degenview_add_news_notes",
                    with(chart(), json!({"notes": []}))
                ),
            "{reply}"
        );
    }
    let mut long_body = note("T", "https://example.com/a");
    long_body["body"] = json!("b".repeat(601));
    assert!(rejected(
        &url,
        "degenview_add_news_notes",
        with(chart(), json!({"notes": [long_body]}))
    ));
    assert!(listed(&url).is_empty());
}

#[test]
fn channels_pitchforks_and_elliott_waves_are_drawn_listed_and_coloured() {
    let harness = Harness::start(&[("c", "tok", DRAW)]);
    let url = harness.url();
    let at = |day: u32, price: f64| json!({"time": format!("2025-10-{:02}T00:00:00Z", 20 + day), "price": price});
    let six: Vec<_> = (0..6)
        .map(|i| at(i, 100.0 + f64::from(i % 3) * 5.0))
        .collect();
    let added = add(
        &url,
        json!([
            {"tool": "elliott_impulse", "points": six, "degree": "minor", "color": "#FF9800", "text_color": "#00AA00"},
            {"tool": "parallel_channel", "points": [at(1, 100.0), at(8, 110.0), at(1, 105.0)], "dash": "dashed"},
            {"tool": "fib_extension", "points": [at(1, 100.0), at(5, 120.0), at(8, 110.0)]},
            {"tool": "pitchfork", "points": [at(1, 100.0), at(5, 120.0), at(8, 108.0)]},
            {"tool": "text", "a": at(3, 101.0), "text": "(1)", "color": "#00FF00"},
            {"tool": "trend_line", "a": at(1, 100.0), "b": at(4, 105.0)},
        ]),
    );
    assert_eq!(added["isError"], json!(false), "{added}");
    let drawings = listed(&url);
    let tools: Vec<_> = drawings
        .iter()
        .map(|d| d["tool"].as_str().unwrap())
        .collect();
    assert_eq!(
        tools,
        [
            "elliott_impulse",
            "parallel_channel",
            "fib_extension",
            "pitchfork",
            "text",
            "trend_line"
        ]
    );
    let counts: Vec<_> = drawings
        .iter()
        .map(|d| d["anchor_count"].as_u64().unwrap())
        .collect();
    assert_eq!(counts, [6, 3, 3, 3, 1, 2]);
    assert_eq!(drawings[0]["style"]["color"], "#FF9800FF");
    assert_eq!(drawings[0]["style"]["text_color"], "#00AA00FF");
    assert_eq!(drawings[4]["style"]["text_color"], "#00FF00FF");
    assert!(drawings.iter().all(|d| d["editable"] == json!(true)));

    // A wrong count, a degree on a trend line and a/b on a channel are refused, and nothing is added.
    for bad in [
        json!({"tool": "elliott_impulse", "points": [at(0, 1.0), at(1, 2.0), at(2, 3.0)]}),
        json!({"tool": "parallel_channel", "a": at(1, 100.0), "b": at(2, 101.0)}),
        json!({"tool": "trend_line", "a": at(1, 100.0), "b": at(4, 105.0), "degree": "minor"}),
    ] {
        let reply = add(&url, json!([bad]));
        assert_eq!(reply["isError"], json!(true), "{reply}");
    }
    assert_eq!(listed(&url).len(), 6);
}

#[test]
fn a_polyline_can_be_closed_and_a_profile_takes_colour_and_width() {
    let harness = Harness::start(&[("c", "tok", DRAW)]);
    let url = harness.url();
    let p = |day: u32, price: f64| json!({"time": format!("2025-10-{day:02}T00:00:00Z"), "price": price});
    let edit = |id: &str, extra: Value| {
        call(
            &url,
            "tok",
            "degenview_update_drawing",
            with(with(chart(), json!({"drawing_id": id})), extra),
        )
    };
    let added = add(
        &url,
        json!([
            {"tool": "polyline", "points": [p(22, 100.0), p(24, 110.0), p(26, 104.0)], "closed": true},
            {"tool": "polyline", "points": [p(22, 100.0), p(24, 110.0)]},
            {"tool": "anchored_volume_profile", "a": p(25, 100.0), "color": "#00FF00", "width": 40.0, "dash": "dotted"},
        ]),
    );
    assert_eq!(added["isError"], json!(false), "{added}");
    let shown = listed(&url);
    assert_eq!(shown[0]["closed"], json!(true));
    assert_eq!(shown[1]["closed"], json!(false));
    assert_eq!(shown[2]["closed"], Value::Null);
    assert_eq!(shown[2]["style"]["color"], json!("#00FF00FF"));
    assert_eq!(shown[2]["style"]["width"], json!(40.0));
    assert_eq!(shown[2]["style"]["dash"], json!("dotted"));

    let opened = edit("1", json!({"closed": false}));
    assert_eq!(opened["isError"], json!(false), "{opened}");
    assert_eq!(listed(&url)[0]["closed"], json!(false));
    let closed = edit("2", json!({"closed": true}));
    assert_eq!(closed["isError"], json!(true), "two points cannot close");
    let recoloured = edit("3", json!({"color": "#FF0000", "width": 55.0}));
    assert_eq!(recoloured["isError"], json!(false), "{recoloured}");
    assert_eq!(listed(&url)[2]["style"]["width"], json!(55.0));
    let dashed = edit("3", json!({"dash": "dashed"}));
    assert_eq!(dashed["isError"], json!(false), "{dashed}");
    assert_eq!(listed(&url)[2]["style"]["dash"], json!("dashed"));
    for bad in [json!({"width": 2.0}), json!({"closed": true})] {
        assert!(
            rejected(
                &url,
                "degenview_update_drawing",
                with(with(chart(), json!({"drawing_id": "3"})), bad.clone())
            ),
            "{bad}"
        );
    }
    assert!(rejected(
        &url,
        "degenview_add_drawings",
        with(
            chart(),
            json!({"drawings": [{"tool": "trend_line", "a": p(22, 1.0), "b": p(24, 2.0), "closed": true}]})
        )
    ));
}

#[test]
fn drawings_can_be_placed_in_and_listed_from_a_script_pane() {
    let harness = Harness::start(&[("c", "tok", DRAW)]);
    let url = harness.url();
    let at = |price: Value| json!({"time": "2025-10-25T00:00:00Z", "price": price});

    // (a) a level at 70 in the RSI pane (instance 4) is filed there, with the value kept.
    let added = add(
        &url,
        json!([{"tool": "horizontal_line", "a": at(json!(70.0)), "pane": 4}]),
    );
    assert_eq!(added["isError"], json!(false), "{added}");
    let drawing = &added["structuredContent"]["drawings"][0];
    assert_eq!(drawing["pane"], json!({"instance_id": "4", "name": "RSI"}));
    assert_eq!(drawing["anchors"][0]["price"], json!(70.0));

    // (d) a negative value is fine in a pane, still refused on the price chart.
    let negative = add(
        &url,
        json!([{"tool": "horizontal_line", "a": at(json!(-1.5)), "pane": 5}]),
    );
    assert_eq!(negative["isError"], json!(false), "{negative}");
    assert!(rejected(
        &url,
        "degenview_add_drawings",
        with(
            chart(),
            json!({"drawings": [{"tool": "horizontal_line", "a": at(json!(-1.5))}]})
        )
    ));

    // (e) the listing names each drawing's pane; a price-chart drawing has none.
    add(
        &url,
        json!([{"tool": "horizontal_line", "a": at(json!(104.0))}]),
    );
    let panes: Vec<Value> = listed(&url).iter().map(|d| d["pane"].clone()).collect();
    assert_eq!(
        panes,
        [
            json!({"instance_id": "4", "name": "RSI"}),
            json!({"instance_id": "5", "name": "MACD"}),
            Value::Null
        ]
    );
}

#[test]
fn a_pane_that_is_not_there_or_price_from_in_a_pane_is_refused() {
    let harness = Harness::start(&[("c", "tok", DRAW)]);
    let url = harness.url();
    let time = "2025-10-25T00:00:00Z";

    // (b) pane 99: the error names the chart's panes.
    let unknown = add(
        &url,
        json!([{"tool": "horizontal_line", "a": {"time": time, "price": 70.0}, "pane": 99}]),
    );
    assert_eq!(unknown["isError"], json!(true), "{unknown}");
    let text = unknown.to_string();
    assert!(
        text.contains("4 (RSI)") && text.contains("5 (MACD)"),
        "{text}"
    );

    // (c) price_from reads the price bars, so it is refused in a pane.
    let from = add(
        &url,
        json!([{"tool": "horizontal_line", "a": {"time": time, "price_from": "close"}, "pane": 4}]),
    );
    assert_eq!(from["isError"], json!(true), "{from}");
    assert!(
        from.to_string().contains("price_from reads the price bars"),
        "{from}"
    );
    assert!(listed(&url).is_empty());
}
