//! The Text page: what a drawing says and where its text sits.

use super::DrawingProperties;
use super::rows::{color_well, pick_row, toggle_row};
use crate::i18n::tr;
use crate::model::drawings::style::{HorizontalAlign, TextOrientation, VerticalAlign};
use crate::model::{Caps, Tool};
use crate::ui::chart::settings::style::number_field;
use crate::ui::icons::{self, Icon};
use crate::ui::kit::{self, outline};
use crate::ui::theme;
use eframe::egui::{self, Id, Sense, Stroke, StrokeKind, Ui, vec2};

/// The sizes the size picker offers.
const SIZES: [f32; 10] = [10.0, 11.0, 12.0, 14.0, 16.0, 20.0, 24.0, 28.0, 32.0, 40.0];

/// A 28 px outlined square holding a glyph; a plate behind it while `on`.
fn glyph_toggle(ui: &mut Ui, icon: Icon, name: &str, on: &mut bool) {
    let (rect, response) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
    let response = crate::ui::accessibility::label(response, name);
    if response.clicked() {
        *on = !*on;
    }
    let painter = ui.painter();
    if *on {
        outline::paint_plate(painter, rect, 6.0, false);
    }
    painter.rect_stroke(
        rect,
        6.0,
        Stroke::new(1.0, theme::ink(22)),
        StrokeKind::Inside,
    );
    icons::paint(painter, rect.shrink(6.0), icon, theme::text_primary());
}

/// Whether a tool writes its labels itself, so its text page is only their font (and, for a
/// measurer, a note): a pattern's names, a wave's, a position's stats, a forecast's, a measurement.
fn labels_are_written_by_the_tool(caps: Caps) -> bool {
    [
        Caps::PATTERN,
        Caps::WAVE,
        Caps::POSITION,
        Caps::FORECAST,
        Caps::MEASURE,
    ]
    .into_iter()
    .any(|cap| caps.has(cap))
}

/// Whether a tool's text has a vertical alignment that means something: inside a shape (top,
/// middle or bottom of it), or on a line or channel (above it, on it or below it).
fn text_has_position(tool: Tool) -> bool {
    use crate::model::ToolGroup;
    matches!(
        tool,
        Tool::Rectangle | Tool::Circle | Tool::Ellipse | Tool::Table
    ) || matches!(
        tool.spec().group,
        ToolGroup::TrendLines | ToolGroup::Channels
    )
}

impl DrawingProperties {
    pub(super) fn text_page(&mut self, ui: &mut Ui) {
        let mut style = self.style();
        let before = style;
        // The font row has no label: colour, size, bold and italic.
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            color_well(ui, tr!("Text color"), &mut style.text.color);
            let (low, high) = crate::model::drawings::style::TEXT_SIZE_RANGE;
            let mut sizes: Vec<f32> = SIZES
                .iter()
                .copied()
                .filter(|size| (low..=high).contains(size))
                .collect();
            if !sizes.contains(&style.text.size) {
                sizes.push(style.text.size);
                sizes.sort_by(f32::total_cmp);
            }
            let labels: Vec<String> = sizes.iter().map(|size| format!("{size}")).collect();
            let selected = sizes
                .iter()
                .position(|size| *size == style.text.size)
                .unwrap_or(0);
            if let Some(index) = kit::menu_picker(ui, 72.0, &labels, selected, true) {
                style.text.size = sizes[index];
            }
            glyph_toggle(ui, Icon::TextBold, tr!("Bold"), &mut style.text.bold);
            glyph_toggle(ui, Icon::TextItalic, tr!("Italic"), &mut style.text.italic);
        });
        ui.add_space(8.0);
        // A price label's text is its price: there is nothing to type.
        if self.tool.caps().has(Caps::TEXT) {
            let mut text = self.draft.text().to_owned();
            let focused_id = Id::unique("drawing-text");
            let focused = ui.memory(|memory| memory.has_focus(focused_id));
            kit::field_frame(focused).show(ui, |ui| {
                let response = ui.add(
                    egui::TextEdit::multiline(&mut text)
                        .id(focused_id)
                        .frame(egui::Frame::NONE)
                        .hint_text("Add text")
                        .char_limit(self.draft.max_text())
                        .desired_rows(4)
                        .desired_width(f32::INFINITY),
                );
                // What is typed is taken as typed: Esc only leaves the field, not the window.
                kit::focus::left_by_escape(&response);
            });
            if text != self.draft.text() {
                self.draft.set_text(&text);
            }
        }
        if labels_are_written_by_the_tool(self.tool.caps()) {
            if style != before {
                self.set_style(style);
            }
            return;
        }

        let horizontal: Vec<(HorizontalAlign, &str)> = HorizontalAlign::ALL
            .iter()
            .map(|align| (*align, align.label()))
            .collect();
        kit::prop_row(ui, tr!("Text alignment"), None, |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if text_has_position(self.tool) {
                let vertical: Vec<(VerticalAlign, &str)> = VerticalAlign::ALL
                    .iter()
                    .map(|align| (*align, align.label()))
                    .collect();
                inline_pick(ui, &vertical, &mut style.text.valign);
            }
            inline_pick(ui, &horizontal, &mut style.text.align);
        });
        if self.tool.caps().has(Caps::ORIENTATION) {
            // A vertical line's text reads up the line or across it.
            let options = [
                (TextOrientation::Vertical, tr!("Vertical")),
                (TextOrientation::Horizontal, tr!("Horizontal")),
            ];
            let mut shown = if style.text.orientation == TextOrientation::Horizontal {
                TextOrientation::Horizontal
            } else {
                TextOrientation::Vertical
            };
            pick_row(ui, tr!("Orientation"), None, &options, &mut shown);
            style.text.orientation = shown;
        }
        if self.tool.caps().has(Caps::BOX) && !self.tool.caps().has(Caps::AUTO_TEXT) {
            toggle_row(
                ui,
                tr!("Wrap text"),
                tr!("Break long lines to fit a box of the width below."),
                &mut style.wrap,
            );
            if style.wrap {
                use crate::model::drawings::style::{MAX_BOX_WIDTH, MIN_BOX_WIDTH};
                if let Some(width) = kit::prop_row(ui, tr!("Width"), None, |ui| {
                    number_field(
                        ui,
                        Id::unique("drawing-box-width"),
                        f64::from(style.wrapped_width()),
                        10.0,
                        f64::from(MIN_BOX_WIDTH)..=f64::from(MAX_BOX_WIDTH),
                        0,
                    )
                }) {
                    style.box_width = width as f32;
                }
            }
        }
        let mut visible = !style.hide_text;
        toggle_row(
            ui,
            tr!("Show text"),
            tr!("Off keeps the text but does not draw it."),
            &mut visible,
        );
        style.hide_text = !visible;
        if style != before {
            self.set_style(style);
        }
    }
}

/// A menu picker inside a row, for a choice among `options`.
fn inline_pick<T: Copy + PartialEq>(ui: &mut Ui, options: &[(T, &str)], value: &mut T) {
    let labels: Vec<String> = options
        .iter()
        .map(|(_, label)| (*label).to_owned())
        .collect();
    let selected = options
        .iter()
        .position(|(option, _)| option == value)
        .unwrap_or(0);
    if let Some(index) = kit::menu_picker_fitted(ui, 100.0, &labels, selected, true) {
        *value = options[index].0;
    }
}
