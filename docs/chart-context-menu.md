# Chart context menus

What the right-click menus on a chart do, how they are built, and what is verified. The
specification this implements is `context-menu.md`; this file records what was built, what was
checked against TradingView, and what differs.

## What opens, and where

A right-click is answered by exactly one menu, chosen by what is under the pointer:

| Under the pointer | Menu |
| --- | --- |
| A drawing (Cursor tool, no gesture in progress) | The drawing menu (`ui::drawing::layer::menu`): Settings, Copy, Duplicate, style copy/paste, lock, hide, stacking order, vertices, Delete. |
| A paper order tag | Cancel order, Show in Paper panel, Trading settings…. |
| Utilities group, any chart with something to trade | "Hide positions and orders" / "Show positions and orders" (`Facts.positions_hidden`, `Command::TogglePositionLines`): per chart tab, saved with it; Alt+Shift+H does the same. Position, order and bracket lines draw with the trading panel closed (`configure_paper_cards` no longer reads `panel_visible`); close, reverse and TP/SL drags act through the host as before. |
| A paper position line or its label | Heading `SIDE qty @ entry`, Protect position (greyed "Already protected" when both brackets exist), Close position, Reverse position, a greyed "No overlapping orders and positions" row, Show in Paper panel, Trading settings…. (`PositionFacts` in `model/chart/context`.) Protect position adds the missing take profit and stop loss 1% from the entry (above for a long's take profit, mirrored for the rest); a price the market already passed is refused and announced. |
| A price alert's arrow or pill | Edit, Pause or Resume, Delete (the pause and play icons mark the toggle). |
| A script's pane | Settings, Hide or Show, Visual order, Pine logs, Open Pine Studio, Remove from chart. |
| The price axis | Reset price scale, then the four [price scale modes](price-scale.md) (Regular, Percent, Indexed to 100, Logarithmic; the active one checked), then Countdown to bar close (a check; greyed out where the chart's type or market has no bars that close on a clock, see [chart canvas](chart-canvas.md#countdown-to-bar-close)). |
| The time axis | Reset chart view. |
| A script's pane (its plot or its value axis) | Settings, Hide or Show, **Fit to visible data** (checked when on), **Reset scale** (greyed until the pane is zoomed or moved), Visual order, Pine logs, Open Pine Studio, Remove from chart. See [Script panes](price-scale.md#script-panes). |
| The price axis | Reset price scale, then the four [price scale modes](price-scale.md) (Regular, Percent, Indexed to 100, Logarithmic; the active one checked). |
| The time axis | Go to date… (Alt+G), Reset chart view. |
| The "+" button on the crosshair line (a click, not a right-click) | Its own menu at that price (below): alert, Sell/Buy @ price, Add order…, horizontal line. |
| Empty plot | The background menu (below). |

`ChartCard::context_request` is the one place that decides, so exactly one thing answers a click. A
right-click never pans or draws: drags and clicks that move the chart or draw are primary-button only.

**A tool in hand takes the first right-click on the plot.** With a drawing tool or Zoom In armed, a
right-click on the plot or a script pane puts the tool down, back to the resting cursor, and opens
nothing; the next right-click opens the menu. Keep drawing changes nothing about it. The put-down is
the same act as Esc (`DrawingTools::put_down`), requested through `DrawingFrame::put_down`. In the same
click a polyline or path with two or more vertices is finished and a half-placed drawing is
abandoned, on the plot and on a script pane alike: `ChartCard::context_request` is the one place
that decides, and calls `DrawingLayer::release` before it asks to put the tool down.
The axes open their menu at once and leave the tool armed. Under any cursor (Cross, Dot, Arrow,
Demonstration, Eraser) the first right-click opens the menu. Observed on TradingView (Measure and
Zoom In armed, Stay in drawing mode on and off, mid-measure): plot puts the tool down, the next click
opens the menu; both axes open theirs with the tool still armed. Inferred, not seen: script panes
(treated as the plot), alert and paper tags (they keep their own menu), polylines.

### The + button

The crosshair carries a bare "+" 12 px left of the plot's right edge, on the crosshair's price
(`ui/chart/card/plus_button.rs`). It shows when the crosshair belongs to this chart and has axis
tags, and not while a drawing tool is armed or a gesture is under way. It is registered after the
plot's click-and-drag sense, so a press on it never pans, draws or selects (egui: the widget
registered later wins). Over it the plot is not hovered, so `report_hover` reads the pointer as the
crosshair line's own and the button stays. A click carries the button's price and time in a
`ContextRequest` (`Target::PlusButton`; `ChartPointer::plus_menu`), so the pointer wandering
afterwards changes nothing and the crosshair is not frozen. The workspace opens a `kit::fitted_menu`
at the button with `trading_items`: "Add alert on <SYM> at <p>…" (Alt+A; "on <indicator>" where
available), "Sell <SYM> @ <p> limit|stop" (Alt+Shift+S), "Buy <SYM> @ <p> limit|stop" (Alt+Shift+B),
"Add order on <SYM> at <p>…" and "Draw horizontal line at <p>" (Alt+H). Sell and Buy rows show no
size; a click opens the trading panel's order ticket prefilled with side, price and order type
(`open_order_at_price` / `open_ticket`) and places nothing. The same rows of the right-click
background menu do the same. On a broker venue the ticket is the live one with its own
confirmation. The tooltip reads "Actions at <price>". `gallery_of_the_plus_menu` (ignored; set
`DEGENVIEW_GALLERY_DIR`) draws it.

**Instant orders.** Alt+Shift+S / Alt+Shift+B (`request_order_at_cursor`) place the quick order the
crosshair price suggests, on the focused chart, without a menu (the menu rows only open the ticket;
only these keys and the header pills are instant; one-click on: placed at the last size used on that market, else Settings ▸
Trading ▸ Default order size; one-click off: one short confirmation; a live broker or no paper
account: the ticket). The header BUY / SELL pills (`ChartTradingPrefs.buy_sell_buttons`) follow the
same rules for a market order at the last price (`quick_market_order`), and show the size between
them (`compact_size`, e.g. 1K); a click on the size opens the order ticket.

### The background menu

| Entry | Does | Backend it reuses |
| --- | --- | --- |
| Copy price *p* | Copies `p` as a bare number to the system clipboard. | `PriceFormat::plain` |
| Paste ⌘V / Ctrl+V | Pastes copied drawings on the clicked chart (see Clipboard). | `model::chart::clipboard`, `apply_drawing_commands` |
| Add alert on *SYMBOL* at *p*… | Opens the price-alert editor with the level and direction filled in. | `PriceAlertEditorState`, `SavePriceAlert` |
| Sell limit / Buy stop / Buy limit / Sell stop @ *p* | Opens the order ticket on that side and type. | `PaperPanel::open_pending_ticket`, `TicketDraft::pending` |
| Add order on *SYMBOL* at *p*… | Opens the full ticket with the price and the type the price suggests. | `PaperPanel::open_ticket` |
| Lock / Unlock vertical cursor line by time | Pins a vertical line to the clicked time. | `ChartCard::time_lock` |
| Table view | Docks the bars and indicator values as a table under the charts. | `model::chart::table`, `ui::chart::table_view` |
| Object tree | Docks the symbol, compared symbols, indicators, scripts and drawings as a list on the right. | `model::chart::object_tree`, `ui::chart::object_tree` |
| Explain a range with co-pilot… | Only where the tab's co-pilot has the chart tools; greyed in a replay. Arms a one-shot horizontal drag on this chart; the released range starts a new co-pilot chat bound to it. See [Chart co-pilot](copilot.md#explain-range). | `Command::ExplainRange`, `ui::chart::card::explain_range` |
| Session statistics | Docks a panel on the right that counts how often something happened on the chart's days, with N and a 95% interval. See [Session statistics](session-stats.md). | `model::session_stats`, `ui::chart::session_stats_view` |
| Chart template ▸ | Applies a preset or saved appearance template, saves the current look, manages templates, resets. | `ChartTemplateStore`, `ChartCard::apply_template`, the settings sheet's dialogs |
| Remove *N* drawings | Asks, then removes the chart's drawings as one undo step. | `confirm_drawings_removal`, `apply_drawing_commands` |
| Remove *N* indicators | Asks, then removes built-in indicators, scripts and the compared markets (counted in *N*) as one undoable step. | `remove_all_indicators`, `Snapshot::Indicators` + `Snapshot::Overlays` in a `Snapshot::All` |
| Settings… | Opens the settings sheet of the clicked chart on Appearance. | `chart_settings` |

Groups are separated as in the reference screenshot; a group with nothing in it is left out, and
an entry that cannot be used is greyed with a reason on hover rather than hidden, except where the
chart cannot support it at all (no alert entry for a source without alerts, no order entries for a
chart with nothing to trade).

## The snapshot

Opening a menu captures a `ChartContext` once: the chart, its symbol and source, the time and the
price under the click and the target. The price is read through the chart's own `Projection` and
`PriceScale` (log scale included), so it is a real price whatever the scale mode reads on the axis
(never a percentage or an index), never a second formula, and it is not recomputed from where the pointer is later. Choosing an entry first
`check`s the snapshot against the live workspace: the chart must still exist and still show the
same market, and a pane, alert, order or position the menu was opened on must still be there.
Otherwise nothing is done and a message says why.

### Protecting a paper position

A paper position's label has a TP chip above it and an SL chip below it (only while the pointer is on
the label or its line, or controls are always on). Drag a chip: a ghost line follows the pointer on
the tick grid, labelled `qty | P&L` (the P&L the position would have there, `pnl_at`); releasing adds
a take profit (a limit exit) or stop loss (a stop exit) sized to the whole position through
`PaperHost::protect_position`; Escape drops the drag. A chip is hidden while that protection exists.
A protection line has a minus button ("Cancel take profit" / "Cancel stop loss", the existing cancel)
and drags like any order marker (the existing modify). The engine's `protect_position` refuses a
take profit on the loss side of the mark and a stop on the profit side
(`PaperTradingError::ProtectionOnWrongSide`), moves an existing protection of that role instead of
adding a second, and puts the new exit in the OCO group of the other one, with no parent order.
Paper only: broker lines have no brackets (`docs/broker-trading.md`).

