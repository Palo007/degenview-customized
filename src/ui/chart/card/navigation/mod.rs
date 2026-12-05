//! Pointer and button navigation of one chart.
//!
//! Every gesture edits `ChartCard::viewport` (see [`crate::model::chart::viewport`]) and nothing else, so
//! the series, grid, indicators, Pine visuals, drawings and crosshair all follow from the same
//! numbers. Which gesture a press starts is decided by where it lands: the plot pans the chart,
//! the price axis stretches the price range, the time axis stretches the bars, and a script pane
//! pans through time with the main chart. The axis of a compared market on a scale of its own
//! stretches that scale alone (the card's own ranges, not the viewport).

mod wheel;

use std::sync::Arc;

use super::ChartCard;
use super::pane_scale::PaneView;
use crate::model::chart::pane::{PaneKey, PaneZoom};
use crate::model::chart::viewport::{BarWidths, Scroll};
use crate::model::chart::viewport::{
    ChartViewport, MIN_VISIBLE, PanGesture, PriceRange, VerticalViewport,
};
use crate::model::overlay::OverlayId;
use crate::model::overlay::scale::OwnFit;
use crate::ui::chart::buttons::NavAction;
use crate::ui::pine::geometry::PaneFit;
use degenview_market_core::Kline;
use eframe::egui::{self, CursorIcon, Pos2, Rect, Response};

/// How the price axis drag maps points to a stretch: this many points double or halve the range.
const AXIS_POINTS_PER_DOUBLING: f32 = 120.0;
/// The same for the time axis.
const TIME_POINTS_PER_DOUBLING: f32 = 160.0;

/// Where a pointer is on the chart.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Region {
    /// The candles' plot.
    Plot,
    /// The price labels right of the plot.
    PriceAxis,
    /// The time labels under the plot.
    TimeAxis,
    /// A script pane under the main chart: it shares the time axis, not the price scale.
    Pane,
    /// The corner between the axes and anywhere else.
    Elsewhere,
}

/// The rects that decide a press's [`Region`].
#[derive(Clone, Copy, Debug)]
pub(super) struct Regions {
    pub plot: Rect,
    /// The main chart down to the bottom of its time axis.
    pub main: Rect,
    /// The whole chart, panes included.
    pub chart: Rect,
}

impl Regions {
    pub fn of(&self, point: Pos2) -> Region {
        if self.plot.contains(point) {
            Region::Plot
        } else if !self.chart.contains(point) {
            Region::Elsewhere
        } else if point.y >= self.main.bottom() {
            Region::Pane
        } else if point.x > self.plot.right() && point.y <= self.plot.bottom() {
            Region::PriceAxis
        } else if point.y > self.plot.bottom() && point.x <= self.plot.right() {
            Region::TimeAxis
        } else {
            Region::Elsewhere
        }
    }
}

/// The axis of one own scale on screen: beside the plot.
#[derive(Clone, Copy, Debug)]
pub(super) struct OwnAxisHit {
    pub group: OverlayId,
    /// Where a press or the wheel reaches it.
    pub rect: Rect,
    /// The range its lines are drawn with this frame.
    pub fit: OwnFit,
}

/// A script pane a drag moves up and down: the pane, its zoom when the press came, and the
/// height its values span.
pub(super) struct PaneDrag {
    id: PaneKey,
    origin: PaneZoom,
    height: f32,
}

/// How close to the line above a pane a press must land to drag that line.
const DIVIDER_REACH: f32 = 4.0;

