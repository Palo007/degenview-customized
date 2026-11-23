//! The Object Tree: the chart's symbol, indicators, scripts and drawings as a list you can
//! select, show or hide, lock, reorder and delete from.
//!
//! A docked panel over `model::chart::object_tree`'s rows: a toolbar, a filter field, and collapsible
//! sections whose rows carry the glyph of what they are. It owns nothing: selecting a drawing
//! here is selecting it on the chart (the workspace's one selection), and every change is
//! returned as a [`TreeAction`] for the workspace to apply through the same paths the chart's own
//! controls use. Only the rows on screen are laid out.

use crate::model::BuiltIn;
use crate::model::chart::object_tree::{IndicatorKey, Key, Row, Section};
use crate::model::drawings::label::{Folder, MAX_NAME_CHARS};
use crate::ui::icons::{self, Icon};
use crate::ui::workspace::tool_sidebar::tool_icon;
use crate::ui::{accessibility, kit, theme};
use eframe::egui::{self, Align, Layout, Pos2, Rect, Sense, Ui, pos2, vec2};
use std::collections::HashSet;

const TOOLBAR_HEIGHT: f32 = 44.0;
const ROW_HEIGHT: f32 = 32.0;
/// Space between the panel's edge and a row's hover or selection pill.
const INSET: f32 = 8.0;
const BUTTON: f32 = 24.0;
const ICON: f32 = 15.0;
const FIELD_HEIGHT: f32 = 30.0;
const FIELD_MARGIN: f32 = 12.0;
/// How far a drawing in a folder sits in from the folder's own row.
const INDENT: f32 = 20.0;

#[derive(Default)]
pub struct TreeState {
    pub filter: String,
    /// The sections folded away. Not kept across sessions.
    pub collapsed: HashSet<Section>,
    /// The folders folded away, by id. Not kept across sessions.
    pub folded: HashSet<u64>,
    /// The name being typed into a row, if any.
    pub renaming: Option<Rename>,
}

/// A name being typed into a row: Enter keeps it, Escape drops it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Rename {
    key: Key,
    text: String,
    /// What the row showed when typing began: an unchanged text is not a name.
    original: String,
    /// Whether the field has been given the keyboard yet.
    focused: bool,
    /// Whether the row was drawn this frame; a row scrolled away or filtered out ends the edit.
    seen: bool,
}

