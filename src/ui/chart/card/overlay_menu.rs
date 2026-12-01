//! The menu of a compared market: the one a right-click on its row on the overlay card opens, and
//! the one a right-click on its line (on the plot or in its pane) opens at the pointer.
//!
//! Both show the same rows, so both are measured by `menu_labels`: the menu is as wide as its
//! longest row and never padded to a guess.

use super::ChartCard;
use crate::model::overlay::{
    AxisSide, Move, OverlayCommand, OverlayId, OverlayList, OverlayPlacement, OverlayScale,
    OverlayStyle, ScaleChoice,
};
use crate::ui::chart::indicator_strip::{self, Action};
use crate::ui::icons::Icon;
use crate::ui::kit;
use eframe::egui::{self, Pos2, Rect, Ui};

/// What the menu needs to know about one compared market.
pub(super) struct Facts {
    pub id: OverlayId,
    pub visible: bool,
    pub scale: OverlayScale,
    pub style: OverlayStyle,
    pub placement: OverlayPlacement,
    pub axis_side: AxisSide,
    /// First or last in the visual order, which decides what "Bring forward" and the like can do.
    pub first: bool,
    pub last: bool,
    /// The other markets on a scale of their own in the chart's pane, to share a scale with.
    pub others: Vec<(OverlayId, String)>,
}

impl Facts {
    /// The facts of `id` in `list`; `None` when it is not on the chart.
    pub(super) fn of(list: &OverlayList, id: OverlayId) -> Option<Self> {
        let overlay = list.get(id)?;
        let position = list.position(id)?;
        let others = list
            .iter()
            .filter(|other| other.id != id)
            .filter_map(|other| match other.scale {
                OverlayScale::Own(group) if group == other.id && !other.in_pane() => {
                    Some((other.id, other.name()))
                }
                _ => None,
            })
            .collect();
        Some(Self {
            id,
            visible: overlay.visible,
            scale: overlay.scale,
            style: overlay.style,
            placement: overlay.placement,
            axis_side: overlay.axis_side,
            first: position == 0,
            last: position + 1 == list.len(),
            others,
        })
    }

    /// Whether the axis side means something: the market is on a scale of its own on the chart's
    /// plot. On the chart's scale it has no axis of its own, and in a pane the axis is the pane's.
    pub(super) fn axis_enabled(&self) -> bool {
        self.placement == OverlayPlacement::SamePane && matches!(self.scale, OverlayScale::Own(_))
    }
}

/// The style rows: label, what it sends and whether it is the current one.
pub(super) fn style_rows(facts: &Facts) -> Vec<(&'static str, OverlayCommand, bool)> {
    OverlayStyle::ALL
        .map(|style| {
            (
                style.label(),
                OverlayCommand::SetStyle(facts.id, style),
                facts.style == style,
            )
        })
        .to_vec()
}

/// The pane rows.
pub(super) fn placement_rows(facts: &Facts) -> Vec<(&'static str, OverlayCommand, bool)> {
    OverlayPlacement::ALL
        .map(|placement| {
            (
                placement.label(),
                OverlayCommand::SetPlacement(facts.id, placement),
                facts.placement == placement,
            )
        })
        .to_vec()
}

/// The axis rows.
pub(super) fn axis_rows(facts: &Facts) -> Vec<(&'static str, OverlayCommand, bool)> {
    AxisSide::ALL
        .map(|side| {
            (
                side.label(),
                OverlayCommand::SetAxisSide(facts.id, side),
                facts.axis_side == side,
            )
        })
        .to_vec()
}

/// Every label the menu can show, for measuring it: the menu is as wide as its longest row.
pub(super) fn menu_labels(visible: bool, others: &[(OverlayId, String)]) -> Vec<String> {
    let mut labels: Vec<String> = [if visible { "Hide" } else { "Show" }, "Settings…"]
        .into_iter()
        .chain(OverlayStyle::ALL.map(OverlayStyle::label))
        .chain(OverlayPlacement::ALL.map(OverlayPlacement::label))
        .chain(AxisSide::ALL.map(AxisSide::label))
        .chain([
            "Chart's scale",
            "Its own scale",
            "Bring to front",
            "Bring forward",
            "Send backward",
            "Send to back",
            "Remove",
        ])
        .map(str::to_owned)
        .collect();
    labels.extend(others.iter().map(|(_, name)| format!("Scale of {name}")));
    labels
}

/// The rows' texts as `fitted_context_menu` and `fitted_menu` want them.
pub(super) fn labels_of(facts: &Facts) -> Vec<String> {
    menu_labels(facts.visible, &facts.others)
}

