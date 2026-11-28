//! A colour well whose popup also sets how the line is drawn: the colour picker, then a
//! Thickness row and a Line style row (TradingView's colour popup). Each part is optional, so the
//! same control serves a line whose colour the script sets bar by bar (no grid) or one that has
//! no dashes.

use crate::model::chart::kind::LineDash;
use crate::ui::kit::{self, menu_frame};
use crate::ui::theme;
use eframe::egui::color_picker::Alpha;
use eframe::egui::{
    self, Align2, Color32, FontId, PopupCloseBehavior, Pos2, Rect, Sense, Shape, Stroke,
    StrokeKind, Ui, Vec2, pos2, vec2,
};

/// What the popup offers and the current look. `None` = that part is not offered.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrokeLook {
    pub color: Option<Color32>,
    pub width: Option<f32>,
    pub dash: Option<LineDash>,
}

/// One change made in the popup.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StrokeEdit {
    Color(Color32),
    Width(f32),
    Dash(LineDash),
}

/// The thicknesses the popup offers as chips.
pub const WIDTH_CHIPS: [f32; 4] = [1.0, 2.0, 3.0, 4.0];
const CHIP: Vec2 = vec2(36.0, 24.0);
const CHIP_GAP: f32 = 5.0;
/// The line sample on the swatch is never thicker than this.
const SAMPLE_MAX: f32 = 4.0;

/// The label of a width outside [`WIDTH_CHIPS`] ("6", "1.5").
pub fn width_label(width: f32) -> String {
    if (width - width.round()).abs() < 0.005 {
        format!("{}", width.round() as i64)
    } else {
        format!("{width:.1}")
    }
}

/// Whether `width` needs a chip of its own beside 1-4.
pub fn is_odd_width(width: f32) -> bool {
    !WIDTH_CHIPS.iter().any(|chip| (chip - width).abs() < 0.005)
}

fn dash_pattern(dash: LineDash) -> Option<(f32, f32)> {
    match dash {
        LineDash::Solid => None,
        LineDash::Dashed => Some((6.0, 4.0)),
        LineDash::Dotted => Some((1.0, 3.0)),
    }
}

fn paint_sample(ui: &Ui, from: Pos2, to: Pos2, width: f32, color: Color32, dash: LineDash) {
    let stroke = Stroke::new(width, color);
    match dash_pattern(dash) {
        None => {
            ui.painter().line_segment([from, to], stroke);
        }
        Some((dash_len, gap)) => {
            ui.painter()
                .extend(Shape::dashed_line(&[from, to], stroke, dash_len, gap));
        }
    }
}

/// The swatch: a rounded chip with a line sample in the colour, at the thickness and dash.
fn paint_chip(ui: &Ui, rect: Rect, stroke: &StrokeLook, hovered: bool) {
    ui.painter().rect_filled(rect, 6.0, theme::ink(10));
    ui.painter().rect_stroke(
        rect,
        6.0,
        Stroke::new(1.0, theme::ink(if hovered { 60 } else { 40 })),
        StrokeKind::Inside,
    );
    let color = stroke.color.unwrap_or_else(theme::text_secondary);
    let width = stroke.width.unwrap_or(2.0).clamp(1.0, SAMPLE_MAX);
    let y = rect.center().y;
    let (left, right) = (rect.left() + 10.0, rect.right() - 10.0);
    if color.a() < 255 {
        kit::color_picker::paint_swatch_on(
            ui.painter(),
            Rect::from_center_size(pos2(rect.center().x, y), vec2(right - left, width.max(4.0))),
            color,
            2.0,
            theme::ink(10),
        );
    } else {
        paint_sample(
            ui,
            pos2(left, y),
            pos2(right, y),
            width,
            color,
            stroke.dash.unwrap_or_default(),
        );
    }
}

/// A selectable chip; `paint` draws the sample inside it, in the colour it is given.
fn chip(
    ui: &mut Ui,
    label: &str,
    selected: bool,
    paint: impl FnOnce(&Ui, Rect, Color32),
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(CHIP, Sense::click());
    let response = crate::ui::accessibility::label(response, label)
        .on_hover_text(label)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    if selected {
        ui.painter()
            .rect_filled(rect, 6.0, theme::selected_tint(response.hovered()));
        ui.painter()
            .rect_stroke(rect, 6.0, theme::selected_stroke(), StrokeKind::Inside);
    } else if response.hovered() {
        ui.painter().rect_filled(rect, 6.0, theme::ink(14));
    }
    let ink = if selected {
        theme::text_primary()
    } else {
        theme::text_secondary()
    };
    paint(ui, rect, ink);
    response
}

