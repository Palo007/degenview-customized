# Keyboard shortcuts roadmap

What is left after tier 1 (typing on the chart, the watchlist keys, Alt+R, the F1 sheet). The
design and what already works are in [Keyboard shortcuts](keyboard-shortcuts.md); this page is the
plan for the rest, with a prompt to hand to an agent for each tier.

The TradingView keys below are as recalled. Check each against TradingView's published hotkey list
before binding it, and say in the shortcut's doc comment where a key is ours rather than theirs.

## Done (tier 1)

- Typing a letter opens the symbol search; a digit or a comma opens the timeframe picker.
- Space / Shift+Space step through the watchlist; Alt+W adds the chart's market; Alt+Shift+W shows
  or hides the sidebar.
- Alt+R resets the chart view.
- F1 opens the Keyboard Shortcuts sheet; the replay keys joined the shortcut table.

## Done (tier 2, keys)

- ← / → scroll the focused chart and Ctrl+↑ / Ctrl+↓ (⌘↑ / ⌘↓ on a Mac) zoom it, through the
  navigation buttons' own `NavAction`s, so linked charts follow.
- Alt+A starts an alert (`create_alert_for_focused_chart`); the Alert button's tooltip names it.
- Alt+G opens Go to date (`workspace/go_to_date/mod.rs`); the time axis menu's "Go to date…" row names it.
- Alt+Shift+R arms the Rectangle (`Tool::hotkey_shift`).
- `/` opens the indicator picker.

## Tier 2: navigation and scale

