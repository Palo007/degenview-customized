# Strategy Lab phase 4: run history (B5) (2026-11-27)

Branch: feat/strategy-lab-run-history (from main 3540fa9c). Source: pine-strategy-lab.html section 5
line 48 ("Run history: keep the last runs with their inputs and figures, to compare 'before' and
'after' a change") and section 6 line 57 (phase 4 = B5 + B6; B6 longer history is already done:
`changes/strategy-history-length.md`). Shape copied from `phase3-optimizer.md`.

## TL;DR

- A pure model and store `src/pine_studio/run_history/` (entries, key, limits, JSON file per script,
  compare). Local only: no SQLite, no store schema change, no iCloud sync.
- The preview records a finished strategy run once its result has stood still for 3 s, for a key not
  seen before (source hash + effective inputs + Properties + symbol + data source + timeframe).
  Live ticks and typing never add entries.
- Every Optimizer run (UI and assistant) is kept as one entry with its settings, top 100 rows and
  its heatmap, shown again with the existing results table and heatmap code.
- A 5th Report segment "History": list, one run's figures and inputs, two runs side by side with
  deltas, "Apply these inputs" (preview values only), pin, rename, delete, "script changed" mark.
- The assistant gets a read-only `run_history` tool (list, compare) for both backends through
  `ToolBox::specs()`; its `backtest` and `optimize` calls are recorded too.
- 12 packets, one at a time (shared `target/`), sonnet helpers, at most 5 files each.
- Release after this phase: MINOR, stable (new data file only; no store schema, sync, updater or
  Pine runtime change). If shipped together with the unreleased optimizer, RC first.

Critical path: R1 -> R2 -> R4 -> R5a -> R5b -> R6 -> R7 -> R9 -> R10 (R3 before R7; R8a/R8b after R5a).

### Precondition (main thread, before R1)

The working tree has uncommitted optimizer edits (`MAX_COMBINATIONS` 20,000, up to 16 threads) in
src/host/pine/optimize.rs, src/pine/strategy/optimizer/{mod.rs,space.rs}, src/pine_studio/ai/{optimize.rs,tools.rs}.
Commit them (or stash) before R1 so each packet's diff is its own. `watchlist-import.txt` is not ours.

## Decisions (fixed; owner and main thread)

1. Owner: default metric Net profit; "Apply these inputs" sets preview input values only and never
   rewrites script source or Properties.
2. Local only, per script: one JSON file per script in `<data_dir>/script_preview_history/`.
   (Refinement of "a JSON store like the InputsStore files": those hold every script in one file and
   rewrite it whole on each save; history files reach ~1 MB with optimizer rows, so one file per
   script keeps each write small. Same `crate::store::data_dir()`, `None` under `cfg!(test)`.)
3. Recording rule: see "Recording rule" below. Identical key = no new entry; the matching entry is
   marked "Now" in the list instead.
4. Limits: keep the newest 30 unpinned backtest entries (preview + assistant) and the newest 10
   unpinned optimizer entries per script; at most 20 pinned (Pin is disabled at 20, tooltip says
   why); pinned entries never age out. Label at most 60 chars. Optimizer rows kept: top 100 by rank.
   Heatmap kept only when it has at most 2,500 squares.
5. Store `hash_source(source)` (SHA-256 hex, `crate::store::scripts::hash_source`,
   src/store/scripts/mod.rs:790), never the text: scripts reach hundreds of KB (long-scripts phase);
   30 copies would make the file several MB, and the hash is all "script changed" needs.
6. UI: 5th segment "History" after "Optimizer" (`ReportView::History`), shown when a history view is
   given (same rule as Optimizer, drawer/mod.rs:679-689).
7. AI: `run_history` tool, `Kind::Read` (Ask, Edit and Plan get it); args `action` = `list` | `compare`.
8. Changelog fragment `changes/strategy-run-history.md`; docs: docs/agent-guides/pine.md (new
   "### Strategy run history" after "### Strategy optimizer" at :421), docs/agent-guides/storage.md
   (:9 preview files), docs/ai-assistant.md (`run_history` after "### The `optimize` tool" :292).
9. Optimizer tab itself still starts empty on reopen; its last runs live in History (open question 1).

### Deviations from the brief

- "tested range" in the key: the bars' first/last times move with live data (a new bar each minute
  on 1m would be a new entry), so the key uses the user's tested range as set in Properties
  (`from`/`to` date range and the Bars count are in the Properties values, src/pine_studio/properties.rs:22-30)
  and stores the bars' actual first/last open time for display only.
- Runs with no trades are not recorded (they compare as nothing and are typical while writing a
  script). An assistant `backtest` with no trades is not recorded either.

## Build env and rules (every packet; helpers follow exactly)

- Git Bash: `export PATH="/c/Users/user/.tools/w64devkit/bin:$HOME/.cargo/bin:$PATH"; export RUSTFLAGS="-L native=C:/Users/user/.tools/mingw-shim"`
- Never `cargo fmt`. Only `rustfmt --edition 2024 <each edited .rs file>`. Never start or run the app.
- Never run tests with `--ignored`, except the gallery filter named in R9.
- Each packet ends with: its filter `cargo test --lib <filter>` green, then `cargo test --lib` green and
  `cargo clippy --all-targets` with no warnings. Print only summaries and failures (`| tail -30`, or
  grep `test result|error|warning`), never whole logs.
- One worktree, one `target/`: packets strictly one after another.
- No new crates; no Cargo.toml / Cargo.lock edits (serde, serde_json, sha2 are already deps).
  Layering (src/layout_tests.rs:87-126): `pine` imports nothing from host/pine_studio/ui.
- UI rules (AGENTS.md, docs/agent-guides/ui-style.md): never blue (no `kit::ACCENT` on new controls),
  links gray (`theme::text_secondary()`, underlined), flat (no gradients, shadows, lit edges), buttons
  `kit::push_button` (src/ui/kit/button.rs:61), menus `kit::fitted_menu`, text sizes from `kit::size`,
  icons bare, colour only for data and state (`theme::UP` / `theme::DOWN`).
- Views draw and return actions; never spawn threads, build channels or touch files
  (docs/agent-guides/core.md:23-29).
- Handoff: append to `C:/Users/user/AppData/Local/Temp/claude/9f52d9c16ba5e897/d408e078-abaf-4d03-9e7c-2a50d595bc2b/scratchpad/phase4-handoff.md`
  a block `## <packet id>`: done / NOT done / public names added (signatures) / check output (test
  counts, clippy line) / what the next packet must know. Under 20 lines.
