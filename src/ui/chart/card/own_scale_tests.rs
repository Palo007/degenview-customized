//! The axis of a compared market on a scale of its own, driven by real pointer events: a drag or
//! the wheel zooms that scale alone about its centre and turns its autoscale off, a double click
//! turns it back on, on either side of the plot and in the compare pane, in every scale mode.

use super::canvas_tests::{Harness, SIZE};
use super::navigation::OwnAxisHit;
use super::overlay_tests::{harness_with, market};
use super::*;
use crate::model::overlay::scale::OwnFit;
use crate::model::overlay::{
    AxisSide, OverlayCommand as C, OverlayId, OverlayPlacement, PANE_GROUP, ScaleChoice,
};
use eframe::egui::{Modifiers, vec2};

/// The overlays' ids: the first and the second market added.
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

/// One frame, a little later than the last, so double clicks and the wheel's smoothing count
/// time as a window does.
fn step(chart: &mut Harness) {
    chart.clock += 0.016;
    chart.frame();
}

fn settle(chart: &mut Harness) {
    for _ in 0..4 {
        step(chart);
    }
}

/// The axis of own scale `group` as the last frame laid it out.
fn axis(chart: &Harness, group: OverlayId) -> OwnAxisHit {
    chart
        .card
        .own_axes_probe
        .iter()
        .copied()
        .find(|axis| axis.group == group)
        .unwrap_or_else(|| panic!("no axis for {group:?}: {:?}", chart.card.own_axes_probe))
}

/// Presses at `from`, moves the pointer `dy` points down over a few frames and lets go.
fn drag(chart: &mut Harness, from: Pos2, dy: f32) {
    chart.pointer = Some(from);
    step(chart);
    chart.button = Some(true);
    step(chart);
    for n in 1..=6 {
        chart.pointer = Some(from + vec2(0.0, dy * n as f32 / 6.0));
        step(chart);
    }
    chart.button = Some(false);
    step(chart);
    step(chart);
}

fn double_click(chart: &mut Harness, at: Pos2) {
    chart.pointer = Some(at);
    step(chart);
    for _ in 0..2 {
        chart.button = Some(true);
        step(chart);
        chart.button = Some(false);
        step(chart);
    }
    settle(chart);
}

fn wheel(chart: &mut Harness, at: Pos2, dy: f32) {
    chart.pointer = Some(at);
    step(chart);
    chart.events.push(egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0.0, dy),
        phase: egui::TouchPhase::Move,
        modifiers: Modifiers::NONE,
    });
    for _ in 0..30 {
        step(chart);
    }
}

fn span(fit: OwnFit) -> f64 {
    fit.high - fit.low
}

fn centre(fit: OwnFit) -> f64 {
    (fit.low + fit.high) / 2.0
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6 * a.abs().max(b.abs()).max(1.0)
}

/// Dragging `group`'s axis up 120 points shows half its range about the same centre, and a
/// second drag down 240 points shows twice the range it had first.
fn assert_drag_zooms(chart: &mut Harness, group: OverlayId) {
    settle(chart);
    let before = axis(chart, group);
    assert_eq!(chart.card.own_range(group), None, "it starts autoscaled");
    drag(chart, before.rect.center(), -120.0);
    let zoomed = chart
        .card
        .own_range(group)
        .expect("the drag turned autoscale off");
    assert!(
        close(span(zoomed), span(before.fit) / 2.0),
        "{zoomed:?} from {before:?}"
    );
    assert!(close(centre(zoomed), centre(before.fit)));
    assert_eq!(
        axis(chart, group).fit,
        zoomed,
        "the lines are drawn on the zoomed range"
    );
    drag(chart, axis(chart, group).rect.center(), 240.0);
    let wide = chart.card.own_range(group).unwrap();
    assert!(
        close(span(wide), span(before.fit) * 2.0),
        "{wide:?} from {before:?}"
    );
    assert!(close(centre(wide), centre(before.fit)));
}

#[test]
fn dragging_a_right_own_axis_zooms_that_scale_and_not_the_candles() {
    let mut chart = harness_with(&[eth()], &[C::SetScale(FIRST, ScaleChoice::Own)]);
    settle(&mut chart);
    let main_before = chart.card.viewport;
    let candles = chart.card.probe.expect("drawn");
    assert!(axis(&chart, FIRST).rect.left() > candles.plot.right());
    assert_drag_zooms(&mut chart, FIRST);
    assert_eq!(
        chart.card.viewport, main_before,
        "the candles and the main axis stay"
    );
    assert!(chart.card.prices_are_autoscaled());
}

#[test]
fn dragging_a_left_own_axis_zooms_that_scale() {
    let mut chart = harness_with(
        &[eth()],
        &[
            C::SetScale(FIRST, ScaleChoice::Own),
            C::SetAxisSide(FIRST, AxisSide::Left),
        ],
    );
    settle(&mut chart);
    let candles = chart.card.probe.expect("drawn");
    assert!(axis(&chart, FIRST).rect.right() <= candles.plot.left());
    assert_drag_zooms(&mut chart, FIRST);
    assert!(chart.card.prices_are_autoscaled());
}

#[test]
fn dragging_the_compare_panes_axis_zooms_the_pane() {
    let mut chart = harness_with(
        &[eth()],
        &[C::SetPlacement(FIRST, OverlayPlacement::NewPane)],
    );
    settle(&mut chart);
    assert!(axis(&chart, PANE_GROUP).rect.top() > SIZE.y * 0.5);
    assert_drag_zooms(&mut chart, PANE_GROUP);
    assert!(chart.card.prices_are_autoscaled());
}

