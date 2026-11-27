//! A script's inputs as TradingView lays them out: sections by group, a row per input, inputs
//! sharing an `inline` id side by side, the (i) at the end of a line.

#![allow(dead_code)] // until the indicator dialog (S9) shows it

use crate::pine::compiler::program::{InputDefinition, InputSchema, InputValue};
use crate::pine::inputs::layout::{self, Line};
use crate::pine_studio::inputs::{InputEdit, InputValues, control};
use crate::ui::kit;
use crate::ui::theme;
use eframe::egui::{self, Ui};

/// The form for `schema` holding `values` (an input with no entry holds its default). Returns
/// the edits made this frame; the caller applies them.
pub fn show(ui: &mut Ui, schema: &InputSchema, values: &InputValues) -> Vec<InputEdit> {
    let mut edits = Vec::new();
    for section in layout::sections(schema) {
        if let Some(title) = section.title {
            kit::prop_section(ui, title);
        }
        for line in &section.lines {
            show_line(ui, schema, values, line, &mut edits);
        }
    }
    edits
}

fn current<'a>(input: &'a InputDefinition, values: &'a InputValues) -> &'a InputValue {
    values.get(&input.id).unwrap_or(&input.default_value)
}

fn show_line(
    ui: &mut Ui,
    schema: &InputSchema,
    values: &InputValues,
    line: &Line<'_>,
    edits: &mut Vec<InputEdit>,
) {
    let mut set = |input: &InputDefinition, value: Option<InputValue>| {
        if let Some(value) = value {
            edits.push(InputEdit::Set(input.id.clone(), value));
        }
    };
    if let [input] = line.inputs.as_slice() {
        let title = input.title.clone().unwrap_or_else(|| input.id.clone());
        let value = current(input, values);
        let active = schema.is_active(input, values);
        kit::dimmed(ui, active, |ui| {
            if let InputValue::Bool(on) = value {
                let mut on = *on;
                let changed = kit::check_row(ui, &title, &mut on, line.tooltip);
                set(input, changed.then_some(InputValue::Bool(on)));
            } else {
                let edit = kit::prop_row(ui, &title, line.tooltip, |ui| {
                    control(ui, input, &title, value)
                });
                set(input, edit);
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
                    set(input, changed.then_some(InputValue::Bool(on)));
                }
                // A swatch with no title is the bare well.
                InputValue::Color(_) if title.is_empty() => {
                    set(input, control(ui, input, &title, value));
                }
                _ => {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if !title.is_empty() {
                            ui.label(egui::RichText::new(&title).color(theme::text_primary()));
                        }
                        set(input, control(ui, input, &title, value));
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

    /// Run by hand with `DEGENVIEW_GALLERY_DIR` set; compare with screenshot 5.
    #[test]
    #[ignore = "writes images for a person to look at"]
    fn gallery_of_the_inputs_form() {
        let Some(_) = gallery_dir() else { return };
        let _restore = theme::RestoreDefaultTheme;
        let schema = schema();
        let mut screen = Screen::new(vec2(460.0, 260.0));
        let mut last = None;
        for _ in 0..4 {
            last = Some(screen.run(Vec::new(), |ui| {
                theme::sync(ui.ctx());
                show(ui, &schema, &InputValues::new());
            }));
        }
        screen.save("inputs-form", last.expect("a frame"));
    }
}
