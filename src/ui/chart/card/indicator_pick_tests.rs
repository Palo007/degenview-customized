//! Picking an indicator's plot on the chart: hover, click, double click, Delete and Esc.

use super::canvas_tests::{Harness, wait_for_run};
use super::*;
use crate::model::BuiltIn;
use crate::model::{Anchor, ChartCanvas, Drawing, IndicatorConfig, Tool};
use crate::ui::chart::indicator_action::{Action, Kind};
use crate::ui::replay::overlay::ReplayChartFrame;
use eframe::egui::vec2;

const OVERLAY_LINE: &str = "//@version=6\nindicator(\"Line\", overlay = true)\nplot(close)\n";
const PANE_HISTOGRAM: &str =
    "//@version=6\nindicator(\"Bars\")\nplot(volume, style = plot.style_histogram)\n";

fn key(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

fn settled(harness: &mut Harness) {
    for _ in 0..4 {
        harness.frame();
    }
}

/// Moves the pointer down a column of the chart until it is on an indicator.
fn find(harness: &mut Harness, wanted: impl Fn(Kind) -> bool) -> Pos2 {
    settled(harness);
    for x in [430.0, 380.0, 470.0, 330.0] {
        let mut y = 24.0;
        while y < 500.0 {
            let at = Pos2::new(x, y);
            harness.pointer = Some(at);
            harness.frame();
            if harness.card.hovered_indicator().is_some_and(&wanted) {
                return at;
            }
            y += 3.0;
        }
    }
    panic!("no indicator was found under the pointer");
}

fn press_and_release(harness: &mut Harness) -> ChartPointer {
    harness.button = Some(true);
    harness.frame();
    harness.button = Some(false);
    harness.frame().1
}

fn with_line() -> (Harness, u64) {
    let mut harness = Harness::new(ChartCanvas::default());
    let id = harness.card.add_pine_instance(None, "Line", OVERLAY_LINE);
    wait_for_run(&mut harness, id);
    settled(&mut harness);
    (harness, id)
}

#[test]
fn the_pointer_finds_an_overlay_line_and_misses_what_is_far_from_it() {
    let (mut harness, id) = with_line();
    let at = find(&mut harness, |kind| kind == Kind::Script(id));
    let mut on = 0;
    let mut off = 0;
    for step in 0..60 {
        harness.pointer = Some(Pos2::new(at.x, 24.0 + step as f32 * 8.0));
        harness.frame();
        if harness.card.hovered_indicator() == Some(Kind::Script(id)) {
            on += 1;
        } else {
            off += 1;
        }
    }
    // A column of the chart crosses the line a few times, and is mostly empty.
    assert!(on >= 1 && off > 4 * on, "{on} on, {off} off");
}

#[test]
fn the_pointer_finds_a_histogram_bar_in_a_script_pane() {
    let mut harness = Harness::new(ChartCanvas::default());
    let id = harness.card.add_pine_instance(None, "Bars", PANE_HISTOGRAM);
    wait_for_run(&mut harness, id);
    assert_eq!(harness.card.pane_count(), 1);
    find(&mut harness, |kind| kind == Kind::Script(id));
}

#[test]
fn a_built_in_line_is_found_too() {
    let mut harness = Harness::new(ChartCanvas::default());
    harness.indicators.show_ema = true;
    find(&mut harness, |kind| kind == Kind::BuiltIn(BuiltIn::Ema));
}

#[test]
fn a_drawing_under_the_pointer_wins_over_the_plot() {
    let (mut harness, id) = with_line();
    let at = find(&mut harness, |kind| kind == Kind::Script(id));
    let anchor: Anchor = harness.frame().1.hover_anchor.expect("a time and price");
    let hour: i64 = 3_600_000;
    let line = Drawing::sample(
        Tool::TrendLine,
        1,
        &[
            Anchor {
                time_ms: anchor.time_ms - 8 * hour,
                price: anchor.price,
            },
            Anchor {
                time_ms: anchor.time_ms + 8 * hour,
                price: anchor.price,
            },
        ],
        Tool::TrendLine.default_style(),
    )
    .expect("a trend line");
    harness.drawings = vec![line];
    harness.pointer = Some(at);
    settled(&mut harness);
    assert_eq!(harness.card.hovered_indicator(), None);
}

#[test]
fn a_click_selects_the_indicator_and_clears_the_drawing_selection() {
    let (mut harness, id) = with_line();
    let at = find(&mut harness, |kind| kind == Kind::Script(id));
    harness.pointer = Some(at);
    press_and_release(&mut harness);
    assert_eq!(harness.card.selected_indicator(), Some(Kind::Script(id)));
    assert_eq!(harness.last_select, Some(Vec::new()));
}

#[test]
fn a_click_elsewhere_or_escape_lets_go() {
    let (mut harness, id) = with_line();
    let at = find(&mut harness, |kind| kind == Kind::Script(id));
    harness.pointer = Some(at);
    press_and_release(&mut harness);
    harness.pointer = Some(at + vec2(0.0, 60.0));
    harness.frame();
    press_and_release(&mut harness);
    assert_eq!(harness.card.selected_indicator(), None);

    harness.pointer = Some(at);
    harness.frame();
    press_and_release(&mut harness);
    assert_eq!(harness.card.selected_indicator(), Some(Kind::Script(id)));
    harness.events.push(key(egui::Key::Escape));
    harness.frame();
    assert_eq!(harness.card.selected_indicator(), None);
}

#[test]
fn selecting_a_drawing_lets_go_of_the_indicator() {
    let (mut harness, id) = with_line();
    let at = find(&mut harness, |kind| kind == Kind::Script(id));
    harness.pointer = Some(at);
    press_and_release(&mut harness);
    assert!(harness.card.selected_indicator().is_some());
    harness.selected_drawings = vec![7];
    harness.frame();
    assert_eq!(harness.card.selected_indicator(), None);
}

#[test]
fn a_double_click_asks_for_the_scripts_settings() {
    let (mut harness, id) = with_line();
    let at = find(&mut harness, |kind| kind == Kind::Script(id));
    harness.pointer = Some(at);
    press_and_release(&mut harness);
    let second = press_and_release(&mut harness);
    assert!(
        matches!(second.overlay_action, Some(Action::ConfigureScript(opened, _)) if opened == id),
        "got {:?}",
        second.overlay_action
    );
}

fn middle_click(harness: &mut Harness, at: Pos2) -> ChartPointer {
    harness.pointer = Some(at);
    harness.held_button = egui::PointerButton::Middle;
    let pointer = press_and_release(harness);
    harness.held_button = egui::PointerButton::Primary;
    pointer
}

#[test]
fn a_middle_click_removes_the_indicator_under_the_pointer() {
    let (mut harness, id) = with_line();
    let at = find(&mut harness, |kind| kind == Kind::Script(id));
    let action = middle_click(&mut harness, at).overlay_action;
    assert_eq!(action, Some(Action::RemoveScript(id)));
    assert_eq!(harness.card.selected_indicator(), None);
}

#[test]
fn a_middle_click_removes_a_built_in_through_the_same_action_as_delete() {
    let mut harness = Harness::new(ChartCanvas::default());
    harness.indicators.show_ema = true;
    let at = find(&mut harness, |kind| kind == Kind::BuiltIn(BuiltIn::Ema));
    let action = middle_click(&mut harness, at).overlay_action;
    assert_eq!(action, Some(Action::Remove(BuiltIn::Ema)));
}

#[test]
fn a_middle_click_takes_off_the_selected_indicator_and_its_selection() {
    let (mut harness, id) = with_line();
    let at = find(&mut harness, |kind| kind == Kind::Script(id));
    harness.pointer = Some(at);
    press_and_release(&mut harness);
    assert_eq!(harness.card.selected_indicator(), Some(Kind::Script(id)));
    let action = middle_click(&mut harness, at).overlay_action;
    assert_eq!(action, Some(Action::RemoveScript(id)));
    assert_eq!(harness.card.selected_indicator(), None);
}

#[test]
fn a_middle_click_away_from_every_indicator_removes_nothing() {
    let (mut harness, _) = with_line();
    settled(&mut harness);
    let action = middle_click(&mut harness, Pos2::new(430.0, 24.0)).overlay_action;
    assert_eq!(action, None);
}

#[test]
fn delete_removes_the_selected_indicator_through_the_legends_action() {
    let (mut harness, id) = with_line();
    let at = find(&mut harness, |kind| kind == Kind::Script(id));
    harness.pointer = Some(at);
    press_and_release(&mut harness);
    harness.events.push(key(egui::Key::Delete));
    let action = harness.frame().1.overlay_action;
    assert_eq!(action, Some(Action::RemoveScript(id)));
    assert_eq!(harness.card.selected_indicator(), None);
}

#[test]
fn backspace_removes_a_built_in_too() {
    let mut harness = Harness::new(ChartCanvas::default());
    harness.indicators.show_ema = true;
    let at = find(&mut harness, |kind| kind == Kind::BuiltIn(BuiltIn::Ema));
    harness.pointer = Some(at);
    press_and_release(&mut harness);
    harness.events.push(key(egui::Key::Backspace));
    let action = harness.frame().1.overlay_action;
    assert_eq!(action, Some(Action::Remove(BuiltIn::Ema)));
}

#[test]
fn delete_does_nothing_while_a_text_field_has_the_keyboard() {
    let (mut harness, id) = with_line();
    let at = find(&mut harness, |kind| kind == Kind::Script(id));
    harness.pointer = Some(at);
    press_and_release(&mut harness);
    harness.field_focus = true;
    settled(&mut harness);
    harness.events.push(key(egui::Key::Delete));
    let action = harness.frame().1.overlay_action;
    assert_eq!(action, None);
    assert_eq!(harness.card.selected_indicator(), Some(Kind::Script(id)));
}

#[test]
fn nothing_is_picked_while_a_drawing_tool_is_armed() {
    let (mut harness, _) = with_line();
    harness.tool = Tool::TrendLine;
    settled(&mut harness);
    for y in (24..500).step_by(3) {
        harness.pointer = Some(Pos2::new(430.0, y as f32));
        harness.frame();
        assert_eq!(harness.card.hovered_indicator(), None);
    }
}

#[test]
fn the_handles_of_a_selected_line_sit_along_it_inside_the_plot() {
    use crate::ui::pine::chart_render::PlotShapes;
    let mut shapes = PlotShapes::new(Rect::from_min_max(
        Pos2::new(0.0, 0.0),
        Pos2::new(400.0, 100.0),
    ));
    shapes.paths.push(vec![
        Pos2::new(0.0, 50.0),
        Pos2::new(300.0, 50.0),
        Pos2::new(500.0, 50.0),
    ]);
    let spots = super::indicator_pick::handle_spots(&shapes);
    assert!(spots.len() >= 4, "{spots:?}");
    assert!(spots.iter().all(|spot| shapes.region.contains(*spot)));
}

/// A selected line, in both themes, as pictures. Run by hand with `DEGENVIEW_GALLERY_DIR` set.
#[test]
#[ignore = "writes images for a person to look at"]
fn gallery_of_a_selected_indicator() {
    use crate::ui::render_tests::{Screen, gallery_dir};
    use crate::ui::theme::{self, AppTheme};
    if gallery_dir().is_none() {
        return;
    }
    let candles = super::canvas_tests::series(300);
    for (name, appearance) in [("dark", AppTheme::Dark), ("light", AppTheme::Light)] {
        let mut screen = Screen::new(vec2(760.0, 520.0));
        theme::apply(&screen.ctx, appearance);
        let mut card = ChartCard::default();
        card.set_timeframe(Timeframe::HOUR_1);
        let line = card.add_pine_instance(None, "Line", OVERLAY_LINE);
        let bars = card.add_pine_instance(None, "Bars", PANE_HISTOGRAM);
        let config = IndicatorConfig {
            show_ema: true,
            ..IndicatorConfig::default()
        };
        let mut last = None;
        let mut frame = |screen: &mut Screen, card: &mut ChartCard, events: Vec<egui::Event>| {
            theme::sync(&screen.ctx);
            let output = screen.run(events, |ui| {
                let drawings: Vec<Drawing> = Vec::new();
                let mut frame = DrawingFrame::new(&drawings, Tool::Cursor, None, 100);
                let mut replay = ReplayChartFrame {
                    selecting: false,
                    active: false,
                    picked_ms: None,
                    picked_range: None,
                };
                card.body(
                    ui,
                    "BTCUSDT",
                    &candles,
                    false,
                    None,
                    PriceScaleMode::Regular,
                    DataSource::Binance,
                    &config,
                    None,
                    1,
                    &mut frame,
                    &mut replay,
                );
            });
            last = Some(output.clone());
            output
        };
        for _ in 0..200 {
            frame(&mut screen, &mut card, Vec::new());
            if card.pine_status(line).is_some() && card.pine_status(bars).is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        for _ in 0..3 {
            frame(&mut screen, &mut card, Vec::new());
        }
        let mut at = None;
        'scan: for x in [430.0, 380.0, 470.0] {
            let mut y = 40.0;
            while y < 330.0 {
                let to = Pos2::new(x, y);
                frame(&mut screen, &mut card, vec![egui::Event::PointerMoved(to)]);
                if card.hovered_indicator() == Some(Kind::Script(line)) {
                    at = Some(to);
                    break 'scan;
                }
                y += 3.0;
            }
        }
        let at = at.expect("the line under the pointer");
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let hover = frame(&mut screen, &mut card, Vec::new());
        screen.save(&format!("indicator-hover-{name}"), hover);
        frame(&mut screen, &mut card, vec![button(true)]);
        frame(&mut screen, &mut card, vec![button(false)]);
        frame(&mut screen, &mut card, Vec::new());
        assert_eq!(card.selected_indicator(), Some(Kind::Script(line)));
        let selected = frame(&mut screen, &mut card, Vec::new());
        screen.save(&format!("indicator-selected-{name}"), selected);
        drop(last);
    }
}
