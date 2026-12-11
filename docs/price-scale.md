# Price scale modes

A chart reads its price axis in one of four modes, chosen per chart: **Regular**, **Percent**,
**Indexed to 100** and **Logarithmic**. They are mutually exclusive (`PriceScaleMode`, one enum, so
"percent and log" cannot be written) and replace the old Log on/off switch and its toolbar button.

The mode is chart/layout state, like the viewport: not part of `ChartAppearance`, so templates
neither carry nor reset it. It is saved with the chart in the session and in saved layouts, is part
of the layout fingerprint (changing it marks a layout unsaved and starts autosave), and syncs with
the layout record. Each chart has its own, in a tab, a window or a duplicate.

## What each mode means

| Mode | Axis reads | Equal... take equal heights |
|---|---|---|
| Regular | the price | price differences |
| Percent | `100 * (price - ref) / abs(ref)`, signed (`+10%`, `0%`, `-25%`) | price differences |
| Indexed to 100 | `100 + 100 * (price - ref) / abs(ref)` (`110`, `100`, `90`) | price differences |
| Logarithmic | the price | price ratios |

**Percent and Indexed are linear in the price.** They move no pixel: candles, wicks, indicators,
drawings, alerts and orders sit exactly where they do in Regular. Only what the axis says changes
(ticks, the tags on the axis, the crosshair pill). That is also why switching modes cannot change a
stored price: drawing anchors, alert levels, order and stop prices and Pine inputs stay real prices,
and a click on the axis or the plot (right-click menu, Add alert, order entry, a drag) goes through
`PriceScale::price`, which is the inverse of the map and never of what the axis prints. Percent and
Indexed never reach an order as `10` or `110`.

`abs(ref)` keeps the sign right for a negative reference (a spread, a PnL series).

## The reference price

The reference is the **close of the first bar the plot shows**: `bars[window.start].close` of the
series the chart draws (the constructed bars of Renko, Kagi and the other price-based types; the
replay-cut candles during a replay). It is resolved inside `ChartCard::view()`, the one function
every part of a frame asks for the scale, so the grid, the labels, the tags and the axis width
agree. Panning or zooming the time axis moves it, and the axis follows: `0%` is always the bar at
the left edge. The map does not move with it.

A reference that is not a finite non-zero price (no bars, a close of zero) is **unavailable**: the
axis reads prices, as Regular, and comes back by itself when there is a bar to measure from. Nothing
divides by zero and nothing falls back to an arbitrary price.

Sources: TradingView's support page for the Indexed scale says the first value on the chart is the
base set to 100 and later values are 100 plus their percentage change; the lightweight-charts
percentage and indexed modes are the same linear transforms of the first visible value.
**Inferred, not compared against a live TradingView chart:** that a first bar the plot's edge cuts
still counts as the first, and what the reference does through replay and older-history paging
(here it follows the first bar shown). A compared market ([chart overlays](chart-overlays.md)) is
rebased onto that same reference, so its line reads as its own percent change from its first visible
value on this axis; the prediction markets' outcome lines (`ChartCard::series`) simply share the main
series' reference.

## Axis ticks and labels

`PriceScale::axis_ticks` is the one list the grid lines and the labels come from (the grid and the
axis-width pass used to build it twice). In a relative mode the ticks are picked **in the value the
axis shows**, with the same steps as a price axis (`degenview_chart_core::price_axis`, TradingView's;
a change is read to two decimals), then mapped back to prices: `-10%`, `0%`, `+10%` are round, `0%` /
`100` lie exactly on the reference, and a grid line never sits away from its label. The round labels
are bold, as on any price axis. Logarithmic works its step out again after every label, as
TradingView does, so labels crowd toward the low prices.

Labels: Percent carries its sign and never reads `-0%` (zero is `0%`); places follow the tick step
(`+2.5%`) and a tag writes two (`+12.35%`); Indexed is a plain number; thousands are grouped. The
axis is as wide as the widest of the tick and tag labels, measured in the mode's own text.

On the axis column the **tags** read as the axis does: the last-price tag (its countdown row is a
time, never a price, and is not touched by the mode), the constructed-bar tag,
the crosshair pill and a drawing's price tag. **Everything else keeps real prices**: the header and
the OHLC legend, alert tags and paper order/position pills (trading semantics), Fibonacci and Gann labels, ruler,
arrow and price-label text, high/low markers, "Copy price", the order and alert entries, indicator
panes (they have a scale of their own that the mode never touches) and Pine labels.

## Script panes