/// What a press that became a drag is doing.
pub(super) enum Kind {
    /// Dragging the chart; `vertical` is false in a pane, which has no price scale to move. A
    /// pane the user zoomed moves up and down with the drag as well.
    Pan {
        drag: PanGesture,
        vertical: bool,
        pane: Option<PaneDrag>,
    },
    /// Dragging a script pane's value axis: stretches that pane's range.
    PaneAxis { id: PaneKey, origin: PaneZoom },
    /// Dragging an own scale's axis: stretches that scale's range from `origin`, the range shown
    /// at the press; `previous` is the zoomed range it had (`None`: it autoscaled).
    OwnAxis {
        group: OverlayId,
        origin: OwnFit,
        previous: Option<OwnFit>,
    },
    /// Dragging the price axis.
    PriceAxis { origin: VerticalViewport },
    /// Dragging the time axis.
    TimeAxis { origin_visible: usize },
}

/// The drag in progress, with the view to return to if it is cancelled.
pub(super) struct ActiveGesture {
    kind: Kind,
    start: ChartViewport,
    /// Escape was pressed: the drag is ignored until the button comes up.
    cancelled: bool,
}

impl ActiveGesture {
    /// `bars` arrived after the newest one: what the drag measures from moves with the view.
    fn arrived(&mut self, bars: f64) {
        self.start.horizontal.right_offset += bars;
        if let Kind::Pan { drag, .. } = &mut self.kind {
            drag.arrived(bars);
        }
    }
}

/// What the card gives a frame of input handling beyond the response.
pub(super) struct Navigation<'a> {
    pub regions: Regions,
    /// The price range the axis shows now, if the main chart has one.
    pub shown: Option<PriceRange>,
    pub total: usize,
    pub slot_width: f32,
    /// Uneven slots (Volume Candles).
    pub widths: Option<Arc<BarWidths>>,
    /// The free slots past the newest bar that share the plot with the bars shown.
    pub reserved: usize,
    /// The height the price scale spans: the plot's, less the part the header covers.
    pub scale_height: f32,
    pub logarithmic: bool,
    /// Whether a drawing gesture owns the drag.
    pub drawing_claims: bool,
    /// A click on the chart answers a script's point.
    pub picking: bool,
    /// The panes on screen (script panes, and market panes), each with its whole rect (axis
    /// included).
    pub panes: Vec<(PaneKey, Rect)>,
    /// Which of `panes` are folded to their title strip.
    pub collapsed: Vec<bool>,
    /// A pane fills the chart: no line can be moved.
    pub maximized: bool,
    /// The axes of the own scales on screen.
    pub own_axes: Vec<OwnAxisHit>,
    pub response: &'a Response,
}

impl Navigation<'_> {
    /// The pane whose top line is under `point`. Only a line between two expanded areas moves:
    /// a folded pane keeps its strip.
    fn divider_at(&self, point: Pos2) -> Option<usize> {
        if self.maximized {
            return None;
        }
        let folded = |index: usize| self.collapsed.get(index).copied().unwrap_or(false);
        self.panes
            .iter()
            .enumerate()
            .position(|(index, (_, rect))| {
                !folded(index)
                    && (index == 0 || !folded(index - 1))
                    && (point.y - rect.top()).abs() <= DIVIDER_REACH
                    && point.x >= rect.left()
                    && point.x <= rect.right()
            })
    }

    /// The own-scale axis under `point`.
    fn own_axis_at(&self, point: Pos2) -> Option<OwnAxisHit> {
        self.own_axes
            .iter()
            .find(|axis| axis.rect.contains(point))
            .copied()
    }

    /// The pane under `point`, with whether `point` is on its value axis.
    fn pane_at(&self, point: Pos2) -> Option<(PaneKey, Rect, bool)> {
        if self.regions.of(point) != Region::Pane {
            return None;
        }
        self.panes
            .iter()
            .find(|(_, rect)| rect.contains(point))
            .map(|(id, rect)| (*id, *rect, point.x > self.regions.plot.right()))
    }
}

/// How much one frame of wheel and pinch stretches a value axis: below 1 shows a smaller span.
fn axis_wheel_factor(delta: egui::Vec2, pinch: f32) -> f64 {
    let mut factor = 1.0_f64;
    if delta.y != 0.0 && delta.y.abs() >= delta.x.abs() {
        factor *= f64::from((1.0 - delta.y * 0.004).clamp(0.5, 2.0));
    }
    if pinch.is_finite() && pinch > 0.0 && pinch != 1.0 {
        factor *= f64::from((1.0 / pinch).clamp(0.5, 2.0));
    }
    factor
}

