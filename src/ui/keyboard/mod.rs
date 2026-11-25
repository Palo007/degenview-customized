//! The Keyboard Shortcuts sheet: F1 in any tab lists what every key does, by group, with the keys
//! this platform uses, and a field that filters the list as it is typed. It reads the shortcut
//! table (`ui::shortcut`) through [`catalog`], so a key it shows is a key that works.

mod catalog;
#[cfg(test)]
mod tests;

use crate::ui::icons::Icon;
use crate::ui::kit::{self, BOLD, MEDIUM, REGULAR, sheet, size};
use crate::ui::{accessibility, shortcut, theme};
use catalog::{GROUPS, Group, Keys, Row};
use eframe::egui::{self, Id, Key, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

const WIDTH: f32 = 560.0;
const ROW_HEIGHT: f32 = 30.0;
/// A key cap's height, and the least width (a single letter's cap is square).
const CAP_HEIGHT: f32 = 20.0;
const CAP_PADDING: f32 = 6.0;
const CAP_GAP: f32 = 4.0;
/// Between a row's action and its keys.
const ACTION_GAP: f32 = 16.0;

/// What the sheet remembers between frames, in egui's memory under the window's id.
#[derive(Clone, Default)]
struct State {
    open: bool,
    query: String,
    /// The filter has been given the keyboard once, on opening.
    focused: bool,
}

/// F1 opens the sheet over the window `id` names, and closes it again; while it is open this
/// draws it. Call once a frame for the focused window, before its tab, so the key reaches it
/// whatever the tab is doing.
pub fn show(ctx: &egui::Context, id: Id) {
    let mut state = ctx
        .data(|data| data.get_temp::<State>(id))
        .unwrap_or_default();
    if ctx.input_mut(|input| shortcut::SHOW_SHORTCUTS.consume(input)) {
        state = State {
            open: !state.open,
            ..State::default()
        };
    }
    if state.open && show_sheet(ctx, id, &mut state) {
        state = State::default();
    }
    ctx.data_mut(|data| data.insert_temp(id, state));
}

/// Draws the open sheet; true when it was asked to close (Done, Esc or a click outside).
fn show_sheet(ctx: &egui::Context, id: Id, state: &mut State) -> bool {
    let mut done = false;
    // The list keeps one height while it is filtered, so the sheet does not jump under the field.
    let list_height = (ctx.content_rect().height() - 280.0).clamp(180.0, 560.0);
    let (_, outside) = sheet::show_dismissable(ctx, id.with("sheet"), WIDTH, |ui| {
        ui.add_space(f32::from(sheet::INSET));
        sheet::inset(ui, |ui| {
            sheet::header(
                ui,
                Icon::Keyboard,
                "Keyboard Shortcuts",
                &subtitle(),
                theme::text_secondary(),
            );
            ui.add_space(16.0);
            let field = id.with("filter");
            let width = ui.available_width();
            kit::search_field(ui, field, &mut state.query, "Filter shortcuts", width);
            if !state.focused {
                ui.memory_mut(|memory| memory.request_focus(field));
                state.focused = true;
            }
            ui.add_space(14.0);
            egui::ScrollArea::vertical()
                .id_salt(id.with("list"))
                .max_height(list_height)
                .min_scrolled_height(list_height)
                .auto_shrink([false, false])
                .show(ui, |ui| list(ui, &state.query));
        });
        ui.add_space(16.0);
        sheet::footer(ui, |ui| {
            if kit::sheet_button(ui, "Done", true, true).clicked() {
                done = true;
            }
        });
    });
    done || outside || ctx.input(|input| input.key_pressed(Key::Escape))
}

fn subtitle() -> String {
    let key = shortcut::SHOW_SHORTCUTS.label();
    if shortcut::is_mac() {
        format!("Press {key} in any tab to open this list (with Fn on most Mac keyboards).")
    } else {
        format!("Press {key} in any tab to open this list.")
    }
}

/// Every group with a row that answers `query`, each a heading over a card of its rows.
fn list(ui: &mut Ui, query: &str) {
    let mut shown = 0;
    for group in GROUPS {
        let rows: Vec<&Row> = group
            .rows
            .iter()
            .filter(|row| row.matches(group, query))
            .collect();
        if rows.is_empty() {
            continue;
        }
        if shown > 0 {
            ui.add_space(16.0);
        }
        shown += 1;
        group_card(ui, group, &rows);
    }
    if shown == 0 {
        ui.add_space(48.0);
        ui.vertical_centered(|ui| {
            ui.label(kit::text(
                format!("No shortcut matches \u{201c}{}\u{201d}", query.trim()),
                size::BODY,
                REGULAR,
                theme::text_secondary(),
            ));
        });
    }
}

fn group_card(ui: &mut Ui, group: &Group, rows: &[&Row]) {
    ui.label(kit::text(
        group.title,
        size::HEADLINE,
        BOLD,
        theme::text_primary(),
    ));
    ui.add_space(6.0);
    kit::card_frame(false)
        .inner_margin(egui::Margin::symmetric(14, 0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            for (index, row) in rows.iter().enumerate() {
                if index > 0 {
                    kit::divider(ui);
                }
                row_line(ui, row);
            }
        });
}

/// The action at the left, its keys at the right.
fn row_line(ui: &mut Ui, row: &Row) {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::hover());
    accessibility::label(response, format!("{}: {}", row.action, row.keys.text()));
    let keys_width = paint_keys(ui, rect.right(), rect.center().y, row.keys);
    let action = kit::galley(
        ui,
        row.action,
        size::BODY,
        REGULAR,
        theme::text_primary(),
        (rect.width() - keys_width - ACTION_GAP).max(0.0),
    );
    let top = rect.center().y - action.size().y / 2.0;
    ui.painter()
        .galley(pos2(rect.left(), top), action, theme::text_primary());
}

