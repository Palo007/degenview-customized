//! The pieces every page is built from: its captions, check rows, colour wells and the rows that
//! put a control beside its label.

use crate::model::chart::kind::{LineDash, Rgba};
use crate::ui::{chart::series, kit, theme};
use eframe::egui::{Color32, Ui, color_picker::Alpha, vec2};

/// The captions of one page: `kit::prop_section` adds the gap above all but the first.
pub(super) struct Page {
    titled: bool,
}

impl Page {
    /// `titled` is whether [`Page::section`] prints anything.
    pub(super) fn new(titled: bool) -> Self {
        Self { titled }
    }

    /// A heading, when the page has more than one group.
    pub(super) fn section(&mut self, ui: &mut Ui, title: &str, subtitle: Option<&str>) {
        if self.titled {
            self.titled_section(ui, title, subtitle);
        }
    }

    /// A heading whatever the page.
    pub(super) fn titled_section(&mut self, ui: &mut Ui, title: &str, subtitle: Option<&str>) {
        kit::prop_section(ui, title);
        if let Some(subtitle) = subtitle {
            ui.label(kit::text(
                subtitle,
                kit::size::SUBHEADLINE,
                kit::REGULAR,
                theme::text_secondary(),
            ));
            ui.add_space(4.0);
        }
    }
}

/// A check row; an empty `hint` is no tip at all.
pub(super) fn toggle_row(ui: &mut Ui, title: &str, hint: &str, value: &mut bool) {
    let hint = Some(hint).filter(|hint| !hint.is_empty());
    ui.add_space(5.0);
    kit::check_row(ui, title, value, hint);
    ui.add_space(5.0);
}

/// A check row with a colour well after its label: a fill or a border that can be switched off.
pub(super) fn color_check_row(
    ui: &mut Ui,
    title: &str,
    color_title: &str,
    color: &mut Rgba,
    enabled: &mut bool,
) {
    ui.add_space(5.0);
    ui.horizontal(|ui| {
        kit::check_row(ui, title, enabled, None);
        ui.add_space(8.0);
        color_well(ui, color_title, color);
    });
    ui.add_space(5.0);
}

/// A label with a menu picker beside it, for a choice among `options`.
pub(super) fn pick_row<T: Copy + PartialEq>(
    ui: &mut Ui,
    title: &str,
    tip: Option<&str>,
    options: &[(T, &str)],
    value: &mut T,
) {
    let labels: Vec<String> = options
        .iter()
        .map(|(_, label)| (*label).to_owned())
        .collect();
    let selected = options
        .iter()
        .position(|(option, _)| option == value)
        .unwrap_or(0);
    if let Some(index) = kit::prop_row(ui, title, tip, |ui| {
        kit::menu_picker(ui, 140.0, &labels, selected, true)
    }) {
        *value = options[index].0;
    }
}

fn paint_color(color: Rgba) -> Color32 {
    series::color(color)
}

pub(super) fn color_well(ui: &mut Ui, title: &str, color: &mut Rgba) {
    if let Some(picked) = kit::color_well(
        ui,
        vec2(28.0, 28.0),
        title,
        paint_color(*color),
        Alpha::OnlyBlend,
    ) {
        *color = picked.to_srgba_unmultiplied();
    }
}

pub(super) fn color_card(ui: &mut Ui, title: &str, hint: Option<&str>, color: &mut Rgba) {
    kit::prop_row(ui, title, hint, |ui| color_well(ui, title, color));
}

/// Applies what a stroke well changed to the colour, width and dash it was showing.
pub(super) fn apply_stroke_edits(
    edits: &[kit::StrokeEdit],
    color: &mut Rgba,
    width: Option<&mut f32>,
    dash: Option<&mut LineDash>,
) {
    let (mut width, mut dash) = (width, dash);
    for edit in edits {
        match edit {
            kit::StrokeEdit::Color(picked) => *color = picked.to_srgba_unmultiplied(),
            kit::StrokeEdit::Width(picked) => {
                if let Some(width) = width.as_deref_mut() {
                    *width = *picked;
                }
            }
            kit::StrokeEdit::Dash(picked) => {
                if let Some(dash) = dash.as_deref_mut() {
                    *dash = *picked;
                }
            }
        }
    }
}