/// How much a drag of `dy` points down an axis stretches it: dragging up shows a smaller span.
fn axis_drag_factor(dy: f32) -> f64 {
    2_f64.powf(f64::from(dy) / f64::from(AXIS_POINTS_PER_DOUBLING))
}

/// The height a pane's values span: its rect less the room kept for the outermost labels.
fn pane_plot_height(pane: Rect) -> f32 {
    (pane.height() - 16.0).max(1.0)
}

/// The system pointer a plot shows for a cursor mode. The arrow is the platform's own, so nothing
/// is set for it.
fn plot_pointer(shape: crate::model::PointerShape) -> Option<CursorIcon> {
    use crate::model::PointerShape;
    match shape {
        PointerShape::Crosshair => Some(CursorIcon::Crosshair),
        PointerShape::Arrow => None,
        PointerShape::Hidden => Some(CursorIcon::None),
    }
}

impl Navigation<'_> {
    /// What a sideways move is measured against.
    fn scroll(&self) -> Scroll<'_> {
        Scroll {
            slot_width: self.slot_width,
            widths: self.widths.as_deref(),
            reserved: self.reserved,
        }
    }
}

impl ChartCard {
    /// Applies one frame of wheel, trackpad and drag input to the viewport. Returns whether an
    /// Escape press was spent cancelling a drag, so nothing else answers it too.
    pub(super) fn handle_input(&mut self, ui: &egui::Ui, nav: &Navigation<'_>) -> bool {
        let response = nav.response;
        let primary = egui::PointerButton::Primary;

        // A drag that lost its button (focus left the window, the pointer was released outside
        // it) must not stay half-alive.
        if self.gesture.is_some() && !ui.input(|input| input.pointer.primary_down()) {
            self.gesture = None;
        }

        // A row of the legend takes presses from the plot, not the wheel.
        let wheeled = response.hovered() || self.legend_has_pointer(ui.ctx());
        if wheeled && !self.snapshot_select {
            self.scroll_and_zoom(ui, nav);
        }

        if response.drag_started_by(primary)
            && !nav.drawing_claims
            && let Some(origin) = ui.input(|input| input.pointer.press_origin())
        {
            self.begin_gesture(nav, nav.regions.of(origin), Some(origin));
        }

        let escaped = self
            .gesture
            .as_ref()
            .is_some_and(|active| !active.cancelled)
            && ui.input(|input| input.key_pressed(egui::Key::Escape));
        if escaped {
            self.cancel_gesture();
        }

        if response.dragged_by(primary)
            && let Some(total) = response.total_drag_delta()
        {
            self.update_gesture(nav, (total.x, total.y));
        }
        if response.drag_stopped_by(primary) {
            self.gesture = None;
        }

        let total = nav.total;
        self.viewport.horizontal.clamp(total);
        self.set_cursor(ui, nav);
        escaped
    }

    /// TradingView's rule (Lightweight Charts' `shiftVisibleRangeOnNewBar`): a bar that arrives
    /// while the previous newest bar is on screen keeps the offset, so the chart slides left by a
    /// slot and the new bar appears where the newest one was, wherever the user has scrolled to.
    /// Only a chart whose newest bar is already out of view is held on its bars: the offset counts
    /// from the newest bar, so it grows by what arrived. Older bars loading need no such care: the
    /// offset never counted them.
    pub(super) fn keep_view_on_its_bars(&mut self, bars: &[Kline]) {
        let newest = bars.last().map(|bar| bar.open_time);
        if let (Some(previous), Some(_)) = (self.newest_bar, newest)
            && let Ok(index) = bars.binary_search_by_key(&previous, |bar| bar.open_time)
        {
            let arrived = (bars.len() - 1 - index) as f64;
            if arrived > 0.0 {
                // Counted for every view, shown or stored: a stored one is translated by it.
                self.arrivals += arrived as u64;
                if !self.viewport.horizontal.shows_newest(self.reserved_slots()) {
                    self.viewport.horizontal.right_offset += arrived;
                    if let Some(active) = self.gesture.as_mut() {
                        active.arrived(arrived);
                    }
                }
            }
        }
        self.newest_bar = newest;
    }

