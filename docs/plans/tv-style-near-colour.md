# Plan: an output's style beside its colour (TradingView colour popup and plot-type menu)

Status: PLAN ONLY. Nothing here is implemented. Branch: keep working on `feat/tv-settings-dialogs`
(its changelog fragment `changes/tv-settings-dialogs.md` is unreleased).

## TL;DR

- The colour popup (`kit::color_well`, `src/ui/kit/form.rs:325`) gets an optional footer with
  **Thickness** (1-4 chips, as TradingView) and **Line style** (solid / dashed / dotted). A width
  outside 1-4 (a drawing at 6 px, a POC at 1.5 px) shows as a fifth chip with its number, selected,
  so it still draws and can be kept.
- A small **plot-type button** right of each plot's swatch opens TradingView's menu: "Price line"
  switch on top, then Line, Line with breaks, Step line, Step line with breaks, Step line with
  diamonds, Histogram, Cross, Area, Area with breaks, Columns, Circles (`kit::fitted_menu`).
- Both controls appear in the indicator **Style tab** rows (kept, as TradingView) **and** on the
  **Inputs tab** wherever an `input.color` feeds a `plot()` or `hline()` colour. Drawing colour
  wells that have a width/dash get the same popup. Fixed/anchored volume profile gets a Style tab.
- The engine learns what the menu offers: `linestyle=` on `plot()`, `trackprice=` (Price line),
  `linewidth=` on `hline()`, and the "with breaks" difference (plain styles bridge `na` gaps on
  TradingView; the `*br` styles leave them).
- 13 slices, each <= 5 files and one hard part. Effort: large (about 10-12 focused sessions).
  Critical path: S1 -> S2 -> S3 -> S5 -> S8 -> S10. Parallel: S6, S7, S9, S11 beside the engine work.

## Context