impl Rename {
    /// Starts typing a name into `key`'s row, from `text` (what the row shows now).
    pub fn new(key: Key, text: &str) -> Self {
        Self {
            key,
            text: text.to_owned(),
            original: text.to_owned(),
            focused: false,
            seen: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum TreeAction {
    Close,
    /// A row was clicked.
    Select(Key),
    /// A row was double-clicked or "Settings…" was chosen.
    Settings(Key),
    ToggleShown(Key),
    ToggleLocked(u64),
    Delete(Key),
    /// Move a drawing in the stack: positive toward the front.
    Reorder(u64, i32),
    /// A drawing or a folder was given this text as its name (empty: the default, for a drawing).
    Rename(Key, String),
    /// File a drawing in a folder (`Some`), or take it out of its folder (`None`).
    MoveToFolder(u64, Option<u64>),
    /// Start a folder with this drawing in it.
    NewFolder(u64),
    /// Dissolve a folder, keeping its drawings.
    Ungroup(u64),
    /// Lock, or unlock, everything in a folder.
    ToggleFolderLocked(u64),
}

// MARK: Rows to show

/// The rows to list: everything, minus the rows of folded sections and folders. A filter lists
/// every match whatever is folded, so a search never hides its own results.
fn visible<'a>(rows: &'a [Row], state: &TreeState, filtering: bool) -> Vec<&'a Row> {
    let mut section = None;
    rows.iter()
        .filter(|row| {
            if let Key::Heading(heading) = row.key {
                section = Some(heading);
                return true;
            }
            filtering
                || (section.is_none_or(|section| !state.collapsed.contains(&section))
                    && row.group.is_none_or(|folder| !state.folded.contains(&folder)))
        })
        .collect()
}

/// Whether the chart holds nothing but its symbol, so the list can say how objects get here.
fn only_the_symbol(rows: &[Row]) -> bool {
    rows.iter()
        .all(|row| matches!(row.key, Key::Heading(_) | Key::Symbol))
}

// MARK: Panel

pub fn show(
    ui: &mut Ui,
    state: &mut TreeState,
    title: &str,
    rows: &[Row],
    folders: &[Folder],
    selected: &[u64],
) -> Vec<TreeAction> {
    let mut actions = Vec::new();
    // The content fills the panel however short the list is.
    ui.set_min_height(ui.available_height());
    toolbar(ui, title, &mut actions);
    kit::divider(ui);
    ui.add_space(10.0);
    search(ui, state);
    ui.add_space(8.0);

    let filtering = !state.filter.trim().is_empty();
    if rows.is_empty() {
        no_matches(ui, state);
        return actions;
    }
    let list = visible(rows, state, filtering);
    let list_height = (list.len() as f32 * ROW_HEIGHT).min(ui.available_height());
    egui::ScrollArea::vertical()
        .id_salt("object-tree-rows")
        .auto_shrink([false, true])
        .max_height(list_height)
        .show_rows(ui, ROW_HEIGHT, list.len(), |ui, range| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            for row in &list[range] {
                if let Key::Heading(section) = row.key {
                    heading(ui, row, section, state, filtering);
                } else {
                    row_ui(ui, row, state, folders, selected, &mut actions);
                }
            }
        });
    // A name being typed into a row that is no longer drawn (scrolled away, folded, filtered out,
    // deleted) is dropped, not left holding the keyboard.
    if let Some(rename) = &mut state.renaming {
        if rename.seen {
            rename.seen = false;
        } else {
            state.renaming = None;
        }
    }
    if only_the_symbol(rows) && !filtering {
        hint(ui);
    }
    actions
}

fn toolbar(ui: &mut Ui, title: &str, actions: &mut Vec<TreeAction>) {
    let width = ui.available_width();
    ui.allocate_ui_with_layout(
        vec2(width, TOOLBAR_HEIGHT),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
            ui.add_space(16.0);
            ui.label(kit::text(
                "Object tree",
                kit::size::HEADLINE,
                kit::SEMIBOLD,
                theme::text_primary(),
            ));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(12.0);
                let close = icons::button(
                    ui,
                    Icon::Xmark,
                    26.0,
                    theme::text_secondary(),
                    "Close object tree",
                );
                if close.clicked() {
                    actions.push(TreeAction::Close);
                }
                ui.add_space(2.0);
                // What the tree is of, quietly, in the space between.
                let room = (ui.available_width() - 8.0).max(0.0);
                let galley = kit::galley(
                    ui,
                    title,
                    kit::size::SUBHEADLINE,
                    kit::REGULAR,
                    theme::text_tertiary(),
                    room,
                );
                let (rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
                ui.painter()
                    .galley(rect.min, galley, theme::text_tertiary());
            });
        },
    );
}

