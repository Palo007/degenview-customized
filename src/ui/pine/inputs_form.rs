//! A script's inputs as TradingView lays them out: sections by group, a row per input, inputs
//! sharing an `inline` id side by side, the (i) at the end of a line.

use super::style_controls::{self, ColorSource};
use crate::pine::compiler::program::{InputDefinition, InputSchema, InputValue};
use crate::pine::inputs::color_links::ColorLink;
use crate::pine::inputs::layout::{self, Line};
use crate::pine::inputs::values::{InputEdit, InputValues};
use crate::pine::outputs::style_overrides::{StyleAttribute, StyleOverrides, StyleRow};
use crate::pine_studio::inputs::{control, rgba_from_color};
use crate::ui::kit;
use crate::ui::theme;
use eframe::egui::{self, Align, Id, Layout, Ui, vec2};
use std::collections::HashMap;

/// The style rows a colour input colours, and the overrides they have now. With them, a colour
/// input that colours a plot shows that plot's stroke controls beside its swatch.
pub struct Linked<'a> {
    pub rows: &'a [StyleRow],
    pub links: &'a [ColorLink],
    pub style: &'a HashMap<String, String>,
}

/// What the form changed this frame.
#[derive(Debug, Default, PartialEq)]
pub struct FormEdits {
    pub inputs: Vec<InputEdit>,
    /// The next style overrides, when a linked input's controls changed them.
    pub style: Option<HashMap<String, String>>,
}

/// The form for `schema` holding `values` (an input with no entry holds its default). Returns
/// the edits made this frame; the caller applies them.
pub fn show(ui: &mut Ui, schema: &InputSchema, values: &InputValues) -> Vec<InputEdit> {
    let style = HashMap::new();
    let linked = Linked {
        rows: &[],
        links: &[],
        style: &style,
    };
    show_linked(ui, schema, values, &linked).inputs
}

/// [`show`], with the stroke controls of the plots that colour inputs.
pub fn show_linked(
    ui: &mut Ui,
    schema: &InputSchema,
    values: &InputValues,
    linked: &Linked<'_>,
) -> FormEdits {
    let mut out = FormEdits::default();
    for section in layout::sections(schema) {
        if let Some(title) = section.title {
            kit::prop_section(ui, title);
        }
        for line in &section.lines {
            show_line(ui, schema, values, linked, line, &mut out);
        }
    }
    out
}

fn current<'a>(input: &'a InputDefinition, values: &'a InputValues) -> &'a InputValue {
    values.get(&input.id).unwrap_or(&input.default_value)
}

fn set(out: &mut FormEdits, input: &InputDefinition, value: Option<InputValue>) {
    if let Some(value) = value {
        out.inputs.push(InputEdit::Set(input.id.clone(), value));
    }
}

/// The rows a colour input colours.
fn linked_rows<'a>(input: &InputDefinition, linked: &Linked<'a>) -> Vec<&'a StyleRow> {
    let mut rows: Vec<&StyleRow> = Vec::new();
    for link in linked.links.iter().filter(|link| link.input == input.id) {
        let found = linked
            .rows
            .iter()
            .find(|row| row.kind == link.kind && row.output_id == link.output_id);
        if let Some(row) = found
            && !rows.iter().any(|seen| seen.id() == row.id())
        {
            rows.push(row);
        }
    }
    rows
}

/// The overrides after an edit of a linked input: the attribute changes go to every row it
/// colours, and a new colour clears their own colour override so the pick shows (D8).
pub fn apply_linked(
    style: HashMap<String, String>,
    rows: &[&StyleRow],
    edit: &style_controls::ControlsEdit,
) -> HashMap<String, String> {
    let mut next = style;
    for row in rows {
        next = style_controls::apply_changes(next, row, &edit.changes);
        if edit.input_color.is_some() {
            next =
                StyleOverrides::setting(next, row.kind, row.output_id, StyleAttribute::Color, None);
        }
    }
    next
}

