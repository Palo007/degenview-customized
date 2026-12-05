//! "Manage layout drawings": the drawings of every symbol in the layout, symbol by symbol, in
//! place of the tree. A symbol or a single drawing can be removed after a confirmation.

use super::{BUTTON, INSET, ROW_HEIGHT, TreeAction, TreeState, button_slot, kit, theme};
use crate::model::drawings::layout::{self, Entry, Removal, Symbol};
use crate::ui::accessibility;
use crate::ui::icons::{self, Icon};
use eframe::egui::{self, Id, Rect, Sense, Ui, pos2, vec2};
use kit::{Confirm, ConfirmOutcome};

/// One block of the list: an optional heading and the symbols under it.
struct Group {
    heading: Option<&'static str>,
    symbols: Vec<Symbol>,
    /// Whether its removals name drawings one by one (a filtered list) or by symbol.
    scoped: bool,
}

/// What the list shows now: every drawing, or the old ones by age and the ones of unknown age.
fn groups(state: &TreeState) -> Vec<Group> {
    if state.old {
        let days = state.age_days();
        vec![
            Group {
                heading: None,
                symbols: layout::older_than(&state.layout, state.now, days),
                scoped: true,
            },
            Group {
                heading: Some("Unknown age"),
                symbols: layout::unknown_age(&state.layout),
                scoped: true,
            },
        ]
    } else {
        vec![Group {
            heading: None,
            symbols: layout::sorted(&state.layout, state.sort),
            scoped: false,
        }]
    }
}

pub(super) fn show(ui: &mut Ui, state: &mut TreeState, actions: &mut Vec<TreeAction>) {
    if state.layout.is_empty() {
        empty(
            ui,
            "No drawings in this layout",
            "Drawings of every symbol are listed here.",
        );
        return;
    }
    controls(ui, state);
    let groups = groups(state);
    let shown: Vec<Symbol> = groups
        .iter()
        .flat_map(|g| g.symbols.iter().cloned())
        .collect();
    let count: usize = shown.iter().map(|symbol| symbol.entries.len()).sum();
    if count == 0 {
        empty(
            ui,
            &format!("No drawings older than {} days", state.age_days()),
            "Drawings you have not changed for that long are listed here.",
        );
        return;
    }
    let footer = if state.old { 44.0 } else { 0.0 };
    egui::ScrollArea::vertical()
        .id_salt("object-tree-layout")
        .max_height((ui.available_height() - footer).max(40.0))
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            for group in &groups {
                if let Some(heading) = group.heading.filter(|_| !group.symbols.is_empty()) {
                    heading_row(ui, heading);
                }
                for symbol in &group.symbols {
                    let key = format!("{}{}", group.heading.map_or("", |_| "?"), symbol.market);
                    symbol_row(ui, state, symbol, &key, group.scoped);
                    if state.layout_open.contains(&key) {
                        for entry in &symbol.entries {
                            entry_row(ui, state, symbol, entry);
                        }
                    }
                }
            }
        });
    if state.old {
        // Only drawings with a known age: those of unknown age are most of what
        // was drawn before ages were kept, so they are removed one by one.
        let dated = &groups[0].symbols;
        let dated_count: usize = dated.iter().map(|symbol| symbol.entries.len()).sum();
        if dated_count > 0 {
            remove_all(ui, state, dated, dated_count);
        }
    }
    confirm_removal(ui, state, &shown, actions);
}

/// The row of controls above the list: the age to list from, or how to sort.
fn controls(ui: &mut Ui, state: &mut TreeState) {
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
        ui.add_space(16.0);
        let label = |ui: &mut Ui, text: &str| {
            ui.label(kit::text(
                text,
                kit::size::SUBHEADLINE,
                kit::REGULAR,
                theme::text_tertiary(),
            ));
        };
        if state.old {
            label(ui, "Older than");
            let mut age = state.age_days();
            kit::segmented(ui, Id::unique("object-tree-age"), &AGE_OPTIONS, &mut age);
            state.age = age;
            label(ui, "days");
        } else {
            label(ui, "Sort by");
            let mut sort = state.sort;
            kit::segmented(
                ui,
                Id::unique("object-tree-sort"),
                &[
                    (layout::Sort::Name, "Name"),
                    (layout::Sort::Modified, "Last modified"),
                ],
                &mut sort,
            );
            state.sort = sort;
        }
    });
    ui.add_space(6.0);
}

/// The ages of `layout::AGES`, as the picker spells them.
const AGE_OPTIONS: [(i64, &str); 4] = [(30, "30"), (90, "90"), (180, "180"), (365, "365")];