/// The filter field: a rounded well with a magnifier, and a clear button once there is text.
fn search(ui: &mut Ui, state: &mut TreeState) {
    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), FIELD_HEIGHT), Sense::hover());
    let well = Rect::from_min_size(
        pos2(rect.left() + FIELD_MARGIN, rect.top()),
        vec2(rect.width() - FIELD_MARGIN * 2.0, FIELD_HEIGHT),
    );
    let id = ui.id().with("object-tree-filter");
    let focused = ui.memory(|memory| memory.has_focus(id));
    ui.painter().rect_filled(well, 8.0, theme::ink(10));
    ui.painter().rect_stroke(
        well,
        8.0,
        egui::Stroke::new(
            if focused { 1.5 } else { 1.0 },
            if focused { kit::ACCENT } else { theme::ink(14) },
        ),
        egui::StrokeKind::Inside,
    );
    icons::paint(
        ui.painter(),
        Rect::from_center_size(pos2(well.left() + 16.0, well.center().y), vec2(13.0, 13.0)),
        Icon::Magnifier,
        theme::text_tertiary(),
    );
    let clear_width = if state.filter.is_empty() { 8.0 } else { 30.0 };
    let field = Rect::from_min_max(
        pos2(well.left() + 30.0, well.top()),
        pos2(well.right() - clear_width, well.bottom()),
    );
    let edit = egui::TextEdit::singleline(&mut state.filter)
        .id(id)
        .frame(egui::Frame::NONE)
        .hint_text("Filter objects")
        .font(egui::FontId::proportional(kit::size::BODY))
        .margin(egui::Margin::ZERO)
        .vertical_align(Align::Center)
        .desired_width(field.width());
    let response = ui.put(field, edit);
    accessibility::label(response, "Filter objects");
    if !state.filter.is_empty() {
        let slot =
            Rect::from_center_size(pos2(well.right() - 15.0, well.center().y), vec2(22.0, 22.0));
        let clear = ui.interact(slot, id.with("clear"), Sense::click());
        let clear = accessibility::label(clear, "Clear filter").on_hover_text("Clear filter");
        if clear.hovered() {
            ui.painter().rect_filled(slot, 11.0, theme::ink(18));
        }
        icons::paint(
            ui.painter(),
            Rect::from_center_size(slot.center(), vec2(9.0, 9.0)),
            Icon::Xmark,
            theme::text_secondary(),
        );
        if clear.clicked() {
            state.filter.clear();
            ui.memory_mut(|memory| memory.request_focus(id));
        }
    }
}

fn no_matches(ui: &mut Ui, state: &mut TreeState) {
    ui.add_space(28.0);
    ui.vertical_centered(|ui| {
        ui.label(kit::text(
            "No matches",
            kit::size::HEADLINE,
            kit::SEMIBOLD,
            theme::text_secondary(),
        ));
        ui.add_space(2.0);
        ui.label(kit::text(
            "Nothing on this chart matches the filter.",
            kit::size::SUBHEADLINE,
            kit::REGULAR,
            theme::text_tertiary(),
        ));
        ui.add_space(10.0);
        if kit::push_button(ui, None, "Clear filter", true).clicked() {
            state.filter.clear();
        }
    });
}

/// Under a list of nothing but the symbol: where the rest comes from.
fn hint(ui: &mut Ui) {
    ui.add_space(20.0);
    ui.vertical_centered(|ui| {
        ui.set_max_width(ui.available_width() - FIELD_MARGIN * 4.0);
        icons::inline(ui, Icon::Layers, 20.0, theme::text_tertiary());
        ui.add_space(6.0);
        ui.label(kit::text(
            "Nothing else here yet",
            kit::size::BODY,
            kit::SEMIBOLD,
            theme::text_secondary(),
        ));
        ui.add_space(2.0);
        ui.add(
            egui::Label::new(kit::text(
                "Draw with the tools on the left or add an indicator, and it is listed here.",
                kit::size::SUBHEADLINE,
                kit::REGULAR,
                theme::text_tertiary(),
            ))
            .halign(Align::Center),
        );
    });
}

// MARK: Rows