    /// The wheel zooms the bars about the right edge; Ctrl/⌘ with the wheel, and a pinch, zoom
    /// them about the pointer; either over the price axis stretches the price range. A sideways
    /// swipe scrolls through time.
    fn scroll_and_zoom(&mut self, ui: &egui::Ui, nav: &Navigation<'_>) {
        let zoom_modifier = ui
            .ctx()
            .options(|options| options.input_options.zoom_modifier);
        let (scroll, wheel, pinch) = ui.input(|input| {
            (
                input.smooth_scroll_delta,
                wheel::steps(
                    &input.events,
                    zoom_modifier,
                    crate::service::system::mouse::wheel_line_pixels,
                ),
                wheel::pinch(input),
            )
        });
        let pointer = nav
            .response
            .hover_pos()
            .or_else(|| ui.ctx().pointer_latest_pos());
        // Over an own scale's axis the wheel and a pinch stretch that scale alone, about its
        // centre, and its autoscale goes off.
        if let Some(axis) = pointer.and_then(|point| nav.own_axis_at(point)) {
            let factor = axis_wheel_factor(scroll, pinch);
            if factor != 1.0 {
                self.set_own_range(axis.group, Some(axis.fit.stretched(factor)));
            }
            return;
        }
        // Over a pane's axis the wheel and a pinch stretch that pane's values instead.
        let pane_axis = pointer
            .and_then(|point| nav.pane_at(point))
            .and_then(|(id, _, on_axis)| on_axis.then_some(id));
        if let Some(id) = pane_axis {
            let factor = axis_wheel_factor(scroll, pinch);
            if factor != 1.0 {
                let zoom = PaneZoom::stretched(self.pane_zoom(id), factor);
                self.set_pane_zoom(id, zoom);
            }
            return;
        }
        let on_price_axis = nav.shown.is_some()
            && pointer.is_some_and(|point| nav.regions.of(point) == Region::PriceAxis);
        if scroll.x.abs() > scroll.y.abs() {
            // Swiping right moves the chart right, as dragging does.
            let horizontal = &mut self.viewport.horizontal;
            let mut by = nav.scroll();
            by.slot_width = by.slot_width.max(1.0);
            horizontal.pan(horizontal.right_offset, scroll.x, by, nav.total);
        }
        // Each wheel event is a step of its own, applied at once: egui's smoothed delta would
        // spread a notch over several frames and lose where one ends and the next begins.
        for step in wheel {
            match pointer.filter(|_| on_price_axis) {
                Some(point) => {
                    let plot = nav.regions.plot;
                    let factor =
                        wheel::price_factor(step.pixels, plot.bottom() - point.y, plot.height());
                    self.stretch_prices(factor, nav);
                }
                None => {
                    let anchor = if step.about_pointer {
                        self.pointer_anchor(pointer, nav)
                    } else {
                        1.0
                    };
                    self.zoom_by(wheel::time_factor(step.pixels), anchor, nav);
                }
            }
        }
        // A pinch spreading the fingers (above 1) shows fewer bars.
        if pinch.is_finite() && pinch > 0.0 && pinch != 1.0 {
            let factor = f64::from((1.0 / pinch).clamp(0.5, 2.0));
            if on_price_axis {
                self.stretch_prices(factor, nav);
            } else {
                self.zoom_by(factor, self.pointer_anchor(pointer, nav), nav);
            }
        }
    }

