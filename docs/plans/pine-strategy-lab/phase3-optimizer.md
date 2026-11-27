# Strategy Lab phase 3: the optimizer (B4) (2026-11-26)

Branch: feat/pine-strategy-lab-optimizer (from ba6f5b68 + 0c3d753e). Source: pine-strategy-lab.html
section 5 item 4 (line 47) and section 6 (line 56: "B4 optimizer, its AI tool, its tab").

## TL;DR

- Pure search model in `src/pine/strategy/optimizer/` (axes, default ranges from `minval`/`maxval`/`step`,
  grid and random combinations, a 2,000 cap, metrics as scores, ranking, in-sample cut, heatmap cells).
- A host runner `src/host/pine/optimize.rs` (beside `batch.rs`): one coordinator thread plus a scoped
  pool of std threads; every run is a `Session` with the job's cancel flag, so Cancel stops mid-run.
- An `Optimizer` view as the 4th segment of the Report tab's switch (Overview / Performance /
  Properties / Optimizer): a form (reusing `inputs::show` with a synthetic schema, as Properties does),
  Run / Cancel with progress, a results table sorted by score, a heatmap when exactly 2 inputs are
  picked, "Apply these inputs", and Monte Carlo on the picked row.
- The assistant gets an `optimize` tool next to `backtest`, with the same options; both backends
  (in-process and Claude Code over MCP) get it through `ToolBox::specs()`.
- Settings are saved per script in `script_preview_optimizer.json` (a third `InputsStore`, local only).
  No SQLite, no store schema, no sync. Results are not saved (run history is phase 4).
- No new crates, no Cargo.toml / Cargo.lock edits. 12 packets, built one at a time by sonnet helpers.
- Release after this phase: MINOR as a release candidate first (spec line 58).

Effort: 12 packets of 30-90 minutes each. Critical path: P1a -> P1b -> P2a -> P2b -> P4a -> P4b -> P5a -> P5b.

### Owner decisions (defaults, owner may change)

- Default metric: Net profit.
- Cap of 2,000 combinations; up to 8 worker threads.
- "Apply these inputs" sets only the preview input values; it does not rewrite the script source.

## Context

- Phase 2 (plan `phase2-backtest.md`, commit ba6f5b68) built: `metrics.rs` (Sharpe, Sortino, sides),
  `properties.rs` (`StrategyProperties`, date range), `Session::override_strategy`,
  `host::pine::run_strategy`, the AI `backtest` tool, and the Report tab's Performance / Properties views.
- The optimizer runs the same strategy many times with different input values over the preview's bars,
  scores each run with one metric and ranks them. It is a lab tool on past bars; the UI and the AI
  answer say so (overfitting caption, out-of-sample column).
- Every packet carries the BUILD ENV AND RULES block below; a helper reads only this plan, its packet,
  and the files its packet names.

### Build env and rules (every packet; helpers follow exactly)

- Git Bash: `export PATH="/c/Users/user/.tools/w64devkit/bin:$HOME/.cargo/bin:$PATH"; export RUSTFLAGS="-L native=C:/Users/user/.tools/mingw-shim"`
- Never `cargo fmt`. Only `rustfmt --edition 2024 <each edited .rs file>`.
- Never run tests with `--ignored`, except the gallery filter named in P6.
- Each packet ends with: `cargo test --lib <packet filter>` green, then `cargo test --lib` green and
  `cargo clippy --all-targets` with no warnings. Print only summaries and failures (pipe through
  `tail -30` or grep `test result|error|warning`), never whole logs.
- One worktree, one `target/`: packets run strictly one after another, never two builds at once.
- No new crates; no `Cargo.toml` / `Cargo.lock` edits; layering rules in `src/layout_tests.rs:87-126`
  (`pine` may not import `host`, `pine_studio`, `ui`, ...).
- UI (AGENTS.md, docs/agent-guides/ui-style.md): never blue (no `kit::ACCENT` on controls), links gray
  (`theme::text_secondary()`, underlined), flat surfaces (no gradients, shadows, lit edges), buttons
  `kit::push_button` / `kit::sheet_button`, menus `kit::fitted_menu` (never `set_min_width`), busy state
  `kit::loading::LoadingIndicator` (never `egui::Spinner`), text sizes only from `kit::size`, colour only
  for data and state (`theme::UP` / `theme::DOWN`, src/ui/theme/mod.rs:340-341).
- Views draw and return actions; they never spawn threads or build channels (docs/agent-guides/core.md:23-29).
- Handoff: at the end append to
  `C:/Users/user/AppData/Local/Temp/claude/9f52d9c16ba5e897/9d63d79c-a53e-44e0-8e43-52510662b085/scratchpad/phase3-handoff.md`
  a block `## <packet id>`: done / NOT done / exact public names added (signatures) / check output
  (test counts, clippy line) / what the next packet must know. Under 20 lines.
- Do not commit unless the caller says so; touch no file outside the packet's list (except the handoff file).

## Verified facts (file:line, at 0c3d753e)

- `host::pine::run_strategy(source, bars, symbol, inputs, properties)` src/host/pine/mod.rs:256; it calls
  `run_script_with` (:208) which compiles every call (`compiler::compile(source, Limits::default(),
  &LibraryRegistry)` :216), builds `Session::new(program, inputs, Limits::default(), None, symbol,
  Some(Box::new(KlineSecurityDataProvider)), visible_range)` (:232-240), `override_strategy` (:241-243),
  `load_history(bars, false, None)` (:246) and returns `(session.output(), failure)`.
- `CompiledProgram` is `#[derive(Clone)]` (src/pine/compiler/program.rs:340); fields `declaration`
  (`DeclarationMetadata`, `script_type`), `input_schema` (:345). No `Rc`/`RefCell` in src/pine/compiler.
- `Session::set_cancellation(Arc<AtomicBool>)` src/pine/runtime/session/mod.rs:249; checked per bar
  (bookkeeping.rs:255-268, error PINE8008 "Evaluation cancelled."). A deadline also applies
  (`Limits::deadline_seconds`, bookkeeping.rs:247). `Session::override_strategy` session/build.rs:219.
- `InputDefinition` program.rs:51-70: `id`, `kind: ValueType`, `control: InputControl`, `default_value`,
  `title`, `min_value`, `max_value`, `step`, `options`, `option_titles`. `InputValue` program.rs:27
  (Int, Float, Bool, String, Color, Source). `InputControl` program.rs:40 (Standard, Price, Symbol, ...).
- `StrategyProperties` (all Option, incl. `date_range: Option<DateRange>`) src/pine/strategy/properties.rs:20;
  `DateRange { from, to }` (:8, from inclusive, to exclusive); `merged` (:78). Phase 2 decision: the date
  range only blocks new entries; the script still runs on every bar.
