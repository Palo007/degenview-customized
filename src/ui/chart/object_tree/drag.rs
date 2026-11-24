//! Dragging rows and holding a name in the Object Tree: where a drop lands, how long a press
//! must last to start a rename, how fast the list scrolls at its edge, and how a drag in
//! progress looks. The rules are plain functions; the panel feeds them the pointer.

use crate::model::chart::object_tree::{Key, Row, Section};
use crate::model::drawings::arrange::{self, Moving, Place};
use crate::ui::{kit, theme};
use eframe::egui::{self, Rect, Ui, pos2, vec2};
use std::ops::RangeInclusive;

/// How long a name is pressed, without the pointer moving, before it turns into a text field.
pub const HOLD_SECONDS: f64 = 0.8;
/// How far the pointer may drift during that time, in points.
pub const HOLD_SLOP: f32 = 4.0;
/// How long after the click that selected a row a second click still counts as a slow click
/// (earlier is a double-click, which opens the settings).
const SLOW_CLICK: RangeInclusive<f64> = 0.5..=2.0;
/// The band at the top and the bottom of the list where a drag scrolls it, and the fastest it goes
/// (points per frame).
const EDGE: f32 = 28.0;
const MAX_SCROLL: f32 = 14.0;

/// A name being pressed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hold {
    /// Not long enough yet: this many seconds to go.
    Waiting(f64),
    /// Long enough: start the rename.
    Ready,
    /// The pointer moved too far; it is a drag, not a hold.
    Broken,
}

/// Where a press that began at `pressed_at` stands at `now` after the pointer moved `moved` points.
pub fn hold(pressed_at: f64, now: f64, moved: f32) -> Hold {
    if moved > HOLD_SLOP {
        return Hold::Broken;
    }
    let left = pressed_at + HOLD_SECONDS - now;
    if left <= 0.0 {
        Hold::Ready
    } else {
        Hold::Waiting(left)
    }
}

/// Whether a click at `now` on a row selected by the click at `previous` is the slow second click
/// that renames it.
pub fn is_slow_click(previous: f64, now: f64) -> bool {
    SLOW_CLICK.contains(&(now - previous))
}

/// How far to scroll the list this frame for a drag whose pointer is at `y` in a list spanning
/// `top` to `bottom`: positive shows what is above, negative what is below, nothing in the middle.
pub fn edge_scroll(y: f32, top: f32, bottom: f32) -> f32 {
    let near = |distance: f32| ((EDGE - distance) / EDGE).clamp(0.0, 1.0);
    MAX_SCROLL * (near(y - top) - near(bottom - y))
}

/// Rows being dragged, and where they would land if let go now.
#[derive(Clone, Debug, PartialEq)]
pub struct Drag {
    pub moving: Moving,
    /// What follows the pointer.
    pub text: String,
    pub over: Option<Place>,
    /// The lowest edge of the rows drawn this frame: below it is the empty space of the list.
    pub rows_bottom: f32,
}

impl Drag {
    /// Whether `row` is one of the rows being dragged.
    pub fn covers(&self, row: &Row) -> bool {
        match (&self.moving, row.key) {
            (Moving::Drawings(ids), Key::Drawing(id)) => ids.contains(&id),
            (Moving::Folder(folder), Key::Folder(id)) => *folder == id,
            (Moving::Folder(folder), Key::Drawing(_)) => row.group == Some(*folder),
            _ => false,
        }
    }
}

