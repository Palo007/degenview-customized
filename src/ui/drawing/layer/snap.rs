//! The magnet: pulls an anchor to the open, high, low or close of the nearest bar.
//!
//! It reads the projection's bars, which are the chart's constructed series (Renko bricks, Heikin
//! Ashi candles…) already cut at the replay cursor, so it follows the active chart type and can
//! never reach a bar the replay has not shown yet.

use super::Projection;
use crate::model::{Anchor, MagnetMode};
use eframe::egui::Pos2;

/// How near (px) the pointer must be to a price of a bar for the weak magnet to take it.
pub(super) const WEAK_RADIUS: f32 = 20.0;

/// The anchor `pointer` snaps to under `mode`, or `None` when it stays where it is (magnet off,
/// no bars, over the blank space beyond the data, or, for the weak magnet, too far away).
pub(super) fn snap(pointer: Pos2, proj: &Projection, mode: MagnetMode) -> Option<Anchor> {
    if mode == MagnetMode::Off || proj.times.len() == 0 || !pointer.x.is_finite() {
        return None;
    }
    let index = proj.times.index_of(proj.time(pointer.x)).round();
    if index < 0.0 || index >= proj.times.len() as f64 {
        return None;
    }
    let bar = proj.times.bar(index as usize)?;
    let x = proj.x(bar.open_time);
    // In an indicator pane the bar's prices mean nothing on the scale: the plotted values do.
    let candidates = match proj.values {
        Some(output) => {
            crate::ui::pine::geometry::pane_values_at(output, proj.times.len() - 1 - index as usize)
        }
        None => vec![bar.open, bar.high, bar.low, bar.close],
    };
    let (price, y) = candidates
        .into_iter()
        .filter(|price| price.is_finite())
        .map(|price| (price, proj.scale.y(price)))
        .filter(|(_, y)| y.is_finite())
        .min_by(|a, b| (a.1 - pointer.y).abs().total_cmp(&(b.1 - pointer.y).abs()))?;
    if mode == MagnetMode::Weak && Pos2::new(x, y).distance(pointer) > WEAK_RADIUS {
        return None;
    }
    Some(Anchor {
        time_ms: bar.open_time,
        price,
    })
}

#[cfg(test)]
mod tests {
    use super::super::line_tests::{bars, projection};
    use super::*;
    use crate::pine::compiler::program::VisualOutput;
    use crate::pine::outputs::{DISPLAY_PANE, PlotOutput, PlotStyle};
    use crate::ui::chart::card::PriceScale;

    fn plot(value: f64) -> PlotOutput {
        PlotOutput {
            id: 0,
            title: None,
            values: vec![Some(value); 10],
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

    /// An RSI-like pane, 0 to 100 over 400 px (4 px a unit), with plots at 30 and 70.
    fn in_pane<R>(then: impl FnOnce(&Projection) -> R) -> R {
        let output = VisualOutput {
            plots: vec![plot(30.0), plot(70.0)],
            ..VisualOutput::default()
        };
        let data = bars(&[50.0; 10]);
        let scale = PriceScale::linear(0.0, 100.0, 0.0, 400.0);
        let mut proj = projection(&data, &scale);
        proj.values = Some(&output);
        then(&proj)
    }

    #[test]
    fn a_strong_magnet_in_a_pane_takes_the_nearest_plotted_value() {
        // Bar 5 is at x = 550; 68 is at y = 128, 70 at y = 120.
        let snapped = in_pane(|proj| snap(Pos2::new(550.0, 128.0), proj, MagnetMode::Strong));
        assert_eq!(snapped.map(|anchor| anchor.price), Some(70.0));
        // Far from both plots it still takes the nearer one, and never the bars' 50.
        let snapped = in_pane(|proj| snap(Pos2::new(550.0, 200.0), proj, MagnetMode::Strong));
        assert_eq!(snapped.map(|anchor| anchor.price), Some(70.0));
    }

    #[test]
    fn a_weak_magnet_in_a_pane_leaves_a_far_pointer_alone() {
        let near = in_pane(|proj| snap(Pos2::new(550.0, 128.0), proj, MagnetMode::Weak));
        assert_eq!(near.map(|anchor| anchor.price), Some(70.0));
        // 25 px from the plot at 70 (y = 120).
        let far = in_pane(|proj| snap(Pos2::new(550.0, 145.0), proj, MagnetMode::Weak));
        assert!(far.is_none());
    }
}
