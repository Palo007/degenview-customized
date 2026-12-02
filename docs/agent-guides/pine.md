# Pine and Pine Studio guidance

## Runtime

- Pine engine stays under `src/pine/`; it and Pine domain types in `model/` are pure (no egui
  types). Alerts and subscriptions compile the same modules.
- Unsupported behavior is never silent: stand-ins emit `ignored_features` warnings
  (`PINE7001`–`PINE7006`) and live in `misc_builtins`; object results or feeds without one stay
  `PINE9003` errors.
- Arrays, maps, matrices and objects live in `RuntimeState` by handle and are freed by
  `runtime::reclaim` (mark and sweep) once nothing reaches them. A chart state is looked at after
  each confirmed bar, a request's state after each candle it commits, never during a bar (handles
  are on the interpreter's stack then). Handle numbers are never reused.
  - A sweep is due (`Schedule`, part of the state) when the collections made since the last one,
    weighed as they are at the end of the bar that made them, add up to what that sweep walked (at
    least 32k elements), or after `max(128, walked / 128)` bars, since dropping a reference makes
    nothing. A loaded history is swept whole, requests' states included. Keep both bounds tied to
    what a sweep walks: a fixed interval makes long histories quadratic.
  - A session-level cache must not hold a handle (`library_constants` skips any value that holds
    one).
  - Roots: variables (`var`/`varip` stashes among them), `expression_values`, histories, what
    `ta.valuewhen` kept, each `SecuritySite`'s `last_result` and `bar_result`. `collect` names every
    `RuntimeState` and `SecuritySite` field, so a new one does not compile until it is traced or
    marked as holding no handle. A handle kept anywhere else (a `Session` field that outlives a bar,
    a new vector in `ta::State`) must be added there.
  - A history is a root as far back as the program can read it, read off the syntax
    (`reclaim::history_reads`): `a[3]` keeps three bars, a computed offset keeps all. Each
    `expression[n]` has its own depth. Older
    entries keep their now dangling handle, so a new reader of a history by name has to be counted
    there. The replay of a skipped request bar (`variables_as_of`) does not count: a request
    looks handles up in its own state, never in the chart's.
  - Only series that have held a handle are walked: a new place that appends to a history calls
    `Reclaimer::note`.
  - A debugging session frees nothing (`keep_everything`). Garbage made inside one bar (a loop
    allocating a million arrays) lives until the bar ends.
  - Check changes with the differential tests in `reclaim/tests.rs` (`collect_every_time`).
- `log.*()` goes to `Session.logs`, never `RuntimeState` (rollback would discard it). Opt-in
  (`ExecutionController::with_logs`); readers apply `LogBatch`es in order via `LogHistory`. Limits in
  `pine::logs`; read [Pine Logs](../pine-logs.md) before changing them.
- `ta.tr`, `ta.atr`, `ta.kc`, `ta.kcw`, `ta.dmi` and `ta.supertrend` are checked against TradingView's
  own logs; what still differs and how to measure more is in
  [`ta.*` against TradingView](../pine-ta-parity.md). Read it before changing them.
- Debugger (`pine/debug/`, [Pine debugger](../pine-debugger.md)) is opt-in: `Session::debug` is
  `None` unless `attach_debugger` ran; hooks (statement loop, `invoke`, `execute_bar`,
  `request.security` evaluator) test it and call `#[cold] #[inline(never)]` helpers. Never hook
  `eval`, `budget` or any per-expression path, or add debugger-less work to the statement loop.
  Check `runtime/session/` changes with `tools/pine-bench.sh <base-rev>` (interleaved A/B;
  checksums prove both builds ran the same program). Watches/conditions must parse with
  `pine::debug::parse_expression`; its allow-list takes only calls that neither write state nor
  allocate a handle, tested against a clean run.
- Profiler (`pine/profile/`, [Pine profiler](../pine-profiler.md)) shares the gate: `Session::hooks`
  is `None` unless `attach_debugger` or `attach_profiler` ran (one or the other); statement loop,
  `invoke` and `execute` test it and call `#[cold] #[inline(never)]` helpers.
  - Keep the statement loop's shape (block-level test plus second loop measured 1–2% slower in
    layout alone).
  - Every `hook_before` needs `hook_after`/`hook_failed`; every `hook_enter_function` needs
    `hook_leave_function`.
  - Region = statement or user function, keyed by its parser anchor offset; library code
    (`context.scope`) is never timed.
  - Keep `Σ line time + not attributed = total` exact (tests assert it on a stepping clock).
  - `ProfileKey` (text plus `PreviewState::run_identity`) must cover all a script sees in the preview
    run; a new chart-run input (`host::pine::chart::ChartRuns::update`, `ChartFrame`) goes into the identity and
    `DebugFeed`.
  - Bench: `tools/pine-bench.sh <base-rev> <head-rev>` (head must be a commit; `profiled_*`
    workloads = recorder cost).
- `request.footprint()` handles are stateless (footprint = bar index; `volume_row` = bar index +
  row); data in `Session::footprints`, outside `RuntimeState` so rollback does not copy it. Read
  [Pine volume footprints](../pine-footprint.md) before changing the algorithm: mostly inferred.
