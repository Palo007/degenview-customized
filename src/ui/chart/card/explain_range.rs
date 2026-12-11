//! "Explain a range with co-pilot": a one-shot drag mode on a chart, and the band the chart shows
//! while that chat runs.
//!
//! Like Zoom In this is a mode, not a drawing: the draft band, the armed flag and the band of the
//! run are card state that is never stored, never in the Object tree, the undo stack or a template.
//! The chart's right-click menu arms it. A horizontal drag over the plot picks the bars under it;
//! on release the card hands the first and last bar's open time to the workspace
//! ([ChartCard::take_explained]), which starts the chat. Escape, a right-click or a drag over fewer
//! than two bars puts the mode down without picking.

use eframe::egui::{self, CursorIcon, Painter, Pos2, Rect, Response};

use super::navigation::{Region, Regions};
use super::{ChartCard, View};
use crate::ui::chart::ai_band::{self, AiRunBand};
use crate::ui::theme;
use degenview_market_core::Kline;

/// The fewest bars a drag must cover to explain.
const MIN_BARS: usize = 2;

#[derive(Clone, Copy, Debug)]
struct Drag {
    origin_x: f32,
    cancelled: bool,
}

/// What a card keeps for the tool and for the band of a run. View state: never saved.
#[derive(Default)]
pub(super) struct ExplainTool {
    armed: bool,
    drag: Option<Drag>,
    picked: Option<(i64, i64)>,
    /// The band of the chat bound to this chart, while its run is active or has failed.
    band: Option<AiRunBand>,
    /// The failed band's link was clicked since the workspace last asked.
    retry: bool,
    /// The frame this card was last drawn in, to notice it went unseen (another tab).
    last_frame: u64,
}

/// The first and last bar a horizontal span of the plot covers, as indices into `bars`; none when
/// it covers fewer than [MIN_BARS].
fn bars_between(first: f64, second: f64, total: usize) -> Option<(usize, usize)> {
    if total == 0 {
        return None;
    }
    let last = (total - 1) as f64;
    let (low, high) = (
        first.min(second).round().clamp(0.0, last),
        first.max(second).round().clamp(0.0, last),
    );
    ((high - low) as usize + 1 >= MIN_BARS).then_some((low as usize, high as usize))
}

impl ChartCard {
    /// Arms or disarms the mode. Disarming drops a half-made draft.
    pub fn set_explain_armed(&mut self, armed: bool) {
        self.explain.armed = armed;
        if !armed {
            self.explain.drag = None;
        }
    }

    #[cfg(test)]
    pub fn explain_armed(&self) -> bool {
        self.explain.armed
    }

    /// The open times of the first and last bar of the range a drag picked since the last call.
    pub fn take_explained(&mut self) -> Option<(i64, i64)> {
        self.explain.picked.take()
    }

    /// The band to show over the plot, or none. Set every frame by the workspace.
    pub fn set_ai_band(&mut self, band: Option<AiRunBand>) {
        self.explain.band = band;
    }

    /// Whether the failed band's retry link was clicked since the last call.
    pub fn take_band_retry(&mut self) -> bool {
        std::mem::take(&mut self.explain.retry)
    }

    /// Whether the mode answers the pointer on this chart this frame: armed, with a main plot and
    /// nothing else (the replay start picker) asking for the pointer.
    pub(super) fn explain_is_live(&self, main_visible: bool, picking: bool) -> bool {
        self.explain.armed && main_visible && !picking
    }

    /// Whether a span is being dragged, which is not a pan.
    pub(super) fn explain_claims_drag(&self) -> bool {
        self.explain.drag.is_some()
    }