| Action | Proposed key | What exists | Work |
| --- | --- | --- | --- |
| Open the indicators picker | `/` | `ChartWorkspace::indicator_picker.open()` (the toolbar's Indicators) | Key only; `/` is already refused by type-ahead, so it is free |
| Go to date | Alt+G | Done: `shortcut::GO_TO_DATE`, `workspace/go_to_date/mod.rs`, `model::chart::go_to_date`, the time axis menu's "Go to date…" row | See [Chart navigation](chart-navigation.md#go-to-date) |
| Invert the price scale | Alt+I | Done: `shortcut::SCALE_INVERT`, `PriceScale::inverted`, the corner menu's "Invert scale" row, saved as `price_inverted` | See [Price scale modes](price-scale.md#invert-scale) |

Watch for:

- ← → and Ctrl+↑/↓ must not fire while a drawing is selected and the drawing layer moves it with
  arrows, while the watchlist or a menu takes arrows, or in the timeframe picker. Use
  `ChartWorkspace::keyboard_free` and check the drawing layer's own key handling first.
- On Windows, Ctrl+↑/↓ is free; on a Mac ⌘↑/⌘↓ is free in the app but check Pine Studio's editor
  (it keeps the keyboard whenever it is on screen).
- Linked charts: scrolling or zooming the focused chart by key must reach linked charts the way the
  navigation buttons do (`model::chart::sync`).
- `src/ui/chart/card/navigation.rs` had other uncommitted work when tier 1 was committed; look at
  `git status` before editing it.

## Tier 3: replay, grid and the rest

| Action | Proposed key | Work |
| --- | --- | --- |
| Start or close Replay | Shift+R (verify) | Key for `toggle_replay` |
| Next / previous chart in the grid | Ctrl+Alt+→ / ← (ours; TradingView has none by default) | Move focus with `focus_chart` in grid order (columns left to right, top to bottom) |
| ~~Maximize the focused chart in the grid~~ | Alt+Enter | Done: `MAXIMIZE_CHART`; not saved with the layout; closing or moving the chart or arranging the grid restores it (`workspace/maximize.rs`) |
| ~~Fullscreen window~~ | F11 (Windows/Linux), ⌃⌘F (Mac) | Done: `TOGGLE_FULLSCREEN`; F11 stays Step Into while a Pine Studio debug session exists. Also done: `CHART_ONLY`, Ctrl+Shift+F (`workspace/chart_only.rs`) |
| Help ▸ Keyboard Shortcuts in the macOS menu bar | ⌘/ or ⇧⌘/ (Mac convention is ⌘?) | Native menu item opening the F1 sheet (`native_bridge`), since F1 needs Fn on most Mac keyboards |

## Rules for every tier

- Declare every chord in `src/ui/shortcut.rs` (macOS and Windows/Linux), add it to `tests::ALL`,
  and to the F1 sheet's catalog (`src/ui/keyboard/catalog.rs`): `every_shortcut_of_the_table_is_listed`
  and `no_two_actions_share_a_chord` fail otherwise.
- Workspace keys go in `src/workspace/input.rs`, guarded by `!typing` (Alt chords) or
  `keyboard_free` (bare keys).
- Name the key in the tooltip or menu row of the control that does the same (`Shortcut::hint`,
  context-menu `Hint`).
- Update [Keyboard shortcuts](keyboard-shortcuts.md) and this page.
- Tests: `cargo test --release --lib`. On this Windows PC two tests fail without any change
  (`the_screens_never_hold_a_brokers_runtime`, `no_agent_is_built_without_the_proxy_setting`, path
  separators), and the full suite opens Explorer windows (a Pine Studio test reveals a file).
  rustfmt and clippy are not installed for the GNU toolchain here; keep lines to 100 columns and
  format as rustfmt would, or install them (`rustup component add rustfmt clippy`).
- Build as in `BUILDING-WINDOWS-GNU.md`; close DegenView before building.

## Prompt: tier 2

> Read `AGENTS.md`, `docs/agent-guides/core.md`, `docs/agent-guides/ui-style.md`,
> `docs/agent-guides/charts.md`, `docs/chart-navigation.md`, `docs/price-scale.md`,
> `docs/keyboard-shortcuts.md` and `docs/keyboard-shortcuts-roadmap.md`. Implement tier 2 of the
> keyboard shortcuts roadmap in DegenView: ← / → scroll the focused chart and Ctrl+↑ / Ctrl+↓
> (⌘↑ / ⌘↓ on a Mac) zoom it, the same as the chart's navigation buttons, reaching linked charts as
> they do; `/` opens the indicator picker; Alt+A starts an alert on the focused chart's market. Then
> build the two features tier 2 needs: Go to date (Alt+G, a sheet with a date field that scrolls the
> focused chart to that bar) and an inverted price scale (Alt+I, with its row in the price-scale
> corner menu, saved with the chart). Verify each TradingView key against TradingView's hotkey list
> first. Follow the roadmap's "Rules for every tier": the shortcut table, the F1 catalog, tooltips,
> tests, docs. Make sure no key fires while a text field, menu, dialog, picker or selected drawing
> has the keyboard. Look at any new UI in gallery pictures in both themes. Work on a branch, do not
> touch unrelated uncommitted files, and report what was verified in the running app and what was
> not.

## Prompt: tier 3

> Read `AGENTS.md`, `docs/agent-guides/core.md`, `docs/agent-guides/ui-style.md`,
> `docs/agent-guides/tabs-state.md`, `docs/workspace-toolbar.md`, `docs/keyboard-shortcuts.md` and
> `docs/keyboard-shortcuts-roadmap.md`. Implement tier 3 of the keyboard shortcuts roadmap in
> DegenView: a key that starts or closes Replay, keys that move focus to the next and previous chart
> of the grid, maximizing the focused chart within the grid and back (decide with me whether it is
> saved with the layout before building it), fullscreen (F11 on Windows and Linux, ⌃⌘F on a Mac), and
> a Help ▸ Keyboard Shortcuts item in the macOS menu bar that opens the F1 sheet. Verify each
> TradingView key against TradingView's hotkey list first and mark the keys that are ours. Follow
> the roadmap's "Rules for every tier": the shortcut table, the F1 catalog, tooltips, tests, docs.
> Look at any new UI in gallery pictures in both themes. Work on a branch, do not touch unrelated
> uncommitted files, and report what was verified in the running app and what was not.
