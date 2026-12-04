# Plan: TradingView-style settings dialogs for indicators and drawings

Status: PLAN ONLY, waiting for the owner to start. Nothing here is implemented.
Branch: start a new branch `tv-settings-dialogs` from `main` after `chart-keys-tier2` merges
(that branch has uncommitted edits in `src/workspace/input.rs` and `src/workspace/mod.rs`, which
slice S9 also touches).

## TL;DR

- One shared dialog shell (`kit::settings_dialog`): title (+ rename pencil for drawings),
  close X (no pin: owner decision, Q2 = B), an underline tab bar, a scrolling body, footer with a Template / Defaults
  menu on the left and Cancel + OK on the right.
- One shared row kit (`kit::props`): label left / control right rows, checkboxes (not switches),
  uppercase section captions, an (i) icon whose hover shows a tooltip, inline lines.
- Drawing dialog: moves onto the shell; every page drops the icon cards for flat rows; the Text tab
  gets TradingView's compact layout; Fibonacci/Gann levels become TradingView's two-column grid on
  the Style tab.
- Indicator (Pine) dialog: moves from a popover onto the shell; Inputs honour `group=`, `inline=`
  and `tooltip=`; Style rows restyled; new Visibility tab (per timeframe, same model as drawings);
  live preview with Cancel reverting and OK one undo step; Defaults menu (Reset settings, Save as
  default, Remove my default).
- 13 slices, each at most 5 files and one hard part. Effort: large (about 13 focused sessions).
- Parallel: S7 (Pine input layout model) and S10 (indicator visibility model) run beside S1-S6;
  S5 and S6 run side by side.

## Context

### Original request
"I want the indicator menus and drawing element menus be more like tradingview", with four
screenshots (paths in the dispatch brief):

| # | Screenshot | What it shows |
| --- | --- | --- |
| 2 | FRVP | Title, close X; tabs Inputs / Style / Coordinates / Visibility with an underline bar; label-left, control-right rows (dropdowns, number fields); a checkbox row ("Extend Right"); footer Template dropdown left, Cancel + Ok right |
| 3 | Rectangle, Text tab | Title + pencil (rename); colour swatch, font-size dropdown, B and I toggle squares on one row; a multiline "Add text" box; "Text alignment" with vertical + horizontal dropdowns |
| 4 | Fib retracement, Style tab | Trend line checkbox + colour/dash chip; Levels line width + dash chips; Extend dropdown; two-column grid of 24 levels (checkbox, value field with up/down stepper, colour swatch; unchecked rows dimmed); "Use one color" swatch |
| 5 | Indicator "X12" | Title, pin, close X; tabs Inputs / Style / Visibility; uppercase section headers from `group=`; several inputs on one line from `inline=`; (i) icon with hover tooltip from `tooltip=`; scrolling body; footer "Defaults" dropdown left, Cancel + Ok right |

### What exists (checked in code)
- The app is eframe/egui, not GPUI (the brief said GPUI; `docs/agent-guides/core.md:7`).
- Drawing dialog `src/ui/drawing/properties/mod.rs` already edits a draft that the chart shows live;
  OK commits one `DrawingCommand::Replace` (one undo step), Cancel/Escape throws it away
  (`mod.rs:1-4`, `src/workspace/drawing/mod.rs:251-282`). Tabs exist: Style, Inputs, Levels, Text,
  Image, Link, Coordinates, Visibility (`mod.rs:49-91`, chosen by caps at `mod.rs:241-266`).
- Drawing templates are complete in function (`templates.rs:75-158`: Save as template, apply,
  rename, delete, Make this the default, Reset to the default style, Forget my default; store
  `src/store/drawing_template.rs`, model `src/model/drawings/template.rs`, setting
  `drawing.defaults` synced, `src/sync/record/policy.rs:259`). The gap is placement and wording.
- The Pine compiler already keeps `tooltip`, `group`, `inline` on every input
  (`src/pine/compiler/program.rs:57-59`, filled at `src/pine/compiler/mod.rs:674-676` and
  `:766-768`). The view uses `group` only (`src/pine_studio/inputs.rs:141-149`, `:263-272`),
  shows `tooltip` as a card subtitle (`inputs.rs:304`) and ignores `inline` (one card per input,
  `inputs.rs:273-278`).
- The indicator popover `src/ui/pine/settings_popover.rs` holds edits and applies only on Apply
  (`:1-3`, `:49-51`, `:191-213`); its Apply is NOT recorded for undo
  (`src/workspace/pine/mod.rs:574-580` sets inputs and style with no `remember_indicators`).
- `PineInstance` has only an on/off `visible` (`src/model/pine/instance.rs:90-91`); the Pine host
  runs and draws every `visible` instance (`src/host/pine/chart/mod.rs:314,333,349,354`).
- Drawing visibility is a `u8` row mask (`src/model/drawings/style.rs:808-938`, re-exported as
  `crate::model::Visibility`, `src/model/mod.rs:45`); the drawing layer filters with
  `drawing.is_visible(self.timeframe)` (`src/ui/drawing/layer/mod.rs:302`).
- Kit has `tab_bar`, `tab_bar_regular` (pill/outline look, `src/ui/kit/tab_bar.rs:16-45`),
  `sheet::footer_split` (`src/ui/kit/sheet.rs:150`), `neutral_button`
  (`src/ui/kit/button.rs:415`, the near-white plate TV uses for Ok), `menu_picker`,
  `fitted_menu`, `color_well`, `stepper_arrows` (`src/ui/kit/form.rs:283`), icons `Pencil`,
  `Xmark`, `InfoCircle`, `ChevronDown` (`src/ui/icons.rs`). No checkbox in kit: the only painted
  checkbox is private in `src/ui/chart/symbol_picker/predictions/rows.rs:191-220`. No pin, bold or
  italic glyph.
- Picture tests: `ui::render_tests::{Screen, gallery_dir}` with `DEGENVIEW_GALLERY_DIR`
  (`src/ui/drawing/properties/tests.rs:501-591`, `src/ui/pine/settings_popover.rs:349`).

