//! The app's keyboard shortcuts, one table, resolved per platform.
//!
//! egui's `Modifiers::command` is ⌘ on macOS but Ctrl everywhere else, and Ctrl also sets `ctrl`
//! on Windows/Linux — so hand-tested `command && !ctrl` conditions are wrong off macOS. Every
//! shortcut is declared here with its macOS and Windows/Linux chords; call sites ask
//! [`Shortcut::pressed`] and show [`Shortcut::label`] / [`Shortcut::hint`], so the key that works
//! and the key the UI names can never drift apart.

use crate::i18n::tr;
use eframe::egui::{Event, InputState, Key, Modifiers};

/// One key combination. On macOS `primary` is ⌘ and `control` is ⌃; elsewhere either one means Ctrl.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Chord {
    primary: bool,
    control: bool,
    alt: bool,
    shift: bool,
    key: Key,
}

impl Chord {
    const fn new(key: Key) -> Self {
        Self {
            primary: false,
            control: false,
            alt: false,
            shift: false,
            key,
        }
    }

    /// ⌘ on macOS, Ctrl elsewhere.
    const fn primary(mut self) -> Self {
        self.primary = true;
        self
    }

    /// A literal Control key (⌃ on macOS).
    const fn control(mut self) -> Self {
        self.control = true;
        self
    }

    const fn alt(mut self) -> Self {
        self.alt = true;
        self
    }

    const fn shift(mut self) -> Self {
        self.shift = true;
        self
    }

    /// Whether `modifiers` + `key` is exactly this chord. Extra modifiers do not match.
    fn matches(self, is_mac: bool, key: Key, modifiers: Modifiers) -> bool {
        if key != self.key || modifiers.alt != self.alt || modifiers.shift != self.shift {
            return false;
        }
        if is_mac {
            modifiers.mac_cmd == self.primary && modifiers.ctrl == self.control
        } else {
            modifiers.ctrl == (self.primary || self.control)
        }
    }

    fn label(self, is_mac: bool) -> String {
        let key = key_name(self.key);
        if is_mac {
            // The system's own order: ⌃ ⌥ ⇧ ⌘.
            let mut text = String::new();
            for (on, glyph) in [
                (self.control, '⌃'),
                (self.alt, '⌥'),
                (self.shift, '⇧'),
                (self.primary, '⌘'),
            ] {
                if on {
                    text.push(glyph);
                }
            }
            text.push_str(key);
            text
        } else {
            let mut parts = Vec::new();
            if self.primary || self.control {
                parts.push("Ctrl");
            }
            // TradingView's order: Ctrl+Alt+R, Alt+Shift+R.
            if self.alt {
                parts.push("Alt");
            }
            if self.shift {
                parts.push("Shift");
            }
            parts.push(key);
            parts.join("+")
        }
    }
}

fn key_name(key: Key) -> &'static str {
    match key {
        Key::ArrowUp => "↑",
        Key::ArrowDown => "↓",
        Key::ArrowLeft => "←",
        Key::ArrowRight => "→",
        Key::Slash => "/",
        Key::Space => "Space",
        Key::Escape => "Esc",
        Key::Enter => "Enter",
        Key::Period => ".",
        Key::A => "A",
        Key::R => "R",
        Key::B => "B",
        Key::C => "C",
        Key::D => "D",
        Key::E => "E",
        Key::F => "F",
        Key::G => "G",
        Key::H => "H",
        Key::I => "I",
        Key::J => "J",
        Key::K => "K",
        Key::L => "L",
        Key::N => "N",
        Key::O => "O",
        Key::P => "P",
        Key::S => "S",
        Key::T => "T",
        Key::Tab => "Tab",
        Key::Comma => ",",
        Key::V => "V",
        Key::W => "W",
        Key::X => "X",
        Key::Y => "Y",
        Key::Z => "Z",
        Key::F1 => "F1",
        Key::F2 => "F2",
        Key::F3 => "F3",
        Key::F5 => "F5",
        Key::F6 => "F6",
        Key::F7 => "F7",
        Key::F8 => "F8",
        Key::F9 => "F9",
        Key::F10 => "F10",
        Key::F11 => "F11",
        Key::F12 => "F12",
        _ => "?",
    }
}

/// An action's chords per platform. The first chord is the one shown; the rest are aliases.
#[derive(Clone, Copy, Debug)]
pub struct Shortcut {
    mac: &'static [Chord],
    other: &'static [Chord],
    initial_press_only: bool,
}

impl Shortcut {
    const fn new(mac: &'static [Chord], other: &'static [Chord]) -> Self {
        Self {
            mac,
            other,
            initial_press_only: false,
        }
    }

    const fn once_per_press(mut self) -> Self {
        self.initial_press_only = true;
        self
    }

    fn chords(&self, is_mac: bool) -> &'static [Chord] {
        if is_mac { self.mac } else { self.other }
    }

    pub fn matches_for(&self, is_mac: bool, key: Key, modifiers: Modifiers) -> bool {
        self.chords(is_mac)
            .iter()
            .any(|chord| chord.matches(is_mac, key, modifiers))
    }

    /// Whether a key struck with Option held matches an Option chord by where it sits on the
    /// keyboard. Option turns a letter into a symbol (⌥L types `¬` on a US layout, `@` on a German
    /// one), and which egui key that symbol resolves to depends on the layout, so the letter the
    /// chord names cannot be read from it. The key's position can. Chords without Option still go
    /// by the key the layout gives, so Dvorak and the like keep their own letters.
    fn matches_option_physical(&self, is_mac: bool, physical: Key, modifiers: Modifiers) -> bool {
        modifiers.alt
            && self
                .chords(is_mac)
                .iter()
                .any(|chord| chord.alt && chord.matches(is_mac, physical, modifiers))
    }

    /// Whether this shortcut's key event is among `input`'s this frame. Leaves the event in place.
    pub fn peek(&self, input: &InputState) -> bool {
        input.events.iter().any(|event| self.matches_event(event))
    }

    /// Like [`Self::peek`], and takes the event so no other widget sees it.
    pub fn consume(&self, input: &mut InputState) -> bool {
        let mut pressed = false;
        input.events.retain(|event| {
            let hit = self.matches_event(event);
            pressed |= hit;
            !hit
        });
        pressed
    }

    fn matches_event(&self, event: &Event) -> bool {
        let Event::Key {
            key,
            physical_key,
            pressed: true,
            repeat,
            modifiers,
        } = event
        else {
            return false;
        };
        if self.initial_press_only && *repeat {
            return false;
        }
        self.matches_for(is_mac(), *key, *modifiers)
            || physical_key.is_some_and(|physical| {
                self.matches_option_physical(is_mac(), physical, *modifiers)
            })
    }

    pub fn label_for(&self, is_mac: bool) -> String {
        self.chords(is_mac)
            .first()
            .map(|chord| chord.label(is_mac))
            .unwrap_or_default()
    }

    /// The chord to show on this platform, like `⌘S` or `Ctrl+S`.
    pub fn label(&self) -> String {
        self.label_for(is_mac())
    }

    /// `text` with the chord appended: "Save the script (⌘S)".
    pub fn hint(&self, text: &str) -> String {
        tr!("{text} ({shortcut})", text = text, shortcut = self.label())
    }
}