/// Paints `keys` ending at `right`, centred on `center_y`; returns the width taken.
fn paint_keys(ui: &Ui, right: f32, center_y: f32, keys: Keys) -> f32 {
    let caps = match keys {
        Keys::Chord(chord) => caps(&chord.label(), shortcut::is_mac()),
        Keys::Key(name) => vec![name.to_owned()],
        Keys::Typed(what) => {
            let text = kit::galley(
                ui,
                what,
                size::CALLOUT,
                REGULAR,
                theme::text_secondary(),
                f32::INFINITY,
            );
            let width = text.size().x;
            let top = center_y - text.size().y / 2.0;
            ui.painter()
                .galley(pos2(right - width, top), text, theme::text_secondary());
            return width;
        }
    };
    let mut x = right;
    for (index, cap) in caps.iter().enumerate().rev() {
        let text = kit::galley(
            ui,
            cap,
            size::CALLOUT,
            MEDIUM,
            theme::text_secondary(),
            f32::INFINITY,
        );
        let width = (text.size().x + 2.0 * CAP_PADDING).max(CAP_HEIGHT);
        let cap_rect = egui::Rect::from_min_size(
            pos2(x - width, center_y - CAP_HEIGHT / 2.0),
            vec2(width, CAP_HEIGHT),
        );
        let painter = ui.painter();
        painter.rect_filled(cap_rect, 5.0, kit::primary(0.05));
        painter.rect_stroke(
            cap_rect,
            5.0,
            Stroke::new(1.0, kit::hairline()),
            StrokeKind::Inside,
        );
        let at = cap_rect.center() - text.size() / 2.0;
        painter.galley(at, text, theme::text_secondary());
        x -= width;
        if index > 0 {
            x -= CAP_GAP;
        }
    }
    right - x
}

/// A chord's label as the caps it is pressed with: `Ctrl+Shift+S` is Ctrl, Shift and S; on a Mac
/// `⇧⌘S` is ⇧, ⌘ and S, the modifiers standing first.
fn caps(label: &str, is_mac: bool) -> Vec<String> {
    if !is_mac {
        return label.split('+').map(str::to_owned).collect();
    }
    let mut caps = Vec::new();
    let mut key = String::new();
    for c in label.chars() {
        if key.is_empty() && "⌃⌥⇧⌘".contains(c) {
            caps.push(c.to_string());
        } else {
            key.push(c);
        }
    }
    if !key.is_empty() {
        caps.push(key);
    }
    caps
}
