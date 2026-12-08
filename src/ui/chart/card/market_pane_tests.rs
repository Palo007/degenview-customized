//! A compared market placed in a pane of its own: one pane per market, which folds, maximizes,
//! resizes, zooms and moves as an indicator pane does. Driven by real pointer events; a zoom or a
//! height the user settles on goes to the workspace as an overlay command, once the gesture is over.

use super::canvas_tests::Harness;
use super::overlay_tests::{harness_with, market};
use super::own_scale_tests::{double_click, drag, settle, step, wheel};
use super::*;
use crate::model::chart::pane::{PaneKey, PaneZoom};
use crate::model::overlay::{OverlayCommand as C, OverlayId, OverlayPlacement};
use crate::ui::chart::buttons::PaneAction;
use crate::ui::chart::indicator_action::Kind;
use eframe::egui::{Shape, pos2, vec2};

const FIRST: OverlayId = OverlayId(1);
const SECOND: OverlayId = OverlayId(2);

fn eth() -> (&'static str, Vec<Kline>) {
    ("ETHUSDT", market(300, |n| 4_000.0 + n as f64))
}

fn sol() -> (&'static str, Vec<Kline>) {
    (
        "SOLUSDT",
        market(300, |n| 150.0 + (n as f64 * 0.3).sin() * 10.0),
    )
}

