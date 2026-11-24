//! Dropping rows in the Object Tree: which commands move drawings or a folder to where they
//! were let go. A drop can restack the drawings, file them in a folder or take them out of
//! one, and the batch is one undo step.
//!
//! The tree lists the stack topmost first, so "above" a row is later in the stack (drawn over
//! more). Drops between rows file the drawings in the folder of the row they land next to.

use super::folders::{self, replaced};
use super::label::{Folder, Label};
use super::{Drawing, DrawingCommand};

/// What is being dragged.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Moving {
    /// Drawings, by id, in any order: they keep their stacking order among themselves.
    Drawings(Vec<u64>),
    /// A folder, and with it every drawing in it.
    Folder(u64),
}

/// Where it was let go.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Place {
    /// Just above this drawing's row.
    Above(u64),
    /// Just below this drawing's row.
    Below(u64),
    /// Above a folder's row: outside it, over its topmost member.
    AboveFolder(u64),
    /// Onto a folder's row: filed in it, the stacking order unchanged.
    Into(u64),
    /// Onto the Drawings heading: out of any folder, the stacking order unchanged.
    Out,
    /// Below the last row: out of any folder, at the back.
    Bottom,
}

/// Whether `to` is a drop `moving` can make. `folder_of` says which folder a drawing is in.
///
/// Folders are one level deep: a folder cannot go into another one, and a drop beside a row
/// that is in a folder lands the dragged folder beside that whole folder.
pub fn allowed(moving: &Moving, to: &Place, folder_of: &dyn Fn(u64) -> Option<u64>) -> bool {
    match (moving, to) {
        (Moving::Drawings(ids), Place::Above(row) | Place::Below(row)) => !ids.contains(row),
        (Moving::Drawings(_), _) => true,
        (Moving::Folder(folder), Place::Above(row) | Place::Below(row)) => {
            folder_of(*row) != Some(*folder)
        }
        (Moving::Folder(folder), Place::AboveFolder(other)) => other != folder,
        (Moving::Folder(_), Place::Into(_) | Place::Out) => false,
        (Moving::Folder(_), Place::Bottom) => true,
    }
}

/// The commands that make the drop: the moved drawings' new folder and their new place in the
/// stack. None when the drop is not allowed or changes nothing.
pub fn commands(drawings: &[Drawing], moving: &Moving, to: &Place) -> Vec<DrawingCommand> {
    let folder_of = |id: u64| {
        drawings
            .iter()
            .find(|drawing| drawing.id() == id)
            .and_then(|drawing| drawing.label().folder.as_ref().map(|folder| folder.id))
    };
    if !allowed(moving, to, &folder_of) {
        return Vec::new();
    }
    let moved: Vec<&Drawing> = match moving {
        Moving::Drawings(ids) => drawings
            .iter()
            .filter(|d| ids.contains(&d.id()) && d.tool().is_some() && !d.is_ruler())
            .collect(),
        Moving::Folder(folder) => drawings
            .iter()
            .filter(|d| folder_of(d.id()) == Some(*folder))
            .collect(),
    };
    if moved.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    if let Moving::Drawings(_) = moving {
        let Some(folder) = filed_in(drawings, to, &folder_of) else {
            return Vec::new();
        };
        for drawing in &moved {
            if drawing.label().folder.as_ref().map(|f| f.id) != folder.as_ref().map(|f| f.id) {
                let label = Label {
                    folder: folder.clone(),
                    ..drawing.label().clone()
                };
                out.push(replaced(drawing, label));
            }
        }
    }
    out.extend(restack(drawings, &moved, moving, to, &folder_of));
    out
}

/// The folder the dropped drawings end up in: `Some(None)` is no folder, `None` a folder that is gone.
fn filed_in(
    drawings: &[Drawing],
    to: &Place,
    folder_of: &dyn Fn(u64) -> Option<u64>,
) -> Option<Option<Folder>> {
    let named = |id: u64| folders::folders(drawings).into_iter().find(|f| f.id == id);
    match to {
        Place::Above(row) | Place::Below(row) => match folder_of(*row) {
            Some(id) => named(id).map(Some),
            None => Some(None),
        },
        Place::Into(id) => named(*id).map(Some),
        Place::AboveFolder(_) | Place::Out | Place::Bottom => Some(None),
    }
}