## Order types

For a clicked price *p* and the chart's last price *l* (replay-cut, as the header pills use):

| *p* vs *l* | Entries |
| --- | --- |
| above | Sell limit, Buy stop |
| below | Buy limit, Sell stop |
| within half a tick | both greyed ("Price is at the market"); Add order still opens |

Quantity is whatever the ticket would default to (blank, or 1 for whole-share instruments); the
label shows it only when there is one. Choosing an entry opens the ticket, opening the paper panel
if it is closed and creating the default paper account if none exists yet (the entries work
before the panel has ever been opened); **nothing is submitted by the menu**.

## Clipboard

Copying drawings (menu, Cmd/Ctrl+C) writes `degenview-clipboard/v1` and a JSON body to the
system clipboard and keeps the copy for the menu's Paste. Pasting (menu or Cmd/Ctrl+V) accepts
only that format: at most 256 KiB and 500 drawings, every drawing decoded and checked the way a saved chart's
rows are, no rulers, no unreadable rows. Anything else on the clipboard is ignored
silently; a damaged DegenView payload is reported. A paste gets fresh ids and keeps what was
locked or hidden so, and is one undo step. The pointer does not move it: Cmd/Ctrl+V goes to the
chart the pointer was last over, the menu's Paste to the clicked chart, and there the drawings are
placed as TradingView places them (`place_clip`, `ChartCard::plot_map`):

