//! The bar over the plot that says what the chart is asking for, with a Cancel button.

use crate::i18n::tr;
use crate::pine::inputs::pick::Step;
use crate::ui::{accessibility, kit, theme};
use eframe::egui::{
    self, Align, Align2, Frame, Id, Layout, Margin, Order, Rect, Stroke, WidgetType,
};

/// The widest the tooltip line gets before it wraps.
const TOOLTIP_WIDTH: f32 = 420.0;
/// How far the bar floats above the bottom of the plot.
const LIFT: f32 = 12.0;

/// The id of a chart's note bar.
pub(super) fn id(chart_id: u64) -> Id {
    Id::new(("input-pick-bar", chart_id))
}

/// Shows the step's title and tooltip over the bottom of `plot`; true when Cancel was clicked.
/// `position` is the step (from 1) and the count; the count is shown only past one step.
pub(super) fn show(
    ctx: &egui::Context,
    chart_id: u64,
    plot: Rect,
    step: &Step,
    position: (usize, usize),
) -> bool {
    let tooltip = step
        .tooltip
        .as_deref()
        .map(str::trim)
        .filter(|text| !text.is_empty());
    let mut cancelled = false;
    let area = egui::Area::new(id(chart_id))
        .order(Order::Middle)
        .pivot(Align2::CENTER_BOTTOM)
        .fixed_pos(egui::pos2(plot.center().x, plot.bottom() - LIFT))
        .constrain_to(plot)
        .interactable(true)
        .show(ctx, |ui| {
            Frame::new()
                .fill(theme::surface())
                .stroke(Stroke::new(1.0, theme::card_border(false)))
                .corner_radius(kit::CARD_RADIUS)
                .inner_margin(Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(kit::text(
                                step.title.clone(),
                                kit::size::BODY,
                                kit::REGULAR,
                                theme::text_primary(),
                            ));
                            if let Some(tooltip) = tooltip {
                                let galley = kit::galley_rows(
                                    ui,
                                    tooltip,
                                    kit::size::CAPTION,
                                    kit::REGULAR,
                                    theme::text_secondary(),
                                    TOOLTIP_WIDTH.min(plot.width() * 0.5),
                                    2,
                                );
                                let (rect, _) =
                                    ui.allocate_exact_size(galley.size(), egui::Sense::hover());
                                ui.painter()
                                    .galley(rect.min, galley, theme::text_secondary());
                            }
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if kit::push_button(ui, None, tr!("Cancel"), true).clicked() {
                                cancelled = true;
                            }
                            if position.1 > 1 {
                                ui.label(kit::text(
                                    tr!("{n} of {total}", n = position.0, total = position.1),
                                    kit::size::CAPTION,
                                    kit::REGULAR,
                                    theme::text_secondary(),
                                ));
                            }
                        });
                    });
                })
                .response
        });
    let words = match tooltip {
        Some(tooltip) => format!("{}. {tooltip}", step.title),
        None => step.title.clone(),
    };
    accessibility::label_as(area.inner, WidgetType::Label, words);
    cancelled
}