/// The colour, thickness and line style of one line in one swatch: its popup holds all three.
/// `None` for the width or dash leaves that row out.
pub(super) fn stroke_well(
    ui: &mut Ui,
    title: &str,
    color: &mut Rgba,
    width: Option<&mut f32>,
    dash: Option<&mut LineDash>,
) {
    let look = kit::StrokeLook {
        color: Some(paint_color(*color)),
        width: width.as_deref().copied(),
        dash: dash.as_deref().copied(),
    };
    let edits = kit::stroke_well(ui, vec2(56.0, 28.0), title, &look, Alpha::OnlyBlend);
    apply_stroke_edits(&edits, color, width, dash);
}

/// A card with a [`stroke_well`] for a line.
pub(super) fn stroke_card(
    ui: &mut Ui,
    title: &str,
    color: &mut Rgba,
    width: Option<&mut f32>,
    dash: Option<&mut LineDash>,
) {
    kit::prop_row(ui, title, None, |ui| {
        stroke_well(ui, title, color, width, dash)
    });
}

/// A check row with a [`stroke_well`] after its label: a border or a middle line that can be
/// switched off.
pub(super) fn stroke_check_row(
    ui: &mut Ui,
    title: &str,
    color_title: &str,
    enabled: &mut bool,
    color: &mut Rgba,
    width: Option<&mut f32>,
    dash: Option<&mut LineDash>,
) {
    ui.add_space(5.0);
    ui.horizontal(|ui| {
        kit::check_row(ui, title, enabled, None);
        ui.add_space(8.0);
        stroke_well(ui, color_title, color, width, dash);
    });
    ui.add_space(5.0);
}

/// A colour card with the line's style beside the colour.
pub(super) fn color_dash_card(ui: &mut Ui, title: &str, color: &mut Rgba, dash: &mut LineDash) {
    kit::prop_row(ui, title, None, |ui| {
        color_well(ui, title, color);
        ui.add_space(8.0);
        let selected = LineDash::ALL.iter().position(|d| d == dash).unwrap_or(0);
        let labels: Vec<String> = LineDash::ALL.iter().map(|d| d.label().to_owned()).collect();
        if let Some(index) = kit::menu_picker(ui, 100.0, &labels, selected, true) {
            *dash = LineDash::ALL[index];
        }
    });
}

pub(super) fn dash_card(ui: &mut Ui, title: &str, dash: &mut LineDash) {
    let options: Vec<(LineDash, &str)> = LineDash::ALL
        .iter()
        .map(|option| (*option, option.label()))
        .collect();
    pick_row(ui, title, None, &options, dash);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thickness_chip_sets_the_width_and_leaves_the_rest() {
        let (mut color, mut width, mut dash) = ([1, 2, 3, 255], 1.0_f32, LineDash::Solid);
        apply_stroke_edits(
            &[kit::StrokeEdit::Width(3.0)],
            &mut color,
            Some(&mut width),
            Some(&mut dash),
        );
        assert_eq!((color, width, dash), ([1, 2, 3, 255], 3.0, LineDash::Solid));
        apply_stroke_edits(
            &[
                kit::StrokeEdit::Dash(LineDash::Dotted),
                kit::StrokeEdit::Color(Color32::from_rgb(9, 8, 7)),
            ],
            &mut color,
            Some(&mut width),
            Some(&mut dash),
        );
        assert_eq!(
            (color, width, dash),
            ([9, 8, 7, 255], 3.0, LineDash::Dotted)
        );
    }

    #[test]
    fn a_width_outside_the_chips_stays_until_a_chip_is_picked() {
        let (mut color, mut width) = ([1, 2, 3, 255], 8.0_f32);
        apply_stroke_edits(&[], &mut color, Some(&mut width), None);
        assert_eq!(width, 8.0);
        // A well with no Thickness row cannot change the width.
        apply_stroke_edits(&[kit::StrokeEdit::Width(2.0)], &mut color, None, None);
        assert_eq!(width, 8.0);
    }
}
