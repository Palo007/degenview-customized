//! The value range one script pane draws.
//!
//! A pane fits its value axis to the script's outputs in view (see
//! [`crate::ui::pine::geometry::pane_value_range`]). A [`PaneZoom`] is the user's change to that
//! fit: how many times the fitted span is shown, and how far its centre is moved, both measured in
//! fitted spans so the zoom keeps its meaning as the bars in view change. The default is the plain
//! fit. Dragging or wheeling the pane's axis stretches it, dragging a zoomed pane moves it up and
//! down, and a double click on the axis puts it back; the zoom is saved in the pane's layout
//! ([`PaneLayout`](crate::model::chart::pane::PaneLayout)). A [`PaneView`] adds what the fit itself takes in (see `docs/price-scale.md`, "Script panes").

use crate::model::chart::pane::PaneZoom;
use crate::pine::compiler::program::VisualOutput;
use crate::ui::pine::geometry::{PaneFit, VisibleBars, pane_fit_range};

/// Padding of a pane's range, as a share of it: roomy when level lines and drawings are in it, tight
/// when the pane is fitted to the plotted values alone.
const EVERYTHING_PADDING: f64 = 0.1;
const VISIBLE_PADDING: f64 = 0.05;

/// Everything that decides the value range one pane draws for a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PaneView {
    /// The user's zoom of the fit.
    pub zoom: PaneZoom,
    /// What the fit takes into account (`PineInstance::pane_fit_visible`).
    pub fit: PaneFit,
    /// How many bars after the last one in view the chart has.
    pub tail: usize,
}

impl PaneView {
    /// The `(low, high)` values the pane shows for `shown` candles in view.
    pub fn range(&self, pine: &VisualOutput, shown: usize) -> (f64, f64) {
        let padding = match self.fit {
            PaneFit::Everything => EVERYTHING_PADDING,
            PaneFit::Visible => VISIBLE_PADDING,
        };
        let visible = VisibleBars {
            count: shown,
            tail: self.tail,
            future: 0,
        };
        self.zoom
            .apply(pane_fit_range(pine, visible, self.fit, padding))
    }
}

#[cfg(test)]
mod tests {
    use crate::model::chart::pane::PaneZoom;

    #[test]
    fn the_view_fits_what_the_window_shows_then_applies_the_zoom() {
        use super::PaneView;
        use crate::pine::compiler::program::VisualOutput;
        use crate::pine::outputs::{DISPLAY_PANE, PlotOutput};
        use crate::ui::pine::geometry::PaneFit;
        let output = VisualOutput {
            bar_count: 4,
            plots: vec![PlotOutput {
                values: vec![Some(0.0), Some(10.0), Some(20.0), Some(100.0)],
                color: 0xFF00_00FF,
                display: DISPLAY_PANE,
                ..PlotOutput::default()
            }],
            ..VisualOutput::default()
        };
        let view = PaneView {
            zoom: PaneZoom::default(),
            fit: PaneFit::Visible,
            tail: 1,
        };
        // Two bars shown, one bar before the newest: the values 10 and 20, 5% each side.
        assert_eq!(view.range(&output, 2), (9.5, 20.5));
        let zoomed = PaneView {
            zoom: PaneZoom::stretched(PaneZoom::default(), 0.5),
            ..view
        };
        let (low, high) = zoomed.range(&output, 2);
        assert!((high - low - 5.5).abs() < 1e-9);
    }
}
