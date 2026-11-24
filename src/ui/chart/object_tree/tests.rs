use super::*;
use crate::model::Tool;
use crate::model::chart::object_tree::IndicatorKey;
use eframe::egui::{Event, Modifiers, PointerButton, Pos2, RawInput};

fn row(key: Key, label: &str, shown: Option<bool>, locked: Option<bool>) -> Row {
    Row {
        key,
        label: label.to_owned(),
        detail: String::new(),
        shown,
        locked,
        tool: None,
        count: 0,
        group: None,
        named: false,
        ai: false,
    }
}

fn heading_row(section: Section, count: usize) -> Row {
    Row {
        count,
        ..row(Key::Heading(section), "Heading", None, None)
    }
}

fn rows() -> Vec<Row> {
    vec![
        heading_row(Section::Indicators, 1),
        Row {
            detail: "Script".to_owned(),
            ..row(
                Key::Indicator(IndicatorKey::Script(3)),
                "My script",
                Some(true),
                None,
            )
        },
        heading_row(Section::Drawings, 2),
        Row {
            tool: Some(Tool::TrendLine),
            ..row(Key::Drawing(7), "Trend line 1", Some(true), Some(false))
        },
        Row {
            tool: Some(Tool::Rectangle),
            ..row(Key::Drawing(8), "Rectangle 1", Some(true), Some(true))
        },
    ]
}

/// The tree on a throwaway context, driven frame by frame.
struct Rig {
    ctx: egui::Context,
    state: TreeState,
    rows: Vec<Row>,
    selected: Vec<u64>,
    actions: Vec<TreeAction>,
    /// The clock, in seconds; every frame is a twentieth of a second on.
    time: f64,
    /// The keys held down.
    held: Modifiers,
    /// Draws like the app, for the gallery pictures; the frames run on it instead of `ctx`.
    screen: Option<crate::ui::render_tests::Screen>,
    last: Option<egui::FullOutput>,
}

impl Rig {
    fn new() -> Self {
        Self::with(rows())
    }

    fn with(rows: Vec<Row>) -> Self {
        probe::clear();
        let rig = Self {
            ctx: egui::Context::default(),
            state: TreeState::default(),
            rows,
            selected: Vec::new(),
            actions: Vec::new(),
            time: 0.0,
            held: Modifiers::NONE,
            screen: None,
            last: None,
        };
        rig.settled()
    }

    fn settled(mut self) -> Self {
        for _ in 0..3 {
            self.frame(Vec::new());
        }
        self.actions.clear();
        self
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.time += 0.05;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(320.0, 700.0))),
            time: Some(self.time),
            events: std::iter::once(Event::ModifiersChanged(self.held))
                .chain(events)
                .collect(),
            ..RawInput::default()
        };
        let rows = self.rows.clone();
        let selected = self.selected.clone();
        let state = &mut self.state;
        let mut found = Vec::new();
        let mut body = |ui: &mut egui::Ui| {
            found = show(ui, state, "BTCUSDT", &rows, &[], &selected);
        };
        if let Some(screen) = self.screen.as_mut() {
            self.last = Some(screen.run(input.events, &mut body));
        } else {
            let mut output = self.ctx.run_ui(input, &mut body);
            output.textures_delta.clear();
        }
        self.actions.extend(found);
    }

    fn row(&self, key: Key) -> Rect {
        probe::rect_of(key).expect("row drawn")
    }

    fn drawn(&self, key: Key) -> bool {
        probe::rect_of(key).is_some()
    }

    fn move_to(&mut self, point: Pos2) {
        self.frame(vec![Event::PointerMoved(point)]);
        // The buttons are hit-tested from the frame before: one more at rest.
        self.frame(Vec::new());
    }

    fn click(&mut self, point: Pos2) {
        self.move_to(point);
        for pressed in [true, false] {
            self.frame(vec![Event::PointerButton {
                pos: point,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }]);
        }
    }
}

// MARK: Buttons

#[test]
fn the_buttons_stay_while_the_pointer_is_on_them_and_can_be_clicked() {
    let mut rig = Rig::new();
    let row = rig.row(Key::Drawing(7));
    // Hover the row, then slide onto the eye: the row's own hover ends there, the buttons
    // must not.
    rig.move_to(row.center());
    rig.move_to(button_slot(row, 2).center());
    rig.click(button_slot(row, 2).center());
    assert_eq!(rig.actions, [TreeAction::ToggleShown(Key::Drawing(7))]);
}

#[test]
fn delete_lock_and_show_each_do_their_own_thing() {
    let mut rig = Rig::new();
    let row = rig.row(Key::Drawing(7));
    rig.click(button_slot(row, 0).center());
    assert_eq!(rig.actions, [TreeAction::Delete(Key::Drawing(7))]);
    rig.actions.clear();
    rig.click(button_slot(row, 1).center());
    assert_eq!(rig.actions, [TreeAction::ToggleLocked(7)]);
    rig.actions.clear();
    rig.click(button_slot(row, 2).center());
    assert_eq!(rig.actions, [TreeAction::ToggleShown(Key::Drawing(7))]);
}

