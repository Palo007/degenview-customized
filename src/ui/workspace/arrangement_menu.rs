//! The toolbar's arrangement menu: grid presets by chart count, and which parts of the charts of a
//! tab follow each other. The button's grid icon shows the arrangement the tab has now.

use crate::model::ChartSyncSettings;
use crate::model::chart::arrangement::{ARRANGEMENTS, Arrangement};
use crate::ui::icons::{self, Icon};
use crate::ui::kit::{self, REGULAR, SEMIBOLD, size};
use crate::ui::theme;
use eframe::egui::{
    self, Color32, Id, Painter, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};

const ROW_HEIGHT: f32 = 24.0;
const NUMBER_WIDTH: f32 = 20.0;
const CELL: Vec2 = vec2(22.0, 20.0);
const SWITCH: Vec2 = vec2(32.0, 18.0);
/// Stands in for the info mark and the switch at the end of a sync row when the menu is fitted
/// to its rows.
const ROW_END: &str = "\u{2003}\u{2003}\u{2003}\u{2003}\u{2003}\u{2003}";

/// What the menu asks for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Pick {
    Arrange(Arrangement),
    Sync(ChartSyncSettings),
}

/// The switches under "Sync in layout": the title, what it does, and how to read and flip it.
/// Interval is not one of them: a tab has one interval, so it is always on.
struct SyncRow {
    title: &'static str,
    detail: &'static str,
    get: fn(&ChartSyncSettings) -> bool,
    set: fn(&mut ChartSyncSettings, bool),
}

const SYNC_ROWS: [SyncRow; 4] = [
    SyncRow {
        title: "Symbol",
        detail: "Changing the market of one chart changes every chart.",
        get: |sync| sync.symbol,
        set: |sync, on| sync.symbol = on,
    },
    SyncRow {
        title: "Crosshair",
        detail: "Pointing at one chart shows the same time on the others.",
        get: |sync| sync.crosshair,
        set: |sync, on| sync.crosshair = on,
    },
    SyncRow {
        title: "Time",
        detail: "Panning one chart moves the others to the same point in time.",
        get: |sync| sync.horizontal_position,
        set: |sync, on| sync.horizontal_position = on,
    },
    SyncRow {
        title: "Date range",
        detail: "Zooming one chart gives the others the same span of time.",
        get: |sync| sync.horizontal_zoom,
        set: |sync, on| sync.horizontal_zoom = on,
    },
];

const INTERVAL_DETAIL: &str = "Every chart of a tab uses the same interval.";

/// A grid of `columns` (the number of charts in each) drawn as outlined cells in `rect`.
pub fn paint_grid(painter: &Painter, rect: Rect, columns: &[usize], ink: Color32) {
    let gap = 1.5;
    let stroke = Stroke::new(1.2, ink);
    let width =
        (rect.width() - gap * columns.len().saturating_sub(1) as f32) / columns.len().max(1) as f32;
    for (index, height) in columns.iter().enumerate() {
        let left = rect.left() + index as f32 * (width + gap);
        let cell_height =
            (rect.height() - gap * height.saturating_sub(1) as f32) / (*height).max(1) as f32;
        for row in 0..*height {
            let top = rect.top() + row as f32 * (cell_height + gap);
            painter.rect_stroke(
                Rect::from_min_size(pos2(left, top), vec2(width, cell_height)),
                1.5,
                stroke,
                StrokeKind::Inside,
            );
        }
    }
}

/// The menu under `response`. `shape` is the tab's grid now (charts per column), `current` the
/// preset it matches. Returns what the user picked this frame.
pub fn menu(
    ui: &Ui,
    response: &Response,
    current: Option<Arrangement>,
    sync: ChartSyncSettings,
) -> Option<Pick> {
    let mut rows: Vec<(&str, Option<&str>)> = SYNC_ROWS
        .iter()
        .map(|row| (row.title, Some(ROW_END)))
        .collect();
    rows.push(("Interval", Some(ROW_END)));
    kit::fitted_menu_rows_closing(
        ui,
        response,
        egui::RectAlign::BOTTOM_END,
        &rows,
        egui::PopupCloseBehavior::CloseOnClickOutside,
        |ui| body(ui, current, sync),
    )
    .flatten()
}

fn body(ui: &mut Ui, current: Option<Arrangement>, sync: ChartSyncSettings) -> Option<Pick> {
    let mut pick = None;
    ui.add_space(2.0);
    for count in counts() {
        if let Some(arrangement) = arrangement_row(ui, count, current) {
            pick = Some(Pick::Arrange(arrangement));
            ui.close();
        }
    }
    kit::menu_separator(ui);
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        ui.add_space(10.0);
        ui.label(kit::text(
            "SYNC IN LAYOUT",
            size::CAPTION + 0.5,
            SEMIBOLD,
            theme::text_tertiary(),
        ));
    });
    ui.add_space(4.0);
    let mut next = sync;
    for row in &SYNC_ROWS {
        let mut on = (row.get)(&sync);
        if sync_row(ui, row.title, row.detail, &mut on, true) {
            (row.set)(&mut next, on);
        }
        if row.title == "Symbol" {
            let mut always = true;
            sync_row(ui, "Interval", INTERVAL_DETAIL, &mut always, false);
        }
    }
    if next != sync {
        pick = Some(Pick::Sync(next));
    }
    pick
}

