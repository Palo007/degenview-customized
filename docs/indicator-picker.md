# Indicator picker, catalog and bundled indicators

How a chart gets an indicator: the picker modal, the one catalog every add-indicator surface draws
from, the Pine indicators that ship inside the app, and the rules for adding one.

## The picker

The toolbar's **Indicators** pill (left of the timeframe selector, `ToolbarAction::OpenIndicators`)
opens `ui::chart::indicator_picker`, a modal owned by `ChartWorkspace::indicator_picker` and shown beside
the symbol picker. It adds to the **focused** chart (`ChartWorkspace::indicator_target` names it;
a portfolio card is not a target) through `apply_indicator_action`, so undo is one step.

- **Sidebar**: Yours (Favorites, My scripts, Open Pine Studio), Built-in
  (Overlays, Separate pane), Library (Discover, All indicators), Families. Counts sit on the right.
  Searching lists matches across every section (`sections::search_blocks`) and ignores the sidebar.
  Discover is a fixed "Popular" row and the rest in a seeded order (the Shuffle button bumps the
  seed, so a shuffle is repeatable and needs no random source). `sections` is pure and tested.
- **Cards** show a generated chart (`preview.rs`): fixed synthetic bars, natives computed on the spot,
  each bundled script run once in the background on first open (`host::pine::batch`, on the work
  queue) and cached; a saved script, or one whose run failed, gets a glyph. Never run a script on
  the UI thread.
- **Detail panel** (dropped below 900pt of window): preview, description, author and license, a
  neutral "Add to chart" (never the accent colour), Favorite. A native indicator already on the
  chart offers "Remove from chart"; a script or bundled one "Add another copy".
- **Keys**: ↑/↓ move a row, ←/→ a card (left to the search field while it holds text), Return adds
  and closes, Shift-Return adds and stays open, F stars the selected one (only when the search
  field is not focused), Esc or the Done button (bottom right) closes. Return never removes. The keys are taken before the search
  field is drawn (`read_keys`), like the chart-type menu's.
- **Availability** (`availability`): no focused market chart, or a chart that takes no indicators (a
  prediction market or a CoinMarketCap gauge, `DataSource::takes_indicators`), is blocked with the
  reason shown; blocked entries are dimmed and Return does nothing. The toolbar's Indicators button
  is disabled on such a chart too.
- **Favorites** are `native:ema` / `bundled:macd` / `script:<id>` strings in the
  `indicatorPicker.favorites` setting (portable, last writer wins, see `sync::record::policy`); a key this
  build no longer knows is dropped on load. Not verified against real CloudKit.

Pictures: `DEGENVIEW_GALLERY_DIR=<dir> cargo test --lib indicator_picker::tests::gallery -- --ignored`
(a minute or two: it gives the preview worker time to finish).

## The catalog

`model::indicators::catalog` is pure data and search. A `CatalogEntry` is one row: a native built-in
(`BuiltIn`), a bundled Pine indicator (`model::pine::bundled`) or a saved script. Its `EntryKey`
(`Native`, `Bundled`, `Script`) is the stable identity that tells one row from another;
`EntryKey::stored`/`parse` is the text the favorites keep.