- `StrategyReport` src/pine/strategy/mod.rs:199: `declared` (:203), `trades` (:204), `net_profit()` (:220),
  `win_rate()` (:245), `profit_factor()` (:253), `return_fraction()` (:276), `max_drawdown() -> (f64, f64)` (:285;
  check which of the pair is money and which the fraction before using it).
- Metrics: `side_metrics(report, Side::All)` metrics.rs:53, `sharpe` :169, `sortino` :183 (None under 2 months).
- Monte Carlo: `MonteCarlo::run(report)` monte_carlo.rs:81; the Report card `simulation_card(ui, report)`
  src/pine_studio/drawer/simulation.rs:64 (caches by trades fingerprint in egui temp data).
- AI: `BacktestTool` src/pine_studio/ai/backtest.rs:28 with `feed()` (:49) and `saved()` (:53);
  `run(source, args, cancel: &AtomicBool)` (:59); `inputs_from(args)` (:110, private), `properties_from(args)`
  (:157, pub). `TOOLS: [Tool; 9]` src/pine_studio/ai/tools.rs:126 (backtest at :147, Kind::Read);
  `ToolBox { profile, backtest, .. }` (:175-181); `label` (:225, backtest :239); dispatch `run` (:275-285);
  `backtest_draft` compiles first and refuses errors (:446-463); tool specs (:640-658); tool-list tests
  tools.rs:749-762 and :1028, cli.rs:398-408; prompt text prompt.rs:162, :182-183, :200-201.
- Claude Code backend gets tools through `PineRunTools` serving `ToolBox::specs()` (src/pine_studio/ai/cli.rs:77, :115-117).
- Preview: `PreviewState::debug_feed(now_ms, light) -> Option<DebugFeed>` src/pine_studio/preview/state.rs:233
  (called as `.debug_feed(crate::model::pine::script::now_ms(), theme::is_light())` in ai/host.rs:752).
  `DebugFeed { bars, symbol, inputs, now_ms, visible_range, theme, label }` src/pine_studio/debug/mod.rs:39.
  `strategy_properties()` preview/source.rs:97; `set_property_values` (:86); `flush_properties` (:103);
  `apply_input_edit` (:72); source change re-reads `input_schema` (:60-68); `script_changed` (state.rs:257-278);
  `tick` (state.rs:280); `properties_store: InputsStore` field preview/mod.rs:166, path fn :191
  (`script_preview_properties.json`), opened state.rs:89.
- `InputsStore` src/pine_studio/inputs.rs:30 (`open`, `inputs`, `set_inputs`); `InputValues` = HashMap<String,
  InputValue> (:17); `prune_values` (:106), `apply_edit` (:120), `show(ui, schema, values) -> Vec<InputEdit>` (:229).
- Properties form pattern: synthetic `InputSchema` + `inputs::show` src/pine_studio/drawer/properties.rs:32-72
  (`definition`, `choice`) and :190-201 (`show`).
- Report tab: `enum ReportView { Overview, Performance, Properties }` drawer/mod.rs:602; `report(ui, visual,
  properties) -> Option<InputValues>` (:615); switch `kit::segments` (:661-674); views (:676-686). Called from
  src/pine_studio/workspace.rs:443-451 and in tests drawer/tabs_tests.rs:185, :414, :463, :520, :571.
- Gallery: `strategy_view_gallery(name, view, values)` drawer/tabs_tests.rs:550 (dark/light x narrow 380 /
  wide 1000, `screen.save`), tests `gallery_of_the_strategy_performance` (:530) and `_properties` (:540),
  `#[ignore = "writes pictures"]`, `DEGENVIEW_GALLERY_DIR` env (tabs_tests.rs:3).
- Thread precedent in host: `host::pine::batch::BatchRun` (src/host/pine/batch.rs:20-58: channel + repaint via
  `egui::Context`); AI thread pattern ai/mod.rs:584-598 (`std::thread::Builder::new().name(..)`).
- Layering: `pine` may not import `host`/`pine_studio`/`ui` (src/layout_tests.rs:104-118); `host` may import
  `pine_studio` (host/pine/mod.rs:23 imports `LibraryRegistry`).
- Storage guide line 9 (docs/agent-guides/storage.md) lists the Pine Studio preview JSON files.

## Decisions (defaults taken; the owner may change them)

1. **Optimizer is the 4th segment of the Report tab** (`ReportView::Optimizer`), not a new `DrawerTab`:
   same place as phase 2's Performance / Properties, the Report already appears only for a strategy, and
   no `library/prefs.rs` (saved drawer tab) change.
2. **Settings per script in `script_preview_optimizer.json`**, a third `InputsStore` with flat keys, saved
   500 ms after an edit like Properties: local only, no SQLite, no store schema, no iCloud. Results are
   not saved (run history is phase 4).
3. **Pure model in `pine::strategy::optimizer`, runner in `host::pine::optimize`**: the model is testable
   without threads; the runner needs `LibraryRegistry` (host). Views never spawn threads (core.md:28).
4. **Threads**: one coordinator thread `strategy-optimizer` + `std::thread::scope` workers =
   `available_parallelism() - 1`, clamped to 1..=8 (one core left for the UI). The coordinator compiles
   once and workers clone `&CompiledProgram` per run (no Rc/RefCell in src/pine/compiler); if the compiler
   rejects `&CompiledProgram` as not Sync, each worker compiles its own copy once instead. Work is handed
   out by an `AtomicUsize` index.
5. **Cancel** sets one `Arc<AtomicBool>` installed on every `Session` (`set_cancellation`), so a long run
   stops mid-history. The AI path gets `&AtomicBool`: a scoped watcher copies it into the job flag every
   50 ms. Dropping a `Job` cancels it.
6. **Cap**: `MAX_COMBINATIONS = 2_000`; a grid over it is refused before anything runs (the message gives
   the count and the cap and suggests wider steps or random search). Random: `samples` default 100,
   1..=2,000, distinct, fixed seed (same settings give the same draws). Each input: at most 100 values.