- Do not commit unless the caller says so; touch no file outside the packet's list (handoff excepted).

## Verified facts (file:line, at 3540fa9c + the uncommitted optimizer edits)

Storage and preview
- `InputsStore` src/pine_studio/inputs.rs:30 (one JSON map for all scripts; `open` :36 reads with
  `serde_json::from_slice`, bad JSON -> empty; `save` :93-102 `to_vec_pretty` + `create_dir_all` + `fs::write`).
  `InputValues` = HashMap<String, InputValue> (:17); `apply_edit` (:120); `format_time(ms)` (:891).
- `StoredInput` (serde, variants Int/Float/Bool/String/Color/Source) src/model/pine/instance.rs:12-21,
  `From<&InputValue>` :23, `From<StoredInput> for InputValue` :36. `InputValue` has no serde (program.rs:26).
- Preview store paths src/pine_studio/preview/mod.rs:191-210 (`inputs_path`, `properties_path`,
  `optimizer_path`, each `None` under `cfg!(test)`, `crate::store::data_dir()`). Fields :143-190:
  `candles_fingerprint` :144, `loading` :145, `script_id`, `latest_source`, `applied_source`,
  `compile_failed`, `input_schema`, `input_values`, `property_values`, `optimizer: OptimizerPanel`.
- `script_changed(id)` preview/state.rs:267-289 (calls `optimizer.switch_script(id)` :280);
  `tick(ctx)` :291-321 (calls `optimizer.poll(ctx)` :319); `debug_feed` :243-264 (label "ticker · tf").
  `self.timeframe.label()` used at state.rs:223; `self.market.ticker` / `self.market.source` (DataSource,
  serde snake_case, src/model/market/source.rs:6-8).
- preview/source.rs: `maybe_apply` :40-76 (compiles on a new source, sets `input_schema`, calls
  `optimizer.source_changed` :71, `applied_source` :74); `set_input_values` :87-95 (prunes, reruns,
  saves); `apply_optimizer_row` :158-164 (pattern for Apply); `strategy_properties()` :185;
  `visual()` :268 = `card.pine_visual()`.
- `crate::pine_studio::properties`: `to_properties(&InputValues)` :56, `to_values(&StrategyProperties)`
  :116, keys `BARS` :22, `FROM` :28, `TO` :30, `History::of(values)` :83-90.
- `crate::store::scripts::hash_source(&str) -> String` src/store/scripts/mod.rs:790 (SHA-256 hex).

