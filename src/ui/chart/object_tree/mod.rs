//! The Object Tree: the chart's symbol, indicators, scripts and drawings as a list you can
//! select, show or hide, lock, reorder and delete from.
//!
//! A docked panel over `model::chart::object_tree`'s rows: a toolbar, a filter field, and collapsible
//! sections whose rows carry the glyph of what they are. It owns nothing: selecting a drawing
//! here is selecting it on the chart (the workspace's one selection), and every change is
//! returned as a [`TreeAction`] for the workspace to apply through the same paths the chart's own
//! controls use. Only the rows on screen are laid out.

mod drag;
mod layout_view;

use crate::i18n::{tr, tr_n};
use crate::model::BuiltIn;
use crate::model::chart::object_tree::{
    IndicatorKey, Key, Row, Section, draggable, drop_over, siblings,
};
use crate::model::chart::tree_select::{self, Click};
use crate::model::drawings::arrange::{self, Moving, Place};
use crate::model::drawings::label::{Folder, MAX_NAME_CHARS};
use crate::model::drawings::layout::{self, Removal, Symbol};
use crate::ui::icons::{self, Icon};
use crate::ui::workspace::tool_sidebar::tool_icon;
use crate::ui::{accessibility, kit, shortcut, theme};
use drag::{Drag, Hold};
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
    /// The row being carried to a new place in its stack.
    pub dragging: Option<Key>,
    /// The folders folded away, by id. Not kept across sessions.
    pub folded: HashSet<u64>,
    /// The name being typed into a row, if any.
    pub renaming: Option<Rename>,
    /// The row a Shift-click counts from: the last one clicked without Shift.
    anchor: Option<u64>,
    /// The drawing rows as listed this frame, top to bottom: what a Shift-click ranges over.
    order: Vec<u64>,
    /// Rows being dragged, and where they would land.
    drag: Option<Drag>,
    /// The last click that selected a drawing, and when: a slow second click on its name renames it.
    last_click: Option<(Key, f64)>,
    /// Whether the panel lists the layout's drawings by symbol instead of the tree.
    pub managing: bool,
    /// While `managing`: list the old drawings by age instead of every drawing.
    pub old: bool,
    /// How old "Manage old drawings" starts at, in days; 0 is the default.
    pub age: i64,
    /// How "Manage layout drawings" orders its list.
    pub sort: layout::Sort,
    /// The time now (unix seconds), for the ages: the owner fills it each frame while `managing`.
    pub now: i64,
    /// The layout's drawings by symbol: the owner fills it each frame while `managing`.
    pub layout: Vec<Symbol>,
    /// The symbols of that list that are opened (market keys).
    layout_open: HashSet<String>,
    /// A removal waiting for the answer to "Remove drawings?".
    removing: Option<Removal>,
}

