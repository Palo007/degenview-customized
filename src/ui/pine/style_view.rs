//! The Style page of a script's settings, ported from `PineStyleView`: one row per output the
//! script draws, with a checkbox for whether it is drawn and, beside it, the colour with its
//! thickness and line style (and, on a plot, the plot-type button). A row the user changed shows a revert button. Stateless: it
//! reads the overrides and returns the next map when something changed.

use super::style_controls;
use crate::i18n::tr;
use crate::pine::outputs::style_overrides::{StyleAttribute, StyleKind, StyleOverrides, StyleRow};
use crate::pine_studio::inputs::{color_from_rgba, rgba_from_color};
use crate::ui::icons::{self, Icon};
use crate::ui::kit::{self, MEDIUM, REGULAR, size};
use crate::ui::theme;
use eframe::egui::{self, Align, Id, Layout, Margin, Rect, Sense, Ui, UiBuilder, vec2};
use std::collections::HashMap;

const ROW_HEIGHT: f32 = 36.0;
const GAP: f32 = 10.0;
const BUTTON_COLUMN: f32 = 28.0;
/// What the page says when the script draws nothing with a style.
pub const EMPTY_NOTE: &str = "Nothing here has a style to set. Lines, boxes and labels the script draws keep the look it gives them.";

pub fn show(
    ui: &mut Ui,
    rows: &[StyleRow],
    overrides: &HashMap<String, String>,
) -> Option<HashMap<String, String>> {
    let mut next = None;
    let style = StyleOverrides::new(overrides.clone());
    if rows.is_empty() {
        ui.add(
            egui::Label::new(kit::text(
                EMPTY_NOTE,
                size::BODY,
                REGULAR,
                theme::text_secondary(),
            ))
            .wrap(),
        );
        return None;
    }
    kit::card_frame(false)
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (index, row) in rows.iter().enumerate() {
                if index > 0 {
                    let (line, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
                    ui.painter()
                        .rect_filled(line, 0.0, theme::with_alpha(theme::separator(), 0.5));
                }
                if let Some(edited) = row_view(ui, row, &style, overrides) {
                    next = Some(edited);
                }
            }
        });
    if has_per_bar_rows(rows) {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(kit::text(
                    tr!(
                        "Outputs whose color the script sets bar by bar keep it; their swatch sets only the line."
                    ),
                    size::CAPTION + 0.5,
                    REGULAR,
                    theme::text_tertiary(),
                ))
                .wrap(),
            );
        });
    }
    next
}

/// Whether any row's colour is computed by the script, so the footnote is worth showing.
pub fn has_per_bar_rows(rows: &[StyleRow]) -> bool {
    rows.iter()
        .any(|row| row.default_color.is_none() && !is_candle_part(row.kind))
}

/// A candle's body, wick or border, whose colour the chart may leave unsaid.
fn is_candle_part(kind: StyleKind) -> bool {
    matches!(
        kind,
        StyleKind::Candle | StyleKind::CandleWick | StyleKind::CandleBorder
    )
}