    /// Where the pointer is across the plot, 0 at its left edge and 1 at its right; off the plot
    /// the right edge.
    fn pointer_anchor(&self, pointer: Option<Pos2>, nav: &Navigation<'_>) -> f64 {
        let plot = nav.regions.plot;
        pointer.map_or(1.0, |point| {
            f64::from((point.x - plot.left()) / plot.width().max(1.0))
        })
    }

    /// Shows `factor` times the bars, the slot at `anchor` (a fraction of the plot's width)
    /// staying where it is.
    fn zoom_by(&mut self, factor: f64, anchor: f64, nav: &Navigation<'_>) {
        let horizontal = &mut self.viewport.horizontal;
        // The bars shown are whole, so a smooth scroll of less than one bar a frame would round
        // away: the unrounded count is kept while it still is the one shown.
        let from = if self.zoom_exact.round() as usize == horizontal.visible {
            self.zoom_exact
        } else {
            horizontal.visible as f64
        };
        let wanted = from * factor;
        horizontal.zoom_at(
            wanted.round() as usize,
            anchor,
            nav.reserved,
            nav.total,
            nav.widths.as_deref(),
        );
        self.zoom_exact = if wanted.round() as usize == horizontal.visible {
            wanted
        } else {
            horizontal.visible as f64
        };
    }

    /// Shows `factor` times the price range about its centre, as dragging the price axis does.
    fn stretch_prices(&mut self, factor: f64, nav: &Navigation<'_>) {
        let from = self.viewport.vertical;
        self.viewport
            .vertical
            .stretch(&from, factor, nav.logarithmic);
    }

    fn begin_gesture(&mut self, nav: &Navigation<'_>, region: Region, origin_point: Option<Pos2>) {
        let start = self.viewport;
        let own_axis = origin_point.and_then(|point| nav.own_axis_at(point));
        let kind = match region {
            _ if let Some(axis) = own_axis => Kind::OwnAxis {
                group: axis.group,
                origin: axis.fit,
                previous: self.own_range(axis.group),
            },
            Region::Pane
                if let Some((id, _, true)) = origin_point.and_then(|point| nav.pane_at(point)) =>
            {
                Kind::PaneAxis {
                    id,
                    origin: self.pane_zoom(id),
                }
            }
            Region::Plot | Region::Pane => {
                let shown = nav.shown.unwrap_or_else(|| PriceRange::new(0.0, 1.0));
                // Only a pane taken off its fit moves up and down: a fitted one has nowhere to go.
                let pane = origin_point
                    .filter(|_| region == Region::Pane)
                    .and_then(|point| nav.pane_at(point))
                    .map(|(id, rect, _)| (id, rect))
                    .map(|(id, rect)| PaneDrag {
                        id,
                        origin: self.pane_zoom(id),
                        height: pane_plot_height(rect),
                    })
                    .filter(|pane| !pane.origin.is_fit());
                Kind::Pan {
                    drag: PanGesture::begin(&self.viewport, shown),
                    vertical: region == Region::Plot && nav.shown.is_some(),
                    pane,
                }
            }
            Region::PriceAxis if nav.shown.is_some() => Kind::PriceAxis {
                origin: self.viewport.vertical,
            },
            Region::TimeAxis => Kind::TimeAxis {
                origin_visible: self.viewport.horizontal.visible,
            },
            _ => return,
        };
        self.gesture = Some(ActiveGesture {
            kind,
            start,
            cancelled: false,
        });
    }