/// Draws the stroke controls of a colour input that colours plots. False when `value` is not
/// such an input (the caller draws the plain swatch).
fn linked_control(
    ui: &mut Ui,
    input: &InputDefinition,
    value: &InputValue,
    linked: &Linked<'_>,
    out: &mut FormEdits,
    sizes: style_controls::Sizes,
) -> bool {
    let InputValue::Color(rgba) = value else {
        return false;
    };
    let rows = linked_rows(input, linked);
    let Some(first) = rows.first() else {
        return false;
    };
    let style = out.style.clone().unwrap_or_else(|| linked.style.clone());
    let overrides = StyleOverrides::new(style.clone());
    let button = if style_controls::has_type_button(first) {
        sizes.button + 5.0
    } else {
        0.0
    };
    let size = vec2(sizes.swatch.x + button, sizes.swatch.y.max(sizes.button));
    let edit = ui
        .allocate_ui_with_layout(size, Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            style_controls::controls(
                ui,
                first,
                &overrides,
                &style,
                ColorSource::Input(*rgba),
                Id::unique(("linked-input", &input.id)),
                sizes,
            )
        })
        .inner;
    if !edit.changes.is_empty() || edit.input_color.is_some() {
        out.style = Some(apply_linked(style, &rows, &edit));
    }
    if let Some(color) = edit.input_color {
        let value = InputValue::Color(rgba_from_color(color));
        out.inputs.push(InputEdit::Set(input.id.clone(), value));
    }
    true
}