/// Whether the platform uses ⌘-style shortcuts. Matches egui's own `is_mac`.
pub const fn is_mac() -> bool {
    cfg!(target_os = "macos")
}

const S: Chord = Chord::new(Key::S).primary();

/// Save the script or the layout.
pub const SAVE: Shortcut = Shortcut::new(&[S], &[S]);

/// Open a new tab. macOS gets ⌘T from File ▸ New Tab; this is for every other platform.
pub const NEW_TAB: Shortcut = Shortcut::new(
    &[Chord::new(Key::T).primary()],
    &[Chord::new(Key::T).primary()],
);

/// Open Settings. macOS gets ⌘, from the app menu; this is for every other platform, where Ctrl+,
/// is the usual key for Preferences.
pub const OPEN_SETTINGS: Shortcut = Shortcut::new(
    &[Chord::new(Key::Comma).primary()],
    &[Chord::new(Key::Comma).primary()],
);

/// Create a script in the Pine Studio. macOS gets ⌘N from File ▸ New Script; this is for every
/// other platform.
pub const NEW_SCRIPT: Shortcut = Shortcut::new(
    &[Chord::new(Key::N).primary()],
    &[Chord::new(Key::N).primary()],
);

/// Close the tab in front. macOS gets ⌘W from File ▸ Close Tab.
pub const CLOSE_TAB: Shortcut = Shortcut::new(
    &[Chord::new(Key::W).primary()],
    &[Chord::new(Key::W).primary()],
);

/// Show the next tab of the window.
pub const NEXT_TAB: Shortcut = Shortcut::new(
    &[Chord::new(Key::Tab).control()],
    &[Chord::new(Key::Tab).primary()],
);

/// Show the previous tab of the window.
pub const PREVIOUS_TAB: Shortcut = Shortcut::new(
    &[Chord::new(Key::Tab).control().shift()],
    &[Chord::new(Key::Tab).primary().shift()],
);

/// Open the Pine Studio's script picker.
pub const OPEN_SCRIPT_PICKER: Shortcut = Shortcut::new(
    &[Chord::new(Key::S).control().primary()],
    &[Chord::new(Key::B).primary()],
);

/// Show or hide the Pine Studio's preview chart.
pub const TOGGLE_PREVIEW_CHART: Shortcut = Shortcut::new(
    &[Chord::new(Key::P).alt().primary()],
    &[Chord::new(Key::P).primary().shift()],
);

pub const FIND: Shortcut = Shortcut::new(
    &[Chord::new(Key::F).primary()],
    &[Chord::new(Key::F).primary()],
);

pub const FIND_NEXT: Shortcut = Shortcut::new(
    &[Chord::new(Key::G).primary()],
    &[Chord::new(Key::F3), Chord::new(Key::G).primary()],
);

pub const FIND_PREVIOUS: Shortcut = Shortcut::new(
    &[Chord::new(Key::G).primary().shift()],
    &[
        Chord::new(Key::F3).shift(),
        Chord::new(Key::G).primary().shift(),
    ],
);

pub const TOGGLE_COMMENT: Shortcut = Shortcut::new(
    &[Chord::new(Key::Slash).primary()],
    &[Chord::new(Key::Slash).primary()],
);

pub const MOVE_LINE_UP: Shortcut = Shortcut::new(
    &[Chord::new(Key::ArrowUp).alt()],
    &[Chord::new(Key::ArrowUp).alt()],
);
pub const MOVE_LINE_DOWN: Shortcut = Shortcut::new(
    &[Chord::new(Key::ArrowDown).alt()],
    &[Chord::new(Key::ArrowDown).alt()],
);
pub const DUPLICATE_LINE_UP: Shortcut = Shortcut::new(
    &[Chord::new(Key::ArrowUp).alt().shift()],
    &[Chord::new(Key::ArrowUp).alt().shift()],
);
pub const DUPLICATE_LINE_DOWN: Shortcut = Shortcut::new(
    &[Chord::new(Key::ArrowDown).alt().shift()],
    &[Chord::new(Key::ArrowDown).alt().shift()],
);

/// Open the completion list on demand. Alt+Esc is the Windows window switcher, so it is Mac-only.
/// F5 was an alias until the debugger took it: it starts and continues a debugging session.
pub const COMPLETE: Shortcut = Shortcut::new(
    &[
        Chord::new(Key::Space).control(),
        Chord::new(Key::Escape).alt(),
    ],
    &[Chord::new(Key::Space).control()],
);

/// Jump from a name to where it is declared (the editor also does it on ⌘-click). The Mac chord is
/// Xcode's: F12 and F2 are media keys there unless Fn is held.
pub const GO_TO_DEFINITION: Shortcut = Shortcut::new(
    &[Chord::new(Key::J).control().primary(), Chord::new(Key::F12)],
    &[Chord::new(Key::F12)],
);

/// Rename the declared name at the caret, and every use of it. The Mac chord is Xcode's Edit All in
/// Scope.
pub const RENAME_SYMBOL: Shortcut = Shortcut::new(
    &[Chord::new(Key::E).control().primary(), Chord::new(Key::F2)],
    &[Chord::new(Key::F2)],
);

/// Multiple carets, as in Sublime Text. The first adds the next match of the selection (the word
/// at a bare caret); ⌘D is also Duplicate on the chart, which is never under a focused editor.
pub const SELECT_NEXT_OCCURRENCE: Shortcut = Shortcut::new(
    &[Chord::new(Key::D).primary()],
    &[Chord::new(Key::D).primary()],
);

/// Selects every match of the selection (the word at a bare caret).
pub const SELECT_ALL_OCCURRENCES: Shortcut = Shortcut::new(
    &[
        Chord::new(Key::F3).alt(),
        Chord::new(Key::G).control().primary(),
    ],
    &[Chord::new(Key::F3).alt()],
);

/// Adds a caret on the line above the topmost caret.
pub const ADD_CURSOR_ABOVE: Shortcut = Shortcut::new(
    &[Chord::new(Key::ArrowUp).control().shift()],
    &[Chord::new(Key::ArrowUp).primary().alt()],
);

/// Adds a caret on the line below the bottommost caret.
pub const ADD_CURSOR_BELOW: Shortcut = Shortcut::new(
    &[Chord::new(Key::ArrowDown).control().shift()],
    &[Chord::new(Key::ArrowDown).primary().alt()],
);

// The debugger. Off the Mac the keys are Visual Studio Code's; on the Mac, Xcode's, because F5 and
// F10/F11 belong to the system there (and F11 to Show Desktop). F9 sets a breakpoint on both.