/// A caption over a block of symbols.
fn heading_row(ui: &mut Ui, text: &str) {
    ui.add_space(8.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
    let galley = kit::galley(
        ui,
        text,
        kit::size::CAPTION,
        kit::SEMIBOLD,
        theme::text_tertiary(),
        rect.width() - 2.0 * INSET - 8.0,
    );
    ui.painter().galley(
        pos2(
            rect.left() + INSET + 8.0,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        theme::text_tertiary(),
    );
}

/// "Remove all N drawings", under the old list.
fn remove_all(ui: &mut Ui, state: &mut TreeState, shown: &[Symbol], count: usize) {
    ui.add_space(6.0);
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
    let pill = rect.shrink2(vec2(INSET, 1.0));
    let tip = format!("Remove all {count} drawings shown");
    let response = accessibility::label(response, &tip);
    if response.hovered() {
        ui.painter().rect_filled(pill, 6.0, theme::ink(8));
    }
    icons::paint(
        ui.painter(),
        Rect::from_center_size(pos2(pill.left() + 16.0, rect.center().y), vec2(14.0, 14.0)),
        Icon::Trash,
        theme::text_secondary(),
    );
    let galley = kit::galley(
        ui,
        &tip,
        kit::size::BODY,
        kit::MEDIUM,
        theme::text_secondary(),
        pill.width() - 40.0,
    );
    ui.painter().galley(
        pos2(pill.left() + 32.0, rect.center().y - galley.size().y / 2.0),
        galley,
        theme::text_secondary(),
    );
    if response.clicked() {
        state.removing = Some(layout::removal_of(shown));
    }
}

fn empty(ui: &mut Ui, title: &str, hint: &str) {
    ui.add_space(28.0);
    ui.vertical_centered(|ui| {
        ui.label(kit::text(
            title,
            kit::size::HEADLINE,
            kit::SEMIBOLD,
            theme::text_secondary(),
        ));
        ui.add_space(2.0);
        ui.label(kit::text(
            hint,
            kit::size::SUBHEADLINE,
            kit::REGULAR,
            theme::text_tertiary(),
        ));
    });
}

/// A symbol: a chevron, its name and source, and how many drawings it has (a trash can on hover).
fn symbol_row(ui: &mut Ui, state: &mut TreeState, symbol: &Symbol, key: &str, scoped: bool) {
    let open = state.layout_open.contains(key);
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
    let pill = rect.shrink2(vec2(INSET, 1.0));
    let over = ui.rect_contains_pointer(rect);
    if over {
        ui.painter().rect_filled(pill, 6.0, theme::ink(8));
    }
    icons::paint(
        ui.painter(),
        Rect::from_center_size(pos2(pill.left() + 14.0, rect.center().y), vec2(10.0, 10.0)),
        if open {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        },
        theme::text_tertiary(),
    );
    let right = trash_or_count(
        ui,
        rect,
        over,
        symbol.entries.len(),
        "Remove all drawings for this symbol",
    );
    let mut left = pill.left() + 30.0;
    let name = kit::galley(
        ui,
        &symbol.label,
        kit::size::BODY,
        kit::MEDIUM,
        theme::text_primary(),
        (right.left - left - 8.0).max(0.0),
    );
    let name_width = name.size().x;
    ui.painter().galley(
        pos2(left, rect.center().y - name.size().y / 2.0),
        name,
        theme::text_primary(),
    );
    left += name_width + 8.0;
    if !symbol.detail.is_empty() && left < right.left - 20.0 {
        let detail = kit::galley(
            ui,
            &symbol.detail,
            kit::size::SUBHEADLINE,
            kit::REGULAR,
            theme::text_tertiary(),
            right.left - left - 8.0,
        );
        ui.painter().galley(
            pos2(left, rect.center().y - detail.size().y / 2.0),
            detail,
            theme::text_tertiary(),
        );
    }
    if right.clicked {
        state.removing = Some(if scoped {
            layout::removal_of(std::slice::from_ref(symbol))
        } else {
            Removal::Symbol(symbol.market.clone())
        });
    } else if response.clicked() && !state.layout_open.remove(key) {
        state.layout_open.insert(key.to_owned());
    }
}

/// One drawing of an opened symbol, with a trash can on hover.
fn entry_row(ui: &mut Ui, state: &mut TreeState, symbol: &Symbol, entry: &Entry) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::hover());
    let pill = rect.shrink2(vec2(INSET, 1.0));
    let over = ui.rect_contains_pointer(rect);
    if over {
        ui.painter().rect_filled(pill, 6.0, theme::ink(8));
    }
    let slot = button_slot(rect, 0);
    let mut clicked = false;
    // How long ago it changed, where the trash can shows on hover.
    let age = (state.old || state.sort == layout::Sort::Modified)
        .then_some(entry.changed_at)
        .flatten()
        .map(|at| {
            kit::galley(
                ui,
                &layout::age_label(state.now, at),
                kit::size::SUBHEADLINE,
                kit::REGULAR,
                theme::text_tertiary(),
                f32::INFINITY,
            )
        });
    let name_right = if over {
        let id = Id::unique(("layout-entry", &symbol.market, entry.chart, entry.id));
        let button = ui.interact(slot, id, Sense::click());
        let button = accessibility::label(button, "Remove drawing").on_hover_text("Remove drawing");
        paint_trash(ui, slot, button.hovered());
        clicked = button.clicked();
        slot.left()
    } else if let Some(age) = age {
        let left = pill.right() - 12.0 - age.size().x;
        ui.painter().galley(
            pos2(left, rect.center().y - age.size().y / 2.0),
            age,
            theme::text_tertiary(),
        );
        left - 4.0
    } else {
        pill.right() - 8.0
    };
    let name = kit::galley(
        ui,
        &entry.name,
        kit::size::BODY,
        kit::REGULAR,
        theme::text_secondary(),
        (name_right - pill.left() - 38.0).max(0.0),
    );
    ui.painter().galley(
        pos2(pill.left() + 38.0, rect.center().y - name.size().y / 2.0),
        name,
        theme::text_secondary(),
    );
    if clicked {
        state.removing = Some(Removal::Drawing {
            market: symbol.market.clone(),
            chart: entry.chart,
            id: entry.id,
        });
    }
}