7. **In-sample / out-of-sample**: `in_sample` percent, default 70, 0 = off, else 50..=90.
   In-sample run = `bars[..cut]`; out-of-sample run = all bars with `date_range.from = bars[cut].open_time`
   (warm-up kept; entries only after the cut; the user's own `to` kept). Ranking uses the in-sample score
   only; the out-of-sample score is shown beside it. With the split on, one combination = 2 runs.
8. **Metrics to maximise**: Net profit (default), Net profit %, Profit factor, Sharpe, Sortino, Win rate,
   Max drawdown (lowest is best: score = minus the fraction), Return / drawdown (net % over drawdown
   fraction). A `None` score sorts after every scored row.
9. **Minimum trades** default 10: rows under it are kept, shown dimmed, ranked after eligible rows, never
   called best.
10. **Base of every run**: the preview's current input values (`DebugFeed.inputs`) with the picked inputs
    replaced, and the saved Properties (`strategy_properties()`), exactly like the backtest tool.
11. **Pickable inputs**: `ValueType` int or float with control Standard or Price, bool (false, true), and any
    input with `options` (each option, in order). Not: free strings, colours, sources, symbol, timeframe,
    session, text area. Default numeric range: `from = max(minval, default/2)`, `to = min(maxval,
    default*2)` (ordered for negatives; default 0 gives `from = minval or 0`, `to = maxval or from + 10*step`),
    `step = step` or (int 1, float (to-from)/10); then the step is widened so the default range has at
    most 10 values. Ints round; floats snap to the step decimals (never 0.30000000000000004).
12. **Monte Carlo on the pick**: selecting a row starts a one-run pick job over all bars (no cut, the
    user date range) with that row inputs; its report feeds the existing `simulation_card` and a
    one-line summary. Rows keep only figures, never whole reports (2,000 reports would be large).
13. **"Apply these inputs"** writes the row values over the preview input values (new
    `PreviewState::set_input_values`): the chart reruns and they are saved like an Inputs edit; the Inputs
    tab Reset undoes it.
14. **AI `optimize` tool**: `Kind::Read`, same options as the tab, default search grid; returns the top 10
    rows, counts, timing and the best inputs as a JSON object the model can pass to `backtest`. It reads
    the bars and saved Properties through `BacktestTool::feed()` / `saved()`, so `with_bars` /
    `with_properties` need no change. It changes nothing in the editor or the Optimizer tab.
15. **Heatmap** only with exactly two picked inputs; cells coloured by in-sample score (`theme::UP` with
    alpha from rank: best strongest, fading to the card fill); rows with net loss tinted `theme::DOWN`
    faintly; empty or ineligible cells only the hairline. Hover shows values and score; click selects.
16. **Stale results**: when the source changes after a run, results stay with a caption "Run on an earlier
    version of the script"; a script switch clears them and cancels a running job.
17. **Changelog**: `changes/strategy-lab-optimizer.md`, one line `new: ...` (P7).

## Data model (P1a, P1b: `src/pine/strategy/optimizer/`)

- `optimizer/mod.rs`: `pub mod score; pub mod space;` + re-exports; consts `MAX_COMBINATIONS: usize = 2_000`,
  `MAX_VALUES_PER_INPUT: usize = 100`, `DEFAULT_SAMPLES: usize = 100`, `DEFAULT_MIN_TRADES: usize = 10`,
  `DEFAULT_IN_SAMPLE: u8 = 70`, `SEED: u64 = 0x5DEE_CE66_D1CE_B00C`.
- `space.rs`:
  - `enum Range { Numeric { from: f64, to: f64, step: f64, int: bool }, List(Vec<InputValue>) }` with
    `fn values(&self) -> Result<Vec<InputValue>, SpaceError>` (inclusive `to` within step/1e6; step <= 0,
    from > to or non-finite gives an error; more than `MAX_VALUES_PER_INPUT` values gives an error).
  - `struct Axis { id: String, title: String, range: Range }`.
  - `fn pickable(def: &InputDefinition) -> bool`, `fn default_range(def: &InputDefinition) -> Option<Range>`
    (decision 11).
  - `enum Search { Grid, Random { samples: usize } }`.
  - `fn combination_count(axes: &[Axis], search: Search) -> Result<usize, SpaceError>` (grid: product with
    `checked_mul`, overflow counts as over the cap; random: min(samples, grid size)) and
    `fn combinations(axes, search) -> Result<Vec<Vec<InputValue>>, SpaceError>`: grid in odometer order (last
    axis fastest); random draws distinct index tuples with a local splitmix64 stream seeded `SEED` (copy the
    small `Stream` of monte_carlo.rs:149-165; no `rand` crate), sorted by grid order afterwards.
  - `#[derive(thiserror::Error, Debug, Clone, PartialEq)] enum SpaceError { NoInputs, EmptyRange(String),
    BadStep(String), TooManyValues { id: String, count: usize }, TooMany { count: usize, cap: usize } }`; the
    messages are what the user and the model read, e.g. "2,400 combinations; the cap is 2,000. Use wider
    steps or random search."
- `score.rs`:
  - `enum Metric { NetProfit, NetPercent, ProfitFactor, Sharpe, Sortino, WinRate, MaxDrawdown,
    ReturnOverDrawdown }` with `const ALL: [Metric; 8]`, `key()` (snake_case: `net_profit`, `net_percent`,
    `profit_factor`, `sharpe`, `sortino`, `win_rate`, `max_drawdown`, `return_over_drawdown`), `title()`
    (Net profit, Net profit %, Profit factor, Sharpe, Sortino, Win rate, Max drawdown, Return / drawdown),
    `from_key(&str) -> Option<Metric>`.
  - `struct Figures { trades: usize, net_profit: f64, net_percent: f64, profit_factor: Option<f64>,
    max_drawdown: f64, max_drawdown_fraction: f64, win_rate: Option<f64>, sharpe: Option<f64>,
    sortino: Option<f64> }`; `Figures::of(&StrategyReport)` (closed trades count = `report.trades.len()`);
    `Metric::score(&Figures) -> Option<f64>` (non-finite becomes None).
  - `struct Row { index: usize, values: Vec<InputValue>, in_sample: Result<Figures, String>,
    out_of_sample: Option<Result<Figures, String>> }` (`index` = position in the combination list).
  - `fn rank(rows: &[Row], metric: Metric, min_trades: usize) -> Vec<usize>`: positions into `rows` in this
    order: eligible (ok, trades >= min, score Some) by score desc then `index`; scored but under min trades;
    unscored; failed. `fn is_eligible(row, metric, min_trades) -> bool`.
  - `fn in_sample_cut(bar_count: usize, percent: u8) -> Option<usize>`: None for 0, or when either side would
    hold fewer than 2 bars; else `bar_count * percent / 100`.
  - `fn heatmap(rows: &[Row], axes: &[Axis], metric: Metric, min_trades: usize) -> Option<Heatmap>`: Some only
    for exactly 2 axes; `Heatmap { xs: Vec<InputValue>, ys: Vec<InputValue>, cells: Vec<Option<Cell>> }`,
    `Cell { score: f64, row: usize, net_profit: f64 }`, row-major with y outer; only eligible rows fill cells.

## Threading and cancel (P2a, P2b: `src/host/pine/optimize.rs`)

- Refactor in src/host/pine/mod.rs: split `run_script_with` (:208-251) so the part after compiling is
  `pub(crate) fn run_compiled(program: CompiledProgram, bars: &[Kline], symbol: &SymbolInfo, inputs:
  &HashMap<String, InputValue>, properties: Option<&StrategyProperties>, cancel: Option<Arc<AtomicBool>>)
  -> (VisualOutput, Option<Diagnostic>)` (visible range None). `run_script_with` keeps its behaviour by
  compiling and calling it. Existing tests in host/pine/mod.rs must stay green unchanged.
- `pub struct Request { source: String, bars: Arc<Vec<Kline>>, symbol: SymbolInfo, base_inputs:
  HashMap<String, InputValue>, properties: StrategyProperties, axes: Vec<Axis>, search: Search, metric:
  Metric, min_trades: usize, in_sample: u8 }`.
- `#[derive(thiserror::Error)] pub enum OptimizeError { NoBars, NotAStrategy, Compile(String),
  Space(#[from] SpaceError), Cancelled, CouldNotStart }` (messages in plain words).
- `pub struct Progress { done: usize, total: usize, failed: usize }`; `pub struct Summary { rows: Vec<Row>,
  total: usize, runs: usize, failed: usize, elapsed: Duration, cut_time: Option<i64>, cancelled: bool }`.
- `pub fn run(request: &Request, cancel: &AtomicBool, on_row: &(dyn Fn(&Row, Progress) + Sync)) ->
  Result<Summary, OptimizeError>` (blocking):
  1. bars empty -> NoBars; compile once on the calling thread: errors -> Compile(first error message);
     `declaration.script_type != ScriptType::Strategy` -> NotAStrategy; build combinations (Space errors).
  2. `stop = Arc::new(AtomicBool::new(false))`; `next = AtomicUsize::new(0)`; `std::thread::scope`: a
     watcher thread loops `while !finished { if cancel.load() { stop.store(true) } sleep(50ms) }`; before
     spawning anything copy `cancel` into `stop` (`stop = AtomicBool::new(cancel.load())`), and workers check
     `stop || cancel` on each `fetch_add` (so a pre-set cancel is deterministic, not racy); inside the scope
     join the worker handles first, then set `finished`, and only then let the scope end (the watcher loops on
     `!finished`, so ending the scope earlier hangs);
     `workers` threads each: `program = compile(..)` once (or a clone of the coordinator program passed by
     reference: `CompiledProgram` has no Rc, so `&program` is Sync; prefer `program.clone()` per run), then
     loop `i = next.fetch_add(1)` until `i >= total` or `stop`; inputs = base with the combination values set
     by axis id; in-sample: `run_compiled(program.clone(), &bars[..cut], ..)`; out-of-sample (cut Some):
     `run_compiled(program.clone(), &bars, .., properties with date_range.from = max(user.from, cut time),
     date_range.to kept)` (cut time = `bars[cut].open_time`; never earlier than the user's own start); a PINE8008 failure while `stop` is set means cancelled (drop the row, do not count
     as failed); other failures -> `Err(message)` in the row; push rows into a `Mutex<Vec<Row>>` (short
     lock) and call `on_row` outside the lock.
  3. Sort rows by `index`; `cancelled = stop.load()`; return Summary (partial rows when cancelled).
- `fn worker_count() -> usize { available_parallelism().map_or(2, |n| n.get()).saturating_sub(1).clamp(1, 8) }`.
- `pub struct Job { events: Receiver<Event>, cancel: Arc<AtomicBool> }`, `pub enum Event { Row(Row,
  Progress), Done(Result<Summary, OptimizeError>) }`; `pub fn start(request: Request, repaint: egui::Context)
  -> Result<Job, OptimizeError>` spawns `std::thread::Builder::new().name("strategy-optimizer")` that calls
  `run(&request, &flag, ..)` sending events and calling `repaint.request_repaint()` (at most every 100 ms for
  rows, always for Done). `Job::events(&self) -> impl Iterator<Item = Event> + '_` (try_iter),
  `Job::cancel(&self)`, `impl Drop for Job` sets cancel.
- `pub struct PickJob { pending: Pending<Result<StrategyReport, String>>, cancel: Arc<AtomicBool> }`, backed by
  `service::work_queue::start(...)` (docs/agent-guides/core.md:23-29) plus the `Arc` cancel flag; and `pub fn
  start_pick(request: &Request, values: &[InputValue], repaint) -> PickJob`: one run of all bars (no cut)
  with the user Properties; Drop cancels; `PickJob::result(&self) -> Option<Result<StrategyReport, String>>`.

## UI (P4a, P4b, P5a-P5c)

- **State (P4a types, P4b behaviour; new `src/pine_studio/optimizer.rs`, not a view)**: `pub struct OptimizerPanel { store:
  InputsStore, values: InputValues, dirty_at: Option<Instant>, job: Option<Job>, rows: Vec<Row>, order:
  Vec<usize>, axes: Vec<Axis>, metric: Metric, min_trades: usize, progress: Option<Progress>, outcome:
  Option<Result<RunNote, String>>, selected: Option<usize>, pick: Option<PickJob>, picked: Option<Result<
  StrategyReport, String>>, stale: bool }` held as a field `optimizer` of `PreviewState` (preview/mod.rs).
  - Settings are `InputValues` with flat keys, edited through a synthetic schema:
    `metric` (String choice of `Metric::key`), `search` (`grid` / `random`), `samples` (Int, 1..=2000),
    `min_trades` (Int, 0..=1000), `in_sample` (Int 0 or 50..=90), and per pickable script input `<id>`:
    `opt:<id>` (Bool, default false), `from:<id>` / `to:<id>` / `step:<id>` (Float; Int inputs use Int)
    for numeric ranges; list and bool inputs have only `opt:<id>`. Defaults come from `default_range`.
  - `pub fn schema(script: &InputSchema) -> InputSchema` (groups: "Search", then one group per pickable input
    titled with its title or id), `pub fn request_parts(script: &InputSchema, values: &InputValues) ->
    Result<(Vec<Axis>, Search, Metric, usize, u8), SpaceError>`, `pub fn estimate(..) -> Result<(usize,
    usize), SpaceError>` (combinations, runs).
  - `pub enum Action { Edit(InputValues), Run, Cancel, Select(usize), Apply(usize) }` and
    `pub struct View<'a> { schema: InputSchema, values: &'a InputValues, estimate: Result<(usize, usize),
    String>, running: Option<Progress>, outcome: Option<&'a Result<RunNote, String>>, rows: &'a [Row], order:
    &'a [usize], axes: &'a [Axis], metric: Metric, min_trades: usize, heatmap: Option<Heatmap>, selected:
    Option<usize>, pick: PickView<'a>, stale: bool, can_run: Result<(), &'static str> }`,
    `enum PickView<'a> { None, Running, Ready(&'a StrategyReport), Failed(&'a str) }`.
  - `RunNote { total, runs, failed, elapsed, cut_time, cancelled }` for the line under the table.
  - `View`, `PickView`, `RunNote` and their fields are `pub(crate)` (the drawer module reads them).
  - `Select(usize)`, `Apply(usize)`, `selected` and the heatmap `Cell.row` are all positions in
    `OptimizerPanel.rows`, which is append-only and never re-sorted on Done (only `order` changes).
- **View (P5a-P5c, `drawer/optimizer.rs`, `drawer/optimizer_results.rs`, `drawer/optimizer_heatmap.rs`)**,
  inside the Report scroll under the segment switch, top to bottom:
  1. Form: `inputs::show(ui, &view.schema, view.values)`; edits are applied with `inputs::apply_edit` on a
     clone and returned as `Action::Edit(next)` (same as drawer/properties.rs:190-201).
  2. A row: the estimate as caption text (`"240 combinations \u{b7} 480 runs"`) or the SpaceError message in
     `theme::DOWN` caption; at the right `kit::push_button(ui, None, "Run", enabled)` (disabled when the estimate fails or
     `can_run` is Err, with its reason as hover text: "The preview has no bars yet", "The script is not a
     strategy"); while running: a 14 pt `LoadingIndicator`, `"Running 312 of 2,000 \u{b7} 1 failed"` and
     `kit::push_button(ui, None, "Cancel", true)`.
  3. Under it after a run: `RunNote` caption ("2,000 combinations in 41 s \u{b7} in-sample to 2024-03-01 \u{b7}
     3 failed" / "Cancelled after 312 of 2,000"); the stale caption (decision 16); and a fixed caption "Best
     past results can be luck: check the out-of-sample column and the Monte Carlo before trusting them."
  4. Heatmap card (P5c) when `view.heatmap` is Some, else nothing (with 1 or 3+ axes a caption "Pick exactly
     two inputs to see a heatmap.").
  5. Results card (P5b): header row then at most 100 rows (`MAX_ROWS_SHOWN`) in `view.order`: columns `#`,
     one per axis (axis title), metric title (in-sample score), `Out-of-sample` (only when the split is on),
     `Trades`, `Net profit`, `PF`, `Max DD`; numbers with the drawer formatters used in drawer/performance.rs
     (`money`, `percent`, `ratio`); ineligible rows in `text_secondary`; failed rows show the message in
     the first value column; the selected row on `theme::card_fill` plate (no accent); click = `Select`.
     Under the card: "N more not shown" when cut.
  6. Selected row card: its inputs as `title = value` text, `kit::push_button(ui, None, "Apply these inputs", true)` ->
     `Action::Apply(pos)`, and below: `PickView::Running` -> small LoadingIndicator + "Running these inputs
     on every bar"; `Ready(report)` -> one line (trades, net, PF, max DD over all bars) and
     `simulation::simulation_card(ui, report)` (drawer/simulation.rs:64, make it `pub(super)` if needed);
     `Failed(msg)` -> caption.
- **Empty states**: script with no pickable inputs -> intro text "This strategy has no number, true/false or
  list inputs to optimize." and no Run; nothing ticked -> estimate shows `SpaceError::NoInputs` message
  "Tick at least one input to optimize."; never-run -> only form and Run.
- **Wiring**: `drawer::report(ui, visual, properties, optimizer: Option<&optimizer::View>) -> ReportOutput`
  with `pub struct ReportOutput { pub properties: Option<InputValues>, pub optimizer: Vec<optimizer::Action>
  }`; the segment shows only when `optimizer` is Some. workspace.rs:443-451 builds the View from
  `preview.borrow()` (needs `preview.input_schema`, `debug_feed` availability, the strategy flag), then
  applies `ReportOutput` with `preview.borrow_mut()`: `Edit` -> `optimizer.set_values`; `Run` ->
  `PreviewState::start_optimizer(&mut self, ctx)` (uses `applied_source`; builds Request from `debug_feed(now_ms(), theme::is_light())`,
  `strategy_properties()`, the panel settings); `Cancel`; `Select(pos)` -> sets selected and starts a
  PickJob; `Apply(pos)` -> `set_input_values(base merged with row values)`.
- `PreviewState::tick` (state.rs:280) calls `optimizer.poll()` (drains Job events, re-ranks, polls the pick,
  flushes settings after 500 ms); `script_changed` (state.rs:257) calls `optimizer.switch_script(id)` (drops
  job and pick, clears rows, loads settings); the source change branch (source.rs:60-68) sets `stale = true`
  when rows exist.

## AI tool `optimize` (P3)

- New `src/pine_studio/ai/optimize.rs`: `pub fn run(source: &str, args: &Value, feed: Option<&DebugFeed>,
  saved: &StrategyProperties, cancel: &AtomicBool) -> Outcome` (stateless; called from `ToolBox` with
  `self.backtest.feed()` and `self.backtest.saved()`).
- Arguments (JSON schema in tools.rs `spec`):
  - `inputs` (object, required): input id -> `{"from": n, "to": n, "step": n}` or `{"values": [..]}`; an
    empty object `{}` means its default range (decision 11). Unknown or unpickable id -> error that lists the
    pickable inputs with their default ranges, so the model can retry.
  - `metric` (enum of `Metric::key`, default `net_profit`), `search` (`grid` | `random`, default `grid`),
    `samples` (integer, random only, default 100), `min_trades` (default 10), `in_sample_percent` (0 or
    50-90, default 70).
  - the property arguments of `backtest` (`properties_from`, backtest.rs:157), merged over `saved`.
- Flow: no feed -> same error text as backtest; `library(` -> same; parse; build `Request` (base inputs
  `feed.inputs`); `host::pine::optimize::run(&request, cancel, &|_, _| {})`; errors become `Outcome::error`
  with the `OptimizeError` / `SpaceError` message; cancelled -> `Outcome::error("Stopped.")`.
- Answer text (bounded by `cap` in tools.rs): a header "Optimized 2 inputs over 240 combinations (480 runs,
  0 failed, 12.4 s) on BTCUSDT \u{b7} 1D. Ranked by Net profit on the first 70 % of bars (to 2024-03-01);
  out-of-sample is the rest."; the top 10 eligible rows, one line each: rank, `id=value` pairs, score,
  out-of-sample score, trades, net, PF, max DD; "Rows with fewer than 10 trades are not ranked: 37."; "Best
  inputs: {"fast": 9, "slow": 34}" (serde_json of the best row) and a closing reminder "These are past
  results on these bars; check out-of-sample before trusting them." Summary line: "Optimized the draft
  \u{b7} 240 combinations \u{b7} best net 1,234.50".
- ToolBox (tools.rs): `TOOLS` becomes `[Tool; 10]` with `optimize` (Kind::Read) right after `backtest`;
  `label`: "Optimizing N inputs" (count of keys in `inputs`, else "Optimizing the draft"); dispatch
  `"optimize" => self.optimize_draft(&call.input, cancel)` which compiles first exactly like `backtest_draft`
  (:446-463) with the message "The draft has errors, so it cannot be optimized. Fix them first:".
- Tests to update for the new name: tools.rs:749-756 (`reading` list), tools.rs:1028 (the comma list),
  cli.rs:398-408; prompt.rs:162, :182-183, :200-201 mention `optimize` beside `backtest` ("to tune inputs,
  `optimize`, then confirm the best with `backtest`"). Check: `grep -n "backtest" src/pine_studio/ai/*.rs`
  for other lists before finishing.

## Packets

Order (one at a time, shared `target/`): P1a -> P1b -> P2a -> P2b -> P3 -> P4a -> P4b -> P5a -> P5b -> P5c -> P6 -> P7.
Every packet: BUILD ENV AND RULES above; finish with the packet filter, then `cargo test --lib` and
`cargo clippy --all-targets` clean; rustfmt only edited files; append the handoff block.

### P1a: search space (pure)

- Goal: axes, default ranges, value lists, grid and random combinations, the cap.
- Files: new `src/pine/strategy/optimizer/mod.rs`, new `src/pine/strategy/optimizer/space.rs`,
  `src/pine/strategy/mod.rs` (add `pub mod optimizer;` after line 8).
- Steps: write `mod.rs` consts and `pub mod space;` (add `pub mod score;` in P1b); implement `space.rs` per
  the Data model section; `pickable` reads `def.kind` (look up `ValueType` variants in
  src/pine/compiler/program.rs or its types module with grep `enum ValueType`), `def.control`, `def.options`.
- Hard part: float stepping without drift (compute `from + i*step`, round to the step decimals, never add
  repeatedly) and the inclusive end.
- Tests (in space.rs): default range for `input.int(20, minval=1)` = 10..=40 widened to at most 10 values;
  with `maxval=25`; float `input.float(0.5, step=0.1)`; default 0; negative default; bool gives
  [false, true]; options list kept in order; free string not pickable; grid order (last axis fastest) and
  count; 50x50 grid -> TooMany { count: 2500, cap: 2000 }; random 100 of 2,500 gives 100 distinct tuples,
  the same on a second call; random samples above the grid size gives the whole grid; 0.1 step from 0.1 to
  0.3 gives exactly [0.1, 0.2, 0.3].
- Check: `cargo test --lib pine::strategy::optimizer`.
- Done when: tests green, `pine` imports nothing from host/pine_studio/ui (layout test green).

### P1b: scores, ranking, cut, heatmap (pure)

- Goal: `score.rs` per the Data model section.
- Files: new `src/pine/strategy/optimizer/score.rs`, `src/pine/strategy/optimizer/mod.rs` (add `pub mod score;`).
- Steps: `Figures::of` from `StrategyReport` methods (mod.rs:220-285) and `metrics::{sharpe, sortino}`;
  read `max_drawdown` (mod.rs:285) to see which tuple element is the fraction; `Metric::score`; `rank`;
  `in_sample_cut`; `heatmap`.
- Hard part: ranking order and ties (stable by `index`) and None/NaN handling.
- Tests: build reports with the helper style of metrics.rs:207-245 (copy, do not import test-private fns);
  each metric score on one known report; MaxDrawdown prefers the smaller drawdown; rank puts under-min rows
  after eligible rows and failures last; ties ordered by index; `in_sample_cut(100, 70) == Some(70)`,
  `(100, 0) == None`, `(3, 90) == None`; heatmap of a 3x2 grid places each row in its cell and leaves
  ineligible cells None; heatmap with 1 or 3 axes is None.
- Check: `cargo test --lib pine::strategy::optimizer`.

(P1a note: `ValueType` is in src/pine/syntax/token.rs:7.)

### P2a: blocking runner with a thread pool (host)

- Goal: `run_compiled` refactor and `host::pine::optimize::run` per the Threading section.
- Files: `src/host/pine/mod.rs` (add `pub mod optimize;` after line 9; extract `run_compiled` from
  `run_script_with` :208-251), new `src/host/pine/optimize.rs` (Request, OptimizeError, Progress, Summary,
  `run`, `worker_count`).
- Steps: refactor first and run `cargo test --lib host::pine` (must stay green before going on); then write
  `run` with `std::thread::scope`, `AtomicUsize` work index, `Mutex<Vec<Row>>` (lock with `crate::lock::lock`
  as host/pine/mod.rs:11 does), a watcher thread for the borrowed cancel flag, `Session::set_cancellation`
  through `run_compiled`.
- Hard part: correct cancel semantics (stop between runs and mid-run; a cancelled run is not a failure) and
  the out-of-sample `date_range` merge (`from` = max(user `from`, cut bar open time), `to` = the user value).
- Tests (in optimize.rs, fixture: the `CROSS` strategy and `feed(count)` bars of
  src/pine_studio/ai/backtest.rs:371-400, copied): a 1-axis grid `len` 3..=7 gives 5 rows whose in-sample
  figures equal `run_strategy` on `bars[..cut]` with the same input; split off (`in_sample = 0`) gives
  `out_of_sample == None`; split on gives Some and the out-of-sample run has no trade entered before the cut
  time; an indicator source gives NotAStrategy; a syntax error gives Compile; empty bars give NoBars; a grid
  over the cap gives Space(TooMany) without running; a cancel flag already set returns `cancelled = true`
  with fewer than all rows; `worker_count()` is within 1..=8; rows come back sorted by index.
- Check: `cargo test --lib host::pine`.
- Done when: host::pine tests (old and new) green; no new `unsafe`; no crate added.

### P2b: background job and pick job (host)

- Goal: `Job`, `Event`, `start`, `PickJob`, `start_pick` per the Threading section.
- Files: `src/host/pine/optimize.rs` only.
- Steps: `start` validates cheaply first (bars non-empty, combination count within cap) so the UI gets an
  immediate Err, then spawns the named thread; repaint throttle: `on_row` runs on several workers, so keep the last repaint time as an `AtomicU64` of ms (or a `Mutex<Instant>` locked with `crate::lock::lock`), not a thread-local `Instant`; `Drop`
  sets the flag; `PickJob` spawns a `service::work_queue::start` task (not a hand-made thread) running `run_compiled` over all bars with the
  row values and the user Properties.
- Hard part: no deadlock or leaked thread when the `Job` is dropped mid-run (receiver gone: `send` errors are
  ignored and the thread ends at the next run because the flag is set).
- Tests: with `egui::Context::default()` as repaint: `start` then drain `events()` in a loop with a 10 s
  timeout until Done: row count matches; dropping a Job of a 500-combination grid returns quickly (the
  thread ends: join through a returned test hook or check Done never arrives and the flag is set);
  `start_pick` gives a report whose trade count equals `run_strategy` over all bars with those inputs.
- Check: `cargo test --lib host::pine::optimize`.

### P3: the assistant `optimize` tool

- Goal: AI tool per the AI tool section, for both backends.
- Files: new `src/pine_studio/ai/optimize.rs`, `src/pine_studio/ai/mod.rs` (add
  `pub(in crate::pine_studio) mod optimize;` beside `mod backtest;` at :10), `src/pine_studio/ai/tools.rs`,
  `src/pine_studio/ai/cli.rs` (test list :398-408), `src/pine_studio/ai/prompt.rs` (:162, :182-183, :200-201).
- Steps: do not reuse `inputs_from` (optimize parses its own `inputs` ranges); reuse
  `properties_from` (pub, backtest.rs:157) and the `date_text` helper (`pub(in crate::pine_studio) fn date_text(ms)` at src/pine_studio/ai/backtest.rs:225; not used by drawer/properties.rs; reachable from ai/optimize.rs) for the
  cut date; build `Range` from the args (int inputs: round from/to/step; Bool/List: `values`); call
  `host::pine::optimize::run`.
- Hard part: argument validation with messages the model can act on, and keeping the answer small.
- Tests (in optimize.rs, fixture CROSS + feed as in backtest.rs tests): a grid on `len` answers with "Best
  inputs:" and 5 combinations; no feed -> the no-bars error; unknown input -> error listing `len` with its
  default range; grid over the cap -> error naming the cap; `metric: "sharpe"` accepted, `"foo"` -> error
  listing the keys; cancel flag set -> "Stopped."; a draft with errors (through `ToolBox::run`) -> "cannot be
  optimized"; tool lists (tools.rs, cli.rs) include `optimize` right after `backtest`.
- Check: `cargo test --lib pine_studio::ai`.

### P4a: optimizer pure parts (pine_studio, `optimizer.rs` only, no UI)

- Goal: settings schema, `request_parts`, `estimate`, the `OptimizerPanel` struct, `View` / `PickView` / `Action` / `RunNote` types (all `pub(crate)`), and `#[cfg(test)] pub(crate) fn sample_view(scene) -> (OptimizerPanel, ...)` that builds rows without running anything (P5a and P5b/P5c tests and P6 use it).
- Files: new `src/pine_studio/optimizer.rs`, `src/pine_studio/mod.rs` (add `pub(crate) mod optimizer;` with the other module lines). Nothing else.
- Depends on: P1a, P1b, P2b. Tests: the schema, `request_parts`, `estimate` and `sample_view` tests below (not the poll / switch_script / round-trip ones).
- Check: `cargo test --lib pine_studio::optimizer`.

### P4b: OptimizerPanel behaviour and PreviewState wiring

- Goal: `poll` / pick / flush on `OptimizerPanel`, the store file, and the preview wiring. Depends on P4a.
- Files: `src/pine_studio/optimizer.rs` (methods), `src/pine_studio/preview/mod.rs` (field `optimizer: OptimizerPanel` beside
  `properties_store` :166; `fn optimizer_path()` beside :191 -> `script_preview_optimizer.json`),
  `src/pine_studio/preview/state.rs` (construct at :89, `optimizer.switch_script(id)` in `script_changed`
  :257, `optimizer.poll()` in `tick` :280), `src/pine_studio/preview/source.rs` (`set_input_values(values)`
  next to `apply_input_edit` :72: prune against `input_schema`, `card.set_pine_inputs`, mark
  `inputs_dirty_at`; `start_optimizer(&mut self, ctx: &egui::Context)` (the only signature; uses `applied_source`) that builds the Request from
  `debug_feed(now_ms(), theme::is_light())`, `applied_source`, `strategy_properties()` and the panel
  settings; stale flag in the source branch :60-68).
- Steps: the settings schema reuses `definition` / `choice` style of drawer/properties.rs:32-68 (copy the two
  small helpers into optimizer.rs; do not make the drawer ones pub); keys as in the UI section; prune
  settings against the schema of the current script inputs on every `schema` change (`inputs::prune_values`);
  `poll` drains `Job::events`, appends rows, recomputes `order` with `score::rank` only when rows changed,
  stores the Summary as `RunNote` on Done, then drops the Job; selection starts a `PickJob` (dropping the
  previous one); save settings 500 ms after the last edit like `flush_properties` (source.rs:103).
- Hard part: settings encoding that survives script edits (pruned keys, a range whose input changed type is
  reset to its default) and the poll / pick lifecycle.
- Tests (in optimizer.rs; the schema / `request_parts` / `estimate` ones belong to P4a, the rest to P4b): schema of the CROSS script has a Search group and a `len` group with
  `opt:len`, `from:len`, `to:len`, `step:len` defaulting to the decision 11 range; `request_parts` with
  `opt:len = true` gives one axis; nothing ticked gives `SpaceError::NoInputs`; estimate of a 2-input grid
  equals the product and doubles runs with the split on; settings round-trip through an `InputsStore` on a
  temp path (`std::env::temp_dir()` + unique name; delete after); `switch_script` clears rows; a full
  panel run on CROSS bars through `start` then `poll` in a loop (10 s timeout) fills `rows` and `order`.
- Check: `cargo test --lib pine_studio::optimizer` and `cargo test --lib pine_studio::preview`.

### P5a: Optimizer segment, form, Run / Cancel, progress (view)

- Goal: `ReportView::Optimizer`, the new `report` signature, the form and the run row; workspace wiring.
- Files: new `src/pine_studio/drawer/optimizer.rs` (add `mod optimizer;` to drawer/mod.rs :5-17),
  `src/pine_studio/drawer/mod.rs` (enum :602, `report` :615 -> `ReportOutput`, segments :661-674, match
  :676-686), `src/pine_studio/drawer/tabs_tests.rs` (callers :185, :414, :463, :520, :571 pass `None` and
  read `.properties`), `src/pine_studio/workspace.rs` (:443-451: build `View`, apply `ReportOutput`).
- Steps: `pub(super) fn show(ui: &mut Ui, view: &View) -> Vec<Action>`: the form (UI item 1), the run row
  (item 2), the run note and captions (item 3); leave results and heatmap out (P5b and P5c add
  their calls). The segment is listed only when
  `optimizer` is Some. Action handling in workspace.rs exactly as the UI section "Wiring".
- Hard part: borrow order in workspace.rs (build the View under `preview.borrow()`, collect actions, drop the
  borrow, then `preview.borrow_mut()` to apply them, as done for `edited` at :444-450).
- Tests (tabs_tests.rs): the Optimizer segment draws for the CROSS-like `dated_strategy()` visual with a
  View built from `optimizer::sample_view` (P4a) at 380 and 1000 wide without panicking and without the
  content overflowing the width (follow the size checks of the existing report tests); clicking Run in a
  `Screen` frame returns `Action::Run` (use the egui event pattern of tabs_tests.rs:423-470).
- Check: `cargo test --lib pine_studio::drawer` and `cargo test --lib pine_studio::workspace`.

### P5b: results table, selection, Apply, Monte Carlo on the pick (view)

- Goal: UI items 5 and 6.
- Files: new `src/pine_studio/drawer/optimizer_results.rs` (add `mod optimizer_results;` to drawer/mod.rs),
  `src/pine_studio/drawer/optimizer.rs` (call it), `src/pine_studio/drawer/simulation.rs` (only if
  `simulation_card` needs wider visibility; it is `pub(super)` at :64, which already reaches siblings).
- Steps: column layout like drawer/performance.rs `table` / `header_row` / `data_row` (:211-300): fixed right
  edges, `kit::text` with `kit::size::CAPTION` headers in `text_secondary`; reuse the formatting helpers by
  copying them (they are private in performance.rs); `MAX_ROWS_SHOWN = 100`; row hit area = full width,
  click -> `Select(pos)`; selected card with "Apply these inputs" -> `Apply(pos)` and the pick states.
- Hard part: a readable table with a variable number of axis columns at 380 px (narrow: hide `PF` and
  `Max DD`, keep `#`, axes, score, out-of-sample, trades, net).
- Tests: pure fn `columns(width, axes, split) -> Vec<Column>` drops PF and Max DD under 600 px and never
  exceeds the width; formatting of a failed row; ineligible rows drawn dimmed (check the colour chosen by a
  pure `row_tone(row, metric, min_trades)` helper).
- Check: `cargo test --lib pine_studio::drawer`.

### P5c: heatmap (view)

- Goal: UI item 4 (decision 15).
- Files: new `src/pine_studio/drawer/optimizer_heatmap.rs` (add `mod optimizer_heatmap;` to drawer/mod.rs),
  `src/pine_studio/drawer/optimizer.rs` (call it).
- Steps: `pub(super) fn show(ui, heatmap: &Heatmap, axes: &[Axis], metric, selected) -> Option<Action>`:
  a card (`kit::card_frame` as the other Report cards) with the x axis title on top and the y axis title at
  the left, value labels on both edges (thin out labels to fit: every k-th), cells painted with
  `ui.painter().rect_filled` in a grid sized `min(28, available / count)` px, colour from a pure
  `cell_tone(score, best, worst, net_profit) -> Color32` (UP with alpha 40..=220 by normalised score;
  faint DOWN when net profit < 0; None -> nothing but a hairline `theme::border()` grid), the selected cell
  outlined with `theme::text_primary()` 1 px; hover tooltip "fast = 9 \u{b7} slow = 34 \u{b7} Net profit
  1,234.50"; click -> `Action::Select(cell.row)`. No legend gradient bar (flat style): a caption "Darker is
  better" under the card.
- Hard part: label thinning and cell size so up to 100 x 100 cells fit at 380 px (cells may shrink to 3 px;
  under 3 px show the caption "Too many values for a heatmap; narrow the ranges." instead).
- Tests: pure `cell_tone` monotonic in score and transparent for None; pure `layout(width, xs, ys) ->
  Layout` gives cell size and label stride that fit 380 and 1000 px; a 2-axis View draws in a `Screen`
  frame and a click on a cell returns `Select` of that cell row.
- Check: `cargo test --lib pine_studio::drawer`.

### P6: gallery pictures and size checks

- Goal: pictures of the Optimizer view to look at, in both themes and widths.
- Files: `src/pine_studio/drawer/tabs_tests.rs` only (uses `optimizer::sample_view`, added in P4a; P6 adds no helper).
- Steps: add `#[test] #[ignore = "writes pictures"] fn gallery_of_the_strategy_optimizer()` modelled on
  `strategy_view_gallery` (:550-580) with `ReportView::Optimizer` and three scenes: `optimizer-idle` (form,
  estimate, Run), `optimizer-running` (progress line, 40 rows so far), `optimizer-results` (2 axes, 48 rows,
  heatmap, a selected row with a Ready pick report from `dated_strategy()` so the Monte Carlo card shows);
  each in dark/light x narrow 380 / wide 1000, saved as `strategy-optimizer-<scene>-<size>-<theme>`.
- Render: `DEGENVIEW_GALLERY_DIR="C:/Users/user/AppData/Local/Temp/claude/9f52d9c16ba5e897/9d63d79c-a53e-44e0-8e43-52510662b085/scratchpad/gallery" cargo test --lib gallery_of_the_strategy_optimizer -- --ignored`
  (the only allowed `--ignored` run). Look at every picture (Read the PNGs): no blue, no overflow, no
  clipped text, menus fit, table aligned, heatmap labels readable. Fix in the P5 files if needed (that is
  allowed in this packet; list them in the handoff).
- Non-ignored size checks: the optimizer scenes at 380 px do not exceed the width (same assertion style as
  the existing report size tests in tabs_tests.rs).
- Check: `cargo test --lib pine_studio::drawer`, plus the gallery command above.

### P7: docs, changelog, final check

- Files: `docs/agent-guides/pine.md` (new subsection "### Strategy optimizer" after the Properties section
  at :390-405: model, runner, threads, cancel, cap, split, ranking, Monte Carlo on the pick, settings file),
  `docs/agent-guides/storage.md` (line 9: add `script_preview_optimizer.json`, optimizer settings, keys in
  `pine_studio::optimizer`), `docs/ai-assistant.md` (the `optimize` tool beside `backtest`), new
  `changes/strategy-lab-optimizer.md` with exactly one line:
  `new: Pine Studio Optimizer: try ranges of a strategy's inputs, rank the results, see a heatmap and apply the best`
  (check `changes/` for an existing optimizer fragment first; follow changes/README.md).
- Final: `cargo test --lib`, `cargo clippy --all-targets` clean; `cargo test --features corpus` is NOT
  required (no Pine runtime change; say so in the handoff).
- Done when: docs name the real file paths and functions that exist (grep each one).

## Risks

- **CPU and heat**: up to 8 threads busy for minutes on a long history; the UI keeps a core. A per-run
  deadline (`Limits::deadline_seconds`) ends a runaway combination as a failed row.
- **Memory**: each worker holds a Session; rows keep only figures; only the pick keeps a report.
- **request.security scripts** fetch through `KlineSecurityDataProvider` from every worker; the host cache
  dedupes, but a first run can hit provider rate limits. Not mitigated in this phase; note in docs.
- **AI tool duration**: a 2,000-combination optimize blocks the assistant turn for the whole run; Stop
  works (cancel watcher). Claude Code backend: the MCP call waits as long; no timeout found in cli.rs.
- **Overfitting**: the best in-sample row is often luck; mitigations are the out-of-sample column, minimum
  trades, the caption and Monte Carlo. No walk-forward in this phase.
- **Different results from the chart**: the optimizer uses the preview bars frozen at Run time; the live
  chart moves on. The pick summary says "over N bars".
- **Release**: new strategy feature -> release candidate first (spec line 58).

## Open questions for the owner (max 3)

Owner answers (2026-11-27): 1. Net profit stays the default. 2. Raised to 20,000 combinations and up to 16 threads. 3. Preview values only.

1. Default metric: Net profit (as decided) or Sharpe / Return over drawdown, which punish risky winners?
2. Cap of 2,000 combinations and up to 8 threads: right for your machine, or lower (1,000 / 4)?
3. Should "Apply these inputs" also save the row as the script's default inputs in the editor (rewrite
   `input.int(…)` defaults), or only set the preview values (as decided)?