/// The rows of the menu: show or hide, settings, style, pane, axis, scale, the place in the drawing
/// order, and remove. `row` is where the settings popover points.
pub(super) fn menu_body(ui: &mut Ui, facts: &Facts, row: Rect) -> Option<Action> {
    let id = facts.id;
    let mut action = None;
    ui.spacing_mut().item_spacing.y = 0.0;
    let (icon, label) = if facts.visible {
        (Icon::EyeSlash, "Hide")
    } else {
        (Icon::Eye, "Show")
    };
    if kit::menu_item(ui, icon, label, true, false) {
        action = Some(Action::Overlay(OverlayCommand::SetVisible(
            id,
            !facts.visible,
        )));
        ui.close();
    }
    if kit::menu_item(ui, Icon::Sliders, "Settings…", true, false) {
        action = Some(Action::ConfigureOverlay(id, row));
        ui.close();
    }
    let mut send = |ui: &mut Ui, command: OverlayCommand| {
        action = Some(Action::Overlay(command));
        ui.close();
    };
    for (heading, rows, enabled) in [
        ("Style", style_rows(facts), true),
        ("Pane", placement_rows(facts), true),
        ("Axis", axis_rows(facts), facts.axis_enabled()),
    ] {
        kit::menu_separator(ui);
        indicator_strip::menu_heading(ui, heading);
        for (label, command, marked) in rows {
            let clicked = ui
                .add_enabled_ui(enabled, |ui| {
                    kit::menu_item_marked(ui, Icon::Check, label, marked && enabled)
                })
                .inner;
            if clicked {
                if marked {
                    ui.close();
                } else {
                    send(ui, command);
                }
            }
        }
    }
    kit::menu_separator(ui);
    indicator_strip::menu_heading(ui, "Scale");
    let own = facts.scale == OverlayScale::Own(id);
    let shared = matches!(facts.scale, OverlayScale::Own(group) if group != id);
    if kit::menu_item_marked(
        ui,
        Icon::Check,
        "Chart's scale",
        facts.scale == OverlayScale::Main,
    ) {
        send(ui, OverlayCommand::SetScale(id, ScaleChoice::Main));
    }
    if kit::menu_item_marked(ui, Icon::Check, "Its own scale", own) {
        send(ui, OverlayCommand::SetScale(id, ScaleChoice::Own));
    }
    for (other, name) in &facts.others {
        let marked = shared && facts.scale == OverlayScale::Own(*other);
        if kit::menu_item_marked(ui, Icon::Check, &format!("Scale of {name}"), marked) {
            send(
                ui,
                OverlayCommand::SetScale(id, ScaleChoice::SharedWith(*other)),
            );
        }
    }
    kit::menu_separator(ui);
    indicator_strip::menu_heading(ui, "Visual order");
    for (label, to, enabled) in [
        ("Bring to front", Move::ToFront, !facts.last),
        ("Bring forward", Move::Forward, !facts.last),
        ("Send backward", Move::Backward, !facts.first),
        ("Send to back", Move::ToBack, !facts.first),
    ] {
        if kit::menu_item(ui, Icon::ArrowUp, label, enabled, false) {
            send(ui, OverlayCommand::Move(id, to));
        }
    }
    kit::menu_separator(ui);
    if kit::menu_item(ui, Icon::Trash, "Remove", true, true) {
        send(ui, OverlayCommand::Remove(id));
    }
    action
}

impl ChartCard {
    /// Opens the menu of a compared market at `at` (a right-click on its line).
    pub(super) fn open_overlay_menu(&mut self, id: OverlayId, at: Pos2) {
        self.overlay.menu = Some((id, at));
    }

    /// Whether the menu of a compared market is open, for tests.
    #[cfg(test)]
    pub fn overlay_menu_open(&self) -> Option<OverlayId> {
        self.overlay.menu.map(|(id, _)| id)
    }

