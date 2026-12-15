//! What the shortcuts sheet lists, in the order it lists it: every shortcut of the table in
//! `ui::shortcut`, named the way a person would ask for it, plus the keys that are not chords
//! (typing on the chart, Delete, Esc). The keys themselves come from the table, so the sheet
//! shows the chord that works on this platform.

use crate::ui::shortcut::{self, Shortcut};

/// A titled run of rows.
pub struct Group {
    pub title: &'static str,
    pub rows: &'static [Row],
}

/// One thing the keyboard does.
pub struct Row {
    pub action: &'static str,
    pub keys: Keys,
}

/// How a row's keys are shown.
#[derive(Clone, Copy)]
pub enum Keys {
    /// A chord of the shortcut table, labelled for this platform.
    Chord(Shortcut),
    /// A single key the code reads directly, named as on the keyboard ("Delete", "Esc").
    Key(&'static str),
    /// Not a key but what to do, as plain text ("Type a letter").
    Typed(&'static str),
}

const fn chord(action: &'static str, shortcut: Shortcut) -> Row {
    Row {
        action,
        keys: Keys::Chord(shortcut),
    }
}

const fn key(action: &'static str, name: &'static str) -> Row {
    Row {
        action,
        keys: Keys::Key(name),
    }
}

const fn typed(action: &'static str, what: &'static str) -> Row {
    Row {
        action,
        keys: Keys::Typed(what),
    }
}

pub const GROUPS: &[Group] = &[
    Group {
        title: "General",
        rows: &[
            chord("Show keyboard shortcuts", shortcut::SHOW_SHORTCUTS),
            chord("New tab", shortcut::NEW_TAB),
            chord("Close tab", shortcut::CLOSE_TAB),
            chord("Next tab", shortcut::NEXT_TAB),
            chord("Previous tab", shortcut::PREVIOUS_TAB),
            chord("Settings", shortcut::OPEN_SETTINGS),
            chord("Save layout", shortcut::SAVE),
            chord("Full screen", shortcut::TOGGLE_FULLSCREEN),
            chord("Chart only", shortcut::CHART_ONLY),
            chord("Undo", shortcut::UNDO),
            chord("Redo", shortcut::REDO),
        ],
    },
    Group {
        title: "Chart",
        rows: &[
            typed("Change symbol", "Type a letter"),
            chord("Search symbol", shortcut::SYMBOL_SEARCH),
            chord("Add an indicator", shortcut::OPEN_INDICATORS),
            chord("Show or hide the Object tree", shortcut::OBJECT_TREE),
            chord("Show or hide the Co-pilot", shortcut::TOGGLE_COPILOT),
            typed("Change timeframe", "Type a number or a comma"),
            chord("Reset chart view", shortcut::RESET_CHART_VIEW),
            chord("Scroll to the most recent bar", shortcut::SCROLL_TO_LATEST),
            chord(
                "Maximize the chart, or restore the grid",
                shortcut::MAXIMIZE_CHART,
            ),
            chord("Scroll back", shortcut::CHART_SCROLL_LEFT),
            chord("Scroll forward", shortcut::CHART_SCROLL_RIGHT),
            chord("Zoom in", shortcut::CHART_ZOOM_IN),
            chord("Zoom out", shortcut::CHART_ZOOM_OUT),
            chord("Create an alert", shortcut::CREATE_ALERT),
            chord("Go to date", shortcut::GO_TO_DATE),
            chord("Sell at the cursor price", shortcut::SELL_AT_CURSOR),
            chord("Buy at the cursor price", shortcut::BUY_AT_CURSOR),
            chord("Percent scale", shortcut::SCALE_PERCENT),
            chord("Logarithmic scale", shortcut::SCALE_LOGARITHMIC),
            chord("Invert scale", shortcut::SCALE_INVERT),
            key("Cancel a tool or close a menu", "Esc"),
        ],
    },
    Group {
        title: "Drawings",
        rows: &[
            chord("Trend line", shortcut::TOOL_TREND_LINE),
            chord("Horizontal line", shortcut::TOOL_HORIZONTAL_LINE),
            chord("Horizontal ray", shortcut::TOOL_HORIZONTAL_RAY),
            chord("Vertical line", shortcut::TOOL_VERTICAL_LINE),
            chord("Cross line", shortcut::TOOL_CROSSLINE),
            chord("Fib retracement", shortcut::TOOL_FIB_RETRACEMENT),
            chord("Rectangle", shortcut::TOOL_RECTANGLE),
            chord("Hide all drawings", shortcut::HIDE_DRAWINGS),
            chord("Hide positions and orders", shortcut::HIDE_POSITIONS),
            chord("Duplicate", shortcut::DUPLICATE_DRAWING),
            chord("Copy", shortcut::COPY),
            chord("Paste", shortcut::PASTE),
            key("Remove the selected drawing", "Delete"),
            key("Remove the selected indicator", "Delete"),
            chord(
                "Group the selected drawings in the Object tree",
                shortcut::GROUP_DRAWINGS,
            ),
            chord(
                "Select every drawing in the Object tree",
                shortcut::SELECT_ALL,
            ),
            key("Clear the Object tree selection or a drag", "Esc"),
        ],
    },
    Group {
        title: "Watchlist",
        rows: &[
            chord("Next market", shortcut::WATCHLIST_NEXT),
            chord("Previous market", shortcut::WATCHLIST_PREVIOUS),
            chord("Add the chart\u{2019}s market", shortcut::WATCHLIST_ADD),
            chord("Show or hide the watchlist", shortcut::WATCHLIST_TOGGLE),
            key("Open the selected row", "Enter"),
        ],
    },
    Group {
        title: "Snapshots",
        rows: &[
            chord("Save image", shortcut::SNAPSHOT_DOWNLOAD),
            chord("Copy image", shortcut::SNAPSHOT_COPY_IMAGE),
            chord("Copy link", shortcut::SNAPSHOT_COPY_LINK),
        ],
    },
    Group {
        title: "Replay",
        rows: &[
            chord("Play or pause", shortcut::REPLAY_PLAY_PAUSE),
            chord("Step back", shortcut::REPLAY_STEP_BACK),
            chord("Step forward", shortcut::REPLAY_STEP_FORWARD),
        ],
    },
    Group {
        title: "Pine Studio",
        rows: &[
            chord("New script", shortcut::NEW_SCRIPT),
            chord("Open script", shortcut::OPEN_SCRIPT_PICKER),
            chord(
                "Show or hide the preview chart",
                shortcut::TOGGLE_PREVIEW_CHART,
            ),
            chord("Find", shortcut::FIND),
            chord("Find next", shortcut::FIND_NEXT),
            chord("Find previous", shortcut::FIND_PREVIOUS),
            chord("Complete", shortcut::COMPLETE),
            chord("Comment line", shortcut::TOGGLE_COMMENT),
            chord("Move line up", shortcut::MOVE_LINE_UP),
            chord("Move line down", shortcut::MOVE_LINE_DOWN),
            chord("Copy line up", shortcut::DUPLICATE_LINE_UP),
            chord("Copy line down", shortcut::DUPLICATE_LINE_DOWN),
            chord("Go to definition", shortcut::GO_TO_DEFINITION),
            chord("Rename", shortcut::RENAME_SYMBOL),
            chord("Select next match", shortcut::SELECT_NEXT_OCCURRENCE),
            chord("Select all matches", shortcut::SELECT_ALL_OCCURRENCES),
            chord("Add caret above", shortcut::ADD_CURSOR_ABOVE),
            chord("Add caret below", shortcut::ADD_CURSOR_BELOW),
            chord("Cut", shortcut::CUT),
            chord("Select all", shortcut::SELECT_ALL),
        ],
    },
    Group {
        title: "Pine debugger",
        rows: &[
            chord("Start or continue", shortcut::DEBUG_CONTINUE),
            chord("Pause", shortcut::DEBUG_PAUSE),
            chord("Step over", shortcut::DEBUG_STEP_OVER),
            chord("Step into", shortcut::DEBUG_STEP_INTO),
            chord("Step out", shortcut::DEBUG_STEP_OUT),
            chord("Run to the next bar", shortcut::DEBUG_STEP_BAR),
            chord("Stop", shortcut::DEBUG_STOP),
            chord("Restart", shortcut::DEBUG_RESTART),
            chord("Toggle breakpoint", shortcut::DEBUG_TOGGLE_BREAKPOINT),
            chord("Profiler on or off", shortcut::PROFILER_TOGGLE),
        ],
    },
];

impl Keys {
    /// The keys as one line of text, for the filter and for screen readers.
    pub fn text(self) -> String {
        match self {
            Self::Chord(shortcut) => shortcut.label(),
            Self::Key(name) | Self::Typed(name) => name.to_owned(),
        }
    }
}

impl Row {
    /// Whether the row answers `query`: any word of it found in the action, the group or the
    /// keys, ignoring case. An empty query takes every row.
    pub fn matches(&self, group: &Group, query: &str) -> bool {
        let haystack = format!("{} {} {}", self.action, group.title, self.keys.text());
        let haystack = haystack.to_lowercase();
        query
            .split_whitespace()
            .all(|word| haystack.contains(&word.to_lowercase()))
    }
}