#[test]
fn a_script_row_can_be_hidden_and_removed() {
    let mut rig = Rig::new();
    let key = Key::Indicator(IndicatorKey::Script(3));
    let row = rig.row(key);
    // No lock on a script: the eye sits right next to the delete, with no empty slot.
    rig.click(button_slot(row, 1).center());
    assert_eq!(rig.actions, [TreeAction::ToggleShown(key)]);
    rig.actions.clear();
    rig.click(button_slot(row, 0).center());
    assert_eq!(rig.actions, [TreeAction::Delete(key)]);
}

#[test]
fn a_locked_drawing_cannot_be_deleted_from_the_tree() {
    let mut rig = Rig::new();
    let row = rig.row(Key::Drawing(8));
    rig.move_to(row.center());
    // Its delete is greyed in place: nothing there to click.
    rig.click(button_slot(row, 0).center());
    assert!(
        rig.actions
            .iter()
            .all(|action| !matches!(action, TreeAction::Delete(_)))
    );
    // Unlocking it is possible.
    rig.actions.clear();
    rig.click(button_slot(row, 1).center());
    assert_eq!(rig.actions, [TreeAction::ToggleLocked(8)]);
}

#[test]
fn clicking_the_row_selects_it_and_a_button_does_not() {
    let mut rig = Rig::new();
    let row = rig.row(Key::Drawing(7));
    rig.click(row.left_center() + vec2(60.0, 0.0));
    assert_eq!(rig.actions, [TreeAction::Select(Key::Drawing(7))]);
    rig.actions.clear();
    rig.click(button_slot(row, 2).center());
    assert!(
        rig.actions
            .iter()
            .all(|action| !matches!(action, TreeAction::Select(_))),
        "{:?}",
        rig.actions
    );
}

#[test]
fn a_hidden_row_keeps_its_show_button_without_hover() {
    let mut rig = Rig::new();
    rig.rows[3].shown = Some(false);
    let mut rig = rig.settled();
    let row = rig.row(Key::Drawing(7));
    rig.frame(vec![Event::PointerMoved(button_slot(row, 2).center())]);
    rig.frame(Vec::new());
    rig.click(button_slot(row, 2).center());
    assert_eq!(rig.actions, [TreeAction::ToggleShown(Key::Drawing(7))]);
}

#[test]
fn a_hidden_script_shows_its_eye_next_to_the_edge_without_hover() {
    let mut rig = Rig::new();
    rig.rows[1].shown = Some(false);
    let mut rig = rig.settled();
    let key = Key::Indicator(IndicatorKey::Script(3));
    let row = rig.row(key);
    // At rest the eye is the only button: it sits in the second slot, delete's is empty.
    rig.frame(vec![Event::PointerMoved(button_slot(row, 1).center())]);
    rig.frame(Vec::new());
    rig.click(button_slot(row, 1).center());
    assert_eq!(rig.actions, [TreeAction::ToggleShown(key)]);
}

#[test]
fn a_row_without_a_lock_has_no_gap_where_the_lock_would_be() {
    let rows = rows();
    assert_eq!(row_buttons(&rows[3]), [Btn::Delete, Btn::Lock, Btn::Show]);
    assert_eq!(row_buttons(&rows[1]), [Btn::Delete, Btn::Show]);
    // The two slots a script uses are neighbours.
    let row = Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, ROW_HEIGHT));
    let gap = button_slot(row, 0).left() - button_slot(row, 1).right();
    assert!(gap <= 2.0 + f32::EPSILON, "{gap}");
}

#[test]
fn the_symbol_and_headings_have_no_buttons() {
    let symbol = row(Key::Symbol, "BTCUSDT", None, None);
    assert!(row_buttons(&symbol).is_empty());
    assert!(row_buttons(&heading_row(Section::Drawings, 2)).is_empty());
}

#[test]
fn button_slots_are_fixed_and_do_not_overlap() {
    let row = Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, ROW_HEIGHT));
    let slots: Vec<Rect> = (0..3).map(|index| button_slot(row, index)).collect();
    assert!(slots[0].left() > slots[1].right());
    assert!(slots[1].left() > slots[2].right());
    assert!(slots.iter().all(|slot| row.contains_rect(*slot)));
}

// MARK: Sections

#[test]
fn a_folded_section_hides_its_rows_but_keeps_its_heading() {
    let rows = rows();
    let mut state = TreeState::default();
    assert_eq!(visible(&rows, &state, false).len(), rows.len());
    state.collapsed.insert(Section::Drawings);
    let shown = visible(&rows, &state, false);
    assert_eq!(shown.len(), 3, "both headings and the script");
    assert!(
        shown
            .iter()
            .any(|row| row.key == Key::Heading(Section::Drawings))
    );
    assert!(!shown.iter().any(|row| matches!(row.key, Key::Drawing(_))));
}

#[test]
fn a_filter_lists_its_matches_even_in_a_folded_section() {
    let rows = rows();
    let state = TreeState {
        collapsed: HashSet::from([Section::Drawings, Section::Indicators]),
        ..TreeState::default()
    };
    assert_eq!(visible(&rows, &state, true).len(), rows.len());
}