A script pane (an indicator in its own pane: RSI, MACD, any `overlay=false` script) has a value
axis of its own that the mode above never touches. The range it draws is
`ui::pine::geometry::pane_value_range` over the bars in view (`PaneWindow`: the candles shown and the
`tail` of bars after them, so scrolling back reads the bars on screen), then the user's zoom
(`PaneZoom`, `model::chart::pane`: wheel or drag on the axis, double click to reset). The zoom is
saved: it is `pane_zoom` in the script's `PaneLayout` (beside collapsed and share; omitted when fitted),
so it follows the chart into the session and layouts, is written during a drag like the divider's height
and is no undo step. Reset view refits every pane. A compared
market on a scale of its own zooms the same way on its own axis (see [Chart overlays](chart-overlays.md)).

**Fit to visible data** (`PineInstance::pane_fit_visible`, per pane, default off, saved with the
chart's script instances and so with the session and saved layouts; old rows decode as off) chooses what the
fit takes in:

| | Takes in | Padding |
|---|---|---|
| Off (`PaneFit::Everything`) | plotted values, the baseline of histogram, column and area plots, drawings overlapping the bars in view, and every `hline` | 10% |
| On (`PaneFit::Visible`) | the plotted values (plots and `plotcandle` wicks) in view only | 5% |

With it on an RSI that stays between 30 and 50 in view fills the pane; its 30/70 level lines may fall
outside the pane, and a histogram's zero line too. A script with nothing plotted in view keeps the
"everything" fit so the pane is never empty. It follows scrolling and zooming each frame; there is no
cached range. The right-click menu of the pane (anywhere in it, axis included) has the checkable row
and **Reset scale**, which puts the zoom back on the fit (`Command::PaneFitVisible`,
`PaneResetScale`). Like the pane's collapsed state and height, the flag is not part of the layout
fingerprint (the fingerprint holds no script instance), so toggling it does not mark a layout
unsaved by itself; the session saves it.

## Logarithmic

Logarithmic keeps its existing behaviour (margins in log space, drag and zoom by ratio, regression
in logs; a retracement's and an extension's levels by the ratio of the prices when
their "levels based on log scale" switch is on). What is new is the rule for a price a logarithm cannot
take. If the visible range holds a price at or below zero (an oscillator crossing zero, a negative
series) the frame is **drawn linear**, consistently: the range, the ticks and the map all agree, no
price is clamped to a tiny positive one, and nothing is NaN. The mode stays Logarithmic, so the log
scale returns when the data allows; the button's tooltip and the row's tooltip say why it is
linear. A saved manual price range that a log scale cannot draw falls back to autoscale
(`PriceRange::is_valid`), as before.

Pasting drawings on a log chart keeps ratios (`DrawingClip::placed`); it refuses a non-positive
price, so in a view that is drawn linear for that reason the paste is refused with its usual
message. Unverified edge.

## Switching, panning, zooming

A switch changes only the map and the labels: no refetch, no Pine run, no change to the horizontal
position, the bars shown or the drawings. A **manual price range** (real prices) is kept when it is
valid for the new map, otherwise the chart autoscales (the precedent set by log scale before). Wheel,
drag and the price-axis drag edit `VerticalViewport` as before, in log space only while the frame is
logarithmic (`Navigation::logarithmic`).

## Inverted scale

Any mode can also be **inverted** (TradingView's "Invert scale", Alt+I): prices grow downward. It is
not a fifth mode: it is a flag beside the mode (`Chart::scale_inverted`, `ChartCard::set_scale_inverted`),
so it combines with Regular, Percent, Indexed and Logarithmic, and setting it never touches the mode.
It is one switch in `PriceScale` (`inverted`): `y()` and `price()` are each other's inverse as ever, so
the grid, drawings, alerts, orders, the crosshair and every click on the plot follow without a branch of
their own. What the map cannot do by itself, the code handles in these places:

* **Margins.** `ChartMargins` are screen distances: the "top" margin stays at the top of the plot, so
  the view swaps which end of the price range each one pads (`view::view_with`).
* **Navigation.** A drag's vertical delta is negated (`navigation/mod.rs`), so the chart follows the
  pointer.
* **Columns** hang from the top edge (the lowest price's edge); areas still fill to the bottom and a
  baseline's level is a share of the plot's height, both as TradingView does.
* **Pine.** `location.abovebar` / `belowbar` markers and labels stay on the same side of the *price*
  (so they swap sides on the screen); shape glyphs and label text are not mirrored
  (`PineLayer::inverted`, `off_candle`, `text_under`).
* **Drawings.** Every drawing stores prices and goes through the same map, so they follow with no branch of their own. What a tool *sizes from the screen* has to know which way is up in price: a new long or short position puts its target a tenth of the plot away toward the profit (`sized_position`), which is down the screen on an inverted scale. A glyph (arrow marks, pins) is not turned over.
* **Axis.** Tick labels read in the scale's own order, the corner menu and the price-axis menu carry an
  "Invert scale" row, and Settings ▸ Appearance has a switch.

`every_chart_type_draws_as_its_own_mirror_image_on_an_inverted_scale` draws each chart type both ways
and compares what is on the screen (columns, area and baseline excepted, for the reasons above);
`gallery_of_the_inverted_scale` writes PNGs of every type.

Verified against a live TradingView chart: the Alt+I shortcut and the menu entry, markers
following the price side, areas still filling to the bottom, columns hanging from the top and a
baseline's colours and level staying screen-based. **Not compared:** the exact margin behaviour with
a manual range and the look of every drawing tool (they use the same map).

Saved as `scale_inverted` in the chart's row, written only when set; part of the layout fingerprint
(`ChartConfig`). An older build drops the key when it re-saves a layout, so the chart opens upright
there (the same caveat as `scale_mode`).

## The corner button

A small button sits where the price axis meets the time axis (`ui::chart::scale_menu`): the cell right of
the plot and under it, centred, 20 pt (smaller in a tight cell, absent when the cell cannot hold it,
the chart has no plot, or the card is a script preview). It is drawn in the primary text ink instead of the muted one when the
mode is not Regular (a control, so no accent colour). It opens a menu in the shared kit style (`kit::menu_popup`, `menu_scope`,
`menu_row` with the check and shortcut slots): one row checked, Percent `⌥P` and Logarithmic `⌥L`
(`Alt+P` / `Alt+L` elsewhere) in the muted shortcut slot. A pick closes the menu, makes that chart
the focused one and goes to `ChartWorkspace::set_scale_mode`, as do the shortcuts and the price-axis
right-click menu (which lists the four modes in place of the old log toggle): one path, no state of
the menu's own.

The chart settings sheet's **Price axis** section (Appearance tab) has a **Scale** row with the same
four modes. It is not part of `ChartAppearance`, so a pick does not go through the appearance
write-back (which is what templates snapshot): it returns `ChartSettingsAction::SetScaleMode`, and
the workspace sets it through the same `set_scale_mode`. The row, the corner menu and the shortcuts
therefore always agree, and a template or "apply to all" never carries the mode.

While the corner menu is open it owns the keyboard (`ChartCard::body_inner`): the drawing layer is
told its keys are blocked, and `scale_menu::close_on_escape` spends Escape (egui's popup closes on
an Escape without taking it, so it would otherwise also end a draft, disarm a tool or deselect a
drawing behind the menu). `price_scale_tests` drives this through a real card with a tool armed and
a draft in progress. A time label that would hang over the plot's right edge waits for the chart to
move (as price labels do at the plot's top and bottom), so a label never runs into the corner.

Keyboard: nothing is highlighted on open; Down lands on the first row and Up on the last, the arrows
then wrap, Enter or Space picks the highlighted row, Escape or a click outside closes. The pointer
moves the highlight as it moves.

**Shortcuts** (`ui::shortcut`): TradingView's documentation lists Alt+P for percentage and Alt+L for
logarithmic scale, as toggles. Here a press of the active mode's shortcut goes back to Regular. They
act on the focused chart, and leave a focused text field alone (Option+letter types a character on a
Mac). TradingView documents no shortcut for Indexed to 100, so none is invented.
Option turns a letter into a symbol, and which egui key that symbol resolves to depends on the
keyboard layout, so an Option chord also matches by the key's position (`Event::Key::physical_key`,
`Shortcut::matches_option_physical`). Chords without Option still go by the letter the layout gives.
`option_l_and_option_p_switch_...` (workspace) and `an_option_chord_is_found_by_the_keys_position...`
(shortcut) cover this with synthetic key events; **no real Option key press was driven into a window**
(osascript had no accessibility access), so the layout that failed for the reporter is inferred, not
reproduced.

The button is live-only: `paint_snapshot` never draws it, and `snapshot_tests` checks that the
image is the same with or without it. It is painted from `LiveOverlays::finish`, reports through
`OverlayResults` / `ChartCard::take_scale_request`, and the card never edits workspace state.

## Indicator value and name labels

Two canvas settings (`ChartCanvas::indicator_value_labels`, default on, and `indicator_name_labels`,
default off; TradingView's "Indicators and financials value / name labels"), each a switch in Chart
settings > Canvas and a checked row at the foot of the corner menu (after "Invert scale", behind a rule;
"Indicator name labels" above "Indicator value labels"; both in the keyboard highlight). Both edit the
card's appearance like the settings do. An older save reads values on, names off.

With values on, each shown plot of each shown script (`card::indicator_tags`) is a tag on its own axis:
overlay scripts on the price axis (formatted as its tags are), pane scripts on the pane's (the pane's
format). The value is the plot's latest bar's, else the latest it has; the fill is the plot's colour on
that bar; plots the user hid, with no price-scale `display`, or with a clear colour get none; hlines and
fills have none. The axis widens for the tag texts. Overlay tags are painted before the last-price tag,
so it covers them. With names on, a tag with the script's name ("RSI", or "BB · Upper" when several
plots are tagged) sits just left of the value tag inside the plot (against the axis when values are off).
The name is the instance's name: the script's `shorttitle` is not in its output.

The built-in indicators are tagged the same way (`IndicatorSeries::latest` gives the newest finite value
of each drawn one over the whole buffer, once a frame, kept in `FrameLayout::builtin_readings`; only
indicators drawn on this timeframe, only with a tag setting on): "EMA" in the EMA colour, and the three
Bollinger bands "BB · Upper", "BB · Basis", "BB · Lower" in the band colour, on the price axis with the
overlay scripts' tags. RSI is drawn inside the plot, not in a pane, so its tag sits on the price axis at
the height of the RSI line (`rsi_y`, the bottom 28% of the plot) and its text is the RSI reading
(two decimals), not a price; it is painted first so a price tag on top covers it. The axis widens for
all of these.

## Invert scale

TradingView's "Invert scale" (Alt+I, "Invert series scale" in its hotkey list, verified on Windows;
the Mac chord ⌥I is ours by convention). A per-chart flag on the card (`ChartCard::price_inverted`),
not a fifth mode: it combines with Regular, Percent, Indexed to 100 and Logarithmic.

* **One place.** `PriceScale::inverted` flips `PriceScale::y` and `PriceScale::price`, which stay
  each other's inverse; the candles, lines, ticks and grid, crosshair and axis tags, alert and order
  lines, drawings (anchored by price, so they stay on their candles) and Select portion all go
  through them. Ticks are the same prices; only their heights flip. `ViewGeometry::inverted` carries
  it to the Screenshot Studio, which snapshots the card itself.
* **Pan.** Dragging the plot moves the prices with the pointer, so the vertical drag is negated on
  an inverted axis. Dragging the axis (stretch) and zooming are symmetric and unchanged.
* **Scope.** The main series' scale only, as in TradingView. Script panes keep their own scales;
  compared markets (overlays) on the main scale are drawn through the same `PriceScale`, so they
  flip with it.
* **Menu and key.** A checked toggle row "Invert scale" with its `Alt+I` / `⌥I` hint sits under the four
  modes in the corner menu (`scale_menu::Pick::Invert`); `shortcut::SCALE_INVERT` acts on the
  focused market chart (`ChartWorkspace::toggle_price_inverted`) and leaves text fields alone.
* **Saved.** `PersistedChart::price_inverted` and `ChartConfig::price_inverted` (so a flip marks the
  layout changed) are left out while off: an upright layout is byte-for-byte what an older build
  writes. An older build ignores the key (no `deny_unknown_fields`) and shows the chart upright, and
  loses the flag on its next save; a row without the key reads upright.

## Persistence and older builds

`PersistedChart` stores `scale_mode` (a name; an unknown one reads as Regular, so a newer build's
mode never fails a row) **and** still writes `log_scale`, derived from the mode. Reading prefers the
explicit mode; a row with no `scale_mode` (written by v0.4 to v0.6.0-rc.1) takes its mode from
`log_scale`, so no saved log chart loses its setting, and a row with neither opens as Regular.
`log_scale` is kept so that an older build, where it is a required key, can still decode a layout a
newer one saved (and syncs it as before).

Mixed-version caveat (read from the code, not tried between two real builds): an older build that
opens and re-saves a layout drops `scale_mode` and keeps the log switch, so a Percent or Indexed
chart opens as Regular there, and `layout_structure_hash` of that copy differs, which can produce a
"conflict from" copy of the layout instead of a quiet last-writer-wins. There is no format marker
for layout fields (`DRAWING_FORMAT` is for drawings only). `ChartConfig`, the in-memory layout
fingerprint, carries the mode and is never stored.

MCP: nothing reads or writes the mode; `get_candles` and the drawing tools work in real prices.

## Not verified

* Against a live TradingView chart: the reference rule at a cut first bar, replay, and the exact
  look of its menu.
* In a real window on macOS beyond a launch: a release build starts and its toolbar has no Log
  button, but no click was driven into it. The corner button, the menu (click, arrows, Enter,
  Escape, outside click, with a tool armed and a draft in progress) and the modes are exercised by
  headless egui tests that run the card's own `body`, and `gallery_of_the_scale_modes` (an `#[ignore]`d
  test that writes PNGs) shows the four modes and the open menu.
* High-DPI and every theme by eye; layout of the label at extreme percentages (the axis width
  adapts and is capped like a price axis).
