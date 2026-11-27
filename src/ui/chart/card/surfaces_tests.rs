//! The surfaces of the script panes: that a pane maps a value where the pane draws it, that its
//! bars are the script's values, and that a drawing can be placed in a pane, a maximized one
//! included.

use super::canvas_tests::{Harness, with_panes};
use super::scripts::pane_plot;
use super::snapshot_tests::input;
use super::surfaces::{PaneBarsCache, PaneSurfaceData, pane_bars, surfaces};
use super::*;
use crate::model::chart::kind::PriceSource;
use crate::model::drawings::regression::fit_bars;
use crate::model::{ChartCanvas, DrawingCommand, Tool};
use crate::pine::outputs::{DISPLAY_PANE, PlotOutput, PlotStyle};
use eframe::egui::pos2;

fn plot(values: Vec<Option<f64>>) -> PlotOutput {
    PlotOutput {
        id: 0,
        title: None,
        values,
        color: 0xFF00_00FF,
        line_width: 1,
        style: PlotStyle::Line,
        colors: Vec::new(),
        display: DISPLAY_PANE,
        hist_base: 0.0,
        offset: 0,
        force_overlay: false,
    }
}

fn output(plots: Vec<PlotOutput>) -> VisualOutput {
    VisualOutput {
        plots,
        ..VisualOutput::default()
    }
}

fn bars(count: usize) -> Vec<Kline> {
    (0..count)
        .map(|index| Kline {
            open_time: index as i64 * 60_000,
            close_time: index as i64 * 60_000 + 59_999,
            open: 1000.0,
            high: 1100.0,
            low: 900.0,
            close: 1000.0,
            volume: 5.0 + index as f64,
        })
        .collect()
}

/// What the pane surfaces of `harness` are in a snapshot of its chart as the live window lays it out.
fn pane_data(harness: &Harness, cache: &mut PaneBarsCache) -> Vec<PaneSurfaceData> {
    let ctx = egui::Context::default();
    let rect = Rect::from_min_size(Pos2::ZERO, harness.size);
    let mut found = Vec::new();
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(rect),
            ..Default::default()
        },
        |ui| {
            let snapshot = input(harness, false);
            harness
                .card
                .with_snapshot_frame(ui.painter(), rect, &snapshot, |data, layout, view| {
                    found = harness
                        .card
                        .pane_surface_data_with(layout, data.bars, view, cache);
                })
                .expect("a snapshot frame");
        },
    );
    output.textures_delta.clear();
    found
}

#[test]
fn a_pane_surface_maps_a_value_where_the_pane_draws_it() {
    let harness = with_panes(ChartCanvas::default());
    let data = pane_data(&harness, &mut PaneBarsCache::new());
    assert_eq!(data.len(), 2);
    let pane = &data[0];
    // The pane's own mapping, as `pane_shapes` writes its `y_for`.
    let (low, high) = (pane.scale.minimum, pane.scale.maximum);
    let y_for = |value: f64| {
        pane.plot.bottom()
            - ((value - low) / (high - low).max(f64::EPSILON)) as f32 * pane.plot.height()
    };
    for value in [low, (low + high) / 2.0, high, low + 0.3 * (high - low)] {
        assert!((pane.scale.y(value) - y_for(value)).abs() < 1e-3, "{value}");
    }
    assert!(pane.axis.contains(pane.plot.center()));
    assert_eq!(pane.bars.len(), harness.candles.len());
}

#[test]
fn a_folded_pane_and_a_pane_with_no_value_give_no_surface() {
    let mut harness = with_panes(ChartCanvas::default());
    let ids = harness.card.pane_ids.clone();
    harness
        .card
        .apply_pane_action(ids[0], PaneAction::ToggleCollapse);
    harness.draw();
    let data = pane_data(&harness, &mut PaneBarsCache::new());
    assert_eq!(data.len(), 1, "the folded pane has none");
    assert_eq!(data[0].pane.instance, ids[1]);
    // Nothing finite to read.
    assert!(pane_bars(&output(vec![plot(vec![None; 10])]), &bars(10)).is_none());
    assert!(pane_bars(&output(vec![plot(vec![Some(f64::NAN); 10])]), &bars(10)).is_none());
    assert!(pane_bars(&output(Vec::new()), &bars(10)).is_none());
}

#[test]
fn a_pane_without_a_pane_display_has_no_surface() {
    let mut hidden = plot(vec![Some(1.0); 10]);
    hidden.display = 0;
    assert!(pane_bars(&output(vec![hidden]), &bars(10)).is_none());
}

#[test]
fn pane_bars_carry_the_chart_times_and_volume_and_fill_gaps() {
    let values = vec![None, Some(30.0), None, Some(70.0)];
    let made = pane_bars(&output(vec![plot(values)]), &bars(4)).expect("bars");
    let closes: Vec<f64> = made.iter().map(|bar| bar.close).collect();
    assert_eq!(closes, [30.0, 30.0, 30.0, 70.0]);
    for (index, bar) in made.iter().enumerate() {
        assert_eq!(
            (bar.open, bar.high, bar.low),
            (bar.close, bar.close, bar.close)
        );
        assert_eq!(bar.open_time, index as i64 * 60_000);
        assert_eq!(bar.volume, 5.0 + index as f64);
    }
    // A shorter series sits against the newest bars.
    let short = pane_bars(&output(vec![plot(vec![Some(1.0), Some(2.0)])]), &bars(4)).unwrap();
    let closes: Vec<f64> = short.iter().map(|bar| bar.close).collect();
    assert_eq!(closes, [1.0, 1.0, 1.0, 2.0]);
}