fn caption(ui: &mut Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .size(kit::size::CAPTION)
            .color(theme::text_secondary()),
    );
}

/// What the footer did and where its chips are (the rectangles let tests click them).
pub(super) struct Footer {
    pub edits: Vec<StrokeEdit>,
    pub chips: Vec<(String, Rect)>,
}

/// The Thickness and Line style rows.
pub(super) fn footer(ui: &mut Ui, stroke: &StrokeLook) -> Footer {
    let mut out = Footer {
        edits: Vec::new(),
        chips: Vec::new(),
    };
    if let Some(width) = stroke.width {
        caption(ui, "Thickness");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = CHIP_GAP;
            for chip_width in WIDTH_CHIPS {
                let label = format!("Thickness {}", width_label(chip_width));
                let selected = (chip_width - width).abs() < 0.005;
                let response = chip(ui, &label, selected, |ui, rect, ink| {
                    let bar = Rect::from_center_size(
                        rect.center(),
                        vec2(rect.width() - 16.0, chip_width),
                    );
                    ui.painter().rect_filled(bar, 0.0, ink);
                });
                out.chips.push((label, response.rect));
                if response.clicked() && !selected {
                    out.edits.push(StrokeEdit::Width(chip_width));
                }
            }
            if is_odd_width(width) {
                let label = format!("Thickness {}", width_label(width));
                let response = chip(ui, &label, true, |ui, rect, ink| {
                    ui.painter().text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        width_label(width),
                        FontId::proportional(kit::size::CAPTION),
                        ink,
                    );
                });
                out.chips.push((label, response.rect));
            }
        });
    }
    if let Some(dash) = stroke.dash {
        if stroke.width.is_some() {
            ui.add_space(6.0);
        }
        caption(ui, "Line style");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = CHIP_GAP;
            for option in LineDash::ALL {
                let label = option.label().to_string();
                let selected = option == dash;
                let response = chip(ui, &label, selected, |ui, rect, ink| {
                    let y = rect.center().y;
                    paint_sample(
                        ui,
                        pos2(rect.left() + 8.0, y),
                        pos2(rect.right() - 8.0, y),
                        2.0,
                        ink,
                        option,
                    );
                });
                out.chips.push((label, response.rect));
                if response.clicked() && !selected {
                    out.edits.push(StrokeEdit::Dash(option));
                }
            }
        });
    }
    out
}

/// The popup's content: the picker, a hairline, the footer.
pub(super) fn content(ui: &mut Ui, stroke: &StrokeLook, alpha: Alpha) -> Vec<StrokeEdit> {
    let mut edits = Vec::new();
    if let Some(color) = stroke.color {
        let start = ui.cursor().min;
        let mut value = color;
        if kit::color_picker::show(ui, &mut value, alpha) {
            edits.push(StrokeEdit::Color(value));
        }
        // The picker may have advanced the cursor less than it drew; start the footer below it.
        let bottom = start.y + super::Layout::new(start, alpha != Alpha::Opaque).total.y;
        let short = bottom - ui.cursor().min.y;
        if short > 0.0 {
            ui.add_space(short);
        }
    }
    if stroke.width.is_some() || stroke.dash.is_some() {
        if stroke.color.is_some() {
            ui.add_space(8.0);
            kit::divider(ui);
            ui.add_space(8.0);
        }
        edits.extend(footer(ui, stroke).edits);
    }
    edits
}

/// A swatch showing the line (colour, thickness, dash) that opens a popup to edit them. Returns
/// every edit made this frame.
pub fn stroke_well(
    ui: &mut Ui,
    size: Vec2,
    name: &str,
    stroke: &StrokeLook,
    alpha: Alpha,
) -> Vec<StrokeEdit> {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let response = crate::ui::accessibility::label(response, name)
        .on_hover_text(name)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    paint_chip(ui, rect, stroke, response.hovered());
    let mut edits = Vec::new();
    egui::Popup::from_toggle_button_response(&response)
        .frame(menu_frame().inner_margin(egui::Margin::same(12)))
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_width(super::WIDTH);
            edits = content(ui, stroke, alpha);
        });
    edits
}
