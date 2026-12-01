# Keyboard shortcuts

Every chord is declared once in `src/ui/shortcut.rs` with its macOS and Windows/Linux keys; call
sites ask `Shortcut::consume`/`peek` and tooltips print `Shortcut::label`/`hint`, so the key that
works and the key the UI names never drift apart. `tests::ALL` lists every shortcut and
`no_two_actions_share_a_chord` fails on a clash. The workspace's are handled in
`src/workspace/input.rs`.

## The shortcuts sheet (F1)

F1 (`SHOW_SHORTCUTS`) opens Keyboard Shortcuts over the focused tab window, whatever the tab is
(chart, Portfolio, Pine Studio), and closes it again; so do Done, Esc and a click outside. It is
`ui::keyboard`: `show` is called once a frame from `app/window.rs` for the focused window, before
its tab, and keeps its state (open, filter text) in egui memory under the window's id.

- **What it lists** is `ui/keyboard/catalog.rs`: groups (General, Chart, Drawings, Watchlist,
  Snapshots, Replay, Pine Studio, Pine debugger) of rows, each an action and its keys. A row's keys
  are a chord of the shortcut table (labelled for this platform, drawn as one cap per key:
  `Ctrl` `Shift` `S`, or `⇧` `⌘` `S` on a Mac), a key the code reads directly (`Delete`, `Esc`,
  `Enter`), or plain text for typing on the chart. `every_shortcut_of_the_table_is_listed` fails when
  a shortcut is added to the table and not to the catalog.
