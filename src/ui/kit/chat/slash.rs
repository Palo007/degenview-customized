//! The slash pop-up above a chat's text box: the commands that fit what was typed, the keys that
//! move through them, and the row that completes one. The co-pilot and the Pine Studio assistant
//! share it; each passes its own commands.

use crate::model::copilot::{SlashCommand, completion, slash_matches};
use crate::ui::kit;
use eframe::egui::{self, Align2, Id, Rect, Ui, pos2};

/// The pop-up as it is drawn this frame.
pub struct SlashOpen {
    pub matches: Vec<SlashCommand>,
    pub selected: usize,
}

/// Puts a command in the box, the cursor after it, and keeps the focus there.
pub fn slash_complete(ctx: &egui::Context, draft: &mut String, input: Id, command: &SlashCommand) {
    *draft = completion(command);
    let mut state = egui::TextEdit::load_state(ctx, input).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(
            egui::text::CCursor::new(draft.chars().count()),
        )));
    state.store(ctx, input);
    ctx.memory_mut(|memory| memory.request_focus(input));
}

/// Up and Down move the highlight, Tab completes it, Esc closes the pop-up. None when it is not
/// open: nothing to offer, the box is not focused, or Esc closed it for this text.
pub fn slash_keys(
    ui: &mut Ui,
    draft: &mut String,
    input: Id,
    commands: &[SlashCommand],
) -> Option<SlashOpen> {
    let focused = ui.memory(|m| m.has_focus(input));
    let matches = slash_matches(commands, draft);
    let dismissed_id = input.with("slash-dismissed");
    let selected_id = input.with("slash-selected");
    let dismissed = ui
        .data(|data| data.get_temp::<String>(dismissed_id))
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
        ui.data_mut(|data| data.insert_temp(dismissed_id, closed));
        return None;
    }
    let count = matches.len();
    let mut selected = ui
        .data(|data| data.get_temp::<(String, usize)>(selected_id))
        .filter(|(text, _)| text == draft)
        .map_or(0, |(_, row)| row.min(count - 1));
    if down {
        selected = (selected + 1) % count;
    }
    if up {
        selected = (selected + count - 1) % count;
    }
    let remembered = (draft.clone(), selected);
    ui.data_mut(|data| data.insert_temp(selected_id, remembered));
    if tab {
        slash_complete(ui.ctx(), draft, input, &matches[selected]);
        return None;
    }
    Some(SlashOpen { matches, selected })
}

/// While the pop-up is open Tab and Esc are its keys: egui must not use them to leave the box.
pub fn slash_lock(ui: &mut Ui, input: Id) {
    ui.memory_mut(|memory| {
        memory.set_focus_lock_filter(
            input,
            egui::EventFilter {
                tab: true,
                escape: true,
                horizontal_arrows: true,
                vertical_arrows: true,
            },
        );
    });
}

/// `hint` cut with an ellipsis to `room` points wide, as `text` measures it.
fn fit(text: &impl Fn(&str) -> f32, hint: &str, room: f32) -> String {
    if text(hint) <= room {
        return hint.to_owned();
    }
    let mut cut: String = hint.to_owned();
    while !cut.is_empty() && text(&format!("{cut}…")) > room {
        cut.pop();
    }
    format!("{}…", cut.trim_end())
}

/// The pop-up above the box: each command with its description in gray. The row clicked, if any.
pub fn slash_popup(ui: &Ui, input: Id, above: Rect, open: &SlashOpen) -> Option<usize> {
    let rows: Vec<(&str, Option<&str>)> = open
        .matches
        .iter()
        .map(|command| (command.name, Some(command.description)))
        .collect();
    // As wide as the longest command and its description need, so a name is never cut for the
    // description beside it; the pull-down cap of 360 pt is for menus, this sits over a wide box.
    let text = |text: &str| {
        kit::galley(
            ui,
            text,
            kit::size::BODY,
            kit::REGULAR,
            egui::Color32::PLACEHOLDER,
            f32::INFINITY,
        )
        .size()
        .x
    };
    let widest = rows
        .iter()
        .map(|(name, hint)| text(name) + hint.map_or(0.0, |hint| text(hint) + 12.0))
        .fold(0.0, f32::max);
    // The row's check gutter and trailing padding (`menu_width_for_rows` adds the same).
    let width = (widest + 32.0 + 12.0 + kit::MENU_FRAME_MARGIN).min(above.width());
    // In a box narrower than that the description gives way, never the name.
    let room = width - kit::MENU_FRAME_MARGIN - 32.0 - 12.0 - 12.0;
    let hints: Vec<String> = open
        .matches
        .iter()
        .map(|command| fit(&text, command.description, room - text(command.name)))
        .collect();
    let mut clicked = None;
    egui::Area::new(input.with("slash-popup"))
        .order(egui::Order::Foreground)
        .fixed_pos(pos2(above.left(), above.top() - 4.0))
        .pivot(Align2::LEFT_BOTTOM)
        .show(ui.ctx(), |ui| {
            kit::menu_frame().show(ui, |ui| {
                ui.set_width(width - kit::MENU_FRAME_MARGIN);
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                for (index, command) in open.matches.iter().enumerate() {
                    let mut row = kit::MenuRow::new(command.name);
                    row.shortcut = Some(&hints[index]);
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