### Review
The Metis gap reviewer is not available in this harness. A self-review against its checklist
(contradictions, missing constraints, scope creep, acceptance gaps) was done and folded in:
house-rule conflicts are under Decisions, the Windows build env under Definition of done, the
uncommitted branch under Branch, and the not-covered add path under Risks.

## Decisions (made by the planner; the owner can overrule in Open questions)

1. **Live preview + Cancel + OK, for both dialogs.** The "save as entered" rule is for Settings
   pages (`docs/agent-guides/ui-style.md:58-73`). These dialogs edit one chart object that has
   undo; TradingView previews live and commits on Ok, and the drawing dialog already works this
   way. Rule: edits show on the chart at once; Cancel, Escape and the close X restore the object as
   it was when the dialog opened; OK and Enter (when no text field is focused) commit **one undo
   step**, and only when something changed. Undo/Redo keys do nothing while either dialog is open.
2. **Indicator inputs rerun the script on change.** Checkbox, picker and colour changes apply at
   once; typed number/text fields apply when typing pauses 400 ms or the field loses focus
   (constant `INPUT_SETTLE_MS = 400` in the dialog). Style edits never rerun (they are overrides).
   Runs already happen on workers (`host/pine/chart`).
3. **Never blue.** The underline under the chosen tab is `theme::text_primary()`; the track is
   `theme::separator()`. Focus rings stay whatever `kit::field_frame` paints today (ui-style.md:55:
   do not change focus colours). OK is `kit::neutral_button` (near-white plate in dark, near-black
   in light), Cancel an outlined `kit::sheet_button`.
4. **Flat.** Rows have no card, badge, icon or hint line. Hints become an (i) icon with a hover
   tooltip at the end of the row. The dialog frame keeps its shadow (floating dialog: allowed).
5. **Menus fit their rows.** Template / Defaults menus use `kit::fitted_menu_rows`; every dropdown
   in a row is `kit::menu_picker` (outlined pull-down).
6. **Button wording.** "OK" (app convention) and "Cancel". Footer left: "Template" (drawings) /
   "Defaults" (indicators), each with a `ChevronDown`.
7. **Checkboxes instead of switches** inside these two dialogs only (TradingView look). Other
   screens keep switches.
