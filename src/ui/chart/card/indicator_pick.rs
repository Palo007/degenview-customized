//! Picking an indicator's plot on the chart: which plot the pointer is on, how a hovered or
//! selected one looks, and what a click, a double click and the Delete key do to it.
//!
//! The shapes come from the painters' own geometry, so what is hit is what is seen. A drawing
//! under the pointer wins (the layer's hover is checked first), and picking an indicator clears
//! the drawing selection and the other way round.

use super::ChartCard;
use crate::model::BuiltIn;
use crate::model::overlay::OverlayCommand;
use crate::ui::chart::indicator_action::{Action, Kind};
use crate::ui::drawing::layer::DrawingFrame;
use crate::ui::pine::chart_render::{LINE_REACH, PlotShapes};
use crate::ui::theme;
use eframe::egui::{self, Painter, Pos2, Rect, Response, Stroke, StrokeKind};

/// How far (px) apart the square handles of a selected line sit.
const HANDLE_SPACING: f32 = 90.0;
/// The side (px) of a handle.
const HANDLE_SIZE: f32 = 7.0;
/// The width (px) of the halo of a hovered plot, and of a selected one.
const HOVER_HALO: f32 = 4.0;
const SELECTED_HALO: f32 = 5.0;

/// One indicator's plots as drawn this frame.
pub(super) struct Target {
    pub kind: Kind,
    pub shapes: PlotShapes,
}

/// The indicator under `pointer`: the last target (the one drawn on top) it is on.
pub(super) fn pick(targets: &[Target], pointer: Pos2) -> Option<Kind> {
    targets
        .iter()
        .rev()
        .find(|target| target.shapes.hit(pointer, LINE_REACH))
        .map(|target| target.kind)
}

/// A hovered plot: a halo a little wider than the line, and an outline round its bars.
pub(super) fn paint_hover(painter: &Painter, shapes: &PlotShapes) {
    let painter = painter.with_clip_rect(shapes.region);
    let ink = theme::with_alpha_byte(theme::text_primary(), 70);
    paint_outline(&painter, shapes, Stroke::new(HOVER_HALO, ink), ink);
}

/// A selected plot: the halo, and small square handles along its line like a drawing's.
pub(super) fn paint_selected(painter: &Painter, shapes: &PlotShapes) {
    let painter = painter.with_clip_rect(shapes.region);
    let ink = theme::with_alpha_byte(theme::text_primary(), 90);
    paint_outline(&painter, shapes, Stroke::new(SELECTED_HALO, ink), ink);
    for spot in handle_spots(shapes) {
        let rect = Rect::from_center_size(spot, egui::Vec2::splat(HANDLE_SIZE));
        painter.rect(
            rect,
            1.0,
            theme::surface(),
            Stroke::new(1.5, theme::text_primary()),
            StrokeKind::Inside,
        );
    }
}

fn paint_outline(painter: &Painter, shapes: &PlotShapes, line: Stroke, ink: egui::Color32) {
    for path in &shapes.paths {
        painter.add(egui::Shape::line(path.clone(), line));
    }
    for rect in &shapes.rects {
        painter.rect_stroke(*rect, 0.0, Stroke::new(1.0, ink), StrokeKind::Outside);
    }
    for dot in &shapes.dots {
        painter.circle_stroke(*dot, 4.0, Stroke::new(1.5, ink));
    }
}

/// Where the handles of a selected plot go: the start of each line and then every
/// `HANDLE_SPACING` px along it, kept inside the plot area. Bars and dots have none.
pub(super) fn handle_spots(shapes: &PlotShapes) -> Vec<Pos2> {
    let mut spots = Vec::new();
    for path in &shapes.paths {
        let mut until_next = 0.0_f32;
        for pair in path.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let length = a.distance(b);
            let mut at = until_next;
            while at <= length {
                let spot = if length > 0.0 {
                    a + (b - a) * (at / length)
                } else {
                    a
                };
                if shapes.region.contains(spot) {
                    spots.push(spot);
                }
                at += HANDLE_SPACING;
            }
            until_next = at - length;
        }
        if path.len() == 1 && shapes.region.contains(path[0]) {
            spots.push(path[0]);
        }
    }
    spots
}

/// What the Delete key removes: the indicator through the same action the legend's remove uses.
pub(super) fn removal(kind: Kind) -> Action {
    match kind {
        Kind::BuiltIn(built_in) => Action::Remove(built_in),
        Kind::Script(id) => Action::RemoveScript(id),
        Kind::Overlay(id) => Action::Overlay(OverlayCommand::Remove(id)),
    }
}

