use super::*;
use crate::model::chart::canvas::ChartCanvas;
use crate::ui::chart::card::canvas_tests::{Harness, wait_for_run};
use eframe::egui::Rect;

const PIVOT: &str = "//@version=6
indicator(\"Pivot\", overlay = true)
t = input.time(timestamp(\"2020-01-01\"), \"HIGHEST Pivot Point/Price\", confirm = true, inline = \"p\", tooltip = \"Choose a strong RESISTANCE level\")
p = input.price(0.0, \"Level\", confirm = true, inline = \"p\")
s = input.time(timestamp(\"2020-01-01\"), \"Start\", confirm = true)
plot(close)
";

fn key(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

/// A chart that is asking for the PIVOT script's two steps, settled.
fn picking() -> Harness {
    let mut harness = Harness::new(ChartCanvas::default());
    let id = harness.card.add_pine_instance(None, "Pivot", PIVOT);
    wait_for_run(&mut harness, id);
    harness.card.begin_input_pick(input_plan(PIVOT));
    for _ in 0..4 {
        harness.frame();
    }
    harness
}

/// The x of a bar's centre, from the last frame's geometry.
fn bar_x(harness: &Harness, index: usize) -> f32 {
    let probe = harness.card.probe.expect("a frame was drawn");
    probe.plot.left() + probe.slot_width * ((index - probe.start) as f32 + 0.5 + probe.lead)
}

fn click(harness: &mut Harness, at: egui::Pos2) -> ChartPointer {
    harness.pointer = Some(at);
    harness.frame();
    harness.button = Some(true);
    harness.frame();
    harness.button = Some(false);
    harness.frame().1
}

fn centre_y(harness: &Harness) -> f32 {
    harness
        .card
        .probe
        .expect("a frame was drawn")
        .plot
        .center()
        .y
}

#[test]
fn a_click_on_a_bar_sets_the_points_time_and_price() {
    let mut harness = picking();
    assert_eq!(harness.card.input_pick_position(), Some((1, 2)));
    let probe = harness.card.probe.expect("a frame was drawn");
    let at = egui::pos2(bar_x(&harness, probe.start + 15), centre_y(&harness));
    let pointer = click(&mut harness, at);
    assert_eq!(harness.card.input_pick_position(), Some((2, 2)));
    assert!(pointer.input_pick.is_none());
}

#[test]
fn the_last_click_ends_the_pick_with_every_value() {
    let mut harness = picking();
    let probe = harness.card.probe.expect("a frame was drawn");
    let first = probe.start + 15;
    let second = probe.start + 30;
    let y = centre_y(&harness);
    let (first_at, second_at) = (
        egui::pos2(bar_x(&harness, first), y),
        egui::pos2(bar_x(&harness, second), y),
    );
    click(&mut harness, first_at);
    let pointer = click(&mut harness, second_at);
    let Some(InputPickEnd::Done(values)) = pointer.input_pick else {
        panic!("the second click should end the pick");
    };
    assert_eq!(
        values["t"],
        InputValue::Int(harness.candles[first].open_time)
    );
    assert_eq!(
        values["s"],
        InputValue::Int(harness.candles[second].open_time)
    );
    let InputValue::Float(price) = values["p"] else {
        panic!("the price is a float");
    };
    let tolerance = 1.5 * (probe.maximum - probe.minimum) / f64::from(probe.plot.height());
    let expected = probe.maximum - (probe.maximum - probe.minimum) * 0.5;
    assert!((price - expected).abs() <= tolerance + (probe.maximum - probe.minimum) * 0.1);
    assert!(!harness.card.is_picking_inputs());
}

#[test]
fn escape_cancels_and_reports_it() {
    let mut harness = picking();
    harness.events.push(key(egui::Key::Escape));
    let pointer = harness.frame().1;
    assert_eq!(pointer.input_pick, Some(InputPickEnd::Cancelled));
    assert!(!harness.card.is_picking_inputs());
}

#[test]
fn a_click_over_blank_space_is_ignored_for_a_time() {
    let mut harness = picking();
    let probe = harness.card.probe.expect("a frame was drawn");
    // Right of the newest bar: the reserved free slots.
    let at = egui::pos2(probe.plot.right() - 3.0, centre_y(&harness));
    click(&mut harness, at);
    assert_eq!(harness.card.input_pick_position(), Some((1, 2)));
}

#[test]
fn a_drag_while_picking_pans_and_picks_nothing() {
    let mut harness = picking();
    let before = harness.card.probe.expect("a frame was drawn").start;
    let y = centre_y(&harness);
    let from = egui::pos2(bar_x(&harness, before + 15), y);
    harness.pointer = Some(from);
    harness.frame();
    harness.button = Some(true);
    harness.frame();
    harness.pointer = Some(from + egui::vec2(80.0, 0.0));
    harness.frame();
    harness.button = Some(false);
    harness.frame();
    assert_eq!(harness.card.input_pick_position(), Some((1, 2)));
    assert_ne!(harness.card.probe.expect("a frame was drawn").start, before);
}

#[test]
fn picking_never_reports_a_replay_bar() {
    let mut harness = picking();
    let probe = harness.card.probe.expect("a frame was drawn");
    let at = egui::pos2(bar_x(&harness, probe.start + 15), centre_y(&harness));
    click(&mut harness, at);
    assert_eq!(harness.picked_ms, None);
}

fn note_rect(harness: &Harness) -> Rect {
    harness
        .ctx
        .memory(|memory| memory.area_rect(egui::Id::new(("input-pick-bar", 1u64))))
        .expect("the note bar was shown")
}

#[test]
fn the_cancel_button_cancels_the_pick() {
    let mut harness = picking();
    let bar = note_rect(&harness);
    let on_text = egui::pos2(bar.left() + 20.0, bar.center().y);
    click(&mut harness, on_text);
    assert!(harness.card.is_picking_inputs(), "text is not the button");
    let cancel = egui::pos2(bar.right() - 30.0, bar.center().y);
    let pointer = click(&mut harness, cancel);
    assert_eq!(pointer.input_pick, Some(InputPickEnd::Cancelled));
    assert!(!harness.card.is_picking_inputs());
}

#[test]
fn the_note_names_the_input_and_its_tooltip() {
    let mut harness = picking();
    let (drawn, _) = harness.draw();
    let has = |wanted: &str| drawn.texts.iter().any(|(_, text, _)| text.contains(wanted));
    assert!(has("HIGHEST Pivot Point/Price"));
    assert!(has("Choose a strong RESISTANCE level"));
    assert!(has("1 of 2"));
}

#[test]
fn the_marker_tags_name_the_bar_and_price_under_the_pointer() {
    let mut harness = picking();
    let probe = harness.card.probe.expect("a frame was drawn");
    let index = probe.start + 20;
    let clock = harness.candles[index].open_time;
    harness.pointer = Some(egui::pos2(bar_x(&harness, index), centre_y(&harness)));
    let (drawn, _) = harness.draw();
    let expected = crate::ui::chart::canvas::CanvasStyle::resolve(&ChartCanvas::default()).clock(clock, true);
    assert!(
        drawn.texts.iter().any(|(_, text, _)| *text == expected),
        "{expected} not among {:?}",
        drawn.texts.iter().map(|t| &t.1).collect::<Vec<_>>()
    );
}

/// The point step and a price-only step, in both themes, as pictures. Run by hand with
/// `DEGENVIEW_GALLERY_DIR` set.
#[test]
#[ignore = "writes images for a person to look at"]
fn gallery_of_an_input_pick() {
    use crate::model::Tool;
    use crate::ui::render_tests::{Screen, gallery_dir};
    use crate::ui::replay::overlay::ReplayChartFrame;
    use crate::ui::theme::{self, AppTheme};
    if gallery_dir().is_none() {
        return;
    }
    const PRICE: &str = "//@version=6
indicator(\"Level\", overlay = true)
p = input.price(0.0, \"Alert level\", confirm = true, tooltip = \"Click where the line goes\")
plot(close)
";
    let candles = crate::ui::chart::card::canvas_tests::series(300);
    for (shown, source, name) in [("point", PIVOT, "point"), ("price", PRICE, "price")] {
        for (look, appearance) in [("dark", AppTheme::Dark), ("light", AppTheme::Light)] {
            let mut screen = Screen::new(egui::vec2(760.0, 520.0));
            theme::apply(&screen.ctx, appearance);
            let mut card = ChartCard::default();
            card.set_timeframe(crate::model::Timeframe::HOUR_1);
            let id = card.add_pine_instance(None, name, source);
            card.begin_input_pick(input_plan(source));
            let config = crate::model::IndicatorConfig::default();
            let mut frame =
                |screen: &mut Screen, card: &mut ChartCard, events: Vec<egui::Event>| {
                    theme::sync(&screen.ctx);
                    screen.run(events, |ui| {
                        let drawings: Vec<crate::model::Drawing> = Vec::new();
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
                            crate::model::chart::price_scale::PriceScaleMode::Regular,
                            crate::model::DataSource::Binance,
                            &config,
                            None,
                            1,
                            &mut frame,
                            &mut replay,
                        );
                    })
                };
            for _ in 0..200 {
                frame(&mut screen, &mut card, Vec::new());
                if card.pine_status(id).is_some() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            for _ in 0..3 {
                frame(&mut screen, &mut card, Vec::new());
            }
            let probe = card.probe.expect("a frame was drawn");
            let x = probe.plot.left()
                + probe.slot_width * ((probe.start + 40 - probe.start) as f32 + 0.5 + probe.lead);
            let at = egui::pos2(x, probe.plot.center().y - 40.0);
            frame(&mut screen, &mut card, vec![egui::Event::PointerMoved(at)]);
            let output = frame(&mut screen, &mut card, Vec::new());
            screen.save(&format!("input-pick-{shown}-{look}"), output);
        }
    }
}
