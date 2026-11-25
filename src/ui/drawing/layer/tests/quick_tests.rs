//! The temporary measure of a Shift+click, and Ctrl/Cmd+click building a selection.

use super::*;

const FIRST: Pos2 = pos2(300.0, 150.0);
const SECOND: Pos2 = pos2(450.0, 220.0);
const THIRD: Pos2 = pos2(520.0, 120.0);

fn phase(rig: &Rig) -> Option<QuickPhase> {
    rig.layer.quick.as_ref().map(|quick| quick.phase)
}

fn shift_click(rig: &mut Rig, at: Pos2) {
    rig.modifiers = Modifiers::SHIFT;
    rig.click(at);
    rig.modifiers = Modifiers::NONE;
}

fn nothing_saved(rig: &Rig, steps: usize) {
    assert!(rig.drawings.is_empty(), "never a stored drawing");
    assert_eq!(rig.undo_steps, steps, "never an undo step");
    assert!(rig.selected.is_empty(), "never selected");
}

#[test]
fn shift_click_starts_a_measure_that_follows_then_freezes_then_goes() {
    let mut rig = Rig::new();
    let steps = rig.undo_steps;
    shift_click(&mut rig, FIRST);
    assert_eq!(phase(&rig), Some(QuickPhase::Following));
    nothing_saved(&rig, steps);

    rig.move_to(SECOND);
    let quick = rig.layer.quick.as_ref().unwrap();
    assert!(
        rig.px(quick.b).distance(SECOND) < 1.0,
        "the second point follows"
    );
    assert!(rig.px(quick.a).distance(FIRST) < 1.0);

    rig.click(SECOND);
    assert_eq!(
        phase(&rig),
        Some(QuickPhase::Frozen),
        "the next plain click freezes"
    );
    rig.move_to(THIRD);
    let quick = rig.layer.quick.as_ref().unwrap();
    assert!(
        rig.px(quick.b).distance(SECOND) < 1.0,
        "frozen does not follow"
    );
    nothing_saved(&rig, steps);

    rig.click(THIRD);
    assert_eq!(phase(&rig), None, "the click after that removes it");
    nothing_saved(&rig, steps);
}

#[test]
fn shift_press_drag_release_measures_and_freezes() {
    let mut rig = Rig::new();
    let steps = rig.undo_steps;
    rig.modifiers = Modifiers::SHIFT;
    rig.move_to(FIRST);
    rig.press(FIRST);
    rig.move_to(pos2(380.0, 180.0));
    rig.move_to(SECOND);
    assert_eq!(phase(&rig), Some(QuickPhase::Dragging));
    assert!(rig.layer.claims_drag(), "the plot does not pan under it");
    rig.release(SECOND);
    rig.modifiers = Modifiers::NONE;
    assert_eq!(phase(&rig), Some(QuickPhase::Frozen));
    let quick = rig.layer.quick.as_ref().unwrap();
    assert!(rig.px(quick.b).distance(SECOND) < 1.0);
    nothing_saved(&rig, steps);
    rig.click(THIRD);
    assert_eq!(phase(&rig), None);
}

#[test]
fn escape_removes_the_measure_and_is_spent_on_it() {
    let mut rig = Rig::new();
    shift_click(&mut rig, FIRST);
    rig.move_to(SECOND);
    rig.key(Key::Escape);
    assert_eq!(phase(&rig), None);
    assert!(rig.escape_consumed);
}

#[test]
fn switching_tool_or_hiding_the_card_removes_the_measure() {
    let mut rig = Rig::new();
    shift_click(&mut rig, FIRST);
    rig.tool = Tool::TrendLine;
    rig.settle();
    assert_eq!(phase(&rig), None, "another tool");

    let mut rig = Rig::new();
    shift_click(&mut rig, FIRST);
    rig.skip_frames(Vec::new());
    rig.settle();
    assert_eq!(phase(&rig), None, "card unseen");

    let mut rig = Rig::new();
    shift_click(&mut rig, FIRST);
    rig.layer.abandon();
    assert_eq!(phase(&rig), None, "another market");
}

#[test]
fn shift_click_on_a_drawing_measures_instead_of_selecting_it() {
    let mut rig = Rig::new();
    rig.place(Tool::Ellipse);
    rig.tool = Tool::Cursor;
    rig.selected.clear();
    let at = rig.body(rig.last().id());
    shift_click(&mut rig, at);
    assert_eq!(phase(&rig), Some(QuickPhase::Following));
    assert!(rig.selected.is_empty());
    assert_eq!(rig.drawings.len(), 1, "no second drawing");
}

#[test]
fn ctrl_click_builds_a_selection_and_a_plain_click_replaces_it() {
    let mut rig = Rig::new();
    rig.place(Tool::Rectangle);
    rig.place(Tool::Triangle);
    let ids: Vec<u64> = rig.drawings.iter().map(Drawing::id).collect();
    rig.tool = Tool::Cursor;
    // The second used the same points: move it apart first.
    rig.selected = vec![ids[1]];
    let at = rig.body(ids[1]);
    rig.drag(at, at + vec2(0.0, 40.0));
    rig.selected.clear();
    let a = rig.body(ids[0]);
    let b = rig.body(ids[1]);
    rig.click(a);
    assert_eq!(rig.selected, vec![ids[0]]);
    rig.modifiers = Modifiers::COMMAND;
    rig.click(b);
    rig.modifiers = Modifiers::NONE;
    assert_eq!(rig.selected, vec![ids[0], ids[1]]);
    assert_eq!(phase(&rig), None, "Ctrl-click measures nothing");
    rig.click(b);
    assert_eq!(
        rig.selected,
        vec![ids[1]],
        "a plain click replaces the selection"
    );
}