- **Delete** (and Backspace) removes the selected drawing, or the indicator picked on the chart (see
  [Indicator catalog](indicator-picker.md#picking-an-indicator-on-the-chart)); both are one row each
  in the Drawings group.
- **The filter** has the keyboard when the sheet opens; every word typed must appear in the action,
  the group or the keys (`Row::matches`). The list keeps one height while filtered, so the sheet does
  not jump; with nothing left it says so.
- On a Mac F1 is a media key unless Fn is held, and the subtitle says so.
- `gallery_of_the_shortcuts_sheet` (ignored; set `DEGENVIEW_GALLERY_DIR`) draws it open, filtered
  and with no match, in both themes.

The chart keys follow TradingView, because that is where most people's hands learned them. Where
TradingView documents no key, none is invented unless the action is used often enough to need one,
and then it says so in its doc comment.

## Typing on the chart

As on TradingView, typing with nothing else holding the keyboard opens a picker with what was typed
(`model::chart::type_ahead`, `ChartWorkspace::handle_type_ahead`):

- **A digit** opens the toolbar's [timeframe picker](workspace-toolbar.md#timeframe-picker) with the
  text in its field and the caret after it: `5`, `15`, `4h`, `1D`, then Return. A **comma** opens it
  empty (TradingView's interval key).
- **A letter** opens the [symbol picker](symbol-picker.md) in Chart mode searching for it, the caret
  after it, so `btc` or `uso` continues straight into the search.
- Anything else (Space, punctuation) opens nothing, so keys with their own meaning keep it.

It only takes text nothing else took this frame (it runs after the charts are drawn, so a selected
table cell keeps its typing), with no ⌘, Ctrl or Alt held (Option+letter types a symbol on a Mac and
is a drawing-tool chord), on a tab with charts (the new-tab page has its own search).
`ChartWorkspace::keyboard_free` decides that nothing else has the keyboard: no text field, egui popup,
modal sheet, chart context menu, drawing dialog, layout prompt or picker, and no snapshot studio.

The timeframe picker opens a frame later than the key, because the toolbar is drawn before the charts:
the workspace keeps the text in `typed_timeframe` and the toolbar calls `timeframe_picker::open_with`.

## Chart

| Action | macOS | Windows/Linux |
| --- | --- | --- |
| Symbol search | ⌘K, or type a letter | Ctrl+K, or type a letter |
| Add an indicator (`OPEN_INDICATORS`; the focused chart must take indicators; not while typing) | / | / |
| Show or hide the Object tree (`TOGGLE_OBJECT_TREE`; TradingView has no default; the toolbar's Layers button does the same) | ⌥⇧O | Alt+Shift+O |
| Show or hide the chart co-pilot pane (`TOGGLE_COPILOT`; TradingView has none; the toolbar's Co-pilot button does the same) | ⌥⇧C | Alt+Shift+C |
| In the Object tree: file the selected drawings in a new folder (`GROUP_DRAWINGS`; the same chord as the Pine editor's Find Next, each answers only where it has the keyboard) | ⌘G | Ctrl+G |
| In the Object tree: select every drawing (`SELECT_ALL`) / end a drag or clear the selection | ⌘A / Esc | Ctrl+A / Esc |
| While a chart asks for an indicator's point: cancel the add | Esc | Esc |
| Timeframe | type a digit or `,` | type a digit or `,` |
| Reset chart view (`RESET_CHART_VIEW`) | ⌥R | Alt+R |
| Maximize the focused chart in the grid, and restore it (`MAXIMIZE_CHART`; TradingView's Alt+Enter, Option+Return on a Mac; not while typing; see [Tabs and state](agent-guides/tabs-state.md)) | ⌥Return | Alt+Enter |
| Scroll back / forward (`CHART_SCROLL_LEFT`, `CHART_SCROLL_RIGHT`; TradingView's; the navigation buttons do the same) | ← / → | ← / → |
| Zoom in / out (`CHART_ZOOM_IN`, `CHART_ZOOM_OUT`; TradingView's Ctrl+↑/↓, the ⌘ chord is ours; the navigation buttons do the same) | ⌘↑ / ⌘↓ | Ctrl+↑ / Ctrl+↓ |
| Create an alert on the focused chart's market (`CREATE_ALERT`; TradingView's; the toolbar's Alert does the same) | ⌥A | Alt+A |
| Sell / buy at the crosshair price: an instant quick order, no menu (`SELL_AT_CURSOR`, `BUY_AT_CURSOR`; TradingView's) | ⌥⇧S / ⌥⇧B | Alt+Shift+S / Alt+Shift+B |
| Go to date: a sheet over the focused chart (`GO_TO_DATE`; TradingView's Alt+G, ⌥G is ours) | ⌥G | Alt+G |
| Percent / logarithmic scale | ⌥P / ⌥L | Alt+P / Alt+L |
| Invert the price scale | ⌥I | Alt+I |
| Drawing tools | ⌥T ⌥H ⌥J ⌥V ⌥C ⌥F, Rectangle ⌥⇧R | Alt+T Alt+H Alt+J Alt+V Alt+C Alt+F, Rectangle Alt+Shift+R |
| Hide drawings | ⌃⌥H | Ctrl+Alt+H |
| Hide or show positions and orders on the tab's charts (`HIDE_POSITIONS`; TradingView has none; the chart menu row does the same) | ⌥⇧H | Alt+Shift+H |
| Snapshot: save, copy image, copy link | ⌥⌘S, ⇧⌘S, ⌥S | Ctrl+Alt+S, Ctrl+Shift+S, Alt+S |
| Undo / redo | ⌘Z / ⇧⌘Z | Ctrl+Z / Ctrl+Y or Ctrl+Shift+Z |

**Scrolling and zooming by key.** A bare arrow scrolls the focused chart one step of the navigation
buttons (a fifth of the bars in view, not one bar as on TradingView) and Ctrl+↑/↓ (⌘ on a Mac) zoom it
by the buttons' factor. The key only queues a `ChartKey` on the card (`request_navigation`); the next
frame's body applies it through `apply_navigation` with the buttons' own action, so the viewport
change is published to linked charts and Tab Linking as any navigation is. It acts only while
`ChartWorkspace::keyboard_free` holds (no text field, menu, popup, dialog, picker or studio) and not
while a table drawing's cell is selected (it takes the arrows; `ui::table_cell_selected`). Drawings have
no arrow-key nudge. Shift+arrows stay the replay's (the chords compare Shift exactly). The tool chords
carry Shift through `Tool::hotkey_shift`: Alt+Shift+R arms the Rectangle, Alt+R stays Reset chart view.
Non-Mac labels read Ctrl+Alt+Shift, as TradingView writes them.

Reset chart view is the context menu's (time axis) and the navigation group's button; both name the
key.

## Watchlist

| Action | macOS | Windows/Linux |
| --- | --- | --- |
| Next / previous market (`WATCHLIST_NEXT`, `WATCHLIST_PREVIOUS`) | Space / ⇧Space | Space / Shift+Space |
| Add the focused chart's market (`WATCHLIST_ADD`) | ⌥W | Alt+W |
| Show or hide the sidebar (`WATCHLIST_TOGGLE`) | ⌥⇧W | Alt+Shift+W || Open / remove the lit row | Return / Delete | Enter / Delete |

- **Space and Shift+Space** open the next or previous market of the list on screen, in the order its
  rows are drawn (sort, filter and collapsed sections apply; section headings are skipped;
  `watchlist::layout::step`), and light its row, scrolling it into view. With no row lit they start
  at the first (Space) or last market. They stop at either end. They work while `keyboard_free` holds
  (`WatchlistSidebarInput::keyboard`), wherever the pointer is, and also while the sidebar is
  hidden, as on TradingView: then they step the list the sidebar last showed (Favorites by default),
  with its filter and sort (`WatchlistSidebarState::step_while_hidden`).
- **Alt+W** adds the focused chart's market (or portfolio card) to the list the sidebar showed last,
  Favorites before it has shown one, and opens the sidebar. A market already there stays as it is;
  its row lights up because it is the focused chart's. TradingView has no default for showing the
  sidebar; Alt+Shift+W sits next to Alt+W and away from ⌘W/Ctrl+W (Close Tab).

## Mouse modifiers on the plot

Ctrl-click (⌘-click on a Mac) adds a drawing to, or removes it from, the selection. Ctrl-drag from empty
plot draws a selection box (faint grey fill and hairline) that adds every shown drawing with an anchor
inside it, locked ones too; a press on a drawing never moves it. Esc, another tool or a hidden card
cancels the box; selection is no undo step. Shift-click
starts a temporary measure (see [Forecasting tools](forecast-tools.md#quick-measure-shiftclick)).
Read in `ui/drawing/layer/mod.rs`, not through `ui/shortcut.rs`.

## Replay

While a replay is open: Shift+↓ plays or pauses (`REPLAY_PLAY_PAUSE`), Shift+← and Shift+→ step one
bar (`REPLAY_STEP_BACK`, `REPLAY_STEP_FORWARD`), read in `ui/replay/bar.rs`.

## Window

- Full screen: F11 off the Mac, Ctrl+Cmd+F on it (`TOGGLE_FULLSCREEN`). `app/window.rs` consumes it
  after the active tab is shown and sends `ViewportCommand::Fullscreen`. F11 stays Step Into while a
  Pine Studio debug session exists: `debug_shortcuts` then consumes it, so the window never sees it
  (`no_two_actions_share_a_chord` lists the pair). With no session F11 starts nothing in Pine Studio.
- Chart only: Ctrl+Shift+F, Cmd+Shift+F on a Mac (`CHART_ONLY`; ours, TradingView has no key).
  Per chart tab, view state, not saved (`workspace/chart_only.rs`). Hides the toolbar, tool rail,
  alerts pane, watchlist, market flow, trade panels, Object tree, session stats, Pine logs and the
  co-pilot; the window tab strip and the replay bar stay. A bare `Icon::Restore` button at the grid's
  top-right corner, or the key, brings them back. Not read while typing.

## Not yet

The plan for these, with a prompt per tier: [Keyboard shortcuts roadmap](keyboard-shortcuts-roadmap.md).

The TradingView keys named here
are as recalled, not checked against its published hotkey list.
