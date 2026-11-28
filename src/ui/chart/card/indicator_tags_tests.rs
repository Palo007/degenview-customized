//! Indicator value and name tags: which plots get one, what it says, and the setting that turns
//! them on and off.

use super::canvas_tests::{Harness, gather, wait_for_run};
use super::indicator_tags::{PlotTag, placed, plot_tags};
use crate::model::ChartCanvas;
use crate::pine::compiler::program::VisualOutput;
use crate::pine::outputs::{DISPLAY_ALL, DISPLAY_PANE, PlotOutput};
use eframe::egui::{Color32, Pos2, Rect};

const GREEN: u32 = 0x0AC81EFF;

fn plot(title: &str, values: &[Option<f64>]) -> PlotOutput {
    PlotOutput {
        title: Some(title.to_owned()),
        values: values.to_vec(),
        color: GREEN,
        ..PlotOutput::default()
    }
}

fn output(plots: Vec<PlotOutput>) -> VisualOutput {
    VisualOutput {
        plots,
        bar_count: 3,
        ..VisualOutput::default()
    }
}

#[test]
fn a_plot_is_tagged_with_its_last_value_and_its_colour_there() {
    let mut line = plot("Close", &[Some(1.0), Some(2.0), Some(3.0)]);
    line.colors = vec![None, None, Some(0xFF0000FF)];
    let tags = plot_tags(&output(vec![line]), "EMA");
    assert_eq!(
        tags,
        vec![PlotTag {
            value: 3.0,
            color: Color32::from_rgb(255, 0, 0),
            name: "EMA".to_owned(),
        }]
    );
}

#[test]
fn a_last_bar_with_no_value_falls_back_to_the_latest_one_the_plot_has() {
    let tags = plot_tags(&output(vec![plot("A", &[Some(1.0), Some(2.0), None])]), "X");
    assert_eq!(tags[0].value, 2.0);
    assert_eq!(tags[0].color, Color32::from_rgb(10, 200, 30));
    assert!(plot_tags(&output(vec![plot("A", &[None, None])]), "X").is_empty());
}

#[test]
fn hidden_and_unlabelled_plots_get_no_tag() {
    let mut hidden = plot("Hidden", &[Some(1.0)]);
    hidden.display &= !DISPLAY_PANE;
    let mut off_scale = plot("Off", &[Some(1.0)]);
    off_scale.display = DISPLAY_ALL & !crate::pine::outputs::DISPLAY_PRICE_SCALE;
    let mut clear = plot("Clear", &[Some(1.0)]);
    clear.color = 0x0AC81E00;
    let shown = plot("Shown", &[Some(1.0)]);
    let tags = plot_tags(&output(vec![hidden, off_scale, clear, shown]), "X");
    assert_eq!(tags.len(), 1);
    assert_eq!(tags[0].name, "X");
}

#[test]
fn a_name_carries_the_plot_title_only_when_the_script_has_several_tagged_plots() {
    let two = output(vec![
        plot("Upper", &[Some(2.0)]),
        plot("Lower", &[Some(1.0)]),
    ]);
    let names: Vec<_> = plot_tags(&two, "BB").into_iter().map(|t| t.name).collect();
    assert_eq!(names, ["BB · Upper", "BB · Lower"]);
    let one = output(vec![plot("Upper", &[Some(2.0)])]);
    assert_eq!(plot_tags(&one, "RSI")[0].name, "RSI");
}

#[test]
fn only_tags_inside_the_bounds_are_placed() {
    let tags = plot_tags(
        &output(vec![plot("A", &[Some(1.0)]), plot("B", &[Some(100.0)])]),
        "X",
    );
    let bounds = Rect::from_min_max(Pos2::ZERO, Pos2::new(10.0, 50.0));
    let out = placed(&tags, bounds, &|value| value as f32, &|value| {
        format!("{value}")
    });
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].2.value, "1");
}

const OVERLAY: &str = "//@version=6\nindicator(\"Over\", overlay = true)\nplot(close, \"Close\", color = color.rgb(10, 200, 30))\n";
const PANE: &str =
    "//@version=6\nindicator(\"Pane\")\nplot(close, \"Close\", color = color.rgb(10, 200, 30))\n";
const HIDDEN: &str = "//@version=6\nindicator(\"Over\", overlay = true)\nplot(close, \"Close\", color = color.rgb(10, 200, 30), display = display.none)\n";

/// How many rectangles of the tag colour one frame paints.
fn tags_drawn(canvas: ChartCanvas, script: &str) -> usize {
    let mut harness = Harness::new(canvas);
    let id = harness.card.add_pine_instance(None, "Name", script);
    wait_for_run(&mut harness, id);
    harness.frame();
    let (shapes, _) = harness.frame();
    gather(&shapes)
        .rects
        .iter()
        .filter(|(_, fill)| *fill == Color32::from_rgb(10, 200, 30))
        .count()
}

fn canvas(values: bool, names: bool) -> ChartCanvas {
    ChartCanvas {
        indicator_value_labels: values,
        indicator_name_labels: names,
        ..ChartCanvas::default()
    }
}

#[test]
fn an_overlay_and_a_pane_plot_each_get_a_value_tag_unless_the_setting_is_off() {
    assert_eq!(tags_drawn(canvas(true, false), OVERLAY), 1);
    assert_eq!(tags_drawn(canvas(true, false), PANE), 1);
    assert_eq!(tags_drawn(canvas(false, false), OVERLAY), 0);
    assert_eq!(tags_drawn(canvas(false, false), PANE), 0);
}

#[test]
fn a_plot_with_display_none_has_no_tag() {
    assert_eq!(tags_drawn(canvas(true, true), HIDDEN), 0);
}

#[test]
fn name_labels_add_a_tag_beside_the_value_one_and_stand_alone_without_it() {
    assert_eq!(tags_drawn(canvas(true, true), OVERLAY), 2);
    assert_eq!(tags_drawn(canvas(true, true), PANE), 2);
    assert_eq!(tags_drawn(canvas(false, true), OVERLAY), 1);
    assert_eq!(tags_drawn(canvas(false, true), PANE), 1);
}