| Pasted on | Anchors |
| --- | --- |
| Another chart of the same market | Times and prices as copied |
| The chart they were copied from | The same place across the plot; prices 40 points higher on screen |
| A chart of another market | The same place on screen, 40 points higher |

The payload says where it was copied from (`from`: market, tab, chart) and where each anchor lay on
that plot (`screen`, fractions of its size). Without them (an older build's copy), or on a chart
not drawn yet, anchors stay as copied.
A drawing in an indicator pane goes to the same indicator's pane (matched by script key; the one it
was drawn in when that is still there), moves in time like the others and keeps its values; one
with no such indicator on the target chart is skipped ("Pasted N drawings; M skipped").

## Cursor time lock

A transient, per-chart vertical line at a time. It is not a drawing and is not saved, in layouts,
or templates, and linked charts do not carry it (it is separate from the shared crosshair). It is
placed with the chart's projection, so it holds its time through pans, zooms and resizes, and is
clipped to the plot and the panes. It survives a timeframe change and is released by choosing
Unlock.

## Table view

One row per bar the chart draws, newest first (the time header flips it): Time, Open, High, Low,
Close, Volume where the source has them, then a column per visible built-in indicator and per
visible script plot. It reads the same bars the painter does, so a price-based chart type shows its
constructed bars and replay shows only revealed ones, and it writes numbers with the chart's own
price format, the compact volume, and the chart's UTC times. Only the rows on screen are laid out.

