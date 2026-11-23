//! The box the user types in, with Send (which becomes Stop while a request runs), the slash
//! pop-up above it, and the model and effort pickers in its bottom bar.

use super::{Action, Picker, View};
use crate::model::copilot::{
    Effort, ModelOption, SlashCommand, completion, is_exact_command, main_models, model_label,
    slash_matches,
};
use crate::ui::icons::{self, Icon};
use crate::ui::{kit, theme};
use eframe::egui::{self, Align, Align2, FontId, Id, Layout, Margin, Rect, Sense, Ui, pos2, vec2};

const INPUT_ID: &str = "copilot-input";
/// The row the pop-up highlights, with the text it was chosen for.
const SELECTED: &str = "copilot-slash-selected";
/// The text the pop-up was closed with Esc for: it stays closed until the text changes.
const DISMISSED: &str = "copilot-slash-dismissed";

/// The pop-up as it is drawn this frame.
struct Slash {
    matches: Vec<SlashCommand>,
    selected: usize,
}

pub(super) fn show(ui: &mut Ui, draft: &mut String, view: &View<'_>, actions: &mut Vec<Action>) {
    let running = view.running;
    let id = Id::new(INPUT_ID);
    let focused = ui.memory(|m| m.has_focus(id));
    // The pop-up's keys are taken before the text box can see them.
    let mut slash = slash_keys(ui, draft, id, focused);
    // Enter sends; Shift+Enter adds a line. With the pop-up open and a half-typed command, Enter
    // completes the highlighted one instead.
    if kit::take_send_key(ui, id) {
        match &slash {
            Some(open) if !is_exact_command(draft) => {
                complete(ui.ctx(), draft, id, &open.matches[open.selected]);
                slash = None;
            }
            _ => {
                if can_send(draft, view) {
                    actions.push(Action::Send(draft.trim().to_owned()));
                }
            }
        }
    }
    // While a request runs the message is queued; with an empty box, Send goes on with a queue
    // that was left waiting after a Stop or an error.
    let sendable = can_send(draft, view);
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
                });
            });
        });
    if slash.is_some() {
        // Tab and Esc are the pop-up's while it is open: egui must not use them to leave the box.
        ui.memory_mut(|memory| {
            memory.set_focus_lock_filter(
                id,
                egui::EventFilter {
                    tab: true,
                    escape: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                },
            );
        });
    }
    if let Some(open) = slash
        && let Some(picked) = slash_popup(ui, frame.response.rect, &open)
    {
        complete(ui.ctx(), draft, id, &open.matches[picked]);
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

fn can_send(draft: &str, view: &View<'_>) -> bool {
    !draft.trim().is_empty() || (!view.running && !view.queue.is_empty())
}

/// Puts a command in the box, the cursor after it, and keeps the focus there.
fn complete(ctx: &egui::Context, draft: &mut String, id: Id, command: &SlashCommand) {
    *draft = completion(command);
    let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(
            egui::text::CCursor::new(draft.chars().count()),
        )));
    state.store(ctx, id);
    ctx.memory_mut(|memory| memory.request_focus(id));
}

/// Up and Down move the highlight, Tab completes it, Esc closes the pop-up. None when it is not
/// open: nothing to offer, the box is not focused, or Esc closed it for this text.
fn slash_keys(ui: &mut Ui, draft: &mut String, id: Id, focused: bool) -> Option<Slash> {
    let matches = slash_matches(draft);
    let dismissed = ui
        .data(|data| data.get_temp::<String>(Id::new(DISMISSED)))
        .unwrap_or_default();
    if !focused || matches.is_empty() || dismissed == *draft {
        return None;
    }
    let none = egui::Modifiers::NONE;
    let (down, up, tab, esc) = ui.input_mut(|input| {
        (
            input.consume_key(none, egui::Key::ArrowDown),
            input.consume_key(none, egui::Key::ArrowUp),
            input.consume_key(none, egui::Key::Tab),
            input.consume_key(none, egui::Key::Escape),
        )
    });
    if esc {
        let closed = draft.clone();
        ui.data_mut(|data| data.insert_temp(Id::new(DISMISSED), closed));
        return None;
    }
    let count = matches.len();
    let mut selected = ui
        .data(|data| data.get_temp::<(String, usize)>(Id::new(SELECTED)))
        .filter(|(text, _)| text == draft)
        .map_or(0, |(_, row)| row.min(count - 1));
    if down {
        selected = (selected + 1) % count;
    }
    if up {
        selected = (selected + count - 1) % count;
    }
    let remembered = (draft.clone(), selected);
    ui.data_mut(|data| data.insert_temp(Id::new(SELECTED), remembered));
    if tab {
        complete(ui.ctx(), draft, id, &matches[selected]);
        return None;
    }
    Some(Slash { matches, selected })
}

/// The pop-up above the box: each command with its description in gray. The row clicked, if any.
fn slash_popup(ui: &Ui, above: Rect, open: &Slash) -> Option<usize> {
    let rows: Vec<(&str, Option<&str>)> = open
        .matches
        .iter()
        .map(|command| (command.name, Some(command.description)))
        .collect();
    let width = kit::menu_width_for_rows(ui, &rows, 0.0).min(above.width());
    let mut clicked = None;
    egui::Area::new(Id::new("copilot-slash-popup"))
        .order(egui::Order::Foreground)
        .fixed_pos(pos2(above.left(), above.top() - 4.0))
        .pivot(Align2::LEFT_BOTTOM)
        .show(ui.ctx(), |ui| {
            kit::menu_frame().show(ui, |ui| {
                ui.set_width(width - kit::MENU_FRAME_MARGIN);
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                for (index, command) in open.matches.iter().enumerate() {
                    let mut row = kit::MenuRow::new(command.name);
                    row.shortcut = Some(command.description);
                    row.focused = index == open.selected;
                    row.reserve_icon = false;
                    if kit::menu_row(ui, row).clicked() {
                        clicked = Some(index);
                    }
                }
            });
        });
    clicked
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
    ui.data_mut(|data| data.insert_temp(Id::new(("copilot-chip", key)), rect));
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