fn show_line(
    ui: &mut Ui,
    schema: &InputSchema,
    values: &InputValues,
    linked: &Linked<'_>,
    line: &Line<'_>,
    out: &mut FormEdits,
) {
    if let [input] = line.inputs.as_slice() {
        let title = input.title.clone().unwrap_or_else(|| input.id.clone());
        let value = current(input, values);
        let active = schema.is_active(input, values);
        kit::dimmed(ui, active, |ui| {
            if let InputValue::Bool(on) = value {
                let mut on = *on;
                let changed = kit::check_row(ui, &title, &mut on, line.tooltip);
                set(out, input, changed.then_some(InputValue::Bool(on)));
            } else {
                let edit = kit::prop_row(ui, &title, line.tooltip, |ui| {
                    if linked_control(ui, input, value, linked, out, style_controls::FULL) {
                        None
                    } else {
                        control(ui, input, &title, value)
                    }
                });
                set(out, input, edit);
            }
        });
        return;
    }
    kit::inline_line(ui, |ui| {
        for input in &line.inputs {
            let title = input.title.clone().unwrap_or_default();
            let value = current(input, values);
            let active = schema.is_active(input, values);
            kit::dimmed(ui, active, |ui| match value {
                InputValue::Bool(on) => {
                    let mut on = *on;
                    let changed = kit::check_row(ui, &title, &mut on, None);
                    set(out, input, changed.then_some(InputValue::Bool(on)));
                }
                // A swatch with no title is the bare well.
                InputValue::Color(_) if title.is_empty() => {
                    if !linked_control(ui, input, value, linked, out, style_controls::COMPACT) {
                        set(out, input, control(ui, input, &title, value));
                    }
                }
                _ => {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if !title.is_empty() {
                            ui.label(egui::RichText::new(&title).color(theme::text_primary()));
                        }
                        if !linked_control(ui, input, value, linked, out, style_controls::COMPACT) {
                            set(out, input, control(ui, input, &title, value));
                        }
                    });
                }
            });
        }
        if let Some(tip) = line.tooltip {
            kit::info_tip(ui, tip);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pine::compiler::program::InputControl;
    use crate::pine::outputs::LineStyle;
    use crate::pine::outputs::plot_kind::PlotKind;
    use crate::pine::outputs::style_overrides::StyleKind;
    use crate::pine::syntax::token::ValueType;
    use crate::ui::render_tests::{Screen, gallery_dir};
    use eframe::egui::vec2;

    fn def(
        id: &str,
        title: &str,
        kind: ValueType,
        default: InputValue,
        inline: Option<&str>,
        tip: Option<&str>,
    ) -> InputDefinition {
        InputDefinition {
            id: id.into(),
            kind,
            control: InputControl::Standard,
            default_value: default,
            title: Some(title.into()),
            tooltip: tip.map(str::to_owned),
            group: Some("CHART OPTIONS TOP".into()),
            inline: inline.map(str::to_owned),
            confirm: false,
            min_value: None,
            max_value: None,
            step: None,
            options: None,
            option_titles: None,
            display: crate::pine::outputs::DISPLAY_ALL,
            active: None,
        }
    }

    fn schema() -> InputSchema {
        InputSchema {
            inputs: vec![
                def(
                    "a1",
                    "Show",
                    ValueType::Bool,
                    InputValue::Bool(true),
                    Some("a"),
                    None,
                ),
                def(
                    "a2",
                    "Length",
                    ValueType::Int,
                    InputValue::Int(14),
                    Some("a"),
                    None,
                ),
                def(
                    "b1",
                    "Fast",
                    ValueType::Bool,
                    InputValue::Bool(false),
                    Some("b"),
                    None,
                ),
                def(
                    "b2",
                    "Slow",
                    ValueType::Bool,
                    InputValue::Bool(true),
                    Some("b"),
                    None,
                ),
                def(
                    "b3",
                    "Label",
                    ValueType::String,
                    InputValue::String("x".into()),
                    Some("b"),
                    Some("Shown on the last bar"),
                ),
                def(
                    "c",
                    "Colour",
                    ValueType::Int,
                    InputValue::Int(3),
                    None,
                    None,
                ),
            ],
        }
    }

    #[test]
    fn the_first_section_lays_out_as_the_screenshot() {
        let schema = schema();
        let sections = layout::sections(&schema);
        assert_eq!(sections.len(), 1);
        let lines = &sections[0].lines;
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].inputs.len(), 2);
        assert_eq!(lines[1].inputs.len(), 3);
        assert_eq!(lines[1].tooltip, Some("Shown on the last bar"));
        assert_eq!(lines[2].inputs.len(), 1);
    }

    #[test]
    fn an_untouched_form_draws_and_makes_no_edits() {
        let schema = schema();
        let mut screen = Screen::new(vec2(420.0, 300.0));
        let mut edits = Vec::new();
        for _ in 0..3 {
            screen.run(Vec::new(), |ui| {
                theme::sync(ui.ctx());
                edits = show(ui, &schema, &InputValues::new());
            });
        }
        assert!(edits.is_empty());
    }

    #[test]
    fn a_changed_field_becomes_a_set_edit() {
        let input = def(
            "a2",
            "Length",
            ValueType::Int,
            InputValue::Int(14),
            None,
            None,
        );
        let mut edits = Vec::new();
        let mut set = |input: &InputDefinition, value: Option<InputValue>| {
            if let Some(value) = value {
                edits.push(InputEdit::Set(input.id.clone(), value));
            }
        };
        set(&input, Some(InputValue::Int(20)));
        assert_eq!(edits, [InputEdit::Set("a2".into(), InputValue::Int(20))]);
    }

    fn color_schema() -> InputSchema {
        let color = |id: &str, title: &str| {
            def(
                id,
                title,
                ValueType::Color,
                InputValue::Color(0x26A6_9AFF),
                None,
                None,
            )
        };
        InputSchema {
            inputs: vec![color("up", "Up"), color("down", "Down")],
        }
    }

    fn plot_row(id: usize) -> StyleRow {
        StyleRow {
            kind: StyleKind::Plot,
            output_id: id,
            title: format!("Plot {id}"),
            default_color: Some(0x26A6_9AFF),
            default_width: Some(2),
            default_kind: Some(PlotKind::Line),
            default_line_style: Some(LineStyle::Solid),
            default_price_line: Some(false),
            default_join: Some(false),
        }
    }

    fn link(input: &str, id: usize) -> ColorLink {
        ColorLink {
            input: input.into(),
            kind: StyleKind::Plot,
            output_id: id,
        }
    }

    fn frames(schema: &InputSchema, linked: &Linked<'_>) -> FormEdits {
        let mut screen = Screen::new(vec2(460.0, 260.0));
        let mut out = FormEdits::default();
        for _ in 0..3 {
            screen.run(Vec::new(), |ui| {
                theme::sync(ui.ctx());
                out = show_linked(ui, schema, &InputValues::new(), linked);
            });
        }
        out
    }

    #[test]
    fn an_unlinked_colour_input_keeps_a_plain_swatch() {
        let schema = color_schema();
        let style = HashMap::new();
        let rows = [plot_row(5)];
        let linked = Linked {
            rows: &rows,
            links: &[],
            style: &style,
        };
        assert!(linked_rows(&schema.inputs[0], &linked).is_empty());
        assert_eq!(frames(&schema, &linked), FormEdits::default());
    }

    #[test]
    fn a_linked_colour_input_finds_its_rows_and_draws_without_edits() {
        let schema = color_schema();
        let style = HashMap::new();
        let rows = [plot_row(5), plot_row(6)];
        let links = [link("up", 5), link("up", 6), link("up", 9)];
        let linked = Linked {
            rows: &rows,
            links: &links,
            style: &style,
        };
        assert_eq!(linked_rows(&schema.inputs[0], &linked).len(), 2);
        assert!(linked_rows(&schema.inputs[1], &linked).is_empty());
        assert_eq!(frames(&schema, &linked), FormEdits::default());
    }

    #[test]
    fn a_linked_colour_input_edits_its_plots_style() {
        let rows = [plot_row(5), plot_row(6)];
        let refs: Vec<&StyleRow> = rows.iter().collect();
        let (changes, input_color) = style_controls::changes(
            &rows[0],
            &[kit::StrokeEdit::Width(3.0)],
            None,
            ColorSource::Input(0x26A6_9AFF),
        );
        let edit = style_controls::ControlsEdit {
            style: None,
            input_color,
            changes,
        };
        let next = apply_linked(HashMap::new(), &refs, &edit);
        assert_eq!(next["plot.5.width"], "3");
        assert_eq!(next["plot.6.width"], "3");
        assert!(edit.input_color.is_none());
    }

    #[test]
    fn picking_a_linked_colour_clears_the_plots_colour_override() {
        let rows = [plot_row(5)];
        let refs: Vec<&StyleRow> = rows.iter().collect();
        let (changes, input_color) = style_controls::changes(
            &rows[0],
            &[kit::StrokeEdit::Color(egui::Color32::from_rgb(1, 2, 3))],
            None,
            ColorSource::Input(0x26A6_9AFF),
        );
        let edit = style_controls::ControlsEdit {
            style: None,
            input_color,
            changes,
        };
        let before = HashMap::from([
            ("plot.5.color".to_owned(), "FF0000FF".to_owned()),
            ("plot.5.width".to_owned(), "3".to_owned()),
        ]);
        let next = apply_linked(before, &refs, &edit);
        assert!(!next.contains_key("plot.5.color"));
        assert_eq!(next["plot.5.width"], "3");
        assert!(edit.input_color.is_some());
    }

    /// Run by hand with `DEGENVIEW_GALLERY_DIR` set; compare with screenshot 5.
    #[test]
    #[ignore = "writes images for a person to look at"]
    fn gallery_of_the_inputs_form() {
        let Some(_) = gallery_dir() else { return };
        let _restore = theme::RestoreDefaultTheme;
        let mut schema = schema();
        schema.inputs.extend(color_schema().inputs);
        let style = HashMap::new();
        let rows = [plot_row(5)];
        let links = [link("up", 5)];
        let linked = Linked {
            rows: &rows,
            links: &links,
            style: &style,
        };
        for (suffix, app_theme) in [
            ("dark", crate::ui::theme::AppTheme::Dark),
            ("light", crate::ui::theme::AppTheme::Light),
        ] {
            let mut screen = Screen::new(vec2(460.0, 360.0));
            crate::ui::theme::apply(&screen.ctx, app_theme);
            let mut last = None;
            for _ in 0..4 {
                last = Some(screen.run(Vec::new(), |ui| {
                    show_linked(ui, &schema, &InputValues::new(), &linked);
                }));
            }
            screen.save(&format!("inputs-form-{suffix}"), last.expect("a frame"));
        }
    }
}