Chart runs (the preview's run, to know when a result is final)
- `ChartRuns` src/host/pine/chart/mod.rs:169; private `Run` :126-158 with `source`, `inputs:
  HashMap<String, StoredInput>`, `symbol`, `strategy: StrategyProperties`, `requested: Option<RunRevision>`
  (`RunRevision.candles` = handed bars fingerprint, :313-317), `epoch`, `output`, `error`,
  `placement_known`, `busy_since` (None once the latest generation's result is in, :351).
  `output(id)` :272, `busy(id, now)` :251 (only after 400 ms, so not exact), `status` :239.
  Tests: src/host/pine/chart/tests.rs. A hidden chart has no runs (:306-309).
- `ChartCard::pine_visual()` src/ui/chart/card/scripts.rs:200; `pine_busy` :147; `pine_error` :190.

Optimizer
- Model src/pine/strategy/optimizer/mod.rs (`MAX_COMBINATIONS` 20,000, re-exports `Figures, Row,
  Heatmap, Cell, Metric, rank, heatmap, Axis, Range, Search`). `Figures` score.rs:83-98 (`trades,
  net_profit, net_percent, profit_factor, max_drawdown, max_drawdown_fraction, win_rate, sharpe,
  sortino`; `Figures::of(&StrategyReport)` :98). `Row { index, values, in_sample: Result<Figures,String>,
  out_of_sample }` :116-121. `rank` :135; `Cell { score, row, net_profit }` :171; `Heatmap { xs, ys,
  cells }` :179; `heatmap(rows, axes, metric, min_trades)` :187. `Metric::key()/from_key()` :33/:59.
  `Axis { id, title, range }` space.rs:117; `Range::{Numeric{from,to,step,int}, List}` :38;
  `Search::{Grid, Random{samples}}` :239. None of these derive serde.
- Host: `Request` src/host/pine/optimize.rs:27-40 (`source, bars, symbol, base_inputs, properties,
  axes, search, metric, min_trades, in_sample`); `Summary { rows, total, runs, failed, elapsed,
  cut_time, cancelled }` :65-77; `run(&request, cancel, progress)` :149; `Event::{Row, Done}` :272-277.
- Panel src/pine_studio/optimizer.rs: `OptimizerPanel` :371-392 (`rows`, `order`, `axes`, `metric`,
  `min_trades`, `outcome`, `request: Option<Request>` :390, `script_id`); `poll` :557-596 handles
  `Event::Done(Ok(summary))` at :568-573 (rows already pushed by `Event::Row`); `Action` :333-340;
  `View` :351-367; `RunNote` :309.
- Views: `optimizer_results::show(ui, &View) -> Vec<Action>` drawer/optimizer_results.rs:259 (uses
  `view.rows/order/axes/metric/selected`, `MAX_ROWS_SHOWN` 100 :19, `selected_card` :392);
  `optimizer_heatmap::show(ui, &Heatmap, axes, metric, selected) -> Option<Action>` optimizer_heatmap.rs:151.

Report tab
- `enum ReportView { Overview, Performance, Properties, Optimizer }` src/pine_studio/drawer/mod.rs:605;
  `ReportOutput { properties, optimizer, focus, trades_on_chart }` :615-623; `report(ui, visual,
  properties, optimizer: Option<&optimizer::View>, trades_on_chart)` :631; switch :675-693; views :695-714.
  Figures grid helpers drawer/figures.rs (`Figure` :34, `grid` :224, `grid_columns` :213);
  `report::tint(net, neutral)` from `crate::ui::pine::report` (mod.rs:31, :646).
- Call sites of `drawer::report(`: src/pine_studio/workspace.rs:447 (actions dispatched :455-483) and
  drawer/tabs_tests.rs:185, :414, :440, :465, :537, :594, :646, :709. Fit helper `fits` tabs_tests.rs:34;
  gallery `gallery_of_the_strategy_optimizer` :604, `strategy_view_gallery` :688.
- Icons: `Icon::Pencil`, `Icon::Trash`, `Icon::Star`, `Icon::StarFill` (src/ui/icons.rs:19-20, :101, :107;
  no Pin icon, so Pin uses Star/StarFill). `kit::field` src/ui/kit/field.rs:142 (settings field; the
  rename box uses a plain `egui::TextEdit::singleline` with `kit::size` font instead).

Assistant
- `TOOLS: [Tool; 10]` src/pine_studio/ai/tools.rs:127-168 (`backtest` :148, `optimize` :152, Kind::Read);
  `ToolBox { mode, draft, compile, profile, backtest }` :180-186; `with_bars` :201, `with_properties`
  :210, `specs` :221, `label` :230-255, dispatch :285-296, `backtest_draft` :457-474, `optimize_draft`
  :477-500, `fn spec(name)` :641 (texts at :677 backtest, :696 optimize). Tool-list tests
  tools.rs:812-826 and cli.rs:396-412.
- `BacktestTool::run(source, args, cancel) -> Outcome` src/pine_studio/ai/backtest.rs:59 (calls
  `run_strategy` :81, `describe` :93); `inputs_from` :110 (private); `properties_from` :157.
- `ai::optimize::run(...) -> Outcome` src/pine_studio/ai/optimize.rs:34 (`optimize::run` :63, answer :339).
- Real ToolBox build: src/pine_studio/ai/host.rs:750-755 (`ToolBox::new(..).with_bars(feed)
  .with_properties(self.preview.strategy_properties())`); Claude Code backend serves the same
  `ToolBox::specs()` (cli.rs:78, :91). Prompt mentions tools at prompt.rs:164, :184-186, :204.

## Data model (R1, R2: `src/pine_studio/run_history/`)

`mod.rs` (types, consts) and `store.rs` (file I/O). All types `#[derive(Clone, Debug, PartialEq,
Serialize, Deserialize)]`; enums `#[serde(rename_all = "snake_case")]`; optional fields `#[serde(default)]`
so later versions can add fields.

```rust
pub const VERSION: u32 = 1;
pub const MAX_RUNS: usize = 30;            // unpinned Preview + Assistant entries
pub const MAX_OPTIMIZER_RUNS: usize = 10;  // unpinned Optimizer + AssistantOptimizer entries
pub const MAX_PINNED: usize = 20;
pub const MAX_LABEL_CHARS: usize = 60;
pub const MAX_ROWS_KEPT: usize = 100;
pub const MAX_HEATMAP_CELLS: usize = 2_500;
pub const SETTLE: Duration = Duration::from_secs(3);
pub const DIR_NAME: &str = "script_preview_history";

pub enum Origin { Preview, Assistant, Optimizer, AssistantOptimizer }   // is_optimizer(), title()
pub struct InputRow { pub id: String, pub title: String, pub value: StoredInput }
pub struct StoredFigures { pub trades: usize, pub net_profit: f64, pub net_percent: f64,
    pub profit_factor: Option<f64>, pub max_drawdown: f64, pub max_drawdown_fraction: f64,
    pub win_rate: Option<f64>, pub sharpe: Option<f64>, pub sortino: Option<f64> }
    // From<&optimizer::Figures> and fn to_figures(&self) -> optimizer::Figures (field for field)
pub enum StoredResult { Ok(StoredFigures), Err(String) }
pub struct StoredRow { pub index: usize, pub values: Vec<StoredInput>,
    pub in_sample: StoredResult, pub out_of_sample: Option<StoredResult> }
pub struct StoredAxis { pub id: String, pub title: String, pub values: Vec<StoredInput> }
pub enum StoredSearch { Grid, Random { samples: usize } }
pub struct StoredCell { pub score: f64, pub net_profit: f64, pub kept: Option<usize> }
pub struct StoredHeatmap { pub xs: Vec<StoredInput>, pub ys: Vec<StoredInput>, pub cells: Vec<Option<StoredCell>> }
pub struct OptimizerRecord { pub metric: String /* Metric::key() */, pub search: StoredSearch,
    pub min_trades: usize, pub in_sample: u8, pub axes: Vec<StoredAxis>, pub total: usize,
    pub runs: usize, pub failed: usize, pub elapsed_ms: u64, pub cut_time: Option<i64>,
    pub cancelled: bool, pub rows: Vec<StoredRow> /* rank order, <= 100 */,
    pub heatmap: Option<StoredHeatmap> }
    // fn rows(&self) -> Vec<optimizer::Row>; fn axes(&self) -> Vec<Axis> (Range::List(values));
    // fn metric(&self) -> Metric (from_key, default NetProfit); fn heatmap(&self) -> Option<Heatmap>
    // (Cell.row = kept.unwrap_or(usize::MAX): a square whose row was not kept selects nothing)
pub struct Entry { pub id: u64, pub at_ms: i64, pub origin: Origin, pub label: Option<String>,
    pub pinned: bool, pub key: String, pub source_hash: String, pub symbol: String,
    pub data_source: DataSource, pub timeframe: String, pub bars: usize, pub first_bar_ms: i64,
    pub last_bar_ms: i64, pub inputs: Vec<InputRow> /* effective values, schema order */,
    pub properties: BTreeMap<String, StoredInput> /* the Properties values incl. bars/from/to */,
    pub figures: Option<StoredFigures> /* optimizer: best kept eligible row, in-sample */,
    pub optimizer: Option<OptimizerRecord> }
pub struct HistoryFile { pub version: u32, pub script_id: String, pub next_id: u64, pub entries: Vec<Entry> /* newest first */ }
```

File: `<data_dir>/script_preview_history/<name>.json`, `name` = the script id when it is 1..=64 chars of
`[A-Za-z0-9_-]`, else `h-` + the first 32 hex of `hash_source(script_id)`. Pretty JSON. Example:

```json
{ "version": 1, "script_id": "3f2a...", "next_id": 8, "entries": [
  { "id": 7, "at_ms": 1764240000000, "origin": "preview", "label": null, "pinned": false,
    "key": "9c1e...", "source_hash": "a41b...", "symbol": "BTCUSDT", "data_source": "binance",
    "timeframe": "1h", "bars": 5000, "first_bar_ms": 1746000000000, "last_bar_ms": 1764237600000,
    "inputs": [ { "id": "len", "title": "Length", "value": { "Int": 20 } } ],
    "properties": { "initial_capital": { "Float": 10000.0 } },
    "figures": { "trades": 41, "net_profit": 812.5, "net_percent": 8.1, "profit_factor": 1.42,
      "max_drawdown": 310.0, "max_drawdown_fraction": 0.03, "win_rate": 0.51, "sharpe": 0.9, "sortino": null },
    "optimizer": null } ] }
```

`store.rs`: `pub struct RunHistory { path: Option<PathBuf>, file: HistoryFile, writable: bool }`
- `open(dir: Option<&Path>, script_id: &str) -> Self`: missing file -> empty; bad JSON -> copy the file
  to `<name>.json.bad` (overwrite) and start empty; `version > VERSION` -> load, `writable = false`
  (never overwrite a newer app's file; edits stay in memory).
- `entries(&self) -> &[Entry]`, `get(id) -> Option<&Entry>`, `find_key(&str) -> Option<u64>` (non-optimizer only).
- `add(&mut self, entry) -> Option<u64>`: a non-optimizer entry whose key exists -> `None`, nothing
  changes. Else id = `next_id` (then +1), insert at the front, `prune()`, `save()`, `Some(id)`.
- `set_pinned(id, bool) -> bool` (false, no change, when pinning would exceed `MAX_PINNED`);
  `rename(id, &str)` (trim; empty -> None; keep the first `MAX_LABEL_CHARS` chars); `delete(id)`.
- `prune()`: drop the oldest unpinned entries beyond `MAX_RUNS` (non-optimizer) and beyond
  `MAX_OPTIMIZER_RUNS` (optimizer), each counted separately; pinned never dropped.
- `save()`: when `writable` and `path` is Some: `create_dir_all`, write `<name>.json.tmp`, then
  `std::fs::rename` over the file (replaces on Windows too). Errors are ignored like `InputsStore::save`.
- `pub fn dir() -> Option<PathBuf>`: `None` under `cfg!(test)`, else `data_dir().join(DIR_NAME)`.

Size: a backtest entry is ~1-3 KB; an optimizer entry with 100 rows and a 2,500-square heatmap is at
most ~150 KB, so a full file stays under ~2 MB (30 x 3 KB + 30 optimizer-or-pinned x 150 KB worst case).

`record.rs` (R2): `pub fn effective_inputs(schema: &InputSchema, overrides: &InputValues) -> Vec<InputRow>`
(schema order, override or `default_value`, title = `def.title` or the id);
`pub fn properties_map(values: &InputValues) -> BTreeMap<String, StoredInput>`;
`pub fn key(source_hash, inputs: &[InputRow], properties, symbol, data_source, timeframe) -> String`
= SHA-256 hex of `serde_json::to_string` of a tuple (source_hash, BTreeMap id -> value, properties,
symbol, data_source, timeframe); `pub struct RunParts { origin, source_hash, symbol, data_source,
timeframe, bars: usize, first_bar_ms, last_bar_ms, inputs, properties, now_ms }`;
`pub fn backtest_entry(parts, &StrategyReport) -> Option<Entry>` (None when `report.trades` is empty;
figures = `Figures::of(report)`); `pub fn optimizer_entry(parts, &Request, &Summary) -> Option<Entry>`
(None when `summary.rows` is empty; rows = `rank(&summary.rows, metric, min_trades)` first 100,
then the remaining rows are NOT kept; heatmap = `heatmap(&summary.rows, &request.axes, metric,
min_trades)` kept when xs*ys <= 2,500, each `Cell.row` remapped to its kept position or None;
figures = first kept row whose in-sample is Ok and eligible (`is_eligible`)). Ids are 0 until `add`.

## Recording rule (R4, R5a, R5b)

The preview chart run is asynchronous and live ticks rerun it; a result is recorded only when it
is final, its configuration is the one on screen, and that configuration held still for `SETTLE`.

1. R4 adds an exact accessor (the 400 ms `busy` is not exact, and a hidden chart has no run):
   `pub struct FinishedRun<'a> { pub output: &'a VisualOutput, pub source: &'a str, pub inputs:
   &'a HashMap<String, StoredInput>, pub strategy: &'a StrategyProperties, pub candles: u64 }` and
   `ChartRuns::finished(&self, id) -> Option<FinishedRun<'_>>`: Some only when the run exists,
   `placement_known`, `busy_since.is_none()`, `error.is_none()` and `requested` is Some (`candles` =
   `requested.candles`). `ChartCard::pine_finished(&self) -> Option<FinishedRun<'_>>` =
   `self.pine.finished(PREVIEW_INSTANCE)`.
2. R5b `PreviewState::history_candidate(&self) -> Option<(String, Entry)>` (new file
   `src/pine_studio/preview/history.rs`): Some only when `script_id` is Some, `!compile_failed`,
   `!loading`, candles not empty, `card.pine_finished()` is Some with `output.strategy` Some and
   trades not empty, `applied_source == Some(f.source)`, `f.candles == candles_fingerprint`,
   `*f.strategy == to_properties(&property_values)` and `*f.inputs` equals `input_values` as
   `StoredInput`s. Entry from `record::backtest_entry` with origin Preview, the cached source hash
   of the panel, `effective_inputs(&input_schema, &input_values)`, `properties_map(&property_values)`,
   `market.ticker`, `market.source`, `timeframe.label()`, the candles count and first/last open time.
3. R5a `RunHistoryPanel::offer(&mut self, candidate: Option<(String, Entry)>, now: Instant) -> bool`:
   None -> `pending = None`. Some(key): set `now_key = Some(key)`; key already stored -> `pending =
   None`, false. `pending` holds the same key for >= `SETTLE` -> `add`, `pending = None`, true. Other
   key -> `pending = Some((key, now))`, false.
4. `tick` calls `offer` at most every 500 ms (`history_checked_at`), and `ctx.request_repaint_after`
   (500 ms) while `pending` is Some. Typing (inputs, Properties, editor) keeps changing the key, so
   only the value the user stops at is kept; live ticks keep the key, so they add nothing.
5. Optimizer: `OptimizerPanel::poll` at `Event::Done(Ok(summary))` (optimizer.rs:568) also keeps
   `finished = Some(summary)` when it has rows (a cancelled run with rows is kept, `cancelled: true`).
   `OptimizerPanel::take_finished(&mut self) -> Option<(Request, Summary)>` (clones `self.request`).
   Preview `tick` takes it and adds `record::optimizer_entry` (origin Optimizer); never deduped.
6. Assistant: `backtest` and `optimize` add entries (origins Assistant / AssistantOptimizer) through
   the shared store (see AI tool). Their source hash is the hash of the draft, so a draft run shows
   "script changed" until the user applies the draft.

## Panel and store sharing (R5a)

`src/pine_studio/run_history/panel.rs`: `pub struct RunHistoryPanel { stores: HashMap<String,
Arc<Mutex<RunHistory>>>, script_id: Option<String>, current_hash: Option<String>, now_key:
Option<String>, pending: Option<(String, Instant)>, pub selected: Vec<u64> /* <= 2 */, pub renaming:
Option<(u64, String)>, pub opt_selected: Option<usize>, pub note: Option<String> }`.
- `switch_script(id)`: open (or reuse from `stores`) `RunHistory::open(store::dir(), id)`; clear
  selection, renaming, note, pending, now_key, current_hash. One `Arc` per script id, so the UI and an
  assistant request never hold two copies of one file. Lock with `lock().unwrap_or_else(|e| e.into_inner())`.
- `source_changed(source)`: `current_hash = Some(hash_source(source))` (called from `maybe_apply`
  beside `optimizer.source_changed`, source.rs:71).
- `store(&self) -> Option<Arc<Mutex<RunHistory>>>`; `hash(&self) -> Option<&str>`.
- `apply(&mut self, action: Action) -> Option<Apply>` handles selection, pin, rename, delete itself
  and returns `Apply::Inputs(Vec<InputRow>)` or `Apply::Row(Vec<InputRow>, Vec<(String, StoredInput)>)`
  for the preview to apply (base inputs, then the axis values of the row).
- Preview `apply_history(rows)`: like `apply_optimizer_row` (source.rs:158): start from
  `input_values`, `apply_edit(Set(id, value))` for each id present in `input_schema` (skip missing ids
  and ids whose value kind changed), then `set_input_values`. Skipped count > 0 sets `note =
  "N inputs no longer exist in the script"`. Properties are never changed (owner decision).

## UI (R6, R7)

`ReportView::History` after Optimizer; `report(..)` gains a parameter `history: Option<&run_history::View>`
(after `optimizer`); `ReportOutput.history: Vec<run_history::Action>`; workspace.rs dispatches each to
`preview.history_action(action)`. Every other call site passes `None`.

`pub enum Action { Select(u64), ToggleCompare(u64), Pin(u64, bool), StartRename(u64),
EditRename(String), CommitRename, CancelRename, Delete(u64), Apply(u64), SelectRow(usize),
ApplyRow(u64, usize) }`. `pub struct View` (lifetime of the panel) with `entries: Vec<Entry>` (a cloned
snapshot taken under the lock; at most ~60 entries), `selected: &[u64]`, `now_key: Option<&str>`,
`current_hash: Option<&str>`, `renaming: Option<(u64, &str)>`, `opt_selected: Option<usize>`,
`note: Option<&str>`, `pinned_full: bool`. Built by `RunHistoryPanel::view()`.

- List (drawer/history.rs, `pub(super) fn show(ui, &View) -> Vec<Action>`): pinned first, then newest
  first, one card with hairlines (same card and row style as optimizer_results.rs:259-296). Wide
  (>= `WIDE` of optimizer_results): When (`inputs::format_time`), Run (label, else origin title;
  optimizer: "Optimizer · N runs"), Market ("BTCUSDT · 1h"), Net profit (tinted with `report::tint`),
  Profit factor, Max drawdown, Trades, Win %. Narrow: When, Run, Net profit, Trades. Small gray tags
  in the Run cell: "Now" (key == now_key), "script changed" (source_hash != current_hash), a bare
  `Icon::StarFill` when pinned. Click = `Select`; Ctrl-click (Cmd on macOS: `modifiers.command`) =
  `ToggleCompare` (two at most; a third replaces the older). Footnote: "Ctrl-click a second run to
  compare" (Cmd on macOS). Empty: footnote "Each strategy result you stop at is kept here, to compare
  before and after a change."
- One selected (detail card): title row with Run, When, Market and "N bars, first - last" dates;
  "Apply these inputs" (`kit::push_button`); bare icons Pin (`Star`/`StarFill`; disabled with tooltip
  "20 runs are pinned already" when `pinned_full` and not pinned), Rename (`Pencil`: inline
  `egui::TextEdit::singleline`, Enter commits, Escape cancels), Delete (`Trash`; disabled with tooltip
  "Unpin it first" when pinned; no confirm). Figures grid (`figures::grid`: Net profit, Net %, Profit
  factor, Max drawdown, Trades, Win %, Sharpe, Sortino). Inputs (title: value). Properties, or
  "Script defaults". Caption "The script has changed since this run" when the hash differs. `note`
  as a footnote.
- Optimizer entry detail (R7): settings line ("Net profit · Grid · 2,500 combinations · 2,480 runs,
  3 failed · 42 s", plus "cancelled"), then `optimizer_results::show` with an `optimizer::View` built
  from the record (rows, order `0..n`, axes, metric, min_trades, selected = opt_selected, pick
  `PickView::None`, other fields empty or default), mapping `Select(pos)` to `SelectRow(pos)` and
  `Apply(pos)` to `ApplyRow(id, pos)`; then `optimizer_heatmap::show` when kept. Footnote "Top 100
  of N kept" when `runs > 100`.
- Two selected (drawer/history_compare.rs, R7): older = "Before", newer = "After". Table: Figure,
  Before, After, Change. Change in `theme::UP` when better, `theme::DOWN` when worse, secondary text
  when equal or not comparable; Trades never coloured; higher is better except Max drawdown. Then
  "What changed": input, property, market/timeframe/bars diffs, and "Script" when hashes differ.
  Buttons "Apply Before inputs" and "Apply After inputs".

`compare.rs` (R3, pure): `pub enum Better { Higher, Lower, Neither }`, `pub enum Tone { Better, Worse,
Same, Unknown }`, `pub struct FigureRow { pub title: &str (static), pub before: Option<f64>, pub after:
Option<f64>, pub change: Option<f64>, pub tone: Tone, pub format: Format }` with `Format { Money,
Percent, Ratio, Count }`; `pub fn figure_rows(before: &StoredFigures, after: &StoredFigures) ->
Vec<FigureRow>` (order as the grid above; equal within 1e-9 is Same; a None side is Unknown);
`pub struct Diff { pub name: String, pub before: Option<String>, pub after: Option<String> }`;
`pub fn input_diffs`, `property_diffs`, `context_diffs(before: &Entry, after: &Entry) -> Vec<Diff>`;
`pub fn value_text(&StoredInput) -> String` (Color as `#RRGGBBAA`); `pub fn ordered(a, b) -> (&Entry,
&Entry)` by `at_ms` then id.

## AI tool `run_history` (R8a, R8b)

- `HistoryLink { store: Arc<Mutex<RunHistory>>, current_hash: Option<String>, data_source:
  DataSource, timeframe: String, base_properties: BTreeMap<String, StoredInput> }` (defined in
  `src/pine_studio/run_history/panel.rs`, R5a), made by `PreviewState::history_link()` and passed with
  `ToolBox::with_history(Option<HistoryLink>)` at ai/host.rs:753-755. No link (tests, gallery,
  no script) = the tool answers "There is no run history for this script yet." and nothing records.
- `run_history` args: `{"action": "list", "limit": 1..=30 (default 10)}` -> JSON-ish text, newest
  first: id, when (ISO date), origin, label, market, figures, pinned, script_changed (vs the hash
  of the editor source at request start); `{"action": "compare", "ids": [a, b]}` -> the
  `compare::figure_rows` and diffs as text; unknown ids -> error outcome listing valid ids.
  Read-only: never pins, renames or deletes. Label "Reading the run history" /
  "Comparing two runs". Spec text names both actions and says entries come from the Report tab
  History, preview runs, the Optimizer, and backtest/optimize calls.
- Recording: `BacktestTool::run_with(&self, source, args, cancel) -> (Outcome, Option<Ran>)` where
  `Ran { report: StrategyReport, inputs: HashMap<String, InputValue>, properties: StrategyProperties }`
  (`run` keeps its signature: `self.run_with(..).0`); `ai::optimize::run_with(..) -> (Outcome,
  Option<(Request, Summary)>)` likewise. `ToolBox::backtest_draft` / `optimize_draft` call the
  `_with` forms and, when a link exists, build the entry (schema from `compiler::compile(&text,
  Limits::default(), &LibraryRegistry).input_schema`, properties = `base_properties` overlaid with
  `properties::to_values(&ran.properties)`, symbol from the feed) and `lock().add(entry)`.
- `TOOLS` becomes `[Tool; 11]` with `run_history` (Kind::Read) after `optimize`; the tool-list tests
  (tools.rs:812-826, cli.rs:396-412) gain it; prompt.rs :184-186 and :204 add one clause:
  "`run_history` lists and compares earlier runs (before/after a change)".

## Packets

Order (one at a time, shared `target/`): R1 -> R2 -> R3 -> R4 -> R5a -> R5b -> R6 -> R7 -> R8a -> R8b -> R9 -> R10.
Every packet: BUILD ENV AND RULES above; finish with its filter, then `cargo test --lib` and
`cargo clippy --all-targets` clean; rustfmt only edited files; append the handoff block. A helper
reads this plan, the handoff file, and only the files its packet names (grep before reading big files).

### R1: entry types and the per-script store (pure + file I/O)

- Goal: the Data model types, consts and `RunHistory` (store.rs) exactly as specified.
- Files: new `src/pine_studio/run_history/mod.rs`, new `src/pine_studio/run_history/store.rs`,
  `src/pine_studio/mod.rs` (add `pub mod run_history;` beside `pub mod optimizer;`).
- Steps: types in mod.rs (`pub mod store; pub use store::RunHistory;`); `StoredFigures` conversions
  to and from `crate::pine::strategy::optimizer::Figures`; `Origin::{is_optimizer, title}` (titles
  "Preview", "Assistant", "Optimizer", "Assistant optimizer"); store per the Data model section;
  `pub fn file_name(script_id) -> String`; `next_id` starts at 1.
- Hard part: `prune` counting the two kinds separately, never dropping pinned; the read-only rule.
- Tests (store.rs, temp dirs under `std::env::temp_dir()` with a unique name, removed at the end):
  missing file -> empty; ids 1, 2, 3 newest first; a second non-optimizer entry with the same key ->
  None and len unchanged; an optimizer entry with an existing key is added; 31 adds -> 30 kept, the
  oldest gone; 3 pinned + 31 adds -> 33 kept; 11 optimizer adds -> 10; pin #21 refused; rename trims,
  cuts to 60 chars, empty -> None; delete; save + reopen equal; bad JSON -> `<name>.json.bad` exists
  and store empty; `"version": 2` file -> loaded, `add` leaves the file bytes unchanged; `file_name`
  for `abc-1_X` and for `a/b c` (`h-` + 32 hex); serialized entry contains `"origin":"preview"` and
  `{"Int":20}`.
- Check: `cargo test --lib pine_studio::run_history`.

### R2: building entries (key, effective inputs, backtest and optimizer entries)

- Goal: `record.rs` per the Data model section; `OptimizerRecord::{rows, axes, metric, heatmap}`.
- Files: new `src/pine_studio/run_history/record.rs`, `src/pine_studio/run_history/mod.rs`.
- Steps: `use crate::host::pine::optimize::{Request, Summary}` (allowed: pine_studio may import host);
  `hash_source` from `crate::store::scripts`; ranking with `optimizer::{rank, heatmap, is_eligible}`.
- Hard part: keeping the top 100 in rank order and remapping heatmap `Cell.row` to kept positions.
- Tests (record.rs): effective inputs keep schema order and use defaults for missing overrides (build
  the schema by compiling a small script with `crate::pine::compiler::compile(src, Limits::default(),
  &LibraryRegistry)`, as preview/source.rs:67 does); key equal for the same parts built from two
  HashMaps filled in different orders; key differs when one input, one property, symbol, data source,
  timeframe or source hash differs; `backtest_entry` None for a report with no trades; its figures ==
  `Figures::of`; `optimizer_entry` of 150 rows keeps 100 in rank order; 3x2 heatmap cells point at the
  kept positions; a 51x50 heatmap is not kept; `rows()`/`axes()`/`heatmap()` round-trip; empty
  summary -> None. Build reports like the helpers in src/pine/strategy/optimizer/score.rs tests (copy).
- Check: `cargo test --lib pine_studio::run_history`.

### R3: compare (pure)

- Goal: `compare.rs` per the UI section.
- Files: new `src/pine_studio/run_history/compare.rs`, `src/pine_studio/run_history/mod.rs` (`pub mod compare;`).
- Hard part: better/worse direction (Max drawdown lower is better; Trades never toned) and None sides.
- Tests: higher net profit after -> Better; larger drawdown after -> Worse; equal -> Same; PF None on
  one side -> Unknown; trades tone is Same or Unknown only; `ordered` puts the older first whatever
  the argument order; input diffs list only changed ids, with a removed and an added input; property
  diffs; context diffs for timeframe and for a different source hash ("Script"); `value_text` for each
  StoredInput variant.
- Check: `cargo test --lib pine_studio::run_history`.

### R4: exact "finished run" accessor (host + card)

- Goal: `FinishedRun` and `ChartRuns::finished`, `ChartCard::pine_finished` (Recording rule step 1).
- Files: `src/host/pine/chart/mod.rs` (beside `output` :272), `src/host/pine/chart/tests.rs`,
  `src/ui/chart/card/scripts.rs` (beside `pine_visual` :200).
- Steps: read how tests.rs drives `ChartRuns::update` and waits for a worker result (grep `update(`
  and `recv`/`wait` in tests.rs) and reuse it. No behaviour change to `update`.
- Hard part: every condition of "finished" (placement_known, busy_since None, error None, requested Some).
- Tests (tests.rs): None before the first update; None right after `update` requested a run; Some
  after the result is in, with the handed source, inputs, strategy and `candles` = the handed bars
  fingerprint; None for a script that fails at runtime (`runtime.error("x")` on the last bar); after a
  new source, None until its own result arrives.
- Check: `cargo test --lib host::pine::chart`.

### R5a: RunHistoryPanel and the Optimizer hand-off

- Goal: panel per "Panel and store sharing" and Recording rule step 3; `HistoryLink` (fields as in
  the AI section) defined here in panel.rs, not in ai/; `OptimizerPanel::take_finished` (step 5).
- Files: new `src/pine_studio/run_history/panel.rs`, `src/pine_studio/run_history/mod.rs` (`pub mod
  panel;`, `Action`, `View`), `src/pine_studio/optimizer.rs`.
- Steps: `RunHistoryPanel::new(dir: Option<PathBuf>)` (preview passes `store::dir()`; tests pass None,
  memory only); `offer`, `switch_script`, `source_changed`, `apply`, `view`, `store`, `hash`,
  `link(data_source, timeframe, base_properties) -> Option<HistoryLink>`. In optimizer.rs move the
  `Event::Done` arm body into a private `fn on_done(&mut self, result)` that also sets
  `finished`; add `pub fn take_finished`.
- Hard part: the settle state machine in `offer` with an injected `now: Instant`.
- Tests (panel.rs): same key at t, t+1 s -> false, t+3 s -> true and one entry; key B at t+2 s
  restarts the wait; stored key -> false, `now_key` set, no add; None clears pending; `switch_script`
  twice to the same id gives `Arc::ptr_eq` stores; Select / ToggleCompare (third replaces older);
  Pin refused at 20 sets `pinned_full`; StartRename, EditRename, CommitRename; Delete clears it from
  `selected`; Delete of a pinned entry does nothing; Apply returns its InputRows.
  optimizer.rs: `on_done(Ok(summary with rows))` -> `take_finished` Some once, then None;
  `on_done(Err)` -> None.
- Check: `cargo test --lib pine_studio::run_history` and `cargo test --lib pine_studio::optimizer`.

### R5b: preview wiring (recording, apply, actions, link)

- Goal: Recording rule steps 2, 4, 5 and `apply_history`, `history_action`, `history_link`, `history_view`.
- Files: new `src/pine_studio/preview/history.rs`, `src/pine_studio/preview/mod.rs` (fields `history:
  RunHistoryPanel`, `history_checked_at: Option<Instant>`; `mod history;`), `src/pine_studio/preview/state.rs`
  (construct in `load` :26 with `run_history::store::dir()`; `script_changed` :280 also
  `history.switch_script(id)`; `tick` :319 after `optimizer.poll`: optimizer hand-off, then the
  throttled `offer`), `src/pine_studio/preview/source.rs` (one line in `maybe_apply` beside :71:
  `self.history.source_changed(&input.source)`), `src/pine_studio/preview/tests.rs`.
- Steps: put the gating in a pure `fn is_current(f: &FinishedRun, applied: Option<&str>, fingerprint:
  u64, properties: &StrategyProperties, inputs: &HashMap<String, StoredInput>) -> bool`.
- Hard part: the gating conditions; nothing recorded from a stale or hidden run.
- Tests (preview/tests.rs, using `set_candles_for_test`, `set_input_for_test`): `is_current` false for
  each mismatch (source, fingerprint, properties, inputs) and true when all match (FinishedRun with
  `VisualOutput::default()`); `apply_history` sets present inputs and writes the note for a missing
  id; `script_changed` clears the history selection.
- Check: `cargo test --lib pine_studio::preview`.

### R6: History segment, list and single-run detail

- Goal: UI list and detail per the UI section, wired into the Report tab.
- Files: new `src/pine_studio/drawer/history.rs`, `src/pine_studio/drawer/mod.rs` (`mod history;`,
  `ReportView::History`, `report(..)` parameter, `ReportOutput.history`, segment after Optimizer, view
  arm), `src/pine_studio/workspace.rs` (:444-454 pass `Some(&preview.history_view())`; dispatch
  `output.history`), `src/pine_studio/drawer/tabs_tests.rs` (add `None` at the 8 call sites; tests).
- Hard part: the column set at 380 px vs 1000 px without clipping.
- Tests (tabs_tests.rs): `the_history_view_fits_the_drawer` (empty, 3 entries, one selected; 380 and
  1000 wide, via `fits` :34); a click on the first row returns `Select(id)` (copy the click pattern of
  the optimizer test near :465).
- Check: `cargo test --lib pine_studio::drawer`.

### R7: compare view and optimizer entries

- Goal: drawer/history_compare.rs and the optimizer-entry detail (UI section).
- Files: new `src/pine_studio/drawer/history_compare.rs`, `src/pine_studio/drawer/history.rs`,
  `src/pine_studio/drawer/mod.rs` (`mod history_compare;`), `src/pine_studio/drawer/tabs_tests.rs`.
- Hard part: building an `optimizer::View` from a record and mapping its actions.
- Tests: compare fits at 380 and 1000; optimizer entry (two axes, heatmap) fits; a pure
  `tone_color(Tone) -> Color32` gives `theme::UP` / `theme::DOWN` / secondary text.
- Check: `cargo test --lib pine_studio::drawer`.

### R8a: assistant `run_history` tool (read side)

- Files: new `src/pine_studio/ai/run_history.rs` (`list_text`, `compare_text`, `run(link, args)`),
  `src/pine_studio/ai/mod.rs` (`mod run_history;`), `src/pine_studio/ai/tools.rs` (TOOLS 11, field
  `history: Option<HistoryLink>`, `with_history`, spec, label, dispatch, tests),
  `src/pine_studio/ai/cli.rs` (test :396-412), `src/pine_studio/ai/prompt.rs` (:184-186, :204).
- Hard part: a compact, stable answer format the model can quote (ids, dates, figures).
- Tests (tools.rs): no link -> the "no run history" text, not an error; list newest first, `limit`
  respected; compare two ids gives the figure rows; unknown id -> error naming valid ids; tool lists
  in all three modes; label text.
- Check: `cargo test --lib pine_studio::ai`.

### R8b: assistant runs recorded

- Files: `src/pine_studio/ai/backtest.rs` (`run_with`), `src/pine_studio/ai/optimize.rs` (`run_with`),
  `src/pine_studio/ai/tools.rs` (record in `backtest_draft`/`optimize_draft`), `src/pine_studio/ai/host.rs`
  (:753-755 `.with_history(self.preview.history_link())`).
- Hard part: the entry for a draft (its own schema and hash) without changing `run` signatures.
- Tests (tools.rs, feed built as the existing backtest tests do; link over an in-memory store):
  backtest adds one Assistant entry, the same call again adds none; a no-trade backtest adds none;
  optimize adds one AssistantOptimizer entry; without a link nothing is added.
- Check: `cargo test --lib pine_studio::ai`.

### R9: gallery pictures and visual check

- Files: `src/pine_studio/drawer/tabs_tests.rs` (`gallery_of_the_strategy_history`, `#[ignore = "writes
  pictures"]`, scenes: empty, list, detail, compare, optimizer entry; dark/light x 380/1000), fixes
  allowed in drawer/history.rs and drawer/history_compare.rs.
- Run: `DEGENVIEW_GALLERY_DIR=<scratchpad>/gallery cargo test --lib gallery_of_the_strategy_history -- --ignored`
  (the only allowed `--ignored`). Read every PNG: no blue, no clipped text, columns aligned, tags readable.
- Check: `cargo test --lib pine_studio::drawer` plus the gallery command.

### R10: docs, changelog, final check

- Files: `docs/agent-guides/pine.md` (new "### Strategy run history" after the optimizer section,
  before "## Manager lifecycle" :433: model, file, recording rule, limits, UI, tool),
  `docs/agent-guides/storage.md` (:9 add `script_preview_history/<script>.json`, `pine_studio::run_history`,
  local only, one file per script), `docs/ai-assistant.md` (`run_history` section after the
  `optimize` tool :292, and the tool table near :17), new `changes/strategy-run-history.md`, one line:
  `new: Pine Studio History: the Report tab keeps recent strategy runs and Optimizer results to compare before and after a change and apply earlier inputs`.
- Final: `cargo test --lib`, `cargo clippy --all-targets` clean; `--features corpus` not required (no
  Pine runtime change). Done when every path and function named in the docs exists (grep each).

## Risks

- **Disk**: bounded by limits (about 2 MB per script worst case); files of deleted scripts stay
  (no cleanup in this phase; listed in the docs).
- **Lock contention**: an assistant `add` holds the mutex for a JSON write (<10 ms); the UI locks once
  per frame for the snapshot. Acceptable.
- **False "script changed"**: the hash covers whitespace and comments; any edit marks old runs.
  Intended: figures may differ after any edit.
- **Missed runs**: a result the user moves away from within 3 s is not kept (by design); a hidden
  preview chart records nothing.
- **Optimizer heatmap partial**: only kept rows are selectable from squares; other squares show the
  score but select nothing.
- **Release**: MINOR stable alone; RC first if bundled with the unreleased optimizer.

## Open questions for the owner (max 3)

1. Should the Optimizer tab reopen with its last results (read from History) when the script is
   opened again? Default: no, History shows them one click away.
2. Limits 30 runs, 10 optimizer runs, 20 pinned per script: right? Default: yes.
3. Keep runs with zero trades too? Default: no (they are noise while writing a script).


## Amendments after review (2026-11-27, momus) — these OVERRIDE the sections above

Precondition is done: the optimizer limits are committed (a557bb6a). Start at R1.

1. Recording rule (step 3) and R5a tests: a `None` sample KEEPS `pending`. Only a different key restarts it. Clear `pending` on script switch, compile failure, or no strategy. Record from the first current candidate with the same key once SETTLE has passed. Replace the R5a test "None clears pending" with "None keeps pending; key B restarts".
2. R1 `open()`: parse `{version}` alone first. If version > VERSION: the store is read-only (`writable = false`, empty if the full parse fails) and the file is NEVER renamed to `.bad` nor written. Only a file of a known version that fails to parse goes to `.json.bad`. Add an R1 test: a version-2 file with an unknown origin stays byte-identical after `add`.
3. StoredInput serializes as `{"kind":"int","value":20}` (`#[serde(tag="kind", content="value", rename_all="camelCase")]`, src/model/pine/instance.rs:11-12). Fix the JSON example and any test assertion to that shape.
4. cli.rs `specs()` call sites are :117 and :393 (not :78/:91).
5. `RunHistoryPanel` gets a `dir: PathBuf` field set by `new(dir)`; `switch_script` uses `self.dir`, never `store::dir()`, so tests stay in a temp dir.
6. No per-frame clone of all entries under the lock: keep a revision counter and a cached view snapshot rebuilt only when the revision changes. Serialize to a String under the lock, write the file outside the lock.
7. Property keys: both origins (preview and assistant) normalize properties through `to_values(&to_properties(..))` before building the key and the stored values, so equal settings give equal keys and compare shows no false diffs.
8. The assistant `optimize` returns an error when stopped (ai/optimize.rs:67): `run_with` returns None then (no entry). `clear_results` (pine_studio/optimizer.rs:461) also clears `finished`.
9. Delete has no undo and no confirm (pinned entries are protected from the limit, not from Delete): say so in the docs (R10).
10. Size: worst case is about 4.5 MB per script (20 pinned optimizer entries). Keep the limits; note it in the docs.
