//! Pieces of a chat transcript that the Pine Studio assistant and the chart co-pilot share.

use crate::ui::{kit, theme};
use eframe::egui::{self, Margin, Ui};

/// What the user sent, as a bubble. The caller aligns it: put it in a right-aligned layout.
pub fn user_bubble(ui: &mut Ui, text: &str) {
    let widest = ui.available_width() * 0.9;
    egui::Frame::new()
        .fill(theme::selected_tint(false))
        .corner_radius(12.0)
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_max_width((widest - 24.0).max(40.0));
            ui.add(
                egui::Label::new(kit::text(
                    text,
                    kit::size::BODY,
                    kit::REGULAR,
                    theme::text_primary(),
                ))
                .selectable(true),
            );
        });
}

/// Whether Enter was pressed in the field `id` to send what it holds. Shift+Enter is not a send: it
/// is left for the field, which adds a line. Not while an input method is composing text, where
/// Enter confirms the composition instead.
pub fn take_send_key(ui: &mut Ui, id: egui::Id) -> bool {
    let composing = ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Ime(_))));
    if composing || !ui.memory(|m| m.has_focus(id)) {
        return false;
    }
    ui.input_mut(|input| {
        let newline = input.events.iter().any(|event| {
            matches!(
                event,
                egui::Event::Key { key: egui::Key::Enter, pressed: true, modifiers, .. }
                    if modifiers.shift
            )
        });
        !newline && input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
    })
}

/// Read-only monospace text on a faint plate: what a tool was asked and what it answered.
pub fn mono_block(ui: &mut Ui, text: &str, color: egui::Color32) {
    egui::Frame::new()
        .fill(theme::with_alpha(theme::text_primary(), 0.04))
        .corner_radius(6.0)
        .inner_margin(Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(
                egui::Label::new(
                    egui::RichText::new(text)
                        .monospace()
                        .size(11.0)
                        .color(color),
                )
                .selectable(true),
            );
        });
}