/// A section's heading: a chevron that folds it, its name and how many it holds.
fn heading(ui: &mut Ui, row: &Row, section: Section, state: &mut TreeState, filtering: bool) {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(
        vec2(width, ROW_HEIGHT),
        if filtering {
            Sense::hover()
        } else {
            Sense::click()
        },
    );
    #[cfg(test)]
    probe::record(row.key, rect);
    let folded = !filtering && state.collapsed.contains(&section);
    let pill = rect.shrink2(vec2(INSET, 1.0));
    if !filtering && ui.rect_contains_pointer(rect) {
        ui.painter().rect_filled(pill, 6.0, theme::ink(8));
    }
    icons::paint(
        ui.painter(),
        Rect::from_center_size(pos2(pill.left() + 14.0, rect.center().y), vec2(10.0, 10.0)),
        if folded {
            Icon::ChevronRight
        } else {
            Icon::ChevronDown
        },
        theme::text_tertiary(),
    );
    let title = kit::galley(
        ui,
        heading_text(section),
        kit::size::CAPTION,
        kit::SEMIBOLD,
        theme::text_secondary(),
        f32::INFINITY,
    );
    ui.painter().galley(
        pos2(pill.left() + 30.0, rect.center().y - title.size().y / 2.0),
        title,
        theme::text_secondary(),
    );
    if row.count > 0 {
        let text = kit::galley(
            ui,
            &row.count.to_string(),
            kit::size::CAPTION,
            kit::SEMIBOLD,
            theme::text_secondary(),
            f32::INFINITY,
        );
        let badge = Rect::from_center_size(
            pos2(pill.right() - 14.0, rect.center().y),
            vec2((text.size().x + 12.0).max(20.0), 18.0),
        );
        ui.painter().rect_filled(badge, 9.0, theme::ink(16));
        ui.painter().galley(
            pos2(
                badge.center().x - text.size().x / 2.0,
                badge.center().y - text.size().y / 2.0,
            ),
            text,
            theme::text_secondary(),
        );
    }
    let description = format!(
        "{}, {} item{}, {}",
        row.label,
        row.count,
        if row.count == 1 { "" } else { "s" },
        if folded { "collapsed" } else { "expanded" }
    );
    let response = accessibility::label(response, description);
    if !filtering && response.clicked() {
        if folded {
            state.collapsed.remove(&section);
        } else {
            state.collapsed.insert(section);
        }
    }
}

/// The buttons a row can have, rightmost first.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Btn {
    Delete,
    Lock,
    Show,
}

/// A row's buttons, in slot order: everything but the symbol can be deleted, only drawings lock,
/// and whatever can be hidden has an eye. A locked drawing keeps its (greyed) delete so locking
/// moves nothing.
fn row_buttons(row: &Row) -> Vec<Btn> {
    let mut buttons = Vec::new();
    if matches!(row.key, Key::Heading(_)) {
        return buttons;
    }
    if !matches!(row.key, Key::Symbol) {
        buttons.push(Btn::Delete);
    }
    if matches!(row.key, Key::Drawing(_) | Key::Folder(_)) && row.locked.is_some() {
        buttons.push(Btn::Lock);
    }
    if row.shown.is_some() {
        buttons.push(Btn::Show);
    }
    buttons
}

/// Whether a button shows without the pointer on the row: a lock that is on, an object hidden.
fn shows_at_rest(row: &Row, button: Btn) -> bool {
    match button {
        Btn::Delete => false,
        Btn::Lock => row.locked == Some(true),
        Btn::Show => row.shown == Some(false),
    }
}

/// Where a row's button `index` sits: 0 is the rightmost.
fn button_slot(row: Rect, index: usize) -> Rect {
    let center_x = row.right() - INSET - 6.0 - BUTTON / 2.0 - index as f32 * (BUTTON + 2.0);
    Rect::from_center_size(pos2(center_x, row.center().y), vec2(BUTTON, BUTTON))
}

/// The glyph a row leads with: what it is.
fn row_icon(row: &Row) -> Icon {
    match row.key {
        Key::Symbol | Key::Heading(_) => Icon::ChartLine,
        Key::Indicator(IndicatorKey::BuiltIn(indicator)) => match indicator {
            BuiltIn::Volume => Icon::BarChart,
            BuiltIn::Rsi => Icon::Waveform,
            BuiltIn::Ema | BuiltIn::Bollinger | BuiltIn::TrendFlips => Icon::ChartUptrend,
        },
        Key::Indicator(IndicatorKey::Script(_)) => Icon::AngleBrackets,
        Key::Overlay(_) => Icon::Compare,
        Key::Drawing(_) => row.tool.map_or(Icon::Pencil, tool_icon),
        Key::Folder(_) => Icon::Folder,
    }
}