fn in_panes(markets: &[(&'static str, Vec<Kline>)], extra: &[C]) -> Harness {
    let mut commands: Vec<C> = (1..=markets.len() as u64)
        .map(|id| C::SetPlacement(OverlayId(id), OverlayPlacement::NewPane))
        .collect();
    commands.extend_from_slice(extra);
    let mut chart = harness_with(markets, &commands);
    settle(&mut chart);
    chart
}

fn pane_rect(chart: &Harness, id: OverlayId) -> Rect {
    chart
        .card
        .pane_probe
        .iter()
        .find(|(key, _)| *key == PaneKey::Market(id))
        .map(|(_, rect)| *rect)
        .unwrap_or_else(|| panic!("no pane for {id:?}: {:?}", chart.card.pane_probe))
}

/// A point on the pane's value axis, right of the plot.
fn axis_point(chart: &Harness, id: OverlayId) -> Pos2 {
    let plot = chart.card.probe.expect("drawn").plot;
    pos2(plot.right() + 12.0, pane_rect(chart, id).center().y)
}

fn zoom_of(chart: &Harness, id: OverlayId) -> PaneZoom {
    chart.card.pane_zoom(PaneKey::Market(id))
}

/// What the workspace does with the card's commands: applies them to the list and hands it back.
fn apply_commands(chart: &mut Harness) -> Vec<C> {
    let commands = chart.card.take_overlay_commands();
    let mut list = chart.card.overlay_list().clone();
    for command in &commands {
        list.apply(*command);
    }
    let feeds = [eth(), sol()]
        .iter()
        .take(list.len())
        .map(|(_, candles)| super::overlay_tests::feed(candles.clone()))
        .collect();
    chart
        .card
        .set_overlays(list, feeds, 2, DataSource::Binance, "BTCUSDT");
    commands
}

#[test]
fn two_new_pane_markets_get_two_panes() {
    let chart = in_panes(&[eth(), sol()], &[]);
    let keys: Vec<PaneKey> = chart.card.pane_probe.iter().map(|(key, _)| *key).collect();
    assert_eq!(keys, [PaneKey::Market(FIRST), PaneKey::Market(SECOND)]);
    let (a, b) = (pane_rect(&chart, FIRST), pane_rect(&chart, SECOND));
    assert!(a.bottom() <= b.top() + 0.5, "{a:?} above {b:?}");
    let plot = chart.card.probe.expect("drawn").plot;
    assert!(a.top() >= plot.bottom() - 1.0, "under the chart");
    assert!(a.height() > 40.0 && b.height() > 40.0);
}

#[test]
fn dragging_a_market_pane_axis_zooms_it_and_queues_set_pane_zoom() {
    let mut chart = in_panes(&[eth()], &[]);
    assert!(zoom_of(&chart, FIRST).is_fit());
    let at = axis_point(&chart, FIRST);
    drag(&mut chart, at, -120.0);
    let zoom = zoom_of(&chart, FIRST);
    assert!((zoom.factor - 0.5).abs() < 1e-6, "{zoom:?}");
    let commands = chart.card.take_overlay_commands();
    assert_eq!(commands, vec![C::SetPaneZoom(FIRST, zoom)]);
}

#[test]
fn dragging_a_market_pane_axis_does_not_reset_the_zoom_each_frame() {
    let mut chart = in_panes(&[eth()], &[]);
    let from = axis_point(&chart, FIRST);
    chart.pointer = Some(from);
    step(&mut chart);
    chart.button = Some(true);
    step(&mut chart);
    chart.pointer = Some(from + vec2(0.0, -60.0));
    step(&mut chart);
    let mid = zoom_of(&chart, FIRST);
    assert!(mid.factor < 1.0);
    // Held, the zoom is the card's: nothing is sent, and the list is not stale for it.
    for _ in 0..5 {
        step(&mut chart);
    }
    assert_eq!(zoom_of(&chart, FIRST), mid);
    assert!(chart.card.take_overlay_commands().is_empty());
    assert!(!chart.card.overlays_stale(
        2,
        DataSource::Binance,
        "BTCUSDT",
        chart.card.overlay_list()
    ));
    chart.button = Some(false);
    settle(&mut chart);
    assert_eq!(zoom_of(&chart, FIRST), mid);
    // The workspace has not applied the command yet: the card still shows what was dragged.
    assert_eq!(chart.card.take_overlay_commands().len(), 1);
    settle(&mut chart);
    assert_eq!(zoom_of(&chart, FIRST), mid);
}

#[test]
fn the_wheel_on_a_market_pane_axis_zooms_it_and_commits_once() {
    let mut chart = in_panes(&[eth()], &[]);
    let at = axis_point(&chart, FIRST);
    wheel(&mut chart, at, 40.0);
    assert!(zoom_of(&chart, FIRST).factor < 1.0);
    let commands = chart.card.take_overlay_commands();
    assert_eq!(commands.len(), 1, "{commands:?}");
    assert!(matches!(commands[0], C::SetPaneZoom(FIRST, _)));
}

#[test]
fn dragging_a_zoomed_market_pane_pans_it() {
    let zoomed = PaneZoom::stretched(PaneZoom::default(), 0.5);
    let mut chart = in_panes(&[eth()], &[C::SetPaneZoom(FIRST, zoomed)]);
    assert_eq!(zoom_of(&chart, FIRST), zoomed);
    let plot = chart.card.probe.expect("drawn").plot;
    let rect = pane_rect(&chart, FIRST);
    drag(&mut chart, pos2(plot.center().x, rect.center().y), 30.0);
    let panned = zoom_of(&chart, FIRST);
    assert!(panned.shift > 0.0, "{panned:?}");
    assert_eq!(panned.factor, zoomed.factor);
    assert!(matches!(
        chart.card.take_overlay_commands().as_slice(),
        [C::SetPaneZoom(FIRST, _)]
    ));
}

#[test]
fn double_click_on_a_market_pane_axis_fits_it() {
    let zoomed = PaneZoom::stretched(PaneZoom::default(), 0.25);
    let mut chart = in_panes(&[eth()], &[C::SetPaneZoom(FIRST, zoomed)]);
    let at = axis_point(&chart, FIRST);
    double_click(&mut chart, at);
    assert!(zoom_of(&chart, FIRST).is_fit());
    assert_eq!(
        chart.card.take_overlay_commands(),
        vec![C::SetPaneZoom(FIRST, PaneZoom::default())]
    );
}

#[test]
fn a_market_pane_collapses_and_maximizes() {
    let mut chart = in_panes(&[eth(), sol()], &[]);
    let open = pane_rect(&chart, FIRST).height();
    chart
        .card
        .apply_market_pane_action(FIRST, PaneAction::ToggleCollapse);
    assert_eq!(
        apply_commands(&mut chart),
        vec![C::SetPaneCollapsed(FIRST, true)]
    );
    settle(&mut chart);
    assert!(pane_rect(&chart, FIRST).height() < open / 2.0);
    chart
        .card
        .apply_market_pane_action(SECOND, PaneAction::ToggleMaximize);
    assert_eq!(chart.card.maximized_pane, Some(PaneKey::Market(SECOND)));
    settle(&mut chart);
    assert!(pane_rect(&chart, SECOND).height() > chart.size.y * 0.6);
    chart
        .card
        .apply_market_pane_action(SECOND, PaneAction::ToggleMaximize);
    assert_eq!(chart.card.maximized_pane, None);
}

#[test]
fn a_market_pane_moves_only_among_market_panes() {
    let mut chart = in_panes(&[eth(), sol()], &[]);
    chart
        .card
        .apply_market_pane_action(FIRST, PaneAction::MoveDown);
    assert_eq!(apply_commands(&mut chart), vec![C::MovePane(FIRST, false)]);
    settle(&mut chart);
    let keys: Vec<PaneKey> = chart.card.pane_probe.iter().map(|(key, _)| *key).collect();
    assert_eq!(keys, [PaneKey::Market(SECOND), PaneKey::Market(FIRST)]);
    // The last market pane has no pane below it to trade with: the model says nothing changed.
    chart
        .card
        .apply_market_pane_action(FIRST, PaneAction::MoveDown);
    let mut list = chart.card.overlay_list().clone();
    for command in chart.card.take_overlay_commands() {
        assert!(!list.apply(command));
    }
}

/// Moves the pointer over the chart until it is on the compared line `id`.
fn find_line(chart: &mut Harness, id: OverlayId) -> Pos2 {
    settle(chart);
    let plot = chart.card.probe.expect("drawn").plot;
    let bottom = chart
        .card
        .pane_probe
        .iter()
        .map(|(_, rect)| rect.bottom())
        .fold(plot.bottom(), f32::max);
    for fraction in [0.5, 0.35, 0.65, 0.2, 0.8] {
        let x = plot.left() + plot.width() * fraction;
        let mut y = plot.top();
        while y < bottom {
            let at = pos2(x, y);
            chart.pointer = Some(at);
            step(chart);
            if chart.card.hovered_indicator() == Some(Kind::Overlay(id)) {
                return at;
            }
            y += 2.0;
        }
    }
    panic!("no compared line under the pointer");
}

fn press_and_release(chart: &mut Harness, at: Pos2, button: egui::PointerButton) {
    for pressed in [true, false] {
        chart.events.push(egui::Event::PointerButton {
            pos: at,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        step(chart);
    }
}

#[test]
fn a_compared_line_is_a_pick_target() {
    let mut on_the_plot = harness_with(&[eth()], &[]);
    settle(&mut on_the_plot);
    find_line(&mut on_the_plot, FIRST);
    let mut in_its_pane = in_panes(&[eth()], &[]);
    let at = find_line(&mut in_its_pane, FIRST);
    assert!(pane_rect(&in_its_pane, FIRST).contains(at), "{at:?}");
    // A click selects it.
    press_and_release(&mut in_its_pane, at, egui::PointerButton::Primary);
    assert_eq!(
        in_its_pane.card.selected_indicator(),
        Some(Kind::Overlay(FIRST))
    );
}

#[test]
fn delete_removes_the_selected_compared_line() {
    let mut chart = in_panes(&[eth(), sol()], &[]);
    let at = find_line(&mut chart, SECOND);
    press_and_release(&mut chart, at, egui::PointerButton::Primary);
    chart.events.push(egui::Event::Key {
        key: egui::Key::Delete,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    });
    let action = chart.frame().1.overlay_action;
    assert_eq!(
        action,
        Some(crate::ui::chart::indicator_action::Action::Overlay(
            C::Remove(SECOND)
        ))
    );
    assert_eq!(chart.card.selected_indicator(), None);
}

#[test]
fn right_click_on_a_compared_line_opens_its_menu() {
    let mut chart = in_panes(&[eth()], &[]);
    let at = find_line(&mut chart, FIRST);
    chart.events.push(egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Secondary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    chart.events.push(egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Secondary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    let (_, pointer) = chart.frame();
    assert!(pointer.context.is_none(), "not the chart's own menu");
    assert_eq!(chart.card.overlay_menu_open(), Some(FIRST));
    assert_eq!(chart.card.selected_indicator(), Some(Kind::Overlay(FIRST)));
    // It stays up while the pointer rests, and a click elsewhere puts it away.
    step(&mut chart);
    assert_eq!(chart.card.overlay_menu_open(), Some(FIRST));
    let away = chart.card.probe.expect("drawn").plot.left_top() + vec2(4.0, 4.0);
    chart.pointer = Some(away);
    step(&mut chart);
    press_and_release(&mut chart, away, egui::PointerButton::Primary);
    step(&mut chart);
    assert_eq!(chart.card.overlay_menu_open(), None);
}

#[test]
fn no_drawing_on_a_market_pane() {
    let mut chart = in_panes(&[eth()], &[]);
    let added = super::surfaces_tests::draw_a_line(&mut chart, Some(0));
    assert!(added.is_empty(), "{added:?}");
}

#[test]
fn the_crosshair_rings_the_market_in_its_pane() {
    let mut chart = in_panes(&[eth()], &[]);
    let rect = pane_rect(&chart, FIRST);
    let plot = chart.card.probe.expect("drawn").plot;
    chart.pointer = Some(pos2(plot.center().x, rect.center().y));
    let shapes = {
        step(&mut chart);
        chart.frame().0
    };
    let color = chart.card.overlay_list().get(FIRST).expect("overlay").color;
    let color = Color32::from_rgba_unmultiplied(color.r, color.g, color.b, color.a);
    let mut rings = Vec::new();
    for clipped in &shapes {
        collect_rings(&clipped.shape, color, &mut rings);
    }
    assert!(
        rings.iter().any(|centre| rect.contains(*centre)),
        "{rings:?} in {rect:?}"
    );
}

fn collect_rings(shape: &Shape, color: Color32, out: &mut Vec<Pos2>) {
    match shape {
        Shape::Circle(circle) if circle.stroke.color == color => out.push(circle.center),
        Shape::Vec(shapes) => shapes
            .iter()
            .for_each(|shape| collect_rings(shape, color, out)),
        _ => {}
    }
}