    /// One frame of the mode's pointer: starts, cancels and ends the span, and notices a click on
    /// the failed band's link. Returns whether an Escape was spent putting the mode down, so the
    /// workspace's own Escape does not also act.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn handle_explain(
        &mut self,
        ui: &egui::Ui,
        response: &Response,
        view: Option<&View>,
        regions: &Regions,
        bars: &[Kline],
        calendar: Option<degenview_market_core::market::bucket::Calendar>,
        live: bool,
    ) -> bool {
        let primary = egui::PointerButton::Primary;
        let (focused, pointer, press, primary_down, escape, secondary) = ui.input(|input| {
            (
                input.focused,
                input.pointer.latest_pos(),
                input.pointer.press_origin(),
                input.pointer.primary_down(),
                input.key_pressed(egui::Key::Escape),
                input.pointer.button_pressed(egui::PointerButton::Secondary),
            )
        });
        let frame_nr = ui.ctx().cumulative_frame_nr();
        if self.explain.drag.is_some()
            && (!focused || !live || frame_nr > self.explain.last_frame + 1)
        {
            self.explain.drag = None;
        }
        self.explain.last_frame = frame_nr;
        let Some(view) = view else {
            return false;
        };
        let projection = view.projection(
            regions.plot,
            bars,
            bars,
            self.appearance.price_format(),
            calendar,
            ui.ctx(),
        );
        self.handle_band_click(ui, response, &projection, regions.plot);
        if !live {
            return false;
        }
        if escape || secondary {
            self.set_explain_armed(false);
            return escape;
        }
        if self.explain.drag.is_some()
            || response
                .hover_pos()
                .is_some_and(|point| regions.of(point) == Region::Plot)
        {
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        }
        if response.drag_started_by(primary)
            && self.gesture.is_none()
            && let Some(origin) = press.filter(|point| regions.of(*point) == Region::Plot)
        {
            self.explain.drag = Some(Drag {
                origin_x: origin.x,
                cancelled: false,
            });
        }
        if response.drag_stopped_by(primary) {
            if let Some(drag) = self.explain.drag.take()
                && !drag.cancelled
            {
                let end = pointer.map_or(drag.origin_x, |point| point.x);
                self.explain.picked = bars_between(
                    projection.index_at(drag.origin_x),
                    projection.index_at(end),
                    bars.len(),
                )
                .map(|(first, last)| (bars[first].open_time, bars[last].open_time));
                self.set_explain_armed(false);
            }
        } else if self.explain.drag.is_some() && !primary_down {
            // The button went up somewhere egui did not report it.
            self.explain.drag = None;
        }
        false
    }

    /// A click on the failed band's link asks for a retry.
    fn handle_band_click(
        &mut self,
        ui: &egui::Ui,
        response: &Response,
        projection: &crate::ui::drawing::layer::Projection<'_>,
        plot: Rect,
    ) {
        let Some(band) = self.explain.band.as_ref().filter(|band| band.failed) else {
            return;
        };
        if !response.clicked_by(egui::PointerButton::Primary) {
            return;
        }
        let Some(point) = response.interact_pointer_pos() else {
            return;
        };
        let measure = ai_band::measure_in(ui.painter());
        let columns = (projection.x(band.from_ms), projection.x(band.to_ms));
        if let Some(placed) = ai_band::layout(plot, self.top_inset, columns, band, &measure)
            && placed.retry.is_some_and(|link| link.contains(point))
        {
            self.explain.retry = true;
        }
    }

    /// The draft of a drag and the band of a run, over the plot: above the drawings, below every
    /// menu, in the neutral ink the rest of the chrome uses.
    pub(super) fn paint_explain(
        &self,
        ui: &egui::Ui,
        painter: &Painter,
        plot: Rect,
        view: &View,
        bars: &[Kline],
        calendar: Option<degenview_market_core::market::bucket::Calendar>,
    ) {
        let pointer = ui.input(|input| input.pointer.latest_pos());
        if let Some(drag) = self.explain.drag.filter(|drag| !drag.cancelled) {
            let end = pointer.map_or(drag.origin_x, |point| point.x);
            let (left, right) = (
                drag.origin_x.min(end).max(plot.left()),
                drag.origin_x.max(end).min(plot.right()),
            );
            if right > left {
                let stretch = Rect::from_min_max(
                    Pos2::new(left, plot.top()),
                    Pos2::new(right, plot.bottom()),
                );
                let painter = painter.with_clip_rect(plot);
                ai_band::paint_stretch(&painter, stretch);
                let projection = view.projection(
                    plot,
                    bars,
                    bars,
                    self.appearance.price_format(),
                    calendar,
                    ui.ctx(),
                );
                if let Some((first, last)) = bars_between(
                    projection.index_at(drag.origin_x),
                    projection.index_at(end),
                    bars.len(),
                ) {
                    painter.text(
                        Pos2::new(stretch.center().x, plot.top() + self.top_inset + 14.0),
                        egui::Align2::CENTER_CENTER,
                        format!("{} bars", last - first + 1),
                        egui::FontId::proportional(11.0),
                        theme::text_secondary(),
                    );
                }
            }
        }
        if let Some(band) = &self.explain.band {
            let projection = view.projection(
                plot,
                bars,
                bars,
                self.appearance.price_format(),
                calendar,
                ui.ctx(),
            );
            let columns = (projection.x(band.from_ms), projection.x(band.to_ms));
            ai_band::paint(painter, plot, self.top_inset, columns, band, pointer);
        }
    }
}