- `ta.*` and a missing (`na`) source bar, as measured on TradingView (Binance bars, probes P03/P09, and the 120-bar comparison in [`ta.*` against TradingView](../pine-ta-parity.md#a-missing-source-bar)):
  `ta.ema`, `ta.rma`, `ta.macd` and the legs of `ta.kc`, `ta.tsi` and `ta.rsi` are `extra::Derived`
  averages: a `na` bar gives `na`, leaves the state alone and the average starts as the mean of the
  first `length` values that exist. `ta.rsi` is `na` while `ta.change(src)` is (the `na` bar and the one
  after). `ta.stdev`, `ta.variance`, `ta.median`, `ta.range`, `math.sum` and the stdev of `ta.bb` /
  `ta.bbw` skip the `na` bar and keep their value there (`last_valid`). `ta.wma` is `na` on the bar and
  later windows hold the last value before it in its slot. `ta.dev` stays strict (TradingView is,
  against its own manual). **Measured on TradingView, still
  strict here** (`na` for `length` bars after a gap, where TradingView carries on): `ta.cmo`,
  `ta.correlation`, `ta.hma`, `ta.mode`, `ta.vwma`, `ta.mfi`, `ta.percentrank`, `ta.highest`,
  `ta.lowest`, `ta.highestbars`, `ta.lowestbars`, `ta.rising`, `ta.falling`, `ta.cum`: what each does is
  in [`ta.*` against TradingView](../pine-ta-parity.md#a-missing-source-bar). Every other `ta.*`
  function is unmeasured here. Never add a per-bar growing field to
  `ta::State` for this (cloned on every realtime tick).
- `ta.*` edge rules measured on TradingView (probes P09-P11): `ta.cmo` is `na` on a window where
  nothing moved (0/0); `ta.cci` repeats its previous value when the window is flat; `ta.mfi` is 100
  whenever the down flow is 0 (up flow or not) and, because a missing change counts the source on both
  sides as the reference code reads it, has its first value on bar `length - 1`; `ta.stoch` repeats the
  previous raw %K when the source sits exactly on a window with no range (a source 5e-11 off it is `na`) and is
  `na` when the range is 0 and the source is elsewhere; `ta.percentile_linear_interpolation` and
  `array.percentile_linear_interpolation` interpolate at the 0-based position `p * n - 0.5` held
  in `[0, n - 1]` (nearest rank is `ceil(p * n)` and already matched). `ta.wvad` on a bar without a range
  is `na`: **not measured** on TradingView.
- Execution-model gaps: [the audit](../reviews/pine-execution-model-audit.md); read it before relying
  on rollback exceptions. Still open: broker orders do not survive a rolled-back tick; runtime errors
  do not halt the script.
- Locals share the flat variable table, so none may share a name with something else alive at once.
  `syntax::rename` makes that true when the session is built (first, before `hoist::lazy_history` and
  `call_binding::bind`, so those judge variables and not written names; for the script
  and each imported library): a local or parameter whose name is also a global, a builtin variable
  (`low`), a parameter or another local becomes `name#<site>` (`name#L<n>_<site>` in the nth library,
  where every local is renamed), and every read `scopes::resolve` bound to it follows (the head of a
  dotted name too; a call that reads no variable keeps its name). A name nothing else uses stays as written; a
  global always does. `Parameter::name` is the label named arguments use, `Parameter::slot` the
  variable. Nothing saves or restores values around blocks, loops or calls to hide a global, and a
  function reads the global whatever its caller declared. A call still parks its locals' previous
  values (`invoke_with`'s `saved`, `restore_saved`) so none outlives it. A loop counter or block local
  that nothing shares stays in the table, so `i[1]` reads the previous bar's last count. `var`/`varip`
  locals are set at entry (stash value, else unset so the declaration initialises them). A call
  stashes only the ones that are set: "declared" is "present in the table", so a `var` in a block
  that has not run must leave no entry (not an `na`). TradingView initialises it on the block's
  first run (measured 2026-11-28).
  - **`for [x, y] in` and outer names** (TradingView, measured 2026-11-28; it looks like a
    compiler slip there, copied because scripts are written against what runs). Where the nearest
    `=` declaration or loop variable of a name (parameters not counted: a global wins over a
    parameter of its name) is an `=` declaration, the body reads that variable;
    `scopes::resolve` binds it so and lists the loop's slot as `unread`, which the rename turns
    into `_`. The single form and the counting loop always read their own variable. A `for ... in`
    name cannot be assigned (`PINE3075`, CE10174). The type checker gives a shadowing pair name the
    outer variable's type, which is what runs. Not copied: TradingView refuses a use that does not
    type-check for both the loop's type and the variable's (we check the variable's), and `name[1]`
    on a `for ... in` name (CE10070).
  - **A call that reads no variable keeps its written name; a variable is held under its slot.**
    `call_binding::is_declared_call` says which, mirroring the chain's order: a builtin
    (`is_builtin_call`: `route_of`, plus the by-value names in `is_by_value`: `request.*`, `log.*`,
    `ticker.*`, `str.split`, …), `Type.new` of a declared type, and a function or constructor of an
    imported library (`lib.f`, `lib.Type.new`). So `log.info(...)` and `lib.f()` work in a function
    that has a local `log` or `lib`, and the post-rename passes
    (`security_slice`, `replays_chart_bars`, `looks_ahead`) still see `request.security`. A call on a
    variable (`levels.push(x)`) is renamed with its receiver. `resolve_identifier` finds variables and
    fields by the held name and every builtin table (`market`, `flags`, `builtins::color`/`constant`,
    libraries, named constants, enums, `ta.*` variables, `line.all`) by `rename::display_text`, so
    `color.red` is the constant where `color` is a local without that field. The debugger applies the
    builtin part of that rule to a watch, condition or logpoint (`DebugExpression::in_scope`); it
    refuses constructors and the script's functions. A new builtin family
    must be a `Route` or listed in `is_by_value`; `every_registered_function_is_a_builtin_call` fails
    otherwise.
  - Anything that shows a name uses `rename::display_name` (`level#42` → `level`). The debugger builds
    its `SourceMap` from a renamed copy (`ScopeEntry::name` is the interpreter's name, `display()` the
    script's) and `DebugExpression::in_scope` rewrites a watch's names through the scope at the frame,
    so `u` in a block that hides a global `u` is the block's.
  - New code that reads or writes a variable by name does so after the rename; a pass that runs before
    it (the compiler, the type checker) sees the names as written.
- `varip` (`Session::intrabar`): globals kept by name, user-function locals by call-site stash key
  (`invoke_with`'s `stash_key`, via `intrabar_key`). After an unconfirmed tick
  `capture_intrabar_objects` keeps what each `varip` variable and `varip` UDT field points at plus
  every reachable array, map, matrix and object (they live in the rolled-back `RuntimeState`;
  imported types' `varip` fields indexed too); the bar's next tick gets them back. `intrabar`
  cleared at a new bar and at the close. Never add `RuntimeState` fields for this: cloned per tick,
  one extra set measured 11% slower with four sessions.
- Builtin variables read with `[]` (`hlcc4[1]`, `ta.tr[1]`) are recorded by `read_history_builtins`
  at each confirmed bar's end; names found once by `history_builtin_names`. Inside
  `request.security` the same call runs in the request's frame, before its candle is committed
  (`evaluate_higher_timeframe`), so `ta.tr[1]` reads the requested series' previous bar.
- Comparisons (`runtime/operators.rs`, one `apply` for the interpreter, switch arms and constant
  folding): floats are equal when they are at most 1e-10 apart (`floats_equal`, absolute, whatever
  the magnitude) and every operator goes through it: `<` and `>` are false for equal floats, `<=` and
  `>=` true, `==` and `!=` are false when either is not finite while `inf > 1` and `-inf < inf`
  hold; `<=` and `>=` mean strictly ordered or equal, so `inf <= inf` is false. Two ints compare exactly. TradingView-measured (probes P10, P11, P13-P16), which is not the
  manual's "round to nine fractional digits" (`1 + 4e-10` and `1` differ, `1e-10 == 2e-10` holds).
- Division by zero, infinities and NaN (`RuntimeValue`, `runtime/operators.rs`; one rule, measured on
  TradingView, probes P09 S5, P10 A, P11 S3). `x / 0` is an IEEE infinity (`0 / 0`, `inf - inf`,
  `0 * inf` are NaN, stored as `Na`: `RuntimeValue::ieee` maps NaN to `Na`). `RuntimeValue::number()`
  returns None for a float that is not finite, so every builtin, plot, drawing, order, loop bound and
  `ta.*` input sees it as na; `RuntimeValue::is_na()` (`na()`, `nz()`) agrees. Only the arithmetic and
  ordering operators, unary minus, `math.max`/`math.min` and the `float()` cast read
  `RuntimeValue::raw_number()`, the IEEE value: `1 / (close / 0)` is 0, `close / 0 > 1e300` is true,
  `math.max(close / 0, 5)` stays +inf, `100 - 100 / (1 + up / down)` with `down` = 0 is 100. `==` and `!=`
  keep their non-finite rule in `float_relation`. Never read a plot, drawing or order quantity with
  `raw_number`: the renderer does not check for infinities.
  - Probe `V7_infinity_corners.pine` (TradingView BTCUSDT 4h, 2026-11-21): every `math.*` function
    reads the IEEE value and keeps an infinity (`abs`, `sqrt`, `exp`, `floor`, `ceil`, `log`,
    `pow(inf, 2)`, `pow(2, inf)`, `avg(inf, 1)` are +inf, `sign` is 1 / -1, `exp(-inf)` is 0,
    `pow(inf, 0)` is 1); NaN results (`sin(inf)`, `avg(inf, -inf)`, `sqrt(-1)`) are na; `math.round` of an
    infinity is na (`math.round_to_mintick` too). `math.min(inf, 5)` is 5. `>=` and `<=` between two
    infinities of one sign are false (`x > y || floats_equal`), `-inf < inf` is true. `x % 3` and
    `5 % 0` are NaN, `5 % inf` is 5. A divisor that folds to zero from literals (`1 / 0`,
    `close / (1 - 1)`, `x /= 0`) is the compile error CE10224 "Division by zero"
    (`check/constant_division.rs`, probes V7 U1 and P18); `%`, `%=`, a function parameter, an input
    and a series are fine. TradingView also refuses a zero it follows through variables and calls
    (`z = 0` or `z := 0` then `close / z`, `math.abs(0)`); that is not checked here.
  - Still unmeasured, chosen conservatively: `ta.*` inputs, `int()`, `fixnan` see an infinity as na and
    `float()` keeps it; a `for` bound that is not finite runs no iteration; an `input.*` default that
    folds to an infinity is `PINE3010`.
- Breakpoints and watches: local `scriptDebug.state` setting (never synced; in `sync::record::policy`'s local
  keys).
- `once` finished flag: `RuntimeState::once_finished` (by site key), deliberately in working state:
  a rolled-back unconfirmed realtime tick keeps the structure active until the block runs on a
  closing tick (as TradingView documents). Condition evaluated every bar (like `if`) so `ta.*` keeps
  history.
- Map `for [key, value] in m` uses the map's insertion order and reads each value when its
  iteration starts. Replacing a value does not change the order; adding or removing a key during
  direct iteration raises `PINE4039`, including changes through aliases. This follows the documented
  TradingView restriction on changing a map's size; the exact error timing and visibility of
  replacement values have not been verified on TradingView. A `map<float, V>` exposes numeric keys
  as floats, including whole-number keys that share the internal lookup key with an integer.
- A map made with `map.new<K, V>()` keeps its declared types and refuses a write of any other
  (`PINE4040` at run time; `PINE3073` when the checker knows the types): `put` and `put_all` widen an
  int to a float and take `na` as a value, nothing else. A slot declared as a script type or enum is
  only checked to be an object handle or an enum member; which type it is, is the checker's. A refused
  `put_all` stores nothing. `map.new<K, V>(...)` takes no arguments (`PINE3072`).
  Checked on TradingView (2026-11-25): `put`/`put_all` with a wrong key or value type, and
  `map.new<K, V>(1)`, are compile errors; a `map<string, int>` goes into `put_all` of a
  `map<string, float>` and into a `map<float, float>` parameter, but a `map<float, float>` does not
  go into a `map<int, float>`, and a `map<int, float>` cannot be assigned to a `map<float, float>`
  variable (`Ty::assignable`: a call may widen, an assignment may not).
- `matrix.*`: `matrix_builtins` (names in `MEMBERS`, offered directly by the editor).
  - Element arithmetic (`sum`, `diff`, `mult`) via `operators::apply` (ints stay ints, `na`
    propagates); float numerics (`pow`, `kron`, linear algebra) convert to
    `pine::builtins::matrix::linalg::Dense` (NaN = `na`) and back.
  - Bad shape/operand `PINE4037`; index/range outside `PINE4010`.
  - `Bound` holds six arguments (`matrix.fill`); more needs `BOUND_CAPACITY` raised and
    `tools/pine-bench.sh` run.
  - `det`, `inv`, `pinv`, `rank`, `eigenvalues`, `eigenvectors` in `linalg::Dense`: LU for
    `det`/`inv`, one-sided Jacobi SVD for `rank`/`pinv`, EISPACK `tred2`/`tql2` for eigen. `na` cell
    gives `na` (matrix/array of `na` for the others); singular `inv` is a matrix of `na`: data never
    stops a script. Eigen only for symmetric matrices, else `PINE4037` (TradingView names the same QL
    algorithm, silent on others).
- Drawing functions are exactly `drawings::{LINE,LABEL,BOX,LINEFILL,TABLE,POLYLINE}_MEMBERS` and
  `CHART_POINT_NAMES` (`handles` takes no `set_*`/`get_*`): misspelt members are compile errors;
  editor offers these names. Drawings store bar indexes and `time_anchored`; `set_xloc` re-reads
  coordinates and flips it. Label `yloc` stored with its price, ignored (may be `na`) above/below the
  bar; `PineLayer::label_y` resolves it against the candle, price scale unaffected.
- `table.cell_set_*` creates a blank cell if undefined (inferred). Undrawable properties
  (font family, bold/italic) warned via `ignored_features`, never silently dropped.
- Text sizes are measured on TradingView (a probe of every size, drawn there and here with
  `gallery_of_a_script`, `ui::chart::card::snapshot_tests`), in `ui::pine::geometry`, never inline.
  Table text (`table_font_size`) is its named size in pixels: 8, 10, 14, 20, 36; a cell is 1.68
  font sizes high and 0.58 wider than its text (`cell_padding`). Label and box text
  (`label_font_size`) is 7, 9, 12, 18, 24, a bubble 2.1 font sizes high and 1.55 wider than its
  text (`label_padding`, `label_pointer`): the same names are smaller on a label. A numeric size
  (`Size::Points(n)`) is `n` for a table and `n * 12 / 14` for a label. A box's text is not
  measured and reads the label scale. Measured heights match to a pixel at every size; widths
  differ by a few percent because the font does.
- Hover tooltips (`tooltip=`, `label.set_tooltip`, `table.cell_set_tooltip`):
  `hover_targets_in_order` gives drawn rectangles in paint order across scripts (behind-chart labels,
  other labels, then all tables; filled bubble includes pointer) and must keep sharing
  `label_geometry` and `table_placements` with the painters. `pine_chart_render::target_at` picks the
  topmost. Only `LiveOverlays` looks (`Overlays::pointer` is `None` for snapshots), showing egui's
  tooltip on a copy of the canvas response over the target (egui's delay and "only when still"
  apply). Repeated `table.cell` resets it. Unverified vs TradingView: delay, wrap width (320 pt
  here), crosshair hiding.
- `plotarrow()` = `ArrowOutput` (per-bar value, both colours; `offset`/`show_last` applied by
  `ArrowOutput::finished` on read). Length `min_height`–`max_height` proportional to value vs the
  series' largest absolute value (inferred); up arrows under the low, down over the high.
  `plot.style_stepline_diamond` = `PlotStyle::SteplineDiamond` (diamond where value changes). Shapes
  in `pine_geometry` (`arrow_shape`, `diamond_points`); test there.
  `ignored_features::ignored_values` (PINE7004) is empty but kept for the next unsupported constant.
- `ta.pivot_point_levels`: running period OHLC in `ta::State::pivot` (`ta_extra::PivotPeriod`),
  starting at each anchor bar; levels set at a period's end hold until the next ends; `developing`
  uses the running period; Woodie with `developing = true` is a runtime error (`PINE4035`, naming
  TradingView's RE10128). Classic published formulas (reference lists none); Woodie's uses the
  setting bar's open. Unchecked against TradingView output. `ta.rci` = Spearman
  (Pearson on mid-ranks) x 100.
- `timeframe.change(tf)` is per call site, like `ta.change`: `ta::State::bar_times` (in
  `RuntimeState::ta_states`, key `site_key`) holds the open time of the bar the site last ran on
  and of the one before (`ta::previous_bar_time`), and the call compares the current bar with the
  second. The first run of a site is false (no earlier run to compare with), a site that a branch,
  a short-circuit, a `switch` arm or a conditionally called function skips keeps the last bar it ran
  on, the runs of one bar (a loop) all see the same earlier bar, and two call sites, or one
  function reached from two sites, never share it. Inside `request.security` the site's state is
  the request's own. It does not read the chart's previous bar (`last_committed_open_time` is only
  the guard against a repeated bar). Measured on TradingView (probe R2, BINANCE:BTCUSDT 4h, 84
  fixed bars, 2026-11-01..11-15, the call counted per day): global every bar 14; `if` over the
  window 13; `if inw and hour == 4` 13 (the chart-bar rule gives 0); `if hour == 4` that also runs
  before the window 14; the two sides of an `if`/`else` 13 and 13; ternary, `and`, `switch` arm 13;
  a function called conditionally 13, from two sites 13 and 13; two sites on every bar 13 and 13;
  `"D"` and `"W"` at `hour == 4` 14 and 2; a `for i = 0 to 2` loop 39 (13 days x 3 runs, not
  13); inside `request.security("240", ...)` 14 (`hour == 4`) and 13 (window). DegenView gives
  the same 22 values on the same candles. Not measured: a series-string timeframe that changes between runs of
  one site (the previous bar is compared under the current timeframe). `ta.*` in a `for` loop
  still pushes one history entry per run (audit items 20/21), which `timeframe.change` does not.
- `session.*` reads `trading_session::MarketSessions` by `syminfo.type`: crypto 24x7 UTC (session =
  UTC day); `stock` New York 09:30-16:00 weekdays, pre- from 04:00, post- to 20:00. Charts show the
  regular session, so `isfirstbar`/`islastbar` equal their `_regular` forms; a bar of a day or more
  is a whole session (`ismarket` true, pre/post false). First/last bar from the neighbouring bar's
  open time (`histories["time"]`), stateless. Known gap: `hour`, `dayofweek`, `time(..., session)` and
  other calendar parts default to UTC, not the exchange zone, so stocks differ from TradingView;
  `syminfo.timezone` and `session.*` use the exchange zone.
- `runtime.calculation.mode` = `Session::alert_mode` (set by `ExecutionController::with_alert_mode`
  for alert subscriptions). `timeframe.main_period` uses `Session::chart_bar_seconds`, set by the
  security evaluator while `bar_seconds` is the requested timeframe's. `weekofyear`: Sunday–Saturday,
  week 1 holds January 1 (inferred; reference only says "week number of the year").
- `strategy.*` statistics: `strategy_builtins::statistic`, computed from the broker per read (trade
  lists) except equity extremes, kept by `Broker` as bars arrive (`EquityExtremes`, rolled back with
  state) and merged with the running bar. Losses negative in averages (`avg_losing_trade`), positive
  in `grossloss`; drawdown from running peak (starting at initial capital), run-up from running
  trough; percentages against those. `margin_liquidation_price` stays a warned `na` (no margin model).
- Trades carry order comments (`OpenTrade::entry_comment`, `Trade::{entry,exit}_comment`; exit
  `comment_profit` / `comment_loss` replace `comment` on limit / stop fill), shown in trade-list hover
  (`Trade::comments`) and MCP, and highest/lowest seen price for
  `strategy.{closed,open}trades.max_runup/max_drawdown(_percent)` (positive, pre-commission, closed
  quantity). `Broker::process` touches open trades at the open, each trigger price and intrabar path
  vertex (a trade closed at the next open skips that bar's range); with no pending orders, high and
  low.
- `strategy.risk.*` sets rules on `Broker::risk` (latest wins; invalid call changes nothing).
  `Broker::process` rolls the trading day (exchange zone, `Broker::zone`); `check_risk` runs after
  each bar's equity is recorded. A hit limit cancels pending orders, closes trades at the bar's
  close, then `place` ignores orders: `max_drawdown` (from peak equity, cash or %) and
  `max_cons_loss_days` for good; `max_intraday_loss` (from the day's best equity) and
  `max_intraday_filled_orders` (per filled order, reversal counts once) until next day.
  `allow_entry_in` and `max_position_size` act on `strategy.entry` only. Checked at bar closes, so a
  limit can be passed intrabar unseen. OCA (`oca_name` with `oca_type` cancel or reduce) applies to
  entries and orders; an exit's own `oca_name` is still ignored.
- `input.*` arguments matched by name or position in `pine::inputs::arguments` (per-function order;
  `input.int`/`float` take a range, or `options` when the third place is a list).
  `InputDefinition::control` gives the editor beyond the value type: `input.price` is a float;
  `symbol`/`session`/`text_area` and `timeframe` without `options` are strings with own controls
  (`pine_studio::inputs`). Stored values stay plain `InputValue`, so saved inputs are unchanged.
  `display` is warned. `confirm` on `input.time` / `input.price` drives the chart pick on add and the
  drag handles (`pine::inputs::pick`); see
  [Interactive inputs](../indicator-picker.md#interactive-inputs-confirm).
- `active`: compiled by `pine::inputs::activity` into `InputDefinition::active`, an expression over
  inputs declared above (by name) and script constants (folded to literals), evaluated by
  `InputSchema::is_active` on edited values with `compiler::constant_value` (also folds comparisons,
  `and`/`or`/`not`, `?:`). Failing → card disabled; input keeps its value, script reads it. Anything
  else (series, call, later input, non-bool) warns `PINE7001` and leaves it editable. MCP input tools
  ignore it.
- Declaring a builtin variable's name (`open = 1`, local `float hl2 = ...`, loop counter):
  `PINE7006` warning; `CE10190` if the builtin was read above it (`structure_validator::check_name`).
  Neither "always an error" nor the manual's "any read anywhere": the corpus accepts a read below a
  local shadow outside its block (`aVFtPnUh`) and unread shadows of `low`, `hl2`, `second`
  (`mwTRA4dO`, `aVFtPnUh`, `5YEHyvSL`). Parameters may reuse the name with a warning. TradingView's
  message text is undocumented.
- Compile errors TradingView raises that the parser and checker mirror (measured 2026-11-30):
  `CE10025` (`syntax/parser.rs`: a collection inside the type template of `array`, `matrix` or `map`,
  with TradingView's own message per place, and `array[]`/`matrix[]`/`map[]`) and `CE10150`
  (`identifier_rules::RESERVED_WORDS`: `catch class do ellipse in is polygon range return struct text
  throw try` as any *declared* name, methods, types, enums, fields, members, import aliases and names
  inside a block used as a value included; named arguments, the `text.*` namespace and `ta.range` stay
  free). `array.from` given a collection is `CE10123` (type checker, so only where it knows the type:
  one passed through an untyped parameter still gets in).
- A history offset may be a float, as on TradingView: the fraction is dropped toward zero
  (`close[1.9]` is `close[1]`, `close[-0.5]` is `close`). `ast::history_bars` is that rule; whatever
  reads an offset before a run (`call_binding/hoist.rs`, `reclaim/history_reads.rs`) uses it too.
- Keep execution linear in bars: continue historical bars in working state
  (`Session::working_is_committed`), move `request.security` site state in/out, share function bodies
  with `Arc`. Benchmark: `PINE_CORPUS_BARS=5000 PINE_CORPUS_REPORT=1`.

### request.security slices

A `request.security` expression that reads script variables (`longTrend` in
`request.security(sym, "15", longTrend)`) needs the statements that compute them run on the requested
series. `runtime::security_slice` finds them at build time, per request.

`syntax::scopes` (`resolve`, once per `build`) is the single scoping authority for static analysis:
it maps every identifier read, call head, declaration, assignment target, loop variable and function
parameter to a `Binding` (`Global`, `Local(LocalId)`, `Parameter { function, position }`, `Free`).
Keyed by source offsets, so it survives cloning the tree. An analysis asks it; it does not re-derive
Pine's scoping from names. Its rules are the ones `invoke_with` runs with (below), so a change to
how a name is scoped changes `scopes.rs` and its tests, not each analysis.

The module is a directory: `mod.rs` (`build`, `slice_for`, the position rule), `effects.rs` (what
functions and statements change), `reads.rs`, `locate.rs` (the blocks around a request), `members.rs`
(the builtin member tables).

- **What is sliced.** The statements **before the request** that declare, `:=`-reassign or may fill
  what the expression reads, through other statements and the script's functions. A statement may
  fill a collection through `array.push(samples, x)`, `samples.push(x)`, a call of the script's own
  function that changes the parameter it gets the variable as, or the global collection it changes
  (`Functions::{mutated, global_writes}`, a fixpoint over the call graph). A function that only reads
  its argument is not replayed. Unknown collection members count as mutating: `READ_ONLY_MEMBERS`
  lists the array/map/matrix queries and matrix predicates that do not.
- **Where the statements come from.** The top-level ones before the request's own, and those before
  the request in the blocks around it (`Location`, found by `locate`; replayed without re-checking
  the block's condition, since the request was reached). `evaluate_higher_timeframe` runs the slice
  in the request's own state, before the expression, with its own empty `Session::intrabar` (a
  `varip` there acts like `var`; the chart's is untouched).
- **Scoping, aliases and overloads.** Reads and writes are scope-aware, through the bindings: a
  block's own `level` is not the global. Plain-copy aliases are followed (`alias = samples`, also one
  a block or a helper makes, and one an inner block reassigns); a builtin's collection argument is
  found by its `id` label or its position. Aliases are per local (two blocks' `alias` are different
  `LocalId`s): `Walker` keeps what each was copied from as it walks in source order, a block's
  additions reach the enclosing block when the statement they belong to ends and never a sibling
  block, and the globals' aliases are groups of names (`Aliases`). Decisions that depend on the
  runtime's name-keyed variable table stay by name (a slice that would define a global a
  request-block local of the same name hides gets no slice). A function call follows the overload
  the type checker resolved (`Call::target`), all same-name ones when unresolved; a function's
  parameters, and the names its body declared before reading them, are not
  reads of a global (a `Local` or `Parameter` binding), the same scoping `invoke_with` runs them
  with. A dotted call of a builtin namespace (`ta.sma`) never matches a script function called
  `sma`, for writes as for reads, and a call the type checker resolved to a script method has that
  method's own effects, not the builtin ones of its name.
- **Position rule.** A name that is rebound (declared, `:=`) counts only before the statement that
  reads it (`Facts::writes_needed`, a limit per needed name). A statement's `Facts` are computed once
  (`FactsCache`), however many requests it precedes. A collection changed through its value,
  a `var`/`varip` and a `level[1]` read also see later writes.
- **No slice.** A statement in a block cannot be replayed when it declares something, reads a name a
  block declared, or sits in a loop or `once` body: when it would be part of the slice, the request
  gets no slice and reads the chart's values. A name that a block around the request declares before
  it (`level = 20.0` in the `if` it is in, a loop variable) is not resolved to the global of that
  name: the expression reads the chart's value (`security_globals`), and when the slice would define
  a global of that name the request gets no slice. A statement that makes a `request.*` call is never
  in a slice (nesting; its names keep the chart's value via `security_globals`), and requests inside
  functions are not sliced.
- **Alias groups.** Only script globals (`Binding::Global` on both sides of a copy) alias, and a
  copy (`a := b`, `a = b`, also in the blocks of an expression) reaches only the changes that start
  after it in the source, or any when it copies into a `var`/`varip`, which keeps it for the next
  bar (`Aliases::reaching`). A copy after a change in the same loop body is not seen as reaching it.
- **Alerts.** `alert()` does nothing while a request runs (`security_depth > 0`: a slice, or a
  function the expression calls): only the chart's own run fires alerts, and the once-per-bar ledger
  stays its own.
- **Returned references.** `ReferenceExport` copies arrays, maps, matrices and user-defined objects
  from the request's state to the chart's. It remaps nested references as part of the same copy
  (including inside tuples), so repeated references still point to one object and cycles survive.
  Missing or unsupported handles, such as drawings, become `na` rather than being read in the
  chart's state.
- **Adding a read-only member.** Add a new array/map/matrix query to `READ_ONLY_MEMBERS`, or a
  slice will treat it as a write and replay more than needed.

## Editor

- Editing assistance: pure `pine_studio::editor::edit_ops`, not `editor.rs`; text + selection in,
  one `Edit` or `None` out. Character-offset indices; four-space indent; Pine braces unpaired.
- `pine_studio::editor::syntax` is the sole per-text classification: strings from the lexer, comment
  scanning respects strings, names match whole tokens. Never use lexer indent/dedent for editor
  indentation (incomplete parentheses erase them). Outputs `SyntaxRole`s, never colours;
  `classify(source, Some(&table))` takes cached `EditorState::symbols()` (scope-aware, authoritative
  for names), `classify(source, None)` is the lexical fallback for snippets outside the editor.
  - Colours: `ui::editor_appearance` (`current()` editor, `chrome()` code on app background); never
    `theme::syntax` or hard-coded colours in editor code. New role/surface → `model/editor_theme/roles.rs`
    and every built-in theme.
  - Font: `editor_appearance::editor_font()` (size, line height, `editor-code` family, default
    built-in JetBrains Mono: `theme::bundled_editor_font`, OFL, see `assets/fonts/README.md`); layout
    constants follow it (`gutter_width`, `chrome_scale`). No 13-point assumption.
  - Theme and font owned by `host::editor_theme` (saved after a pause, never while Settings
    draws); change through it so all windows repaint. See [Editor themes](../editor-themes.md).
- Completion never compiles, runs, re-lexes or touches network/storage. Builtins from the symbol
  catalog, signatures from `pine_studio::editor::signature`: add new builtins to both. `array.*`/`map.*`
  come from `array_builtins::KNOWN` / `map_builtins::NAMES` (signatures `parameters()`), no editor
  edit needed. List shows `COMPLETION_ROWS` (10) and scrolls to the highlight on ↑/↓;
  `completion_keys` consumes keys before drawing, so set `CompletionView::scroll_to_selected`, don't
  read `key_pressed`. Accepting an `Item` with `callable` (builtin functions, user `name(args) =>`)
  writes `name()` with caret inside, unless `(` follows.
- `pine_studio::editor::diff` is the sole saved-vs-source comparison. Cache `EditorState::changes()`
  for gutter, status, popover, revert; never diff while painting. Hunks: zero-based half-open ranges,
  terminators preserved; deleted hunks at `new_lines.start`, no fake rows. `is_dirty()` stays a string
  comparison.
- `revert_edit` rejects stale text; apply via `apply_hunk_edit` (one undo step). Only
  `mark_saved`/`replace_source(saved)` move the baseline. Colors: `theme::editor_diff_*`.
- `pine_studio::editor::symbols` (go-to-definition, rename) reads lexer tokens, not the AST (no spans
  for parameters, loop variables, tuple names, aliases; drops unparsable statements), so it works
  mid-edit. Scopes from each statement's raw leading whitespace; declarations visible from the end of
  their statement and block; values and callables separate namespaces; members, fields, `lib.fn`
  unresolved. Cache `EditorState::symbols()` by text hash. Renames are never reasoned about:
  `SymbolTable::rename` applies, re-analyses, refuses unless every name resolves to the same
  declaration. Test with CRLF and astral characters; ranges are char indexes.
- Multiple carets: egui owns the *primary* caret; `editor/carets.rs` keeps others in
  `CaretState::extra`. With extras, `carets::apply` takes editing/moving keys before egui into pure
  `pine_studio::editor::multi_cursor` (`edit_ops` per caret, one shared scan, edits applied together;
  overlap drops the later caret). Any other text change (egui typing, undo, find/replace, rename,
  sync) fails the `hash` check and drops extras (so undo collapses them); never give extras their own
  undo history. Escape blurs egui's field before editor code, so `apply` reads
  `had_focus_last_frame` and re-takes focus. Clicks: `note_pointer` before egui moves the caret,
  `resolve` on laid-out text after; ⌘/Ctrl-click jumps on a defined name, else adds a caret; ⌥-click
  always adds one.
- Suggestion list and signature panel: `egui::Area`s on their own layer (outside the editor's clip
  rect) following `caret_rect`. `EditorState::caret_hidden` (caret outside visible text, set in
  `show`) hides both and drops the list so Enter/Tab cannot accept an invisible row. Never
  `Area::constrain_to` (pins to the edge instead of hiding).
- Jump flash: `Flash`, the landed character or (`show_line`: profile hot lines, debugger frames) a
  whole-line band behind text that holds, then fades over 700ms.
- Constant colours get a swatch (`editor/swatches.rs`, [Pine colour picker](../pine-color-picker.md)),
  its room a section's `leading_space` from `syntax::layout_job_with_gaps`: text and offsets
  untouched, but such rows are wider than `columns * char_width`; take positions from the galley,
  never a column. Detection: lexer tokens in `pine_studio::editor::color_sites`. Picker edits rewrite
  from the gesture's starting text, one undo step via `UndoGesture`, never a second undo stack.
- Editor rail: `pine_studio/rail.rs` mounts a right panel around the whole editor column (code,
  assistant, debugger) and holds the assistant, profiler and debugger buttons, the preview chart's
  position menu and toggle. It is drawn by `kit::bar::show_column` (the bar's buttons, vertical,
  icon only); add a panel's button there, not to the top bar, whose right run is empty.
- Right-click menu, ⌘-hover cue, inline rename box: `editor/navigation.rs`. An egui `Area` takes no
  focus on its first frame (only measures), so the rename field asks on the second.
- Menu strip: `pine_studio/menu_bar/` draws File, Edit, View and Theme at the top of the editor
  column (a `Panel::top` inside `rail::show`'s remaining area, so it spans the code and the assistant
  and debugger panels). Rows are plain `Entry` data built by `file`, `edit`, `view` and `themes`,
  drawn and sized by `entry` (`fitted_menu_rows`, submenus `menu_fit_rows` inside; an `Entry::Scroll`
  block scrolls past `kit::MENU_MAX_HEIGHT`); a row's command is a `Cmd`. The problems chip
  (`editor::status::ProblemsChip`) sits at the strip's right end, not under the code.
  - **Theme menu** (`themes.rs`): Automatic, the built-in themes and the person's own, as Settings'
    tiles list them, the one worn checked, then "Configure Themes…". The studio holds the app's
    `host::editor_theme::EditorThemeHost` (`PineStudio::new` takes it; `with_script_store`, for tests,
    a placeholder that publishes nothing). The rows come from `EditorThemeHost::choices()` (the worn
    theme and the custom names, no colours), read only while the menu is up. `Cmd::SetEditorTheme`
    runs `EditorThemeHost::select`, the same call as a Settings tile, so every window repaints;
    `Cmd::OpenThemeSettings` pushes `PineStudioAction::OpenEditorThemeSettings`, which the app turns
    into `SettingsHost::open_editor_themes` (the Pine Studio page).
  - **Every item of every context menu in `pine_studio/` is in the strip**, except the rows of a
    list that act on that row alone (Problems, Logs, the debug panel's variables, watches and
    breakpoint list). A context menu and the strip build their rows from one function so they cannot
    drift: `library::script_actions` (picker row menu and File), `editor::breakpoint_rows` and
    `change_rows` (the gutters' menus and Edit's Breakpoint and Change submenus). A new item goes
    into that function, not into a copy.
  - **Edit-menu actions** are `editor::EditAction` (`edit_actions.rs`), requested with
    `EditorState::request_edit` (`Cmd::Edit` from the strip, the app from the macOS menu) and run at
    the start of the editor's next frame. Undo and Redo step egui's own `TextEditState` undoer the
    way ⌘Z does (feed the text, then `undo`/`redo`): there is never a second history. Toggle
    Comment, Duplicate and Move Line call `assists::line_edit`, the function the keys use.
  - **`EditorState::menu_state`** is the Edit menu's enablement. It reads the *stored* caret and
    selection, never the keyboard focus (the native menu's `update_menu` is gated on focus and is
    left alone). Called only while the Edit menu is up: undo availability clones the history.
    What costs a scan of the text (declaration, usages, whether a line can move) is cached by text
    hash, selection and caret.
  - **Keyboard.** A click on the strip makes the editor surrender focus, and an unfocused
    `TextEdit` collapses its selection, which would grey out Cut and Copy as the menu opens. So the
    strip requests focus back for the editor each frame a menu is up (if the editor had it when the
    menu opened) and the frame after a row was chosen, but only while nothing else holds the
    keyboard: the find field, the picker's search or a sheet's field that took it keeps it. The
    strip (and the picker) consume Esc after they have used it, so the editor under them does not
    also close its find bar or drop its extra carets.

## Drawer tabs

- Report, Problems, Profile share `pine_studio::drawer::tab_chrome`: 46px toolbar with a
  `state_field`, hairline, cards of rows. Logs (`ui::pine::logs_view`, shared with the chart
  workspace) mirrors it; keep `TOOLBAR_HEIGHT`, `MARGIN`, `BUTTON` equal.
- Width before height: `chrome::wide` (520pt) puts parts in `chrome::columns`;
  `pine_logs_view::intro` puts a picture beside its steps. Nothing outside a scroll area may exceed
  the drawer (minimum 90pt): bodies `chrome::scroll`, empty states `centered` (scrolls), scroll areas
  `min_scrolled_height(0.0)` (egui's default 64 overflows a short drawer). `drawer_tabs_tests` asserts
  fit at five sizes; `DEGENVIEW_GALLERY_DIR` for pictures.
- Empty tabs: `centered` + `pine_logs_view::intro` (picture, three steps, example; see
  `drawer_intro`), never a bare text placeholder. Inputs too (`drawer_intro::inputs`,
  `drawer_tabs_tests::inputs_fit_the_drawer` at five sizes).
  The bottom bar's Sliders button opens the same form in a floating `kit::SettingsDialog` (`live: true`:
  edits apply as made, single Close, Enter ignored; `inputs::dialog`, open flag in egui temp data), movable
  over the whole Studio. Fixed width: the kit dialog is not resizable.
- Pine Studio with no scripts (`pine_studio::library::empty_library`): detail area `centered` +
  `intro`, the two ways to begin as footer; the script picker's list a short form with the same
  picture (`empty_library::short`). No-match search stays the small "No matches" tile. Pictures: `cargo test --lib empty_library -- --ignored`
  with `DEGENVIEW_GALLERY_DIR` set.
- Problems copy button copies all problems (errors first); right-click a row copies it or just its
  message.
- `pine_report::show` / `report_content` (chart settings) keep the compact look. The drawer's Report
  has its own: `drawer/figures.rs` (net profit large, key figures, quieter ones, aligned `grid`),
  `drawer/plot.rs` (the equity and simulation charts: scale at the right edge with the capital,
  readout under the pointer), `drawer/trades.rs` (aligned columns; bars held gives way first when
  narrow). Pictures in both themes: `cargo test --lib gallery_of_the_report -- --ignored` with
  `DEGENVIEW_GALLERY_DIR`.
- Report's Simulation card (`drawer/simulation.rs`) shows `pine::strategy::monte_carlo`: closed
  trades redrawn with replacement (fixed seed, so a report always gives the same figures). Drawing
  with replacement is what spreads the final equity (a sum of the drawn profits, so order never
  changes it); order only shapes the path, so it matters to drawdown. Say that, never "how much came
  from the order". Profits are added as money, so a percent-of-equity strategy is approximated, not
  compounded. Takes `MIN_TRADES` (10) to `MAX_TRADES` (20,000) closed trades: runs shrink from 1,000
  to 100 as the list grows, and `DRAW_BUDGET` is never exceeded, which is why a longer list is
  refused (`Unavailable`) instead of run. A loss is judged on the run's accumulated gain with a
  rounding tolerance, not `equity < initial`, and drawdown is not capped at 100%. Frames reuse the
  answer (or the refusal) until `trades_fingerprint` changes; never run the resampling per frame.
  Figures are painted galleys, so each carries an accessibility label (`Figure::spoken`). Compact
  chart settings report does not show it.

### Strategy metrics, Properties and the date range

- `pine::strategy::metrics` holds pure functions over a `StrategyReport`: `side_metrics(report, Side)` for
  All / Long / Short, `buy_and_hold`, `max_run_up`, `monthly_returns`, `sharpe`, `sortino`. A report carries
  `times` (bar open, ms) and `closes` parallel to `equity` (`Broker::record_bar`), which these need.
- **Sharpe and Sortino follow TradingView**: monthly returns (UTC calendar months), risk-free rate 2 % a
  year (`RISK_FREE_RATE_PER_YEAR`, so 2/12 % a month), not annualised; fewer than 2 months gives `None`.
  They can differ from TradingView at month edges.
- **Properties** (`pine::strategy::properties::StrategyProperties`, every field `Option`) override the
  script's `strategy()` values: initial capital, order size and type, commission and type, slippage,
  pyramiding, date range. `apply` writes them onto `StrategySettings`, `merged` layers one over another
  (the backtest tool uses it). `Session::override_strategy` keeps them through rebuilds (`fresh_state`),
  `ExecutionController::with_strategy` and `WorkerConfig` carry them to the chart. `StrategyReport::declared`
  holds the script's own settings, which are the form's defaults.
- **The date range blocks only new entry orders** on bars outside it (`DateRange::contains`, from inclusive,
  to exclusive; `Broker::place`). The script still runs on every bar, so warm-up and plots stay aligned;
  exits and closes still fill.
- **Report tab**: a switch Overview / Performance / Properties for strategies (`drawer::ReportView`).
  Performance (`drawer/performance.rs`) is the All / Long / Short table plus a whole-run panel.
  Properties (`drawer/properties.rs`) is a synthetic input list shown with `inputs::cards`; edits save as
  typed and go to `PreviewState::set_property_values`. Ids and conversion: `pine_studio::properties`.
  The **Bars** property (`properties::BARS`, default 500, max 20,000 = `STRATEGY_BARS_MAX`) sets how many bars the
  preview loads; a **From** date loads history back to that day plus `WARM_UP_BARS` (300) bars
  (`properties::History::wanted`). Providers cap it: Kraken gives 720 bars, Gate.io about 8,900.
  Performance also lists max consecutive wins and losses (`SideMetrics::max_consecutive_wins/losses`), and
  `drawer/properties.rs::range_caption` prints "Testing on ..." (the evaluated bar range from `report.times`,
  or the From/To dates when set) under the Properties form and in Performance, so the From field is never
  filled with a derived value.
  Saved per script in `script_preview_properties.json` (second `InputsStore`, beside
  `script_preview_inputs.json`; absent id = no override).

### Strategy optimizer

The fourth Report segment (`ReportView::Optimizer`, strategies only) tries ranges of a strategy's inputs and ranks them.

- **Model** (`pine::strategy::optimizer`, pure): `space` (axes, `default_range` from minval/maxval/step, `pickable`, grid and random `combinations`, cap `MAX_COMBINATIONS` = 20,000, at most 100 values an input, fixed `SEED`) and `score` (`Metric`, `Figures`, `rank`, `in_sample_cut`, `heatmap`). A grid over the cap is refused before any run. Rows under the minimum trades are kept but ranked after eligible ones. Max drawdown scores as minus the fraction.
- **Runner** (`host::pine::optimize`): `start` makes a `Job` (coordinator thread `strategy-optimizer` plus scoped workers, `available_parallelism() - 1`, 1..=16); the program is compiled once and each run clones it. `Job::cancel` (also on drop) sets one flag installed on every `Session`, so Cancel stops mid-history. `start_pick` runs one combination over all bars for the Monte Carlo card of the selected row. Views never spawn threads.
- **In-sample split**: percent 50..=90 (0 = off). In-sample run = `bars[..cut]`, out-of-sample = all bars with the date range starting at the cut, so warm-up is kept. Ranking uses the in-sample score; the out-of-sample score is shown beside it.
- **Panel** (`pine_studio::optimizer::OptimizerPanel`): settings form, run, results (not saved), stale caption when the source changed. "Apply these inputs" writes the row values to the preview inputs (`PreviewState::apply_optimizer_row`), not the source.
- **Views**: `drawer/optimizer.rs` (form, Run / Cancel, progress), `optimizer_results.rs` (table, at most 100 rows; no second Net profit column when that is the metric), `optimizer_heatmap.rs` (two inputs only).
- Settings are saved per script in `script_preview_optimizer.json`, keys `opt:<id>` and friends in `pine_studio::optimizer`.
- The assistant has an `optimize` tool: [AI assistant](../ai-assistant.md).

### Strategy run history

The fifth Report segment (`ReportView::History`, strategies only) keeps recent runs of the open script so a trader can compare before and after a change and apply earlier inputs. Plan: `docs/plans/pine-strategy-lab/phase4-run-history.md`.

- **Model** (`pine_studio::run_history`): `Entry` (id, `Origin`, key, source hash, market, timeframe, bars, inputs, properties, `StoredFigures`, optional `OptimizerRecord`), `store::RunHistory` (one per script), `record` (builds entries, the dedupe key), `compare` (figure rows, input, Properties and context diffs), `panel::RunHistoryPanel` (shared store, pending candidate, cached view snapshot).
- **File**: `script_preview_history/<script>.json` in the data dir, one file per script, local only (not synced), versioned. A file of a newer version is read-only and never overwritten; a damaged file of a known version is renamed to `.json.bad`.
- **Recording rule**: a preview run is recorded only when it is finished (`ChartCard::pine_finished`), has trades, matches the source, inputs, Properties and bars on screen, and the same key held for `SETTLE` (3 s). A live tick keeps the key and adds nothing; typing restarts the wait. An Optimizer run (also a cancelled one with rows) is recorded when it ends; the assistant's `backtest` and `optimize` record too. Backtests with an equal key are not added twice.
- **Limits**: 30 runs and 10 Optimizer entries per script (oldest unpinned go first), at most 20 pinned, labels 60 characters, 100 Optimizer rows and 2,500 heatmap cells kept. Worst case is about 4.5 MB per script (20 pinned Optimizer entries).
- **UI**: `drawer/history.rs` (list, single-run detail, rename, pin, Apply inputs), `history_compare.rs` (two selected runs side by side). Views only return `Action`s; `PreviewState::history_action` handles them. **Delete has no undo and no confirmation**; pinning protects an entry from the limit, not from Delete.
- The assistant has a `run_history` tool: [AI assistant](../ai-assistant.md).

## Manager lifecycle

- **Scripts edited outside the app** (a person's editor, a coding agent in the Scripts folder) reach
  the open editor via `pine_studio::library::external` (pure state machine; `mod.rs` does I/O,
  `disk_banner` asks). The library rescans every 1.5 s (`PineStudio::begin_frame`); the open script's metadata is read every
  ~400 ms (`ScriptStore::file_stamp`); a moved or settling file triggers a rescan and
  `reconcile_open`. Act only on the same text seen twice, 300 ms apart (never load half-written
  files).
  - **Clean editor**: show file text via `editor::apply_script` (one undo step) + `mark_saved`;
    "Reloaded" note in the status strip.
  - **Unsaved typing is never overwritten**: banner offers *Reload from disk* (undoable) or *Keep my
    version* (`rebase_saved`: typing stays, file text becomes the saved baseline, so a later Save
    overwrites on purpose); Save held while open.
  - **Saving checked at the store**: `save_open` uses `ScriptStore::save_if_unchanged(id, source,
    saved_source)`; a file rewritten since the last look is never silently overwritten (next look
    asks at once, `Watch::force`). Equality ignores a missing final newline (`external::same_text`).
  - Not covered: chart instances keep their added source (as after any Save); outside edits make no
    revision; drafts of non-open scripts are unprotected from outside edits.
- `PineStudio` owns its window. `workspace::PreviewState` drives one crypto/stock preview (debounced
  apply, stale output, no alert coordinator). `pine_studio::inputs` renders a precompiled
  `InputSchema`, shared with chart settings.
- Scripts can fail at run time after compiling (some names judged only when run).
  `pine_studio::drawer::problems` is the one problem list: compile diagnostics plus chart and profile
  failures, each only if its run was of the editor's current text, never beside a compile error.
  Problems tab, badge, editor chip and red underline all read it; never handle a failure in one place
  only. `ExecutionController` keeps `last_error`; a no-change update repeats it (else it reads as
  success).
- **New builtins are registered in `pine::compiler::registry`**, which gathers module name lists
  (`array_builtins::KNOWN`, `math::SUPPORTED`, `drawings::NAMESPACES`, `strategy_builtins::NAMES`, …)
  plus inline-evaluated names (`TA_INLINE`, `STR_INLINE`, `OTHER_FUNCTIONS`); compiler and completion
  read it. Module tables remain the interpreter's dispatch: add there **and**, if inline, to the
  registry. Two guards: every registered function runs and is not `PINE4007` (registry ⊆ runtime);
  every `"ns.member"` literal under `src/pine` in a closed namespace is registered or a known value
  (runtime ⊆ registry).
- **Closed** namespace (`registry::CLOSED`): unregistered call is `PINE3053` error with "Did you
  mean". **Value-closed** (`CLOSED_VALUES`): unknown variable read is `PINE3050`. A builtin *function* read without a call (`plot(ta.sma)`, `x = nz`) is `PINE3050` too, in any namespace, open or closed, unless a value has that name (`ta.tr`, `time`): TradingView calls it an undeclared identifier (`name_check::is_function_read`). Add a namespace only
  when both guards pass and the Pine corpus is unchanged. `request` stays open (own `PINE9003`);
  `syminfo`, `strategy`, `runtime` stay open for values (Pine adds variables; `syminfo.cftc_code`
  failed the corpus). A false error on a working script is worse than a missed typo.
- **Own functions and methods are bound too.** The type checker resolves a callable (`callables.rs`;
  id = position among top-level functions); `call_binding::bind` writes `Expression::Call::target`;
  `Session::call_target` runs `Session::callables[target]`, a dotted call's receiver as first
  parameter (`Supplied`). Untypeable calls keep the by-name path in `user_methods.rs`.
  `Session::ignore_routes` disables both `route` and `target`. Read
  [User-defined methods](../pine-user-methods.md) before changing either side; check with
  `tools/pine-bench.sh` (`user_functions*` / `user_methods*` twins must stay equal).
- **Builtin calls are routed, not searched** (a per-execution search of `Session::call`'s families
  cost ~100 string tests before `ta.sma`, 180 before `plot`). At session build `call_binding::bind`
  sets `Expression::Call::route` on every call nothing in the program can capture (no function,
  method, type or import alias of that name or head); `call_routed` (`call_routes.rs`) goes straight
  to the family. The chain handles the rest (user functions/methods, variable receivers like
  `levels.push`, `request.*`, `log.*`, `ticker.*`, debugger watch expressions, parsed separately and
  never bound) and is the backstop raising `PINE4007`. Each family is one method both entrances call.
  - **New builtin → a family. New family → a `Route`, an arm in `route_of` in chain order, an arm in
    `call_routed`.**
  - Fail-safe: a family returning `None` hands back to the chain (wrong route costs time, not
    correctness).
  - Guards: `call_binding_tests` (every registered function both ways, four argument shapes;
    workloads both ways; user methods/types/aliases that must stay on the chain) and
    `PINE_CORPUS_DUAL=1` (every community script both ways). Bench with `tools/pine-bench.sh`:
    `many_ta`, `many_math`, `many_str`, `plots_and_drawings`, `containers`, `map_counting`.
- **A `[]` on a call in a lazy operand runs the call on every bar** (`call_binding::hoist`, after
  `syntax::rename` and before `bind`, libraries included). `cond ? ta.sma(close, 3)[1] : na`, the right side of
  `and`/`or`, the arms of an `if`/`switch` used for a value and a `switch` condition after the first read
  the value the call has when it runs on every bar (TradingView: P09 S3, P10 C1-C3), while the call
  without `[]` keeps its own state. The call moves, unchanged and with its `site`, into a synthetic
  declaration `\u{1}h<n> = <call>` before its statement, and the operand reads `\u{1}h<n>[k]`: the
  ordinary history of a variable, no new runtime code.
  - Only a *total* call moves: running it on a bar its branch skips cannot fail or change anything
    (`Calls::expression`, an exhaustive match over `Expression`: a new variant must be decided). Which
    builtins are total is `call_binding::total::is_total`, decided by the evaluator, not by its family:
    `math.*` (not `math.random`, which draws on the generator) and the `ta` table cannot fail because
    their evaluators return a bare value; the inline and extra `ta` functions and the scalars return a
    `Result` and are opt-in by name (`total::NAMES`; `runtime.error`, `ta.pivot_point_levels`, `time`
    and `time_close` raise). A test makes every name of those families be in `NAMES` or `REFUSED`, so a
    new builtin must be decided; anything unknown, `array.*`, `str.*`, `request.*`, a method or a draw
    is not total. A user function is total when its body, and the defaults of its parameters (every
    call that leaves one out evaluates it), only compute with total calls and declarations of its own.
    A loop is total only when its bounds and step are numeric literals and the step is not zero (a zero
    step raises); no `while`, `for … in`, field assignment, method or field read, or assignment to a
    global. A moved call adds its cost to every bar, and a bar has a budget the guard may be keeping the
    script under (PINE8004, 20 million instructions): a function that costs more than `RUN_AHEAD_WORK`
    (100k statements run and loop passes, its callees' loops included) stays where it is, however its
    loops are written, and so does a call whose cost times the passes of the loops around it (a loop
    whose passes are not known counts as all of them) passes it. A loop counts as known only when it
    ends: bounds past 2^53, or a step below two gaps between the floats there, can stop the
    counter (half a gap rounds back to the same float on every other value). What is not
    counted: how often a function that holds a moved call is itself called. Counting a cost walks each function body once; calls resolved by name (a library's) can make a cycle that is not a recursion, so past `MAX_WALKS` bodies a function costs everything and its calls stay where they are. A script close to the
    budget can be pushed over it by what does move. A
    history only at a literal non-negative offset (`close[lag]` raises PINE4006 for a negative `lag` a
    guard may keep out). A call that reads a variable its statement declares or assigns stays; another
    variable of the same name does not count.
  - Nothing moves out of a loop inside an arm or a `while` condition.
  - **Scope**: the script's own statements and the libraries it imports. A lazy `call[]` written
    directly inside a `request.*` expression is not moved (that expression runs on the requested
    series, in the request's own state), so it keeps its old reading, `na` on the bars its branch
    skips; the same expression on the chart is hoisted (`a_lazy_history_directly_inside_a_request_expression_is_not_run_ahead`).
    A variable the request reads is replayed by its slice, hoisted call included.
  - `SYNTHETIC` (`syntax::ast`) starts the name; `Statement::is_synthetic` makes the debugger's
    `hook_before`/`hook_after` skip it and `SourceMap`/`RegionTable` leave it out, so the debugger shows
    no such variable or stop (it can stop where a moved call fails, which only a resource limit does,
    and a breakpoint in a function a moved call runs is hit on bars the guard excludes). The profiler times
    it as the statement it came from, written in the open region (`RegionTable::statement_around`,
    `ProfileRuntime::enter_run_ahead`), without counting an execution; its time goes into the
    statement's next execution (an execution of its own when the bar is cut before the statement
    starts), so Slowest is never below the average. A function is named to the
    profiler by its declaration (`RuntimeFunction::declared_at`), never by its first body statement,
    which may be a synthetic one. Its range starts at the call, unique among declarations in
    `syntax::scopes`.
  - A hoist inside a block runs when the block does, so the history carries over the bars it did not run
    (not measured on TradingView).
  - Not part of the hoist, and still different from Pine: `nz(a, ta.sma(…))` evaluates its second
    argument only when `a` is `na` (`Session::scalar_call`), where Pine evaluates both.
- A run-time failure has no profile (`Profiler::finish`), only the failure, also in Problems.
- Never close a Pine Studio tab or quit over unsaved editor text or retained drafts without the
  `unsaved` flow. Tab close starts `begin_exit(CloseTab)` and cancels close; quit/update restart use
  `DegenViewApp::request_quit` plus the native termination intercept. Failed save cancels exit.
  Don't Save restores saved text and calls `ScriptStore::discard_draft`.
- `pine_studio::library::demo` seeds examples once and on demand from an empty state; deleted demos
  stay deleted. Names = filenames, no “Demo” prefix. Examples: original GPL-compatible work, zero
  diagnostics including warnings.

`src/pine/tests/corpus.rs` uses the optional cached community corpus in `tools/pine-corpus/`. Reduce
failures with original code; never copy corpus scripts into the repository.

## Indicator settings dialog

`ui/pine/settings_dialog.rs` (`PineSettingsDialog`) is the one dialog for an applied script: tabs Inputs (only when the
script has inputs), Style (always; with no styleable output it says so) and Visibility, on the shared `kit::SettingsDialog`
shell. Rules:

- The dialog also opens after an add when the script has other `confirm` inputs (not times or
  prices) that the chart cannot ask for.
- Inputs layout comes from the pure model in `ui/pine/inputs/layout`: inputs sit under their `group`
  heading, inputs with the same `inline` share a line, and a `tooltip` shows as an info icon.
- Edits reach the chart live as a `Preview` (style at once, inputs after they settle, visibility at
  once). Cancel and the shell's X put back `original`; OK keeps the draft as one undo step, and only
  when inputs, style or visibility differ from the original. `Workspace::script_dialog_outcome` is
  the single handler. Autosave, a layout switch and quitting cancel an open dialog.
- Defaults menu: "Reset settings" goes back to the saved default (else no overrides), "Save as
  default" and "Remove my default" write the `pine.defaults` setting (`store/pine_defaults.rs`,
  keyed by script id, portable, last writer wins; a value this build cannot read is never written
  over). A saved default is applied only where a person adds a script (picker, Pine Studio's Add to
  Chart: `apply_saved_default`), never inside `add_pine_instance_to`, so MCP and agent adds run with
  exactly the inputs they pass.
- Style beside the colour: each plot and hline row has a `kit::stroke_well` (the colour popup with
  Thickness 1-4 and Line style) and, on plots, a plot-type button (`ui/pine/plot_type_menu.rs`, the 11
  `PlotKind`s and a Price line switch, and a Connect points switch for Circles and Cross, saved as the plot.N.join override and read from plot(join=)). `ui/pine/style_controls.rs` turns their edits into overrides, keyed
  `{kind}.{id}.{attr}` with `attr` one of `visible`, `color`, `width`, `linestyle`, `plotstyle`,
  `priceline`; a value equal to the script's own is not stored. A colour input that colours a plot
  (`pine/inputs/color_links.rs`: the plot's `color` is that input, a ternary of it or `color.new` of it,
  and the script never reassigns it) shows the same controls on the Inputs tab
  (`inputs_form::show_linked`); picking its colour also drops the linked rows' `color` override so the pick
  shows. A plot whose colour the script sets bar by bar gets a neutral swatch with no colour grid.
- Visibility is `PineInstance.visibility` (the drawings' `Visibility`, default every timeframe). Every
  place that decides "this instance runs and draws" asks `PineInstance::shows_on(timeframe)`; the
  raw `visible` flag is the legend eye. `ui/chart/visibility_form.rs` is shared with the drawing
  Visibility page.

## iCloud Sync

User scripts sync as files via `sync::record::scripts::ScriptSink` (`host::sync::scripts::StoreScriptSink` over `store::scripts::ScriptStore`).
Drafts and revisions never sync; unmodified bundled examples are neither uploaded nor kept over an
incoming same-name script; text being typed is never overwritten (incoming waits in the sync inbox).
Two edits to one script keep both; the loser becomes a conflict-copy script. Sync code writes script
files only through the sink. See [iCloud Sync](../icloud-sync.md).