/// The drop `row` offers a pointer `fraction` of the way down it (0 at the top edge), if any.
///
/// A drawing offers "above" in its top half and "below" in its bottom half. A folder offers
/// "onto" over most of its height and "above the folder" along its top; a dragged folder, which
/// cannot go onto another, gets "above" over the folder's top half. The Drawings heading offers
/// "out of any folder".
pub fn place_for(row: &Row, fraction: f32, moving: &Moving) -> Option<Place> {
    let place = match row.key {
        Key::Drawing(id) if row.tool.is_some() => {
            if fraction < 0.5 {
                Place::Above(id)
            } else {
                Place::Below(id)
            }
        }
        Key::Folder(id) => {
            let edge = if matches!(moving, Moving::Folder(_)) {
                0.5
            } else {
                0.25
            };
            if fraction < edge {
                Place::AboveFolder(id)
            } else {
                Place::Into(id)
            }
        }
        Key::Heading(Section::Drawings) => Place::Out,
        _ => return None,
    };
    let folder_of = |id: u64| (row.key == Key::Drawing(id)).then_some(row.group).flatten();
    arrange::allowed(moving, &place, &folder_of).then_some(place)
}

// MARK: Painting

/// The line that shows a drop between rows, from `left` to `right` at height `y`.
pub fn paint_line(ui: &Ui, left: f32, right: f32, y: f32) {
    ui.painter().hline(
        left..=right,
        y,
        egui::Stroke::new(2.0, theme::text_secondary()),
    );
}

/// The highlight that shows a drop onto a row (a folder, the Drawings heading).
pub fn paint_onto(ui: &Ui, pill: Rect) {
    ui.painter().rect_filled(pill, 6.0, theme::ink(18));
    ui.painter().rect_stroke(
        pill,
        6.0,
        egui::Stroke::new(1.0, theme::ink(60)),
        egui::StrokeKind::Inside,
    );
}