impl TreeState {
    /// The age "Manage old drawings" lists from, in days.
    fn age_days(&self) -> i64 {
        if self.age == 0 {
            layout::DEFAULT_AGE
        } else {
            self.age
        }
    }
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
    /// A Ctrl, Shift or select-all click: these drawings, and no others, are the selection.
    SelectMany(Vec<u64>),
    /// Rows were dropped: file them and restack them as the drop says, as one step.
    Move(Moving, Place),
    /// Start a folder with these drawings in it and open its name for typing.
    Group(Vec<u64>),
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
    /// Drawings of the layout were removed from "Manage layout drawings", and confirmed.
    Remove(Removal),
    /// A row was dropped into another's place: `key` takes the place of `over`, both of the same
    /// kind (a drawing, a compared market or a script).
    Drop {
        key: Key,
        over: Key,
    },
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
                    && row
                        .group
                        .is_none_or(|folder| !state.folded.contains(&folder)))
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
    toolbar(ui, title, state, selected, &mut actions);
    kit::divider(ui);
    if state.managing {
        layout_view::show(ui, state, &mut actions);
        return actions;
    }
    ui.add_space(10.0);
    search(ui, state);
    ui.add_space(8.0);

    let filtering = !state.filter.trim().is_empty();
    if rows.is_empty() {
        state.drag = None;
        no_matches(ui, state);
        return actions;
    }
    keys(ui, state, rows, selected, &mut actions);
    let list = visible(rows, state, filtering);
    state.order = list
        .iter()
        .filter_map(|row| match row.key {
            Key::Drawing(id) => Some(id),
            _ => None,
        })
        .collect();
    if let Some(drag) = &mut state.drag {
        drag.over = None;
        drag.rows_bottom = 0.0;
    }
    let list_height = (list.len() as f32 * ROW_HEIGHT).min(ui.available_height());
    let area = ui
        .scope(|ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            egui::ScrollArea::vertical()
                .id_salt("object-tree-rows")
                .auto_shrink([false, true])
                .max_height(list_height)
                .show_rows(ui, ROW_HEIGHT, list.len(), |ui, range| {
                    if state.drag.is_some() {
                        scroll_at_the_edge(ui);
                    }
                    if state.dragging.is_some() {
                        scroll_towards_pointer(ui);
                    }
                    for row in &list[range] {
                        if let Key::Heading(section) = row.key {
                            heading(ui, row, section, state, filtering);
                        } else {
                            row_ui(ui, row, state, folders, selected, filtering, &mut actions);
                        }
                    }
                })
        })
        .inner;
    drop_rows(ui, state, area.inner_rect, &mut actions);
    // A name being typed into a row that is no longer drawn (scrolled away, folded, filtered out,
    // deleted) is dropped, not left holding the keyboard.
    if let Some(rename) = &mut state.renaming {
        if rename.seen {
            rename.seen = false;
        } else {
            state.renaming = None;
        }
    }
    if let Some(key) = state.dragging {
        let rows_area = RowsArea {
            rect: area.inner_rect,
            scrolled: area.state.offset.y,
        };
        if !carry(ui, &rows_area, rows, &list, key, &mut actions) {
            state.dragging = None;
        }
    }
    if only_the_symbol(rows) && !filtering {
        hint(ui);
    }
    actions
}

// MARK: Keys and drags

/// The keys the tree answers while the pointer is over it and no text field has the keyboard:
/// Ctrl+A selects every drawing, Ctrl+G files the selected ones in a new folder, Escape ends a
/// drag, or else clears the selection.
fn keys(
    ui: &mut Ui,
    state: &mut TreeState,
    rows: &[Row],
    selected: &[u64],
    actions: &mut Vec<TreeAction>,
) {
    if state.drag.is_some() {
        if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
            state.drag = None;
        }
        return;
    }
    if !ui.rect_contains_pointer(ui.max_rect()) || ui.ctx().egui_wants_keyboard_input() {
        return;
    }
    if ui.input_mut(|input| shortcut::SELECT_ALL.consume(input)) {
        let every = rows.iter().filter_map(|row| match row.key {
            Key::Drawing(id) if row.tool.is_some() => Some(id),
            _ => None,
        });
        actions.push(TreeAction::SelectMany(every.collect()));
    } else if !selected.is_empty() && ui.input_mut(|input| shortcut::GROUP_DRAWINGS.consume(input))
    {
        actions.push(TreeAction::Group(selected.to_vec()));
    } else if !selected.is_empty() && ui.input(|input| input.key_pressed(egui::Key::Escape)) {
        state.anchor = None;
        actions.push(TreeAction::SelectMany(Vec::new()));
    }
}

/// While rows are dragged, scrolls the list when the pointer is near its top or bottom edge.
fn scroll_at_the_edge(ui: &Ui) {
    let Some(pointer) = ui.input(|input| input.pointer.latest_pos()) else {
        return;
    };
    let view = ui.clip_rect();
    let step = drag::edge_scroll(pointer.y, view.top(), view.bottom());
    if step != 0.0 {
        ui.scroll_with_delta(vec2(0.0, step));
    }
    ui.ctx().request_repaint();
}