/// Starts debugging, or continues a stopped script.
pub const DEBUG_CONTINUE: Shortcut = Shortcut::new(
    &[Chord::new(Key::Y).control().primary()],
    &[Chord::new(Key::F5)],
);
/// Stops a running script at its next statement.
pub const DEBUG_PAUSE: Shortcut = Shortcut::new(
    &[Chord::new(Key::P).control().primary()],
    &[Chord::new(Key::F6)],
);
pub const DEBUG_STEP_OVER: Shortcut =
    Shortcut::new(&[Chord::new(Key::F6)], &[Chord::new(Key::F10)]);
pub const DEBUG_STEP_INTO: Shortcut =
    Shortcut::new(&[Chord::new(Key::F7)], &[Chord::new(Key::F11)]);
pub const DEBUG_STEP_OUT: Shortcut =
    Shortcut::new(&[Chord::new(Key::F8)], &[Chord::new(Key::F11).shift()]);
/// Runs to the first statement of the next bar.
pub const DEBUG_STEP_BAR: Shortcut = Shortcut::new(
    &[Chord::new(Key::B).control().primary()],
    &[Chord::new(Key::F7)],
);
pub const DEBUG_STOP: Shortcut = Shortcut::new(
    &[Chord::new(Key::Period).primary()],
    &[Chord::new(Key::F5).shift()],
);
pub const DEBUG_RESTART: Shortcut = Shortcut::new(
    &[Chord::new(Key::R).primary().shift()],
    &[Chord::new(Key::F5).primary().shift()],
);
/// Turns the Pine Studio's profiler on or off.
pub const PROFILER_TOGGLE: Shortcut = Shortcut::new(
    &[Chord::new(Key::R).alt().primary()],
    &[Chord::new(Key::R).alt().primary()],
);
/// Sets or clears a breakpoint on the caret's line.
pub const DEBUG_TOGGLE_BREAKPOINT: Shortcut =
    Shortcut::new(&[Chord::new(Key::F9)], &[Chord::new(Key::F9)]);

/// Duplicates the selected drawings.
pub const DUPLICATE_DRAWING: Shortcut = Shortcut::new(
    &[Chord::new(Key::D).primary()],
    &[Chord::new(Key::D).primary()],
);

/// Files the selected drawings in a new group, from the Object tree (TradingView's "Create a
/// group of objects"). The Pine editor's Find Next has the same chord; the editor has the keyboard
/// whenever it is on screen.
pub const GROUP_DRAWINGS: Shortcut = Shortcut::new(
    &[Chord::new(Key::G).primary()],
    &[Chord::new(Key::G).primary()],
);

/// Copies the selected drawings. The platform reports this as an `Event::Copy`, not a key, so
/// the chart answers that event; the chord is here so the menus print the real binding.
pub const COPY: Shortcut = Shortcut::new(
    &[Chord::new(Key::C).primary()],
    &[Chord::new(Key::C).primary()],
);

/// Cuts the selected text in the code editor (an `Event::Cut`, see [`COPY`]); the chart has no cut.
pub const CUT: Shortcut = Shortcut::new(
    &[Chord::new(Key::X).primary()],
    &[Chord::new(Key::X).primary()],
);

/// Pastes copied drawings (an `Event::Paste`, see [`COPY`]).
pub const PASTE: Shortcut = Shortcut::new(
    &[Chord::new(Key::V).primary()],
    &[Chord::new(Key::V).primary()],
);

/// Selects all the text of the code editor (the text field answers the key itself; the chord is
/// here so the menus print the real binding).
pub const SELECT_ALL: Shortcut = Shortcut::new(
    &[Chord::new(Key::A).primary()],
    &[Chord::new(Key::A).primary()],
);

/// Arms a line tool: Alt (Option on a Mac) and a letter, as on TradingView. The J of the
/// horizontal ray is TradingView's default, which none of its help pages states.
pub const TOOL_TREND_LINE: Shortcut =
    Shortcut::new(&[Chord::new(Key::T).alt()], &[Chord::new(Key::T).alt()]);
pub const TOOL_HORIZONTAL_LINE: Shortcut =
    Shortcut::new(&[Chord::new(Key::H).alt()], &[Chord::new(Key::H).alt()]);
pub const TOOL_HORIZONTAL_RAY: Shortcut =
    Shortcut::new(&[Chord::new(Key::J).alt()], &[Chord::new(Key::J).alt()]);
pub const TOOL_VERTICAL_LINE: Shortcut =
    Shortcut::new(&[Chord::new(Key::V).alt()], &[Chord::new(Key::V).alt()]);
pub const TOOL_CROSSLINE: Shortcut =
    Shortcut::new(&[Chord::new(Key::C).alt()], &[Chord::new(Key::C).alt()]);
pub const TOOL_FIB_RETRACEMENT: Shortcut =
    Shortcut::new(&[Chord::new(Key::F).alt()], &[Chord::new(Key::F).alt()]);
/// Arms the Rectangle: TradingView's Alt+Shift+R (Option+Shift on a Mac is ours by convention).
/// Alt+R alone is Reset chart view; the Shift keeps the two apart.
pub const TOOL_RECTANGLE: Shortcut = Shortcut::new(
    &[Chord::new(Key::R).alt().shift()],
    &[Chord::new(Key::R).alt().shift()],
);

/// Scrolls the focused chart back in time, as the navigation group's left button does.
/// TradingView's Left arrow (one bar there; here the button's step, a fifth of the bars in view).
pub const CHART_SCROLL_LEFT: Shortcut =
    Shortcut::new(&[Chord::new(Key::ArrowLeft)], &[Chord::new(Key::ArrowLeft)]);

/// Scrolls the focused chart forward, as the navigation group's right button does. TradingView's
/// Right arrow.
pub const CHART_SCROLL_RIGHT: Shortcut = Shortcut::new(
    &[Chord::new(Key::ArrowRight)],
    &[Chord::new(Key::ArrowRight)],
);

/// Zooms the focused chart in, as the navigation group's + button does. TradingView's Ctrl+Up;
/// the Mac's Command+Up is ours by convention.
pub const CHART_ZOOM_IN: Shortcut = Shortcut::new(
    &[Chord::new(Key::ArrowUp).primary()],
    &[Chord::new(Key::ArrowUp).primary()],
);

/// Zooms the focused chart out, as the navigation group's - button does. TradingView's Ctrl+Down;
/// the Mac's Command+Down is ours by convention.
pub const CHART_ZOOM_OUT: Shortcut = Shortcut::new(
    &[Chord::new(Key::ArrowDown).primary()],
    &[Chord::new(Key::ArrowDown).primary()],
);