fn row_ui(
    ui: &mut Ui,
    row: &Row,
    state: &mut TreeState,
    folders: &[Folder],
    selected: &[u64],
    actions: &mut Vec<TreeAction>,
) {
    let width = ui.available_width();
    let is_selected = matches!(row.key, Key::Drawing(id) if selected.contains(&id));
    let folder = match row.key {
        Key::Folder(id) => Some(id),
        _ => None,
    };
    let folded = folder.is_some_and(|id| state.folded.contains(&id));
    let editing = state.renaming.as_ref().is_some_and(|rename| rename.key == row.key);
    let (rect, response) = ui.allocate_exact_size(vec2(width, ROW_HEIGHT), Sense::click());
    #[cfg(test)]
    probe::record(row.key, rect);
    // Over the row by position, not by the row's own response: a button on top of the row takes
    // the pointer from it, and a row that stopped counting as hovered would drop its buttons the
    // moment the pointer reached one. While a name is typed the row has no buttons to mis-click.
    let over = !editing && ui.rect_contains_pointer(rect);
    let dimmed = row.shown == Some(false);
    let pill = rect.shrink2(vec2(INSET, 1.0));
    if is_selected {
        ui.painter()
            .rect_filled(pill, 6.0, kit::ACCENT.gamma_multiply(0.30));
    } else if over {
        ui.painter().rect_filled(pill, 6.0, theme::ink(12));
    }
    let color = if dimmed {
        theme::text_tertiary()
    } else {
        theme::text_primary()
    };

    // The row's buttons sit in slots numbered over the buttons it can have, so a row without a
    // lock has no gap where one would be, and nothing shifts under the pointer as buttons
    // appear: a lock or a hide stays visible, the rest show on hover.
    let buttons = row_buttons(row);
    let mut reserved = 0;
    for (index, kind) in buttons.iter().enumerate() {
        if !(over || (!editing && shows_at_rest(row, *kind))) {
            continue;
        }
        reserved = index + 1;
        let slot = button_slot(rect, index);
        let delete_tip = if folder.is_some() {
            "Delete folder"
        } else {
            "Delete"
        };
        let (icon, tip, tint, enabled) = match *kind {
            Btn::Delete if row.locked == Some(true) => (
                Icon::Trash,
                "Unlock to delete",
                theme::text_tertiary(),
                false,
            ),
            Btn::Delete => (Icon::Trash, delete_tip, theme::text_secondary(), true),
            Btn::Lock if row.locked == Some(true) => (Icon::LockFill, "Unlock", kit::ACCENT, true),
            Btn::Lock => (Icon::LockOpen, "Lock", theme::text_secondary(), true),
            Btn::Show if row.shown == Some(false) => {
                (Icon::EyeSlash, "Show", theme::text_secondary(), true)
            }
            Btn::Show => (Icon::Eye, "Hide", theme::text_secondary(), true),
        };
        let sense = if enabled {
            Sense::click()
        } else {
            Sense::hover()
        };
        let button = ui.interact(slot, response.id.with(tip), sense);
        let button = accessibility::label(button, tip).on_hover_text(tip);
        let hot = enabled && button.hovered();
        if hot {
            ui.painter().rect_filled(slot, 6.0, theme::ink(20));
        }
        icons::paint(
            ui.painter(),
            Rect::from_center_size(slot.center(), vec2(14.0, 14.0)),
            icon,
            if hot { theme::text_primary() } else { tint },
        );
        if enabled && button.clicked() {
            actions.push(match (*kind, row.key) {
                (Btn::Lock, Key::Drawing(id)) => TreeAction::ToggleLocked(id),
                (Btn::Lock, Key::Folder(id)) => TreeAction::ToggleFolderLocked(id),
                (Btn::Delete, key) => TreeAction::Delete(key),
                (_, key) => TreeAction::ToggleShown(key),
            });
        }
    }
    let right = rect.right() - INSET - 6.0 - reserved as f32 * (BUTTON + 2.0);

    // The glyph, the label and the quiet detail after it. A folder leads with its chevron, and
    // what is in a folder sits in from it.
    let icon_color = if dimmed {
        theme::text_tertiary()
    } else if is_selected {
        theme::text_primary()
    } else {
        theme::text_secondary()
    };
    let (icon_x, text_left) = if folder.is_some() {
        icons::paint(
            ui.painter(),
            Rect::from_center_size(pos2(pill.left() + 12.0, rect.center().y), vec2(10.0, 10.0)),
            if folded {
                Icon::ChevronRight
            } else {
                Icon::ChevronDown
            },
            theme::text_tertiary(),
        );
        (pill.left() + 32.0, pill.left() + 50.0)
    } else {
        let indent = if row.group.is_some() { INDENT } else { 0.0 };
        (pill.left() + 18.0 + indent, pill.left() + 36.0 + indent)
    };
    icons::paint(
        ui.painter(),
        Rect::from_center_size(pos2(icon_x, rect.center().y), vec2(ICON, ICON)),
        row_icon(row),
        icon_color,
    );
    if editing {
        let field = Rect::from_min_max(
            pos2(text_left - 6.0, rect.top() + 3.0),
            pos2((right - 2.0).max(text_left + 60.0), rect.bottom() - 3.0),
        );
        if let Some(rename) = state.renaming.as_mut() {
            rename.seen = true;
            if let Some(done) = rename_field(ui, field, rename) {
                if let Some(text) = done.filter(|text| *text != rename.original) {
                    actions.push(TreeAction::Rename(row.key, text));
                }
                state.renaming = None;
            }
        }
        accessibility::label(response, accessible_name(row));
        return;
    }
    let galley = kit::galley(
        ui,
        &row.label,
        kit::size::BODY,
        if folder.is_some() {
            kit::SEMIBOLD
        } else {
            kit::REGULAR
        },
        color,
        (right - text_left - 6.0).max(40.0),
    );
    ui.painter().galley(
        pos2(text_left, rect.center().y - galley.size().y / 2.0),
        galley.clone(),
        color,
    );
    let mut after_label = text_left + galley.size().x + 8.0;
    if row.ai && folder.is_none() {
        after_label = paint_ai_chip(ui, pos2(after_label, rect.center().y), right) + 6.0;
    }
    // A folder's quiet detail is how many drawings it holds.
    let count = row.count.to_string();
    let detail = if folder.is_some() { &count } else { &row.detail };
    if !detail.is_empty() {
        let detail_left = after_label;
        let room = right - detail_left - 6.0;
        if room > 30.0 {
            let detail = kit::galley(
                ui,
                detail,
                kit::size::SUBHEADLINE,
                kit::REGULAR,
                theme::text_tertiary(),
                room,
            );
            ui.painter().galley(
                pos2(detail_left, rect.center().y - detail.size().y / 2.0),
                detail,
                theme::text_tertiary(),
            );
        }
    }
    let response = accessibility::label(response, accessible_name(row));

    match folder {
        Some(id) if response.double_clicked() => {
            state.renaming = Some(Rename::new(row.key, &row.label));
            state.folded.remove(&id);
        }
        Some(id) if response.clicked() => {
            if !state.folded.remove(&id) {
                state.folded.insert(id);
            }
        }
        Some(_) => {}
        None if response.double_clicked() => actions.push(TreeAction::Settings(row.key)),
        None if response.clicked() => actions.push(TreeAction::Select(row.key)),
        None => {}
    }
    row_menu(ui, &response, row, folders, state, actions);
}