/// Starts a drag of what `row` stands for: the selected drawings when it is one of them, else
/// the row alone (which becomes the selection).
fn start_drag(state: &mut TreeState, row: &Row, selected: &[u64], actions: &mut Vec<TreeAction>) {
    let (moving, text) = match row.key {
        Key::Folder(id) => (Moving::Folder(id), row.label.clone()),
        Key::Drawing(id) if selected.contains(&id) && selected.len() > 1 => (
            Moving::Drawings(selected.to_vec()),
            format!("{} drawings", selected.len()),
        ),
        Key::Drawing(id) => {
            actions.push(TreeAction::Select(row.key));
            state.anchor = Some(id);
            (Moving::Drawings(vec![id]), row.label.clone())
        }
        _ => return,
    };
    state.drag = Some(Drag {
        moving,
        text,
        over: None,
        rows_bottom: 0.0,
    });
}

/// Notes where a dragged row would land if the pointer is over `rect`, the row's own rectangle,
/// and draws the mark that says so.
fn drag_over(ui: &Ui, state: &mut TreeState, row: &Row, rect: Rect, pill: Rect) {
    let Some(drag) = state.drag.as_mut() else {
        return;
    };
    drag.rows_bottom = drag.rows_bottom.max(rect.bottom());
    let Some(pointer) = ui.input(|input| input.pointer.latest_pos()) else {
        return;
    };
    if !rect.contains(pointer) {
        return;
    }
    let fraction = (pointer.y - rect.top()) / rect.height();
    let Some(place) = drag::place_for(row, fraction, &drag.moving) else {
        return;
    };
    drag.over = Some(place);
    let indent = if row.group.is_some() { INDENT } else { 0.0 };
    match place {
        Place::Above(_) | Place::AboveFolder(_) => {
            drag::paint_line(ui, pill.left() + indent, pill.right(), rect.top());
        }
        Place::Below(_) => drag::paint_line(ui, pill.left() + indent, pill.right(), rect.bottom()),
        Place::Into(_) | Place::Out => drag::paint_onto(ui, pill),
        Place::Bottom => {}
    }
}

/// Ends a drag when the button is let go: the drop is returned as an action, over a row or, below
/// the last row, as "to the back, out of any folder". A drag also paints its chip and the
/// closing line.
fn drop_rows(ui: &mut Ui, state: &mut TreeState, list: Rect, actions: &mut Vec<TreeAction>) {
    let Some(drag) = state.drag.as_mut() else {
        return;
    };
    let pointer = ui.input(|input| input.pointer.latest_pos());
    let below = Rect::from_min_max(
        pos2(list.left(), drag.rows_bottom.max(list.top())),
        ui.max_rect().right_bottom(),
    );
    if drag.over.is_none()
        && pointer.is_some_and(|at| below.contains(at))
        && arrange::allowed(&drag.moving, &Place::Bottom, &|_| None)
    {
        drag.over = Some(Place::Bottom);
        drag::paint_line(ui, list.left() + INSET, list.right() - INSET, list.bottom());
    }
    drag::paint_ghost(ui, &drag.text);
    ui.ctx().request_repaint();
    if ui.input(|input| input.pointer.any_down()) {
        return;
    }
    if let Some(done) = state.drag.take()
        && let Some(place) = done.over
    {
        actions.push(TreeAction::Move(done.moving, place));
    }
}