    /// Draws the menu a right-click on a compared line opened, and answers its rows. It goes when
    /// a row is chosen, a click lands outside it or the market leaves the chart.
    pub(super) fn show_overlay_menu(&mut self, ui: &Ui) -> Option<Action> {
        let (id, at) = self.overlay.menu?;
        let Some(facts) = Facts::of(self.overlay_list(), id) else {
            self.overlay.menu = None;
            return None;
        };
        let labels = labels_of(&facts);
        let rows: Vec<(&str, Option<&str>)> =
            labels.iter().map(|label| (label.as_str(), None)).collect();
        let width = kit::menu_width_for_rows(ui, &rows, 0.0);
        let mut open = true;
        let anchor = Rect::from_center_size(at, egui::Vec2::splat(1.0));
        let shown = egui::Popup::new(
            egui::Id::new(("overlay_menu", id)),
            ui.ctx().clone(),
            at,
            ui.layer_id(),
        )
        .kind(egui::PopupKind::Menu)
        .frame(kit::menu_frame())
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .open_bool(&mut open)
        .width(width)
        .show(|ui| {
            kit::menu_scope(ui, 0.0);
            ui.set_width(width - kit::MENU_FRAME_MARGIN);
            menu_body(ui, &facts, anchor)
        });
        let chosen = shown.and_then(|shown| shown.inner);
        if !open || chosen.is_some() {
            self.overlay.menu = None;
        }
        chosen
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::overlay::{OverlayList, OverlayScale};

    fn facts(placement: OverlayPlacement, scale: OverlayScale) -> Facts {
        Facts {
            id: OverlayId(3),
            visible: true,
            scale,
            style: OverlayStyle::Line,
            placement,
            axis_side: AxisSide::Right,
            first: true,
            last: true,
            others: Vec::new(),
        }
    }

    #[test]
    fn the_menu_is_as_wide_as_its_longest_row() {
        let ctx = egui::Context::default();
        crate::ui::theme::install_offscreen(&ctx);
        let width = |others: &[(OverlayId, String)]| {
            let labels = menu_labels(true, others);
            let rows: Vec<(&str, Option<&str>)> =
                labels.iter().map(|l| (l.as_str(), None)).collect();
            let mut width = 0.0;
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                width = kit::menu_width_for_rows(ui, &rows, 0.0);
            });
            output.textures_delta.clear();
            width
        };
        let long = [(
            OverlayId(9),
            "A very long decentralised pair name / WETH".to_owned(),
        )];
        assert!(
            menu_labels(true, &long)
                .iter()
                .any(|l| l.starts_with("Scale of A very long"))
        );
        assert!(
            width(&long) > width(&[]) + 40.0,
            "a long row widens the menu"
        );
        assert!(
            width(&[]) < 180.0 + 24.0,
            "and a short one is not padded to a guess"
        );
        assert!(menu_labels(true, &[]).contains(&"Hide".to_owned()));
        assert!(menu_labels(false, &[]).contains(&"Show".to_owned()));
        for label in [
            "Line",
            "Area",
            "Candles",
            "Same pane",
            "New pane",
            "Left",
            "Right",
        ] {
            assert!(
                menu_labels(true, &[]).contains(&label.to_owned()),
                "{label} is measured"
            );
        }
    }

    #[test]
    fn style_pane_and_axis_rows_send_their_commands() {
        let facts = facts(OverlayPlacement::SamePane, OverlayScale::Own(OverlayId(3)));
        let id = OverlayId(3);
        assert_eq!(
            style_rows(&facts),
            vec![
                (
                    "Line",
                    OverlayCommand::SetStyle(id, OverlayStyle::Line),
                    true
                ),
                (
                    "Area",
                    OverlayCommand::SetStyle(id, OverlayStyle::Area),
                    false
                ),
                (
                    "Candles",
                    OverlayCommand::SetStyle(id, OverlayStyle::Candles),
                    false
                ),
            ]
        );
        assert_eq!(
            placement_rows(&facts),
            vec![
                (
                    "Same pane",
                    OverlayCommand::SetPlacement(id, OverlayPlacement::SamePane),
                    true
                ),
                (
                    "New pane",
                    OverlayCommand::SetPlacement(id, OverlayPlacement::NewPane),
                    false
                ),
            ]
        );
        assert_eq!(
            axis_rows(&facts),
            vec![
                (
                    "Left",
                    OverlayCommand::SetAxisSide(id, AxisSide::Left),
                    false
                ),
                (
                    "Right",
                    OverlayCommand::SetAxisSide(id, AxisSide::Right),
                    true
                ),
            ]
        );
    }

    #[test]
    fn axis_rows_disabled_on_the_charts_scale() {
        let own = OverlayScale::Own(OverlayId(3));
        assert!(facts(OverlayPlacement::SamePane, own).axis_enabled());
        assert!(!facts(OverlayPlacement::SamePane, OverlayScale::Main).axis_enabled());
        assert!(!facts(OverlayPlacement::NewPane, own).axis_enabled());
        let _ = OverlayList::new();
    }
}
