//! The drawing layer's input with an indicator pane under the price plot: which surface a
//! gesture belongs to, and that selection and keys still span both.

use super::*;
use crate::model::drawings::pane::PaneRef;

fn rsi() -> PaneRef {
    PaneRef {
        instance: 4,
        script: "rsi".into(),
    }
}

/// The price plot is 0..300 px tall (80..120); the pane under it is 320..400 px (0..100).
fn two_surfaces() -> Rig {
    let mut rig = Rig::new();
    rig.scale = PriceScale::linear(80.0, 120.0, 0.0, 300.0);
    rig.pane = Some(PaneSpec {
        plot: Rect::from_min_max(pos2(0.0, 320.0), pos2(1000.0, 400.0)),
        scale: PriceScale::linear(0.0, 100.0, 320.0, 80.0),
        pane: rsi(),
    });
    rig.settle();
    rig
}

fn pane_proj(rig: &Rig) -> Projection<'_> {
    let spec = rig.pane.as_ref().unwrap();
    let mut proj = projection(&rig.data, &spec.scale);
    proj.plot = spec.plot;
    proj
}

fn pane_line(rig: &Rig, id: u64, from: Pos2, to: Pos2) -> Drawing {
    let proj = pane_proj(rig);
    line_in(
        id,
        proj.anchor(from),
        proj.anchor(to),
        Tool::TrendLine.default_style(),
        false,
    )
    .in_pane(Some(rsi()))
}

#[test]
fn a_line_started_in_the_pane_commits_there_in_pane_values() {
    let mut rig = two_surfaces();
    rig.tool = Tool::TrendLine;
    let (a, b) = (pos2(200.0, 350.0), pos2(600.0, 340.0));
    rig.click(a);
    rig.click(b);
    assert_eq!(rig.drawings.len(), 1);
    let line = rig.last();
    assert_eq!(line.pane(), Some(&rsi()));
    let proj = pane_proj(&rig);
    let magnet = crate::model::MagnetMode::Off;
    let expected = [proj.bar_anchor(a, magnet).0, proj.bar_anchor(b, magnet).0];
    for (got, want) in line.anchors().iter().zip(expected) {
        assert_eq!(got.time_ms, want.time_ms);
        assert!((got.price - want.price).abs() < 1e-6, "{got:?} {want:?}");
    }
    assert!(expected[0].price < 100.0, "a pane value, not a price");
}

#[test]
fn a_line_started_on_the_price_plot_has_no_pane() {
    let mut rig = two_surfaces();
    rig.tool = Tool::TrendLine;
    rig.click(pos2(200.0, 100.0));
    rig.click(pos2(600.0, 150.0));
    assert_eq!(rig.drawings.len(), 1);
    assert_eq!(rig.last().pane(), None);
}

#[test]
fn the_second_click_outside_the_pane_is_clamped_to_it() {
    let mut rig = two_surfaces();
    rig.tool = Tool::TrendLine;
    rig.click(pos2(200.0, 350.0));
    rig.click(pos2(600.0, 100.0));
    assert_eq!(rig.drawings.len(), 1);
    let line = rig.last();
    assert_eq!(line.pane(), Some(&rsi()));
    let proj = pane_proj(&rig);
    let top = proj.anchor(pos2(600.0, proj.plot.top()));
    assert!((line.anchors()[1].price - top.price).abs() < 1e-6);
}

#[test]
fn a_press_between_the_surfaces_does_nothing() {
    let mut rig = two_surfaces();
    rig.tool = Tool::TrendLine;
    rig.click(pos2(200.0, 310.0));
    assert!(rig.drawings.is_empty());
    assert!(rig.layer.gesture.is_none());
    assert_eq!(rig.undo_steps, 0);
}

#[test]
fn hovering_the_pane_picks_only_the_panes_drawings() {
    let mut rig = two_surfaces();
    // A price-plot horizontal line whose extrapolated pixel row (price 70) falls inside the pane.
    let mut flat = Drawing::build(
        Tool::HorizontalLine,
        1,
        &[anchor(0, 70.0)],
        Tool::HorizontalLine.default_style(),
    )
    .expect("a horizontal line");
    flat.set_locked(false);
    let row = rig.px(anchor(0, 70.0)).y;
    assert!(row > 320.0 && row < 400.0, "{row}");
    rig.drawings.push(flat);
    rig.move_to(pos2(500.0, row));
    assert!(
        rig.layer.hover.is_none(),
        "the price line is not in the pane"
    );

    let line = pane_line(&rig, 2, pos2(200.0, row), pos2(800.0, row));
    rig.drawings.push(line);
    rig.move_to(pos2(500.0, row - 40.0));
    rig.move_to(pos2(500.0, row));
    assert_eq!(rig.layer.hover.map(|hit| hit.id), Some(2));
}

#[test]
fn delete_removes_a_selection_across_both_surfaces_as_one_batch() {
    let mut rig = two_surfaces();
    rig.drawings.push(trend_line(1, false));
    let line = pane_line(&rig, 2, pos2(200.0, 350.0), pos2(600.0, 340.0));
    rig.drawings.push(line);
    rig.selected = vec![1, 2];
    rig.key(Key::Delete);
    assert!(rig.drawings.is_empty());
    assert_eq!(rig.undo_steps, 1);
}

#[test]
fn a_pane_price_line_offers_no_alert() {
    let line = |pane: Option<PaneRef>| {
        Drawing::build(
            Tool::HorizontalLine,
            1,
            &[anchor(0, 50.0)],
            Tool::HorizontalLine.default_style(),
        )
        .expect("a horizontal line")
        .in_pane(pane)
    };
    assert!(menu::is_price_line(&line(None)));
    assert!(!menu::is_price_line(&line(Some(rsi()))));
}

#[test]
fn dragging_a_pane_drawing_leaves_a_selected_price_drawing_in_place() {
    let mut rig = two_surfaces();
    rig.drawings.push(trend_line(1, false));
    let line = pane_line(&rig, 2, pos2(200.0, 350.0), pos2(600.0, 350.0));
    rig.drawings.push(line);
    rig.selected = vec![1, 2];
    let before: Vec<_> = rig.drawings.iter().map(Drawing::anchors).collect();
    rig.drag(pos2(400.0, 350.0), pos2(400.0, 370.0));
    assert_eq!(
        rig.drawings[0].anchors(),
        before[0],
        "the price drawing stayed"
    );
    assert_ne!(
        rig.drawings[1].anchors(),
        before[1],
        "the pane drawing moved"
    );
    assert_eq!(rig.drawings[1].pane(), Some(&rsi()));
}

#[test]
fn a_duplicate_stays_in_its_pane() {
    let mut rig = two_surfaces();
    let line = pane_line(&rig, 2, pos2(200.0, 350.0), pos2(600.0, 340.0));
    rig.drawings.push(line);
    rig.run(Action::Duplicate, &[2]);
    assert_eq!(rig.drawings.len(), 2);
    assert_eq!(rig.drawings[1].pane(), Some(&rsi()));
}
