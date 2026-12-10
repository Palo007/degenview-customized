//! A finished Elliott analysis on a chart, as `degenview_plan_elliott_drawings` plans it and
//! `degenview_add_drawings` draws it: the primary count solid, the alternates dashed, one
//! invalidation ray per scenario. Pictures for a person to look at:
//! `DEGENVIEW_GALLERY_DIR=<dir> cargo test --lib gallery_of_an_elliott_analysis -- --ignored`.

use super::*;
use crate::mcp::chart::data::plan_add_in;
use crate::mcp::chart::drawings::NewDrawingArg;
use crate::mcp::chart::elliott_plan::{PlanElliottParams, plan_result};
use crate::model::Drawing;
use crate::ui::theme::AppTheme;
use eframe::egui::vec2;
use serde_json::json;

const DAY: i64 = 86_400_000;
const FIRST: i64 = 1_760_000_000_000 - 1_760_000_000_000 % DAY;
/// Bar index and close of each turn of the fixture: an impulse that has just ended.
const TURNS: [(usize, f64); 6] = [
    (0, 100.0),
    (22, 150.0),
    (34, 124.0),
    (66, 232.0),
    (78, 190.0),
    (104, 252.0),
];

fn at(index: usize) -> i64 {
    FIRST + index as i64 * DAY
}

fn bars() -> Vec<Kline> {
    (0..=104)
        .map(|index| {
            let leg = TURNS.windows(2).find(|w| index <= w[1].0).unwrap();
            let (from, to) = (leg[0], leg[1]);
            let t = (index - from.0) as f64 / (to.0 - from.0) as f64;
            let close = from.1 + (to.1 - from.1) * t + (index as f64 * 2.3).sin() * 1.4;
            Kline {
                open_time: at(index),
                close_time: at(index) + DAY - 1,
                open: close - (index as f64 * 1.9).cos() * 1.2,
                high: close + 1.8,
                low: close - 1.8,
                close,
                volume: 1_000.0,
            }
        })
        .collect()
}

fn point(index: usize, price: f64) -> serde_json::Value {
    json!({ "time": at(index), "price": price })
}

fn params() -> PlanElliottParams {
    let count: Vec<_> = TURNS.iter().map(|(i, p)| point(*i, *p)).collect();
    serde_json::from_value(json!({
        "symbol": "BTCUSDT", "timeframe": "1D", "date": "2026-11-24",
        "bar_seconds": 86_400, "px_per_bar": 7.0,
        "scenarios": [
            { "primary": true, "tool": "elliott_impulse", "degree": "intermediate",
              "count": count,
              "path": [point(112, 222.0), point(118, 236.0), point(130, 196.0)],
              "end_label": "A-B-C 196",
              "invalidation": { "wave": "5", "price": 262.0, "after": at(140) } },
            { "rank": 1, "degree": "intermediate",
              "count": count[..5].to_vec(),
              "path": [point(116, 290.0)],
              "end_label": "5 290",
              "invalidation": { "wave": "4", "price": 150.0, "after": at(135) } },
            { "rank": 2, "degree": "intermediate",
              "count": count[3..].to_vec(),
              "path": [point(110, 205.0), point(124, 238.0)],
              "end_label": "B 238",
              "invalidation": { "wave": "A", "price": 180.0, "after": at(132) } }
        ]
    }))
    .unwrap()
}

/// What the planner's result becomes when the model sends it as one add call.
fn planned_drawings(bars: &[Kline]) -> Vec<Drawing> {
    let result = plan_result(&params()).unwrap();
    let specs: Vec<NewDrawingArg> =
        serde_json::from_value(result["add_drawings_arguments"]["drawings"].clone()).unwrap();
    let specs: Vec<_> = specs.iter().map(|spec| spec.check().unwrap()).collect();
    let folder = result["add_drawings_arguments"]["folder"].as_str().unwrap();
    plan_add_in(&[], bars, false, 1, &specs, Some(folder)).unwrap()
}

/// The newest bars on the left, and room on the right for the paths the scenarios draw.
fn viewport() -> crate::model::chart::viewport::ChartViewport {
    use crate::model::chart::viewport::{ChartViewport, PriceRange};
    let mut viewport = ChartViewport::default();
    viewport.horizontal.visible = 112;
    viewport.horizontal.right_offset = -36.0;
    viewport.vertical.manual = Some(PriceRange {
        minimum: 90.0,
        maximum: 305.0,
    });
    viewport
}

#[test]
#[ignore = "writes pictures; run by hand"]
fn gallery_of_an_elliott_analysis() {
    use crate::ui::render_tests::{Screen, gallery_dir};
    if gallery_dir().is_none() {
        return;
    }
    let bars = bars();
    let drawings = planned_drawings(&bars);
    assert!(drawings.len() <= 14, "{} drawings", drawings.len());
    let size = vec2(1100.0, 560.0);
    for (name, theme) in [
        ("elliott-light", AppTheme::Light),
        ("elliott-dark", AppTheme::Dark),
    ] {
        let mut screen = Screen::new(size);
        crate::ui::theme::apply(&screen.ctx, theme);
        let mut card = ChartCard::default();
        card.set_timeframe(Timeframe::DAY_1);
        let indicators = IndicatorConfig::default();
        let mut last = None;
        for _ in 0..5 {
            last = Some(screen.run(Vec::new(), |ui| {
                let rect = ui.max_rect();
                let input = SnapshotInput {
                    symbol: "BTCUSDT",
                    source: DataSource::Binance,
                    candles: &bars,
                    scale_mode: PriceScaleMode::Regular,
                    indicators: &indicators,
                    drawings: &drawings,
                    open_notes: &[],
                    images: None,
                    hide_all_drawings: false,
                    replay_active: false,
                    include_trading: false,
                    frame: SnapshotFrame {
                        viewport: Some(viewport()),
                        ..SnapshotFrame::default()
                    },
                    countdown: None,
                    extended: None,
                };
                card.paint_snapshot(&ui.painter_at(rect), rect, &input)
                    .expect("a chart to paint");
            }));
        }
        screen.save(name, last.expect("a frame was drawn"));
    }
}