/// Opens "Go to date" over the focused chart. TradingView's Alt+G (Option+G on a Mac is ours by
/// convention).
pub const GO_TO_DATE: Shortcut =
    Shortcut::new(&[Chord::new(Key::G).alt()], &[Chord::new(Key::G).alt()]);

/// Starts a price alert on the focused chart's market, as the toolbar's Alert button does.
/// TradingView's Alt+A (Option+A on a Mac is ours by convention).
pub const CREATE_ALERT: Shortcut =
    Shortcut::new(&[Chord::new(Key::A).alt()], &[Chord::new(Key::A).alt()]);

/// Sell / buy at the crosshair price (a limit or stop order, whichever the price suggests):
/// TradingView's Alt+Shift+S and Alt+Shift+B. The same chord on a Mac, like `TOOL_RECTANGLE`.
pub const SELL_AT_CURSOR: Shortcut = Shortcut::new(
    &[Chord::new(Key::S).alt().shift()],
    &[Chord::new(Key::S).alt().shift()],
);
pub const BUY_AT_CURSOR: Shortcut = Shortcut::new(
    &[Chord::new(Key::B).alt().shift()],
    &[Chord::new(Key::B).alt().shift()],
);

/// The shortcut that arms `tool`, for the tools that have one.
pub fn tool(tool: crate::model::Tool) -> Option<Shortcut> {
    match (tool.hotkey()?, tool.hotkey_shift()) {
        ('R', true) => Some(TOOL_RECTANGLE),
        (_, true) => None,
        ('T', _) => Some(TOOL_TREND_LINE),
        ('H', _) => Some(TOOL_HORIZONTAL_LINE),
        ('J', _) => Some(TOOL_HORIZONTAL_RAY),
        ('V', _) => Some(TOOL_VERTICAL_LINE),
        ('C', _) => Some(TOOL_CROSSLINE),
        ('F', _) => Some(TOOL_FIB_RETRACEMENT),
        _ => None,
    }
}

/// Opens the symbol picker to change the focused chart's market.
pub const SYMBOL_SEARCH: Shortcut = Shortcut::new(
    &[Chord::new(Key::K).primary()],
    &[Chord::new(Key::K).primary()],
);

/// Opens the indicator picker for the focused chart, like TradingView's `/`.
pub const OPEN_INDICATORS: Shortcut =
    Shortcut::new(&[Chord::new(Key::Slash)], &[Chord::new(Key::Slash)]);

/// Shows or hides the chart co-pilot pane. TradingView has none; Alt+Shift+C sits beside
/// Alt+Shift+W (the watchlist).
pub const TOGGLE_COPILOT: Shortcut = Shortcut::new(
    &[Chord::new(Key::C).alt().shift()],
    &[Chord::new(Key::C).alt().shift()],
);

/// Puts the window in full screen and back. F11 off the Mac, Ctrl+Cmd+F on it (the platform
/// conventions). F11 stays Step Into while a Pine Studio debug session exists.
pub const TOGGLE_FULLSCREEN: Shortcut = Shortcut::new(
    &[Chord::new(Key::F).control().primary()],
    &[Chord::new(Key::F11)],
)
.once_per_press();

/// Shows only the charts of the tab, or brings the toolbars and panels back. TradingView has no
/// key for it; Ctrl+Shift+F (Cmd+Shift+F on the Mac) is ours.
pub const CHART_ONLY: Shortcut = Shortcut::new(
    &[Chord::new(Key::F).primary().shift()],
    &[Chord::new(Key::F).primary().shift()],
);

/// Hides or shows every drawing on the chart.
pub const HIDE_DRAWINGS: Shortcut = Shortcut::new(
    &[Chord::new(Key::H).control().alt()],
    &[Chord::new(Key::H).control().alt()],
);

/// Hides or shows the position, order and bracket lines of the focused tab's charts. TradingView
/// has none; Alt+Shift+H sits beside Alt+H (the horizontal line) and Ctrl+Alt+H (drawings).
pub const HIDE_POSITIONS: Shortcut = Shortcut::new(
    &[Chord::new(Key::H).alt().shift()],
    &[Chord::new(Key::H).alt().shift()],
);

/// Saves the focused chart's snapshot as an image file.
pub const SNAPSHOT_DOWNLOAD: Shortcut = Shortcut::new(
    &[Chord::new(Key::S).primary().alt()],
    &[Chord::new(Key::S).primary().alt()],
);

/// Puts the focused chart's snapshot on the clipboard as an image.
pub const SNAPSHOT_COPY_IMAGE: Shortcut = Shortcut::new(
    &[Chord::new(Key::S).primary().shift()],
    &[Chord::new(Key::S).primary().shift()],
);

/// Uploads the focused chart's snapshot and copies its link.
pub const SNAPSHOT_COPY_LINK: Shortcut =
    Shortcut::new(&[Chord::new(Key::S).alt()], &[Chord::new(Key::S).alt()]);

/// The shortcut that takes `action`'s snapshot, for the rows that have one.
pub fn snapshot(action: crate::model::chart::snapshot::SnapshotAction) -> Option<Shortcut> {
    use crate::model::chart::snapshot::SnapshotAction;
    match action {
        SnapshotAction::Download => Some(SNAPSHOT_DOWNLOAD),
        SnapshotAction::CopyImage => Some(SNAPSHOT_COPY_IMAGE),
        SnapshotAction::CopyLink => Some(SNAPSHOT_COPY_LINK),
        SnapshotAction::OpenInTab | SnapshotAction::ShareOnX => None,
    }
}

/// Scrolls the focused chart to its most recent bar, keeping the zoom. TradingView's Alt+Shift+→.
pub const SCROLL_TO_LATEST: Shortcut = Shortcut::new(
    &[Chord::new(Key::ArrowRight).alt().shift()],
    &[Chord::new(Key::ArrowRight).alt().shift()],
);

/// Switches the focused chart's price scale to Percent, or back to Regular when it already is.
/// TradingView's Alt+P.
pub const SCALE_PERCENT: Shortcut =
    Shortcut::new(&[Chord::new(Key::P).alt()], &[Chord::new(Key::P).alt()]);

/// Switches the focused chart's price scale to Logarithmic, or back to Regular when it already
/// is. TradingView's Alt+L.
pub const SCALE_LOGARITHMIC: Shortcut =
    Shortcut::new(&[Chord::new(Key::L).alt()], &[Chord::new(Key::L).alt()]);

/// Flips the focused chart's price axis (higher prices lower), and back. TradingView's Alt+I
/// ("Invert series scale", verified on Windows); the Mac chord, ⌥I, is ours by convention.
pub const SCALE_INVERT: Shortcut =
    Shortcut::new(&[Chord::new(Key::I).alt()], &[Chord::new(Key::I).alt()]);