`search` is case-insensitive and ignores surrounding spaces. A title that starts with the query comes
first, then a title or alias that contains it, each group in catalog order. Surfaces that group rows
into sections (the picker's sections) partition stably afterwards, so the rank survives inside a
section.

The chart header's "+" menu (`ui::add_indicator_menu`) is gone: the toolbar's Indicators button opens
the picker for the focused chart, and nothing else adds an indicator from a card. The picker lists the
native built-ins not yet applied, the bundled indicators and the saved scripts; a chart that takes
none (prediction market, gauge) lists the saved scripts' place empty and blocks every row. A bundled row's tooltip is its family and summary, and it shows "On chart"
when the chart already has an instance (a bundled indicator can be added again). A pick is an
`Action` (`Add`, `AddScript`, `AddBundled`) that `ChartWorkspace::apply_indicator_action` applies as
one undo step; it refuses every add on a chart that takes no indicators (taking one off is still
allowed), so any surface can call it, as the MCP tools and Pine Studio's "Add to Chart" do through
`apply_indicator`, `insert_script` and `add_script_on_focused`. Replacing a chart's market with one
that takes none removes its indicators and scripts in the same undo step as the replacement, and a layout
saved before this rule drops them when it opens.

Families (`Family`: Trend, Momentum, Volatility, Volume & Flow, Structure) are what an indicator
measures. Every family must have at least one entry (a test checks it). Natives get their family,
summary and aliases in `CatalogEntry::native`.

**Placement is a promise.** A native built-in is drawn by the chart inside the price plot (volume as a
band under the candles, the others over the candles) and never has a pane of its own: anything that
needs a pane and a scale of its own is a bundled Pine indicator. Volume is the one native the
catalog still lists under "Separate pane", for want of a third placement for a band. RSI was a native one drawn as a band
of the price plot while the catalog called it "Separate pane"; it is now the bundled `rsi`. The
favorite `native:rsi` that was stored then is read as `bundled:rsi` (`EntryKey::parse`), and a layout
that kept RSI as the `show_rsi` flag of its built-in indicators gets the bundled RSI when the chart
opens (`Chart::adopt_legacy_rsi`, hidden if its eye was off); the flag is still written, always
false, so an older build can read the row. A test draws every bundled indicator and checks that its
pane count matches its `overlay` flag.

## Bundled indicators

`model/pine/bundled/mod.rs` lists 21 Pine indicators, each a `.pine` file in `model/pine/bundled/`
included with `include_str!`. They are not the demo scripts (`pine_studio::library::demo`, which are copied
once into the user's library and then belong to the user): a bundled indicator is always available
and is never written to the Scripts folder.

Adding one to a chart makes an ordinary Pine instance (own pane or overlay, inputs, styles,
visibility, undo, persistence, the MCP Pine tools). Its script id is `builtin:<id>`
(`indicators::script_id`). The instance stores the source it was added with, like every script, so
a later release that changes a bundled script does not change charts that already have it.

Rules for a bundled indicator:

- Original work written from the published definition of the study, under the app's license. Do not
  paste code from TradingView, a community script or another project. Vela (Apache-2.0) was read for
  names and default lengths only.
- It compiles with **zero diagnostics, warnings included**, and draws something on the test bars. Both
  are tests in `model::pine::bundled`; the overlay flag in the table must agree with the script's
  `indicator(overlay = ...)`.
- An `id` is stable for ever: favorites and instances on saved charts refer to it. Never rename or
  reuse one.
- If a `ta.*` it needs is missing from the engine, write it out in the script. Do not extend the
  engine for a bundled indicator.
- `author` and `license` are shown in the picker's detail panel. They exist so a differently
  licensed pack can sit beside these later.

## Not bundled: LuxAlgo's Library scripts

LuxAlgo publishes its Pine indicators under CC BY-NC-SA 4.0. That cannot go into a GPL-3.0-only
program (the license forbids added restrictions, and share-alike needs the same Creative Commons
license), their Terms of Service forbid crawling and storing site material without written
permission, and there is no bulk source API. LuxAlgo's license page asks to be emailed
(partners@luxalgo.com) about redistribution or embedding. Until that is settled none is included.

## Picking an indicator on the chart

A script's plots and the built-in lines and bars (Volume, RSI, EMA, Bollinger) can be picked on the
canvas, in the price pane and in script panes. The code is `ui/chart/card/indicator_pick.rs`; the
shapes come from the painters' own geometry (`PineLayer::plot_shapes` in
`ui/pine/chart_render/plot_hit.rs` for scripts, `ChartCard::builtin_targets` in `card/frame.rs`
for built-ins), so what is hit is what is seen. Only shapes the pointer is over, or that are
selected, are measured each frame.

- **Hover**: within 4 px of a line, or on a bar or the fill under an area, the plot gets a halo a
  little wider than it and the pointer becomes a hand. A drawing under the pointer wins (the drawing
  layer's hover is checked first), and nothing is picked under an armed drawing tool, the Eraser, a
  range pick, a held press or a dialog.
- **Click** selects it: the halo stays with small square handles along the line (bars get an outline)
  and its legend row is lit. Selecting clears the drawing selection and selecting a drawing clears
  this. A click elsewhere on the chart, a press outside the card, or Esc lets go.
- **Double click** opens the same settings the legend's row opens (`Action::ConfigureScript`,
  anchored at the pointer; Volume opens its own dialog, other built-ins the chart's indicator
  settings).
- **Delete or Backspace** removes the selected indicator through the legend's own actions
  (`Action::RemoveScript` / `Action::Remove`), so it is one undo step. Not while a text field or a
  dialog has the keyboard (`egui_wants_keyboard_input`, `DrawingFrame::keys_blocked`).
- Indicators the co-pilot added over MCP are ordinary instances, so all of this applies to them.

## Interactive inputs (confirm)

A script's `input.time` and `input.price` with `confirm = true` are interactive (TradingView's
meaning). Plain ones are not. `pine::inputs::pick` turns a compiled input schema into a plan; it
knows no UI.