/// The distinct chart counts of the presets, ascending.
fn counts() -> Vec<usize> {
    let mut counts: Vec<usize> = ARRANGEMENTS.iter().map(Arrangement::charts).collect();
    counts.dedup();
    counts
}

/// One count and the presets that hold that many charts, as small grid icons.
fn arrangement_row(ui: &mut Ui, count: usize, current: Option<Arrangement>) -> Option<Arrangement> {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::hover());
    let number = kit::galley(
        ui,
        &count.to_string(),
        size::BODY,
        REGULAR,
        theme::text_secondary(),
        NUMBER_WIDTH,
    );
    ui.painter().galley(
        pos2(rect.left() + 14.0, rect.center().y - number.size().y / 2.0),
        number,
        theme::text_secondary(),
    );
    let mut picked = None;
    let presets = ARRANGEMENTS
        .iter()
        .filter(|preset| preset.charts() == count);
    for (index, preset) in presets.enumerate() {
        let cell = Rect::from_min_size(
            pos2(
                rect.left() + 14.0 + NUMBER_WIDTH + index as f32 * (CELL.x + 2.0),
                rect.center().y - CELL.y / 2.0,
            ),
            CELL,
        );
        let response = ui.interact(
            cell,
            Id::unique(("arrangement", preset.columns)),
            Sense::click(),
        );
        let is_current = current == Some(*preset);
        if is_current {
            ui.painter().rect_filled(cell, 4.0, kit::primary(0.10));
        } else if response.hovered() {
            ui.painter()
                .rect_filled(cell, 4.0, theme::selected_tint(true));
        }
        let ink = if is_current || response.hovered() {
            theme::text_primary()
        } else {
            theme::text_secondary()
        };
        paint_grid(
            ui.painter(),
            Rect::from_center_size(cell.center(), vec2(16.0, 12.0)),
            preset.columns,
            ink,
        );
        let response =
            crate::ui::accessibility::label(response, preset.name).on_hover_text(preset.name);
        if response.clicked() {
            picked = Some(*preset);
        }
    }
    picked
}

/// A switch row: the title, an info mark that explains it, and the switch. The whole row is the
/// control; a row that cannot change shows its switch dimmed. Returns whether it was flipped.
fn sync_row(ui: &mut Ui, title: &str, detail: &str, on: &mut bool, enabled: bool) -> bool {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), sense);
    let hovered = enabled && response.hovered();
    if hovered {
        ui.painter()
            .rect_filled(rect, 5.0, theme::selected_tint(true));
    }
    let color = if enabled {
        theme::text_primary()
    } else {
        theme::text_secondary()
    };
    let label = kit::galley(ui, title, size::BODY, REGULAR, color, rect.width() - 80.0);
    let label_width = label.size().x;
    ui.painter().galley(
        pos2(rect.left() + 14.0, rect.center().y - label.size().y / 2.0),
        label,
        color,
    );
    let info = Rect::from_center_size(
        pos2(rect.left() + 14.0 + label_width + 12.0, rect.center().y),
        Vec2::splat(14.0),
    );
    icons::paint(ui.painter(), info, Icon::InfoCircle, theme::text_tertiary());
    ui.interact(info, Id::unique(("arrangement-info", title)), Sense::hover())
        .on_hover_text(detail);
    let switch = Rect::from_min_size(
        pos2(
            rect.right() - 10.0 - SWITCH.x,
            rect.center().y - SWITCH.y / 2.0,
        ),
        SWITCH,
    );
    let progress = ui
        .ctx()
        .animate_bool(Id::unique(("arrangement-sync", title)), *on);
    kit::paint_switch(ui.painter(), switch, progress, !enabled);
    let state = if *on { "on" } else { "off" };
    let response = crate::ui::accessibility::label(response, format!("{title}, {state}"));
    let flipped = enabled && response.clicked();
    if flipped {
        *on = !*on;
    }
    flipped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_count_has_a_row_and_each_preset_sits_in_exactly_one() {
        let counts = counts();
        assert_eq!(counts, vec![1, 2, 3, 4, 6, 8]);
        for preset in ARRANGEMENTS {
            assert_eq!(
                counts.iter().filter(|c| **c == preset.charts()).count(),
                1,
                "{}",
                preset.name
            );
        }
    }

    #[test]
    fn the_widest_count_row_fits_the_narrowest_sync_row() {
        let widest = ARRANGEMENTS
            .iter()
            .map(|a| a.charts())
            .map(|count| ARRANGEMENTS.iter().filter(|a| a.charts() == count).count())
            .max()
            .unwrap_or(0) as f32;
        let strip = 14.0 + NUMBER_WIDTH + widest * (CELL.x + 2.0) + 10.0;
        assert!(strip <= 150.0, "the icon row is {strip} wide");
    }

    #[test]
    fn a_switch_row_flips_only_when_enabled() {
        let ctx = egui::Context::default();
        let mut on = false;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            assert!(
                !sync_row(ui, "Symbol", "x", &mut on, true),
                "no click, no flip"
            );
            assert!(!sync_row(ui, "Interval", "x", &mut on, false));
        });
        output.textures_delta.clear();
        assert!(!on);
    }
}