    fn update_gesture(&mut self, nav: &Navigation<'_>, (dx, dy): (f32, f32)) {
        let Some(active) = self.gesture.as_mut().filter(|active| !active.cancelled) else {
            return;
        };
        match &mut active.kind {
            Kind::Pan {
                drag,
                vertical,
                pane,
            } => {
                let pane_moved = pane
                    .as_ref()
                    .map(|pane| (pane.id, PaneZoom::panned(pane.origin, dy, pane.height)));
                // Dragging the plot moves the prices with the pointer: on a flipped axis that
                // is the other way along the price range.
                let dy = match (*vertical, self.price_inverted) {
                    (false, _) => 0.0,
                    (true, false) => dy,
                    (true, true) => -dy,
                };
                drag.update(
                    &mut self.viewport,
                    (dx, dy),
                    nav.scroll(),
                    nav.scale_height,
                    nav.total,
                    nav.logarithmic,
                );
                if let Some((id, zoom)) = pane_moved {
                    self.set_pane_zoom(id, zoom);
                }
            }
            Kind::PaneAxis { id, origin } => {
                // As on the price axis: dragging up stretches the lines taller.
                let (id, zoom) = (*id, PaneZoom::stretched(*origin, axis_drag_factor(dy)));
                self.set_pane_zoom(id, zoom);
            }
            Kind::OwnAxis { group, origin, .. } => {
                // As on the price axis, for this scale's lines only.
                let (group, range) = (*group, origin.stretched(axis_drag_factor(dy)));
                self.set_own_range(group, Some(range));
            }
            Kind::PriceAxis { origin } => {
                // Dragging up stretches the candles taller: a smaller span is shown.
                let factor = axis_drag_factor(dy);
                self.viewport
                    .vertical
                    .stretch(origin, factor, nav.logarithmic);
            }
            Kind::TimeAxis { origin_visible } => {
                // Dragging right spreads the bars apart, so fewer fit.
                let factor = 2_f64.powf(-f64::from(dx) / f64::from(TIME_POINTS_PER_DOUBLING));
                self.viewport
                    .horizontal
                    .stretch(*origin_visible, factor, nav.total);
            }
        }
    }

    /// Escape: the view goes back to where the press found it.
    fn cancel_gesture(&mut self) {
        if let Some(active) = self.gesture.as_mut() {
            self.viewport = active.start;
            active.cancelled = true;
            let pane = match &active.kind {
                Kind::PaneAxis { id, origin } => Some((*id, *origin)),
                Kind::Pan {
                    pane: Some(pane), ..
                } => Some((pane.id, pane.origin)),
                _ => None,
            };
            let own = match active.kind {
                Kind::OwnAxis {
                    group, previous, ..
                } => Some((group, previous)),
                _ => None,
            };
            if let Some((id, origin)) = pane {
                self.set_pane_zoom(id, origin);
            }
            if let Some((group, previous)) = own {
                self.set_own_range(group, previous);
            }
        }
    }

    fn set_cursor(&mut self, ui: &egui::Ui, nav: &Navigation<'_>) {
        self.dot_shown = false;
        let icon = match &self.gesture {
            Some(active) if active.cancelled => None,
            Some(ActiveGesture {
                kind: Kind::Pan { .. },
                ..
            }) => Some(CursorIcon::Grabbing),
            Some(ActiveGesture {
                kind: Kind::PriceAxis { .. } | Kind::PaneAxis { .. } | Kind::OwnAxis { .. },
                ..
            }) => Some(CursorIcon::ResizeVertical),
            Some(ActiveGesture {
                kind: Kind::TimeAxis { .. },
                ..
            }) => Some(CursorIcon::ResizeHorizontal),
            None if nav.drawing_claims => None,
            None if nav
                .response
                .hover_pos()
                .is_some_and(|point| nav.own_axis_at(point).is_some()) =>
            {
                Some(CursorIcon::ResizeVertical)
            }
            None if nav
                .response
                .hover_pos()
                .and_then(|point| nav.pane_at(point))
                .is_some_and(|(_, _, on_axis)| on_axis) =>
            {
                Some(CursorIcon::ResizeVertical)
            }
            None => nav
                .response
                .hover_pos()
                .map(|point| nav.regions.of(point))
                .and_then(|region| match region {
                    // A click here answers the point being asked: the hand, as TradingView shows.
                    Region::Plot | Region::Pane if nav.picking => Some(CursorIcon::PointingHand),
                    // A drawing or its tool chose a cursor already: it keeps it.
                    Region::Plot | Region::Pane
                        if ui.ctx().output(|output| output.cursor_icon) == CursorIcon::Default =>
                    {
                        plot_pointer(self.cursor.caps().pointer)
                    }
                    Region::PriceAxis => Some(CursorIcon::ResizeVertical),
                    Region::TimeAxis => Some(CursorIcon::ResizeHorizontal),
                    _ => None,
                }),
        };
        self.dot_shown = icon == Some(CursorIcon::None);
        if let Some(icon) = icon {
            ui.ctx().set_cursor_icon(icon);
        }
    }

