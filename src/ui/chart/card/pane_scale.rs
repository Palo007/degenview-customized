//! The vertical zoom of one script pane.
//!
//! A pane fits its value axis to the script's outputs in view (see
//! [`crate::ui::pine::geometry::pane_value_range`]). A [`PaneScale`] is the user's change to that
//! fit: how many times the fitted span is shown, and how far its centre is moved, both measured in
//! fitted spans so the zoom keeps its meaning as the bars in view change. The default is the plain
//! fit. Dragging or wheeling the pane's axis stretches it, dragging a zoomed pane moves it up and
//! down, and a double click on the axis puts it back. View state, not saved. A [`PaneView`] adds
//! what the fit itself takes in (see `docs/price-scale.md`, "Script panes").

use crate::pine::compiler::program::VisualOutput;
use crate::ui::pine::geometry::{PaneFit, PaneWindow, pane_value_range};

/// The smallest and largest share of the fitted span a pane shows.
const FACTOR_RANGE: (f64, f64) = (0.01, 100.0);

/// How a pane's value range differs from the fit to its outputs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PaneScale {
    /// The shown span as a multiple of the fitted one: below 1 zooms in.
    pub factor: f64,
    /// The shown centre's distance from the fitted centre, in fitted spans: above 0 is higher.
    pub shift: f64,
}

impl Default for PaneScale {
    fn default() -> Self {
        Self {
            factor: 1.0,
            shift: 0.0,
        }
    }
}

impl PaneScale {
    /// Whether the pane shows the plain fit.
    pub fn is_fit(&self) -> bool {
        *self == Self::default()
    }

    /// The range shown for the fitted `(low, high)`.
    pub fn apply(&self, (low, high): (f64, f64)) -> (f64, f64) {
        if self.is_fit() {
            return (low, high);
        }
        let span = high - low;
        let centre = (low + high) / 2.0 + self.shift * span;
        let half = span * self.factor / 2.0;
        (centre - half, centre + half)
    }

    /// `origin` showing `factor` times its span about the same centre.
    pub fn stretched(origin: Self, factor: f64) -> Self {
        let factor = if factor.is_finite() && factor > 0.0 {
            factor
        } else {
            1.0
        };
        Self {
            factor: (origin.factor * factor).clamp(FACTOR_RANGE.0, FACTOR_RANGE.1),
            ..origin
        }
    }

    /// `origin` moved by a drag of `dy` points down a plot `height` points tall: the values follow
    /// the pointer, so dragging down shows higher ones.
    pub fn panned(origin: Self, dy: f32, height: f32) -> Self {
        let height = f64::from(height.max(1.0));
        Self {
            shift: origin.shift + f64::from(dy) / height * origin.factor,
            ..origin
        }
    }
}

/// Padding of a pane's range, as a share of it: roomy when level lines and drawings are in it, tight
/// when the pane is fitted to the plotted values alone.
const EVERYTHING_PADDING: f64 = 0.1;
const VISIBLE_PADDING: f64 = 0.05;

/// Everything that decides the value range one pane draws for a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PaneView {
    /// The user's zoom of the fit.
    pub scale: PaneScale,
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
        let window = PaneWindow {
            count: shown,
            tail: self.tail,
        };
        self.scale
            .apply(pane_value_range(pine, window, self.fit, padding))
    }
}

#[cfg(test)]
mod tests {
    use super::PaneScale;

    #[test]
    fn the_view_fits_what_the_window_shows_then_applies_the_zoom() {
        use super::PaneView;
        use crate::pine::compiler::program::VisualOutput;
        use crate::pine::outputs::{DISPLAY_PANE, PlotOutput, PlotStyle};
        use crate::ui::pine::geometry::PaneFit;
        let output = VisualOutput {
            bar_count: 4,
            plots: vec![PlotOutput {
                id: 0,
                title: None,
                values: vec![Some(0.0), Some(10.0), Some(20.0), Some(100.0)],
                color: 0xFF00_00FF,
                line_width: 1,
                style: PlotStyle::Line,
                colors: Vec::new(),
                display: DISPLAY_PANE,
                hist_base: 0.0,
                offset: 0,
                force_overlay: false,
            }],
            ..VisualOutput::default()
        };
        let view = PaneView {
            scale: PaneScale::default(),
            fit: PaneFit::Visible,
            tail: 1,
        };
        // Two bars shown, one bar before the newest: the values 10 and 20, 5% each side.
        assert_eq!(view.range(&output, 2), (9.5, 20.5));
        let zoomed = PaneView {
            scale: PaneScale::stretched(PaneScale::default(), 0.5),
            ..view
        };
        let (low, high) = zoomed.range(&output, 2);
        assert!((high - low - 5.5).abs() < 1e-9);
    }

    #[test]
    fn the_default_is_the_fit() {
        assert!(PaneScale::default().is_fit());
        assert_eq!(PaneScale::default().apply((-50.0, 50.0)), (-50.0, 50.0));
    }

    #[test]
    fn stretching_keeps_the_centre() {
        let zoomed = PaneScale::stretched(PaneScale::default(), 0.5);
        assert_eq!(zoomed.apply((-100.0, 100.0)), (-50.0, 50.0));
        let wide = PaneScale::stretched(zoomed, 4.0);
        assert_eq!(wide.apply((-100.0, 100.0)), (-200.0, 200.0));
    }

    #[test]
    fn stretching_is_bounded_and_ignores_nonsense() {
        let tiny = PaneScale::stretched(PaneScale::default(), 1e-9);
        assert_eq!(tiny.factor, 0.01);
        let same = PaneScale::stretched(PaneScale::default(), f64::NAN);
        assert!(same.is_fit());
    }

    #[test]
    fn dragging_down_shows_higher_values() {
        let zoomed = PaneScale::stretched(PaneScale::default(), 0.5);
        // A quarter of the plot down, at half the span: an eighth of the fitted span higher.
        let moved = PaneScale::panned(zoomed, 25.0, 100.0);
        assert_eq!(moved.apply((0.0, 80.0)), (30.0, 70.0));
    }
}