/// A small flat chip with the dragged rows' name at the pointer.
pub fn paint_ghost(ui: &Ui, text: &str) {
    let Some(pointer) = ui.input(|input| input.pointer.latest_pos()) else {
        return;
    };
    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    let painter = ui.ctx().layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::new("object-tree-drag"),
    ));
    let galley = kit::galley(
        ui,
        text,
        kit::size::BODY,
        kit::REGULAR,
        theme::text_primary(),
        220.0,
    );
    let chip = Rect::from_min_size(pointer + vec2(14.0, 10.0), galley.size() + vec2(16.0, 8.0));
    painter.rect_filled(chip, 6.0, theme::ink(36));
    painter.rect_stroke(
        chip,
        6.0,
        egui::Stroke::new(1.0, theme::ink(60)),
        egui::StrokeKind::Inside,
    );
    painter.galley(
        pos2(chip.left() + 8.0, chip.top() + 4.0),
        galley,
        theme::text_primary(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawing(id: u64, group: Option<u64>) -> Row {
        Row {
            tool: Some(crate::model::Tool::TrendLine),
            group,
            ..Row::new(Key::Drawing(id), "Line")
        }
    }

    #[test]
    fn a_press_becomes_a_rename_after_the_hold_time_if_the_pointer_stays_put() {
        let Hold::Waiting(left) = hold(10.0, 10.2, 0.0) else {
            panic!("a short press is still waiting");
        };
        assert!((left - 0.6).abs() < 1e-9);
        assert_eq!(hold(10.0, 10.0 + HOLD_SECONDS, 1.0), Hold::Ready);
        assert_eq!(hold(10.0, 12.0, 3.9), Hold::Ready);
    }

    #[test]
    fn a_press_that_drifts_is_a_drag_not_a_hold() {
        assert_eq!(hold(10.0, 10.1, 4.5), Hold::Broken);
        assert_eq!(hold(10.0, 11.0, 30.0), Hold::Broken);
    }

    #[test]
    fn a_second_click_is_slow_between_the_double_click_and_two_seconds() {
        assert!(!is_slow_click(5.0, 5.3));
        assert!(is_slow_click(5.0, 5.5));
        assert!(is_slow_click(5.0, 6.9));
        assert!(!is_slow_click(5.0, 7.5));
    }

    #[test]
    fn the_list_scrolls_only_near_its_edges_and_faster_the_closer_the_pointer_is() {
        assert_eq!(edge_scroll(200.0, 100.0, 400.0), 0.0);
        assert!(edge_scroll(110.0, 100.0, 400.0) > 0.0);
        assert!(edge_scroll(390.0, 100.0, 400.0) < 0.0);
        assert!(edge_scroll(101.0, 100.0, 400.0) > edge_scroll(120.0, 100.0, 400.0));
        assert_eq!(edge_scroll(90.0, 100.0, 400.0), MAX_SCROLL);
        assert_eq!(edge_scroll(410.0, 100.0, 400.0), -MAX_SCROLL);
    }

    #[test]
    fn a_drawing_offers_above_in_its_top_half_and_below_in_its_bottom_half() {
        let moving = Moving::Drawings(vec![1]);
        let row = drawing(2, None);
        assert_eq!(place_for(&row, 0.2, &moving), Some(Place::Above(2)));
        assert_eq!(place_for(&row, 0.5, &moving), Some(Place::Below(2)));
        assert_eq!(place_for(&row, 0.9, &moving), Some(Place::Below(2)));
    }

    #[test]
    fn a_dragged_row_is_not_a_drop_for_itself() {
        let moving = Moving::Drawings(vec![2, 3]);
        assert_eq!(place_for(&drawing(2, None), 0.2, &moving), None);
        assert_eq!(place_for(&drawing(3, None), 0.8, &moving), None);
    }

    #[test]
    fn a_folder_takes_a_drop_onto_it_and_offers_above_along_its_top() {
        let folder = Row::new(Key::Folder(7), "Folder");
        let moving = Moving::Drawings(vec![1]);
        assert_eq!(
            place_for(&folder, 0.1, &moving),
            Some(Place::AboveFolder(7))
        );
        assert_eq!(place_for(&folder, 0.3, &moving), Some(Place::Into(7)));
        assert_eq!(place_for(&folder, 0.9, &moving), Some(Place::Into(7)));
    }

    #[test]
    fn a_dragged_folder_cannot_go_onto_a_folder_or_beside_its_own_members() {
        let moving = Moving::Folder(7);
        let other = Row::new(Key::Folder(8), "Other");
        assert_eq!(place_for(&other, 0.2, &moving), Some(Place::AboveFolder(8)));
        assert_eq!(place_for(&other, 0.8, &moving), None);
        assert_eq!(
            place_for(&Row::new(Key::Folder(7), "Mine"), 0.2, &moving),
            None
        );
        assert_eq!(place_for(&drawing(1, Some(7)), 0.2, &moving), None);
        assert_eq!(
            place_for(&drawing(2, None), 0.2, &moving),
            Some(Place::Above(2))
        );
    }

    #[test]
    fn the_drawings_heading_takes_drawings_out_and_nothing_else_is_a_drop() {
        let heading = Row::new(Key::Heading(Section::Drawings), "Drawings");
        assert_eq!(
            place_for(&heading, 0.5, &Moving::Drawings(vec![1])),
            Some(Place::Out)
        );
        assert_eq!(place_for(&heading, 0.5, &Moving::Folder(7)), None);
        let indicators = Row::new(Key::Heading(Section::Indicators), "Indicators");
        assert_eq!(
            place_for(&indicators, 0.5, &Moving::Drawings(vec![1])),
            None
        );
        assert_eq!(
            place_for(
                &Row::new(Key::Symbol, "BTC"),
                0.5,
                &Moving::Drawings(vec![1])
            ),
            None
        );
    }

    #[test]
    fn a_drag_covers_its_rows_and_a_dragged_folder_its_members() {
        let rows = Drag {
            moving: Moving::Drawings(vec![1]),
            text: String::new(),
            over: None,
            rows_bottom: 0.0,
        };
        assert!(rows.covers(&drawing(1, None)));
        assert!(!rows.covers(&drawing(2, None)));
        let folder = Drag {
            moving: Moving::Folder(7),
            ..rows
        };
        assert!(folder.covers(&Row::new(Key::Folder(7), "F")));
        assert!(folder.covers(&drawing(3, Some(7))));
        assert!(!folder.covers(&drawing(3, Some(8))));
    }
}
