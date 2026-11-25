//! Naming drawings and filing them in folders, as the commands that make the change.
//!
//! A folder is whatever its members carry (see [`super::label`]), so each operation here reads
//! the chart's drawings and returns `Replace` and `Remove` commands for the ones it touches. The
//! caller applies them as one batch: one undo step, restored whole by undo. Nothing here changes
//! the stacking order, a folder is only a way of looking at the list.

use super::label::{Folder, Label, clean};
use super::{Drawing, DrawingCommand};

/// The chart's folders, each once, in the order their topmost member comes. A member that
/// names the same folder id under another name (two builds filing at once) joins the first.
pub fn folders(drawings: &[Drawing]) -> Vec<Folder> {
    let mut found: Vec<Folder> = Vec::new();
    for drawing in drawings.iter().rev() {
        if let Some(folder) = &drawing.label().folder
            && found.iter().all(|known| known.id != folder.id)
        {
            found.push(folder.clone());
        }
    }
    found
}

/// The ids of the drawings filed in `folder`, bottom first.
pub fn members(drawings: &[Drawing], folder: u64) -> Vec<u64> {
    drawings
        .iter()
        .filter(|drawing| {
            drawing
                .label()
                .folder
                .as_ref()
                .is_some_and(|f| f.id == folder)
        })
        .map(Drawing::id)
        .collect()
}

/// An id no folder of this chart has.
pub fn next_folder_id(drawings: &[Drawing]) -> u64 {
    drawings
        .iter()
        .filter_map(|drawing| drawing.label().folder.as_ref().map(|folder| folder.id))
        .max()
        .map_or(1, |highest| highest + 1)
}

/// "Folder", then "Folder 2" and on: the first that no folder of the chart uses.
pub fn default_folder_name(drawings: &[Drawing]) -> String {
    let taken = folders(drawings);
    let used = |name: &str| taken.iter().any(|folder| folder.name == name);
    std::iter::once("Folder".to_owned())
        .chain((2..).map(|number| format!("Folder {number}")))
        .find(|name| !used(name))
        .unwrap_or_default()
}

pub(super) fn replaced(drawing: &Drawing, label: Label) -> DrawingCommand {
    let mut changed = drawing.clone();
    changed.set_label(label);
    DrawingCommand::Replace {
        id: drawing.id(),
        drawing: changed,
    }
}

fn find(drawings: &[Drawing], id: u64) -> Option<&Drawing> {
    drawings
        .iter()
        .find(|drawing| drawing.stored_id() == id && drawing.tool().is_some())
}

/// Names a drawing; empty text goes back to the tool's own label.
pub fn rename_drawing(drawings: &[Drawing], id: u64, text: &str) -> Vec<DrawingCommand> {
    let Some(drawing) = find(drawings, id) else {
        return Vec::new();
    };
    let label = Label {
        name: clean(text),
        ..drawing.label().clone()
    };
    vec![replaced(drawing, label)]
}

/// Renames a folder in every member. A folder needs a name: empty text changes nothing.
pub fn rename_folder(drawings: &[Drawing], folder: u64, text: &str) -> Vec<DrawingCommand> {
    let name = clean(text);
    if name.is_empty() {
        return Vec::new();
    }
    let commands = |drawing: &Drawing| {
        replaced(
            drawing,
            Label {
                folder: Some(Folder {
                    id: folder,
                    name: name.clone(),
                }),
                ..drawing.label().clone()
            },
        )
    };
    drawings
        .iter()
        .filter(|drawing| {
            drawing
                .label()
                .folder
                .as_ref()
                .is_some_and(|f| f.id == folder)
        })
        .map(commands)
        .collect()
}

/// Files a drawing in an existing folder, or takes it out of its folder (`None`).
pub fn move_to_folder(drawings: &[Drawing], id: u64, to: Option<u64>) -> Vec<DrawingCommand> {
    let Some(drawing) = find(drawings, id) else {
        return Vec::new();
    };
    let folder = match to {
        Some(wanted) => match folders(drawings).into_iter().find(|f| f.id == wanted) {
            Some(folder) => Some(folder),
            None => return Vec::new(),
        },
        None => None,
    };
    vec![replaced(
        drawing,
        Label {
            folder,
            ..drawing.label().clone()
        },
    )]
}