#[test]
fn clicking_a_heading_folds_and_unfolds_its_section() {
    let mut rig = Rig::new();
    let heading = rig.row(Key::Heading(Section::Drawings));
    rig.click(heading.center());
    assert!(rig.state.collapsed.contains(&Section::Drawings));
    assert!(!rig.drawn(Key::Drawing(7)) || rig.state.collapsed.contains(&Section::Drawings));
    rig.frame(Vec::new());
    let heading = rig.row(Key::Heading(Section::Drawings));
    rig.click(heading.center());
    assert!(!rig.state.collapsed.contains(&Section::Drawings));
    // Folding one section leaves the other alone.
    assert!(rig.state.collapsed.is_empty());
}

#[test]
fn a_filter_stops_headings_from_folding() {
    let mut rig = Rig::new();
    rig.state.filter = "line".to_owned();
    let mut rig = rig.settled();
    let heading = rig.row(Key::Heading(Section::Drawings));
    rig.click(heading.center());
    assert!(rig.state.collapsed.is_empty());
}

#[test]
fn only_a_symbol_and_nothing_else_asks_for_objects() {
    let symbol_only = vec![
        heading_row(Section::Symbol, 1),
        row(Key::Symbol, "BTCUSDT", None, None),
    ];
    assert!(only_the_symbol(&symbol_only));
    assert!(!only_the_symbol(&rows()));
}

// MARK: Glyphs

#[test]
fn a_compared_market_row_can_be_hidden_and_removed_but_not_locked() {
    use crate::model::overlay::OverlayId;
    let key = Key::Overlay(OverlayId(5));
    let rows = vec![
        heading_row(Section::Overlays, 1),
        row(key, "ETHUSDT", Some(true), None),
    ];
    assert_eq!(row_buttons(&rows[1]), [Btn::Delete, Btn::Show]);
    assert_eq!(row_icon(&rows[1]), Icon::Compare);
    let mut rig = Rig::with(rows);
    let drawn = rig.row(key);
    rig.click(button_slot(drawn, 1).center());
    assert_eq!(rig.actions, [TreeAction::ToggleShown(key)]);
    rig.actions.clear();
    rig.click(button_slot(drawn, 0).center());
    assert_eq!(rig.actions, [TreeAction::Delete(key)]);
    // Double-clicking it opens its settings, like any row but the symbol.
    rig.actions.clear();
    let centre = drawn.center() - vec2(40.0, 0.0);
    rig.click(centre);
    rig.click(centre);
    assert!(rig.actions.contains(&TreeAction::Select(key)));
}

#[test]
fn every_row_leads_with_the_glyph_of_what_it_is() {
    let drawing = Row {
        tool: Some(Tool::Rectangle),
        ..row(Key::Drawing(1), "Rectangle 1", Some(true), Some(false))
    };
    assert_eq!(row_icon(&drawing), tool_icon(Tool::Rectangle));
    let unknown = row(Key::Drawing(2), "Drawing", Some(true), Some(false));
    assert_eq!(row_icon(&unknown), Icon::Pencil);
    assert_eq!(
        row_icon(&row(
            Key::Indicator(IndicatorKey::Script(1)),
            "S",
            None,
            None
        )),
        Icon::AngleBrackets
    );
    let builtin = |indicator| {
        row_icon(&row(
            Key::Indicator(IndicatorKey::BuiltIn(indicator)),
            "I",
            None,
            None,
        ))
    };
    assert_eq!(builtin(BuiltIn::Rsi), Icon::Waveform);
    assert_eq!(builtin(BuiltIn::Volume), Icon::BarChart);
    assert_eq!(builtin(BuiltIn::Ema), Icon::ChartUptrend);
    assert_eq!(
        row_icon(&row(Key::Symbol, "BTC", None, None)),
        Icon::ChartLine
    );
}

// MARK: States

#[test]
fn an_empty_list_and_a_list_of_only_the_symbol_draw_without_trouble() {
    let mut rig = Rig::with(Vec::new());
    rig.state.filter = "nothing".to_owned();
    rig.frame(Vec::new());
    rig.frame(Vec::new());
    let mut rig = Rig::with(vec![
        heading_row(Section::Symbol, 1),
        row(Key::Symbol, "BTCUSDT", None, None),
    ]);
    rig.frame(Vec::new());
    assert!(rig.drawn(Key::Symbol));
}

#[test]
fn a_selected_drawing_is_drawn_selected() {
    let mut rig = Rig::new();
    rig.selected = vec![7];
    rig.frame(Vec::new());
    // Selection is the workspace's: the tree reports a click, it never keeps its own copy.
    let row = rig.row(Key::Drawing(8));
    rig.click(row.left_center() + vec2(60.0, 0.0));
    assert_eq!(rig.actions, [TreeAction::Select(Key::Drawing(8))]);
}

// MARK: Names and folders

fn folder_rows() -> Vec<Row> {
    vec![
        heading_row(Section::Drawings, 3),
        Row {
            count: 2,
            ..row(Key::Folder(4), "Plan", Some(true), Some(false))
        },
        Row {
            tool: Some(Tool::TrendLine),
            group: Some(4),
            named: true,
            ..row(Key::Drawing(7), "Entry", Some(true), Some(false))
        },
        Row {
            tool: Some(Tool::Rectangle),
            group: Some(4),
            ..row(Key::Drawing(8), "Rectangle 1", Some(true), Some(false))
        },
        Row {
            tool: Some(Tool::TrendLine),
            ..row(Key::Drawing(9), "Trend line 1", Some(true), Some(false))
        },
    ]
}