/// The text field a name is typed into, over the row's label. `Some(Some(text))` once it is
/// kept (Enter, or the keyboard moving elsewhere), `Some(None)` when Escape drops it.
fn rename_field(ui: &mut Ui, rect: Rect, rename: &mut Rename) -> Option<Option<String>> {
    let id = ui.id().with("object-tree-rename");
    ui.painter().rect_filled(rect, 5.0, theme::ink(12));
    ui.painter().rect_stroke(
        rect,
        5.0,
        egui::Stroke::new(1.0, theme::ink(28)),
        egui::StrokeKind::Inside,
    );
    if !rename.focused {
        rename.focused = true;
        ui.memory_mut(|memory| memory.request_focus(id));
        // The whole text selected, so typing replaces it.
        let mut edit = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
        let end = egui::text::CCursor::new(rename.text.chars().count());
        edit.cursor.set_char_range(Some(egui::text::CCursorRange::two(
            egui::text::CCursor::new(0),
            end,
        )));
        edit.store(ui.ctx(), id);
    }
    let edit = egui::TextEdit::singleline(&mut rename.text)
        .id(id)
        .frame(egui::Frame::NONE)
        .char_limit(MAX_NAME_CHARS)
        .font(egui::FontId::proportional(kit::size::BODY))
        .margin(egui::Margin::symmetric(6, 0))
        .vertical_align(Align::Center)
        .desired_width(rect.width());
    let response = ui.put(rect, edit);
    accessibility::label(response.clone(), "Name");
    if !response.lost_focus() {
        return None;
    }
    let escaped = ui.input(|input| input.key_pressed(egui::Key::Escape));
    Some((!escaped).then(|| rename.text.clone()))
}