fn toolbar(
    ui: &mut Ui,
    title: &str,
    state: &mut TreeState,
    selected: &[u64],
    actions: &mut Vec<TreeAction>,
) {
    let width = ui.available_width();
    ui.allocate_ui_with_layout(
        vec2(width, TOOLBAR_HEIGHT),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
            if state.managing {
                ui.add_space(8.0);
                let back = icons::button(
                    ui,
                    Icon::ChevronLeft,
                    26.0,
                    theme::text_secondary(),
                    "Back to the object tree",
                );
                if back.clicked() {
                    state.managing = false;
                    state.old = false;
                    state.removing = None;
                }
            } else {
                ui.add_space(16.0);
            }
            ui.label(kit::text(
                if state.old {
                    tr!("Manage old drawings")
                } else if state.managing {
                    tr!("Manage layout drawings")
                } else {
                    tr!("Object tree")
                },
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
                    tr!("Close object tree"),
                );
                if close.clicked() {
                    actions.push(TreeAction::Close);
                }
                ui.add_space(2.0);
                if !state.managing {
                    let manage = icons::button(
                        ui,
                        Icon::Layers,
                        26.0,
                        theme::text_secondary(),
                        "Manage layout drawings",
                    );
                    if manage.clicked() {
                        state.managing = true;
                    }
                    let old = icons::button(
                        ui,
                        Icon::Clock,
                        26.0,
                        theme::text_secondary(),
                        "Manage old drawings",
                    );
                    if old.clicked() {
                        state.managing = true;
                        state.old = true;
                    }
                    let (tip, tint) = if selected.is_empty() {
                        (
                            "New folder: select drawings to put in it",
                            theme::text_tertiary(),
                        )
                    } else {
                        ("New folder from the selection", theme::text_secondary())
                    };
                    let folder = icons::button(ui, Icon::Folder, 26.0, tint, tip);
                    if folder.clicked() && !selected.is_empty() {
                        actions.push(TreeAction::Group(selected.to_vec()));
                    }
                }
                // What the tree is of, quietly, in the space between.
                if state.managing {
                    return;
                }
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
        .hint_text(tr!("Filter objects"))
        .font(egui::FontId::proportional(kit::size::BODY))
        .margin(egui::Margin::ZERO)
        .vertical_align(Align::Center)
        .desired_width(field.width());
    let response = ui.put(field, edit);
    accessibility::label(response, tr!("Filter objects"));
    if !state.filter.is_empty() {
        let slot =
            Rect::from_center_size(pos2(well.right() - 15.0, well.center().y), vec2(22.0, 22.0));
        let clear = ui.interact(slot, id.with("clear"), Sense::click());
        let clear =
            accessibility::label(clear, tr!("Clear filter")).on_hover_text(tr!("Clear filter"));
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
            tr!("No matches"),
            kit::size::HEADLINE,
            kit::SEMIBOLD,
            theme::text_secondary(),
        ));
        ui.add_space(2.0);
        ui.label(kit::text(
            tr!("Nothing on this chart matches the filter."),
            kit::size::SUBHEADLINE,
            kit::REGULAR,
            theme::text_tertiary(),
        ));
        ui.add_space(10.0);
        if kit::push_button(ui, None, tr!("Clear filter"), true).clicked() {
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
            tr!("Nothing else here yet"),
            kit::size::BODY,
            kit::SEMIBOLD,
            theme::text_secondary(),
        ));
        ui.add_space(2.0);
        ui.add(
            egui::Label::new(kit::text(
                tr!("Draw with the tools on the left or add an indicator, and it is listed here."),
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
    if !filtering && state.drag.is_none() && ui.rect_contains_pointer(rect) {
        ui.painter().rect_filled(pill, 6.0, theme::ink(8));
    }
    if section == Section::Drawings && !filtering {
        drag_over(ui, state, row, rect, pill);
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
    let description = if folded {
        tr_n!(
            row.count,
            "{label}, {count} item, collapsed",
            "{label}, {count} items, collapsed",
            label = row.label
        )
    } else {
        tr_n!(
            row.count,
            "{label}, {count} item, expanded",
            "{label}, {count} items, expanded",
            label = row.label
        )
    };
    let response = accessibility::label(response, description);
    if !filtering && response.clicked() {
        if folded {
            state.collapsed.remove(&section);
        } else {
            state.collapsed.insert(section);
        }
    }
}

// MARK: Reordering

/// Where the rows are on screen: their viewport and how far the list is scrolled. The one place
/// that knows a row's place: the list is shown with no spacing, so `show_rows` lays row `n` at
/// `n * ROW_HEIGHT`, and both the drop and its line are measured here.
struct RowsArea {
    rect: Rect,
    scrolled: f32,
}

impl RowsArea {
    /// Where the top of list row `index` is on screen; `index == len` is the bottom of the last.
    fn row_top(&self, index: usize) -> f32 {
        self.rect.top() - self.scrolled + index as f32 * ROW_HEIGHT
    }

    /// The row boundary nearest `pointer`, as an index into the list (0 is above the first row),
    /// when the pointer is over the list: inside its viewport, or just beside it.
    fn line_at(&self, pointer: Pos2) -> Option<usize> {
        let over = pointer.x >= self.rect.left() - DROP_REACH
            && pointer.x <= self.rect.right() + DROP_REACH
            && pointer.y >= self.rect.top()
            && pointer.y <= self.rect.bottom();
        over.then(|| ((pointer.y - self.rect.top() + self.scrolled) / ROW_HEIGHT).round() as usize)
    }
}

/// How near the viewport's top or bottom a carried row scrolls the list, and how fast (points a
/// second).
const SCROLL_EDGE: f32 = 28.0;
const SCROLL_SPEED: f32 = 480.0;
/// How far beside the list a drop still counts; further out it is let go of, which cancels.
const DROP_REACH: f32 = 12.0;
/// How long, in seconds, a finger rests on a row to pick it up (a finger that moves is scrolling).
const LONG_PRESS: f64 = 0.4;

/// Where the pointer is for a carried row. A finger that has just lifted has no pointer position,
/// but still has the place it lifted from.
fn pointer_of(ui: &Ui) -> Option<Pos2> {
    ui.input(|input| input.pointer.interact_pos())
}

/// Picks the row `key` up under a press that is on it. A mouse takes it as soon as it moves; a
/// finger moving over a row is scrolling the list, so it scrolls and only a finger that rests on the
/// row picks it up.
fn grab(ui: &Ui, response: &egui::Response, key: Key, state: &mut TreeState) {
    if state.dragging.is_some() {
        return;
    }
    if !ui.input(|input| input.any_touches()) {
        if response.drag_started_by(egui::PointerButton::Primary) {
            state.dragging = Some(key);
        }
        return;
    }
    if response.dragged() {
        // Under the finger, not eased towards it.
        ui.scroll_with_delta_animation(response.drag_delta(), egui::style::ScrollAnimation::none());
    } else if response.is_pointer_button_down_on() {
        let held = ui.input(|input| {
            input
                .pointer
                .press_start_time()
                .map_or(0.0, |start| input.time - start)
        });
        if held >= LONG_PRESS {
            state.dragging = Some(key);
        } else {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(LONG_PRESS - held));
        }
    }
}

/// Scrolls the list while a carried row is held near its top or bottom edge.
fn scroll_towards_pointer(ui: &mut Ui) {
    let Some(pointer) = pointer_of(ui) else {
        return;
    };
    let view = ui.clip_rect();
    let step = ui.input(|input| input.stable_dt) * SCROLL_SPEED;
    let delta = if pointer.y < view.top() + SCROLL_EDGE {
        step
    } else if pointer.y > view.bottom() - SCROLL_EDGE {
        -step
    } else {
        return;
    };
    ui.scroll_with_delta(vec2(0.0, delta));
    ui.ctx().request_repaint();
}

/// Follows the carried row `key` while the button is down, with a line where it would land, and
/// reports the drop when it is let go over the list. Returns whether the drag goes on.
fn carry(
    ui: &Ui,
    area: &RowsArea,
    rows: &[Row],
    list: &[&Row],
    key: Key,
    actions: &mut Vec<TreeAction>,
) -> bool {
    let stack = siblings(rows, key);
    let Some(first) = stack
        .first()
        .and_then(|top| list.iter().position(|row| row.key == *top))
    else {
        // The row went away, or was folded away, under the pointer.
        return false;
    };
    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    // The line nearest the pointer among the stack's lines (0 above its first row): over another
    // section of the list it is the stack's end, over anything outside the list there is none.
    let gap = pointer_of(ui)
        .and_then(|pointer| area.line_at(pointer))
        .map(|line| line.saturating_sub(first).min(stack.len()));
    let landing = gap.and_then(|gap| drop_over(&stack, key, gap).map(|over| (gap, over)));
    if let Some((gap, _)) = landing {
        let y = area.row_top(first + gap);
        ui.painter_at(area.rect).line_segment(
            [
                pos2(area.rect.left() + INSET, y),
                pos2(area.rect.right() - INSET, y),
            ],
            egui::Stroke::new(2.0, theme::text_primary()),
        );
    }
    if ui.input(|input| input.pointer.primary_down()) {
        return true;
    }
    if let Some((_, over)) = landing {
        actions.push(TreeAction::Drop { key, over });
    }
    false
}

/// The buttons a row can have, rightmost first.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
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
    filtering: bool,
    actions: &mut Vec<TreeAction>,
) {
    let width = ui.available_width();
    let is_selected = matches!(row.key, Key::Drawing(id) if selected.contains(&id));
    let folder = match row.key {
        Key::Folder(id) => Some(id),
        _ => None,
    };
    let folded = folder.is_some_and(|id| state.folded.contains(&id));
    let editing = state
        .renaming
        .as_ref()
        .is_some_and(|rename| rename.key == row.key);
    let drags = matches!(row.key, Key::Drawing(_) | Key::Folder(_)) && readable(row);
    // Compared markets and scripts are carried by origin's rule, in an unfiltered list.
    let movable = !drags && draggable(row) && !filtering;
    let sense = if (drags && !editing) || movable {
        Sense::click_and_drag()
    } else {
        Sense::click()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(width, ROW_HEIGHT), sense);
    #[cfg(test)]
    probe::record(row.key, rect);
    if movable {
        grab(ui, &response, row.key, state);
    }
    let carried = state.dragging == Some(row.key);
    // Over the row by position, not by the row's own response: a button on top of the row takes
    // the pointer from it, and a row that stopped counting as hovered would drop its buttons the
    // moment the pointer reached one. While a name is typed the row has no buttons to mis-click.
    let over = !editing
        && state.drag.is_none()
        && state.dragging.is_none()
        && ui.rect_contains_pointer(rect);
    let dimmed = row.shown == Some(false)
        || carried
        || state.drag.as_ref().is_some_and(|drag| drag.covers(row));
    let pill = rect.shrink2(vec2(INSET, 1.0));
    if is_selected {
        ui.painter()
            .rect_filled(pill, 6.0, kit::ACCENT.gamma_multiply(0.30));
    } else if over {
        ui.painter().rect_filled(pill, 6.0, theme::ink(12));
    }
    drag_over(ui, state, row, rect, pill);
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
            tr!("Delete folder")
        } else {
            tr!("Delete")
        };
        let (icon, tip, tint, enabled) = match *kind {
            Btn::Delete if row.locked == Some(true) => (
                Icon::Trash,
                tr!("Unlock to delete"),
                theme::text_tertiary(),
                false,
            ),
            Btn::Delete => (Icon::Trash, delete_tip, theme::text_secondary(), true),
            Btn::Lock if row.locked == Some(true) => {
                (Icon::LockFill, tr!("Unlock"), kit::ACCENT, true)
            }
            Btn::Lock => (Icon::LockOpen, tr!("Lock"), theme::text_secondary(), true),
            Btn::Show if row.shown == Some(false) => {
                (Icon::EyeSlash, tr!("Show"), theme::text_secondary(), true)
            }
            Btn::Show => (Icon::Eye, tr!("Hide"), theme::text_secondary(), true),
        };
        let sense = if enabled {
            Sense::click()
        } else {
            Sense::hover()
        };
        let button = ui.interact(slot, response.id.with(*kind), sense);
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
    let detail = if folder.is_some() {
        &count
    } else {
        &row.detail
    };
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
    // egui calls a press held past its click time a drag even when the pointer never moved: that
    // is the hold that renames, so a drag starts only once the pointer has moved.
    let moved = ui.input(|input| {
        input
            .pointer
            .press_origin()
            .zip(input.pointer.latest_pos())
            .is_some_and(|(origin, at)| origin.distance(at) > drag::HOLD_SLOP)
    });
    if drags && state.drag.is_none() && moved && response.dragged_by(egui::PointerButton::Primary) {
        start_drag(state, row, selected, actions);
    }
    let label_rect = Rect::from_min_size(
        pos2(text_left, rect.center().y - galley.size().y / 2.0),
        galley.size(),
    )
    .expand(4.0);
    if drags && state.drag.is_none() && held(ui, label_rect) {
        state.renaming = Some(Rename::new(row.key, &row.label));
        state.last_click = None;
        return;
    }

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
        None if response.clicked() => {
            let on_label = ui
                .input(|input| input.pointer.interact_pos())
                .is_some_and(|at| label_rect.contains(at));
            click_row(ui, state, row, selected, is_selected && on_label, actions);
        }
        None => {}
    }
    // A row held down to be carried is not asking for its menu, which a long touch would open.
    if !carried {
        row_menu(ui, &response, row, folders, selected, state, actions);
    }
}

