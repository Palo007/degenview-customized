//! The vertical zoom of one script pane.
//!
//! A pane fits its value axis to the script's outputs in view (see
//! [`crate::ui::pine::geometry::pane_value_range`]). A [`PaneScale`] is the user's change to that
//! fit: how many times the fitted span is shown, and how far its centre is moved, both measured in
//! fitted spans so the zoom keeps its meaning as the bars in view change. The default is the plain
//! fit. Dragging or wheeling the pane's axis stretches it, dragging a zoomed pane moves it up and
//! down, and a double click on the axis puts it back. View state, not saved.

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

#[cfg(test)]
mod tests {
    use super::PaneScale;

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
