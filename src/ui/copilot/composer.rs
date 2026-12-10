//! The box the user types in, with Send (which becomes Stop while a request runs), the slash
//! pop-up above it, and the model and effort pickers in its bottom bar.

use super::{Action, Picker, View};
use crate::model::copilot::{
    Effort, ModelOption, SLASH_COMMANDS, is_exact_command, main_models, model_label,
};
use crate::ui::icons::{self, Icon};
use crate::ui::kit::Tray;
use crate::ui::{kit, theme};
use eframe::egui::{self, Align, FontId, Id, Layout, Margin, Rect, Sense, Ui, pos2, vec2};

const INPUT_ID: &str = "copilot-input";
pub(super) fn show(
    ui: &mut Ui,
    draft: &mut String,
    tray: &mut Tray,
    panel: Rect,
    view: &View<'_>,
    actions: &mut Vec<Action>,
) {
    let running = view.running;
    let id = Id::unique(INPUT_ID);
    // Dropped files and a pasted image join the tray; the whole panel takes drops.
    let in_box = ui.memory(|m| m.has_focus(id));
    tray.intake(ui.ctx(), panel, in_box);
    // The pop-up's keys are taken before the text box can see them.
    let mut slash = kit::slash_keys(ui, draft, id, &SLASH_COMMANDS);
    // Enter sends; Shift+Enter adds a line. With the pop-up open and a half-typed command, Enter
    // completes the highlighted one instead.
    if kit::take_send_key(ui, id) {
        match &slash {
            Some(open) if !is_exact_command(&SLASH_COMMANDS, draft) => {
                kit::slash_complete(ui.ctx(), draft, id, &open.matches[open.selected]);
                slash = None;
            }
            _ => {
                if can_send(draft, tray, view) {
                    actions.push(Action::Send(draft.trim().to_owned()));
                }
            }
        }
    }
    // While a request runs the message is queued; with an empty box, Send goes on with a queue
    // that was left waiting after a Stop or an error.
    let sendable = can_send(draft, tray, view);
    let focused = ui.memory(|m| m.has_focus(id));
    let frame = egui::Frame::new()
        .fill(theme::with_alpha(theme::editor_background(), 0.7))
        .corner_radius(12.0)
        .stroke(egui::Stroke::new(
            1.0,
            if focused {
                theme::with_alpha(theme::text_secondary(), 0.7)
            } else {
                kit::primary(0.15)
            },
        ))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            tray.chips(ui);
            egui::ScrollArea::vertical()
                .id_salt("copilot-input-scroll")
                .max_height(44.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(draft)
                            .id(id)
                            .frame(egui::Frame::NONE)
                            .font(FontId::proportional(kit::size::BODY))
                            .text_color(theme::text_primary())
                            .hint_text(kit::text(
                                "Ask anything about this chart",
                                kit::size::BODY,
                                kit::REGULAR,
                                theme::text_tertiary(),
                            ))
                            .desired_rows(2)
                            .desired_width(f32::INFINITY),
                    );
                });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                pickers(ui, view, actions);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add_enabled_ui(sendable, |ui| {
                            // Gray like Stop; the dimming says there is nothing to send.
                            kit::sheet_button(ui, "Send", false, true)
                                .on_hover_text(if running { "Enter: queue it" } else { "Enter" })
                                .clicked()
                        })
                        .inner
                    {
                        actions.push(Action::Send(draft.trim().to_owned()));
                    }
                    if running && kit::sheet_button(ui, "Stop", false, true).clicked() {
                        actions.push(Action::Stop);
                    }
                    tray.button(ui, true);
                });
            });
        });
    if slash.is_some() {
        kit::slash_lock(ui, id);
    }
    if let Some(open) = slash
        && let Some(picked) = kit::slash_popup(ui, id, frame.response.rect, &open)
    {
        kit::slash_complete(ui.ctx(), draft, id, &open.matches[picked]);
    }
    ui.add_space(4.0);
    ui.add(
        egui::Label::new(kit::text(
            "Plain chat  \u{b7}  Sees nothing of your chart yet",
            kit::size::CAPTION + 0.5,
            kit::REGULAR,
            theme::text_tertiary(),
        ))
        .truncate(),
    );
}

/// Text or images can go; not while an image is still being read. With an empty box and tray,
/// Send goes on with a queue that was left waiting.
fn can_send(draft: &str, tray: &Tray, view: &View<'_>) -> bool {
    if tray.busy() {
        return false;
    }
    !draft.trim().is_empty() || !tray.is_empty() || (!view.running && !view.queue.is_empty())
}