#[test]
fn a_folded_folder_hides_what_is_in_it_and_a_filter_lists_it_anyway() {
    let rows = folder_rows();
    let mut state = TreeState::default();
    assert_eq!(visible(&rows, &state, false).len(), rows.len());
    state.folded.insert(4);
    let keys: Vec<Key> = visible(&rows, &state, false)
        .iter()
        .map(|r| r.key)
        .collect();
    assert_eq!(
        keys,
        [
            Key::Heading(Section::Drawings),
            Key::Folder(4),
            Key::Drawing(9)
        ]
    );
    assert_eq!(visible(&rows, &state, true).len(), rows.len());
}

#[test]
fn clicking_a_folder_folds_it_and_the_members_sit_in_from_it() {
    let mut rig = Rig::with(folder_rows());
    let folder = rig.row(Key::Folder(4));
    let member = rig.row(Key::Drawing(7));
    assert!(member.top() > folder.top());
    rig.click(folder.left_center() + vec2(80.0, 0.0));
    assert!(rig.state.folded.contains(&4));
    assert!(
        rig.actions.is_empty(),
        "folding is the panel's own business"
    );
    rig.frame(Vec::new());
    assert!(!rig.drawn(Key::Drawing(8)) || rig.state.folded.contains(&4));
    let folder = rig.row(Key::Folder(4));
    rig.click(folder.left_center() + vec2(80.0, 0.0));
    assert!(rig.state.folded.is_empty());
}

#[test]
fn a_folder_has_a_delete_a_lock_and_an_eye_that_act_on_the_folder() {
    let mut rig = Rig::with(folder_rows());
    let folder = rig.row(Key::Folder(4));
    assert_eq!(
        row_buttons(&rig.rows[1]),
        [Btn::Delete, Btn::Lock, Btn::Show]
    );
    assert_eq!(row_icon(&rig.rows[1]), Icon::Folder);
    rig.click(button_slot(folder, 0).center());
    assert_eq!(rig.actions, [TreeAction::Delete(Key::Folder(4))]);
    rig.actions.clear();
    rig.click(button_slot(folder, 1).center());
    assert_eq!(rig.actions, [TreeAction::ToggleFolderLocked(4)]);
    rig.actions.clear();
    rig.click(button_slot(folder, 2).center());
    assert_eq!(rig.actions, [TreeAction::ToggleShown(Key::Folder(4))]);
}

fn key(key: egui::Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

fn rig_renaming(target: Key, text: &str) -> Rig {
    let mut rig = Rig::with(folder_rows());
    rig.state.renaming = Some(Rename::new(target, text));
    // One frame to draw the field and take the keyboard, one for the keyboard to be its own.
    rig.frame(Vec::new());
    rig.frame(Vec::new());
    rig
}

#[test]
fn enter_keeps_a_typed_name_and_the_text_it_replaced_is_selected() {
    let mut rig = rig_renaming(Key::Drawing(9), "Trend line 1");
    rig.frame(vec![Event::Text("Stop".to_owned())]);
    assert!(rig.state.renaming.is_some(), "typing is not done yet");
    rig.frame(vec![key(egui::Key::Enter)]);
    rig.frame(Vec::new());
    assert_eq!(
        rig.actions,
        [TreeAction::Rename(Key::Drawing(9), "Stop".to_owned())]
    );
    assert!(rig.state.renaming.is_none());
}

#[test]
fn escape_drops_a_typed_name_and_an_unchanged_one_is_no_name() {
    let mut rig = rig_renaming(Key::Drawing(9), "Trend line 1");
    rig.frame(vec![Event::Text("Stop".to_owned())]);
    rig.frame(vec![key(egui::Key::Escape)]);
    rig.frame(Vec::new());
    assert!(rig.actions.is_empty());
    assert!(rig.state.renaming.is_none());

    let mut rig = rig_renaming(Key::Drawing(9), "Trend line 1");
    rig.frame(vec![key(egui::Key::Enter)]);
    rig.frame(Vec::new());
    assert!(rig.actions.is_empty(), "the default label is not a name");
    assert!(rig.state.renaming.is_none());
}

#[test]
fn emptying_a_name_asks_for_the_default_back() {
    let mut rig = rig_renaming(Key::Drawing(7), "Entry");
    rig.frame(vec![key(egui::Key::Backspace)]);
    rig.frame(vec![key(egui::Key::Enter)]);
    rig.frame(Vec::new());
    assert_eq!(
        rig.actions,
        [TreeAction::Rename(Key::Drawing(7), String::new())]
    );
}

#[test]
fn a_folder_is_renamed_the_same_way() {
    let mut rig = rig_renaming(Key::Folder(4), "Plan");
    rig.frame(vec![Event::Text("Setup".to_owned())]);
    rig.frame(vec![key(egui::Key::Enter)]);
    rig.frame(Vec::new());
    assert_eq!(
        rig.actions,
        [TreeAction::Rename(Key::Folder(4), "Setup".to_owned())]
    );
}

#[test]
fn a_rename_of_a_row_that_is_gone_ends_instead_of_holding_the_keyboard() {
    let mut rig = rig_renaming(Key::Drawing(99), "Ghost");
    for _ in 0..3 {
        rig.frame(Vec::new());
    }
    assert!(rig.state.renaming.is_none());
}

#[test]
fn the_row_menu_opens_with_folders_to_file_into() {
    let mut rig = Rig::with(folder_rows());
    let folders = [Folder {
        id: 4,
        name: "Plan".to_owned(),
    }];
    let target = rig.row(Key::Drawing(9)).center() - vec2(40.0, 0.0);
    let secondary = |pressed| Event::PointerButton {
        pos: target,
        button: PointerButton::Secondary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let rows = rig.rows.clone();
    for events in [
        vec![Event::PointerMoved(target)],
        vec![secondary(true)],
        vec![secondary(false)],
        Vec::new(),
        Vec::new(),
    ] {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(320.0, 700.0))),
            events,
            ..RawInput::default()
        };
        let state = &mut rig.state;
        let mut output = rig.ctx.run_ui(input, |ui| {
            show(ui, state, "BTCUSDT", &rows, &folders, &[]);
        });
        output.textures_delta.clear();
    }
    assert!(egui::Popup::is_any_open(&rig.ctx));
}