#[test]
fn a_regression_in_a_pane_fits_the_panes_values() {
    let line: Vec<Option<f64>> = (0..20)
        .map(|index| Some(10.0 + 2.0 * index as f64))
        .collect();
    let made = pane_bars(&output(vec![plot(line)]), &bars(20)).unwrap();
    let fitted = fit_bars(&made, 0, 19 * 60_000, PriceSource::Close, false).expect("a fit");
    assert!((fitted.value_at(1.0) - fitted.value_at(0.0) - 2.0).abs() < 1e-9);
    // The chart's own bars are flat around 1000: they would give no slope at all.
    let flat = fit_bars(&bars(20), 0, 19 * 60_000, PriceSource::Close, false).unwrap();
    assert!((flat.value_at(1.0) - flat.value_at(0.0)).abs() < 1e-9);
}

#[test]
fn the_pane_bars_are_rebuilt_only_when_their_key_changes_and_go_with_the_script() {
    let mut harness = with_panes(ChartCanvas::default());
    let ids = harness.card.pane_ids.clone();
    let mut cache = PaneBarsCache::new();
    let first = pane_data(&harness, &mut cache);
    let again = pane_data(&harness, &mut cache);
    assert!(Arc::ptr_eq(&first[0].bars, &again[0].bars), "kept");
    assert_eq!(cache.len(), 2);
    // A newer bar changes the key.
    let mut next = harness.candles.last().unwrap().clone();
    next.open_time += 3_600_000;
    next.close_time += 3_600_000;
    harness.candles.push(next);
    let rebuilt = pane_data(&harness, &mut cache);
    assert!(!Arc::ptr_eq(&first[0].bars, &rebuilt[0].bars), "rebuilt");
    assert_eq!(rebuilt[0].bars.len(), harness.candles.len());
    harness.card.remove_pine_instance(ids[0]);
    harness.draw();
    let left = pane_data(&harness, &mut cache);
    assert_eq!(left.len(), 1);
    assert_eq!(cache.keys().copied().collect::<Vec<_>>(), [ids[1]]);
}

/// Clicks at `at`: a press and a release, a frame each.
fn click(harness: &mut Harness, at: Pos2) {
    harness.pointer = Some(at);
    harness.frame();
    harness.button = Some(true);
    harness.frame();
    harness.button = Some(false);
    harness.frame();
}

/// Two clicks with a trend line armed in the pane `id` of `harness`; the drawings it added.
fn draw_a_line(harness: &mut Harness, pane: Option<usize>) -> Vec<crate::model::Drawing> {
    let rect = Rect::from_min_size(Pos2::ZERO, harness.size);
    let ctx = egui::Context::default();
    let mut area = None;
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(rect),
            ..Default::default()
        },
        |ui| {
            let snapshot = input(harness, false);
            harness
                .card
                .with_snapshot_frame(ui.painter(), rect, &snapshot, |_, layout, _| {
                    area = Some(match pane {
                        Some(index) => pane_plot(layout.pane_rects[index], layout.plot),
                        None => layout.plot,
                    });
                })
                .expect("a snapshot frame");
        },
    );
    output.textures_delta.clear();
    let area = area.expect("the plot");
    harness.tool = Tool::TrendLine;
    harness.commands.clear();
    click(
        harness,
        pos2(area.left() + area.width() * 0.4, area.center().y - 5.0),
    );
    click(
        harness,
        pos2(area.left() + area.width() * 0.6, area.center().y + 5.0),
    );
    harness.frame();
    harness
        .commands
        .iter()
        .filter_map(|command| match command {
            DrawingCommand::Add(drawing) => Some(drawing.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_line_drawn_in_a_maximized_pane_belongs_to_it_and_one_on_the_chart_to_none() {
    let mut harness = with_panes(ChartCanvas::default());
    let ids = harness.card.pane_ids.clone();
    harness.draw();
    let on_chart = draw_a_line(&mut harness, None);
    assert_eq!(on_chart.len(), 1, "a line on the price chart");
    assert_eq!(on_chart[0].pane(), None);

    harness
        .card
        .apply_pane_action(ids[0], PaneAction::ToggleMaximize);
    harness.draw();
    let in_pane = draw_a_line(&mut harness, Some(0));
    assert_eq!(in_pane.len(), 1, "a line in the maximized pane");
    let pane = in_pane[0].pane().expect("it names its pane");
    assert_eq!(pane.instance, ids[0]);
    // With the price plot hidden the frame has no main surface; the pane's is there.
    let rect = Rect::from_min_size(Pos2::ZERO, harness.size);
    let ctx = egui::Context::default();
    let mut shown = (true, 0);
    let mut output = ctx.run_ui(
        egui::RawInput {
            screen_rect: Some(rect),
            ..Default::default()
        },
        |ui| {
            let snapshot = input(&harness, false);
            harness
                .card
                .with_snapshot_frame(ui.painter(), rect, &snapshot, |data, layout, view| {
                    let panes = harness.card.pane_surface_data_with(
                        layout,
                        data.bars,
                        view,
                        &mut PaneBarsCache::new(),
                    );
                    let main = view.projection(
                        layout.plot,
                        data.bars,
                        harness.card.appearance.price_format(),
                        ui.ctx(),
                    );
                    let surfaces = surfaces(main, layout.main_visible, layout.rect, &panes);
                    shown = (surfaces.main().is_some(), surfaces.iter().count());
                })
                .expect("a snapshot frame");
        },
    );
    output.textures_delta.clear();
    assert!(
        !shown.0 && shown.1 >= 1,
        "no main surface, the pane's: {shown:?}"
    );
    let instance = harness
        .card
        .pine_instances()
        .iter()
        .find(|i| i.id == ids[0]);
    assert_eq!(Some(pane), instance.map(|i| i.pane_ref()).as_ref());
}