- **Pick on add.** Adding a script from the indicator picker, a chart command or Pine Studio's Add to
  Chart does not add it at once when it has such inputs: the chart shows a note bar (the input's
  title, its tooltip, "1 of 3" and Cancel) and takes one click per step. A time input and a price
  input with the same non-empty `inline` form one point step (one click sets both); others are a
  step each, in declaration order. A time takes the clicked bar's open time (a click over blank
  space is ignored); a price takes the height clicked, at the chart's shown precision. Esc or Cancel
  adds nothing. The add is one undo step. The saved default is applied first and the picks override
  it. A confirm input that is not a time or a price opens the script's settings after the add. MCP
  adds, layouts, templates and undo never ask. The picker closes when a pick starts and the chart's
  window comes forward.
- **Handles.** A selected script shows its steps on the chart: a time tag and line, a price tag and
  line, or a point with both tags. Drag one: nothing reruns while dragging, the value commits on
  release as one undo step (`Action::SetScriptInputs`), and Esc puts it back. No handles while the
  script's settings are open, when the script is hidden on this timeframe, or while a pick runs.
  Pointer: resize arrows, Move on a point, Grabbing while dragged, Crosshair while picking.
- **Code.** `pine::inputs::pick` (plan), `ui/chart/card/script_inputs/` (note bar, clicks, handles),
  `workspace/pine/input_pick.rs` (begin and finish an add). Picks and handles always use the price
  chart, also for scripts in their own pane.

What TradingView does and what is our choice (unverified): only confirm inputs get handles; the
script reruns on release rather than while dragging; a point step is titled by its time input;
Cancel in the settings dialog opened after an add keeps the indicator; pane scripts pick on the
price chart; Pine Studio's own preview never asks.

## Volume's settings dialog

Volume is the one built-in with a TradingView-style dialog (`ui/chart/volume_dialog.rs`; the
workspace side, preview/Cancel/one undo step on OK, is `workspace/pine/volume.rs`). It opens from
the strip's gear and name, the chip's Settings… item, and a double click on its bars or average
(`Action::ConfigureVolume`). The settings are `VolumeSettings` in `IndicatorConfig.volume`:
Inputs (MA Length, Color based on previous close), Style (Growing and Falling colours, an unset one
follows the chart's up/down colour at the bars' translucency; the Volume MA line, off by default,
amber `VOLUME_MA_COLOR`, with thickness and line style; Values in status line) and Visibility (the
drawings' per-timeframe rows, applied through `IndicatorConfig::drawn_on(timeframe)`: use it, not
`drawn()`, wherever a timeframe is at hand). The average shows as "Vol MA" after "Vol" in the
header readout and the values tooltip. TradingView's Precision, Labels on price scale and Inputs in
status line are not offered: the volume band has no scale of its own. The footer's Defaults menu
has Reset settings (to the saved default, else the factory one), Save as default and Remove my
default; the default is the portable `volume.defaults` setting (`store/volume_default.rs`, last
writer wins in sync) and a Volume newly added to a chart (picker or MCP) starts from it, while one
already on a chart is left alone.
- The selection is view state on the card (`selected_indicator`), not saved. Not covered: the
  Trend flips markers (no line), and a pane's own forced overlay plots are hit as the script's.
- Tests: `card/indicator_pick_tests.rs` and `plot_hit.rs`.