/// Whether the name has been pressed, in place, long enough to become a text field. Asks for a
/// repaint when the time is up.
fn held(ui: &Ui, label: Rect) -> bool {
    let (down, origin, start, now, at) = ui.input(|input| {
        (
            input.pointer.primary_down(),
            input.pointer.press_origin(),
            input.pointer.press_start_time(),
            input.time,
            input.pointer.latest_pos(),
        )
    });
    let (true, Some(origin), Some(start), Some(at)) = (down, origin, start, at) else {
        return false;
    };
    if !label.contains(origin) {
        return false;
    }
    match drag::hold(start, now, at.distance(origin)) {
        Hold::Ready => true,
        Hold::Waiting(left) => {
            ui.ctx().request_repaint_after_secs(left as f32);
            false
        }
        Hold::Broken => false,
    }
}

/// What a click on a (non-folder) row selects. Ctrl (Cmd) toggles a drawing, Shift ranges from the
/// anchor, a plain click selects it alone; a second, slow click on the name of a selected drawing
/// (`on_selected_name`) types a new name instead.
fn click_row(
    ui: &Ui,
    state: &mut TreeState,
    row: &Row,
    selected: &[u64],
    on_selected_name: bool,
    actions: &mut Vec<TreeAction>,
) {
    let Key::Drawing(id) = row.key else {
        actions.push(TreeAction::Select(row.key));
        return;
    };
    let (modifiers, now) = ui.input(|input| (input.modifiers, input.time));
    let keys = Click {
        toggle: modifiers.command,
        range: modifiers.shift,
    };
    if keys.toggle || keys.range {
        let (next, anchor) = tree_select::click(selected, &state.order, state.anchor, id, keys);
        state.anchor = anchor;
        state.last_click = None;
        actions.push(TreeAction::SelectMany(next));
        return;
    }
    let slow = on_selected_name
        && readable(row)
        && state
            .last_click
            .is_some_and(|(key, at)| key == row.key && drag::is_slow_click(at, now));
    if slow {
        state.renaming = Some(Rename::new(row.key, &row.label));
        state.last_click = None;
        return;
    }
    state.anchor = Some(id);
    state.last_click = Some((row.key, now));
    actions.push(TreeAction::Select(row.key));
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
        edit.cursor
            .set_char_range(Some(egui::text::CCursorRange::two(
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
    accessibility::label(response.clone(), tr!("Name"));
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
    selected: &[u64],
    state: &mut TreeState,
    actions: &mut Vec<TreeAction>,
) {
    let reorder: [(&str, i32); 4] = [
        (tr!("Bring forward"), 1),
        (tr!("Send backward"), -1),
        (tr!("Bring to front"), i32::MAX / 2),
        (tr!("Send to back"), i32::MIN / 2),
    ];
    let widest: &[&str] = match row.key {
        Key::Folder(_) => &[tr!("Rename…"), tr!("Ungroup"), tr!("Delete folder")],
        Key::Drawing(_) => &[
            tr!("Settings…"),
            tr!("Rename…"),
            tr!("Move to folder"),
            tr!("Group into folder"),
            tr!("Remove from folder"),
            tr!("Send backward"),
            tr!("Bring to front"),
            tr!("Delete"),
        ],
        _ => &[tr!("Settings…"), tr!("Delete")],
    };
    let rows: Vec<(&str, Option<&str>)> = widest.iter().map(|label| (*label, None)).collect();
    kit::fitted_context_menu(ui, response, &rows, |ui| {
        let readable = readable(row);
        if !matches!(row.key, Key::Symbol | Key::Folder(_))
            && kit::menu_item(
                ui,
                Icon::Sliders,
                tr!("Settings…"),
                row.locked != Some(true) && readable,
                false,
            )
        {
            actions.push(TreeAction::Settings(row.key));
            ui.close();
        }
        if matches!(row.key, Key::Drawing(_) | Key::Folder(_))
            && kit::menu_item(ui, Icon::Pencil, tr!("Rename…"), readable, false)
        {
            state.renaming = Some(Rename::new(row.key, &row.label));
            ui.close();
        }
        match row.key {
            Key::Drawing(id) => {
                move_menu(ui, row, id, folders, readable, actions);
                if kit::menu_item(ui, Icon::Folder, tr!("Group into folder"), readable, false) {
                    let ids = if selected.contains(&id) {
                        selected.to_vec()
                    } else {
                        vec![id]
                    };
                    actions.push(TreeAction::Group(ids));
                    ui.close();
                }
                kit::menu_separator(ui);
                for (label, step) in reorder {
                    if kit::menu_item(ui, Icon::Layers, label, readable, false) {
                        actions.push(TreeAction::Reorder(id, step));
                        ui.close();
                    }
                }
            }
            Key::Folder(id) if kit::menu_item(ui, Icon::Layers, tr!("Ungroup"), true, false) => {
                actions.push(TreeAction::Ungroup(id));
                ui.close();
            }
            _ => {}
        }
        if !matches!(row.key, Key::Symbol) && row.locked != Some(true) {
            kit::menu_separator(ui);
            let label = if matches!(row.key, Key::Folder(_)) {
                tr!("Delete folder")
            } else {
                tr!("Delete")
            };
            if kit::menu_item(ui, Icon::Trash, label, true, true) {
                actions.push(TreeAction::Delete(row.key));
                ui.close();
            }
        }
    });
}

/// A drawing's tr!("Move to folder") submenu (the folders there are, and a new one) and, when it is in
/// one, tr!("Remove from folder").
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
        .chain([tr!("New folder…")])
        .collect();
    let width = kit::menu_width_for(ui, &names, 0.0) - kit::MENU_FRAME_MARGIN;
    let parent = kit::MenuRow {
        icon: Some(Icon::Folder),
        enabled: readable,
        ..kit::MenuRow::new(tr!("Move to folder"))
    };
    kit::menu_submenu(ui, parent, width, |ui| {
        for folder in folders {
            let current = row.group == Some(folder.id);
            let label = if folder.name.is_empty() {
                tr!("Folder")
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
        if kit::menu_item(ui, Icon::Plus, tr!("New folder…"), true, false) {
            actions.push(TreeAction::NewFolder(id));
            ui.close();
        }
    });
    if row.group.is_some()
        && kit::menu_item(ui, Icon::Layers, tr!("Remove from folder"), readable, false)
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
        Section::Symbol => tr!("SYMBOL"),
        Section::Overlays => tr!("COMPARED SYMBOLS"),
        Section::Indicators => tr!("INDICATORS"),
        Section::Drawings => tr!("DRAWINGS"),
    }
}

fn accessible_name(row: &Row) -> String {
    let kind = match row.key {
        Key::Symbol => tr!("Symbol"),
        Key::Overlay(_) => tr!("Compared symbol"),
        Key::Indicator(IndicatorKey::BuiltIn(_)) => tr!("Indicator"),
        Key::Indicator(IndicatorKey::Script(_)) => tr!("Script"),
        Key::Drawing(_) => tr!("Drawing"),
        Key::Folder(_) => tr!("Folder"),
        Key::Heading(_) => "",
    };
    let name = tr!("{kind} {label}", kind = kind, label = row.label);
    match (row.shown == Some(false), row.locked == Some(true)) {
        (false, false) => name,
        (true, false) => tr!("{name}, hidden", name = name),
        (false, true) => tr!("{name}, locked", name = name),
        (true, true) => tr!("{name}, hidden, locked", name = name),
    }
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