    /// A double click on an axis puts it back: the price axis to autoscale at its natural scale,
    /// the time axis to the newest bars at the natural spacing.
    /// A script pane's axis goes back to the fit to its values, an own scale's axis to autoscale.
    pub(super) fn handle_axis_double_click(&mut self, response: &Response, nav: &Navigation<'_>) {
        if !response.double_clicked_by(egui::PointerButton::Primary) {
            return;
        }
        let Some(point) = response.interact_pointer_pos() else {
            return;
        };
        // On the line above a pane: the pane and its neighbour go back to the default split.
        if let Some(index) = nav.divider_at(point) {
            self.set_pane_height(nav.panes[index].0, None);
            if let Some(above) = index.checked_sub(1) {
                self.set_pane_height(nav.panes[above].0, None);
            }
            self.gesture = None;
            return;
        }
        if let Some(axis) = nav.own_axis_at(point) {
            self.set_own_range(axis.group, None);
            self.gesture = None;
            return;
        }
        match nav.regions.of(point) {
            Region::PriceAxis => self.viewport.vertical.reset(),
            Region::TimeAxis => self.viewport.horizontal = Default::default(),
            Region::Pane => {
                if let Some((id, _, true)) = nav.pane_at(point) {
                    self.set_pane_zoom(id, PaneZoom::default());
                }
            }
            _ => {}
        }
        self.gesture = None;
    }

    /// A double click on empty space in a pane fills the chart with it, and another gives the
    /// chart back as it was: the price chart's own space maximizes the price chart (the script
    /// panes fold to their strips). `free` is false over a drawing, with a tool armed or while a
    /// pick runs: those keep the click.
    pub(super) fn handle_pane_double_click(
        &mut self,
        response: &Response,
        nav: &Navigation<'_>,
        free: bool,
    ) {
        if !free || !response.double_clicked_by(egui::PointerButton::Primary) {
            return;
        }
        let Some(point) = response.interact_pointer_pos() else {
            return;
        };
        if nav.divider_at(point).is_some() {
            return;
        }
        match nav.regions.of(point) {
            Region::Plot if !nav.panes.is_empty() => {
                self.maximized_main = !self.maximized_main;
                self.maximized_pane = None;
            }
            Region::Pane => {
                let Some((id, rect, false)) = nav.pane_at(point) else {
                    return;
                };
                let index = nav.panes.iter().position(|(pane, _)| *pane == id);
                let folded = index.is_some_and(|index| nav.collapsed.get(index) == Some(&true));
                if folded || rect.height() <= crate::model::chart::canvas::COLLAPSED_PANE_HEIGHT {
                    return;
                }
                if let Some(id) = id.script() {
                    self.apply_pane_action(id, super::PaneAction::ToggleMaximize);
                }
            }
            _ => return,
        }
        self.gesture = None;
    }