/// A small gray "AI" tag, hairline-framed, whose left edge is at `at.x`, vertically centred on
/// `at.y`; nothing is drawn when it would not fit before `right`. Returns where it ends (where
/// it started when it was not drawn).
fn paint_ai_chip(ui: &Ui, at: Pos2, right: f32) -> f32 {
    let text = kit::galley(
        ui,
        "AI",
        kit::size::CAPTION,
        kit::SEMIBOLD,
        theme::text_secondary(),
        40.0,
    );
    let size = text.size() + vec2(8.0, 2.0);
    if at.x + size.x > right {
        return at.x;
    }
    let chip = Rect::from_min_size(pos2(at.x, at.y - size.y / 2.0), size);
    ui.painter().rect_stroke(
        chip,
        3.0,
        egui::Stroke::new(1.0, theme::border()),
        egui::StrokeKind::Inside,
    );
    ui.painter().galley(
        pos2(chip.left() + 4.0, chip.center().y - text.size().y / 2.0),
        text,
        theme::text_secondary(),
    );
    chip.right()
}

/// What a row's menu offers: a drawing is renamed, filed and reordered; a folder renamed and
/// dissolved; everything else but the symbol opens its settings and can be deleted.
fn row_menu(
    ui: &mut Ui,
    response: &egui::Response,
    row: &Row,
    folders: &[Folder],
    state: &mut TreeState,
    actions: &mut Vec<TreeAction>,
) {
    const REORDER: [(&str, i32); 4] = [
        ("Bring forward", 1),
        ("Send backward", -1),
        ("Bring to front", i32::MAX / 2),
        ("Send to back", i32::MIN / 2),
    ];
    let widest: &[&str] = match row.key {
        Key::Folder(_) => &["Rename…", "Ungroup", "Delete folder"],
        Key::Drawing(_) => &[
            "Settings…",
            "Rename…",
            "Move to folder",
            "Remove from folder",
            "Send backward",
            "Bring to front",
            "Delete",
        ],
        _ => &["Settings…", "Delete"],
    };
    let rows: Vec<(&str, Option<&str>)> = widest.iter().map(|label| (*label, None)).collect();
    kit::fitted_context_menu(ui, response, &rows, |ui| {
        let readable = readable(row);
        if !matches!(row.key, Key::Symbol | Key::Folder(_))
            && kit::menu_item(
                ui,
                Icon::Sliders,
                "Settings…",
                row.locked != Some(true) && readable,
                false,
            )
        {
            actions.push(TreeAction::Settings(row.key));
            ui.close();
        }
        if matches!(row.key, Key::Drawing(_) | Key::Folder(_))
            && kit::menu_item(ui, Icon::Pencil, "Rename…", readable, false)
        {
            state.renaming = Some(Rename::new(row.key, &row.label));
            ui.close();
        }
        match row.key {
            Key::Drawing(id) => {
                move_menu(ui, row, id, folders, readable, actions);
                kit::menu_separator(ui);
                for (label, step) in REORDER {
                    if kit::menu_item(ui, Icon::Layers, label, readable, false) {
                        actions.push(TreeAction::Reorder(id, step));
                        ui.close();
                    }
                }
            }
            Key::Folder(id) => {
                if kit::menu_item(ui, Icon::Layers, "Ungroup", true, false) {
                    actions.push(TreeAction::Ungroup(id));
                    ui.close();
                }
            }
            _ => {}
        }
        if !matches!(row.key, Key::Symbol) && row.locked != Some(true) {
            kit::menu_separator(ui);
            let label = if matches!(row.key, Key::Folder(_)) {
                "Delete folder"
            } else {
                "Delete"
            };
            if kit::menu_item(ui, Icon::Trash, label, true, true) {
                actions.push(TreeAction::Delete(row.key));
                ui.close();
            }
        }
    });
}