/// The `Reorder` commands that put the moved drawings, together and in their old order, where
/// the drop says; none when it leaves the stack alone.
fn restack(
    drawings: &[Drawing],
    moved: &[&Drawing],
    moving: &Moving,
    to: &Place,
    folder_of: &dyn Fn(u64) -> Option<u64>,
) -> Vec<DrawingCommand> {
    let moved_ids: Vec<u64> = moved.iter().map(|d| d.id()).collect();
    let rest: Vec<u64> = drawings
        .iter()
        .map(Drawing::id)
        .filter(|id| !moved_ids.contains(id))
        .collect();
    // The topmost and the lowest member of a folder, as a place in `rest`.
    let top_of = |folder: u64| rest.iter().rposition(|id| folder_of(*id) == Some(folder));
    let bottom_of = |folder: u64| rest.iter().position(|id| folder_of(*id) == Some(folder));
    let place = |row: u64| rest.iter().position(|id| *id == row);
    let dragging_folder = matches!(moving, Moving::Folder(_));
    // Where in `rest` the block goes (the index it is inserted at).
    let at = match *to {
        Place::Above(row) => match folder_of(row).filter(|_| dragging_folder) {
            Some(folder) => top_of(folder).map(|p| p + 1),
            None => place(row).map(|p| p + 1),
        },
        Place::Below(row) => match folder_of(row).filter(|_| dragging_folder) {
            Some(folder) => bottom_of(folder),
            None => place(row),
        },
        Place::AboveFolder(folder) => top_of(folder).map(|p| p + 1),
        Place::Bottom => Some(0),
        Place::Into(_) | Place::Out => return Vec::new(),
    };
    let Some(at) = at else {
        return Vec::new();
    };
    let mut desired = rest;
    for (offset, id) in moved_ids.iter().enumerate() {
        desired.insert(at + offset, *id);
    }
    // Move each dragged drawing in turn to sit right after its predecessor in the wanted order.
    let mut stack: Vec<u64> = drawings.iter().map(Drawing::id).collect();
    let mut steps = Vec::new();
    for id in &moved_ids {
        let wanted = desired.iter().position(|d| d == id).unwrap_or(0);
        let from = stack.iter().position(|d| d == id).unwrap_or(0);
        stack.remove(from);
        let into = match wanted.checked_sub(1).map(|p| desired[p]) {
            Some(previous) => stack
                .iter()
                .position(|d| *d == previous)
                .map_or(0, |p| p + 1),
            None => 0,
        };
        stack.insert(into, *id);
        if into != from {
            steps.push(DrawingCommand::Reorder {
                id: *id,
                step: into as i32 - from as i32,
            });
        }
    }
    steps
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::drawings::{Anchor, Tool, apply_commands};

    fn line(id: u64) -> Drawing {
        let at = |time_ms, price| Anchor { time_ms, price };
        Drawing::build(
            Tool::TrendLine,
            id,
            &[at(0, 1.0), at(1, 2.0)],
            Tool::TrendLine.default_style(),
        )
        .expect("a trend line")
    }

    /// Drawings 1..=n, 1 at the back, with `folder` holding the listed ids.
    fn stack(n: u64, folder: &[u64]) -> Vec<Drawing> {
        let mut drawings: Vec<Drawing> = (1..=n).map(line).collect();
        let commands: Vec<DrawingCommand> = if folder.is_empty() {
            Vec::new()
        } else {
            folders::group(&drawings, folder).expect("a folder").1
        };
        apply_commands(&mut drawings, commands);
        drawings
    }

    fn dropped(drawings: &[Drawing], moving: Moving, to: Place) -> (Vec<u64>, Vec<Option<u64>>) {
        let commands = commands(drawings, &moving, &to);
        let mut after = drawings.to_vec();
        apply_commands(&mut after, commands);
        let ids = after.iter().map(Drawing::id).collect();
        let folders = after
            .iter()
            .map(|d| d.label().folder.as_ref().map(|f| f.id))
            .collect();
        (ids, folders)
    }

    fn order(drawings: &[Drawing], moving: Moving, to: Place) -> Vec<u64> {
        dropped(drawings, moving, to).0
    }

    #[test]
    fn dropping_above_a_row_puts_the_drawing_over_it() {
        let drawings = stack(5, &[]);
        // The list shows 5 4 3 2 1; 1 dropped above 4 sits between 4 and 5.
        assert_eq!(
            order(&drawings, Moving::Drawings(vec![1]), Place::Above(4)),
            [2, 3, 4, 1, 5]
        );
        assert_eq!(
            order(&drawings, Moving::Drawings(vec![5]), Place::Below(2)),
            [1, 5, 2, 3, 4]
        );
    }

    #[test]
    fn several_drawings_move_together_and_keep_their_order() {
        let drawings = stack(6, &[]);
        let moving = Moving::Drawings(vec![5, 2]);
        assert_eq!(
            order(&drawings, moving.clone(), Place::Above(6)),
            [1, 3, 4, 6, 2, 5]
        );
        assert_eq!(order(&drawings, moving, Place::Bottom), [2, 5, 1, 3, 4, 6]);
    }

    #[test]
    fn dropping_on_a_dragged_row_or_beside_itself_changes_nothing() {
        let drawings = stack(4, &[]);
        let moving = Moving::Drawings(vec![2, 3]);
        assert!(commands(&drawings, &moving, &Place::Above(3)).is_empty());
        // Already there: the block goes where it is.
        assert!(commands(&drawings, &Moving::Drawings(vec![2]), &Place::Above(1)).is_empty());
    }

    #[test]
    fn dropping_onto_a_folder_files_the_drawings_and_leaves_the_stack_alone() {
        let drawings = stack(5, &[2, 4]);
        let folder = folders::folders(&drawings)[0].id;
        let (ids, filed) = dropped(&drawings, Moving::Drawings(vec![1, 5]), Place::Into(folder));
        assert_eq!(ids, [1, 2, 3, 4, 5]);
        assert_eq!(
            filed,
            [Some(folder), Some(folder), None, Some(folder), Some(folder)]
        );
    }

    #[test]
    fn dropping_beside_a_member_files_into_its_folder_and_beside_the_others_leaves_it() {
        let drawings = stack(5, &[2, 3]);
        let folder = folders::folders(&drawings)[0].id;
        let (ids, filed) = dropped(&drawings, Moving::Drawings(vec![5]), Place::Below(3));
        assert_eq!(ids, [1, 2, 5, 3, 4]);
        assert_eq!(filed[2], Some(folder));
        // Out of the folder again, next to a loose row.
        let (ids, filed) = dropped(&drawings, Moving::Drawings(vec![3]), Place::Above(5));
        assert_eq!(ids, [1, 2, 4, 5, 3]);
        assert_eq!(filed[4], None);
    }

    #[test]
    fn the_heading_and_the_empty_space_take_drawings_out_of_their_folder() {
        let drawings = stack(4, &[2, 3]);
        let (ids, filed) = dropped(&drawings, Moving::Drawings(vec![2, 3]), Place::Out);
        assert_eq!(ids, [1, 2, 3, 4]);
        assert!(filed.iter().all(Option::is_none));
        let (ids, filed) = dropped(&drawings, Moving::Drawings(vec![3]), Place::Bottom);
        assert_eq!(ids, [3, 1, 2, 4]);
        assert_eq!(filed[0], None);
    }

    #[test]
    fn dropping_above_a_folder_lands_outside_it_over_its_topmost_member() {
        let drawings = stack(5, &[2, 3]);
        let folder = folders::folders(&drawings)[0].id;
        let (ids, filed) = dropped(
            &drawings,
            Moving::Drawings(vec![1]),
            Place::AboveFolder(folder),
        );
        assert_eq!(ids, [2, 3, 1, 4, 5]);
        assert_eq!(filed[2], None);
    }

    #[test]
    fn a_dragged_folder_takes_its_members_and_never_goes_into_another() {
        let drawings = stack(6, &[1, 3]);
        let folder = folders::folders(&drawings)[0].id;
        let (ids, filed) = dropped(&drawings, Moving::Folder(folder), Place::Above(5));
        assert_eq!(ids, [2, 4, 5, 1, 3, 6]);
        assert_eq!(filed.iter().filter(|f| **f == Some(folder)).count(), 2);
        assert_eq!(
            order(&drawings, Moving::Folder(folder), Place::Bottom),
            [1, 3, 2, 4, 5, 6]
        );
        assert!(commands(&drawings, &Moving::Folder(folder), &Place::Into(folder)).is_empty());
        assert!(commands(&drawings, &Moving::Folder(folder), &Place::Out).is_empty());
        assert!(commands(&drawings, &Moving::Folder(folder), &Place::Above(3)).is_empty());
    }

    #[test]
    fn a_folder_dropped_beside_a_member_of_another_goes_beside_that_whole_folder() {
        let mut drawings = stack(6, &[1, 2]);
        let (other, filing) = folders::group(&drawings, &[4, 5]).expect("a second folder");
        apply_commands(&mut drawings, filing);
        let first = folders::folders(&drawings)
            .into_iter()
            .find(|f| f.id != other.id)
            .unwrap();
        // Below the second folder's lowest member (4): under the whole folder.
        assert_eq!(
            order(&drawings, Moving::Folder(first.id), Place::Below(5)),
            [3, 1, 2, 4, 5, 6]
        );
        assert_eq!(
            order(&drawings, Moving::Folder(first.id), Place::Above(4)),
            [3, 4, 5, 1, 2, 6]
        );
    }

    #[test]
    fn a_drop_that_files_and_restacks_is_one_batch_that_reports_a_change() {
        let drawings = stack(5, &[2]);
        let folder = folders::folders(&drawings)[0].id;
        let batch = commands(&drawings, &Moving::Drawings(vec![5]), &Place::Below(2));
        assert_eq!(batch.len(), 2);
        let mut after = drawings.clone();
        assert!(apply_commands(&mut after, batch));
        let (ids, filed) = dropped(&drawings, Moving::Drawings(vec![5]), Place::Below(2));
        assert_eq!(ids, [1, 5, 2, 3, 4]);
        assert_eq!(filed[1], Some(folder));
    }

    #[test]
    fn a_folder_that_is_gone_or_a_drawing_that_is_unknown_is_no_drop() {
        let drawings = stack(3, &[]);
        assert!(commands(&drawings, &Moving::Drawings(vec![1]), &Place::Into(9)).is_empty());
        assert!(commands(&drawings, &Moving::Drawings(vec![9]), &Place::Bottom).is_empty());
        assert!(commands(&drawings, &Moving::Folder(9), &Place::Bottom).is_empty());
    }

    #[test]
    fn allowed_follows_the_one_level_rule() {
        let none = |_: u64| None;
        assert!(allowed(&Moving::Drawings(vec![1]), &Place::Into(7), &none));
        assert!(!allowed(
            &Moving::Drawings(vec![1]),
            &Place::Above(1),
            &none
        ));
        assert!(!allowed(&Moving::Folder(7), &Place::Into(8), &none));
        assert!(!allowed(&Moving::Folder(7), &Place::AboveFolder(7), &none));
        assert!(allowed(&Moving::Folder(7), &Place::AboveFolder(8), &none));
        let in_seven = |_: u64| Some(7);
        assert!(!allowed(&Moving::Folder(7), &Place::Below(1), &in_seven));
    }
}