    /// Applies a navigation button to the one viewport the wheel and the drag also drive.
    pub(super) fn apply_navigation(&mut self, action: NavAction, total_candles: usize) {
        let visible = self.viewport.horizontal.visible;
        let offset = self.viewport.horizontal.right_offset;
        let step = (visible / 5).max(1) as f64;
        let maximum = total_candles.saturating_sub(MIN_VISIBLE) as f64;
        match action {
            NavAction::ZoomIn => self.set_zoom(
                (visible as f32 * 0.8).round() as usize,
                visible.saturating_sub(1),
                total_candles,
            ),
            NavAction::ZoomOut => self.set_zoom(
                (visible as f32 * 1.25).round() as usize,
                visible + 1,
                total_candles,
            ),
            // The chart's right edge moves back in time: older bars come into view.
            NavAction::ScrollLeft => {
                self.viewport.horizontal.right_offset = (offset + step).min(maximum);
            }
            // The buttons stop at the newest bar; only a drag goes on into empty space.
            NavAction::ScrollRight => {
                if offset > 0.0 {
                    self.viewport.horizontal.right_offset = (offset - step).max(0.0);
                }
            }
            NavAction::Reset => self.reset_view(),
        }
        self.viewport.horizontal.clamp(total_candles);
    }

    pub(super) fn set_pane_height(&mut self, key: PaneKey, share: Option<f32>) {
        let share = share.filter(|share| share.is_finite() && *share > 0.0);
        match key {
            PaneKey::Script(id) => {
                if let Some(instance) = self.instances.iter_mut().find(|i| i.id == id) {
                    instance.pane.share = share;
                }
            }
            PaneKey::Market(id) => self.edit_market_layout(id, |pane| pane.share = share),
        }
    }

    /// What decides the range pane `id` draws, with the chart `tail` bars past the last one in view.
    pub(super) fn pane_view(&self, id: u64, tail: usize) -> PaneView {
        let fit_visible = self
            .instances
            .iter()
            .any(|instance| instance.id == id && instance.pane_fit_visible);
        PaneView {
            zoom: self.pane_scale(id),
            fit: if fit_visible {
                PaneFit::Visible
            } else {
                PaneFit::Everything
            },
            tail,
        }
    }

    /// The vertical zoom of the pane of script `id`: the plain fit unless the user changed it.
    pub(super) fn pane_scale(&self, id: u64) -> PaneZoom {
        self.pane_zoom(PaneKey::Script(id))
    }

    /// Stores the zoom in the script's layout.
    pub(super) fn set_pane_scale(&mut self, id: u64, zoom: PaneZoom) {
        self.set_pane_zoom(PaneKey::Script(id), zoom);
    }

    /// The vertical zoom of a pane: the plain fit unless the user changed it.
    pub(super) fn pane_zoom(&self, key: PaneKey) -> PaneZoom {
        match key {
            PaneKey::Script(id) => self
                .instances
                .iter()
                .find(|instance| instance.id == id)
                .map_or_else(PaneZoom::default, |instance| instance.pane.zoom),
            PaneKey::Market(id) => self
                .overlay
                .config
                .get(id)
                .map_or_else(PaneZoom::default, |overlay| {
                    self.market_layout(overlay).zoom
                }),
        }
    }

    /// Stores a pane's zoom, as the divider drag stores its height. A script's is kept in its
    /// instance, saved with the chart and no undo step. A market's is held by the card while the
    /// gesture lasts and sent to the workspace once it is over (see `settle_market_layouts`).
    pub(super) fn set_pane_zoom(&mut self, key: PaneKey, zoom: PaneZoom) {
        match key {
            PaneKey::Script(id) => {
                if let Some(instance) = self.instances.iter_mut().find(|i| i.id == id) {
                    instance.pane.zoom = zoom;
                }
            }
            PaneKey::Market(id) => self.edit_market_layout(id, |pane| pane.zoom = zoom),
        }
    }

    /// Sets how many candles are in view, at least one away from the current count when `forced`
    /// says where a rounded factor would stand still.
    fn set_zoom(&mut self, wanted: usize, forced: usize, total_candles: usize) {
        let visible = self.viewport.horizontal.visible;
        let next = if wanted == visible { forced } else { wanted };
        self.viewport.horizontal.visible = next.clamp(
            MIN_VISIBLE,
            crate::model::chart::viewport::HorizontalViewport::max_visible(total_candles),
        );
    }
}