#[test]
fn one_own_scale_zooms_and_another_stays_on_autoscale() {
    let mut chart = harness_with(
        &[eth(), sol()],
        &[
            C::SetScale(FIRST, ScaleChoice::Own),
            C::SetAxisSide(FIRST, AxisSide::Left),
            C::SetScale(SECOND, ScaleChoice::Own),
        ],
    );
    settle(&mut chart);
    let other = axis(&chart, SECOND).fit;
    assert_drag_zooms(&mut chart, FIRST);
    assert_eq!(chart.card.own_range(SECOND), None);
    assert_eq!(
        axis(&chart, SECOND).fit,
        other,
        "the other scale did not move"
    );
}

#[test]
fn a_zoomed_scale_keeps_its_range_as_the_bars_in_view_change() {
    let mut chart = harness_with(&[eth()], &[C::SetScale(FIRST, ScaleChoice::Own)]);
    settle(&mut chart);
    let fitted = axis(&chart, FIRST).fit;
    let at = axis(&chart, FIRST).rect.center();
    drag(&mut chart, at, -60.0);
    let zoomed = chart.card.own_range(FIRST).unwrap();
    chart.card.viewport.horizontal.right_offset = 80.0;
    settle(&mut chart);
    assert_eq!(chart.card.own_range(FIRST), Some(zoomed));
    assert_eq!(axis(&chart, FIRST).fit, zoomed);
    // On autoscale the same scroll would have refitted the scale to the older, lower values.
    assert_ne!(axis(&chart, FIRST).fit, fitted);
}

#[test]
fn double_clicking_an_own_axis_turns_its_autoscale_back_on() {
    let mut chart = harness_with(&[eth()], &[C::SetScale(FIRST, ScaleChoice::Own)]);
    settle(&mut chart);
    let fitted = axis(&chart, FIRST).fit;
    let at = axis(&chart, FIRST).rect.center();
    drag(&mut chart, at, -90.0);
    assert!(chart.card.own_range(FIRST).is_some());
    let at = axis(&chart, FIRST).rect.center();
    double_click(&mut chart, at);
    assert_eq!(chart.card.own_range(FIRST), None);
    assert_eq!(axis(&chart, FIRST).fit, fitted);
}

#[test]
fn double_clicking_the_compare_panes_axis_turns_its_autoscale_back_on() {
    let mut chart = harness_with(
        &[eth()],
        &[C::SetPlacement(FIRST, OverlayPlacement::NewPane)],
    );
    settle(&mut chart);
    let at = axis(&chart, PANE_GROUP).rect.center();
    drag(&mut chart, at, -90.0);
    assert!(chart.card.own_range(PANE_GROUP).is_some());
    let at = axis(&chart, PANE_GROUP).rect.center();
    double_click(&mut chart, at);
    assert_eq!(chart.card.own_range(PANE_GROUP), None);
}

#[test]
fn the_wheel_over_an_own_axis_zooms_that_scale() {
    let mut chart = harness_with(&[eth()], &[C::SetScale(FIRST, ScaleChoice::Own)]);
    settle(&mut chart);
    let before = axis(&chart, FIRST);
    let main_before = chart.card.viewport;
    wheel(&mut chart, before.rect.center(), 60.0);
    let zoomed = chart
        .card
        .own_range(FIRST)
        .expect("the wheel turned autoscale off");
    assert!(
        span(zoomed) < span(before.fit),
        "{zoomed:?} from {before:?}"
    );
    assert!(close(centre(zoomed), centre(before.fit)));
    assert_eq!(chart.card.viewport, main_before);
}

#[test]
fn the_drag_zooms_an_own_scale_in_every_scale_mode() {
    for mode in [
        PriceScaleMode::Regular,
        PriceScaleMode::Percent,
        PriceScaleMode::Logarithmic,
    ] {
        let mut chart = harness_with(&[eth()], &[C::SetScale(FIRST, ScaleChoice::Own)]);
        chart.scale_mode = mode;
        assert_drag_zooms(&mut chart, FIRST);
    }
}

#[test]
fn escape_during_a_drag_puts_the_scale_back_on_autoscale() {
    let mut chart = harness_with(&[eth()], &[C::SetScale(FIRST, ScaleChoice::Own)]);
    settle(&mut chart);
    let from = axis(&chart, FIRST).rect.center();
    chart.pointer = Some(from);
    step(&mut chart);
    chart.button = Some(true);
    step(&mut chart);
    chart.pointer = Some(from + vec2(0.0, -80.0));
    step(&mut chart);
    assert!(chart.card.own_range(FIRST).is_some());
    chart.events.push(egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    });
    step(&mut chart);
    assert_eq!(chart.card.own_range(FIRST), None);
    chart.button = Some(false);
    step(&mut chart);
}

#[test]
fn a_reset_view_puts_every_own_scale_back_on_autoscale() {
    let mut chart = harness_with(&[eth()], &[C::SetScale(FIRST, ScaleChoice::Own)]);
    settle(&mut chart);
    let at = axis(&chart, FIRST).rect.center();
    drag(&mut chart, at, -60.0);
    assert!(chart.card.own_range(FIRST).is_some());
    chart.card.reset_view();
    assert_eq!(chart.card.own_range(FIRST), None);
}