/// The shortcut that switches to `mode`, for the modes that have one. TradingView documents none
/// for Indexed to 100, so none is invented.
pub fn scale_mode(mode: crate::model::chart::price_scale::PriceScaleMode) -> Option<Shortcut> {
    use crate::model::chart::price_scale::PriceScaleMode;
    match mode {
        PriceScaleMode::Percent => Some(SCALE_PERCENT),
        PriceScaleMode::Logarithmic => Some(SCALE_LOGARITHMIC),
        PriceScaleMode::Regular | PriceScaleMode::IndexedTo100 => None,
    }
}

/// Puts the focused chart back on its latest bars at the default zoom. TradingView's Alt+R.
pub const RESET_CHART_VIEW: Shortcut =
    Shortcut::new(&[Chord::new(Key::R).alt()], &[Chord::new(Key::R).alt()]);

/// Shows the focused chart alone in the grid, and puts the grid back. TradingView's Alt+Enter; on a
/// Mac it is Option+Return.
pub const MAXIMIZE_CHART: Shortcut = Shortcut::new(
    &[Chord::new(Key::Enter).alt()],
    &[Chord::new(Key::Enter).alt()],
);

/// Adds the focused chart's market to the watchlist the sidebar shows. TradingView's Alt+W.
pub const WATCHLIST_ADD: Shortcut =
    Shortcut::new(&[Chord::new(Key::W).alt()], &[Chord::new(Key::W).alt()]);

/// Shows or hides the watchlist sidebar. TradingView has no default for it; this is Alt+W's
/// neighbour, clear of the Close Tab keys.
pub const WATCHLIST_TOGGLE: Shortcut = Shortcut::new(
    &[Chord::new(Key::W).alt().shift()],
    &[Chord::new(Key::W).alt().shift()],
);

/// Opens the watchlist's next market on the focused chart. TradingView's Space.
pub const WATCHLIST_NEXT: Shortcut =
    Shortcut::new(&[Chord::new(Key::Space)], &[Chord::new(Key::Space)]);

/// Opens the watchlist's previous market on the focused chart. TradingView's Shift+Space.
pub const WATCHLIST_PREVIOUS: Shortcut = Shortcut::new(
    &[Chord::new(Key::Space).shift()],
    &[Chord::new(Key::Space).shift()],
);

/// Shows or hides the sheet that lists every shortcut, in any tab. F1 is Help on Windows and Linux;
/// on a Mac it is a media key unless Fn is held, and the sheet says so by naming the same key.
pub const SHOW_SHORTCUTS: Shortcut = Shortcut::new(&[Chord::new(Key::F1)], &[Chord::new(Key::F1)]);

/// Steps an open replay one bar back. TradingView's Shift+Left.
pub const REPLAY_STEP_BACK: Shortcut = Shortcut::new(
    &[Chord::new(Key::ArrowLeft).shift()],
    &[Chord::new(Key::ArrowLeft).shift()],
);

/// Steps an open replay one bar forward. TradingView's Shift+Right.
pub const REPLAY_STEP_FORWARD: Shortcut = Shortcut::new(
    &[Chord::new(Key::ArrowRight).shift()],
    &[Chord::new(Key::ArrowRight).shift()],
);

/// Plays or pauses an open replay. TradingView's Shift+Down.
pub const REPLAY_PLAY_PAUSE: Shortcut = Shortcut::new(
    &[Chord::new(Key::ArrowDown).shift()],
    &[Chord::new(Key::ArrowDown).shift()],
);
/// Opens or closes the Object tree.
pub const OBJECT_TREE: Shortcut =
    Shortcut::new(&[Chord::new(Key::O).alt()], &[Chord::new(Key::O).alt()]);

pub const UNDO: Shortcut = Shortcut::new(
    &[Chord::new(Key::Z).primary()],
    &[Chord::new(Key::Z).primary()],
);