/// Starts a folder with this drawing in it.
pub fn new_folder(drawings: &[Drawing], id: u64) -> Option<(Folder, Vec<DrawingCommand>)> {
    group(drawings, &[id])
}

/// Starts a folder with these drawings in it, whatever folders they were in. Ids that are no
/// drawing this version reads are left out; with none left there is no folder.
pub fn group(drawings: &[Drawing], ids: &[u64]) -> Option<(Folder, Vec<DrawingCommand>)> {
    let members: Vec<&Drawing> = ids.iter().filter_map(|id| find(drawings, *id)).collect();
    if members.is_empty() {
        return None;
    }
    let folder = Folder {
        id: next_folder_id(drawings),
        name: default_folder_name(drawings),
    };
    let commands = members
        .into_iter()
        .map(|drawing| {
            let label = Label {
                folder: Some(folder.clone()),
                ..drawing.label().clone()
            };
            replaced(drawing, label)
        })
        .collect();
    Some((folder, commands))
}

/// Dissolves a folder: its drawings stay, outside any folder.
pub fn ungroup(drawings: &[Drawing], folder: u64) -> Vec<DrawingCommand> {
    drawings
        .iter()
        .filter(|drawing| {
            drawing
                .label()
                .folder
                .as_ref()
                .is_some_and(|f| f.id == folder)
        })
        .map(|drawing| {
            replaced(
                drawing,
                Label {
                    folder: None,
                    ..drawing.label().clone()
                },
            )
        })
        .collect()
}

/// Hides or shows everything in a folder.
pub fn set_hidden(drawings: &[Drawing], folder: u64, hidden: bool) -> Vec<DrawingCommand> {
    changed_members(drawings, folder, |drawing| drawing.set_hidden(hidden))
}

/// Locks or unlocks everything in a folder.
pub fn set_locked(drawings: &[Drawing], folder: u64, locked: bool) -> Vec<DrawingCommand> {
    changed_members(drawings, folder, |drawing| drawing.set_locked(locked))
}

fn changed_members(
    drawings: &[Drawing],
    folder: u64,
    change: impl Fn(&mut Drawing),
) -> Vec<DrawingCommand> {
    drawings
        .iter()
        .filter(|drawing| {
            drawing
                .label()
                .folder
                .as_ref()
                .is_some_and(|f| f.id == folder)
        })
        .map(|drawing| {
            let mut changed = drawing.clone();
            change(&mut changed);
            DrawingCommand::Replace {
                id: drawing.id(),
                drawing: changed,
            }
        })
        .collect()
}