/// A drawing's "Move to folder" submenu (the folders there are, and a new one) and, when it is in
/// one, "Remove from folder".
fn move_menu(
    ui: &mut Ui,
    row: &Row,
    id: u64,
    folders: &[Folder],
    readable: bool,
    actions: &mut Vec<TreeAction>,
) {
    let names: Vec<&str> = folders
        .iter()
        .map(|folder| folder.name.as_str())
        .chain(["New folder…"])
        .collect();
    let width = kit::menu_width_for(ui, &names, 0.0) - kit::MENU_FRAME_MARGIN;
    let parent = kit::MenuRow {
        icon: Some(Icon::Folder),
        enabled: readable,
        ..kit::MenuRow::new("Move to folder")
    };
    kit::menu_submenu(ui, parent, width, |ui| {
        for folder in folders {
            let current = row.group == Some(folder.id);
            let label = if folder.name.is_empty() {
                "Folder"
            } else {
                &folder.name
            };
            let chosen = kit::menu_row(
                ui,
                kit::MenuRow {
                    icon: Some(Icon::Folder),
                    current,
                    ..kit::MenuRow::new(label)
                },
            );
            if chosen.clicked() {
                if !current {
                    actions.push(TreeAction::MoveToFolder(id, Some(folder.id)));
                }
                ui.close();
            }
        }
        if !folders.is_empty() {
            kit::menu_separator(ui);
        }
        if kit::menu_item(ui, Icon::Plus, "New folder…", true, false) {
            actions.push(TreeAction::NewFolder(id));
            ui.close();
        }
    });
    if row.group.is_some() && kit::menu_item(ui, Icon::Layers, "Remove from folder", readable, false)
    {
        actions.push(TreeAction::MoveToFolder(id, None));
        ui.close();
    }
}

/// Whether a row can be changed: a drawing from a newer version (it has no tool) can only be deleted.
fn readable(row: &Row) -> bool {
    !matches!(row.key, Key::Drawing(_)) || row.tool.is_some()
}

fn heading_text(section: Section) -> &'static str {
    match section {
        Section::Symbol => "SYMBOL",
        Section::Overlays => "COMPARED SYMBOLS",
        Section::Indicators => "INDICATORS",
        Section::Drawings => "DRAWINGS",
    }
}

fn accessible_name(row: &Row) -> String {
    let kind = match row.key {
        Key::Symbol => "Symbol",
        Key::Overlay(_) => "Compared symbol",
        Key::Indicator(IndicatorKey::BuiltIn(_)) => "Indicator",
        Key::Indicator(IndicatorKey::Script(_)) => "Script",
        Key::Drawing(_) => "Drawing",
        Key::Folder(_) => "Folder",
        Key::Heading(_) => "",
    };
    let mut name = format!("{kind} {}", row.label);
    if row.shown == Some(false) {
        name.push_str(", hidden");
    }
    if row.locked == Some(true) {
        name.push_str(", locked");
    }
    name
}

/// Where the rows were drawn last, for the tests that click them.
#[cfg(test)]
mod probe {
    use super::Key;
    use eframe::egui::Rect;
    use std::cell::RefCell;

    thread_local! {
        static ROWS: RefCell<Vec<(Key, Rect)>> = const { RefCell::new(Vec::new()) };
    }

    pub fn record(key: Key, rect: Rect) {
        ROWS.with(|rows| {
            let mut rows = rows.borrow_mut();
            rows.retain(|(existing, _)| *existing != key);
            rows.push((key, rect));
        });
    }

    pub fn rect_of(key: Key) -> Option<Rect> {
        ROWS.with(|rows| {
            rows.borrow()
                .iter()
                .find(|(existing, _)| *existing == key)
                .map(|(_, rect)| *rect)
        })
    }

    pub fn clear() {
        ROWS.with(|rows| rows.borrow_mut().clear());
    }
}

#[cfg(test)]
mod tests;
