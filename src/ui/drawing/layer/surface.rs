//! The surfaces the drawing layer works on: the price plot and, later, the indicator panes.

use super::Projection;
use crate::model::Drawing;
use crate::model::drawings::pane::PaneRef;
use eframe::egui::{Pos2, Rect};

/// One plot the drawings can sit on: the main price plot (`pane` is None) or an indicator pane.
pub(in crate::ui) struct Surface<'a> {
    pub pane: Option<PaneRef>,
    pub proj: Projection<'a>,
    /// The rectangle whose right edge carries this surface's price axis.
    pub axis: Rect,
}

/// Every surface of a frame; the main one, when it is shown, comes first.
pub(in crate::ui) struct Surfaces<'a> {
    list: Vec<Surface<'a>>,
}

impl<'a> Surfaces<'a> {
    pub(in crate::ui) fn new(list: Vec<Surface<'a>>) -> Self {
        Self { list }
    }

    /// Just the main surface.
    #[cfg(test)]
    pub(in crate::ui) fn main_only(proj: Projection<'a>, axis: Rect) -> Self {
        Self::new(vec![Surface {
            pane: None,
            proj,
            axis,
        }])
    }

    /// The main price plot, if it is on screen.
    pub(in crate::ui) fn main(&self) -> Option<&Surface<'a>> {
        self.list.iter().find(|surface| surface.pane.is_none())
    }

    pub(in crate::ui) fn get(&self, pane: Option<&PaneRef>) -> Option<&Surface<'a>> {
        self.list
            .iter()
            .find(|surface| surface.pane.as_ref() == pane)
    }

    /// The surface whose plot holds `point`.
    pub(in crate::ui) fn at(&self, point: Pos2) -> Option<&Surface<'a>> {
        self.list
            .iter()
            .find(|surface| surface.proj.plot.contains(point))
    }

    /// The surface `drawing` sits on, if that surface is shown.
    pub(in crate::ui) fn of(&self, drawing: &Drawing) -> Option<&Surface<'a>> {
        self.get(drawing.pane())
    }

    pub(in crate::ui) fn iter(&self) -> impl Iterator<Item = &Surface<'a>> {
        self.list.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::super::line_tests::{projection, scale};
    use super::*;
    use degenview_market_core::Kline;
    use eframe::egui::pos2;

    fn pane() -> PaneRef {
        PaneRef {
            instance: 4,
            script: "rsi".into(),
        }
    }

    #[test]
    fn at_returns_main_inside_the_plot_and_none_outside() {
        let (data, scale): (Vec<Kline>, _) = (Vec::new(), scale(false));
        let proj = projection(&data, &scale);
        let plot = proj.plot;
        let surfaces = Surfaces::main_only(proj, plot);
        assert!(surfaces.main().is_some());
        assert!(
            surfaces
                .at(plot.center())
                .is_some_and(|surface| surface.pane.is_none())
        );
        assert!(
            surfaces
                .at(pos2(plot.right() + 5.0, plot.center().y))
                .is_none()
        );
    }

    #[test]
    fn a_pane_only_set_has_no_main() {
        let (data, scale): (Vec<Kline>, _) = (Vec::new(), scale(false));
        let proj = projection(&data, &scale);
        let plot = proj.plot;
        let surfaces = Surfaces::new(vec![Surface {
            pane: Some(pane()),
            proj,
            axis: plot,
        }]);
        assert!(surfaces.main().is_none());
        assert!(
            surfaces
                .at(plot.center())
                .is_some_and(|surface| surface.pane == Some(pane()))
        );
        assert!(surfaces.get(Some(&pane())).is_some());
        assert!(surfaces.get(None).is_none());
        assert_eq!(surfaces.iter().count(), 1);
    }
}