/// Deletes a folder with its drawings. A locked drawing is never deleted from the tree, so it
/// stays, outside the folder that is gone.
pub fn delete(drawings: &[Drawing], folder: u64) -> Vec<DrawingCommand> {
    drawings
        .iter()
        .filter(|drawing| {
            drawing
                .label()
                .folder
                .as_ref()
                .is_some_and(|f| f.id == folder)
        })
        .map(|drawing| {
            if drawing.locked() {
                replaced(
                    drawing,
                    Label {
                        folder: None,
                        ..drawing.label().clone()
                    },
                )
            } else {
                DrawingCommand::Remove(drawing.id())
            }
        })
        .collect()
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

    fn filed(commands: Vec<DrawingCommand>, mut drawings: Vec<Drawing>) -> Vec<Drawing> {
        apply_commands(&mut drawings, commands);
        drawings
    }

    fn folder_of(drawings: &[Drawing], id: u64) -> Option<u64> {
        drawings
            .iter()
            .find(|d| d.id() == id)?
            .label()
            .folder
            .as_ref()
            .map(|f| f.id)
    }

    #[test]
    fn renaming_cleans_the_text_and_empty_goes_back_to_the_default() {
        let drawings = vec![line(1)];
        let named = filed(rename_drawing(&drawings, 1, "  Entry  "), drawings);
        assert_eq!(named[0].label().name, "Entry");
        let unnamed = filed(rename_drawing(&named, 1, "   "), named);
        assert!(unnamed[0].label().is_empty());
        assert!(
            rename_drawing(&unnamed, 9, "x").is_empty(),
            "no such drawing"
        );
    }

    #[test]
    fn a_new_folder_takes_the_drawing_and_a_move_joins_it() {
        let drawings = vec![line(1), line(2), line(3)];
        let (folder, commands) = new_folder(&drawings, 2).unwrap();
        assert_eq!(folder.name, "Folder");
        let drawings = filed(commands, drawings);
        let drawings = filed(move_to_folder(&drawings, 3, Some(folder.id)), drawings);
        assert_eq!(members(&drawings, folder.id), [2, 3]);
        assert_eq!(folders(&drawings), std::slice::from_ref(&folder));
        let (second, _) = new_folder(&drawings, 1).unwrap();
        assert_eq!(
            (second.id, second.name.as_str()),
            (folder.id + 1, "Folder 2")
        );
        assert!(
            move_to_folder(&drawings, 1, Some(99)).is_empty(),
            "no such folder"
        );
        let out = filed(move_to_folder(&drawings, 3, None), drawings);
        assert_eq!(folder_of(&out, 3), None);
        assert_eq!(folder_of(&out, 2), Some(folder.id));
    }

    #[test]
    fn grouping_files_every_listed_drawing_in_one_new_folder() {
        let drawings = vec![line(1), line(2), line(3)];
        let (folder, commands) = group(&drawings, &[1, 3, 99]).expect("a folder");
        let drawings = filed(commands, drawings);
        assert_eq!(folder_of(&drawings, 1), Some(folder.id));
        assert_eq!(folder_of(&drawings, 2), None);
        assert_eq!(folder_of(&drawings, 3), Some(folder.id));
        assert!(group(&drawings, &[99]).is_none());
        assert!(group(&drawings, &[]).is_none());
    }

    #[test]
    fn renaming_a_folder_renames_it_in_every_member_and_never_to_nothing() {
        let (folder, commands) = new_folder(&[line(1), line(2)], 1).unwrap();
        let drawings = filed(commands, vec![line(1), line(2)]);
        let drawings = filed(move_to_folder(&drawings, 2, Some(folder.id)), drawings);
        assert!(rename_folder(&drawings, folder.id, " ").is_empty());
        let drawings = filed(rename_folder(&drawings, folder.id, "Plan"), drawings);
        assert!(
            drawings
                .iter()
                .all(|d| d.label().folder.as_ref().unwrap().name == "Plan")
        );
        assert_eq!(folders(&drawings).len(), 1);
    }

    #[test]
    fn ungrouping_keeps_the_drawings_and_their_names() {
        let drawings = filed(rename_drawing(&[line(1)], 1, "Entry"), vec![line(1)]);
        let (folder, commands) = new_folder(&drawings, 1).unwrap();
        let drawings = filed(commands, drawings);
        let out = filed(ungroup(&drawings, folder.id), drawings);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].label().name, "Entry");
        assert!(out[0].label().folder.is_none());
    }

    #[test]
    fn hiding_and_locking_a_folder_reach_every_member_only() {
        let (folder, commands) = new_folder(&[line(1), line(2), line(3)], 1).unwrap();
        let drawings = filed(commands, vec![line(1), line(2), line(3)]);
        let drawings = filed(move_to_folder(&drawings, 2, Some(folder.id)), drawings);
        let drawings = filed(set_hidden(&drawings, folder.id, true), drawings);
        let drawings = filed(set_locked(&drawings, folder.id, true), drawings);
        let state: Vec<_> = drawings.iter().map(|d| (d.hidden(), d.locked())).collect();
        assert_eq!(state, [(true, true), (true, true), (false, false)]);
    }

    #[test]
    fn deleting_a_folder_removes_its_drawings_and_spares_a_locked_one() {
        let (folder, commands) = new_folder(&[line(1), line(2), line(3)], 1).unwrap();
        let drawings = filed(commands, vec![line(1), line(2), line(3)]);
        let drawings = filed(move_to_folder(&drawings, 2, Some(folder.id)), drawings);
        let drawings = filed(move_to_folder(&drawings, 3, Some(folder.id)), drawings);
        let mut drawings = drawings;
        drawings[2].set_locked(true);
        let out = filed(delete(&drawings, folder.id), drawings);
        let ids: Vec<u64> = out.iter().map(Drawing::id).collect();
        assert_eq!(ids, [3]);
        assert!(
            folders(&out).is_empty(),
            "the folder is gone with its members"
        );
    }
}