8. **Section captions** are uppercase `kit::size::CAPTION` in `theme::text_secondary()`, as in
   screenshot 5. Drawing pages keep their section names, uppercased (LINE, TEXT, ...), and drop
   the subtitle lines (they move into an (i) tip on the section's first row).
9. **Dialog placement.** Both open centred in `ctx.content_rect()` the first time in a session; the
   window id is per dialog kind (`"settings-dialog-drawing"`, `"settings-dialog-indicator"`), so
   egui remembers where the user moved it. Width: drawing 440 (grows for its tab bar as today,
   `mod.rs:334-341`), indicator 480. Body height: the tallest page seen (today's rule), capped at
   `min(560, content_rect.height() - 160)`; beyond that the body scrolls with
   `kit::scroll::keep_bars_visible` and `Beyond::fade_edges`.
10. **Rename (drawings).** The pencil after the title turns it into a one-line field; Enter or focus
    loss writes `Label::name` on the draft (`src/model/drawings/mod.rs:1545-1587`); an empty name
    means the tool's label. It commits with OK like every other edit. Indicators get no pencil (they
    have no names: `docs/chart-context-menu.md:170`).
11. **No pin (owner, 2026-11-27, Q2 = B):** both dialogs stay open until OK, Cancel, X or Escape;
    a click outside does nothing. A pin can be its own later slice.
12. **Indicator defaults** live in a new portable setting `pine.defaults` (LastWriterWins, like
    `drawing.defaults`): a map from script id to `{ inputs, style }` (never visibility, as drawing
    templates never carry visibility). A new instance added through
    `ChartWorkspace::add_pine_instance_to` with empty `inputs` (the indicator picker,
    `src/workspace/pine/mod.rs:347-367`), or through `add_pine_on_focused` (Pine Studio's Add to
    Chart, `:254-261`), starts from the saved default of its `script_id`.
13. **Indicator Visibility** reuses the drawing `Visibility` mask unchanged (rows, no ranges; Open
    question 4). An instance hidden on the current timeframe is treated exactly as `visible ==
    false` for running and drawing (its legend name dims, as for a hidden one); its settings stay.
14. **Fibonacci / Gann levels** move from the Levels tab into the Style tab as the grid; the Levels
    tab stays only for pitchfork/channel tools (`Caps::LEVELS`). Per Open question 3 (A): one
    shared "Levels line" width + dash row replaces the per-level look chips; reorder and remove go;
    "Add level" stays under the grid while the list has room; "Restore defaults" is covered by the
    Template menu's "Apply default".

## Gap table

| Feature | TV screenshot | DegenView today (file:line) | Action (slice) |
| --- | --- | --- | --- |
| Dialog title | Large title only | Sheet header with tinted tool badge + subtitle "Changes show on the chart; OK keeps them" (`properties/mod.rs:367-378`); popover title 15 pt (`settings_popover.rs:97-102`) | Shell title (S2, S3, S9) |
| Rename pencil | #3, #4 | Rename only in the Object tree | Pencil edits `Label::name` (S3) |
| Close X | all | None, Cancel only (`properties/mod.rs:432-439`); popover dismisses on outside click (`settings_popover.rs:95,142`) | Shell X = Cancel (S2) |
| Pin | #5 | None | Not built (Q2 = B); later slice |
| Tab bar | Underline bar, text only | Pill bar with icons (`properties/mod.rs:384-396`), with counts on Pine (`settings_popover.rs:110-128`) | `kit::tab_bar_underline` (S2) |
| Row look | Label left, control right, no chrome | Icon card per row with hint (`properties/rows.rs:46-52,75-101`; `pine_studio/inputs.rs:284-309`) | `kit::props` (S1); pages (S4, S6, S8) |
| Checkbox | Square checkbox | Switch (`settings::card::switch`) | `kit::checkbox` (S1) |
| Footer | Template/Defaults left, Cancel + Ok right | Separate template bar (`properties/templates.rs:24-73`) above the OK/Cancel footer; Pine: Reset Style + Cancel/Apply (`settings_popover.rs:191-213`) | Shell footer (S2), drawing (S3), indicator (S9) |
| Template menu | Save as, apply, default | Complete (`templates.rs:75-158`) | Reword, move to footer (S3) |
| Indicator Defaults menu | Defaults (menu) | None (only "Reset Style") | Reset settings / Save as default / Remove my default (S11) |
| Input groups | Uppercase section captions | 11 pt semibold, mixed case (`pine_studio/inputs.rs:263-272`) | Layout model (S7), view (S8) |
| Inline inputs | Several inputs on one line | Parsed (`program.rs:59`), ignored (`inputs.rs:273-278`) | S7, S8 |
| Input tooltips | (i) icon + hover | Card subtitle (`inputs.rs:304`) | `kit::info_tip` (S1, S8) |
| Indicator live preview | Live | Applies on Apply only (`settings_popover.rs:49-51`) | S9 |
| Indicator undo | One step | None for Apply (`workspace/pine/mod.rs:574-580`) | Record on OK (S9) |
| Indicator Style tab | Checkbox + name + swatch + line chip per plot | Row with eye button, well, width stepper, revert (`src/ui/pine/style_view.rs:77-243`) | Restyle (S12) |
| Indicator Visibility tab | Timeframe checkboxes | None; `PineInstance.visible` only (`instance.rs:90-91`) | Model + host (S10), tab (S12) |
| Text tab | Swatch, size picker, B, I on one row; text box; "Text alignment" with vertical + horizontal pickers | Text section; Font section with colour card, size number field, Bold and Italic switch cards; Alignment section with two picker cards (`properties/text.rs:40-174`) | TV layout (S4) |
| Fib levels | Two-column grid on the Style tab, dimmed when off | Levels tab, one card per level with switch, ratio, colour, look chip, trash (`fib_pages.rs:240-377`) | Grid (S5) |
| Fib trend line | Checkbox + colour/dash | Switch card only (`fib_pages.rs:70-78`) | Row: checkbox + colour + dash bound to the drawing's stroke (S5) |
| Use one color | Swatch button | Switch card (`fib_pages.rs:63-69`) | Check row (S5) |
| FRVP inputs | Rows Layout, Row Size, Volume, Value Area Volume, Extend Right | All present as cards (`forecast_pages.rs:405-556`; `extend_poc` at `src/model/forecast/style.rs:299`) | Flat rows; "Extend right" checkbox on `extend_poc` (S6) |
| Drawing visibility | Checkbox per unit with a from-to range | Switch card per row, no ranges (`properties/visibility.rs:10-36`) | Checkbox list (S4); ranges: Open question 4 |
| Coordinates | Price + bar per point | Date picker + price cards (`coordinates.rs:159-212`) | Flat rows, same content (S4) |

## Work objectives

### Must have
- One shell and one row kit used by both dialogs; no dialog-local copy of either.
- Every Action in the gap table, within the house rules.
- One undo step per OK, none per Cancel, for both dialogs.
- `group` / `inline` / `tooltip` laid out like TradingView: sections in order of first appearance
  (as `pine_studio::inputs::groups` does today); inputs sharing an `inline` id within one section
  on one line at the first one's place, wrapping when too wide; the line's last tooltip as an (i)
  at the line's end.
- Pictures of every changed page, both themes, before a slice is called done.

### Must NOT have
- No blue anywhere new (no accent focus, underline, checkbox or button).
- No change to Pine Studio's own Inputs tab (`pine_studio::inputs::show`), the chart settings
  sheet, the overlay (Compare) settings popover, or drawing painters.
- No new drawing features (no new style fields; no visibility ranges unless Open question 4 = B).
- No change to MCP tool shapes. No `cargo fmt` run on this Windows machine; format by hand.
- No guessed menu widths (`set_min_width`; the `.width(250.0)` at `templates.rs:42` goes).

### Definition of done
- `cargo test` green and `cargo clippy --all-targets --all-features -- -D warnings` clean (on
  Windows set PATH/RUSTFLAGS from `run.bat` first).
- Gallery pictures (named in each slice) opened and matching the screenshots' structure.
- Docs updated: `docs/drawing-tools.md`, `docs/fibonacci-gann-tools.md`, `docs/forecast-tools.md`,
  `docs/agent-guides/ui-style.md`, `docs/agent-guides/pine.md`, `docs/architecture/modules.md`,
  `docs/mcp-implementation.md`, `docs/profiler.md` (the `settings_popover` rename).
- Changelog fragment `changes/tv-settings-dialogs.md` (below).

## Verification strategy
Agent-run only. Each slice: the unit tests it names, `cargo test` (fast suite; the corpus is not
needed), clippy, and an ignored gallery test run with `DEGENVIEW_GALLERY_DIR=<scratch dir>` whose
PNGs the agent opens and compares with the named screenshot. A picture passes when the title row,
tab bar, rows and footer sit in the same order and alignment as the screenshot, no chrome is blue,
and the longest menu row ends one row inset from the menu's edge.

## Execution strategy

```
Wave A: S1 kit rows -> S2 shell -> S3 drawing on shell -> S4 drawing rows -> { S5 fib grid | S6 other pages }
        S7 Pine input layout model        (parallel with S1-S6)
        S10 indicator visibility model    (parallel with S1-S8)
Wave B: S8 Pine inputs form (after S1, S7) -> S9 indicator dialog (after S2, S8) -> S11 defaults (after S9)
Wave C: S12 indicator Style + Visibility tabs (after S4, S9, S10, S11) -> S13 docs sweep (after S12)
```

| Slice | Depends on | Can run beside |
| --- | --- | --- |
| S1 | - | S7, S10 |
| S2 | S1 | S7, S10 |
| S3 | S2 | S7, S8, S10 |
| S4 | S3 | S8, S9, S10 |
| S5 | S4 | S6, S9, S11 |
| S6 | S4 | S5, S9, S11 |
| S7 | - | S1-S6 |
| S8 | S1, S7 | S3-S6 |
| S9 | S2, S8 | S4-S6 |
| S10 | - | S1-S8 |
| S11 | S9 | S5, S6 |
| S12 | S4, S9, S10, S11 | S5, S6 |
| S13 | S12 | - |

No two slices listed as "beside" each other share a file.

## TODOs

### S1. Kit row primitives (`kit::props`) and glyphs
Hard part: a checkbox that toggles from its box and its label, by keyboard (Space when focused),
and paints dimmed when disabled.
Files (4):
- `src/ui/kit/props.rs` (new): `checkbox(ui, &mut bool) -> Response` (18 px box, radius 3;
  unticked = 1.2 px `text_secondary` outline at 70%; ticked = the fill and tick now at
  `predictions/rows.rs:191-220`, moved here as `pub fn paint_checkbox(painter, rect, Tick)` with
  `pub enum Tick { None, Some, All }`); `check_row(ui, label, &mut bool, tip: Option<&str>) -> bool`;
  `prop_row(ui, label, tip: Option<&str>, control: impl FnOnce(&mut Ui) -> R) -> R` (label column
  `LABEL_WIDTH = 160`, controls start at that x; row height `outline::HEIGHT`, 12 between rows);
  `prop_section(ui, title)` (uppercase caption, 18 above except the first);
  `info_tip(ui, text) -> Response` (16 px `Icon::InfoCircle` in `text_secondary`, `on_hover_text`);
  `inline_line(ui, body)` (`horizontal_wrapped`, item spacing 12; wrapped lines indented by the
  checkbox width + 6, as "Bar Color" in screenshot 5); `dimmed(ui, enabled, body)`
  (`add_enabled_ui`, so text paints at egui's disabled alpha).
- `src/ui/kit/mod.rs`: `mod props; pub use props::*;`.
- `src/ui/chart/symbol_picker/predictions/rows.rs`: delete the local `paint_checkbox` /
  `checkbox_fill` / `Tick` and use the kit ones.
- `src/ui/icons.rs`: add `TextBold`, `TextItalic` on the 16 grid (bold: a heavy
  "B" path; italic: a slanted "I" with serifs). No pin icons (Q2 = B).
Must NOT: change `settings::card::switch` or any other screen's look.
Acceptance: unit tests in `src/ui/kit/props.rs` (`#[cfg(test)] mod tests`, driving frames as
`settings_popover.rs:249-259` does): clicking the label toggles; Space on a focused box toggles; a
disabled box ignores clicks; `info_tip` shows its text on hover. Gallery `gallery_of_the_props`
writes `props-dark.png` / `props-light.png` with every primitive; compare checkbox and rows with
screenshots 2 and 5. The predictions test
`predictions/events.rs:333 the_event_checkbox_ticks_everything_then_clears` still passes.
Commit: `Kit: checkbox, property rows and info tips for settings dialogs`.

### S2. Underline tab bar and the dialog shell (`kit::settings_dialog`)
Hard part: stable size and position (tallest page kept, scroll with fades, centred on first open,
moved position remembered) with Escape/Enter handled exactly once.
Files (4):
- `src/ui/kit/tab_bar.rs`: `tab_bar_underline<T: Copy + PartialEq>(ui, id, &[(T, &str)], &mut T)`
  and `tab_bar_underline_width`: titles at `kit::size::BODY + 1`, `text_primary` when chosen and
  `text_secondary` otherwise, 24 apart; a 2 px `theme::separator()` track across the full width; a
  3 px `text_primary` bar (radius 1.5) under the chosen title, animated over 0.12 s
  (`ctx.animate_value_with_time`).
- `src/ui/kit/settings_dialog.rs` (new): a `SettingsDialog<'a, T>` builder with `id`, `title`,
  `rename: Option<&mut RenameState>`, `tabs: &[(T, &str)]`, `width`,
  `blocked: bool` (a calendar or popup owns Escape/Enter); `show(ctx, &mut DialogState<T>, page,
  leading) -> DialogAction`, where `page: impl FnOnce(&mut Ui, T)`, `leading: impl FnOnce(&mut Ui)`,
  `DialogAction { None, Ok, Cancel, Renamed(String) }`, `DialogState<T> { tab: T,
  page_height: f32, fresh: bool }`, `RenameState { editing: bool, text: String }`.
  Frame: today's drawing window frame (`properties/mod.rs:290-312`); title row inset 24
  (`sheet::INSET`); title `kit::size::TITLE2` in `text_primary`; pencil 16 px after it; X
  at the trailing edge (bare icons, `text_secondary`, hover `text_primary`); tab bar 14 below
  (hidden with one tab); body `ScrollArea` with `keep_bars_visible` + `Beyond::fade_edges`; footer
  via `sheet::footer_split` (leading = the caller's menu; trailing = OK `neutral_button`, then
  Cancel). Escape = Cancel and Enter with no focused text field = Ok, both only when not
  `blocked`. A click outside the dialog does nothing (Q2 = B); Escape/Enter are ignored while a
  colour-well or `menu_picker` popup is open (`any_popup_open`, as `sheet.rs:42`).
- `src/ui/kit/mod.rs`: re-exports.
- `docs/agent-guides/ui-style.md`: kit table rows for `props`, `settings_dialog`,
  `tab_bar_underline`; under "Outlined controls" one sentence: "The drawing and indicator settings
  dialogs use `tab_bar_underline`, TradingView's look; nothing else does."
Acceptance: tests in `src/ui/kit/settings_dialog.rs`: X returns Cancel; Escape returns Cancel, but
not when `blocked`; Enter returns Ok only with no focused field; switching tabs keeps the tallest
page's height; rename commits on Enter and drops on Escape without closing the dialog; Escape while a
colour-well or `menu_picker` popup is open closes only the popup, not the dialog. Gallery
`gallery_of_the_settings_dialog` (a two-tab dummy, both themes).
Commit: `Kit: underline tab bar and the settings dialog shell`.

### S3. Drawing dialog on the shell; Template menu in the footer; rename
Hard part: the template name prompt and the notice living in the footer's leading slot without
resizing the dialog.
Files (4):
- `src/ui/drawing/properties/mod.rs`: replace the window, `sheet::header`, tab bar and footer
  (`:280-441`) with `kit::SettingsDialog`; delete `Tab::icon`; `sheet_width` measures
  `tab_bar_underline_width`; title = `draft.label().name` when not empty, else `tool.label()`;
  `Renamed(name)` writes `Label::name` on the draft; `calendar_open` feeds `blocked`.
- `src/ui/drawing/properties/templates.rs`: `template_bar` becomes `template_footer(ui, templates)`:
  an outlined "Template" button with a chevron opening `kit::fitted_menu_rows` with, in order:
  "Save as...", separator, saved templates (click applies; rename/delete row actions as now),
  separator, "Apply default", "Save as default", "Remove my default" (today's Reset to the default
  style / Make this the default / Forget my default). The name prompt replaces the button in place
  (field 180 wide + Save + Cancel); the notice is `kit::size::CAPTION` text right of the button,
  truncated, cleared after 4 s; the unreadable-store warning stays as a notice with `error: true`.
- `src/ui/drawing/properties/tests.rs`: update tests that clicked the old bar or footer; add
  `rename_from_the_title_changes_the_label_only_on_ok`; add gallery entries
  `dialog-rectangle-text` and `dialog-profile-inputs-footer`.
- `docs/drawing-tools.md:316-321`: describe the new look (rows, footer menu, rename).
Acceptance: `cargo test properties`; pictures of Rectangle Text and FRVP Inputs match the header
and footer structure of screenshots 3 and 2.
Commit: `Drawing properties: TradingView dialog shell, footer Template menu, rename`.

### S4. Drawing pages as flat rows: Style, Text, Visibility, Coordinates
Hard part: the Text tab's first row (swatch, size picker, B, I) and the alignment row.
Files (5):
- `src/ui/drawing/properties/rows.rs`: `Page::section` becomes `kit::prop_section`; `toggle_row`
  becomes `kit::check_row` (its hint becomes the tip; the `icon` parameter stays, ignored, so every
  slice builds; S6 removes it at all call sites: `fib_pages.rs`, `forecast_pages.rs`, `levels.rs`,
  `content.rs`); `color_card` becomes `kit::prop_row` + a 28x28 well; `color_dash_card` a row with
  well + dash `menu_picker`; `dash_card` a row with a picker.
- `src/ui/drawing/properties/style.rs`: every `card::card` / `picker_row` becomes `kit::prop_row`
  + `kit::menu_picker`.
- `src/ui/drawing/properties/text.rs`, top to bottom: a row with no label = colour well 28x28,
  font-size `menu_picker` (10, 11, 12, 14, 16, 20, 24, 28, 32, 40, kept inside `TEXT_SIZE_RANGE`;
  a custom current size is inserted in order), a B toggle and an I toggle (28x28 outlined squares,
  `outline::paint_plate` when on, glyphs `TextBold` / `TextItalic`); the text box (hint "Add
  text", 4 rows, full width); a "Text alignment" row with the vertical picker (only when
  `text_has_position`) then the horizontal one; then Orientation, Wrap text + Width and Show text
  as rows / check rows.
- `src/ui/drawing/properties/visibility.rs`: check rows "All timeframes" then each
  `VisibilityRow::label()`; the `with_row` rule unchanged; the explanation becomes the first row's
  tip.
- `src/ui/drawing/properties/coordinates.rs`: one row per anchor, label `anchor_label`, the date
  field and the price field side by side.
Acceptance: existing `properties/tests.rs` pass; gallery `dialog-trend-line-text`,
`dialog-rectangle-text`, `dialog-fib-coordinates` and a new `dialog-trend-line-visibility`
compared with screenshot 3 (Text) and 2 (row look).
Commit: `Drawing properties: flat rows for Style, Text, Visibility and Coordinates`.

### S5. Fibonacci and Gann levels as TradingView's grid on the Style tab
Hard part: the two-column grid (checkbox, ratio field with stepper, swatch; dimmed when off) that
fits 440 and also carries a Gann arc's Near/Far chip.
Files (4):
- `src/ui/drawing/properties/fib_pages.rs`: `fib_style_cards` begins with a "Trend line" row
  (checkbox = `fib.trend_line`; colour well + dash picker bound to the drawing's stroke colour and
  dash), a "Levels line" row (width picker 1-4 + dash picker; writes every level's `width`/`dash`;
  shows the first enabled level's), an "Extend" row (picker over the extend options the tool has,
  `features.extend`), then one grid per list (`edit_list` becomes `level_grid`): row-major, two
  columns, each cell `checkbox | ratio field 96 wide with kit::stepper_arrows | well 28x28 [|
  Near/Far chip when features.corners]`; a level that is off is drawn through `kit::dimmed` (its
  checkbox stays live); "Add level" under each grid while the list is not full (`is_full`). Then the
  "Use one color" check row, Background, and the rest of today's switches as check rows. Delete
  `level_row`, `look_chip`, `RowAction`, `fib_levels_page`.
- `src/ui/drawing/properties/mod.rs`: `tabs()` pushes `Tab::Levels` only for `Caps::LEVELS`;
  delete `has_fib_levels`.
- `src/ui/drawing/properties/tests.rs`: replace the fib Levels-tab tests with
  `unchecking_a_level_keeps_its_ratio`, `levels_line_sets_every_level`,
  `add_level_shows_until_the_list_is_full`; regenerate `dialog-fib-style`, `dialog-fan-style`,
  `dialog-gann-square-style`; drop the fib/gann `*-levels` gallery entries.
- `docs/fibonacci-gann-tools.md:80-102`: Settings section rewritten for the grid and the dropped
  per-level look, reorder and remove.
Acceptance: the tests above; `dialog-fib-style` vs screenshot 4 (two columns, dimmed off rows,
Trend line / Levels line / Extend above, Use one color below).
Commit: `Fib and Gann: levels grid on the Style tab, as TradingView`.

### S6. Remaining drawing pages as flat rows
Hard part: the forecast/position Inputs pages, the longest, keep every control and stay aligned.
Files (5):
- `src/ui/drawing/properties/forecast_pages.rs`: `number_card` becomes `kit::prop_row` +
  `number_field`; `picker_row` a row + `menu_picker`; hints become tips. FRVP labels as TV: "Rows
  layout", "Row size", "Volume", "Value area volume", and a check row "Extend right" on
  `ProfileOptions::extend_poc`.
- `src/ui/drawing/properties/levels.rs`: pitchfork/channel levels and the regression/pattern
  inputs as rows (checkbox + ratio + well).
- `src/ui/drawing/properties/content.rs`: the Image and Link pages as rows.
- `docs/forecast-tools.md` (around line 204): one sentence on the Inputs page look.
- `docs/annotation-tools.md` (lines 30-40, 130-135): Image/Link wording if it names cards.
Acceptance: all of `gallery_of_the_new_pages` regenerated and opened; `dialog-profile-inputs` vs
screenshot 2 row for row.
Commit: `Drawing properties: flat rows for Inputs, Levels, Image and Link`.

### S7. Pine input layout model (pure)
Hard part: the inline rules (an `inline` id joins only inside one section; a line sits at its first
member; the line's tooltip is its last member with one).
Files (3):
- `src/pine/inputs/layout/mod.rs` (new): `pub struct Section<'a> { pub title: Option<&'a str>,
  pub lines: Vec<Line<'a>> }`, `pub struct Line<'a> { pub inputs: Vec<&'a InputDefinition>, pub
  tooltip: Option<&'a str> }`, `pub fn sections(schema: &InputSchema) -> Vec<Section<'_>>`.
  Sections in order of first appearance, as `pine_studio::inputs::groups`; an input without
  `inline` is a line of its own.
- `src/pine/inputs/layout/tests.rs` (new): ungrouped only; two groups interleaved; the same inline
  id in two groups stays split; the tooltip is the last one; empty schema.
- `src/pine/inputs/mod.rs`: `pub mod layout;`.
Acceptance: `cargo test pine::inputs::layout`; `src/layout_tests.rs` stays green (no egui here).
Commit: `Pine: input layout by group, inline and tooltip`.

### S8. Pine inputs form in TradingView layout
Hard part: inline lines with mixed controls (checkbox + title, label + field, a swatch with no
title) wrapping cleanly, the (i) at the line's end, inactive inputs greyed.
Files (3):
- `src/ui/pine/inputs_form.rs` (new): `pub fn show(ui, schema, values) -> Vec<InputEdit>` over
  `layout::sections`: a titled section gets `kit::prop_section(title)`; a one-input line, non-bool,
  is `kit::prop_row(title, tip, control)`; a bool is `kit::check_row`; an inline line is
  `kit::inline_line`, where a bool is checkbox + title, a colour with an empty title is the bare
  well, others are title + control; `kit::info_tip` after the last control when the line has a
  tooltip; members whose `schema.is_active` is false go through `kit::dimmed`. Controls reuse
  `pine_studio::inputs::control`.
- `src/pine_studio/inputs.rs`: `control` becomes `pub(crate)` (no behaviour change); `groups`
  derives from `layout::sections` so both views order inputs the same way.
- `src/ui/pine/mod.rs`: `pub mod inputs_form;`.
Acceptance: a unit test with a schema mirroring screenshot 5's first section (group "CHART OPTIONS
TOP"; inline "a" = bool + int; inline "b" = bool + bool + string with a tooltip) checks the lines
and that editing the int returns `InputEdit::Set`; gallery `gallery_of_the_inputs_form` vs
screenshot 5.
Commit: `Pine: TradingView inputs form`.

### S9. Indicator dialog on the shell, live preview, one undo step
Hard part: live apply to the chart with an exact revert on Cancel and exactly one undo step on OK,
while the script keeps rerunning.
Files (5):
- `src/ui/pine/settings_popover.rs` moves (`git mv`) to `src/ui/pine/settings_dialog.rs`, type
  `PineSettingsDialog`, holding `original: PineInstance`, draft inputs/style,
  `settle_at: Option<Instant>`. `show` returns `Outcome { Open(Option<Preview>), Cancel, Ok { inputs, style,
  visibility } }`; `Ok` carries the draft's latest values and the workspace applies them before
  comparing and recording, so an edit typed under 400 ms before OK or Enter is not
  lost;
  `Preview { inputs: Option<InputValues>, style: Option<HashMap<String, String>> }` (inputs only
  after `INPUT_SETTLE_MS` or focus loss). Tabs: Inputs (S8 form), Style (`style_view::show`). The
  footer's "Defaults" menu holds only "Reset settings" until S11. No pin and no outside-click close
  (Q2 = B); today's popover outside-click dismiss is removed. The popover's tests and gallery move here.
- `src/ui/pine/mod.rs`: module rename (`settings_dialog`).
- `src/workspace/pine/mod.rs` (`:505-582`): keep the old names `toggle_script_popover` /
  `show_script_popover` and the `script_popover` field, so the callers `src/workspace/chart/settings.rs`,
  `src/workspace/grid.rs:833` and `src/workspace/overlay/actions.rs:109` need no change (S13 may
  rename later). Undo "before": at OK time build `Snapshot::indicators_of(chart)` from the current
  indicators and swap only this instance's inputs, style and visibility back to `original`'s
  (`Snapshot::indicators_of`, `src/workspace/undo.rs:57`, captures every indicator, so a snapshot
  taken at open would also undo edits made elsewhere meanwhile). On `Preview` call
  `set_pine_instance_inputs` / `set_pine_instance_style`; on Cancel put back only the fields the
  dialog changed; on Ok, apply the carried values first, then when inputs, `style_overrides` or
  visibility differ from `original` (not the whole `PineInstance`: a legend eye toggle must not count
  as a change), `self.history.record(chart_id, before)`. Autosave and iCloud may save a live
  preview: on `flush_autosave`, a layout switch or quit with the dialog open, treat it as Cancel.
- `src/workspace/mod.rs:24,181`: the `script_popover` field keeps its name, type
  `Option<PineSettingsDialog>`.
- `src/workspace/undo.rs` (~`:360`): the "dialog open" check (`script_settings` or
  `tools.properties`) goes inside `Workspace::undo` / `redo` themselves, not only at the keys in
  `src/workspace/input.rs:47-54`, because the toolbar Undo (`src/workspace/toolbar.rs:146`) bypasses
  the keys. Files: `settings_dialog.rs`, `ui/pine/mod.rs`, `workspace/pine/mod.rs`,
  `workspace/mod.rs`, `workspace/undo.rs` (5).
Acceptance: tests in `src/workspace/pine/mod.rs`: `settings_preview_applies_live_and_cancel_restores`
(no history step), `settings_ok_takes_one_undo_step` (steps + 1; undo restores inputs and style),
`settings_ok_without_change_takes_no_step`, `undo_key_is_ignored_while_settings_are_open`;
opening from the chart settings sheet's Scripts row works (see Risks); gallery
`gallery_of_the_indicator_dialog` vs screenshot 5.
Commit: `Indicator settings: TradingView dialog with live preview and one undo step`.

### S10. Indicator visibility per timeframe (model + host)
Hard part: every place that decides "this instance runs and draws" uses one predicate.
Files (5):
- `src/model/pine/instance.rs`: `#[serde(default)] pub visibility: Visibility` (default ALL);
  `pub fn shows_on(&self, timeframe: Option<Timeframe>) -> bool` = `visible` and (no timeframe or
  `visibility.shows(timeframe)`). Tests: default shows everywhere; JSON without the field reads as
  ALL; hidden on Days is not shown on 1D.
- `src/host/pine/chart/mod.rs`: `ChartFrame.timeframe: Option<Timeframe>`; the four
  `instance.visible` filters (`:314`, `:333`, `:349`, `:354`) use `shows_on(chart.timeframe)`;
  `last_outputs` takes the timeframe too.
- `src/ui/chart/card/scripts.rs:212-233`: fill `timeframe` from the card's timeframe (the value the
  drawing layer gets, `ui/drawing/layer/mod.rs:302`); add `set_pine_instance_visibility`;
  `runs_scripts` (`:137-139`) uses `shows_on`.
- `src/ui/chart/card/snapshot.rs:200`: pass the timeframe.
- `src/ui/chart/indicator_action.rs:94`: `visible: instance.shows_on(timeframe)`, so the name dims.
- `src/host/mcp/pine.rs:254` reports `visible: instance.visible`; report `shows_on` too or document
  that it is the raw flag. `src/host/pine/chart/tests.rs`: the host test. (Files: these and the
  list above; split the slice if it passes 5.)
- RC risk: an older build re-saving a synced layout drops `visibility`.
Acceptance: a host test with two instances, one hidden on Days: on 1D one run starts, on 1h two.
Commit: `Indicators: per-timeframe visibility`.

### S11. Indicator Defaults menu and saved defaults
Hard part: storage that syncs, re-reads before writing and never writes over an unreadable value
(mirror `DrawingTemplateStore`), applied when a script is added.
Files (5):
- `src/model/pine/defaults/mod.rs` + `defaults/tests.rs` (new, pure; one module):
  `ScriptDefault { inputs: HashMap<String, StoredInput>, style: HashMap<String, String> }`,
  `PineDefaults(HashMap<String, ScriptDefault>)` with `get`, `set`, `remove`, serde.
- `src/store/pine_defaults.rs` (new): the `pine.defaults` setting (JSON) through `set_setting`; a
  `store::frame_cache` `ChangeCached` read for the menu's enabled states.
- `src/sync/record/policy.rs:258-266`: add `"pine.defaults"` to the LastWriterWins keys (and to the
  policy's key test, if it lists keys).
- `src/ui/pine/settings_dialog.rs`: the Defaults menu = "Reset settings" (draft becomes the saved
  default if any, else no overrides), "Save as default" (disabled without a `script_id`), "Remove
  my default" (disabled when there is none); returns the request.
- `src/workspace/pine/mod.rs`: performs the writes; the saved default is applied at the `AddScript` /
  `AddBundled` call sites (~`:347-367`) and in `add_pine_on_focused`, NOT inside
  `add_pine_instance_to`, so MCP adds stay unchanged.
- `src/store/mod.rs` (`pub mod pine_defaults;`) and `src/model/pine/mod.rs` (`pub mod defaults;`):
  the mod lines; with `docs/icloud-sync.md` (add `pine.defaults` to its list) this makes the slice
  more than 5 files, so split it: S11a model + store + sync policy, S11b dialog menu + workspace.
Acceptance: model round trip; an unreadable value is never overwritten (store test); adding a
script with a saved default starts with it (workspace test); the sync policy test knows the key.
Commit: `Indicator settings: Defaults menu and saved defaults`.

### S12. Indicator Style and Visibility tabs
Hard part: the Style rows in TV form without losing the revert or the per-bar rules.
Files (5):
- `src/workspace/pine/mod.rs`: the dialog handler applies and restores `Preview { visibility }`.
- `src/ui/chart/visibility_form.rs` (new): `pub fn show(ui, &mut Visibility) -> bool`, the check
  rows from S4's visibility page.
- `src/ui/chart/mod.rs`: `pub mod visibility_form;`.
- `src/ui/pine/style_view.rs`: each row = checkbox (output shown) + title + colour well + width
  picker 1-4 + a revert `Icon::Undo` (16 px) when changed; per-bar rows keep today's rules.
- `src/ui/pine/settings_dialog.rs`: a Visibility tab (always present) on the shared form, pushed
  live through `Preview { visibility }` and `set_pine_instance_visibility`; Cancel restores it.
Acceptance: dialog test: unticking Days hides the script on 1D after OK, and Cancel restores it;
gallery `gallery_of_the_indicator_dialog` Style and Visibility pictures.
Commit: `Indicator settings: Style rows and Visibility tab`.

### S13. Docs sweep
Hard part: none beyond accuracy (text only).
Files (5): `src/ui/drawing/properties/visibility.rs` (calls the shared form from S12),
`docs/agent-guides/pine.md` (the dialog: layout rules for group/inline/tooltip, live
preview, Defaults, Visibility, and the Scripts-tab add path that does not apply defaults),
`docs/architecture/modules.md:258`, `docs/mcp-implementation.md:95,1476`, `docs/profiler.md:112`
(path `settings_popover` to `settings_dialog`).
Acceptance: `grep -rn settings_popover docs src --exclude-dir=plans` returns nothing (the old names
`toggle_script_popover` / `script_popover` stay by decision in S9; the grep matches only the module).
Commit: `Docs: TradingView settings dialogs`.

## Final verification wave
- F1 Plan compliance: every gap-table Action done, or under Not done with a reason.
- F2 Code quality: clippy clean; no dead helpers (`level_row`, `look_chip`, `template_bar`,
  `Tab::icon`, `has_fib_levels`, the popover name); one checkbox painter in the app.
- F3 Real QA: run the app (`DEGENVIEW_NO_KEYCHAIN=1`); open Rectangle, Fib retracement, FRVP and a
  bundled indicator with groups; both themes, narrowest window; edit, Cancel, edit, OK, Undo;
  window screenshots compared with screenshots 2-5.
- F4 Scope: `git diff --stat main` shows only files named in the slices.
All four approve, results shown to the owner, and the owner says okay.

## Commit strategy
One commit per slice (messages above), with the session's co-author line. One PR for S1-S6 (so no
release mixes card pages and row pages), one for S7-S13.

## Changelog
`changes/tv-settings-dialogs.md`:
```
new: Drawing and indicator settings open in a cleaner TradingView-style dialog, with tabs, compact rows and Cancel and OK at the bottom.
new: Drawings can be renamed from the title of their settings.
new: Indicator settings show your changes on the chart as you make them; Cancel puts everything back and OK can be undone in one step.
new: Indicator inputs are grouped under section headings, inputs meant to sit together share a line, and an info icon shows each input's tip.
new: Indicators can be shown only on chosen timeframes, from the new Visibility tab.
new: Indicator settings can be saved as the default for new copies of that indicator, or reset.
new: Fibonacci and Gann levels are edited in a two-column grid of checkboxes, values and colours.
```
Release type when done: MINOR. `PineInstance` gains an additive field with a serde default (saved
layouts change), so a release candidate first.

## Open questions — ANSWERED by the owner 2026-11-27: 1 = A, 2 = B, 3 = A, 4 = A
1. **Tab bar look.** (A) TradingView's underline bar, documented as the one exception to the
   outline rule (`ui-style.md:46-51`). (B) Keep the app's outlined tab bar, without icons.
   Recommended: A; it is the most visible part of the TV look.
2. **Pin, and clicks outside the indicator dialog.** (A) As TV: a pin in the title; unpinned, a click
   outside keeps your edits (OK) and closes; pinned, it stays open while you work on the chart. The
   drawing dialog stays open until OK/Cancel, as today. (B) No pin; the indicator dialog stays open
   until OK/Cancel/Escape, like the drawing dialog. Trade-off: with no pin there is no `OutsideClick`
   and most of the undo risk goes away; the pin can be a later slice. Recommended: A.
   **Owner chose B.**
3. **Fib level looks.** (A) TV-exact: one "Levels line" width/style for all levels; no per-level
   thickness, reorder or remove (per-level looks already saved stay and are drawn). (B) The grid
   plus a small menu per level keeping thickness, style, move and remove. Recommended: A.
4. **Visibility ranges.** (A) Keep today's rows (Minutes, Hours, Days, ...) as checkboxes, for
   drawings and indicators. (B) Add TV's from-to range per row (Minutes 1-59, ...): a saved-data
   change for drawings, one more slice and a release candidate. Recommended: A now, B as its own
   plan later.

## Risks
- **Undo during preview (S9):** live edits write to the chart; an Undo key mid-dialog would
  interleave. Covered by the input guard and its test in S9.
- **Reruns while typing:** heavy scripts rerun on each settled edit; the 400 ms settle and the
  worker model keep the UI responsive; a run in flight is superseded as today.
- **Dialog under the chart settings sheet:** the modal sheet's Scripts rows open the indicator
  dialog; a `Window` can sit under the `Modal`. S9 must open it from there
  (`src/ui/chart/settings/scripts`) and, if it is covered, show it with `egui::Order::Foreground`
  after the sheet.
- **Not-covered add path:** the chart settings Scripts tab adds scripts straight on `ChartCard`
  (`src/ui/chart/settings/scripts/mod.rs:263-267`), so saved indicator defaults do not apply there;
  S13 documents it. Routing it through the workspace is a separate change.
- **Branch overlap:** `src/workspace/input.rs` and `src/workspace/mod.rs` carry uncommitted
  `chart-keys-tier2` work; start after it merges.
- **One font weight:** TV titles are bold; the bundled font has one weight (`ui-style.md:9-11`), so
  titles are larger and `text_primary`, not bold, and the B/I toggles are glyphs.
- **Mixed looks mid-way:** between S3 and S6 some drawing pages still show cards; ship S1-S6 in one
  PR.

## Not done (by decision)
- Pine Studio's own Inputs tab, the overlay (Compare) settings popover and the chart settings sheet
  keep their look.
- TV indicator Style extras (Precision, Labels on price scale, Values in status line): no model for
  them yet.
- Typing level text on the chart, and alerts on Fib levels (already not done,
  `docs/fibonacci-gann-tools.md:101-102`).

## Review log
- 2026-11-27, momus + oracle: fixed S9 undo scope (snapshot at OK, only this instance's fields), S9
  last edit carried in `Outcome::Ok`, undo guard inside `Workspace::undo/redo`, S4 keeps the ignored
  `icon` parameter until S6, S9 keeps the old popover names (5 files), S12 gets
  `src/workspace/pine/mod.rs` and S13 takes the drawing `visibility.rs` switch, S13 grep excludes
  `plans`; autosave and Cancel rules, changed-fields comparison, S11 default call sites and mod
  lines (slice split), S10 MCP and RC risk, S2 popup click test, execution diagram, S7 path, and the
  pin trade-off in Open question 2.