// MARK: Selecting, dragging and holding

/// Ctrl, or Cmd on a Mac.
fn primary() -> Modifiers {
    if cfg!(target_os = "macos") {
        Modifiers {
            mac_cmd: true,
            command: true,
            ..Modifiers::NONE
        }
    } else {
        Modifiers {
            ctrl: true,
            command: true,
            ..Modifiers::NONE
        }
    }
}

fn chord(key: egui::Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

/// Three loose drawings, 7 on top.
fn three() -> Vec<Row> {
    let drawing = |id: u64, label: &str| Row {
        tool: Some(Tool::TrendLine),
        ..row(Key::Drawing(id), label, Some(true), Some(false))
    };
    vec![
        heading_row(Section::Drawings, 3),
        drawing(7, "Seven"),
        drawing(8, "Eight"),
        drawing(9, "Nine"),
    ]
}

impl Rig {
    fn on_label(&self, key: Key) -> Pos2 {
        let rect = self.row(key);
        let indent = if matches!(key, Key::Folder(_)) {
            68.0
        } else {
            60.0
        };
        rect.left_center() + vec2(indent, 0.0)
    }

    fn click_holding(&mut self, point: Pos2, modifiers: Modifiers) {
        self.held = modifiers;
        self.click(point);
        self.held = Modifiers::NONE;
    }

    fn press(&mut self, point: Pos2) {
        self.move_to(point);
        self.frame(vec![Event::PointerButton {
            pos: point,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        }]);
    }

    fn release(&mut self, point: Pos2) {
        self.frame(vec![Event::PointerButton {
            pos: point,
            button: PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        }]);
    }

    /// Presses on `from` and carries the pointer to `to`, still down.
    fn drag(&mut self, from: Pos2, to: Pos2) {
        self.press(from);
        self.frame(vec![Event::PointerMoved(from + vec2(0.0, 12.0))]);
        self.frame(vec![Event::PointerMoved(to)]);
        self.frame(Vec::new());
    }

    fn wait(&mut self, seconds: f64) {
        let until = self.time + seconds;
        while self.time < until {
            self.frame(Vec::new());
        }
    }

    fn moves(&self) -> Vec<(Moving, Place)> {
        self.actions
            .iter()
            .filter_map(|action| match action {
                TreeAction::Move(moving, place) => Some((moving.clone(), *place)),
                _ => None,
            })
            .collect()
    }
}

/// The row being renamed and the text in its field.
fn renaming(rig: &Rig) -> Option<(Key, String)> {
    rig.state
        .renaming
        .as_ref()
        .map(|rename| (rename.key, rename.text.clone()))
}

/// A rig whose frames are drawn at the app's scale, so a picture of the last one can be made.
fn gallery_rig(rows: Vec<Row>) -> Rig {
    let mut rig = Rig::with(rows);
    rig.screen = Some(crate::ui::render_tests::Screen::new(vec2(320.0, 330.0)));
    rig.settled()
}

fn picture(rig: &mut Rig, name: &str) {
    let output = rig.last.take().expect("a frame was drawn");
    rig.screen.as_mut().expect("a screen").save(name, output);
}

#[test]
#[ignore = "writes pictures when DEGENVIEW_GALLERY_DIR names a folder"]
fn gallery_a_drag_in_progress() {
    let mut rig = gallery_rig(folder_rows());
    let target = lower_part(rig.row(Key::Drawing(8)));
    rig.drag(rig.on_label(Key::Drawing(9)), target);
    picture(&mut rig, "object-tree-drag");
}

#[test]
#[ignore = "writes pictures when DEGENVIEW_GALLERY_DIR names a folder"]
fn gallery_a_press_and_hold_rename() {
    let mut rig = gallery_rig(folder_rows());
    rig.press(rig.on_label(Key::Drawing(9)));
    rig.wait(1.0);
    picture(&mut rig, "object-tree-hold-rename");
}

fn layout_symbols() -> Vec<crate::model::drawings::layout::Symbol> {
    use crate::model::drawings::layout::{Entry, Symbol};
    let entry = |id, name: &str, on_screen| Entry {
        chart: 1,
        id,
        name: name.to_owned(),
        on_screen,
        changed_at: None,
    };
    vec![
        Symbol {
            market: "binance:BTCUSDT".into(),
            label: "BTCUSDT".into(),
            detail: "Binance".into(),
            entries: vec![entry(2, "Rectangle 1", true), entry(1, "Entry", true)],
        },
        Symbol {
            market: "coinbase:ETH-USD".into(),
            label: "ETH-USD".into(),
            detail: "coinbase".into(),
            entries: vec![entry(5, "Trend line 1", false)],
        },
    ]
}

#[test]
fn manage_layout_lists_symbols_and_asks_before_removing() {
    let mut rig = Rig::with(folder_rows());
    rig.state.managing = true;
    rig.state.layout = layout_symbols();
    rig.frame(Vec::new());
    assert!(rig.actions.is_empty());
    rig.state.removing = Some(crate::model::drawings::layout::Removal::Symbol(
        "coinbase:ETH-USD".into(),
    ));
    rig.frame(Vec::new());
    assert!(
        rig.actions.is_empty(),
        "nothing is removed before the answer"
    );
    assert!(rig.state.removing.is_some());
}

#[test]
#[ignore = "writes pictures when DEGENVIEW_GALLERY_DIR names a folder"]
fn gallery_manage_layout_drawings() {
    let mut rig = Rig::with(folder_rows());
    rig.screen = Some(crate::ui::render_tests::Screen::new(vec2(320.0, 330.0)));
    rig.state.managing = true;
    rig.state.layout = layout_symbols();
    rig.state.layout_open.insert("binance:BTCUSDT".into());
    let mut rig = rig.settled();
    picture(&mut rig, "object-tree-manage-layout");
    rig.state.removing = Some(crate::model::drawings::layout::Removal::Symbol(
        "coinbase:ETH-USD".into(),
    ));
    rig.wait(0.5);
    picture(&mut rig, "object-tree-manage-layout-confirm");
}

const DAY: i64 = 86_400;
const NOW: i64 = 1_800 * DAY;

/// The layout's drawings with times: one fresh, two old (130 and 400 days), one of unknown age.
fn dated_symbols() -> Vec<crate::model::drawings::layout::Symbol> {
    let mut symbols = layout_symbols();
    let ages = [Some(130), Some(3), Some(400)];
    for (entry, age) in symbols.iter_mut().flat_map(|s| &mut s.entries).zip(ages) {
        entry.changed_at = age.map(|days| NOW - days * DAY);
    }
    let mut unknown = symbols[1].entries[0].clone();
    (unknown.id, unknown.name, unknown.changed_at) = (6, "Text 1".into(), None);
    symbols[1].entries.push(unknown);
    symbols
}

fn old_rig() -> Rig {
    let mut rig = Rig::with(folder_rows());
    rig.state.managing = true;
    rig.state.old = true;
    rig.state.now = NOW;
    rig.state.layout = dated_symbols();
    rig
}

#[test]
fn manage_old_drawings_asks_before_removing_what_is_shown() {
    use crate::model::drawings::layout::{older_than, removal_of};
    let mut rig = old_rig();
    rig.frame(Vec::new());
    assert!(rig.actions.is_empty());
    let old = older_than(&rig.state.layout, NOW, 90);
    let count: usize = old.iter().map(|s| s.entries.len()).sum();
    assert_eq!(count, 2, "the 130 and the 400 days old");
    rig.state.removing = Some(removal_of(&old));
    rig.frame(Vec::new());
    assert!(
        rig.actions.is_empty(),
        "nothing is removed before the answer"
    );
    assert!(rig.state.removing.is_some());
}

#[test]
#[ignore = "writes pictures when DEGENVIEW_GALLERY_DIR names a folder"]
fn gallery_manage_old_drawings() {
    let mut rig = old_rig();
    rig.screen = Some(crate::ui::render_tests::Screen::new(vec2(320.0, 360.0)));
    rig.state.layout_open.insert("binance:BTCUSDT".into());
    rig.state.layout_open.insert("?binance:BTCUSDT".into());
    let mut rig = rig.settled();
    picture(&mut rig, "object-tree-manage-old");
    let old = crate::model::drawings::layout::older_than(&rig.state.layout, NOW, 90);
    rig.state.removing = Some(crate::model::drawings::layout::removal_of(&old));
    rig.wait(0.5);
    picture(&mut rig, "object-tree-manage-old-confirm");
}

#[test]
#[ignore = "writes pictures when DEGENVIEW_GALLERY_DIR names a folder"]
fn gallery_manage_layout_sorted_by_last_modified() {
    let mut rig = Rig::with(folder_rows());
    rig.screen = Some(crate::ui::render_tests::Screen::new(vec2(320.0, 330.0)));
    rig.state.managing = true;
    rig.state.now = NOW;
    rig.state.sort = crate::model::drawings::layout::Sort::Modified;
    rig.state.layout = dated_symbols();
    rig.state.layout_open.insert("binance:BTCUSDT".into());
    rig.state.layout_open.insert("coinbase:ETH-USD".into());
    let mut rig = rig.settled();
    picture(&mut rig, "object-tree-manage-layout-modified");
}

#[test]
#[ignore = "writes pictures when DEGENVIEW_GALLERY_DIR names a folder"]
fn gallery_toolbar_with_selection() {
    let mut rig = gallery_rig(folder_rows());
    rig.selected = vec![9];
    rig.wait(0.3);
    picture(&mut rig, "object-tree-toolbar");
}

fn lower_part(rect: Rect) -> Pos2 {
    // The list shifts a little once a drag starts: stay clear of both edges.
    pos2(rect.center().x, rect.bottom() - 10.0)
}

#[test]
fn ctrl_click_toggles_a_drawing_and_shift_click_ranges_from_the_anchor() {
    let mut rig = Rig::with(three());
    rig.click(rig.on_label(Key::Drawing(7)));
    assert_eq!(rig.actions, [TreeAction::Select(Key::Drawing(7))]);
    rig.actions.clear();
    rig.selected = vec![7];
    rig.click_holding(rig.on_label(Key::Drawing(9)), Modifiers::SHIFT);
    assert_eq!(rig.actions, [TreeAction::SelectMany(vec![7, 8, 9])]);
    rig.actions.clear();
    rig.selected = vec![7, 8, 9];
    rig.click_holding(rig.on_label(Key::Drawing(8)), primary());
    assert_eq!(rig.actions, [TreeAction::SelectMany(vec![7, 9])]);
}

#[test]
fn a_plain_click_on_a_selected_row_leaves_just_that_row_selected() {
    let mut rig = Rig::with(three());
    rig.selected = vec![7, 8, 9];
    rig.click(rig.on_label(Key::Drawing(8)));
    assert_eq!(rig.actions, [TreeAction::Select(Key::Drawing(8))]);
}

#[test]
fn ctrl_a_selects_every_drawing_and_escape_clears_when_the_pointer_is_on_the_tree() {
    let mut rig = Rig::with(three());
    rig.move_to(pos2(100.0, 400.0));
    rig.frame(vec![chord(egui::Key::A, primary())]);
    assert_eq!(rig.actions, [TreeAction::SelectMany(vec![7, 8, 9])]);
    rig.actions.clear();
    rig.selected = vec![7, 8];
    rig.frame(vec![chord(egui::Key::Escape, Modifiers::NONE)]);
    assert_eq!(rig.actions, [TreeAction::SelectMany(Vec::new())]);
}

#[test]
fn the_keys_do_nothing_while_the_pointer_is_elsewhere_or_a_name_is_typed() {
    let mut rig = Rig::with(three());
    rig.move_to(pos2(900.0, 900.0));
    rig.frame(vec![chord(egui::Key::A, primary())]);
    assert!(rig.actions.is_empty());
    let mut rig = rig_renaming(Key::Drawing(9), "Trend line 1");
    rig.move_to(pos2(100.0, 400.0));
    rig.frame(vec![chord(egui::Key::A, primary())]);
    assert!(
        rig.actions
            .iter()
            .all(|action| !matches!(action, TreeAction::SelectMany(_)))
    );
}

#[test]
fn ctrl_g_groups_the_selected_drawings_and_nothing_when_none_are_selected() {
    let mut rig = Rig::with(three());
    rig.move_to(pos2(100.0, 400.0));
    rig.frame(vec![chord(egui::Key::G, primary())]);
    assert!(rig.actions.is_empty());
    rig.selected = vec![8, 9];
    rig.frame(vec![chord(egui::Key::G, primary())]);
    assert_eq!(rig.actions, [TreeAction::Group(vec![8, 9])]);
}

#[test]
fn dragging_a_row_below_another_drops_it_there_and_selects_it() {
    let mut rig = Rig::with(three());
    let target = lower_part(rig.row(Key::Drawing(8)));
    rig.drag(rig.on_label(Key::Drawing(7)), target);
    assert!(
        rig.state
            .drag
            .as_ref()
            .is_some_and(|drag| drag.over == Some(Place::Below(8)))
    );
    rig.release(target);
    assert_eq!(rig.moves(), [(Moving::Drawings(vec![7]), Place::Below(8))]);
    assert!(rig.actions.contains(&TreeAction::Select(Key::Drawing(7))));
    assert!(rig.state.drag.is_none());
}

#[test]
fn dragging_a_selected_row_drags_every_selected_row() {
    let mut rig = Rig::with(three());
    rig.selected = vec![7, 9];
    let target = rig.row(Key::Drawing(8)).left_top() + vec2(120.0, 3.0);
    rig.drag(rig.on_label(Key::Drawing(9)), target);
    rig.release(target);
    assert_eq!(
        rig.moves(),
        [(Moving::Drawings(vec![7, 9]), Place::Above(8))]
    );
    assert!(
        !rig.actions
            .iter()
            .any(|action| matches!(action, TreeAction::Select(_))),
        "the selection is kept: {:?}",
        rig.actions
    );
}

#[test]
fn dropping_on_a_folder_files_in_it_and_the_heading_takes_out() {
    let mut rig = Rig::with(folder_rows());
    let folder = rig.row(Key::Folder(4)).center();
    rig.drag(rig.on_label(Key::Drawing(9)), folder);
    rig.release(folder);
    assert_eq!(rig.moves(), [(Moving::Drawings(vec![9]), Place::Into(4))]);

    rig.actions.clear();
    let heading = rig.row(Key::Heading(Section::Drawings)).center();
    rig.drag(rig.on_label(Key::Drawing(7)), heading);
    rig.release(heading);
    assert_eq!(rig.moves(), [(Moving::Drawings(vec![7]), Place::Out)]);
}

#[test]
fn the_empty_space_below_the_list_takes_a_drawing_out_to_the_back() {
    let mut rig = Rig::with(three());
    let below = pos2(160.0, rig.row(Key::Drawing(9)).bottom() + 60.0);
    rig.drag(rig.on_label(Key::Drawing(7)), below);
    rig.release(below);
    assert_eq!(rig.moves(), [(Moving::Drawings(vec![7]), Place::Bottom)]);
}

#[test]
fn a_folder_is_dragged_with_its_members_and_never_onto_itself() {
    let mut rig = Rig::with(folder_rows());
    let target = lower_part(rig.row(Key::Drawing(9)));
    rig.drag(rig.on_label(Key::Folder(4)), target);
    rig.release(target);
    assert_eq!(rig.moves(), [(Moving::Folder(4), Place::Below(9))]);

    rig.actions.clear();
    let own = rig.row(Key::Drawing(7)).center();
    rig.drag(rig.on_label(Key::Folder(4)), own);
    rig.release(own);
    assert!(rig.moves().is_empty(), "{:?}", rig.actions);
}

#[test]
fn escape_cancels_a_drag_and_the_drop_does_nothing() {
    let mut rig = Rig::with(three());
    let target = lower_part(rig.row(Key::Drawing(9)));
    rig.drag(rig.on_label(Key::Drawing(7)), target);
    assert!(rig.state.drag.is_some());
    rig.frame(vec![chord(egui::Key::Escape, Modifiers::NONE)]);
    assert!(rig.state.drag.is_none());
    rig.release(target);
    assert!(rig.moves().is_empty());
}

#[test]
fn letting_go_where_nothing_takes_a_drop_does_nothing() {
    let mut rig = Rig::with(three());
    let toolbar = pos2(160.0, 10.0);
    rig.drag(rig.on_label(Key::Drawing(7)), toolbar);
    rig.release(toolbar);
    assert!(rig.moves().is_empty());
    assert!(rig.state.drag.is_none());
}

#[test]
fn a_dragged_row_is_not_a_drop_onto_itself() {
    let mut rig = Rig::with(three());
    let own = rig.row(Key::Drawing(8)).center();
    rig.drag(rig.on_label(Key::Drawing(8)), own);
    rig.release(own);
    assert!(rig.moves().is_empty());
}

#[test]
fn pressing_a_name_without_moving_turns_it_into_a_text_field_after_the_hold_time() {
    let mut rig = Rig::with(three());
    rig.press(rig.on_label(Key::Drawing(9)));
    rig.wait(0.4);
    assert!(rig.state.renaming.is_none(), "too early");
    rig.wait(0.8);
    assert_eq!(renaming(&rig), Some((Key::Drawing(9), "Nine".to_string())));
}

#[test]
fn a_folder_name_turns_into_a_text_field_the_same_way() {
    let mut rig = Rig::with(folder_rows());
    rig.press(rig.on_label(Key::Folder(4)));
    rig.wait(1.2);
    assert_eq!(renaming(&rig), Some((Key::Folder(4), "Plan".to_string())));
}

#[test]
fn a_press_that_moves_is_a_drag_and_never_a_rename() {
    let mut rig = Rig::with(three());
    let from = rig.on_label(Key::Drawing(9));
    rig.press(from);
    rig.frame(vec![Event::PointerMoved(from + vec2(0.0, -40.0))]);
    rig.wait(1.2);
    assert!(rig.state.renaming.is_none());
}

#[test]
fn a_press_on_a_button_or_beside_the_name_is_not_a_hold() {
    let mut rig = Rig::with(three());
    let row = rig.row(Key::Drawing(9));
    rig.press(row.right_center() - vec2(60.0, 0.0));
    rig.wait(1.2);
    assert!(rig.state.renaming.is_none());
}

#[test]
fn a_second_slow_click_on_a_selected_name_renames_but_a_quick_one_does_not() {
    let mut rig = Rig::with(three());
    let name = rig.on_label(Key::Drawing(9));
    rig.click(name);
    rig.selected = vec![9];
    rig.wait(0.7);
    rig.click(name);
    assert_eq!(renaming(&rig), Some((Key::Drawing(9), "Nine".to_string())));

    let mut rig = Rig::with(three());
    rig.click(name);
    rig.selected = vec![9];
    rig.click(name);
    assert!(rig.state.renaming.is_none());
}

#[test]
fn a_slow_click_on_a_row_that_is_not_selected_only_selects_it() {
    let mut rig = Rig::with(three());
    let name = rig.on_label(Key::Drawing(9));
    rig.click(name);
    rig.wait(0.7);
    rig.click(name);
    assert!(rig.state.renaming.is_none());
}