### Original request (user, in their words)
"I always had trouble finding in styles menu the element I was looking for and would much rather
see the elements somewhere near the colour picker for the element ... it can be also another button
next to it that opens just the settings that are usually in styles menu in tradingview."
Reference pictures: `images\7.png` (TradingView's plot-type menu with the Price line switch) and
`images\6.png` (TradingView's Style tab: checkbox, title, line-sample swatch, a line-style chip,
plot-type button), both under
`%USERPROFILE%\\AppData\Local\Temp\claude\9f52d9c16ba5e897\6c2c1464-1511-4933-bd1d-0a7ce60a5cff\`.

### Decided by the main session (not re-opened here)
1. Footer in the colour popup: Thickness 1-4 + Line style. Keep existing widths > 4 drawable.
2. Plot-type button right of the swatch, TradingView's menu, `kit::fitted_menu`, never blue.
3. Style tab stays; its rows use the same swatch + popup + type button.
4. A script whose outputs give no style rows (only `line.new`/`box.new`/`label.new`) shows the Style
   tab with a short empty-state note instead of hiding it.
5. FRVP / anchored profile: a Style page for `Caps::PROFILE`, look controls moved out of Inputs.

### What exists (checked in code, 2026-11-28)
| Fact | Where |
| --- | --- |
| `color_well(ui, size, name, color, alpha) -> Option<Color32>`: swatch + `egui::Popup` holding only `color_picker::show` | `src/ui/kit/form.rs:323-354`; picker `src/ui/kit/color_picker/mod.rs:593` (`show`), `:368` (`paint_swatch`) |
| 26 callers of `color_well` (chart settings, drawing rows, Pine style view, Pine Studio inputs, theme editor) | `grep -rn color_well src` |
| Style tab only when rows exist; Inputs tab when there are inputs or no style | `src/ui/pine/settings_dialog.rs:151-164` (`has_style`, `tabs`) |
| The dialog compiles the source on open (the AST is at hand) but keeps only the schema | `settings_dialog.rs:98-123` |
| Rows come from the last run, empty until `placement_known` | `src/host/pine/chart/mod.rs:211-219`; dialog opened at `src/workspace/pine/mod.rs:555-576` |
| Style row view: checkbox, title, width stepper 1-10, colour well, revert | `src/ui/pine/style_view.rs:77-228` |
| Overrides: `HashMap<String,String>` keyed `{kind}.{id}.{attr}`; attrs `visible`, `color`, `width` (clamped 1..20) | `src/pine/outputs/style_overrides.rs:46-142`; stored in `PineInstance.style_overrides` (`src/model/pine/instance.rs:100`), synced with the instance |
| `apply()` recolours keeping transparent bars transparent and sets `line_width` | `style_overrides.rs:147-170`, `:473-475` |
| `style_rows()` gives a width only for Line/Stepline/SteplineDiamond/Circles/Cross; hlines none | `style_overrides.rs:264-293`, `:441-450` |
| `PlotStyle` has 8 variants; `linebr`/`steplinebr`/`areabr` folded into plain | `src/pine/outputs/mod.rs:29-39`; `src/pine/outputs/visuals.rs:137-149` |
| `plot()` binds no `linestyle`; `trackprice` bound, unused; `style`/`linewidth` read when the plot is first seen | `visuals.rs:151-193` |
| `plot.linestyle_solid/dotted/dashed` are known constants already | `src/pine/compiler/symbol_catalog.rs:239-241` |
| `hline()` binds `price,title,color,linestyle`; `HorizontalLine` has `style`, no width; drawn 1 px | `visuals.rs:196-212`; `outputs/mod.rs:491-498`; `src/ui/pine/chart_render/mod.rs:678-688` |
| Ignored-feature warnings: plot `trackprice`, plot `linestyle`, hline `linewidth` | `src/pine/check/ignored_features.rs:155`, `:167`, `:196` |
| Renderer: a line run ends at an `na` value (always "with breaks"); plot strokes solid (`&[]`); area is fill only | `chart_render/mod.rs:300-470`; dash helper `src/ui/pine/geometry.rs:231` (`dash_pattern`) |
| `PlotOutput` built by struct literal in 10 files (16 sites); Pine `HorizontalLine` in 4 files | `grep -rn "PlotOutput {" src`; `grep -rn "HorizontalLine {" src/pine src/ui/pine` |
| AST: `Expression::Call { name, arguments, site, .. }`, `Ternary`, `Identifier`; `Argument { name, value }`; `traversal::assigned_names` | `src/pine/syntax/ast.rs:41-73`, `:365`; `src/pine/syntax/traversal.rs:225` |
| Plot and hline output id = the call's `site` | `visuals.rs:165-166`, `:199-201` |
| Input id = the declared variable's name | `src/pine/compiler/mod.rs:668-669` |
| Inputs form: colour inputs go through the shared `pine_studio::inputs::control` | `src/ui/pine/inputs_form.rs:42-89`; `src/pine_studio/inputs.rs:384-391` |
| Drawing rows `color_card`, `color_dash_card`, `dash_card`; Style page has separate Line color / Thickness (1..60) / Line style rows; border and middle line likewise | `src/ui/drawing/properties/rows.rs:93-128`; `style.rs:74-107`, `:138-196`; `MAX_STROKE_WIDTH = 60` at `src/model/drawings/style.rs:18` |
| Fib trend line: check + well + dash picker on one line | `src/ui/drawing/properties/fib_pages.rs:96-118` |
| Profiles: caps `PROFILE` only; no Style page; Look + Colors on Inputs; POC 1.5 px, VA lines 1 px | `src/model/drawings/tool.rs:795-806`; `src/ui/drawing/properties/mod.rs:121-139`, `:214-239`; `forecast_pages.rs:344-474`; `src/ui/drawing/layer/volume_shapes.rs:259-276` |
| `ProfileOptions` is `#[serde(default)]` | `src/model/forecast/style.rs:284-308` |
| Menu rows: `kit::MenuRow { glyph, current, .. }` + `kit::menu_row`; painted-glyph precedent `ui/chart/type_menu.rs:169` | `src/ui/kit/menu/mod.rs:60-120`; `src/ui/kit/menu/fit.rs:83` |
| Gallery recipe: `#[ignore]` test with `ui::render_tests::{Screen, gallery_dir}` and `DEGENVIEW_GALLERY_DIR` | `settings_dialog.rs:446-473`; `inputs_form.rs:229-245` |

### Review
Metis is not available in this harness; the planner ran the gap review itself. Folded in: the
brief's "HlineOutput has no line-style field" is wrong (it has `style`; it lacks a width);
`PlotOutput` literals in 10 files would push one slice over 5 files, so S1/S2 first move them onto
`Default`; `matches!` on `PlotStyle` would silently misroute new variants, so "with breaks" is a
`breaks: bool` field; area plots draw no top line today, so Thickness/Line style would do nothing
for Area without S4.

## Gap table

| # | TradingView | DegenView today | Slice |
| --- | --- | --- | --- |
| G1 | Colour popup has Thickness and Line style under the colours | Colours only | S6, S8, S10, S11, S12 |
| G2 | Plot-type button: 11 types + Price line switch | None; the script's style is fixed | S7, S8, S10 |
| G3 | `plot.style_line/stepline/area` bridge `na` gaps; `*br` keep them | Every line breaks at `na`; `*br` folded into plain | S3, S4 |
| G4 | `plot(linestyle=)` (v6) and the user's line style draw dashed/dotted | Solid only; `linestyle` warned as ignored | S3, S4, S5 |
| G5 | `trackprice=true` / Price line: a line at the last value across the pane | Ignored (warning) | S3, S4, S5 |
| G6 | `hline(linewidth=)`; an hline's thickness in its popup | 1 px always, warned | S3, S4, S5 |
| G7 | Area draws a line along its top, with width and style | Fill only | S4 |
| G8 | Style tab always present | Hidden when there are no rows | S8 |
| G9 | (Ours, the user's ask) style beside an `input.color` that colours a plot, on the Inputs tab | Plain swatch | S9, S10 |
| G10 | Drawing line rows: one swatch whose popup carries thickness and style | Three rows (colour, thickness, style) | S11 |
| G11 | FRVP: Inputs then Style; Style holds width, placement, colours, POC and value-area lines with thickness/style | All on Inputs; POC/VA width fixed | S12 |
| G12 | Histogram `linewidth` = bar width in px | Bar width from the slot | Not done (by decision) |

## Pine semantics notes (TradingView's behaviour, which we copy)

- **"with breaks".** `plot.style_line`, `plot.style_stepline` and `plot.style_area` join the last
  value before an `na` run to the first value after it (Pine reference, `plot.style_linebr`:
  "similar to plot.style_line, except the gaps in the data are not filled"; the same for
  `steplinebr`, `areabr`). The `*br` styles leave the gap. `stepline_diamond` bridges like
  `stepline`. A bridging segment takes the colour of the bar it ends on, like every other segment,
  so `color = cond ? c : na` still hides pieces. Today the engine always breaks (`visuals.rs:146`
  comment; `chart_render/mod.rs:302-303`). Copying TradingView changes the look of scripts that use
  `plot(cond ? x : na)` with the default style: Open question 1 (recommended: copy).
- **Price line (`trackprice`).** `trackprice = true` draws a horizontal line at the plot's last value
  (the series' last bar; none when it is `na`) across the whole pane, in the plot's colour at that
  bar, 1 px, dotted (`dash_pattern(LineStyle::Dotted)`). The menu's "Price line" switch starts at the
  script's `trackprice` and overrides it. Only `plot()` has it. S4's gallery check compares the
  look with a TradingView picture; if it is dashed there, switch the one constant.
- **Line style (`linestyle`).** Pine v6 `plot(linestyle = plot.linestyle_solid | _dashed | _dotted)`,
  default solid, used by the styles that draw a line (line, stepline incl. br and diamond, the top
  line of area incl. br). `hline(linestyle = hline.style_*)` is parsed already (default dashed).
  Unknown values: solid for plots.
- **User override vs the script's `style=`.** The script's `style` (const or input) is the default;
  the menu pick is stored per instance (`plot.{id}.plotstyle`) and wins until the row is reverted
  (revert clears every key of the row, as today). An override left from an older script version is
  dropped by `StyleOverrides::pruned` when the plot disappears (unchanged). When the script's style
  comes from an input and the user also picked a type, the pick wins (as TradingView's Style value).
- **Controls per effective type** (TradingView's popup per type):

  | Effective type | Thickness | Line style | Price line |
  | --- | --- | --- | --- |
  | Line, Line with breaks, Step line, Step line with breaks, Step line with diamonds | yes | yes | yes |
  | Area, Area with breaks | yes (top line) | yes (top line) | yes |
  | Cross, Circles | yes | no | yes |
  | Histogram, Columns | no (G12) | no | yes |
  | hline (no type button) | yes | yes | - |

  The footer follows the effective type: switching Line to Columns hides Thickness and Line style;
  their stored overrides stay, so switching back restores them.
- **Storage.** New keys in the same string map, so older saved data loads unchanged and an older
  app on another Mac ignores them: `{kind}.{id}.linestyle` = `solid|dashed|dotted` (plot, hline);
  `plot.{id}.plotstyle` = `line|linebr|stepline|steplinebr|stepline_diamond|histogram|cross|area|areabr|columns|circles`
  (the Pine constant's suffix); `plot.{id}.priceline` = `true|false`; `hline.{id}.width` = 1..20.
  A value equal to the script's default is removed, never stored (as `color`/`width` today).
- **Inputs tab link.** An `input.color` drives a plot's colour when the plot's `color` argument
  (named, or the 3rd positional) is, after peeling `color.new(<x>, <transp>)`, that input's
  identifier, or a ternary (nested allowed) whose every leaf is such an identifier, `na`, or a
  colour literal/constant (`color.red`, `#ff0000`). The input is declared at the top level and never
  reassigned (`traversal::assigned_names`). Same for `hline(color=)`. Fills, backgrounds, bar colours
  and shapes are not linked (nothing to style). One input feeding several plots links to all; the
  footer and type button show the first linked plot's values and an edit goes to every linked plot.

## Decisions (made by the planner; the owner can overrule in Open questions)

- D1. "with breaks" is `PlotOutput.breaks: bool`, not new `PlotStyle` variants (11 `matches!`
  sites would silently misroute new variants).
- D2. New pure enum `PlotKind` (the menu's 11 entries) in `src/pine/outputs/plot_kind.rs`, no egui:
  `ALL`, `label()`, `raw()`/`from_raw()`, `of(PlotStyle, breaks) -> PlotKind`,
  `parts(self) -> (PlotStyle, bool)`, `has_width()`, `has_line_style()` (table above).
- D3. The swatch with a footer is a new kit control `kit::stroke_well`; `color_well` keeps its
  signature so its 26 callers do not change. The stroke well's swatch paints TradingView's look: a
  rounded chip (56 x 28 in dialogs) with a horizontal line sample in the colour, at the thickness
  (sample capped at 4 px) and dash.
- D4. Thickness chips `[1, 2, 3, 4]`; a current width outside them shows as a fifth chip with its
  number ("6", "1.5"), selected. Picking 1-4 replaces it; reopened, the popup shows only 1-4.
- D5. A plot or hline row whose colour the script sets bar by bar (`default_color == None`) shows a
  neutral swatch (`theme::ink(18)` fill, line sample in `text_secondary`) whose popup has no colour
  grid, only the footer. Footnote (`style_view.rs:45-59`) becomes: "Outputs whose color the script
  sets bar by bar keep it; their swatch sets only the line." Fill/background/bar-colour/marker rows
  with per-bar colour keep no well (unchanged).
- D6. Style row layout (TradingView `images\6.png` without its separate line-style chip): checkbox,
  title, then right to left: revert (28, only when changed), plot-type button (28, plot rows only),
  stroke well (56; a plain `color_well` for fill/marker/candle/bgcolor/barcolor rows). The width
  stepper goes (Thickness is in the popup).
- D7. Tabs: Inputs (only when the script has inputs), Style (always), Visibility. The dialog opens on
  the first tab of that list. Empty Style note (`kit::size::BODY`, `text_secondary`): "Nothing here
  has a style to set. Lines, boxes and labels the script draws keep the look it gives them." The
  Inputs line "This script has no inputs or style options." goes.
- D8. Picking a colour on the Inputs tab for a linked input also removes the `color` override of its
  linked rows, so the pick shows on the chart (a Style-tab colour would mask it).
- D9. FRVP and anchored profile tab order: Inputs, Style, Coordinates, Visibility (TradingView);
  other tools keep Style first.
- D10. New `ProfileOptions` fields `poc_width: f32` (default 1.5) and `value_area_width: f32`
  (default 1.0) keep today's look; shown through D4's fifth chip.
- D11. Not touched: Pine Studio's inputs panel (`src/pine_studio/inputs.rs`), chart settings sheets
  (`src/ui/chart/settings/`), the drawing floating toolbar (`src/ui/drawing/layer/menu.rs`).

## Work objectives

### Must have
- Footer (Thickness, Line style) in the colour popup for plot/hline rows, linked input colours, and
  drawing line/border/middle-line/trend-line/POC/value-area colours.
- Plot-type button with the 11 types and the Price line switch on plot rows and linked inputs.
- Engine draws bridging vs breaks, dashed/dotted plot lines, the area top line, the price line, hline
  width.
- Style tab always present, with the empty note when there are no rows.
- Profile Style tab with TradingView's split.
- Overrides as new string keys; a value equal to the default is not stored.
- Every new control has a hover tooltip and an accessibility label (`crate::ui::accessibility::label`).

### Must NOT have
- No blue: selected chips and the current menu row use `theme::ink(..)` fills and `text_primary`,
  as `kit::segmented` and `MenuRow::current` do.
- No guessed menu widths (`kit::fitted_menu` only); no gradient or shadow beyond `menu_frame()`.
- No change to `color_well`'s signature or to files outside each slice's list.
- No change to Pine Studio, chart settings sheets, floating toolbar, histogram width (G12),
  `plot(join=)`.
- No new crate; no `Cargo.toml`/`Cargo.lock` change.

### Definition of done
- `cargo test` and `cargo test --features corpus` pass.
- `cargo clippy --all-targets --all-features -- -D warnings` clean. (Owner memory: on this Windows
  GNU setup take PATH/RUSTFLAGS from `run.bat` and do not run `cargo fmt`; format by hand in rustfmt
  style; CI checks `cargo fmt --check`.)
- Every gallery picture named in the slices written in both themes and looked at.
- `changes/` edited as in "Changelog".

## Verification strategy

Zero human intervention: unit tests per slice (pure model/engine tests under `src/pine/`; frame
tests with `ui::render_tests::Screen` for UI); gallery pictures with
`DEGENVIEW_GALLERY_DIR=<scratch dir> cargo test --lib <gallery test> -- --ignored`, opened with the
image reader and compared with `images\6.png` / `images\7.png`. Build and test output filtered by a
script to a summary plus failures.

## Execution strategy

| Wave | Slices (parallel inside a wave) |
| --- | --- |
| 1 | S1, S6, S7, S9 |
| 2 | S2, S11 |
| 3 | S3, S12 |
| 4 | S4, S5 |
| 5 | S8 |
| 6 | S10 |
| 7 | S13, then the Final Verification Wave |

| Slice | Needs |
| --- | --- |
| S1 | - |
| S2 | S1 |
| S3 | S2 |
| S4 | S3 |
| S5 | S3, S7 (`PlotKind` is created in S7) |
| S6 | - |
| S7 | - |
| S8 | S5, S6, S7 |
| S9 | - |
| S10 | S8, S9 |
| S11 | S6 |
| S12 | S6, S11 (`rows.rs` helpers) |
| S13 | all |

## TODOs

### S1. `Default` for Pine plot and hline outputs, part A (mechanical)
Hard part: none (mechanical); keep every test's meaning.
Files (5):
- `src/pine/outputs/mod.rs`: `impl Default for PlotStyle` (`Line`), `impl Default for PlotOutput`
  (`id 0, title None, values [], color `drawings::DEFAULT_COLOR` (0x2196F3FF, `src/pine/outputs/drawings/mod.rs:38`), line_width 1,
  style Line, colors [], display DISPLAY_ALL, hist_base 0.0, offset 0, force_overlay false`),
  `impl Default for HorizontalLine` (`style: LineStyle::Dashed`, colour as above, value 0.0). Its two
  in-file literals use `..Default::default()` where fields equal the default.
- `src/pine/compiler/program.rs` (`:388-400`), `src/ui/chart/card/pane_scale.rs` (`:116-130`),
  `src/ui/drawing/layer/snap.rs` (`:53-70`), `src/ui/pine/chart_render/plot_hit.rs`: test literals
  keep only the fields they set to non-defaults, then `..PlotOutput::default()`.
Must NOT: change `visuals.rs::plot` (the real constructor keeps every field explicit).
Acceptance: `cargo test --lib pine::outputs` and the touched modules' tests pass unchanged in count;
`grep -c "PlotOutput {" ` on the 4 test files still finds their literals, each with `..`.
Commit: `Pine outputs: Default for plot and hline outputs`.

### S2. `Default` for Pine plot and hline outputs, part B (mechanical)
Hard part: none (mechanical).
Files (4): `src/ui/pine/geometry.rs` (plot literals near `:1012`, hline literals),
`src/ui/pine/chart_render/mod.rs` (test helper `plot_output` `:1565`, hline literals),
`src/ui/chart/card/surfaces_tests.rs`, `src/pine/outputs/style_overrides.rs` (test `plot()` `:500`).
Acceptance: after S2, `grep -rn "PlotOutput {" src` shows `..` in every literal except
`src/pine/outputs/visuals.rs` and the `Default` impl; same for Pine `HorizontalLine {` in
`src/pine` and `src/ui/pine`. `cargo test` passes.
Commit: `Pine outputs: tests build plots from the default`.

### S3. Engine: `breaks`, `linestyle`, `trackprice`, hline `linewidth`
Hard part: parsing each argument once, when the plot is first seen, exactly as `style`/`linewidth`
are today, so a later bar's different value does not flip the look.
Files (4):
- `src/pine/outputs/mod.rs`: `PlotOutput` gains `breaks: bool` ("true for the *br styles: an `na`
  value leaves a gap; false: the line joins across it"), `line_style: LineStyle` (Solid),
  `track_price: bool`; `HorizontalLine` gains `width: usize` (1). Defaults updated.
- `src/pine/outputs/visuals.rs`: `plot_style(name) -> (PlotStyle, bool)` (`linebr` -> (Line, true),
  `steplinebr` -> (Stepline, true), `areabr` -> (Area, true), others false); `plot()` binds
  `"linestyle"` (map `plot.linestyle_dashed|_dotted|_solid`, else Solid) and uses `trackprice`
  (`flag(..)`); `hline()` binds `"linewidth"` via `width(b.get("linewidth"), 1)`. Update the tests at
  `:605-650` and add `plot_reads_linestyle_trackprice_and_breaks`,
  `hline_reads_its_linewidth`.
- `src/pine/check/ignored_features.rs`: remove plot `trackprice` and `linestyle`, hline `linewidth`
  entries; adjust any test that counted them (grep `trackprice` in `src/pine/check/`).
- `docs/chart-types.md`: under the Pine section (`:160-185`), a short "Plot styles" paragraph with the
  bridging rule, `linestyle`, `trackprice`, hline `linewidth` (text from "Pine semantics notes").
Must NOT: change the renderer (S4); bridging is not visible until S4.
Acceptance: new unit tests above pass; `cargo test --lib pine::check` passes; a script with
`plot(close, trackprice=true, linestyle=plot.linestyle_dashed)` compiles with no PINE700x warning
(test in `ignored_features` tests or `src/pine/tests/language.rs`).
Commit: `Pine: plot linestyle, trackprice and breaks; hline linewidth`.

### S4. Renderer: bridging, dashes, area top line, price line, hline width
Hard part: bridging in `draw_line_plot` without breaking colour runs, steps and diamonds: with
`breaks == false`, `point(j + 1) == None` no longer ends a run; the run continues to the next bar
with a value (`next_known(j)`), the joining segment ends on that bar and takes its colour; a run
still ends where the colour changes. A stepped bridge goes horizontal to the next value's x, then
vertical (as a step). Diamonds mark value changes only, as today.
Files (3):
- `src/ui/pine/chart_render/mod.rs`:
  - `draw_line_plot`: bridging as above; stroke with `dash_pattern(output.line_style)`.
  - `draw_area`: with `breaks == false` join `a` (last known) to `b` (next known) across `na`; then
    stroke the top edge as a line (width `line_width`, dash `line_style`, colour per segment end) over
    the fill.
  - New `draw_price_lines(&self, painter)` called from `draw_plots` after the plots: for each plot
    with `track_price` and `display & DISPLAY_PANE`, the last bar's value (`output.values.last()`,
    `Some`) -> a full-width line at that y, 1 px, `dash_pattern(LineStyle::Dotted)`, colour
    `colors.last()` or `color`; skipped when the colour is invisible.
  - `draw_horizontal_lines`: `Stroke::new(line.width as f32, ..)`.
  - Tests: `a_gap_splits_a_line_plot_into_two_segments` (`:1650`) sets `breaks: true`; new
    `a_plain_line_joins_across_a_gap`, `a_stepline_with_breaks_keeps_its_gap`,
    `an_area_joins_across_a_gap_and_draws_its_top_line`, `a_dashed_plot_paints_dash_segments`,
    `the_price_line_sits_at_the_last_value`, `no_price_line_when_the_last_value_is_na`,
    `an_hline_draws_at_its_width` (count shapes as the existing tests do).
- `src/ui/pine/chart_render/plot_hit.rs`: a plain-style line's hit test follows the bridging
  segment (test `a_click_on_a_bridged_segment_hits_the_plot`).
- `changes/pine-plot-gaps.md` (new, only if Q1 = A; text in "Changelog").
Acceptance: tests above pass; existing `every_plot_style_paints_something`,
`a_colour_change_ends_a_line_run_and_a_clear_colour_hides_it`,
`the_diamond_step_line_marks_each_change_of_value` pass unchanged. Gallery: extend the chart-render
gallery (grep `#[ignore` in `chart_render/mod.rs`; if none, add `gallery_of_plot_styles` writing
`plot-styles-{dark,light}.png`: 11 kinds x a series with two `na` gaps, a dashed and a dotted line,
a price line). Look: plain kinds join, `*br` kinds gap, area has a top line.
Commit: `Chart: Pine plots join gaps unless with breaks; dashes, area line, price line`.

### S5. Style overrides: type, line style, price line, hline width
Hard part: `apply()` must turn the effective `PlotKind` into `(style, breaks)` on the output and keep
width/line-style overrides in force even when the current kind hides their controls.
Files (5):
- `src/pine/outputs/style_overrides.rs`:
  - `StyleAttribute` gains `LineStyle` ("linestyle"), `PlotType` ("plotstyle"), `PriceLine`
    ("priceline").
  - Getters `line_style(kind, id) -> Option<LineStyle>` (`solid|dashed|dotted`),
    `plot_kind(id) -> Option<PlotKind>` (`PlotKind::from_raw`), `price_line(id) -> Option<bool>`.
  - `apply()`: plots get `style`/`breaks` from `plot_kind`, `line_style`, `track_price`; hlines get
    `width` and `style`.
  - `StyleRow` gains `default_kind: Option<PlotKind>` (plots only), `default_line_style:
    Option<LineStyle>` (plots and hlines), `default_price_line: Option<bool>` (plots only);
    `default_width` becomes `Some(line_width)` for every plot (the UI decides visibility from the
    effective kind via `PlotKind::has_width`) and `Some(line.width)` for hlines. `width_styles` goes.
  - Helpers for the UI, pure: `row_kind(&self, row) -> Option<PlotKind>` (override or default),
    `row_width`, `row_line_style`, `row_price_line`.
  - Tests: `apply_sets_kind_breaks_line_style_and_price_line`,
    `an_hline_takes_width_and_line_style`, `unknown_values_are_ignored` (`plotstyle = "zigzag"`
    leaves the output as is), `older_maps_without_new_keys_apply_as_before`,
    `style_rows_give_every_plot_its_width_and_kind`.
- `src/pine/outputs/plot_kind.rs` (from S7; add the `LineStyle` raw helpers `line_style_raw` /
  `line_style_from_raw` here if S7 did not).
- `StyleRow` gets `#[derive(Default)]` (`StyleKind` default `Plot`); its test literals take
  `..Default::default()`: `src/ui/pine/style_view.rs` (`:234`), `src/ui/pine/settings_dialog.rs`
  (test `row()`), `src/host/mcp/tests/pine.rs` (grep `StyleRow {`).
Acceptance: tests above; `cargo test --lib pine` passes.
Commit: `Pine style overrides: plot type, line style, price line, hline width`.

### S6. `kit::stroke_well`: the colour popup with Thickness and Line style
Hard part: one popup holding the colour picker and the footer, where a chip click keeps it open
and the swatch reflects every change at once.
Files (4):
- `src/ui/kit/color_picker/stroke.rs` (new):
  `pub struct Stroke { pub color: Option<Color32>, pub width: Option<f32>, pub dash: Option<LineDash> }`
  (`None` = that part is not offered: no colour grid / no Thickness row / no Line style row);
  `pub enum StrokeEdit { Color(Color32), Width(f32), Dash(LineDash) }`;
  `pub fn stroke_well(ui, size: Vec2, name: &str, stroke: &Stroke, alpha: Alpha) -> Vec<StrokeEdit>`.
  Swatch: `kit::paint_well`-style chip (radius 6, hairline `theme::ink(40)`, hover `ink(60)`), line
  sample centred, inset 10 px, colour or `text_secondary` when `color` is None, width
  `min(width, 4)`, dash via `LineDash`'s pattern (`[6,4]` dashed, `[1,3]` dotted). Popup:
  `egui::Popup::from_toggle_button_response(..).frame(menu_frame().inner_margin(12))`; if `color`:
  `color_picker::show`; then (if any footer row) a hairline and:
  "Thickness" caption (`size::CAPTION`, `text_secondary`) + chips `[1,2,3,4]` (+ D4's fifth chip),
  each 36 x 24 with a horizontal bar of that height (1..4 px; the fifth chip shows its number);
  "Line style" caption + 3 chips (solid/dashed/dotted samples). Selected chip: `theme::ink(30)` fill,
  `text_primary` sample; others `text_secondary`. Tooltips "Thickness 2", "Dashed".
  `LineDash` from `crate::model::chart::kind::LineDash` (ui may use model).
- `src/ui/kit/color_picker/mod.rs`: `mod stroke; pub use stroke::{Stroke, StrokeEdit, stroke_well};`.
- `src/ui/kit/mod.rs`: re-export `stroke_well`, `Stroke as StrokeLook`, `StrokeEdit` (the name
  `Stroke` clashes with egui's; export as `StrokeLook`).
- `src/ui/kit/color_picker/tests.rs`: frame tests: opening shows the footer; clicking chip 3 returns
  `[Width(3.0)]` and the popup stays open; a width of 6 shows a fifth chip labelled "6" selected;
  `color: None` shows no colour grid; `dash: None` shows no Line style row. Gallery
  `gallery_of_the_stroke_well` writes `stroke-well-{dark,light}.png` (popup open, width 2, dashed;
  and a footer-only popup).
Acceptance: tests pass; the picture matches TradingView's colour popup order (colours, then
Thickness, then Line style); no blue anywhere; the popup is as wide as the picker (no wider).
Commit: `Kit: a colour well whose popup also sets thickness and line style`.

### S7. `PlotKind` and the plot-type menu
Hard part: a `kit::fitted_menu` whose first row is a switch ("Price line") that toggles without
closing the menu, followed by 11 rows with painted glyphs, sized to the longest row.
Files (4):
- `src/pine/outputs/plot_kind.rs` (new, pure): `pub enum PlotKind { Line, LineBr, Stepline,
  SteplineBr, SteplineDiamond, Histogram, Cross, Area, AreaBr, Columns, Circles }` in menu order;
  `ALL`; `label()` ("Line", "Line with breaks", "Step line", "Step line with breaks", "Step line with
  diamonds", "Histogram", "Cross", "Area", "Area with breaks", "Columns", "Circles"); `raw()` /
  `from_raw()` (the suffixes listed under "Storage"); `of(PlotStyle, bool)`, `parts()`,
  `has_width()`, `has_line_style()` per the table in "Pine semantics notes". Tests: round trips for
  all 11; `of(parts(k)) == k`; the table.
- `src/pine/outputs/mod.rs`: `pub mod plot_kind;`.
- `src/ui/pine/plot_type_menu.rs` (new): `pub enum PlotTypeEdit { Kind(PlotKind), PriceLine(bool) }`;
  `pub fn button(ui, id: Id, name: &str, kind: PlotKind, price_line: bool) -> Option<PlotTypeEdit>`:
  a 28 x 28 chip (same chip look as the stroke well) painting `glyph(kind)`; a click opens
  `kit::fitted_menu_rows` (`src/ui/kit/menu/fit.rs:95`) with rows "Price line" + the 11 labels; if
  the fit measures text only, give the "Price line" row a shortcut-hint slot as wide as the switch so
  the switch fits (read `fit.rs` first). Body: "Price line" left, `kit::switch` right (toggle keeps
  the menu open), `kit::menu_separator`, then 11 `kit::menu_row(MenuRow { glyph: Some(..), current:
  kind == k, .. })`; a pick closes the menu (`ui.close()`). `pub fn glyph(painter, rect, kind, ink)`
  paints 16 px glyphs after `images\7.png`: wave; wave with a gap; step; step with a gap; step with
  a diamond; six thin bars; three small crosses; area outline; area with a gap; three columns; three
  circles (1.2 px strokes in `ink`).
  Tests: a click opens the menu with no edit; "Step line" returns `Kind(Stepline)` and closes; the
  switch returns `PriceLine(true)` and stays open; the width check against
  `kit::menu_width_for_rows` (as `menu_widths_fit_their_rows` in `watchlist/sidebar/tests.rs`);
  `every_kind_has_a_glyph_that_paints` (as `ui/chart/type_menu.rs:395`). Gallery
  `gallery_of_the_plot_type_menu` -> `plot-type-menu-{dark,light}.png`; compare with `images\7.png`.
- `src/ui/pine/mod.rs`: `pub mod plot_type_menu;`.
Must NOT: add icons to `src/ui/icons.rs`; mark the current row in blue (use `MenuRow::current`).
Commit: `Pine: plot kinds and TradingView's plot-type menu`.

### S8. Style tab rows: stroke well + type button; the Style tab always present
Hard part: turning each control's edit into the next override map with "equal to the script's
default -> remove the key" for kind, width, line style, price line and colour, through one shared
function that the Inputs tab reuses (S10).
Files (4):
- `src/ui/pine/style_controls.rs` (new): `pub enum ColorSource { Row, Input(u32) }`;
  `pub struct ControlsEdit { pub style: Option<HashMap<String,String>>, pub input_color: Option<Color32> }`;
  `pub fn controls(ui, row: &StyleRow, style: &StyleOverrides, raw: &HashMap<String,String>,
  color: ColorSource, id: Id) -> ControlsEdit`. Paints, right to left in the caller's slot: the
  plot-type button (plot rows only; `style.row_kind(row)`, `row_price_line`), then the stroke well
  with `StrokeLook { color: (row has a colour or ColorSource::Input).then(..), width:
  kind.has_width().then(row_width), dash: kind.has_line_style().then(row_line_style) }` (hlines:
  width and dash always, no type button). `StrokeEdit::Width/Dash` and `PlotTypeEdit` ->
  `StyleOverrides::setting(.., attr, (value != default).then(..))` (width stored as an integer string
  for 1-4); `StrokeEdit::Color` -> the `Color` attribute for `ColorSource::Row`, `input_color` for
  `ColorSource::Input`.
- `src/ui/pine/style_view.rs`: rows per D6 using `style_controls::controls` for plot and hline rows
  and the plain `kit::color_well` for the other kinds (behaviour unchanged); remove `WIDTHS`, the
  stepper and `WIDTH_COLUMN`; neutral swatch per D5; footnote per D5; `show` with empty `rows` paints
  D7's note. Tests: update `the_page_draws_rows_with_and_without_overrides`; add
  `picking_step_line_stores_plotstyle`, `picking_the_default_kind_removes_the_key`,
  `a_per_bar_plot_offers_thickness_without_colours`, `an_hline_row_has_no_type_button`,
  `the_empty_page_explains_why`.
- `src/ui/pine/settings_dialog.rs`: `tabs()` per D7; `open()` starts on `tabs()[0]`; drop the "no
  inputs or style options" label. Tests: `a_script_without_rows_still_has_a_style_tab`,
  `a_script_without_inputs_opens_on_style`, `clicking_the_type_button_opens_the_menu`. Gallery
  `gallery_of_the_indicator_dialog`: hand-built rows for a Line plot, a Circles plot, a per-bar plot,
  an hline and a fill, so `dialog-style-{dark,light}.png` compares with `images\6.png`; add
  `dialog-style-empty`.
- `src/ui/pine/mod.rs`: `mod style_controls;`.
Acceptance: tests above; pictures: every plot/hline swatch shows a line sample, the type button
sits right of it with the right glyph, hlines have no type button, the empty page shows the note.
Commit: `Indicator settings: style beside each colour on the Style tab`.

### S9. Which plots an `input.color` colours (pure)
Hard part: the leaf analysis (ternaries, `color.new`, `na`, colour constants) for an input declared
at the top level and never reassigned, with ids that match the running session's.
Files (2):
- `src/pine/inputs/color_links.rs` (new): `pub struct ColorLink { pub input: String, pub kind:
  StyleKind, pub output_id: usize }`; `pub fn color_links(statements: &[Statement], schema:
  &InputSchema) -> Vec<ColorLink>`. Colour inputs = schema inputs whose `default_value` is
  `InputValue::Color(_)`, minus `traversal::assigned_names(statements)`. Walk the top-level
  statements (`Statement::Expression(Call)`, `Statement::Declaration { value: Call }`; Pine allows
  plots only at the top level) for calls named `plot` (kind `Plot`) and `hline` (kind `Hline`). The
  colour argument is the one named `color`, else the 3rd positional. Leaves: `Ternary` -> both
  branches; `Call` named `color.new` -> its first argument; `Identifier(name)` -> a link leaf when
  `name` is a colour input; `na`, `Literal(Color)` and `color.*` constants (check how the parser
  represents `color.red`: `Identifier("color.red")` or `Member`; use `compiler::is_named_constant`)
  are neutral; anything else -> no link for this call. One `ColorLink` per distinct input leaf;
  output id = the call's `site`.
- `src/pine/inputs/mod.rs`: `pub mod color_links;`.
Tests (in the new file): `color = up`; positional `plot(x, "t", up)`; `c ? up : na`; `c ? up : dn`
(two links); `color.new(up, 50)`; nested ternary; reassigned `up := ..` -> none; `f(up)` -> none;
`close > open ? up : color.red` -> `up`; an hline link; `ids_match_the_running_script`: compile and
run with `crate::pine::tests::bench::run_script` (`src/pine/tests/bench.rs:126`, read its signature)
and assert every link's `output_id` belongs to a `style_rows(output)` row of the same kind.
Acceptance: tests above; no egui import (`layout_tests.rs` passes).
Commit: `Pine inputs: which plots a colour input colours`.

### S10. Inputs tab: a linked colour input gets the footer and the type button
Hard part: one control emitting an input edit (the colour) and a style edit (footer, type, and D8's
colour-override removal) in the same frame, both reaching the live preview and Cancel/OK.
Files (3):
- `src/ui/pine/settings_dialog.rs`: `open()` keeps `links = color_links(&program.statements,
  &program.input_schema)` filtered to ids present in `rows` (R3). `Tab::Inputs` calls
  `inputs_form::show(ui, &schema, &inputs, &Linked { rows: &self.rows, links: &links, style: &style })`
  and applies both outputs: input edits as today (`inputs_edited`), a style map as on the Style tab
  (`style_edited`). Tests: `a_linked_colour_input_edits_its_plots_style` (pick thickness 3 in the
  input's popup -> `plot.<site>.width = "3"`, no input edit);
  `picking_a_linked_colour_clears_the_plots_colour_override` (D8).
- `src/ui/pine/inputs_form.rs`: `pub struct Linked<'a> { pub rows: &'a [StyleRow], pub links: &'a
  [ColorLink], pub style: &'a HashMap<String,String> }`; `show(..) -> FormEdits { inputs:
  Vec<InputEdit>, style: Option<HashMap<String,String>> }`. In the single-input row and in inline
  lines, an `InputValue::Color` input with links renders `style_controls::controls(ui,
  first_linked_row, .., ColorSource::Input(value), id)` instead of `control(..)`. A style edit is
  applied to every linked row of that input (apply the same attribute change to each row's key,
  starting from the previous map). `input_color` -> `InputEdit::Set(id, InputValue::Color(rgba))`
  and the style map loses `color` on the linked rows (D8). Unlinked colour inputs keep
  `control(..)`. Existing tests pass `Linked` with empty slices; add
  `an_unlinked_colour_input_keeps_a_plain_swatch`. Gallery `gallery_of_the_inputs_form` adds a linked
  colour input: `inputs-form-{dark,light}.png` shows its swatch with a line sample and the type
  button on its line; unlinked ones stay plain.
- `src/ui/pine/style_controls.rs`: a compact size for inline lines (swatch 44 x 24, type button 24),
  if S8 did not expose sizes.
QA scenarios (frame tests in `settings_dialog.rs`, plus F3 in the app):
- Happy: `up = input.color(color.green, "Up")` + `plot(close, color = close > open ? up : na)`:
  the Up swatch has the footer and the type button; picking "Step line" sets
  `plot.<site>.plotstyle = "stepline"` in the preview; Cancel restores the original map.
- Failure: `c = input.color(color.red, "C")`, `c := color.blue`, `plot(close, color = c)`: plain
  swatch, no type button (reassigned).
Commit: `Indicator settings: style beside colour inputs that colour a plot`.

### S11. Drawings: one stroke well per line (Line, Border, Middle line, Fib trend line)
Hard part: drawing widths are `f32` up to 60; the footer must keep a non-chip width (D4) and write
`f32` back, and the merged rows must keep the existing conditions (`fib_trend`, `labels_follow`,
`boxed`).
Files (3):
- `src/ui/drawing/properties/rows.rs`: `stroke_card(ui, title, color: &mut Rgba, width: Option<&mut
  f32>, dash: Option<&mut LineDash>)` (a `kit::prop_row` with `kit::stroke_well`, size 56 x 28) and
  `stroke_check_row(ui, title, color_title, enabled, color, width, dash)` (check + stroke well on one
  line, as `color_check_row`). `color_dash_card` stays until S13 (S12 still calls it until it moves).
- `src/ui/drawing/properties/style.rs`: when `caps` has COLOR and WIDTH (and DASH), the three rows
  `:74-107` become one row `stroke_card(ui, "Line", ..)` (title stays "Median" for pitchforks per
  `variant`; COLOR alone keeps `color_card`); Border (`:138-161`) becomes `stroke_check_row(ui,
  "Border", ..)` with width and dash; Middle line (`:185-196`) becomes `stroke_check_row` with width
  and dash. Keep `labels_follow` and the text-colour sync lines.
- `src/ui/drawing/properties/fib_pages.rs` (`:96-118`): the trend line's well + dash picker become
  one `kit::stroke_well` with width (`style.stroke.width`) and dash.
Must NOT: touch `levels.rs` (its Thickness/Line style rows have no colour) or the floating toolbar.
Acceptance: existing drawing property tests pass (grep `#[test]` in `src/ui/drawing/properties/`);
new test in `rows.rs` or the properties tests: a trend line's popup chip 3 sets `stroke.width = 3.0`;
a width of 8 shows the fifth chip and stays 8 until another chip is picked. Gallery: the existing
drawing dialog gallery (grep `gallery_` in `src/ui/drawing/properties/`) for Trend line, Rectangle
and Fib retracement in both themes; compare with the earlier screenshots 3 and 4 of
`docs/plans/tv-settings-dialogs.md`.
Commit: `Drawing settings: thickness and line style in the colour popup`.

### S12. Volume profiles: a Style tab (TradingView layout)
Hard part: moving the look controls to a new page without losing `extend_right` (fixed range only,
stays on Inputs) and putting Inputs before Style for profiles only.
Files (5):
- `src/model/forecast/style.rs`: `ProfileOptions` gains `poc_width: f32` (1.5) and
  `value_area_width: f32` (1.0), covered by the struct's `#[serde(default)]`; test
  `old_profile_json_loads_with_default_widths` (a JSON without the fields).
- `src/ui/drawing/layer/volume_shapes.rs` (`:259-276`): use `options.poc_width` and
  `options.value_area_width` instead of `1.5` / `1.0`.
- `src/ui/drawing/properties/mod.rs`: `has_style_page` includes `Caps::PROFILE`; `tabs()` pushes
  Inputs before Style when `caps.has(Caps::PROFILE)` (D9). Test `a_profile_has_inputs_then_style`.
- `src/ui/drawing/properties/style.rs`: `style_page` starts with `if caps.has(Caps::PROFILE) {
  self.profile_style(ui); return; }`.
- `src/ui/drawing/properties/forecast_pages.rs`: `profile_inputs` keeps the Rows section (layout, row
  size, volume, value area volume) and "Extend right" (fixed only), as TradingView's Inputs. New
  `pub(super) fn profile_style(&mut self, ui)`: section "Volume profile": Width (%), Placement, Up
  volume and Down volume colours (`color_card`); section "Point of control": `stroke_check_row(ui,
  "Point of control", .., &mut options.poc, &mut options.poc_color, Some(&mut options.poc_width),
  Some(&mut options.poc_dash))` and the "Extend POC right" check; section "Value area":
  `stroke_check_row` for "Value area high and low" with `value_area_width`/`value_area_dash`.
  `color_dash_card` loses its last callers here; S13 deletes it.
Acceptance: test above; `cargo test --lib drawing` passes; `src/mcp/chart/data.rs:436-437` still
sets dashes (unchanged); gallery of the drawing dialog for a fixed range profile: Inputs then Style
tabs, pictures `frvp-inputs`, `frvp-style` (both themes), compared with screenshot 2 of
`docs/plans/tv-settings-dialogs.md`.
Commit: `Volume profile settings: a Style tab as on TradingView`.

### S13. Docs, changelog, leftovers
Hard part: none.
Files (<= 5): `changes/tv-settings-dialogs.md` (line below), `docs/agent-guides/pine.md` (style
override keys, "default is not stored", `PlotKind`, links of colour inputs: one paragraph near the
Pine settings dialog text added in `c55cde9f`), `docs/forecast-tools.md` (profile Style tab),
`docs/agent-guides/ui-style.md` (one row in the kit table: `stroke_well` beside `color_well`),
`src/ui/drawing/properties/rows.rs` (delete `color_dash_card` if unused).
Acceptance: `grep -rn color_dash_card src` empty or still used; docs read correctly;
`tools/release.sh <next> --dry-run` shows the new lines (dry run only, never a real release).
Commit: `Docs: style beside the colour`.

## Final Verification Wave

- F1. Plan compliance: every gap G1-G11 maps to merged code; the Must NOT list holds
  (`git diff main --stat` lists nothing under `src/pine_studio/`, `src/ui/chart/settings/`,
  `src/ui/drawing/layer/menu.rs`, `Cargo.toml`, `Cargo.lock`).
- F2. Code quality (fresh-eyes subagent): naming, dead code, no `unwrap` on user data, `src/pine/`
  free of egui (`layout_tests.rs`), no file pushed past ~900 lines.
- F3. Real QA (`cargo run`): add "Moving Average Exponential" and S10's two scripts; open settings:
  Style tab and Inputs tab, both popups; set Step line with breaks, dashed, thickness 3, Price line
  on; OK; one Undo restores all; restart the app and the look persists. A script with only
  `line.new` shows the Style tab note. FRVP: Inputs then Style; POC thickness 3 draws 3 px. A
  picture of each step.
- F4. Scope fidelity: nothing beyond the gap table; changelog lines match what shipped.
- Present the results to the owner and wait for an explicit "okay".

## Commit strategy

One commit per slice with the message given in the slice, ending with the session's attribution
line. No push, no tag, no release.

## Changelog

- `changes/tv-settings-dialogs.md` is unreleased and this is part of the same change: add one line
  after "new: Indicator settings show your changes on the chart as you make them; ...":
  `new: An indicator line's thickness, line style (solid, dashed or dotted), plot type and price line sit right beside its colour, on the Style tab and next to the colour inputs that colour it.`
  No other line changes.
- New fragment `changes/pine-plot-gaps.md` (a separate change: Pine drawing semantics, visible on
  existing charts):
  `fixed: Indicator lines and areas join across empty bars as on TradingView; the "with breaks" styles keep the gaps.` (only if Q1 = A)
  `fixed: Pine plots now draw trackprice, linestyle and an hline's linewidth instead of ignoring them.`
- Profile Style tab, the empty Style note and the area top line get no line (part of the dialog
  change / small polish).
- Release type when asked: Pine runtime semantics change -> MINOR as a release candidate first
  (AGENTS.md table).

## Open questions (max 3)

**Owner answered 2026-11-28: 1 A, 2 A, 3 A.** Build as recommended.

1. **Join `na` gaps for `plot.style_line`/`stepline`/`area` as TradingView does?**
   A (recommended): yes; the `*br` styles keep gaps. Charts match TradingView; scripts that hide
   pieces with `plot(cond ? x : na)` and the default style show joining lines, exactly as on
   TradingView. B: keep breaking for all styles (today's look); "with breaks" and plain then look the
   same though the menu lists both. B drops S4's bridging part and line 1 of
   `changes/pine-plot-gaps.md`.
2. **Drawings: replace the separate Thickness and Line style rows with the swatch popup?**
   A (recommended, S11 as written): one "Line" row as TradingView; widths 5-60 stay drawn (D4's fifth
   chip) but the dialog can only set 1-4. B: keep the old rows and add the popup footer too (two
   places for the same value; any width 1-60 stays settable).
3. **Plots coloured bar by bar (`color = close > open ? up : dn`): what sits in the colour slot?**
   A (recommended, D5): a neutral swatch whose popup has only Thickness and Line style. B: no swatch;
   the plot-type menu gains Thickness and Line style rows for such plots (two menus to learn).

## Risks

- R1 (Q1): joining gaps changes many community scripts' look; tests that count segments change by
  design (`a_gap_splits_a_line_plot_into_two_segments` gets `breaks: true`; new tests cover joining).
  Corpus tests (`--features corpus`) must still pass; they check diagnostics, not pixels (verify).
- R2: plot hit-testing (`chart_render/plot_hit.rs`) must follow joined segments or a click on one
  misses; S4 covers it.
- R3: link ids rely on the dialog's compile numbering call sites as the running session does (same
  source, same parser). S9 tests it end to end. If they ever differ, S10 shows a plain swatch (links
  are filtered to ids present in `rows`): never a wrong plot restyled.
- R4: chip clicks inside the popup must not close it (`Popup::from_toggle_button_response` closes on
  outside clicks); S6 tests it.
- R5: live preview: input edits settle after 400 ms (`INPUT_SETTLE_MS`), style edits at once; a linked
  swatch's colour pick reaches the chart 400 ms after the D8 override removal. Same as any input
  today; acceptable.
- R6: `Default` for `PlotOutput` lets new code forget a field; the real constructor in
  `visuals.rs::plot` stays explicit (S2 acceptance greps it).
- R7: an older app version on another Mac ignores the new keys and draws the old look; nothing is
  lost; sync of `style_overrides` is unchanged.
- R8: `kit::fitted_menu` may measure labels only, not the switch; S7 reads `fit.rs` first and uses
  the shortcut slot of `fitted_menu_rows` for the switch.

## Not done (by decision)

- G12 histogram width in px; `plot(join=)`; `show_last`; `editable=false` hiding rows.
- Pine Studio's inputs panel, chart settings sheets, the drawing floating toolbar.
- TradingView's separate line-style chip in the Style row (popup only, main session decision 1).
- Links for fill/background/bar-colour/shape colours (nothing to style beside them).

## NOT DONE (planner)

- Metis and Momus agents are not available in this harness: gap review done by the planner
  (Context > Review). Nothing else outstanding.

## Review notes (momus, 2026-11-28: PASS, 0 FAIL, 7 WARN) — builders must follow these
1. S7/D6: draw the plot-type glyph bare with a hover tint (no 28x28 chip tile; ui-style.md:16-17).
2. S6: selected chip uses `kit::segmented`'s selected plate or `theme::selected_tint`, not `theme::ink(30)`.
3. S1 and S7 both edit `src/pine/outputs/mod.rs`: run S7 after S1 lands.
4. S7: `PlotKind` derives `Clone, Copy, Debug, Eq, PartialEq` (`StyleRow` derives `Eq`).
5. S12/R7: add the new widths to `ProfileOptions`'s hand-written `impl Default` (model/forecast/style.rs:310); note that an older app re-saving a profile drops `poc_width`/`value_area_width`.
6. There are 20 `color_well(` call sites (not 26); recount D1's `matches!` sites before relying on the number.
7. (builder 2, done) Pine v6 documents `linestyle` for the line styles only (line, stepline, linebr); we also apply it to an area's top line. The price line is drawn dotted, 1 px. No picture/gallery was taken in S4.
   Original note: S3: check the Pine v6 reference for `plot(linestyle=)` on area/areabr and the price line's dash look; S4 compares a picture.
