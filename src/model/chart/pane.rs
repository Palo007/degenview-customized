//! How a pane sits on its chart: folded or not, how high, and how far its value axis is zoomed.
//!
//! Layout, not what is on the chart: the script runs either way, and undo of a script change
//! leaves it as it is. Shared by script panes (and market panes).

use crate::model::overlay::OverlayId;
use serde::{Deserialize, Serialize};

/// What a pane is of: a script instance (by its instance id) or a compared market (by its
/// overlay id). Layout, hit tests and pane buttons name a pane by this key.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum PaneKey {
    Script(u64),
    /// Not built yet: compared markets get their own pane in the next step.
    #[allow(dead_code)]
    Market(OverlayId),
}

impl PaneKey {
    /// The script instance id, when this is a script pane.
    pub fn script(self) -> Option<u64> {
        match self {
            Self::Script(id) => Some(id),
            Self::Market(_) => None,
        }
    }
}

/// The smallest and largest share of the fitted span a pane shows.
const FACTOR_RANGE: (f64, f64) = (0.01, 100.0);

/// How a pane's value range differs from the fit to its outputs: how many times the fitted span is
/// shown, and how far its centre is moved, both measured in fitted spans so the zoom keeps its
/// meaning as the bars in view change. The default is the plain fit.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct PaneZoom {
    /// The shown span as a multiple of the fitted one: below 1 zooms in.
    pub factor: f64,
    /// The shown centre's distance from the fitted centre, in fitted spans: above 0 is higher.
    pub shift: f64,
}

impl Default for PaneZoom {
    fn default() -> Self {
        Self {
            factor: 1.0,
            shift: 0.0,
        }
    }
}

impl PaneZoom {
    /// This zoom with every number finite and the factor inside its range: a stored zoom is read
    /// back as the fit when it is not a number.
    pub fn sanitized(self) -> Self {
        if self.factor.is_finite() && self.shift.is_finite() {
            Self {
                factor: self.factor.clamp(FACTOR_RANGE.0, FACTOR_RANGE.1),
                ..self
            }
        } else {
            Self::default()
        }
    }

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

/// How a pane sits on its chart: folded or not, how high, and how far it is zoomed.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct PaneLayout {
    /// The pane is folded to its title strip.
    #[serde(default, rename = "pane_collapsed")]
    pub collapsed: bool,
    /// The height the user dragged the pane to, as a fraction of the chart's height; with none the
    /// pane has its part of the default split.
    #[serde(default, rename = "pane_share", alias = "pane_height")]
    pub share: Option<f32>,
    /// The vertical zoom of the pane's value axis; the plain fit unless the user changed it.
    #[serde(
        default,
        rename = "pane_zoom",
        skip_serializing_if = "PaneZoom::is_fit"
    )]
    pub zoom: PaneZoom,
}

impl PaneLayout {
    /// This layout with a finite share inside the chart (or none) and a sanitized zoom.
    pub fn sanitized(self) -> Self {
        Self {
            share: self
                .share
                .filter(|share| share.is_finite())
                .map(|share| share.clamp(0.0, 1.0)),
            zoom: self.zoom.sanitized(),
            ..self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{PaneLayout, PaneZoom};

    #[test]
    fn the_default_is_the_fit() {
        assert!(PaneZoom::default().is_fit());
        assert_eq!(PaneZoom::default().apply((-50.0, 50.0)), (-50.0, 50.0));
    }

    #[test]
    fn stretching_keeps_the_centre() {
        let zoomed = PaneZoom::stretched(PaneZoom::default(), 0.5);
        assert_eq!(zoomed.apply((-100.0, 100.0)), (-50.0, 50.0));
        let wide = PaneZoom::stretched(zoomed, 4.0);
        assert_eq!(wide.apply((-100.0, 100.0)), (-200.0, 200.0));
    }

    #[test]
    fn stretching_is_bounded_and_ignores_nonsense() {
        let tiny = PaneZoom::stretched(PaneZoom::default(), 1e-9);
        assert_eq!(tiny.factor, 0.01);
        let same = PaneZoom::stretched(PaneZoom::default(), f64::NAN);
        assert!(same.is_fit());
    }

    #[test]
    fn dragging_down_shows_higher_values() {
        let zoomed = PaneZoom::stretched(PaneZoom::default(), 0.5);
        // A quarter of the plot down, at half the span: an eighth of the fitted span higher.
        let moved = PaneZoom::panned(zoomed, 25.0, 100.0);
        assert_eq!(moved.apply((0.0, 80.0)), (30.0, 70.0));
    }

    #[test]
    fn a_fit_zoom_is_not_serialized() {
        let json = serde_json::to_value(PaneLayout::default()).unwrap();
        assert!(json.get("pane_zoom").is_none(), "{json}");
    }

    #[test]
    fn zoom_round_trips_through_json() {
        let layout = PaneLayout {
            zoom: PaneZoom::panned(PaneZoom::stretched(PaneZoom::default(), 0.5), 10.0, 100.0),
            ..PaneLayout::default()
        };
        let back: PaneLayout =
            serde_json::from_str(&serde_json::to_string(&layout).unwrap()).unwrap();
        assert_eq!(back, layout);
        assert!(!back.zoom.is_fit());
    }
}
