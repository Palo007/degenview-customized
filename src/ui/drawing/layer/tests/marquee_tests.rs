//! The Ctrl/Cmd+drag selection box.

use super::*;

/// Two shapes apart from each other: the first around the top left, the second lower right.
fn two_apart() -> (Rig, u64, u64) {
    let mut rig = Rig::new();
    rig.place(Tool::Rectangle);
    rig.place(Tool::Triangle);
    let (first, second) = (rig.drawings[0].id(), rig.drawings[1].id());
    rig.tool = Tool::Cursor;
    rig.selected = vec![second];
    let at = rig.body(second);
    rig.drag(at, at + vec2(0.0, 40.0));
    rig.selected.clear();
    rig.undo_steps = 0;
    (rig, first, second)
}

fn around(rig: &Rig, id: u64) -> (Pos2, Pos2) {
    // Around the first anchor only: the other shape's nearest one is 40 points lower.
    let anchor = rig
        .drawings
        .iter()
        .find(|d| d.id() == id)
        .unwrap()
        .anchors()[0];
    let rect = Rect::from_center_size(rig.px(anchor), vec2(16.0, 16.0));
    (rect.min, rect.max)
}

fn ctrl_drag(rig: &mut Rig, from: Pos2, to: Pos2) {
    rig.modifiers = Modifiers::COMMAND;
    rig.drag(from, to);
    rig.modifiers = Modifiers::NONE;
}

#[test]
fn the_box_selects_what_it_takes_in_and_skips_the_rest() {
    let (mut rig, first, second) = two_apart();
    let (min, max) = around(&rig, first);
    ctrl_drag(&mut rig, min, max);
    assert!(rig.selected.contains(&first), "{:?}", rig.selected);
    assert!(!rig.selected.contains(&second));
    assert_eq!(rig.undo_steps, 0, "a selection is no undo step");
    assert!(!rig.layer.claims_drag(), "no pan claimed after release");
    assert!(rig.layer.marquee.is_none());
}

#[test]
fn the_box_adds_to_the_selection() {
    let (mut rig, first, second) = two_apart();
    rig.selected = vec![second];
    let (min, max) = around(&rig, first);
    ctrl_drag(&mut rig, min, max);
    assert!(rig.selected.contains(&first) && rig.selected.contains(&second));
}

#[test]
fn a_hidden_drawing_is_not_taken() {
    let (mut rig, first, _) = two_apart();
    rig.drawings[0].set_hidden(true);
    let (min, max) = around(&rig, first);
    ctrl_drag(&mut rig, min, max);
    assert!(!rig.selected.contains(&first));
}

#[test]
fn the_box_follows_the_pointer_claims_the_drag_and_escape_cancels_it() {
    let (mut rig, first, _) = two_apart();
    let (min, max) = around(&rig, first);
    rig.modifiers = Modifiers::COMMAND;
    rig.move_to(min);
    rig.press(min);
    rig.move_to(min + vec2(30.0, 30.0));
    rig.move_to(max);
    assert!(rig.layer.claims_drag());
    assert_eq!(rig.layer.marquee.map(|r| r.max), Some(max));
    rig.key(Key::Escape);
    assert!(rig.layer.marquee.is_none());
    rig.release(max);
    rig.modifiers = Modifiers::NONE;
    assert!(rig.selected.is_empty(), "cancelled: nothing changed");
    assert!(rig.escape_consumed);
}

#[test]
fn a_ctrl_click_still_toggles_and_a_tool_switch_cancels_the_box() {
    let (mut rig, first, _) = two_apart();
    let at = rig.body(first);
    rig.modifiers = Modifiers::COMMAND;
    rig.click(at);
    assert_eq!(rig.selected, vec![first]);
    rig.click(at);
    assert!(rig.selected.is_empty());
    rig.modifiers = Modifiers::NONE;

    let (min, max) = around(&rig, first);
    rig.modifiers = Modifiers::COMMAND;
    rig.move_to(min);
    rig.press(min);
    rig.move_to(max);
    rig.tool = Tool::TrendLine;
    rig.settle();
    assert!(rig.layer.marquee.is_none());
}