/// The model and effort buttons at the left of the bottom bar. Both are for a chat that is not
/// running: switching in the middle of a reply would only confuse what the transcript says.
fn pickers(ui: &mut Ui, view: &View<'_>, actions: &mut Vec<Action>) {
    let picker = &view.picker;
    let enabled = !view.running;
    let hint = |what: &str| {
        if enabled {
            what.to_owned()
        } else {
            "Wait for the reply to finish".to_owned()
        }
    };
    let options = model_options(picker);
    let current = picker.pick.model.as_deref().unwrap_or(picker.default_model);
    let known: Vec<ModelOption> = options.iter().map(|(option, _)| option.clone()).collect();
    let label = model_label(current, &known);
    let chip_response = chip(ui, "model", &label, enabled, &hint("Choose the model"));
    if enabled {
        let names: Vec<&str> = options
            .iter()
            .map(|(option, _)| option.name.as_str())
            .collect();
        kit::fitted_menu(
            ui,
            &chip_response,
            egui::RectAlign::TOP_START,
            &names,
            |ui| {
                let mut last_main = true;
                for (option, main) in &options {
                    if last_main && !main {
                        kit::menu_separator(ui);
                    }
                    last_main = *main;
                    let mut row = kit::MenuRow::new(&option.name);
                    row.current = option.value == current;
                    row.reserve_icon = false;
                    if kit::menu_row(ui, row).clicked() {
                        actions.push(Action::SetModel(option.value.clone()));
                        ui.close();
                    }
                }
            },
        );
    }
    if !picker.effort_supported {
        return;
    }
    let text = format!(
        "Effort: {}",
        picker.pick.effort.map_or("Default", Effort::label)
    );
    let chip_response = chip(
        ui,
        "effort",
        &text,
        enabled,
        &hint("How hard the model thinks"),
    );
    if enabled {
        let mut labels = vec!["Default"];
        labels.extend(Effort::ALL.iter().map(|effort| effort.label()));
        kit::fitted_menu(
            ui,
            &chip_response,
            egui::RectAlign::TOP_START,
            &labels,
            |ui| {
                let mut choices: Vec<Option<Effort>> = vec![None];
                choices.extend(Effort::ALL.iter().copied().map(Some));
                for choice in choices {
                    let mut row = kit::MenuRow::new(choice.map_or("Default", Effort::label));
                    row.current = choice == picker.pick.effort;
                    row.reserve_icon = false;
                    if kit::menu_row(ui, row).clicked() {
                        actions.push(Action::SetEffort(choice));
                        ui.close();
                    }
                }
            },
        );
    }
}

/// The menu's models: Opus, Sonnet and Haiku first, named as the CLI names them when the list is
/// loaded, then (flagged `false`) the other models of that list.
fn model_options(picker: &Picker<'_>) -> Vec<(ModelOption, bool)> {
    let named = |value: &str, fallback: ModelOption| {
        picker
            .models
            .iter()
            .find(|model| model.value == value)
            .cloned()
            .unwrap_or(fallback)
    };
    let main = main_models();
    let mut options: Vec<(ModelOption, bool)> = main
        .iter()
        .map(|model| (named(&model.value, model.clone()), true))
        .collect();
    options.extend(
        picker
            .models
            .iter()
            .filter(|model| !main.iter().any(|main| main.value == model.value))
            .map(|model| (model.clone(), false)),
    );
    options
}

/// A quiet text button with a small chevron: no fill until hovered.
fn chip(ui: &mut Ui, key: &str, text: &str, enabled: bool, hint: &str) -> egui::Response {
    let ink = if enabled {
        theme::text_secondary()
    } else {
        theme::text_tertiary()
    };
    let galley = kit::galley(ui, text, kit::size::CAPTION + 1.0, kit::REGULAR, ink, 200.0);
    let size = vec2(galley.size().x + 24.0, 22.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    // Where the button is, for the gallery and the tests to click it.
    ui.data_mut(|data| data.insert_temp(Id::unique(("copilot-chip", key)), rect));
    let response = response.on_hover_text(hint);
    let response = if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    };
    if enabled && response.hovered() {
        ui.painter().rect_filled(rect, 6.0, theme::ink(12));
    }
    ui.painter().galley(
        pos2(rect.left() + 7.0, rect.center().y - galley.size().y / 2.0),
        galley,
        ink,
    );
    icons::paint(
        ui.painter(),
        Rect::from_center_size(pos2(rect.right() - 10.0, rect.center().y), vec2(8.0, 8.0)),
        Icon::ChevronDown,
        theme::text_tertiary(),
    );
    response
}