pub const REDO: Shortcut = Shortcut::new(
    &[Chord::new(Key::Z).primary().shift()],
    &[
        Chord::new(Key::Y).primary(),
        Chord::new(Key::Z).primary().shift(),
    ],
);

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Every shortcut, by a name for the failure messages. The shortcuts sheet's tests check it
    /// lists each of them.
    pub(crate) const ALL: [(&str, Shortcut); 82] = [
        ("show shortcuts", SHOW_SHORTCUTS),
        ("replay step back", REPLAY_STEP_BACK),
        ("replay step forward", REPLAY_STEP_FORWARD),
        ("replay play pause", REPLAY_PLAY_PAUSE),
        ("reset chart view", RESET_CHART_VIEW),
        ("scroll to latest", SCROLL_TO_LATEST),
        ("maximize chart", MAXIMIZE_CHART),
        ("watchlist add", WATCHLIST_ADD),
        ("watchlist toggle", WATCHLIST_TOGGLE),
        ("watchlist next", WATCHLIST_NEXT),
        ("watchlist previous", WATCHLIST_PREVIOUS),
        ("debug continue", DEBUG_CONTINUE),
        ("debug pause", DEBUG_PAUSE),
        ("debug step over", DEBUG_STEP_OVER),
        ("debug step into", DEBUG_STEP_INTO),
        ("debug step out", DEBUG_STEP_OUT),
        ("fullscreen", TOGGLE_FULLSCREEN),
        ("chart only", CHART_ONLY),
        ("debug step bar", DEBUG_STEP_BAR),
        ("debug stop", DEBUG_STOP),
        ("debug restart", DEBUG_RESTART),
        ("debug breakpoint", DEBUG_TOGGLE_BREAKPOINT),
        ("profiler", PROFILER_TOGGLE),
        ("save", SAVE),
        ("new tab", NEW_TAB),
        ("settings", OPEN_SETTINGS),
        ("new script", NEW_SCRIPT),
        ("close tab", CLOSE_TAB),
        ("next tab", NEXT_TAB),
        ("previous tab", PREVIOUS_TAB),
        ("script picker", OPEN_SCRIPT_PICKER),
        ("preview chart", TOGGLE_PREVIEW_CHART),
        ("find", FIND),
        ("find next", FIND_NEXT),
        ("find previous", FIND_PREVIOUS),
        ("comment", TOGGLE_COMMENT),
        ("move up", MOVE_LINE_UP),
        ("move down", MOVE_LINE_DOWN),
        ("duplicate up", DUPLICATE_LINE_UP),
        ("duplicate down", DUPLICATE_LINE_DOWN),
        ("complete", COMPLETE),
        ("go to definition", GO_TO_DEFINITION),
        ("rename symbol", RENAME_SYMBOL),
        ("select next occurrence", SELECT_NEXT_OCCURRENCE),
        ("select all occurrences", SELECT_ALL_OCCURRENCES),
        ("add cursor above", ADD_CURSOR_ABOVE),
        ("add cursor below", ADD_CURSOR_BELOW),
        ("duplicate drawing", DUPLICATE_DRAWING),
        ("group drawings", GROUP_DRAWINGS),
        ("cut", CUT),
        ("copy", COPY),
        ("paste", PASTE),
        ("select all", SELECT_ALL),
        ("symbol search", SYMBOL_SEARCH),
        ("open indicators", OPEN_INDICATORS),
        ("object tree", OBJECT_TREE),
        ("co-pilot", TOGGLE_COPILOT),
        ("hide drawings", HIDE_DRAWINGS),
        ("hide positions", HIDE_POSITIONS),
        ("snapshot download", SNAPSHOT_DOWNLOAD),
        ("snapshot copy image", SNAPSHOT_COPY_IMAGE),
        ("snapshot copy link", SNAPSHOT_COPY_LINK),
        ("percent scale", SCALE_PERCENT),
        ("logarithmic scale", SCALE_LOGARITHMIC),
        ("invert scale", SCALE_INVERT),
        ("undo", UNDO),
        ("redo", REDO),
        ("trend line", TOOL_TREND_LINE),
        ("horizontal line", TOOL_HORIZONTAL_LINE),
        ("horizontal ray", TOOL_HORIZONTAL_RAY),
        ("vertical line", TOOL_VERTICAL_LINE),
        ("crossline", TOOL_CROSSLINE),
        ("fib retracement", TOOL_FIB_RETRACEMENT),
        ("rectangle", TOOL_RECTANGLE),
        ("scroll left", CHART_SCROLL_LEFT),
        ("scroll right", CHART_SCROLL_RIGHT),
        ("zoom in", CHART_ZOOM_IN),
        ("zoom out", CHART_ZOOM_OUT),
        ("create alert", CREATE_ALERT),
        ("go to date", GO_TO_DATE),
        ("sell at cursor", SELL_AT_CURSOR),
        ("buy at cursor", BUY_AT_CURSOR),
    ];

    #[test]
    fn every_tool_with_a_hotkey_has_a_shortcut_and_the_two_agree() {
        use crate::model::Tool;
        for tool in Tool::GROUPED {
            let shortcut = super::tool(tool);
            assert_eq!(shortcut.is_some(), tool.hotkey().is_some(), "{tool:?}");
            if let (Some(shortcut), Some(letter)) = (shortcut, tool.hotkey()) {
                // Alt (Option), Shift for the tools that need it, and the letter.
                let shift = tool.hotkey_shift();
                assert!(shortcut.label_for(true).ends_with(letter), "{tool:?}");
                assert!(shortcut.label_for(true).starts_with('⌥'), "{tool:?}");
                assert_eq!(shortcut.label_for(true).contains('⇧'), shift, "{tool:?}");
                assert_eq!(
                    shortcut.label_for(false),
                    format!("Alt+{}{letter}", if shift { "Shift+" } else { "" }),
                    "{tool:?}"
                );
            }
        }
    }

    #[test]
    fn the_chart_keys_match_exactly_and_keep_clear_of_their_neighbours() {
        let none = Modifiers::default();
        let alt = Modifiers {
            alt: true,
            ..Modifiers::default()
        };
        let alt_shift = Modifiers {
            alt: true,
            shift: true,
            ..Modifiers::default()
        };
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        let ctrl = Modifiers {
            ctrl: true,
            command: true,
            ..Modifiers::default()
        };
        for mac in [false, true] {
            // Alt+Enter (Option+Return) maximizes the chart; Enter alone is not it.
            assert!(MAXIMIZE_CHART.matches_for(mac, Key::Enter, alt));
            assert!(!MAXIMIZE_CHART.matches_for(mac, Key::Enter, Modifiers::default()));
            // Alt+R resets the view; Alt+Shift+R arms the Rectangle.
            assert!(TOOL_RECTANGLE.matches_for(mac, Key::R, alt_shift));
            assert!(!TOOL_RECTANGLE.matches_for(mac, Key::R, alt));
            assert!(!RESET_CHART_VIEW.matches_for(mac, Key::R, alt_shift));
            assert!(GO_TO_DATE.matches_for(mac, Key::G, alt));
            assert!(!GO_TO_DATE.matches_for(mac, Key::G, none));
            assert!(CREATE_ALERT.matches_for(mac, Key::A, alt));
            assert!(!CREATE_ALERT.matches_for(mac, Key::A, none));
            // A bare arrow scrolls; Shift+arrow is the replay's.
            assert!(CHART_SCROLL_LEFT.matches_for(mac, Key::ArrowLeft, none));
            assert!(!CHART_SCROLL_LEFT.matches_for(mac, Key::ArrowLeft, shift));
            assert!(!CHART_SCROLL_RIGHT.matches_for(mac, Key::ArrowRight, alt));
            assert!(REPLAY_STEP_BACK.matches_for(mac, Key::ArrowLeft, shift));
        }
        assert!(CHART_ZOOM_IN.matches_for(false, Key::ArrowUp, ctrl));
        assert!(CHART_ZOOM_OUT.matches_for(false, Key::ArrowDown, ctrl));
        assert!(!CHART_ZOOM_IN.matches_for(false, Key::ArrowUp, none));
        assert!(CHART_ZOOM_IN.matches_for(true, Key::ArrowUp, cmd()));
        assert_eq!(CHART_ZOOM_IN.label_for(true), "⌘↑");
        assert_eq!(CHART_ZOOM_OUT.label_for(false), "Ctrl+↓");
        assert_eq!(TOOL_RECTANGLE.label_for(false), "Alt+Shift+R");
        assert_eq!(TOOL_RECTANGLE.label_for(true), "⌥⇧R");
    }

    /// What a Mac reports for ⌘ held (`command` mirrors `mac_cmd`).
    fn cmd() -> Modifiers {
        Modifiers {
            mac_cmd: true,
            command: true,
            ..Modifiers::default()
        }
    }

    /// What Windows/Linux report for Ctrl held (`command` mirrors `ctrl`).
    fn ctrl() -> Modifiers {
        Modifiers {
            ctrl: true,
            command: true,
            ..Modifiers::default()
        }
    }

    #[test]
    fn labels_follow_each_platform() {
        assert_eq!(SAVE.label_for(true), "⌘S");
        assert_eq!(SAVE.label_for(false), "Ctrl+S");
        assert_eq!(OPEN_SCRIPT_PICKER.label_for(true), "⌃⌘S");
        assert_eq!(OPEN_SCRIPT_PICKER.label_for(false), "Ctrl+B");
        assert_eq!(TOGGLE_PREVIEW_CHART.label_for(true), "⌥⌘P");
        assert_eq!(TOGGLE_PREVIEW_CHART.label_for(false), "Ctrl+Shift+P");
        assert_eq!(FIND_PREVIOUS.label_for(true), "⇧⌘G");
        assert_eq!(FIND_PREVIOUS.label_for(false), "Shift+F3");
        assert_eq!(DUPLICATE_LINE_DOWN.label_for(true), "⌥⇧↓");
        assert_eq!(DUPLICATE_LINE_DOWN.label_for(false), "Alt+Shift+↓");
        assert_eq!(SCROLL_TO_LATEST.label_for(true), "⌥⇧→");
        assert_eq!(SCROLL_TO_LATEST.label_for(false), "Alt+Shift+→");
        assert_eq!(COMPLETE.label_for(true), "⌃Space");
        assert_eq!(COMPLETE.label_for(false), "Ctrl+Space");
        assert_eq!(NEXT_TAB.label_for(true), "⌃Tab");
        assert_eq!(PREVIOUS_TAB.label_for(false), "Ctrl+Shift+Tab");
        assert_eq!(CLOSE_TAB.label_for(true), "⌘W");
        assert_eq!(OPEN_SETTINGS.label_for(true), "⌘,");
        assert_eq!(OPEN_SETTINGS.label_for(false), "Ctrl+,");
        assert_eq!(
            SAVE.hint("Save the script"),
            format!("Save the script ({})", SAVE.label())
        );
    }

    #[test]
    fn every_action_has_a_chord_and_a_label_on_each_platform() {
        for (name, shortcut) in ALL {
            for is_mac in [true, false] {
                assert!(!shortcut.chords(is_mac).is_empty(), "{name} unbound");
                assert!(
                    !shortcut.label_for(is_mac).contains('?'),
                    "{name} unnamed key"
                );
            }
        }
    }

    #[test]
    fn no_two_actions_share_a_chord() {
        for is_mac in [true, false] {
            let mut seen: Vec<(Chord, &str)> = Vec::new();
            for (name, shortcut) in &ALL {
                for chord in shortcut.chords(is_mac) {
                    if let Some((_, other)) = seen.iter().find(|(c, _)| c == chord) {
                        // ⌘D is Duplicate on the chart and Select Next in the editor; the editor
                        // has the keyboard whenever it is on screen.
                        // ⌘G is Group on the chart's Object tree and Find Next in the editor, by
                        // the same rule.
                        let pair = |a: &str, b: &str| {
                            [*name, *other].contains(&a) && [*name, *other].contains(&b)
                        };
                        // F11 is Step Into while a Pine Studio debug session exists, and Full
                        // screen otherwise.
                        let scoped = pair("select next occurrence", "duplicate drawing")
                            || pair("find next", "group drawings")
                            || pair("debug step into", "fullscreen");
                        if scoped {
                            continue;
                        }
                        panic!(
                            "{name} and {other} share {} (mac: {is_mac})",
                            chord.label(is_mac)
                        );
                    }
                    seen.push((*chord, name));
                }
            }
        }
    }

    #[test]
    fn the_editor_shortcuts_are_named_for_each_platform() {
        assert_eq!(SELECT_NEXT_OCCURRENCE.label_for(true), "⌘D");
        assert_eq!(SELECT_ALL_OCCURRENCES.label_for(true), "⌥F3");
        assert_eq!(SELECT_ALL_OCCURRENCES.label_for(false), "Alt+F3");
        assert_eq!(ADD_CURSOR_ABOVE.label_for(true), "⌃⇧↑");
        assert_eq!(ADD_CURSOR_BELOW.label_for(false), "Ctrl+Alt+↓");
        assert_eq!(CUT.label_for(true), "⌘X");
        assert_eq!(CUT.label_for(false), "Ctrl+X");
        assert_eq!(SELECT_ALL.label_for(true), "⌘A");
        assert_eq!(SELECT_ALL.label_for(false), "Ctrl+A");
        assert_eq!(GO_TO_DEFINITION.label_for(true), "⌃⌘J");
        assert_eq!(GO_TO_DEFINITION.label_for(false), "F12");
        assert_eq!(RENAME_SYMBOL.label_for(true), "⌃⌘E");
        assert_eq!(RENAME_SYMBOL.label_for(false), "F2");
    }

    #[test]
    fn save_is_cmd_s_on_mac_and_ctrl_s_elsewhere() {
        assert!(SAVE.matches_for(true, Key::S, cmd()));
        assert!(!SAVE.matches_for(true, Key::S, ctrl_only_mac()));
        assert!(SAVE.matches_for(false, Key::S, ctrl()));
        assert!(!SAVE.matches_for(false, Key::S, Modifiers::default()));
    }

    #[test]
    fn the_snapshot_shortcuts_are_their_own_and_leave_save_alone() {
        use crate::model::chart::snapshot::SnapshotAction;
        assert_eq!(SNAPSHOT_DOWNLOAD.label_for(true), "⌥⌘S");
        assert_eq!(SNAPSHOT_COPY_IMAGE.label_for(true), "⇧⌘S");
        assert_eq!(SNAPSHOT_COPY_LINK.label_for(true), "⌥S");
        assert_eq!(SNAPSHOT_DOWNLOAD.label_for(false), "Ctrl+Alt+S");
        assert_eq!(SNAPSHOT_COPY_IMAGE.label_for(false), "Ctrl+Shift+S");
        assert_eq!(SNAPSHOT_COPY_LINK.label_for(false), "Alt+S");
        let with = |base: Modifiers, alt: bool, shift: bool| Modifiers { alt, shift, ..base };
        for (is_mac, base) in [(true, cmd()), (false, ctrl())] {
            let pressed = [
                (with(base, true, false), Some(SNAPSHOT_DOWNLOAD)),
                (with(base, false, true), Some(SNAPSHOT_COPY_IMAGE)),
                (with(base, false, false), None),
                (
                    with(Modifiers::default(), true, false),
                    Some(SNAPSHOT_COPY_LINK),
                ),
            ];
            for (modifiers, wanted) in pressed {
                for (name, shortcut) in [
                    ("download", SNAPSHOT_DOWNLOAD),
                    ("copy image", SNAPSHOT_COPY_IMAGE),
                    ("copy link", SNAPSHOT_COPY_LINK),
                ] {
                    let hit = shortcut.matches_for(is_mac, Key::S, modifiers);
                    let expected =
                        wanted.is_some_and(|w| w.label_for(is_mac) == shortcut.label_for(is_mac));
                    assert_eq!(hit, expected, "{name} on {modifiers:?} (mac: {is_mac})");
                }
            }
            // Plain Save, with the same key, is not any of them.
            assert!(SAVE.matches_for(is_mac, Key::S, base));
        }
        assert_eq!(
            snapshot(SnapshotAction::OpenInTab).map(|s| s.label_for(true)),
            None
        );
        assert_eq!(
            snapshot(SnapshotAction::CopyLink).map(|s| s.label_for(true)),
            Some("⌥S".to_owned())
        );
    }

    /// A Mac's literal Control key (no ⌘).
    fn ctrl_only_mac() -> Modifiers {
        Modifiers {
            ctrl: true,
            ..Modifiers::default()
        }
    }

    #[test]
    fn script_list_chord_does_not_also_save() {
        let control_cmd = Modifiers {
            ctrl: true,
            ..cmd()
        };
        assert!(OPEN_SCRIPT_PICKER.matches_for(true, Key::S, control_cmd));
        assert!(!SAVE.matches_for(true, Key::S, control_cmd));
        // On Windows Ctrl+S is only ever Save; the list moved to Ctrl+B.
        assert!(!OPEN_SCRIPT_PICKER.matches_for(false, Key::S, ctrl()));
        assert!(OPEN_SCRIPT_PICKER.matches_for(false, Key::B, ctrl()));
    }

    #[test]
    fn extra_modifiers_do_not_trigger() {
        let ctrl_alt = Modifiers {
            alt: true,
            ..ctrl()
        };
        assert!(!SAVE.matches_for(false, Key::S, ctrl_alt));
        assert!(!UNDO.matches_for(
            false,
            Key::Z,
            Modifiers {
                shift: true,
                ..ctrl()
            }
        ));
        assert!(REDO.matches_for(
            false,
            Key::Z,
            Modifiers {
                shift: true,
                ..ctrl()
            }
        ));
        assert!(REDO.matches_for(false, Key::Y, ctrl()));
        assert!(!REDO.matches_for(true, Key::Y, cmd()));
    }

    #[test]
    fn completion_accepts_alt_escape_only_on_mac() {
        let alt = Modifiers {
            alt: true,
            ..Modifiers::default()
        };
        assert!(COMPLETE.matches_for(true, Key::Escape, alt));
        assert!(!COMPLETE.matches_for(false, Key::Escape, alt));
        // F5 now continues a debugging session, so it no longer opens the list.
        assert!(!COMPLETE.matches_for(false, Key::F5, Modifiers::default()));
        assert!(!COMPLETE.matches_for(true, Key::F5, Modifiers::default()));
        assert!(COMPLETE.matches_for(false, Key::Space, ctrl()));
    }

    #[test]
    fn the_debugger_uses_vs_code_keys_off_the_mac_and_xcode_keys_on_it() {
        let none = Modifiers::default();
        let shift = Modifiers {
            shift: true,
            ..none
        };
        assert!(DEBUG_CONTINUE.matches_for(false, Key::F5, none));
        assert!(DEBUG_STOP.matches_for(false, Key::F5, shift));
        assert!(DEBUG_STEP_OVER.matches_for(false, Key::F10, none));
        assert!(DEBUG_STEP_INTO.matches_for(false, Key::F11, none));
        assert!(DEBUG_STEP_OUT.matches_for(false, Key::F11, shift));
        assert!(DEBUG_TOGGLE_BREAKPOINT.matches_for(false, Key::F9, none));
        assert!(DEBUG_TOGGLE_BREAKPOINT.matches_for(true, Key::F9, none));
        assert!(DEBUG_STEP_OVER.matches_for(true, Key::F6, none));
        assert!(DEBUG_STEP_INTO.matches_for(true, Key::F7, none));
        assert!(DEBUG_STEP_OUT.matches_for(true, Key::F8, none));
        assert_eq!(DEBUG_CONTINUE.label_for(true), "⌃⌘Y");
        assert_eq!(DEBUG_CONTINUE.label_for(false), "F5");
        assert_eq!(DEBUG_STOP.label_for(true), "⌘.");
        assert_eq!(DEBUG_STOP.label_for(false), "Shift+F5");
        assert_eq!(DEBUG_RESTART.label_for(false), "Ctrl+Shift+F5");
        assert_eq!(DEBUG_STEP_OUT.label_for(false), "Shift+F11");
        // F11 is the system's on a Mac: Step Into is F7 there.
        assert!(!DEBUG_STEP_INTO.matches_for(true, Key::F11, none));
    }

    #[test]
    fn fullscreen_is_f11_off_the_mac_and_ctrl_cmd_f_on_it() {
        let none = Modifiers::default();
        let ctrl_cmd = Modifiers {
            ctrl: true,
            command: true,
            mac_cmd: true,
            ..none
        };
        assert!(TOGGLE_FULLSCREEN.matches_for(false, Key::F11, none));
        assert!(!TOGGLE_FULLSCREEN.matches_for(false, Key::F, ctrl()));
        assert!(TOGGLE_FULLSCREEN.matches_for(true, Key::F, ctrl_cmd));
        assert!(!TOGGLE_FULLSCREEN.matches_for(true, Key::F11, none));
        assert_eq!(TOGGLE_FULLSCREEN.label_for(false), "F11");
        assert_eq!(TOGGLE_FULLSCREEN.label_for(true), "⌃⌘F");
    }

    #[test]
    fn chart_only_matches_its_chord() {
        let shift = |base: Modifiers| Modifiers {
            shift: true,
            ..base
        };
        assert!(CHART_ONLY.matches_for(false, Key::F, shift(ctrl())));
        assert!(!CHART_ONLY.matches_for(false, Key::F, ctrl()));
        assert!(CHART_ONLY.matches_for(true, Key::F, shift(cmd())));
        assert_eq!(CHART_ONLY.label_for(false), "Ctrl+Shift+F");
        assert_eq!(CHART_ONLY.label_for(true), "⇧⌘F");
    }

    #[test]
    fn find_steps_with_f3_off_mac() {
        let shift = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        assert!(FIND_NEXT.matches_for(false, Key::F3, Modifiers::default()));
        assert!(FIND_PREVIOUS.matches_for(false, Key::F3, shift));
        assert!(FIND_NEXT.matches_for(false, Key::G, ctrl()));
        assert!(!FIND_NEXT.matches_for(true, Key::F3, Modifiers::default()));
    }

    #[test]
    fn an_option_chord_is_found_by_the_keys_position_when_option_changes_the_letter() {
        let alt = Modifiers::ALT;
        let key = |logical, physical, modifiers| {
            let mut input = InputState::default();
            input.events.push(Event::Key {
                key: logical,
                physical_key: Some(physical),
                pressed: true,
                repeat: false,
                modifiers,
            });
            input
        };
        // The layout turned Option+L into a symbol that is some other egui key.
        assert!(SCALE_LOGARITHMIC.peek(&key(Key::Pipe, Key::L, alt)));
        assert!(SCALE_PERCENT.peek(&key(Key::P, Key::P, alt)));
        // Another key's position does not match, and neither does a chord without Option, which
        // keeps going by the letter the layout gives.
        assert!(!SCALE_LOGARITHMIC.peek(&key(Key::Pipe, Key::P, alt)));
        assert!(!UNDO.peek(&key(Key::Pipe, Key::Z, ctrl())));
        assert!(!SCALE_LOGARITHMIC.peek(&key(Key::Pipe, Key::L, Modifiers::NONE)));
        // Option+I is a dead-key accent on some Mac layouts: it goes by the key's position.
        assert!(SCALE_INVERT.peek(&key(Key::I, Key::I, alt)));
        assert!(!SCALE_INVERT.peek(&key(Key::I, Key::I, Modifiers::NONE)));
    }
}