## Object tree

The symbol, the markets compared on the chart (in the legend's order), the built-in indicators and
scripts, and the drawings (topmost first). A compared market has an eye and a trash; double-click or
Settings… opens the Compare page; it has no lock. Click selects a
drawing (the workspace's one selection, so it highlights on the chart too); double-click opens its
settings; the row buttons hide, lock and delete; a drawing's row menu reorders it and deletes.
Everything goes through the paths the chart's own controls use, so drawing changes are undoable.
There is no rename or grouping: drawings have no name and no group model. A drawing this version
cannot read (from a newer build) is a row too, "From a newer version", with only Delete: it is not
drawn or selectable, and nothing else changes it.

**Dragging.** Press a row and move: the row dims, a line shows where it would land and the list
scrolls at its top and bottom edges. Letting go puts the row in the place of the one it landed on
(`TreeAction::Drop`, one undo step). Drawings, compared markets and scripts move among their own
kind, and a drop past the end of the kind lands at its end. Drawings change their z-order
(`DrawingCommand::Reorder`, counted in the stored list so rows the tree does not show are crossed),
compared markets and scripts their draw order (`Move::To`, `move_pine_instance`, later is on top).
Built-in indicators have a fixed order and the symbol and headings are not rows to move, a drawing
from a newer version stays where it is, and nothing drags in a filtered list. Letting go outside
the list's viewport (over the filter field, beside it, or below a short list) cancels. On a touch
screen a swipe over any row scrolls the list; a finger that rests on a movable row for 0.4 s picks it
up instead (and the row's menu does not open while it is carried). Every position on screen comes
from one geometry, `RowsArea`: the list is shown with no item spacing, so row `n` is at
`n * ROW_HEIGHT` for `show_rows`, the drop and its line alike. The row menu's Bring forward and Send backward remain the way to reorder
without a pointer, for drawings only.
settings; the row buttons hide, lock and delete; the row menu reorders and deletes. Everything goes
through the paths the chart's own controls use, so drawing changes are undoable.

A drawing in a script pane shows "In NAME" (the script) as its detail. One whose indicator is not on
the chart says "Its indicator is not on the chart" ("In NAME (folded)" for a folded pane); it is kept
and not drawn. Deleting a script from the tree removes its pane drawings in the same undo step.

The header has two icon buttons before Close. "New folder" groups the selected drawings like Ctrl+G
(`TreeAction::Group`); a folder exists only through its members, so with nothing selected the button is
grey and does nothing. "Manage layout drawings" swaps the tree for a list of the drawings of every
chart in the workspace, by symbol, with a back arrow (`ui::chart::object_tree::layout_view`). The
model is `model::drawings::layout`: it merges each chart's on-screen set and parked sets by market,
names drawings as the tree does, and plans removals. A symbol row shows its count, and a trash can on
hover removes all its drawings; open it to remove single drawings. Both ask "Remove drawings?" first.
Drawings on a chart that shows the symbol go through drawing commands (one undo step per chart); drawings of a
symbol no chart shows are dropped from the parked sets, and the dialog says that cannot be undone.
The list sorts by name or by last modified (newest first, drawings with no time last), and with the
last-modified sort each row shows how long ago it changed.

A drawing remembers when it was drawn or last changed: `changed_at`, unix seconds, in its label
(`model::drawings::label`). `apply_commands_at` stamps every drawing a batch adds or changes (not one only
reordered, nor one replaced by itself); `ChartWorkspace::apply_drawing_commands` is the one place that
passes the clock. A drawing saved before this has no time ("unknown age"). The field is stored only when
set, and older builds ignore it and drop it when they save the drawing again; it does not raise the
drawing format.

"Manage old drawings" (clock button) is the same list filtered by age: a picker for 30, 90, 180 or 365
days (default 90) lists the drawings not changed for that long, by symbol, oldest first, each with its
age ("4 months"); drawings with no time are under "Unknown age". Trash cans remove one drawing or a
symbol's shown drawings, and "Remove all N drawings shown" removes only the dated ones; drawings of unknown age are removed one by one or by symbol. Each asks "Remove N
drawings?" first, with the same undo note as above (`Removal::Many`).

A drawing can be named and filed in a folder (`model::drawings::label`, `model::drawings::folders`).
A row shows the name when there is one (the tool's numbered label stays in the detail, so the filter
finds either) and the tool's label otherwise. The row menu has Rename… (the label becomes a text field
in the row: Enter keeps it, Escape or a row that scrolls away drops it, empty goes back to the tool's
label, 60 characters at most), Move to folder (each folder, or New folder…, which starts a folder named
"Folder", "Folder 2", … and opens its name for typing) and Remove from folder. A folder row has a
chevron, its name, how many drawings it holds, and an eye, a lock and a trash that act on every
drawing in it (the eye hides while anything shows, the lock locks until all are locked); double-click
or Rename… names it, Ungroup keeps the drawings, Delete folder deletes them and spares a locked one
(left outside any folder). A folder only groups the list: the drawings keep their place in the
stacking order (the folder row sits at its topmost member, the rest of its members follow it), and
Reorder acts on the stack, not on the folder. A folder with no drawing is gone, so there is no
"New folder" on the Drawings heading: a folder starts from a drawing. Folding a folder is the panel's
own state, not saved. Every change is one `apply_drawing_commands` step. A drawing this version cannot read (from
a newer build) is a row too, "From a newer version", with only Delete: it is not drawn or selectable,
and nothing else changes it.

Selecting and moving (`ui::chart::object_tree::drag`, `model::chart::tree_select`,
`model::drawings::arrange`): Ctrl (Cmd) click toggles a drawing in the selection, Shift click selects
the range from the last plain click, a plain click selects one. Hide, lock and delete in a row act on
the whole selection when the row is part of it, as one undo step. Ctrl+A (Cmd+A) selects every
drawing, Ctrl+G (Cmd+G) files the selected ones in a new folder, Esc ends a drag or else clears the
selection; the keys answer only while the pointer is over the tree and no name is being typed. A
drawing or folder row is dragged to reorder or to file it: a line shows where it lands, a folder (or
the Drawings heading, which takes it out of any folder) is lit when it would go in, and the empty
space under the list sends it to the back. A folder is dragged with its members and never onto
itself or another folder. The list scrolls when the pointer is near its top or bottom edge. A drag
starts only after the pointer has moved a few points. Renaming: press and hold a name for 0.8 s
without moving, or click the name of an already selected drawing a second time, slowly (between 0.5 and
2 s after the first click); both turn the name into a text field, like Rename… Only drawings and
folders can be renamed: indicators and scripts have no names. Pictures: the ignored gallery tests in
`ui/chart/object_tree/tests.rs` (`gallery_a_drag_in_progress`, `gallery_a_press_and_hold_rename`).

## Pine logs

A docked panel on the right (beside the Object tree, `workspace/pine/logs/mod.rs`, `ui/pine/logs_view`),
opened from a script's legend row menu or pane menu, "Pine logs". It reads the messages the chart card
keeps for each script's run and owns none of them. Hovering a row offers Source code and Scroll to
bar. See [Pine Logs](pine-logs.md).

## Undo

The workspace's history is one chronological stack of typed entries: a chart's drawings before a
batch, or its built-in indicators and scripts before a removal. Paste, Remove drawings and every
Object Tree drawing change are one `apply_drawing_commands` step. Hiding, showing or removing a compared market (from the tree or anywhere else) is one `Snapshot::Overlays` step. Removing indicators (bulk, from a
pane or from the tree) restores the indicators and the script instances on Undo. Template changes
and cursor locks are not in history. Removing a script from a chart never touches its saved source
or its alert subscriptions; a subscription whose instance is gone is marked changed by the
existing reconcile, and Undo brings the instance (same id) back.

## Price alerts on the chart: the arrow, the pill and dragging

`ui::alert::lines` draws each alert as a dashed line ending in a small tab with a triangle, against
the right edge of the plot. That tab is all a line shows by default: a chart with several alerts
stays readable. It is modelled on TradingView's small white arrow, from a screenshot of it; what
TradingView does on hover, with many alerts close together, or after a restart is not known, and
the choices below are inferred.

- Clicking the arrow opens a pill beside it, and the arrow turns to point at the axis; clicking it
  again shuts the pill. The pill is a bell (a bell with a slash when the alert is paused, and then
  the line, bell and price are grey), one of four arrows (slanted up or down for a price that is
  crossed above or below, straight up or down for a rise or fall by a percentage;
  `AlertLine::percent`), the
  level at the chart's price format, a divider and a bin. There is no word "alert" and no "paused"
  text: the tooltips and the screen-reader labels carry them. The line and bell are the app's
  yellow on dark and a deeper amber on light (`alert_color`), where yellow is too pale for a thin
  dashed line. The bin deletes the alert at once (`WorkspaceAction::DeleteAlert`, as the
  menu's Delete does), and turns red under the pointer.
- Which pills are open is `ChartCard::alert_open`: card state, never saved, never in a template.
  Every alert starts shut, also after a restart. It is read by the snapshot painter too, so a
  snapshot shows the chart as it is. The view only reports `Shown::toggled` and `Shown::deleted`;
  the card flips its set, and the workspace turns deletes into actions.
- The arrow and the pill both take the right-click menu and both drag. The cursor is a hand over the
  arrow and the bin, the vertical resize arrow over the pill and for the whole drag. A click on an
  arrow that is not a click (the pointer moved) is a drag.

A price alert's tag can be dragged up or down to move its level, as a paper order's can.

- While dragged, the tab and pill, with the dashed line, follow the pointer, clamped to the plot,
  and the pill shows the level it would land on (on the market's tick). Esc ends the drag, puts the tag back and saves nothing (egui reports that stop like a
  release, so the view checks for the key).
- The drop is a `WorkspaceAction::MoveAlert`: the alert as it is, with a new `CrossesAbove` or
  `CrossesBelow` level in its own currency (the USD drop times the app's FX rate; no rate, no
  save, and a message). The side follows the level against the market's last price, as for Add
  alert at a price, and a drop level with the market keeps the side it had. The save carries the
  last price as its baseline so the alert is armed for the side it now watches. State, frequency,
  note and webhooks are untouched: a paused alert stays paused. The app only queues the save
  (`AppAction::MoveAlert`); it does not ask for notification permission again.
- A drop lands on the market's tick and on the chart's price places (`PriceFormat::plain`), so
  the level saved is the one the caption showed, not the pointer's eight decimals.
- The tag stays at the dropped level until the alert list reports a different level (the app
  drains saves about once a second; a background agent that owns the alerts takes longer), so it
  does not jump back while the save travels the command queue. If the save never lands it returns
  to the alert's level after ten seconds.
- A percentage alert (rises or falls by) is not draggable: its level follows from its percent and
  reference. Nothing is draggable during replay.
- A tag dropped where it started saves nothing.

## TradingView: verified and not

Verified in TradingView's help centre: Table view opens from the chart's right-click menu, has a
row per point in time newest first, matches the chart, refreshes by itself and leaves hidden
indicators out; Cmd/Ctrl+C and V copy and paste drawings.

Not verifiable from the documentation, so built from the specification and marked as such:

- Which order types a clicked price offers (implemented as the table above).
- Whether Remove indicators includes scripts (it does here: a script is an indicator on this chart).
- What "lock vertical cursor line by time" persists, and whether it can be moved by clicking
  elsewhere (here: transient, and locking again replaces it).
- The exact clipboard text of Copy price (here a bare number with the chart's places, never fewer
  than two from 1 up).
- A keyboard shortcut for Add alert: the sources conflict, so none is bound or printed.

## Differences and gaps

- Copy price's label uses the chart's price format (`118,151` above 1,000), while the clipboard
  keeps the cents.
- The main series and a script's overlay plots are not separate targets; they answer with the
  background menu. A built-in indicator has a [legend row menu](indicator-legend.md), not a plot target. A compared market's
  line is the exception: a right-click on it (on the plot or in its pane) opens that market's own
  menu (Style, Pane, Axis, Scale, order, Remove; `card/overlay_menu.rs`) at the pointer, not this
  one, and the background menu has no "Compare" row (TradingView's has none either).
- Alerts, live broker orders and the horizontal-line row are disabled during replay. Paper rows
  (quick orders, Add order, Cancel, Close) work: they go to the tab's replay account
  (`workspace/replay_trading.rs`), which fills on the replayed bars and is dropped when the replay
  ends. They stay greyed (`Facts::replay_account` false) while a replay's start is being chosen
  and no replay has begun. The app's own paper account is untouched and keeps filling live.
- An alert's line is drawn at its level converted to USD with the app's FX rates; an alert in a
  currency with no rate is left off the chart.
- Templates keep no undo; Apply to all charts remains in the settings sheet.

## Manual check list

1. Right-click empty plot: menu opens under the pointer; near the right and bottom edges it flips;
   Esc closes it and leaves the armed tool alone. With a drawing tool or Zoom In armed (Keep drawing
   on and off) the first right-click only puts it down and the second opens the menu; a half-placed
   trend line does the same and a polyline mid-draw is committed (also with the click in a script
   pane), while a price or time axis opens its menu at once.
2. Copy price, then paste into a text field: a plain number.
3. Add alert: the editor opens with the level and direction; closing it creates nothing.
4. Sell limit / Buy stop above price, Buy limit / Sell stop below: the ticket opens, no order exists.
5. Lock vertical cursor line: pan, zoom and resize; the line holds its time.
6. Table view and Object tree: open, scroll, flip order, select and hide a drawing, undo; with a compared symbol, hide it from the tree, remove it, undo.
7. Remove drawings and Remove indicators: the count is right, one Undo restores all.
8. Two charts: every entry acts on the chart that was clicked.
9. Light and dark themes; a detached window.
10. Alert tag: the cursor is the vertical arrow; drag it, release, and it stays; the Alerts window
    shows the new level. Drag across the last price and the arrow in the caption turns. Esc
    mid-drag restores it. A paused alert stays paused. A percentage alert has no drag cursor.
11. Alert tag menu: Pause has the pause icon, Resume the play icon, and the menu is no wider than
    its longest label needs.