struct Right {
    left: f32,
    clicked: bool,
}

/// The right end of a symbol's row: its count, or on hover the trash can that removes them all.
fn trash_or_count(ui: &mut Ui, rect: Rect, over: bool, count: usize, tip: &str) -> Right {
    let slot = button_slot(rect, 0);
    if over {
        let id = ui.scope_id().with(("layout-symbol", rect.top() as i32));
        let button = ui.interact(slot, id, Sense::click());
        let button = accessibility::label(button, tip).on_hover_text(tip);
        paint_trash(ui, slot, button.hovered());
        return Right {
            left: slot.left(),
            clicked: button.clicked(),
        };
    }
    let text = kit::galley(
        ui,
        &count.to_string(),
        kit::size::CAPTION,
        kit::SEMIBOLD,
        theme::text_secondary(),
        f32::INFINITY,
    );
    let badge = Rect::from_center_size(
        pos2(rect.right() - INSET - 6.0 - BUTTON / 2.0, rect.center().y),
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
    Right {
        left: badge.left(),
        clicked: false,
    }
}

fn paint_trash(ui: &Ui, slot: Rect, hot: bool) {
    if hot {
        ui.painter().rect_filled(slot, 6.0, theme::ink(20));
    }
    icons::paint(
        ui.painter(),
        Rect::from_center_size(slot.center(), vec2(14.0, 14.0)),
        Icon::Trash,
        if hot {
            theme::text_primary()
        } else {
            theme::text_secondary()
        },
    );
}

/// "Remove drawings?": what goes, and that a symbol the chart is not showing cannot be brought back.
fn confirm_removal(
    ui: &mut Ui,
    state: &mut TreeState,
    shown: &[Symbol],
    actions: &mut Vec<TreeAction>,
) {
    let Some(removal) = state.removing.clone() else {
        return;
    };
    let cuts = layout::plan(shown, &removal);
    let count: usize = cuts.iter().map(|cut| cut.ids.len()).sum();
    if count == 0 {
        state.removing = None;
        return;
    }
    let label = |market: &str| -> String {
        shown
            .iter()
            .find(|symbol| symbol.market == market)
            .map_or(market, |symbol| symbol.label.as_str())
            .to_owned()
    };
    let what = match &removal {
        Removal::Symbol(market) => match count {
            1 => format!("This removes the 1 drawing for {}.", label(market)),
            count => format!("This removes all {count} drawings for {}.", label(market)),
        },
        Removal::Drawing { market, chart, id } => {
            let name = shown
                .iter()
                .flat_map(|symbol| &symbol.entries)
                .find(|entry| entry.chart == *chart && entry.id == *id)
                .map_or("the drawing", |entry| entry.name.as_str());
            format!("This removes {name} from {}.", label(market))
        }
        Removal::Many(_) => match count {
            1 => "This removes the 1 drawing shown.".to_owned(),
            count => format!("This removes all {count} drawings shown."),
        },
    };
    let undoable = cuts.iter().all(|cut| cut.on_screen);
    let message = if undoable {
        what
    } else {
        format!("{what} Some are not on a chart you are looking at, so this cannot be undone.")
    };
    let title = match &removal {
        Removal::Many(_) => format!("Remove {count} drawings?"),
        _ => "Remove drawings?".to_owned(),
    };
    let spec = Confirm {
        icon: Icon::Trash,
        title: &title,
        message: &message,
        destructive: "Remove",
    };
    match kit::confirm(ui.ctx(), Id::unique("object-tree-remove-layout"), &spec) {
        Some(ConfirmOutcome::Confirmed) => {
            actions.push(TreeAction::Remove(removal));
            state.removing = None;
        }
        Some(ConfirmOutcome::Cancelled) => state.removing = None,
        None => {}
    }
}