fn row_view(
    ui: &mut Ui,
    row: &StyleRow,
    style: &StyleOverrides,
    overrides: &HashMap<String, String>,
) -> Option<HashMap<String, String>> {
    let hidden = style.is_hidden(row.kind, row.output_id);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::hover());
    let id = Id::unique(("style-row", row.id()));
    let mut next = None;

    // Right to left: revert, then the plot-type button and the stroke well; the title takes what
    // is left.
    let has_controls = matches!(row.kind, StyleKind::Plot | StyleKind::Hline);
    // Every row reserves the type button's place so the swatches line up.
    let button_space = style_controls::FULL.button + GAP / 2.0;
    let well_width = style_controls::FULL.swatch.x + button_space;
    let mut right = rect.right() - 12.0;
    let mut slot = |width: f32| {
        let slot = Rect::from_min_max(
            egui::pos2(right - width, rect.top()),
            egui::pos2(right, rect.bottom()),
        );
        right -= width + GAP;
        slot
    };
    let revert_slot = slot(BUTTON_COLUMN);
    let well_slot = slot(well_width);
    let title_right = right + GAP - 8.0;

    // The checkbox (is the output drawn) and the title.
    let box_slot = Rect::from_center_size(
        egui::pos2(rect.left() + 12.0 + 9.0, rect.center().y),
        vec2(18.0, 18.0),
    );
    ui.scope_builder(UiBuilder::new().max_rect(box_slot), |ui| {
        let mut shown = !hidden;
        if kit::checkbox(ui, &mut shown)
            .on_hover_text(if hidden { "Show" } else { "Hide" })
            .changed()
        {
            next = Some(StyleOverrides::setting(
                overrides.clone(),
                row.kind,
                row.output_id,
                StyleAttribute::Visible,
                (!shown).then(|| "false".to_owned()),
            ));
        }
    });
    let title = kit::galley(
        ui,
        &row.title,
        size::SUBHEADLINE + 1.0,
        MEDIUM,
        if hidden {
            theme::text_tertiary()
        } else {
            theme::text_primary()
        },
        (title_right - (rect.left() + 12.0 + 18.0 + 10.0)).max(40.0),
    );
    ui.painter().galley(
        egui::pos2(
            rect.left() + 12.0 + 18.0 + 10.0,
            rect.center().y - title.size().y / 2.0,
        ),
        title,
        theme::text_primary(),
    );

    let place = |ui: &mut Ui, slot: Rect, layout: Layout, add: &mut dyn FnMut(&mut Ui)| {
        ui.scope_builder(UiBuilder::new().max_rect(slot).layout(layout), |ui| add(ui));
    };

    if has_controls {
        place(
            ui,
            well_slot,
            Layout::right_to_left(Align::Center),
            &mut |ui| {
                ui.add_enabled_ui(!hidden, |ui| {
                    ui.spacing_mut().item_spacing.x = GAP / 2.0;
                    if !style_controls::has_type_button(row) {
                        ui.add_space(button_space);
                    }
                    let edit = style_controls::controls(
                        ui,
                        row,
                        style,
                        overrides,
                        style_controls::ColorSource::Row,
                        id,
                        style_controls::FULL,
                    );
                    if edit.style.is_some() {
                        next = edit.style;
                    }
                });
            },
        );
    } else if let Some(default_color) = row.default_color {
        let current = style
            .color(row.kind, row.output_id)
            .unwrap_or(default_color);
        place(
            ui,
            well_slot,
            Layout::right_to_left(Align::Center),
            &mut |ui| {
                ui.add_enabled_ui(!hidden, |ui| {
                    ui.add_space(button_space);
                    let picked = kit::color_well(
                        ui,
                        vec2(style_controls::FULL.swatch.x - 6.0, 22.0),
                        &tr!("{output} color", output = row.title),
                        color_from_rgba(current),
                        egui::color_picker::Alpha::OnlyBlend,
                    );
                    if let Some(color) = picked {
                        let rgba = rgba_from_color(color);
                        next = Some(StyleOverrides::setting(
                            overrides.clone(),
                            row.kind,
                            row.output_id,
                            StyleAttribute::Color,
                            (rgba != default_color).then(|| StyleOverrides::hex(rgba)),
                        ));
                    }
                });
            },
        );
    }

    if style.has_changes(row) {
        let label = tr!("Revert {output} to the script's style", output = row.title);
        place(
            ui,
            revert_slot,
            Layout::centered_and_justified(egui::Direction::LeftToRight),
            &mut |ui| {
                if icons::button(ui, Icon::Undo, 16.0, theme::text_secondary(), &label).clicked() {
                    next = Some(StyleOverrides::cleared(overrides.clone(), row));
                }
            },
        );
    }
    next
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pine::outputs::LineStyle;
    use crate::pine::outputs::plot_kind::PlotKind;

    fn row(kind: StyleKind, color: Option<u32>, width: Option<usize>) -> StyleRow {
        StyleRow {
            kind,
            output_id: 0,
            title: "Plot 1".into(),
            default_color: color,
            default_width: width,
            ..StyleRow::default()
        }
    }

    #[test]
    fn the_footnote_shows_only_for_outputs_the_script_colours_per_bar() {
        assert!(!has_per_bar_rows(&[row(StyleKind::Plot, Some(1), Some(2))]));
        assert!(has_per_bar_rows(&[row(StyleKind::Plot, None, Some(2))]));
        assert!(!has_per_bar_rows(&[row(StyleKind::Candle, None, None)]));
    }

    fn plot_row() -> StyleRow {
        StyleRow {
            default_kind: Some(PlotKind::Line),
            default_line_style: Some(LineStyle::Solid),
            default_price_line: Some(false),
            default_join: Some(false),
            ..row(StyleKind::Plot, Some(0xff00_00ff), Some(2))
        }
    }

    #[test]
    fn the_page_draws_rows_with_and_without_overrides() {
        let rows = [
            plot_row(),
            StyleRow {
                kind: StyleKind::Hline,
                output_id: 1,
                default_kind: None,
                ..plot_row()
            },
            StyleRow {
                output_id: 2,
                ..row(StyleKind::Plot, None, Some(1))
            },
            row(StyleKind::Fill, Some(0x1122_3344), None),
            row(StyleKind::Fill, None, None),
        ];
        let mut overrides = HashMap::new();
        overrides.insert("plot.0.visible".to_owned(), "false".to_owned());
        overrides.insert("plot.0.plotstyle".to_owned(), "columns".to_owned());
        let ctx = egui::Context::default();
        for overrides in [HashMap::new(), overrides] {
            for _ in 0..2 {
                let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                    assert!(show(ui, &rows, &overrides).is_none(), "nothing clicked");
                });
                output.textures_delta.clear();
            }
        }
    }

    #[test]
    fn the_empty_page_explains_why() {
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            assert!(show(ui, &[], &HashMap::new()).is_none());
        });
        output.textures_delta.clear();
        let painted = format!("{:?}", output.shapes);
        assert!(
            painted.contains("Nothing here has a style to set"),
            "{painted}"
        );
    }

    #[test]
    fn an_hline_row_has_no_type_button() {
        assert!(style_controls::has_type_button(&plot_row()));
        let hline = StyleRow {
            kind: StyleKind::Hline,
            ..plot_row()
        };
        assert!(!style_controls::has_type_button(&hline));
    }

    #[test]
    fn clicking_the_type_button_opens_the_menu() {
        use crate::ui::render_tests::Screen;
        let rows = [plot_row()];
        let mut screen = Screen::new(vec2(480.0, 200.0));
        let button = std::cell::Cell::new(egui::Pos2::ZERO);
        let frame = |screen: &mut Screen, events: Vec<egui::Event>| {
            screen.run(events, |ui| {
                let top = ui.max_rect().top();
                let right = ui.max_rect().right();
                let _ = show(ui, &rows, &HashMap::new());
                // Row slots from the right: 12 margin, revert 28 + gap 10, then the button.
                button.set(egui::pos2(
                    right - 12.0 - 38.0 - 14.0,
                    top + ROW_HEIGHT / 2.0,
                ));
            });
        };
        for _ in 0..2 {
            frame(&mut screen, Vec::new());
        }
        let at = button.get();
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut screen, vec![egui::Event::PointerMoved(at)]);
        frame(&mut screen, vec![press(true)]);
        frame(&mut screen, vec![press(false)]);
        for _ in 0..3 {
            frame(&mut screen, Vec::new());
        }
        assert!(egui::Popup::is_any_open(&screen.ctx));
    }
}