/// What a double click opens: a script's settings popover at the pointer, or the chart's
/// indicator settings for a built-in.
pub(super) fn settings(kind: Kind, pointer: Pos2) -> Action {
    match kind {
        Kind::BuiltIn(BuiltIn::Volume) => Action::ConfigureVolume,
        Kind::BuiltIn(_) => Action::OpenIndicatorSettings,
        Kind::Script(id) => {
            Action::ConfigureScript(id, Rect::from_center_size(pointer, egui::Vec2::splat(1.0)))
        }
        Kind::Overlay(id) => {
            Action::ConfigureOverlay(id, Rect::from_center_size(pointer, egui::Vec2::splat(1.0)))
        }
    }
}

impl ChartCard {
    /// The indicator picked on the plot.
    pub fn selected_indicator(&self) -> Option<Kind> {
        self.selected_indicator
    }

    /// The indicator the pointer was on at the last frame.
    #[cfg(test)]
    pub fn hovered_indicator(&self) -> Option<Kind> {
        self.hovered_indicator
    }

    /// Acts on the pointer and keys for the indicator plots, after the frame has found the one
    /// under the pointer (`hit`). A click picks it (and clears the drawing selection), a click
    /// elsewhere or Esc lets go, a double click asks for its settings and Delete or Backspace
    /// asks for its removal, unless a text field or a dialog has the keyboard. A middle click on
    /// one (`middle`, found where the button came up) does what selecting it and pressing
    /// Delete does: the legend's removal, one undo step.
    pub(super) fn handle_indicator_input(
        &mut self,
        ui: &egui::Ui,
        response: &Response,
        drawing: &mut DrawingFrame,
        (hit, middle): (Option<Kind>, Option<Kind>),
        on_overlay_card: bool,
        config: &crate::model::IndicatorConfig,
    ) -> Option<Action> {
        self.hovered_indicator = hit;
        let applied = |kind: Kind| match kind {
            Kind::Script(id) => self
                .pine_instances()
                .iter()
                .any(|instance| instance.id == id),
            Kind::BuiltIn(built_in) => built_in.applied(config),
            Kind::Overlay(id) => self.overlay_list().get(id).is_some(),
        };
        if self.selected_indicator.is_some_and(|kind| !applied(kind)) {
            self.selected_indicator = None;
        }
        // A drawing picked (here or elsewhere on this chart) takes the selection from the plot.
        if !drawing.selected.is_empty()
            || drawing.select.as_ref().is_some_and(|ids| !ids.is_empty())
        {
            self.selected_indicator = None;
        }
        let (pressed, escape, delete, typing) = ui.input(|input| {
            (
                input.pointer.any_pressed(),
                input.key_pressed(egui::Key::Escape),
                input.key_pressed(egui::Key::Delete) || input.key_pressed(egui::Key::Backspace),
                false,
            )
        });
        let typing = typing || ui.ctx().egui_wants_keyboard_input() || drawing.keys_blocked;
        let mut action = None;
        if !on_overlay_card {
            if response.double_clicked()
                && let Some(kind) = hit
            {
                self.selected_indicator = Some(kind);
                drawing.select = Some(Vec::new());
                let at = response
                    .interact_pointer_pos()
                    .unwrap_or(response.rect.center());
                action = Some(settings(kind, at));
            } else if response.clicked() {
                self.selected_indicator = hit;
                if let Some(kind) = hit {
                    drawing.select = Some(Vec::new());
                    // The workspace owns the selection (it re-applies it every frame): tell it.
                    action = Some(Action::Select(kind));
                }
            }
        }
        if pressed && !ui.rect_contains_pointer(response.rect) {
            self.selected_indicator = None;
        }
        if escape && self.selected_indicator.is_some() && !drawing.escape_consumed {
            // The workspace owns the selection and lets go of it on this same Esc.
            self.selected_indicator = None;
        }
        if !on_overlay_card
            && action.is_none()
            && let Some(kind) = middle
        {
            if self.selected_indicator == Some(kind) {
                self.selected_indicator = None;
            }
            action = Some(removal(kind));
        }
        if delete
            && !typing
            && action.is_none()
            && let Some(kind) = self.selected_indicator.take()
        {
            action = Some(removal(kind));
        }
        if hit.is_some() && !response.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        action
    }
}
