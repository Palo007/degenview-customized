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
    let expected =
        crate::ui::chart::canvas::CanvasStyle::resolve(&ChartCanvas::default()).clock(clock, true);
    assert!(
        drawn.texts.iter().any(|(_, text, _)| *text == expected),
        "{expected} not among {:?}",
        drawn.texts.iter().map(|t| &t.1).collect::<Vec<_>>()
    );
}

// MARK: Drag handles

const LEVEL: &str = "//@version=6
indicator(\"Level\", overlay = true)
p = input.price(0.0, \"Alert level\", confirm = true)
plot(close)
";

/// A chart with the PIVOT script selected, its inputs in view: `t` and `s` at bars 20 and 30,
/// `p` in the middle of the price range.
fn selected_pivot() -> (Harness, u64) {
    let mut harness = Harness::new(ChartCanvas::default());
    let id = harness.card.add_pine_instance(None, "Pivot", PIVOT);
    wait_for_run(&mut harness, id);
    let probe = harness.card.probe.expect("a frame was drawn");
    let values = HashMap::from([
        (
            "t".to_string(),
            InputValue::Int(harness.candles[probe.start + 20].open_time),
        ),
        (
            "s".to_string(),
            InputValue::Int(harness.candles[probe.start + 30].open_time),
        ),
        (
            "p".to_string(),
            InputValue::Float((probe.minimum + probe.maximum) / 2.0),
        ),
    ]);
    harness.card.set_pine_instance_inputs(id, &values);
    wait_for_run(&mut harness, id);
    harness.card.selected_indicator = Some(indicator_strip::Kind::Script(id));
    for _ in 0..4 {
        harness.frame();
    }
    (harness, id)
}

fn texts(harness: &mut Harness) -> Vec<String> {
    harness
        .draw()
        .0
        .texts
        .into_iter()
        .map(|(_, text, _)| text)
        .collect()
}

fn clock(harness: &Harness, index: usize) -> String {
    crate::ui::chart::canvas::CanvasStyle::resolve(&ChartCanvas::default())
        .clock(harness.candles[index].open_time, true)
}

/// Presses at `from`, drags to `to` in steps and releases; every frame's overlay action.
fn drag(
    harness: &mut Harness,
    from: egui::Pos2,
    to: egui::Pos2,
    escape: bool,
) -> Vec<indicator_strip::Action> {
    let mut actions = Vec::new();
    let mut run = |harness: &mut Harness| {
        let pointer = harness.frame().1;
        actions.extend(pointer.overlay_action);
        actions.extend(pointer.input_move);
    };
    harness.pointer = Some(from);
    run(harness);
    harness.button = Some(true);
    run(harness);
    for step in 1..=4 {
        harness.pointer = Some(from + (to - from) * (step as f32 / 4.0));
        run(harness);
    }
    if escape {
        harness.events.push(key(egui::Key::Escape));
        run(harness);
    }
    harness.button = Some(false);
    run(harness);
    run(harness);
    actions
}

#[test]
fn a_selected_script_shows_its_point_and_axis_tags() {
    let (mut harness, _) = selected_pivot();
    let probe = harness.card.probe.expect("a frame was drawn");
    let shown = texts(&mut harness);
    for index in [probe.start + 20, probe.start + 30] {
        let expected = clock(&harness, index);
        assert!(shown.contains(&expected), "{expected} not among {shown:?}");
    }
}

#[test]
fn an_unselected_script_shows_no_handles() {
    let (mut harness, _) = selected_pivot();
    let probe = harness.card.probe.expect("a frame was drawn");
    harness.card.selected_indicator = None;
    let shown = texts(&mut harness);
    let expected = clock(&harness, probe.start + 30);
    assert!(!shown.contains(&expected), "{expected} among {shown:?}");
}

#[test]
fn no_handles_while_the_scripts_settings_are_open() {
    let (mut harness, id) = selected_pivot();
    let probe = harness.card.probe.expect("a frame was drawn");
    indicator_strip::set_open_script_popover(&harness.ctx, Some((1, id)));
    let shown = texts(&mut harness);
    let expected = clock(&harness, probe.start + 30);
    assert!(!shown.contains(&expected), "{expected} among {shown:?}");
}

#[test]
fn dragging_the_time_tag_snaps_to_a_bar_and_reports_one_change() {
    let (mut harness, id) = selected_pivot();
    let probe = harness.card.probe.expect("a frame was drawn");
    let y = probe.plot.bottom() + 10.0;
    let from = egui::pos2(bar_x(&harness, probe.start + 30), y);
    let to = egui::pos2(bar_x(&harness, probe.start + 33), y);
    let actions = drag(&mut harness, from, to, false);
    let [indicator_strip::Action::SetScriptInputs(got, map)] = actions.as_slice() else {
        panic!("one change expected, got {actions:?}");
    };
    assert_eq!(*got, id);
    assert_eq!(
        map["s"],
        InputValue::Int(harness.candles[probe.start + 33].open_time)
    );
    assert_eq!(
        map["t"],
        InputValue::Int(harness.candles[probe.start + 20].open_time)
    );
}

#[test]
fn dragging_the_point_moves_time_and_price_together() {
    let (mut harness, _) = selected_pivot();
    let probe = harness.card.probe.expect("a frame was drawn");
    let from = egui::pos2(bar_x(&harness, probe.start + 20), probe.plot.center().y);
    let to = egui::pos2(
        bar_x(&harness, probe.start + 25),
        probe.plot.center().y - 40.0,
    );
    let actions = drag(&mut harness, from, to, false);
    let [indicator_strip::Action::SetScriptInputs(_, map)] = actions.as_slice() else {
        panic!("one change expected, got {actions:?}");
    };
    assert_eq!(
        map["t"],
        InputValue::Int(harness.candles[probe.start + 25].open_time)
    );
    let InputValue::Float(price) = map["p"] else {
        panic!("a price is a float");
    };
    assert!(price > (probe.minimum + probe.maximum) / 2.0);
}

#[test]
fn dragging_the_price_line_reports_a_rounded_price() {
    let mut harness = Harness::new(ChartCanvas::default());
    let id = harness.card.add_pine_instance(None, "Level", LEVEL);
    wait_for_run(&mut harness, id);
    let probe = harness.card.probe.expect("a frame was drawn");
    let mid = (probe.minimum + probe.maximum) / 2.0;
    harness.card.set_pine_instance_inputs(
        id,
        &HashMap::from([("p".to_string(), InputValue::Float(mid))]),
    );
    wait_for_run(&mut harness, id);
    harness.card.selected_indicator = Some(indicator_strip::Kind::Script(id));
    for _ in 0..4 {
        harness.frame();
    }
    let from = egui::pos2(probe.plot.right() + 20.0, probe.plot.center().y);
    let to = egui::pos2(from.x, from.y + 30.0);
    let actions = drag(&mut harness, from, to, false);
    let [indicator_strip::Action::SetScriptInputs(_, map)] = actions.as_slice() else {
        panic!("one change expected, got {actions:?}");
    };
    let InputValue::Float(price) = map["p"] else {
        panic!("a price is a float");
    };
    assert!(price < mid);
    let format = harness.card.appearance.price_format();
    assert_eq!(price, format.plain(price).parse::<f64>().unwrap());
}

#[test]
fn escape_during_a_drag_puts_it_back() {
    let (mut harness, _) = selected_pivot();
    let probe = harness.card.probe.expect("a frame was drawn");
    let y = probe.plot.bottom() + 10.0;
    let from = egui::pos2(bar_x(&harness, probe.start + 30), y);
    let to = egui::pos2(bar_x(&harness, probe.start + 33), y);
    let actions = drag(&mut harness, from, to, true);
    assert!(actions.is_empty(), "{actions:?}");
}


/// Presses a time handle at bar 30, moves to `to`, then runs `middle` and releases.
fn drag_with(
    harness: &mut Harness,
    to: egui::Pos2,
    middle: impl FnOnce(&mut Harness),
) -> Vec<indicator_strip::Action> {
    let probe = harness.card.probe.expect("a frame was drawn");
    let from = egui::pos2(bar_x(harness, probe.start + 30), probe.plot.bottom() + 10.0);
    let mut actions = Vec::new();
    let mut run = |harness: &mut Harness| {
        let pointer = harness.frame().1;
        actions.extend(pointer.overlay_action);
        actions.extend(pointer.input_move);
    };
    harness.pointer = Some(from);
    run(harness);
    harness.button = Some(true);
    run(harness);
    harness.pointer = Some(to);
    run(harness);
    run(harness);
    middle(harness);
    run(harness);
    harness.button = Some(false);
    run(harness);
    run(harness);
    actions
}

#[test]
fn a_release_past_the_right_edge_saves_the_last_bar() {
    let (mut harness, _) = selected_pivot();
    let probe = harness.card.probe.expect("a frame was drawn");
    let to = egui::pos2(probe.plot.right() + 40.0, probe.plot.bottom() + 10.0);
    let actions = drag_with(&mut harness, to, |_| {});
    let [indicator_strip::Action::SetScriptInputs(_, map)] = actions.as_slice() else {
        panic!("one change expected, got {actions:?}");
    };
    assert_eq!(
        map["s"],
        InputValue::Int(harness.candles.last().unwrap().open_time)
    );
}

#[test]
fn escape_mid_drag_cancels_even_when_the_drag_goes_on() {
    let (mut harness, _) = selected_pivot();
    let probe = harness.card.probe.expect("a frame was drawn");
    let y = probe.plot.bottom() + 10.0;
    let to = egui::pos2(bar_x(&harness, probe.start + 33), y);
    let farther = egui::pos2(bar_x(&harness, probe.start + 36), y);
    let actions = drag_with(&mut harness, to, |harness| {
        harness.events.push(key(egui::Key::Escape));
        harness.frame();
        harness.pointer = Some(farther);
        harness.frame();
    });
    assert!(actions.is_empty(), "{actions:?}");
}

#[test]
fn a_drag_cut_short_by_a_deselect_leaves_no_stale_position() {
    let (mut harness, _) = selected_pivot();
    let probe = harness.card.probe.expect("a frame was drawn");
    let to = egui::pos2(bar_x(&harness, probe.start + 36), probe.plot.bottom() + 10.0);
    let id = harness.card.selected_indicator;
    let actions = drag_with(&mut harness, to, |harness| {
        harness.card.selected_indicator = None;
        harness.frame();
    });
    assert!(actions.is_empty(), "{actions:?}");
    harness.card.selected_indicator = id;
    harness.pointer = None;
    for _ in 0..3 {
        harness.frame();
    }
    let shown = texts(&mut harness);
    let rest = clock(&harness, probe.start + 30);
    let stale = clock(&harness, probe.start + 36);
    assert!(shown.contains(&rest), "{rest} not among {shown:?}");
    assert!(!shown.contains(&stale), "{stale} among {shown:?}");
}

#[test]
fn no_handles_while_another_tool_or_a_pick_holds_the_chart() {
    let (mut harness, _) = selected_pivot();
    let probe = harness.card.probe.expect("a frame was drawn");
    let tag = clock(&harness, probe.start + 30);
    harness.tool = crate::model::Tool::TrendLine;
    let shown = texts(&mut harness);
    assert!(!shown.contains(&tag), "{tag} among {shown:?}");
    harness.tool = crate::model::Tool::Cursor;
    harness.picking = true;
    let shown = texts(&mut harness);
    assert!(!shown.contains(&tag), "{tag} among {shown:?}");
}

#[test]
fn a_leftover_logs_pick_kind_does_not_block_panning_an_input_pick() {
    let mut harness = picking();
    harness.card.set_pick_kind(crate::ui::replay::overlay::PickKind::LogsRange);
    let before = harness.card.probe.expect("a frame was drawn").start;
    let from = egui::pos2(bar_x(&harness, before + 15), centre_y(&harness));
    harness.pointer = Some(from);
    harness.frame();
    harness.button = Some(true);
    harness.frame();
    harness.pointer = Some(from + egui::vec2(80.0, 0.0));
    harness.frame();
    harness.button = Some(false);
    harness.frame();
    assert_ne!(harness.card.probe.expect("a frame was drawn").start, before);
}

#[test]
fn a_drag_on_a_handle_does_not_pan_or_scale() {
    let (mut harness, _) = selected_pivot();
    let before = harness.card.probe.expect("a frame was drawn");
    let y = before.plot.bottom() + 10.0;
    let from = egui::pos2(bar_x(&harness, before.start + 30), y);
    let to = egui::pos2(bar_x(&harness, before.start + 40), y);
    drag(&mut harness, from, to, false);
    let after = harness.card.probe.expect("a frame was drawn");
    assert_eq!(
        (before.start, before.minimum, before.maximum),
        (after.start, after.minimum, after.maximum)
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
    for (shown, source, name, asking) in [
        ("point", PIVOT, "point", true),
        ("price", PRICE, "price", true),
        ("handles", PIVOT, "handles", false),
    ] {
        for (look, appearance) in [("dark", AppTheme::Dark), ("light", AppTheme::Light)] {
            let mut screen = Screen::new(egui::vec2(760.0, 520.0));
            theme::apply(&screen.ctx, appearance);
            let mut card = ChartCard::default();
            card.set_timeframe(crate::model::Timeframe::HOUR_1);
            let id = card.add_pine_instance(None, name, source);
            if asking {
                card.begin_input_pick(input_plan(source));
            }
            let config = crate::model::IndicatorConfig::default();
            let frame =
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
            if !asking {
                let bar = |index: usize| candles[probe.start + index].open_time;
                card.set_pine_instance_inputs(
                    id,
                    &HashMap::from([
                        ("t".to_string(), InputValue::Int(bar(40))),
                        ("s".to_string(), InputValue::Int(bar(70))),
                        (
                            "p".to_string(),
                            InputValue::Float((probe.minimum + probe.maximum) / 2.0),
                        ),
                    ]),
                );
                card.selected_indicator = Some(indicator_strip::Kind::Script(id));
                for _ in 0..200 {
                    frame(&mut screen, &mut card, Vec::new());
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    if card.pine_status(id).is_some() {
                        break;
                    }
                }
                for _ in 0..3 {
                    frame(&mut screen, &mut card, Vec::new());
                }
            }
            let x = probe.plot.left()
                + probe.slot_width * ((probe.start + 40 - probe.start) as f32 + 0.5 + probe.lead);
            let at = egui::pos2(x, probe.plot.center().y - 40.0);
            frame(&mut screen, &mut card, vec![egui::Event::PointerMoved(at)]);
            let output = frame(&mut screen, &mut card, Vec::new());
            let file = if asking { "input-pick" } else { "input" };
            screen.save(&format!("{file}-{shown}-{look}"), output);
        }
    }
}
