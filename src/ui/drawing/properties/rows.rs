//! The pieces every page is built from: its captions, check rows, colour wells and the rows that
//! put a control beside its label.

use crate::model::chart::kind::{LineDash, Rgba};
use crate::ui::icons::Icon;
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

/// A check row; an empty `hint` is no tip at all. The icon is ignored: rows carry none.
pub(super) fn toggle_row(ui: &mut Ui, _icon: Icon, title: &str, hint: &str, value: &mut bool) {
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

pub(super) fn color_card(
    ui: &mut Ui,
    _icon: Icon,
    title: &str,
    hint: Option<&str>,
    color: &mut Rgba,
) {
    kit::prop_row(ui, title, hint, |ui| color_well(ui, title, color));
}

/// A colour card with the line's style beside the colour.
pub(super) fn color_dash_card(
    ui: &mut Ui,
    _icon: Icon,
    title: &str,
    color: &mut Rgba,
    dash: &mut LineDash,
) {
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
