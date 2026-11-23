# OpenChart AI tools, chart data access, drawings and analysis helpers: porting notes (Rust / degenview)

Scope: every tool the OpenChart agent uses to READ market/chart data, to CREATE/MODIFY/DELETE chart drawings, and the analysis helpers (chart-features). All paths are relative to `C:/Backup/CoDiNG/Trading/openchart/` unless prefixed with `DV:` (= `C:/Backup/CoDiNG/Trading/degenview/`). Line numbers are given where useful; the TS files are Effect-TS (Schema = runtime validators + JSON schema source).

## 0. Executive summary (read this first)

1. There is NO dedicated "create drawing" tool. Drawings are a generic Resource (`drawing`, id prefix `drw_`) and the model creates/patches/deletes them through the three generic tools `resource_read` (with `include_schema` to learn the JSON schema), `resource_mutate` (create/patch RFC6902/delete with optimistic `expected_revision`) and `resource_search`. Chart reading is done by 5 dedicated read tools (`chart_snapshot`, `chart_features`, `bars_slice`, `market_data`, `elliott_check`). For degenview the cleaner design is the opposite: dedicated typed tools (degenview ALREADY has these as MCP tools, see section 9).
2. The drawing schema: `{id, type, name?, anchors:[{time(epoch SECONDS, f64), price, axisId?}], style:{lineColor,lineWidth,lineStyle,fillColor?,textColor,fontSize,opacity,startCap,endCap,middlePoint,priceLabels}, locked, hidden, text?}` plus kind-specific fields (`annotation`, `agent_session`, `volume_profile`, `anchored_vwap`). 24 types. The row envelope adds server id, revision, dashboardId, provider, listing.
3. Ownership by agent session is NOT stored on drawings. Only: (a) the `agent_session` drawing type (a selection range that is BOUND to an agent Session via binding key `drawing:<resourceId>`, used by the "Chart Explain" feature) and (b) a naming convention: `data.id` = `"chart-explain:<selectionDrawingId>:event:<sourceUrl>"` for annotations the explain agent writes. There is no `ownerSessionId` field.
4. Live propagation: SQLite temp triggers collect changed rows per transaction -> after commit publish `resource.changed {resource,id,revision}` over one SSE stream -> the React app invalidates the TanStack query for that resource (100 ms audit-time debounce) -> `useDrawingResources` re-projects rows into chart state (`upsertDrawingObject`/`removeDrawingObject`). Agent edits therefore appear on the open chart within ~100-300 ms with no special agent->UI channel.
5. chart_features is the heart of "thorough analysis": ATR(14) Wilder -> ATR/percent ZigZag pivots (confirmed+provisional) -> HH/LH/EH/HL/LL/EL structure + trend + invalidation -> divergence (regular/hidden) of every own-pane indicator output between consecutive same-kind pivots -> S/R zones (clustered pivot prices, scored) -> Fibonacci confluence (3 last legs + zones) -> numeric checks of the user's drawings (anchor on bar extreme, touches, closes beyond). Algorithms are small and fully specified in section 5; port them 1:1 to Rust (pure functions over `&[FeatureBar]`).
6. The prompt contract (section 6) is tiny: call `chart_features` FIRST, then `chart_snapshot` for a visual check, `bars_slice` to zoom (<=201 bars), never pull >~200 raw bars, Elliott = model proposes count, `elliott_check` validates rules, present only valid ones, detectors are evidence not signals.

---

## 1. Tool framework (how a tool is defined, called, permissioned)

Files: `server/agent/tool/tool.ts` (defs), `server/agent/tool/registry.ts` (list of builtins), `server/agent/tool/tools/*.ts`, `server/agent/profiles/builtin.ts` (permissions), `server/agent/tool/tools/errors.ts`.

- A tool = `Tool.define(id, Effect.succeed({description, parameters: Schema, execute}))`. `parameters` is the ONLY contract: provider JSON-schema is derived from it; input is decoded ONCE with strict mode (`onExcessProperty:"error"`: unknown keys are rejected) and a decode failure becomes `InvalidArgumentsError` returned to the model as a tool error.
- `execute(args, ctx)` returns `{title: string, metadata: {}, output: ToolModelOutput, evidence?, attachments?}`.
  - `output` is either `{type:"json", value}` or `{type:"text", value:string}`. Chart tools return `json`; Resource tools return `text` = `JSON.stringify({status:"ok"|"rejected", ...})`.
  - `attachments` = `[{type:"file", mime, filename, url:"data:image/png;base64,..."}]` (only chart_snapshot uses it). The host materializes it as a FilePart for the model (image content block).
- `ctx` = `{rootRunID, sessionID, messageID, callID, agent, messages, metadata(fn), ask(fn)}`. Every tool begins with `yield* ctx.ask({permission: "<tool_id>", patterns:[...], always:["*"], metadata: input})`. The host's permission service decides (allow/ask/deny). Profile "analyst" statically allows every tool (`builtin.ts` lines 25-47: `{action: tool_id, resource:"*", decision:"allow"}`; `save_alert_rule` -> resource `alert_rule`, `save_widget` -> `custom_widget`, `publish_post` -> `post`). Permission refusals (`DeclinedError, BlockedError, CorrectedError`) are NOT converted to tool results; they fail the call and the run handles them (user typed a correction etc.).
- Registry (`registry.ts`) builtin ids: `echo, workflow, task, resource_read, resource_mutate, resource_search, read_transcript, search_transcript, create_schedule, save_alert_rule, save_widget, symbology_search, publish_post, market_data, chart_snapshot, chart_features, bars_slice, elliott_check, dataset_select, tea_check, tea_run`. The models see all of them (21 tools); this document covers the chart/market/resource/analysis ones.
- Errors (`errors.ts`): `MarketDataWindowTooLarge{bars,maximum}`, `ChartSnapshotUnavailable{reason}`, `DatasetWindowTooLarge`, `TeaRunOutputTooLarge`, `ResourceArgumentsError{detail, allowedKeys?, issues?}`, `InvalidCursor`. Effect failures in chart tools surface to the model as tool-error text (message strings quoted below, useful to copy verbatim).
- IMPORTANT invariant (tool/AGENTS.md): tool metadata must never carry business inputs; tools never write transcript state.

### Rust port notes (framework)
degenview already has the exact shape: `DV:src/service/llm/mod.rs` `ToolSpec{name,description,schema:Value}`, `ToolCall{id,name,input,malformed}`, `ToolResult`, `LlmProvider::stream_turn`, and the loop `DV:src/pine_studio/ai/agent.rs` (`MAX_ROUNDS=12`, `MAX_REPEATS=3`, `Progress::{Text,Said,ToolStarted,ToolDone}`). Add a second `ToolBox` (e.g. `src/chart_ai/tools.rs`) implementing `specs()` / `run(&ToolCall,&AtomicBool)->Outcome`. Derive `schema` with `schemars` from serde input structs (`#[serde(deny_unknown_fields)]` = OpenChart's strict decode). Outputs: return JSON text (`serde_json::to_string`) as content; images go as an image content block (base64 PNG) - check `Outcome` / `ChatMessage` in `mod.rs` for whether an image block exists; if not add `Block::Image{media_type,data}` (Anthropic tool_result content may contain image blocks).
Permission: map `ctx.ask` to degenview's MCP-style `Permission` enum (`DV:src/model/mcp`, e.g. `Permission::DrawingsRead`, `ChartsCandlesRead`) + the confirmation gate `DV:src/mcp/confirm.rs`; in-app AI should auto-allow reads and gate writes the same way the MCP server does.

---

## 2. Shared chart-cell loader (used by 4 of the read tools)

File `server/agent/tool/tools/chart-cell.ts` (lines 1-207).

### 2.1 Constants and helpers
- `defaultCountBack = 300`, `maximumBars = 2000` (hard cap on returned window for chart tools; `market_data` has its own 1000), `strict` parse options, `between(min,max)` = Int range check.
- `drawingLabel(item)`: first non-empty of `item.text`, `item.title`, `item.name`.
- `priceBar(row)`: Feed row {time ms, open, high, low, close, volume} -> chart bar `{time: ms/1000 (SECONDS), open, high, low, close, volume?}`. A row with any non-finite OHLC is DROPPED.

### 2.2 `loadChartCell(input)` algorithm
Input `CellRequest`: `{dashboardId, cellId?, resolution?, from?, to?: number|"now", countBack?, includeDrawings? (default true), around?: {at, before, after, extra?}}`.
1. Load the Chart resource by `filter:{dashboardId}, limit 1` (one chart per dashboard, unique). Pick cell by `cellId` or `cells[0]`. Failure messages (ChartSnapshotUnavailable.reason): `"Dashboard X has no chart."`, `"Chart cell X does not exist; cells: a, b."` / `"The chart has no cells."`.
2. `source = getMainSource(cell)` = the market source bound to the series with `role==="main"` (`{id, provider, listing:{symbol,currency,...}}`).
3. `series = barsSeries(source, {resolution: input.resolution ?? cell.resolution, session: cell.session, adjustment: cell.adjustment})` (provider+listing+resolution+session+adjustment = the Feed series identity).
4. Window: `step = resolutionMs[resolution]`. If `around`: `countBack = before+after+2+(extra??0)`; `to = at + (after+1)*step` (exclusive). Else `countBack = input.countBack ?? 300`; `to = (to===undefined||"now") ? Clock.now : to`. `from = input.from ?? to - countBack*step`. If `from>=to` -> `"from must be before to."`.
5. Drawings (if `includeDrawings`): page through `drawingResource.list{filter:{dashboardId, provider}, limit:200, cursor}`; keep rows where `!row.data.hidden` AND `providerListingKey(row)===providerListingKey(source)` (same provider+listing). Result is `Drawing.Item[]` (the `data` field, not the envelope).
6. `bars.observe({...series, from, to, countBack})` inside a scope (opens and releases the Feed subscription; no live subscription). If `numRows > 2000` -> `MarketDataWindowTooLarge` ("Market data returned N bars, exceeding the 2000-bar maximum. Shorten the time window or use a coarser resolution.").
7. Convert rows with `priceBar`; if `input.from` given, keep bars with `time*1000 >= from` (Feed may extend backwards to satisfy countBack); if fewer than 2 remain, fall back to all. Empty -> `"No bars for SYMBOL RES in [from, to). Widen the window or change the resolution."`
8. Returns `{chart, cell, source, series, to, drawings, bars, hasMoreBefore}` where `hasMoreBefore = snapshot.hasMoreBefore || rendered.length < all.length`.

Resolution literals: `"1s","1m","5m","15m","30m","1h","4h","1d","1W","1M"` (`CHART_RESOLUTIONS`, `server/resources/chart/schema.ts`). Sessions: `regular|extended|24h`. Adjustment: `raw|split|...` (`Adjustment.literals` from `@openchart/feed`).

### Rust port notes
Make a `ChartCellLoader` over degenview's chart state: degenview charts are (workspace_id, chart_id) with one main market (`InstrumentId`) and a timeframe - there is no dashboard/cell/pane nesting to port. Replace `dashboardId+cellId` by `(workspace_id, chart_id)` strings as the MCP tools do (`DV:src/mcp/chart/tools.rs` `parse_workspace_id/parse_chart_id`). Bars: degenview's loaded bars (500-1500) via the same path as `degenview_get_candles` (`DV:src/mcp/chart/data.rs`, 1355 lines) - cut at the replay position. Keep OpenChart's rule: bars with non-finite OHLC are dropped; time unit: choose ONE (degenview Anchor uses `time_ms: i64`; OpenChart drawings use epoch SECONDS f64; the tool JSON for the model should use ISO-8601 UTC strings as degenview MCP already does, see `9`).

---

## 3. Read tools (market and chart data)

Common conventions: times in/out are epoch ms in tool inputs (`from/to/at`) and UTC ISO strings in outputs (`timeText`: `YYYY-MM-DD` for 1d/1W/1M else `YYYY-MM-DDTHH:MM`); prices rounded to 6 significant digits (`price()` = `Number(v.toPrecision(6))`), indicator values to 4; NaN/inf -> `null`. Every tool calls `ctx.ask` first.

### 3.1 symbology_search
File `tools/symbology-search.ts` (58 lines). Permission patterns = the queries.
Description (verbatim): "Search current market data providers by up to 10 ticker or company-name queries. Supply a nonempty queries array and a positive integer limit per query; optionally filter by assetClass. Returns an array in query order, each {query, listings} with ProviderListing objects ({provider, listing}). Preserve both provider and listing: symbols and listing IDs belong to their provider, and results from different providers are not merged into one security. No matches for a query returns an empty listings array; an unavailable or failed source fails the whole call."
Input: `{queries: string[1..10], limit: positive int, assetClass?: AssetClass}` (strict).
Output: `[{query, listings:[{provider, listing:{symbol,currency,venue?,id?...}}]}]`. Calls `services.symbology.search({limit, assetClass, query, indexed:false})` per query (sequentially via forEach). Side effects: none.
Port: map onto degenview's symbol picker backend (`docs/symbol-picker.md`); output `{query, matches:[{provider, symbol, name, exchange, asset_class, instrument_key}]}`. The key point is keeping the provider-qualified identity (`InstrumentId::key()` in degenview `DV:src/model/market/instrument.rs`).

### 3.2 market_data
File `tools/market-data.ts` (132 lines). Permission pattern `provider:symbol`.
Description (verbatim core): "Read market bar data through Feed. Supply {request: {...}}. Use operation: 'capabilities' with provider and listing to discover supported resolution/session/adjustment combinations and delivery modes. Use operation: 'bars' with the same provider and listing plus resolution, session, adjustment, from, to and countBack. Copy provider and listing from symbology_search or a saved chart; preserve their source identity. Times are epoch milliseconds; from is inclusive and numeric to is exclusive. to: 'now' returns one finite snapshot, without a subscription. countBack (1–1000) is a minimum: the complete window is returned, extended backwards when needed. More than 1000 returned bars fails; shorten the window or use a coarser resolution. The result includes series, inspected range, hasMoreBefore and ascending OHLCV bars; missing cells are null. Empty bars is valid. The cutoff is not a freshness guarantee, and the latest candle may still be forming. Capabilities describe source delivery modes; do not assume real-time quotes or a fixed delay. Source errors fail the call. Prefer chart_features to evaluate a chart; for raw bars set format: 'columns' (one array per field, much smaller than the default 'rows' of objects)."
Input (envelope object so the union works with provider SDKs): `{request: Capabilities | Bars}` where
- `Capabilities = {operation:"capabilities", provider, listing}` (`ProviderListing.fields`);
- `Bars = {operation:"bars", provider, listing, resolution, session, adjustment, from: int, to: int|"now", countBack: int<=1000, format?: "rows"|"columns"}` (`BarsRequest` fields).
Output capabilities: `{provider, listing, capabilities}`. Output bars: `{series:{provider,listing,resolution,session,adjustment}, range, hasMoreBefore, bars}` with `bars` = `[{time(ms),open,high,low,close,volume}]` (rows) or `{time:[],open:[],high:[],low:[],close:[],volume:[]}` (columns). Fails with `MarketDataWindowTooLarge` when `numRows > 1000`. `to:"now"` resolves to Clock.now numerically BEFORE observing (stable cutoff).
Port: equals `degenview_get_candles` (already exists: `limit` 1..MAX_CANDLES, `before` cursor, rows under named `columns`, `summary` highest high/lowest low, forming flag). Add the `columns` format and keep "prefer chart_features" guidance. No change needed except format.

### 3.3 chart_snapshot
File `tools/chart-snapshot.ts` (158 lines). Permission pattern `dashboardId`.
Description (verbatim): "Render a PNG snapshot of a dashboard chart so you can look at it: candles of the cell's main listing, the cell's Indicators (Tea and Pine) and the saved Drawings on that dashboard/listing (trend lines, fibs, text, channels and so on). Indicators run with their saved parameters on the same bars, with warm-up; their numeric outputs, plots (line, histogram, area) and horizontal lines are drawn, overlays on the price pane and the others in their own pane. Fills, shapes, characters, backgrounds, bar colors, zones, segments, candles and volume profiles are not drawn; the result lists them as skipped. Plot offsets and per-bar colors are not applied. Supply dashboardId; cellId selects a chart cell (default the first cell). resolution (1s, 1m, 5m, 15m, 30m, 1h, 4h, 1d, 1W, 1M) defaults to the cell's saved resolution. Times are epoch milliseconds: from is inclusive, to is exclusive or 'now' (default). countBack (1-2000, default 300) is the minimum number of bars when from is omitted. You are not limited to the user's current view: zoom out with a wider from/to or a coarser resolution such as 1W or 1M to see longer-term context, or zoom in with a narrow window or finer resolution. The user's visible range on each chart cell may be supplied in the page context (visible.from/to in epoch ms); reuse it to see what the user sees. width/height set the image size in CSS pixels (default 1200x700). includeDrawings: false hides saved drawings; includeIndicators: false skips Indicators. The JSON result reports provider, symbol, resolution, the rendered bar range, barCount, hasMoreBefore, the drawings shown and, per Indicator, its pane, drawn and skipped outputs, the last value of each drawn output, or the error that kept it off the image (other Indicators still render); the image is attached."
Input: `{dashboardId, cellId?, resolution?, from?: int, to?: int|"now", countBack?: 1..2000, width?: 320..2400, height?: 200..1600, includeDrawings?: bool, includeIndicators?: bool}`.
Execution: `loadChartCell` -> optional `cellIndicators` (3.3.1) -> `renderToBuffer(assembleChartState({symbol, resolution, drawings, indicators:[specs], output:{width,height}}, {bars}, {name: data}), {width,height,ratio:1,format:"png"})`. Render failure -> `ChartSnapshotUnavailable("Rendering failed: ...")`.
Output JSON: `{dashboardId, chartId, cellId, provider, symbol, resolution, session, adjustment, range:{first,last (ms), firstIso,lastIso}, barCount, hasMoreBefore, image:{width,height,mime:"image/png"}, indicators:[IndicatorSummary], drawings:[{id,type,label?}]}` + attachment `{type:"file", mime:"image/png", filename:"SYMBOL-RES.png", url:"data:image/png;base64,..."}`.
Side effects: none (nothing persisted). Rendering is server-side headless: `common/chart-core/src/headless/render.ts` uses `@napi-rs/canvas` (Skia) and the SAME `repaint()` pipeline as the browser; `ChartSpec.drawings` are saved Drawing items painted by the normal paint code (`headless/AGENTS.md`); CSS `var()` colors cannot resolve so a concrete theme (dark default) is supplied and drawings too close to the background colour are recolored to a contrast colour. `renderToBuffer` is synchronous (no rAF).
#### 3.3.1 cellIndicators (file `tools/chart-snapshot-indicators.ts`, 246 lines)
For each pane of the cell, for each series binding with `source.kind==="indicator"`, group outputs by `indicatorId`; `overlay` = pane contains the main series. For each indicator: load Indicator resource, `compileIndicator` (Tea script), `Tea.indicatorOutputs`, `Tea.teaParameters(definition, parameterOverrides)`, run `tea.observe({... from: bars[0].time*1000, to, countBack:1, warmupBars: Tea.standardWarmupBars})`, index rows by time. For every bound output: kinds `numeric|series|horizontal-line` are drawable, others recorded in `skipped` with their kind; `display==="none"` -> skipped as `"hidden"`. Style (color rgba, lineWidth, lineStyle, seriesType Line/Histogram/Area from `style: histogram|columns -> Histogram; area|areabr -> Area`) is taken from the LAST styled point. Failure of one indicator -> summary with `error` (other indicators continue; interrupt cancels everything). Duplicate display names get `" #2"` suffix. `IndicatorSummary = {id, name, pane:"price"|"own", drawn:[], skipped:[{output,kind}], last:{output: number|null}, error?}`. `indicatorSeries()` flattens to `{id:"<name>.<output>", indicator, output, pane, values:(number|null)[]}`; `featureSeries()` additionally drops constant series (all finite values equal) and de-duplicates ids with `" #n"`.
Port: degenview has a CPU snapshot pipeline: `DV:docs/snapshots.md` (egui meshes rasterized by `service/snapshot/raster.rs`; scene via `ui/chart/snapshot_scene.rs`; PNG; 8 MiB cap) and the MCP tool in `DV:src/mcp/snapshot.rs` (Begin job then poll every 100 ms; `SnapshotScale`). So `chart_snapshot` = reuse `SnapshotCommand::Begin/Poll` and feed the PNG bytes into an image content block. Add optional `viewport` (from/to) via `SnapshotFrame.viewport` and `include_indicators` (`SnapshotInput.frame.include_indicators` exists). Indicator summaries: derive from degenview's last script run outputs (`ChartCard::snapshot_outputs`).

### 3.4 chart_features
Detailed in section 5 (it is the analysis tool). Registered id `chart_features`, permission pattern `dashboardId`.

### 3.5 bars_slice
File `tools/bars-slice.ts` (154 lines). Constants: `defaultSide=20`, `maximumSide=100`, `indicatorWarmup=300`, fields `open|high|low|close|volume`, default fields `[high,low,close]`.
Description (verbatim core): "Zoom in on one point of a dashboard chart: at most 201 bars around `at` (epoch ms, for example a pivot or Drawing anchor time reported by chart_features) as compact columns, never row objects. It reads the same cell as chart_snapshot and chart_features (dashboardId, optional cellId, resolution). before and after (0-100, default 20) count bars on each side of the bar at or just before at. fields picks any of open, high, low, close, volume (default high, low, close). indicators lists series ids exactly as chart_features reports them, such as "RSI.rsi" (default none); ids that are not found come back in unknownIndicators and never fail the call, and an Indicator that fails to run is listed in indicatorErrors. The result is {meta: {symbol, resolution, atIndex, atT, count}, t: [UTC ISO times], <field>: [numbers, null when missing], indicators: {id: [numbers]}}; atIndex is the position of the bar at or before at in every array. Prices are rounded to 6 significant digits and Indicator values to 4. Prefer chart_features for evaluating a chart; use this only to inspect a few bars."
Input: `{dashboardId, cellId?, resolution?, at: int (ms), before?: 0..100, after?: 0..100, fields?: ("open"|"high"|"low"|"close"|"volume")[], indicators?: string[]}`.
Algorithm: `loadChartCell({includeDrawings:false, around:{at,before,after, extra: indicators? 300 : 0}})`; anchor = last bar with `time*1000 <= at` (none -> `ChartSnapshotUnavailable("No bar for SYM RES at or before AT; the data starts later.")`); `first=max(0,anchor-before)`, `end=min(len, anchor+after+1)`; slice; indicators run over all loaded bars (+warmup) and sliced to `[first,end)`.
Output example:
```json
{"meta":{"symbol":"AAPL","resolution":"1d","atIndex":20,"atT":"2025-03-14","count":41},
 "t":["2025-02-13","..."],"high":[185.2,null],"low":[181.1],"close":[184.0],
 "indicators":{"RSI.rsi":[55.1,54.8]},"unknownIndicators":["Foo.bar"],"indicatorErrors":[{"indicator":"X","error":"..."}]}
```
Port: pure slicing over bars; indicator ids = `"<indicator title>.<output name>"`; degenview's script outputs live per chart card (Pine) - expose them as `"<title>.<plot title>"`.

### 3.6 dataset_select
File `tools/dataset-select.ts` (96 lines). Reads a workspace_dataset (user CSV time series) through the chart read path. Input = `SeriesRequest` (`{id, from?, to?}` epoch ms). Output `{status:"ok", rows:[{time(ms), <col>: value|null}]}` or `{status:"rejected", reason: <tag>, detail}` (a rejected dataset is NOT an exception: the model fixes the CSV). >1000 rows -> `DatasetWindowTooLarge`. Not needed for the first port.

### 3.7 elliott_check
Described in 5.7.

### 3.8 save_alert_rule (briefly)
File `tools/save-alert-rule.ts`: calls `alertRuleResource.transitions.save` with input schema `alertRuleResource.transitionDefinitions.save.input`: complete `{name, enabled, repeat, alertable}`; `rule:{id, expectedRevision}` for update. `alertable` = self-contained Tea source + config, OR a Drawing reference (drawing resource id + operator + market inputs - drawing-based alerts reference the `drawing` Resource, geometry stays on the drawing). Validation: all definitions (even disabled) must compile, emit an Alert and pass config validation; failure leaves the rule unchanged and returns diagnostics. Output `{status:"ok", resource:"alert_rule", entity}` or `{status:"rejected", code, message,...}`. Degenview: map to the existing MCP alert tools `DV:src/mcp/alert/`.

### 3.9 tea_check / tea_run (briefly)
`tea_check`: compile a Tea (OpenChart's Pine-like script language) source or path; returns `declaration, definition, alertOutputs`; with `config` validates input bindings; no data fetched. `tea_run`: run over finite window `{path|source, config, from, to}`; "A Bars input loads market data and warmup from Feed", or a `Samples` input `{_tag:"Samples", rows:[{time,open,high,low,close,volume}]}`; returns `range, rows, alertOutputs, declaration, definition`; output cap `TeaRunOutputTooLarge` (max rows / serialized characters). Prompt guidance: custom checks must emit only EVENT rows, not every bar. Degenview equivalent: Pine runtime + `DV:src/pine_studio/ai/tools.rs` `compile` / `profile` tools and `DV:src/mcp/pine/`.

---

## 4. chart_features tool (the main analysis entry point)

File `tools/chart-features.ts` (618 lines). Permission pattern `dashboardId`.

### 4.1 Input schema (`Parameters`, strict)
```
dashboardId: string
cellId?: string
resolution?: "1s"|"1m"|"5m"|"15m"|"30m"|"1h"|"4h"|"1d"|"1W"|"1M"
from?: int (ms)  to?: int (ms) | "now"  countBack?: int 1..2000 (default 300)
includeDrawings?: bool (default true)   includeIndicators?: bool (default true)
pivot?: {mode:"atr", multiple?: >0 (default 3), period?: int 1..100 (default 14)} | {mode:"percent", percent: >0}
alignWindow?: int 0..10 (default 2)     maxPivots?: int 5..100 (default 40)
include?: ("levels"|"fib")[] (max 2, default both)
```
Other constants: `maximumDivergences=30`, `maximumDrawings=30`, `maximumLevels=8`, `maximumConfluences=8`, `fibLegs=3`, `touchAtr=0.25`.

### 4.2 Description given to the model (verbatim)
"Evaluate a dashboard chart numerically, the preferred way to read it: code reads the bars and you read a compact JSON result with no raw bars. It reads the same cell as chart_snapshot (dashboardId, optional cellId, resolution, from/to epoch ms, countBack 1-2000 default 300; the user's visible range may be supplied in the page context as visible.from/to in epoch ms, reuse it to analyse what the user sees) and returns: meta (provider, symbol, resolution, barCount, first/last bar time, hasMoreBefore, pivot parameters, priceStep, atrLast); a table of the last maxPivots (5-100, default 40) confirmed zigzag pivots with bar index i (0-based in the returned window), time, kind H/L, price, structure label (HH/LH/EH/HL/LL/EL), the bar where it was confirmed and the value of every Indicator output at the pivot (alignWindow 0-10 bars, default 2, picks the output's extreme near the pivot); the provisional unconfirmed extreme; market structure (trend, invalidation price, last labels); regular and hidden divergences of every own-pane Indicator output (oscillators) between consecutive pivots, plus a per-pair summary so absence is informative (overlay outputs such as moving averages appear in the pivot table but are skipped for divergence); per Indicator its pane, last values or error (one failing Indicator does not fail the call); and checks of the saved Drawings against the data (anchor bar, nearest pivot, whether the anchor sits on the bar's extreme; for trend lines and rays touches and closes beyond the line, for horizontal lines touches and closes above/below; other types report anchors only). pivot sets the swing size: {mode:"atr", multiple (default 3), period (default 14)} or {mode:"percent", percent}. Prices are rounded to 6 significant digits (priceStep is null: no price step is known) and Indicator values to 4. Times are UTC ISO strings (date only for 1d, 1W, 1M). includeDrawings: false skips Drawings; includeIndicators: false skips Indicators. include (array of "levels" and "fib", default both) turns on the support/resistance zones (levels: clustered confirmed pivot prices as a table of low, high, mid, support/resistance role against the last close, pivot count, bar touches after the first pivot, first/last pivot bar, distance from the last close in ATR and score; at most 8) and the Fibonacci confluence (fib: places where retracement/extension levels 0.236-0.786 and 1.272/1.618 of the last 3 legs meet each other or a zone, as price, low, high, number of distinct legs, zone hit and sources "ratio@legEndBar" or "zone"; at most 8). Pair it with chart_snapshot for a visual check of what the numbers say."

### 4.3 Pipeline (execute, lines ~330-600)
1. `loadChartCell(input)` -> `bars` (seconds), `cell`, `series`.
2. `options` = percent mode as given, else atr `{multiple ?? 3, period ?? 14}`.
3. Indicators (if enabled): `cellIndicators` -> `featureSeries(drawables)` (constant series dropped).
4. `feature[i] = {time: ms, high, low, close}`. `atrValues = atr(feature, options.mode==="atr" ? options.period : 14)`; `atrLast` = last non-null; `atrAt(i) = atrValues[i] ?? atrLast ?? 0`.
5. `zigzag = zigzagPivots(feature, options)` -> `{pivots, provisional}`.
6. `structure = marketStructure(zigzag.pivots, {tolerance: 0.05*atrLast})`; `confirmed` = labeled pivots with `confirmedAt!==null`; `reported = confirmed.slice(-maxPivots)`.
7. Divergences: only over series with `pane==="own"` (oscillators): `divergences({bars, pivots, series:[{id,values}], options:{alignWindow, maxPairs: maxPivots}})`. Reported rows are filtered to those whose p2 pivot is in `reported`, sorted by `confirmedAt` desc then pivot index desc, capped at 30.
8. If `include` has levels or fib: `zones = supportResistance({bars, pivots, atr: atrValues, options:{maxZones:8}})`. If fib: `confluences = fibConfluence({levels: fibLevels({pivots, legs:3}), zones, atr: atrLast ?? 0, max: 8})`.
9. Drawing checks (`checkDrawing`, 5.8) for the first 30 drawings (`drawingsOmitted` = remainder).

### 4.4 Output JSON (tables are `{columns:[...], rows:[[...]]}` to save tokens)
```json
{
 "meta": {"dashboardId":"dsh_..","cellId":"ccl_..","provider":"yfinance","symbol":"AAPL","resolution":"1d",
          "barCount":300,"first":"2024-01-02","last":"2025-03-14","hasMoreBefore":true,
          "pivot":{"mode":"atr","multiple":3,"period":14},"alignWindow":2,"priceStep":null,"atrLast":3.21},
 "pivots": {"columns":["i","t","kind","price","label","confirmedI","RSI.rsi","..."],
            "rows":[[12,"2024-01-18","H",187.5,"HH",15,71.2]]},
 "levels": {"columns":["low","high","mid","role","pivots","touches","firstI","lastI","distAtr","score"],"rows":[...]},
 "fibConfluence": {"columns":["price","low","high","legs","zone","sources"],"rows":[[180.1,179.9,180.3,2,true,"0.618@120,zone"]]},
 "provisional": {"i":298,"t":"2025-03-12","kind":"L","price":171.2} | null,
 "structure": {"trend":"up"|"down"|"range","invalidation":171.2|null,"lastLabels":["HH","HL","HH","HL","HH","HL"]},
 "divergences": {"columns":["series","kind","side","p1i","p2i","priceDelta","indDelta","confirmedI","stillValid"],"rows":[...]},
 "pairs": {"columns":["kind","p1i","p2i","confirmedI","checked","skipped","regular","hidden","none"],"rows":[...]},
 "divergenceSkipped": [{"series":"EMA.ema","reason":"overlay"}],
 "indicators": [{"name":"RSI","pane":"own","outputs":{"RSI.rsi":55.1},"error":"..."?}],
 "drawings": [ {"id":"..","type":"trend_line","label"?,"anchors":[{...}],"checks"?:{...},"issues":[...]} ],
 "drawingsOmitted": 3
}
```
(`levels` rows present only if `include` has "levels"; `fibConfluence` only with "fib".) The pivot table has one extra column per indicator series id (`"<name>.<output>"`), filled with `valueAt(values, pivot, alignWindow)` (5.5).

### 4.5 Rust port notes
Create `src/chart_ai/features/{atr,pivots,structure,levels,fib,divergence,elliott,drawings_check}.rs` as pure modules over `struct FeatureBar{time_ms:i64, high:Option<f64>, low:Option<f64>, close:Option<f64>}` (keep Option: the TS tolerates null highs/lows). No external crates needed beyond `serde`. Round numbers with a helper `fn sig(v:f64, digits:u32)->Option<f64>` (use `format!("{:.*e}")` parse, or scale by 10^(digits-1-floor(log10|v|))). Tables as `struct Table{columns:Vec<String>, rows:Vec<Vec<serde_json::Value>>}`. Unit-test against the OpenChart tests (`server/agent/chart-features/*.test.ts` are good fixtures: copy their cases).

---

## 5. Algorithms of chart-features (exact, port 1:1)

Dir `server/agent/chart-features/`. All operate on `FeatureBar{time(ms), high|null, low|null, close|null}`.

### 5.1 ATR (`atr.ts`, 54 lines): Wilder RMA of True Range, warm-up by simple mean
```
atr(bars, period=14) -> Vec<Option<f64>> (same length)
state: prev_close=None, value=None, sum=0, count=0
for bar in bars:
  if high or low is null: out.push(value); continue          # carries last ATR forward, does NOT update prev_close
  range = high - low
  tr = prev_close.is_none() ? range : max(range, |high-prev_close|, |low-prev_close|)
  if close non-null: prev_close = close
  if value.is_none(): sum += tr; count += 1; if count == period { value = sum/period }   # SMA seed; None before
  else: value = (value*(period-1) + tr)/period
  out.push(value)
```
Note: out[i] is None for the first period-1 bars (and the seeded value appears at index period-1).

### 5.2 ZigZag pivots (`pivots.ts`, 133 lines): non-repainting, confirmed after a reversal of size T
Options: `{mode:"percent", percent}` or `{mode:"atr", multiple, period=14}`. Threshold at bar j for extreme price x: percent -> `x*percent/100`; atr -> `atr[j]*multiple` or None when ATR is not yet available (then no turn is possible).
```
struct Pivot{index, time, kind:'H'|'L', price, confirmed_at: Option<usize>, confirmed_time}
state: max=None, min=None (initial-leg extremes), leg=None|Up|Down, candidate=None
for j, (high, low) in bars (skip bars with null high/low):
  if leg is None:                                  # still looking for the first swing
     max = high>max.price ? (j,high) : max ; min = low<min.price ? (j,low) : min
     hiT = threshold(max.price, j); loT = threshold(min.price, j)
     turnDown = hiT.is_some() && low  <= max.price - hiT
     turnUp   = loT.is_some() && high >= min.price + loT
     if !turnDown && !turnUp: continue
     if turnDown && (!turnUp || max.index <= min.index):
          push H(max, confirmed_at=j); leg=Down; candidate=(j, low)
     else push L(min, confirmed_at=j); leg=Up; candidate=(j, high)
     continue
  if leg == Up:
     if high > candidate.price: candidate = (j, high)
     size = threshold(candidate.price, j)
     if size.is_some() && low <= candidate.price - size: push H(candidate, confirmed_at=j); leg=Down; candidate=(j, low)
  else (Down):
     if low < candidate.price: candidate = (j, low)
     size = threshold(candidate.price, j)
     if size.is_some() && high >= candidate.price + size: push L(candidate, confirmed_at=j); leg=Up; candidate=(j, high)
provisional = leg.is_some() ? Pivot{candidate, kind: leg==Up ? 'H' : 'L', confirmed_at=None} : None
```
Subtlety: after a confirmation the new candidate starts at the CONFIRMING bar's opposite extreme (`low` after a high), so a swing can be detected on the same bar it is confirmed; pivot `index` is the extreme bar, `confirmed_at` is the later confirming bar. Keep both: divergences, level building and "known at bar j" logic use `confirmed_at` to avoid look-ahead.

### 5.3 Market structure (`structure.ts`, 66 lines)
Tolerance = 0.05*ATRlast. Iterate confirmed pivots in order; keep the previous pivot of each kind. For a pivot with a previous same-kind pivot: `diff = price - prev.price`; `equal = |diff| <= tolerance`. H: `equal?EH : diff>0?HH : LH`; L: `equal?EL : diff>0?HL : LL`. First pivot of each kind has label `null`.
State from the LAST labels of each kind: (H=HH and L=HL) -> `trend:"up", invalidation = last L pivot price`; (H=LH and L=LL) -> `trend:"down", invalidation = last H pivot price`; else `trend:"range", invalidation:null`.
Output enum `StructureLabel{HH,LH,EH,HL,LL,EL}`.

### 5.4 Support/resistance zones (`levels.ts`, 120 lines)
Inputs: bars, pivots, atr array, `tolerance=0.5` (x ATR), `maxZones=8`.
```
unit = last non-null ATR; last_close = last non-null close; if unit<=0 or none -> return []
known = pivots with confirmed_at != None && confirmed_at < n && index < n, sorted by (price, index)
groups = single-linkage clusters on sorted prices: new group when pivot.price - group.last.price > tolerance*unit
zone per group: low=first.price, high=last.price, mid=(low+high)/2,
  pivots=len, highs=#H, lows=len-highs, firstIndex/lastIndex = min/max pivot index
  barTouches = count of bars i in (firstIndex+1 .. n) not own pivot bars, with high non-null/low non-null, where bar.high >= low && bar.low <= high
  role = mid < last_close ? "support" : "resistance"
  distanceAtr = |mid - last_close| / unit
  score = pivots*2 + barTouches*0.5 + lastIndex/max(1,n-1)
return top maxZones by (score desc, lastIndex desc), then sorted by mid ascending
```

### 5.5 Divergence (`divergence.ts`, 205 lines)
`valueAt(values, pivot, window)`: if window<=0 -> `values[pivot.index]` (finite else None). Else scan i in [max(0,index-window) .. min(index+window, confirmed_at)] (never beyond the confirming bar: no look-ahead) and return the MIN (pivot kind L) or MAX (kind H) finite value. 
`stillValid(bars, p)`: no later bar (from index+1 to end) has low < p.price (for L) / high > p.price (for H).
`divergences({bars, pivots, series, options:{alignWindow=0, maxPairs?}})`:
```
confirmed = pivots with confirmed_at/time non-null
for kind in [L, H]: same = confirmed of that kind; pairs of consecutive same-kind pivots (p[i-1], p[i]); keep last maxPairs pairs of each kind
sort all pairs by (p2.confirmed_at, p2.index)
for (p1,p2) in pairs:
   a=p1.price, b=p2.price, bullish = p2.kind==L, valid = stillValid(bars, p2)
   for each series: v1=valueAt(p1), v2=valueAt(p2); if any None -> skipped++ ; else checked++
       if b != a && v2 != v1:  priceUp = b>a; valueUp = v2>v1
          if priceUp != valueUp:                       # price and indicator disagree
              kind = (priceUp == !bullish) ? regular : hidden
          # L pair: price lower-low & ind higher-low => priceUp=false == !true=false => regular (bullish regular)
          #         price higher-low & ind lower-low  => hidden bullish
          # H pair: price higher-high & ind lower-high => priceUp=true == !false => regular (bearish regular)
       none++ when no divergence else regular++/hidden++ and push Divergence{series, kind, side: bullish?"bullish":"bearish",
            p1:{index,time,price,value:v1}, p2:{...}, priceDelta=b-a, indicatorDelta=v2-v1, confirmedAt=p2.confirmed_at, stillValid=valid}
   push PairSummary{kind: p2.kind, p1Index, p2Index, confirmedAt, checked, skipped, regular, hidden, none}
```
The PairSummary rows make "absence of divergence" informative (the model sees checked N, none N).

### 5.6 Fibonacci levels and confluence (`fib.ts`, 142 lines)
Ratios: retracement `[0.236, 0.382, 0.5, 0.618, 0.786]`, extension `[1.272, 1.618]`.
`fibLevels({pivots, legs=3})`: confirmed pivots; for i in max(1, n-legs)..n: `start=c[i-1], end=c[i], length=end.price-start.price` (skip 0); direction up if length>0. retracement price = `end.price - length*ratio`; extension price = `start.price + length*ratio`. Each level carries `leg = end.index` and ratio.
`fibConfluence({levels, zones, atr, tolerance=0.25, max=8})`: return [] if atr<=0. Items = fib levels (price, source {leg,ratio}) + zones (price = zone.mid, source {zone}); sort by price; single-linkage cluster with gap <= 0.25*atr. Cluster: `price = mean`, low/high = min/max, `legCount = distinct legs`, `zoneHit = any zone`, `distinct = legCount + (#zone sources)`. Keep clusters with `distinct >= 2`, sort by (distinct desc, zoneHit desc), take `max`, then sort by price asc. Output sources rendered as `"ratio@leg"` or `"zone"`.

### 5.7 Elliott validation (`elliott.ts` 324 lines, tool `elliott-check.ts` 155 lines)
There is NO automatic wave finder: the model proposes a count from the chart_features pivots; code validates it.
Tool input (strict): `{dashboardId, cellId?, resolution?, from?, to?, countBack?, count:{pattern:"impulse"|"diagonal"|"zigzag"|"flat", points:[{t: int ms, price: finite}] (max 6)}}`. Description (verbatim): "Validate an Elliott wave count that YOU propose against the published rules. It does not find counts: take candidate pivots from chart_features first, then pass count: {pattern: "impulse" | "diagonal" | "zigzag" | "flat", points: [{t, price}]} with t in epoch ms. Impulse and diagonal need 6 points (start of wave 1, then the ends of waves 1-5); zigzag and flat need 4 (start of A, then the ends of A, B, C). Each t is mapped to the bar at or before it. The cell is selected like chart_features (...). The result holds mapped (point, bar index i, time, price), and result: {valid, verdict, hardRules: [{rule, pass, detail}], guidelines: [{name, value, target, pass}], guidelineScore 0-1, anchorIssues (points more than 0.25 ATR from their bar's high or low)}. Hard rules decide validity (point order, alternation, each point the extreme of its segment, wave 2 not beyond the start of wave 1, wave 3 passing wave 1's end and not the shortest, wave 4 outside wave 1 except in a diagonal, zigzag and flat rules); guidelines are Fibonacci-style ratios and alternation. Results are rule checks on a count candidate, not forecasts: present only valid candidates, with their guideline score, and say that."
Tool steps: loadChartCell(includeDrawings false); ATR(14) last; each point time must satisfy `firstMs <= t < lastBarMs+stepMs` else `ChartSnapshotUnavailable("Point k time T is outside the loaded bars of SYM RES (a to b); widen from/to or countBack.")`; map to index = last bar with time<=t.
Output: `{meta:{symbol,resolution,barCount,atrLast}, mapped:[{point,i,t,price}], result:{pattern,direction,valid,verdict,hardRules,guidelines,guidelineScore,anchorIssues}}`.
`validateElliott({bars, atr, count})` algorithm (all comparisons in a "unit" space `u[i] = sign*price[i]` where `sign = sign(p1-p0)`, so up and down counts share code):
1. Hard rules in order (early return with `valid:false, verdict:"not a valid count: <failed rule names>"` after each gate): `pointCount` (6 for impulse/diagonal, 4 otherwise); `indicesInRange`; `indicesIncreasing` (strict); `alternation` (sign!=0 and odd points higher than previous, even lower, in u-space).
2. `extremeOfSegment`: point i is "high" if (sign>0)==(i odd). For each point, bars from points[i-1].index to points[i+1].index (clamped) must not exceed the point's bar high (or low) by more than `1e-5*|ref|`.
3. Impulse/diagonal (lengths `w_k = |u[k]-u[k-1]|`, `w1..w5`): `wave2WithinWave1`: u[2] >= u[0]; `wave3PassesWave1End`: u[3] > u[1]; `wave3NotShortest`: w3 >= min(w1,w5); `wave4OutsideWave1`: diagonal always passes, impulse needs u[4] > u[1]. Guidelines: wave2Retracement r2=w2/w1 in [0.382,0.786]; wave3ToWave1 w3/w1 in [1.382,2.618]; wave4Retracement r4=w4/w3 in [0.236,0.5]; alternation: pass if (r2>=0.5) != (r4>=0.5) OR time ratio t2/t4 >= 2 or <= 0.5 (t = bar count of waves 2/4); wave5Size: w5/w1 in [0.9,1.1] OR w5/(u3-u0) in [0.556,0.68].
4. Zigzag: `bUnderFullRetracement` u[2] > u[0]; `cPassesAEnd` u[3] > u[1]; guideline cToA c/a in [0.618,1.618]. Flat: `bRetracesMostOfA` (B/A >= 0.9); `cReachesAEnd` ((u3-u0)/a >= 0.9); guideline cToA in [1.0,1.65].
5. `anchorIssues`: for each point, off = |point.price - bar extreme (high if "high" point else low)|; flagged if off > 0.25*ATR (or > 1e-9 if ATR=0): `{point,index,price,barPrice,offAtr}`.
6. `valid = all hard rules pass`; `guidelineScore = passed guidelines / total` (rounded 3 dp); verdict "valid count candidate (k/n guidelines met); a rule check, not a forecast".
`HardRule{rule,pass,detail}`, `Guideline{name,value,target,pass,note?}`, `AnchorIssue{point,index,price,barPrice,offAtr}`.
Rust: direct translation; use `enum Pattern{Impulse,Diagonal,Zigzag,Flat}` with `#[serde(rename_all="lowercase")]`.

### 5.8 Drawing checks (`checkDrawing`, inside `chart-features.ts` lines ~110-260)
For each drawing (first 30), anchors are validated against the window:
- `barAt(time)`: None if `time < firstBar.time` or `time >= lastBar.time + step`; else index of last bar with `bar.time <= time`.
- For each anchor: `shown = {t: ISO, price, barI}`; if inside: `tol = 0.25*atrAt(index)`, `distance = min(|price-bar.high|, |price-bar.low|)`, `nearestPivot` = confirmed pivot minimizing |pivot.index-index| (tie: smaller price distance) -> `{i, kind, price}`, `barsOff = nearest.index - index`, `priceOffAtr = (anchor.price - nearest.price)/atr(index)` (3 sig digits), `onExtreme = distance <= tol`.
- If ALL anchors are outside: `issues:["outside window"]` and stop.
- Trend line / ray / extended line with two time-distinct anchors (sorted by time a1,a2): side score = Σ over in-window anchors of (|price-low| - |price-high|); `support = score<0 || (score==0 && a2.price>=a1.price)`; `line(t) = a1.price + (a2.price-a1.price)*(t-a1.time)/(a2.time-a1.time)`. Over all bars NOT anchor bars: `touches` += 1 if bar.time > a1.time and min(|high-level|,|low-level|) <= 0.25*ATR(i); `closeViolations` += 1 if bar.time > a2.time and (support ? close<level : close>level), track `lastViolationI`. checks = `{side:"support"|"resistance", touches, closeViolations, lastViolationI}`. Issues strings: `"anchor k is X ATR from the bar's high/low"` (for anchors not on the extreme), `"N closes beyond the line after anchor 2, last at bar I"`, `"no touches after the anchors"`.
- Horizontal line / horizontal ray (1 anchor): level=anchors[0].price; for ray only bars with time >= anchor time and not the anchor's bar: `touches` (same tolerance), `closesAbove`, `closesBelow` -> checks `{level, touches, closesAbove, closesBelow}`.
- Other types: anchors only (no checks).
Result per drawing: `{id, type, label?, anchors:[...], checks?, issues:[...]}`.

---

## 6. Generic Resource tools (the path the AI uses to create/modify/delete drawings)

Files: `tools/resource-read.ts` (189), `resource-mutate.ts` (86), `resource-search.ts` (65), `resource-shared.ts` (127); catalog `server/resources/catalog.ts` (44 lines).

### 6.1 Catalog
`resources` array (names): `dashboard, chart, indicator, indicator_template, drawing, workspace, agent_schedule, agent_schedule_occurrence, alert_rule, alert_event, trigger, symbology(read-only), post, watchlist, workspace_dataset, custom_widget`. `ResourceName` = literal union of `resource.name`. The analyst prompt injects a bullet list `"- <name>[ (read-only)]: <description>"` built from the catalog (`profiles/prompt/analyst/context.ts`). Drawing's description (`resources/drawing/resource.ts`): "A saved drawing or annotation on a dashboard for a provider-specific listing, including its geometry, style, and visibility. Drawing-based Alert Rules reference this Resource."
Every Resource entity = envelope `{id, revision (int>=1), createdAt, updatedAt (epoch ms)}` (all server-managed, never writable) + body. Ids are branded prefixed strings: `drw_..` drawing, `cht_` chart, `ccl_` cell, `cpn_` pane, `cms_` market source, `csr_` series, `clk_` link.

### 6.2 resource_read
Description (verbatim): "Read a Resource by resource and id, or list with filter/limit/cursor/order/orderBy. Lists default to createdAt ascending; use orderBy: updatedAt and order: desc for most recently updated first. ID reads cannot include list parameters. include_schema returns the entity schema, listKeys and intrinsic mutation input schemas. With include_schema: true, limit: 0 returns only schema (no id/filter/cursor/order/orderBy); a positive limit also returns entity examples. Omitted limit defaults to 50. Follow nextCursor unchanged with the same filter, order and orderBy for more results."
Input (flat object for provider compatibility, then re-parsed strictly against a union): `{resource, id?, include_schema?, filter?: JsonObject, limit?: 0..MAX_PAGE_SIZE, cursor?, order?: "asc"|"desc", orderBy?: "createdAt"|"updatedAt"}`. Three legal shapes: (1) `{resource, include_schema:true, limit:0}` schema only; (2) `{resource, id, include_schema?}` single get; (3) list. `filter` keys are limited to the resource's `listKeys` (for drawing: `dashboardId, provider`; chart: `dashboardId`); unknown keys -> rejected with `allowedKeys`.
Output (text JSON): get -> `{status:"ok", resource, entity:{id,revision,createdAt,updatedAt,...body}}`; list -> `{status:"ok", resource, items:[entity...], nextCursor: string|null}`; with schema -> `schema:{entity: <JSON Schema draft-07 of the entity TYPE side>, listKeys:[...], transitions:{create:<JSON Schema of createSchema>, patch:<Patch schema>, delete:{id}}}` (empty `transitions` for readOnly resources). The `schema.transitions.create` for `drawing` is how the model learns the drawing JSON (24-way union, section 7).
Permission: `resource_read` on pattern [resource name].

### 6.3 resource_mutate
Description (verbatim): "Create, patch or delete a Resource. Create takes writable input and assigns an id. Patch takes RFC 6902 input and the expected_revision from a fresh read. Delete takes id. Custom transitions and read-only Resources cannot be mutated. Approval waits in this invocation."
Input: `{resource, op:"create"|"patch"|"delete", id?, input?: Json, expected_revision?: int>=1}` decoded strictly into one of:
- `{resource, op:"create", input: JsonObject}` -> `createSchema` decode (strict) -> `transitions.create(body)` -> `{status:"ok", resource, entity}`.
- `{resource, op:"patch", id, input: Patch (non-empty array of RFC6902 ops add|remove|replace|move|copy|test with JSON-pointer paths, no __proto__/constructor/prototype), expected_revision}` -> `transitions.patch({id, expectedRevision, operations})` -> `{status:"ok", resource, entity}`.
- `{resource, op:"delete", id}` -> `transitions.remove(id)` -> `{status:"ok", resource, id}`.
Read-only resource -> `ResourceArgumentsError("X is read-only.")`. Permission asked AFTER argument decoding (so invalid args do not prompt the user) with `always = patterns`.
Drawing create body (derived from `DrawingEntity` minus server-managed fields): `{dashboardId, provider, listing, data: Drawing.SavedItem}` (the app's own client sends exactly this: `drawing.create.mutate({...scope, data})` with scope = `{dashboardId, provider, listing}`). Drawing patch used by the app: `{id, expectedRevision, operations:[{op:"replace", path:"/data", value: <full item>}]}`; an agent may patch finer, e.g. `{op:"replace", path:"/data/anchors/1/price", value:187.5}`, `{op:"replace", path:"/data/style/lineColor", value:"#ff0000"}`, `{op:"replace", path:"/data/hidden", value:true}`. The whole entity is re-decoded after the patch (invalid -> rejected, nothing saved).
Example create (agent-visible):
```json
{"resource":"drawing","op":"create","input":{
  "dashboardId":"dsh_abc","provider":"yfinance","listing":{"symbol":"AAPL","currency":"USD"},
  "data":{"id":"agent-sr-1","type":"horizontal_line","anchors":[{"time":1741910400,"price":180.0}],
          "style":{"lineColor":"#2962ff","lineWidth":2,"lineStyle":"dashed"},"text":"Support","locked":false,"hidden":false}}}
```
Example patch: `{"resource":"drawing","op":"patch","id":"drw_x","expected_revision":3,"input":[{"op":"replace","path":"/data/anchors/0/price","value":181.2}]}`
Example delete: `{"resource":"drawing","op":"delete","id":"drw_x"}`

### 6.4 Result envelope and error semantics (`resource-shared.ts` `result()`)
All three resource tools wrap the program in `result(title, effect)`: success -> `{status:"ok", ...value}` as TEXT JSON; any failure except interruption / permission errors is converted to a SUCCESSFUL tool result the model can read:
- `ResourceArgumentsError` -> `{status:"rejected", code:"invalid_arguments", message: detail, allowedKeys?, issues?:[{code,path(JSON pointer),message}]}` (strict schema decode with unknown-key rejection).
- Other domain failures -> `{status:"rejected", code: failure.code, message, ...resourceStateInvalid?}` where code comes from `failureFor(error)` (e.g. revision conflict, not found, `resource_state_invalid` with `issues` like `{code:"drawing.unique_identity", path:"/data/id", message:"Drawing data.id must be unique within its dashboard and provider-native listing. Update the existing Drawing Resource or choose a new data.id."}`). Code `"internal"` additionally returns `recovery: "Read the affected resource to check its current state before deciding whether to retry. Do not assume a write succeeded or failed."`
- Permission outcomes (`DeclinedError, BlockedError, CorrectedError`) and interrupts propagate as failures of the whole call.
Prompt guidance (`segments/resources.txt`, verbatim): "Before resource_mutate, use resource_read with include_schema: true. Use only writable fields and the intrinsic mutations in schema.transitions; custom transitions require a dedicated tool. For patch, read the current entity and use its latest expected_revision. On a conflict, reread and reconsider. Use diagnostics for rejected arguments; after an internal failure, inspect current state before retrying. Never assume a write failed or repeat an unchanged request indefinitely." Also: "Use resource_search to find IDs, then resource_read to verify relevant matches. For lists, filter only by returned listKeys and follow nextCursor unchanged with the same filter until null." and the resource-reference syntax `:resource[Name]{name=resource_type/id}` for links in answers.

### 6.5 resource_search
Description: "Search saved user data across every Resource using case-insensitive substring matching of complete JSON entities. Returns items containing resource and id; read a match for its current data. No ranking or snippets." Input `{query: NonEmptyString}`. Implementation: for each resource, page `list{limit: MAX_PAGE_SIZE}` and test `JSON.stringify(entity).toLowerCase().includes(query)`. Output `{status:"ok", items:[{resource,id}]}`. (O(all data) - fine for a local app.)

### 6.6 Transactions/concurrency (framework facts the port must keep)
Optimistic concurrency via `revision` (int, starts 1, +1 per write; child writes advance root revision). `patch` checks `expectedRevision` inside the transaction -> conflict error. Drawings are independent rows (NOT nested inside chart), so two agents / the user can edit different drawings without revision conflicts. Unique index on `(dashboardId, provider, listingKey, json_extract(data,'$.id'))` (`resources/drawing/schema.ts`, `drawing_listing_gesture_unique`) makes `data.id` unique per dashboard+listing; `listingKey` = `providerListingKey` (`common/market/src/listing.ts:82`) = `JSON.stringify([provider, listing.id ?? [listing.symbol, listing.venue ?? null]])` (display metadata never changes identity). Dashboard deletion cascades drawings; removing a chart or switching listing does not.

### Rust port notes (resource tools)
Do NOT port the generic Resource engine. degenview stores drawings in-app (`Chart::drawings` per market, `DV:docs/drawing-tools.md` "Storage and sync"; `apply_commands(&mut Vec<Drawing>, Vec<DrawingCommand>)` in `DV:src/model/drawings/mod.rs:1660+` with `Add/Replace/Style/Remove/Reorder`, one batch = one undo step). Port the semantics instead as dedicated typed tools (section 10): `list_drawings`, `add_drawings`, `update_drawing`, `delete_drawings` which degenview's MCP server already exposes. Keep from OpenChart: (a) schema-first discovery (`include_schema` -> give the model `schemars` JSON schema), (b) rejected-as-result error style (`{status:"rejected", code, message, issues[{path,message}]}` returned as normal content, not a transport error, so the model can self-correct), (c) optimistic concurrency: degenview ids are `u64` and there is no revision; if the UI user edits concurrently use "unchanged/updated" statuses (`DrawingsStatus` exists) or add a per-drawing `revision: u32`.

---

## 7. Drawing data model (the JSON the model reads and writes)

Files: `common/chart-core/src/drawing/types.ts` (465 lines, namespace `Drawing`), `registry.ts` (69), `settings.ts` (129), `kinds/*.ts` (one per type), `geometry.ts`, `boundary.ts`, `shared.ts`, `vwap.ts`. Package AGENTS (`drawing/AGENTS.md`) invariants: saved fixed geometry has EXACTLY its required anchor count (freehand/polyline variable); lines need distinct endpoints; areas need distinct times and prices; fib needs non-zero price difference; paths cannot collapse to one point; derived geometry is NEVER persisted; the renderer does not consume `startCap,endCap,middlePoint,priceLabels,name` yet (persisted intent only).

### 7.1 Coordinates
`Anchor = {time: number, price: number(finite), axisId?: string}`. `time` = **Unix epoch SECONDS** (fractional allowed), range [-62167219200, 253402300800). "Milliseconds and date strings are not chart coordinates." (schema annotation: "Unix epoch seconds, not milliseconds or a date string (e.g. 1775534400)."). Anchors are continuous: they need NOT sit on a bar time (legacy line tools snap to the nearest loaded bar via `indexFromTime` - binary search, nearest of the two neighbours; finite-path tools interpolate `continuousIndexFromTime`; neither clamps, blank margins project). Times after the last bar are valid (lines into the future). `axisId` selects a y-scale (multi-scale charts); default = chart's default y scale. Prices are in the raw price units of the pane scale (not bar-relative).
WARNING: the `agent_session` drawing's `range.from/to` are epoch **milliseconds** (UI converts `selection.fromTs*1000`), unlike all anchors. And `chart_features`/`elliott_check` INPUT times are ms while drawings are s - the tool code converts (`bar.time*1000`).

### 7.2 Common fields (Base)
```
id: string            # client-minted gesture id (UUID); NOT the resource id. unique per dashboard+listing
type: DrawingType
name?: string         # persisted, not rendered yet (not on annotation)
anchors: Anchor[]     # exact count per type (7.4)
style: Style          # all fields have decoding defaults, so `{}` is valid
locked: bool (default false)   # UI cannot move/edit
hidden: bool (default false)   # skipped by renderer, chart_snapshot and chart_features (hidden drawings are filtered out by loadChartCell)
```
`Style` (all optional on input thanks to defaults):
```
lineColor: string = "#000000"        # any CSS colour string
lineWidth: number >= 1 = 1
lineStyle: "solid"|"dashed"|"dotted" = "solid"
fillColor?: string                   # only fill-capable shapes: rectangle, ellipse, circle, triangle
textColor: string = "#000000"
fontSize: number >= 8 = 12
opacity: number 0..1 = 1
startCap: "none"|"dot"|"arrow" = "none"   # persisted, not rendered
endCap:   "none"|"dot"|"arrow" = "none"
middlePoint: bool = false            # persisted, not rendered
priceLabels: bool = false            # persisted, not rendered
```

### 7.3 Union members (`Drawing.Item = LineItem | ShapeItem | TextItem | AgentSessionItem | AnnotationItem | VolumeProfileItem | AnchoredVolumeProfileItem | VwapItem`)
- `LineItem`: Base + `type ∈ {trend_line, ray, extended_line, horizontal_line, horizontal_ray, vertical_line, cross_line, parallel_channel, fib_retracement, fib_extension, fib_channel, polyline, curved_line, freehand}` + `text?: string` (label on the line; shown for lines with Text attributes).
- `ShapeItem`: Base + `type ∈ {rectangle, ellipse, circle, triangle}` (no text).
- `TextItem`: Base + `type:"text"` + `text: string = "Text"`.
- `AnnotationItem` (the "event marker" produced by Chart Explain): `{id, type:"annotation", anchors: [] (EMPTY tuple), time: epoch seconds, labelAnchor?: Anchor (user-dragged only; automatic layout writes nothing), title: string(min 1), body: string(min 1), sources:[{title: min1, url: /^https?:\/\/\S+$/i}], sentiment: -1..1, style, locked, hidden}` - strict (excess properties rejected). No `name`.
- `AgentSessionItem`: `{id, type:"agent_session", anchors: [], range:{from,to} (ms; from<=to else "Range must be ordered"), style, locked, hidden}`. Anchorless ordered selection range.
- `VolumeProfileItem` `type:"volume_profile"` + `profile: VolumeProfileSettings`; `AnchoredVolumeProfileItem` `type:"anchored_volume_profile"` + `profile`; `VwapItem` `type:"anchored_vwap"` + `vwap: VwapSettings`.
`VolumeProfileSettings` (all defaulted): `rows 1..500 (24)`, `volume: "updown"|"total"|"delta" ("updown")`, `valueAreaPercent 1..100 (70)`, `showVolume (true)`, `width 1..100 (30, % of width)`, `placement "left"|"right" ("left")`, `upColor #089981`, `downColor #f23645`, `valueAreaUpColor #2962ff`, `valueAreaDownColor #ff9800`, `poc/valueAreaHigh/valueAreaLow: {show, color, width 1..8}` (poc #ff0000, VAH/VAL #2962ff), `background {show:false,color:#2962ff}`, `labelsOnScale true`.
`VwapSettings`: `source: open|high|low|close|hl2|hlc3|ohlc4 (hlc3)`, `mode: "stdev"|"percentage" (stdev)`, `showLine true`, `band1/2/3: {show:false, multiplier 0.001..1000 (1/2/3), color (#4caf50/#808000/#00897b), width 1..8, fill true}`, `labelsOnScale true`.
Transient render state (`Drawing.State`, never persisted): `selectedId, hoveredId, activeTool (Type | "measurement" | "cagr_measurement"), toolLocked, draft (incomplete Item), symbolKey, contextMenu, configId, sessionProgress: Record<id,{startedAtMs, progressLog:[{text,atMs}]}>`.
`SavedItem` = `Item` + filter: non-empty id, anchor count rule, distinctness rule (below). Only `SavedItem` is accepted by the drawing Resource.

### 7.4 Per-type anchor semantics and validation (`requiredAnchors` + SavedItem filter + kinds/*.ts)
| type | anchors | meaning / render | validity beyond count |
|---|---|---|---|
| trend_line | 2 | segment p0-p1 | p1 != p0 (time AND price AND axisId) |
| ray | 2 | from p0 through p1, clipped to plot edge forward | distinct points |
| extended_line | 2 | infinite line through both | distinct points |
| horizontal_line | 1 | full-width line at price | - |
| horizontal_ray | 1 | from anchor time to right edge at price | - |
| vertical_line | 1 | full-height line at time | - |
| cross_line | 1 | horizontal + vertical through the point | - |
| parallel_channel | 3 | base line p0-p1; second edge = parallel through p2 (perpendicular offset `offsetFromLine(p0,p1,p2)` in pixel space, from the 3rd anchor's distance); both clipped across plot | distinct p0,p1 |
| fib_retracement | 2 | levels `[0,0.236,0.382,0.5,0.618,0.786,1]` at `y = y(p0) + (y(p1)-y(p0))*level` (level 0 at p0, 1 at p1), from `min(x0,x1)` to the plot's right edge, labels `"<level> (<price>)"`, translucent fill 0.08 alpha between 0 and 1 levels | prices differ (non-zero) |
| fib_extension | 3 | levels `[0,0.618,1,1.618,2.618]` at `y = y(p2) + (y(p1)-y(p0))*level` spanning min..max x of the 3 anchors (trend-based: p0->p1 is the leg, p2 is the retracement origin) | p0.price != p1.price |
| fib_channel | 3 | base line p0-p1, parallel lines offset by `FIB_CHANNEL_LEVELS=[0,0.382,0.618,1]` x (offset from p2) | distinct p0,p1 |
| rectangle | 2 | opposite corners; boundary polygon a,(b.x,a.y),b,(a.x,b.y); fill via style.fillColor | different times AND different prices |
| ellipse | 2 | opposite corners of bounding box | different times and prices |
| circle | 2 | opposite corners of the bounding box; centre = midpoint; radius = max(|dx|,|dy|)/2 | distinct points (NOT the "centre+edge" model of degenview) |
| triangle | 2 | bounding box a,b; vertices: apex at (midpoint time (ordinal lerp 0.5 of the two anchors' x), max price), base (b.x,min price),(a.x,min price); closed | different times and prices |
| polyline | >=3 (variable) | open polyline through all anchors (max count unspecified in schema) | not all anchors the same point |
| curved_line | 3 | quadratic Bezier: start=p0, control=p1, end=p2 | not all the same point |
| freehand | >=2 (variable) | free path | not all same point |
| text | 1 | text at point (`text`, `style.textColor`, `style.fontSize`) | - |
| volume_profile | 2 | fixed-range profile between the two anchors' TIMES (price ignored; draws two vertical edge lines; profile computed from bars by the renderer) | distinct times |
| anchored_volume_profile | 1 | profile from anchor time to the last bar | - |
| anchored_vwap | 1 | VWAP from anchor bar: running `Σ(p*v)/Σv`; deviation `sqrt(max(0, Σ(p²v)/Σv - vwap²))`; band = `vwap ± mult*dev` (stdev) or `vwap*(1 ± mult/100)` (percentage); bars with non-positive/missing volume or price are skipped; anchor after newest bar -> nothing | - |
| annotation | 0 (uses `time`) | event marker with title/body/sources/sentiment | schema above |
| agent_session | 0 (uses `range`) | selection band showing agent progress; only painted while `sessionProgress[id]` exists | from<=to |
Per-kind editable attributes (`DrawingAttributeSchema{toolbar, modal:{Style,Text}}`; keys `name,stroke,fill,width,lineStyle,fontColor,fontSize,text,startCap,endCap,extend,middlePoint,priceLabels,opacity`): lines = `BASIC_LINE_STYLE (stroke,width,lineStyle)`; trend_line/ray/extended_line modal Style adds `startCap,endCap,extend` and Text tab `ATTACHED_TEXT_STYLE (text,fontColor,fontSize)`; parallel_channel/fib_channel/polyline/curved_line have Text tab; shapes = `stroke, fill, width, lineStyle`; text = `fontColor,fontSize,text`; fib_retracement/fib_extension/horizontal_*/vertical/cross/freehand/volume/vwap have no Text tab. Use this to decide which style fields a tool should accept per type (degenview MCP's `check_patch` does the same: refuse a style the type does not have).
Rendering details worth preserving (geometry `drawing/geometry.ts` 506 lines): lines are clipped to the plot rectangle (infinite ones via line/rect intersections, never drawn from far coordinates); alert contact uses geometry, never pixel tolerance (`boundary.ts` shared by renderer and Tea alerts: Line/Quadratic primitives, order/closure preserved).

### 7.5 Row envelope for a drawing (what resource_read returns)
```json
{"id":"drw_01H...","revision":2,"createdAt":1741910400123,"updatedAt":1741910500456,
 "dashboardId":"dsh_...","provider":"yfinance","listing":{"symbol":"AAPL","currency":"USD","venue":"NASDAQ","id":null},
 "data":{ ...Drawing.Item... }}
```
DB table `drawing` (`resources/drawing/schema.ts`): `id TEXT PK, revision INT, created_at, updated_at, dashboard_id FK->dashboard ON DELETE CASCADE, provider TEXT (len>0), listing JSON (valid), data JSON (valid)`; indexes `drawing_dashboard_provider_index(dashboard_id, provider)` and the unique gesture index above. Listing: `{id?: int, symbol, venue?, currency, ...}`.

### 7.6 Ownership by agent session (what exists and what does not)
- NOT stored: there is no `createdBy`/`sessionId` on a Drawing; agent-made drawings are indistinguishable from user-made ones in the DB. The model is told (`chart-explain` plugin prompt) to "Leave the selection and unrelated Drawings untouched".
- Convention for idempotence: the plugin sets `data.id = "chart-explain:" + <selectionDrawing.data.id> + ":event:" + <primary source URL>` ("reuse an existing Drawing for the same event"): the unique index turns a duplicate create into the `drawing.unique_identity` rejection, steering the model to patch the existing one.
- Session <-> drawing binding is kept in the Session store: `sessions.getSessionByBinding({key: "drawing:" + <agent_session drawing resource id>})` -> Session with `kind:"chart_explain"`. UI creates it with `agent.getOrCreateBoundSession({key, title:"Explain SYMBOL selection", kind:"chart_explain"})`, then `submitPrompt({sessionID, model, parts:[{type:"plugin_input", input:{type:"chart_explain", drawingId, resolution, session, adjustment}}]})`.
- Port recommendation: add `owner: Option<AgentOwner{session_id:String, run_id?:String, created_ms}>` (serde skip_serializing_if none) to degenview `Drawing`/style-adjacent metadata so users can "clear AI drawings" and the UI can badge them; OpenChart lacks this, so it is an improvement, not a port.

### 7.7 Chart Explain feature (agent-written annotations), end to end
1. User drags a time selection on the chart -> chart output event `{type:"chart-explain", selection:{fromTs,toTs (epoch s), ...}, color}` (`chart.output$` in `app/src/features/chart/components/chart-explain-drawings.tsx`).
2. App saves an `agent_session` drawing (`{id: crypto.randomUUID(), type:"agent_session", anchors:[], range:{from: fromTs*1000, to: toTs*1000}, style:{lineColor: event.color}, locked:true}`) via the drawing Resource, binds a Session (`key "drawing:<drw id>", kind "chart_explain"`), submits the `plugin_input` prompt.
3. Server plugin (`server/agent/plugin/plugins/chart-explain.ts`, agent `analyst`, hook `run.before`) validates: exactly one `chart_explain` input; drawing exists and `type==="agent_session"`; the Session is the bound one (`bound.id===sessionID && kind==="chart_explain"`); loads bars in `[from,to]` (max 5000, valid OHLC only: finite, >0 low, high>=max(o,c), low<=min(o,c)); `summarizeRange` (`chart-explain-range.ts`) builds `brief{bars, open, close, high, low, changePct, waves[{from,to,startPrice,endPrice,changePct,bars}]}`; injects a PluginContext text (the prompt in section 9.3). The agent has web search (native provider tool) + resource tools and writes `annotation` drawings.
4. UI shows progress: `useBoundSession(transport, "drawing:<id>")` -> `{progress:{startedAt, lines[], status}, error, retry}` mapped to `state.drawings.sessionProgress[id] = {startedAtMs, progressLog:[{text, atMs}] (last 3 lines; "Queued…"/"Thinking…" fallbacks)}`; `agentSessionBands()` (`kinds/agent-session.ts`) paints a translucent band over `[range.from/1000, range.to/1000]`, merging overlapping sessions (sorted by range.from, then id; merged when `item.range.from <= previous.tEnd`; merged log = "N agents running"). Mode "annotating".
5. As the agent writes annotation rows, the resource-change events refresh the drawing list (section 8) and markers appear.

---

## 8. How agent mutations reach the open chart (live update)

Server side:
1. `server/db/event-detector.ts` (`installEventDetector`): on DB open, for each table that looks like a Resource root (columns `id TEXT PK, revision INT NOT NULL, created_at, updated_at` all present) create TEMP triggers AFTER INSERT/UPDATE/DELETE that write `(table_name,id,revision)` into a TEMP buffer table `resource_event_buffer` (upsert: last revision per row wins) and ABORT if not inside a Database transaction (`resource_event_transaction` marker). `withTransaction` is wrapped: after the body completes it reads the buffer (ordered by table,id), clears it, COMMITs, then calls `onCommitted(changes)` - events are published ONLY after commit, serialized by a semaphore.
2. `server/lib/resource/events.ts`: `makeOnCommitted(events)` publishes `ResourceChanged{type:"resource.changed", schema:{resource: string, id: string, revision: int}}` per change (yield every 64).
3. `server/events/router.ts` exposes a tRPC subscription (SSE): first a `ready` frame after registration, then event envelopes `{kind:"event", event:{type, data}}`. Process-local, bounded PubSub, no replay; overflow fails explicitly; "Readiness is not a replay cursor" (client refetches everything on ready/reconnect).
Client side:
4. `app/src/lib/transport/transport.ts` opens `rpc.events.subscribe` (EventSource, fetch-based when headers needed) and shares one RxJS stream `transport.events`.
5. `app/src/lib/resource/invalidation.ts` `subscribeResourceInvalidation`: map `ready` -> invalidate all `[["resources"]]`; `resource.changed` -> invalidate `[["resources", <resource>]]`; `groupBy(resource) + auditTime(100ms)`; then `cancelQueries` then `invalidateQueries` (TanStack Query). (`app/src/lib/agent/queries.ts` has a similar hook for agent queries.)
6. `app/src/lib/chart/drawings.ts` `drawingList`: query key `[["resources","drawing"],"list", transportUrl, dashboardId, provider]`, pages through `resources.drawing.list{filter:{dashboardId,provider}, limit:100, cursor}`. So an agent's drawing write -> list refetch.
7. `app/src/hooks/use-drawing-resources.ts` (200 lines) is the two-way bridge: effect A subscribes to the chart store (`chart.store.subscribe`) and, for drawings whose object identity changed, buffers `DrawingEdit{id,data}` (deletions as `{id}`), flushes after 200 ms debounce or pointerup/mouseup -> `drawingMutation` (create if no row with that `data.id`, else `patch replace /data` with `expectedRevision`, skipping no-op where JSON equal; delete by resource id). Effect B (layout effect on `query.data`) projects server rows + pending/failed local mutations into chart state: for each row keyed by `row.data.id`, `v2.ChartStateModel.upsertDrawingObject(state, item)` if JSON differs from the existing object; remove objects not in the server set (`removeDrawingObject`). A `projecting` ref guard prevents the projection from echoing back as an edit. Read-only mode (`readOnly`) projects with `locked:true` and never writes. Optimistic local edits (pending mutations) override server data so the user's own drag is not clobbered by a refetch.
8. Scope filter: `drawingScopeKey(scope) = JSON.stringify([dashboardId, providerListingKey(scope)])`, so only drawings for the displayed listing show; agent drawings for another listing stay stored but invisible until the user switches symbol.
No "agent drawing" special path: a drawing created by the agent is picked up exactly like one created via another browser tab.

### Rust port notes (propagation)
degenview is a single in-process egui app: no SSE needed. Option A (recommended): tools run on a worker thread and send a typed command to the app thread through the existing bridge (`DV:src/mcp/bridge.rs` `McpReply`/`ChartCommand::{ListDrawings,AddDrawings,UpdateDrawing,DeleteDrawings,GetCandles}`, handled in `DV:src/host/mcp/chart.rs`), which applies `apply_commands` and calls `ctx.request_repaint()` so the chart updates immediately; the whole tool batch = ONE undo step (already the MCP behaviour: "added as one undo step in the app, or none if any is invalid"). Make the in-app AI panel call the same `ChartCommand` path (do not duplicate logic). Keep the 200 ms flush/echo-guard lessons only if you add a second writer (e.g., sync); the `projecting` guard maps to "apply agent commands via DrawingCommand, never through the UI edit path".

---

## 9. Recommended analysis workflow implied by the prompts

### 9.1 System prompt segments relevant to charts (`server/agent/profiles/prompt/segments/*.txt`, assembled by `analystPromptManifest`: identity, communication, resources, tea, charts, posts, alerts, datasets)
`charts.txt` (verbatim, 8 lines):
> Evaluating a chart: call chart_features first. Code reads the bars and you read the result: pivots, market structure, divergences, Indicator values at the pivots and checks of the user's Drawings.
> chart_features also returns support/resistance zones (levels) and Fibonacci confluence (fibConfluence): zones are clustered confirmed pivots, confluence is where levels of different legs or a zone meet. Use include to turn them off.
> Elliott: there is no automatic wave counter. Propose a count from the chart_features pivots, validate each with elliott_check (impulse, diagonal, zigzag, flat), and present only valid candidates with their guideline score. These are rule checks on a count candidate, never a forecast.
> Call chart_snapshot for a visual check of what the numbers say.
> Use bars_slice to inspect a few bars (at most 201) around one point, such as a pivot or Drawing anchor time from chart_features; name the indicators ids it reports for values.
> Do not pull more than about 200 raw bars into context. If raw data is really needed, call market_data with format "columns", which is much smaller than rows.
> For a custom check, write a Tea script for tea_run that outputs only events (rows where something happens), not every bar.
> Detector output (pivots, divergences, structure labels) is evidence for your analysis, not a trading signal; say what it shows and what it cannot show.
`identity.txt` highlights: persona "You are OpenChart, an investment assistant"; "do not invent tools, resource IDs, or market observations"; "Be direct and factual. Distinguish evidence from assumptions. Parallelize independent reads; perform dependent operations in order."; "When user have openchart datasource, prefer using that than yFinance or Binance."; onboarding answers a capabilities question with 3-5 concrete prompts and waits for the user to choose "before creating or changing anything".
`communication.txt`: markdown tables/bullets, mermaid allowed, objective fact-first; "Between groups of tool calls, write one short text update so the user can follow the journey ... narrate the inflection points."
`alerts.txt`: drawing alert rules reference a saved Drawing Resource + operator + captured market input; keep geometry on the Drawing.
`resources.txt`: see 6.4.
Page context: user messages may carry `ContextPart{kind:"resource", resource, id, scope:"attached"|"current"}` framed as "The user's current OpenChart UI context is <resource>: <id>. Treat it as the current working target unless the visible user request names another target." (`session/message/model-message-user-parts.ts:188`). The tool descriptions mention a "visible.from/to" page context but the only code found that frames UI context is the resource context above (see gaps, section 11).

### 9.2 The workflow (derive the agent playbook from the above)
1. Resolve the target: `resource_read{resource:"chart", filter:{dashboardId}}` (or the current-context dashboard) -> cells (`resolution, session, adjustment, marketSources[], panes[].series[]`); `symbology_search` only when the user names a symbol not on the chart.
2. `chart_features{dashboardId, [cellId, resolution, countBack]}` FIRST. Read: `meta` (ATR), `structure` (trend + invalidation), `pivots` table (+ indicator values at pivots), `levels`, `fibConfluence`, `divergences`+`pairs`, `drawings` checks (issues strings show mis-anchored user lines).
3. Optionally re-run with a different `pivot` size (e.g. multiple 2 for minor swings, 5 for major) or a longer `resolution` (1W/1M) for higher-timeframe context.
4. `chart_snapshot` for a visual sanity check (the model sees the PNG).
5. `bars_slice{at: <pivot time ms>, before/after, fields, indicators}` to inspect specific bars/pivots; `market_data` (columns) only if raw data is really needed.
6. Elliott (optional): propose points from the pivot table, `elliott_check` each candidate, show only valid ones with `guidelineScore` and the caveat.
7. Act on the chart: create drawings by `resource_read{resource:"drawing", include_schema:true, limit:0}` once, then `resource_mutate{op:"create"}` per drawing (anchors in epoch SECONDS; copy `provider`/`listing` exactly from the chart's main market source; choose unique `data.id`; style defaults are fine), patch or delete only drawings it created (identify via `data.id` convention / the ids it just created - there is no owner field), then `chart_snapshot` to verify.
8. Optional automation: `save_alert_rule` (drawing-based or Tea), `create_schedule` (cron, IANA tz), `publish_post`.
9. Final answer: markdown, evidence vs assumption, refer to resources with `:resource[Name]{name=drawing/drw_x}`, state what detectors cannot show; no trade signals.

### 9.3 Chart Explain prompt (agent-written annotations) - verbatim essentials from `chart-explain.ts` `makePrompt`
Task: "Research the material moves in this selected chart range and annotate the events that credibly explain them. The bars identify what needs explanation; they are not annotation headlines or a script to recap."
Workflow: (1) verify instrument, research one material move at a time with native web search (company announcements, filings, credible contemporaneous reporting; prefer original sources); (2) cross-check, verify when the event became public relative to the move; distinguish verified event from inferred price effect; (3) when an event is well supported SAVE its annotation immediately before researching the next; one event may explain several waves, annotate once; (4) if evidence inconclusive leave the move unexplained; stop when material moves are assessed.
Review discipline: only events with a concrete source and plausible timing; reject off-listing/undated/unsourced; timing alone does not prove causation; "never invent a catalyst, quote, source, or volume comparison"; zero annotations is a valid outcome.
Facts injected (JSON lines): `Listing: {"provider","symbol","currency"}`; `Series: {"resolution","session","adjustment"}`; `Selected range: <ISO from> to <ISO to> UTC; N bars with valid OHLC.`; `Observed: <open> open -> <close> close (+x.xx%); high H, low L.`; numbered "Price waves": `"i. <from ISO> to <to ISO>: <startPrice> -> <endPrice> (+x.xx%, N bars)."` Price digits = min(10, max(2, ceil(-log10(min(open,close,low))) + 2)).
Annotation rules: one annotation Drawing per distinct event; title states who did what (not the price change); body starts with what happened and when, relevance to nearby bars, cites evidence, qualifies uncertain price link; `data.time` = verified public time (epoch seconds; date-only = 00:00 UTC); `data.sources` each `{title, url(http/https)}`; `sentiment` from nearby observed reaction or 0.
Persistence: `data.id` = event prefix (`"chart-explain:<selectionId>:event:"`) + primary source URL; reuse existing drawing for the same event; "Write scope: {"dashboardId","provider","listing"}" (JSON given to the model to copy into the create input); "Briefly report the number of events saved, lack of qualifying evidence, or any write failure."
Sample annotation the model creates:
```json
{"resource":"drawing","op":"create","input":{"dashboardId":"dsh_1","provider":"yfinance","listing":{"symbol":"NVDA","currency":"USD"},
 "data":{"id":"chart-explain:7c1e...:event:https://www.sec.gov/...","type":"annotation","anchors":[],"time":1716422400,
         "title":"Nvidia reports record data-center revenue","body":"On 2024-05-22 after the close ... ","sources":[{"title":"NVIDIA Q1 FY25 results","url":"https://nvidianews.nvidia.com/..."}],
         "sentiment":0.8,"style":{},"locked":false,"hidden":false}}}
```

---

## 10. Rust port: design and mapping onto degenview

### 10.1 What degenview already has (do not rebuild)
- MCP server tools (`DV:src/mcp/chart/tools.rs`, rmcp `#[tool]` macros; handlers on the app thread via `bridge.call(&client, Permission::X, ChartCommand::Y, REQUEST_TIMEOUT)` and `host/mcp/chart.rs`): `degenview_list_workspaces, list_charts, list_indicators, add_indicator, add_chart, get_candles, list_drawings, add_drawings, update_drawing, delete_drawings` (+ snapshot tool `DV:src/mcp/snapshot.rs`, alert/pine/portfolio/paper/replay tools).
- `degenview_add_drawings` supports 11 tools only: `trend_line, rectangle, ray, extended_line, arrow, fib_retracement` (2 points a,b), `horizontal_line, horizontal_ray, vertical_line, crossline, text` (1 point a); points are `{time: ms i64 | ISO string, price?: f64, price_from?: open|high|low|close}` (price from the bar at that time so lines touch wicks exactly); style `{color (<=9 chars), width 0.5..60, dash solid|dashed|dotted, extend_left, extend_right, fill_color, text<=500}`; limits `MAX_DRAWINGS_PER_CALL=25, MAX_DRAWINGS_PER_CHART=500, MAX_DELETES_PER_CALL=50`; validation `McpDrawingTool::check_patch` refuses styles a tool lacks; all-or-nothing batch, one undo step; text says "Other tools (circles, channels, pitchforks, brushes, …) are listed but not drawn."
- `degenview_get_candles` (limit, before cursor; rows+columns; summary; forming flag) = OpenChart `market_data`/`bars_slice` raw read.
- In-app AI: `DV:src/pine_studio/ai/{agent,tools,prompt,panel,models}.rs` is a Pine-script assistant (tools `read_script, compile, profile, edit_script, write_script, submit_plan`) with the loop, tool boxes by `Mode` (Ask/Edit/Plan), repeat/round limits, cancel via `AtomicBool`, `Progress` events for the panel. A chart-analysis assistant needs a NEW `ToolBox` + prompt (mode "Chart") on the same loop.

### 10.2 What to add (priority order)
1. `chart_features` tool (new, pure Rust: section 5) - biggest value, no UI work. Inputs use `(workspace_id, chart_id)` like the other chart tools. Data: the chart's loaded market bars (same source as get_candles; cut at the replay position, never constructed Renko/HA bricks).
2. `bars_slice` and `elliott_check` (pure).
3. `chart_snapshot` returning an image block (reuse snapshot job; downscale: model-facing 1200x700 default, OpenChart range w 320..2400, h 200..1600).
4. Extend `add_drawings`/`update_drawing` tool enum with more kinds (below), and add `owner` tagging.
5. Optional: `symbology_search`, `resource_search` equivalent (search saved drawings/alerts/scripts), `save_alert_rule` via existing MCP alert tools.

### 10.3 Serde model for the tool-facing drawing JSON (stable, tagged, ISO times)
Do not expose degenview's internal `Geometry` (enum with 40+ variants) to the model; define a compact external enum and convert (extends the existing `McpDrawingTool`/`NewDrawingArg`).
```rust
use serde::{Deserialize, Serialize};
use schemars::JsonSchema;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AiDrawingKind {
    TrendLine, Ray, ExtendedLine, HorizontalLine, HorizontalRay, VerticalLine, CrossLine,
    ParallelChannel, Rectangle, Ellipse, Circle, Triangle, Polyline, CurvedLine, Freehand, Text,
    FibRetracement, FibExtension, FibChannel,
    VolumeProfile, AnchoredVolumeProfile, AnchoredVwap, Annotation,
    // agent_session is UI state in degenview (progress band), not a drawing kind
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AiAnchor {
    /// ISO-8601 UTC or epoch milliseconds (degenview Anchor.time_ms is ms; OpenChart used epoch seconds f64)
    pub time: TimeArg,
    pub price: Option<f64>,
    pub price_from: Option<PriceField>, // open|high|low|close of the bar at that time
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct AiStyle {
    pub color: Option<String>,       // OpenChart lineColor
    pub width: Option<f32>,          // lineWidth >= 1 (degenview allows 0.5..60)
    pub dash: Option<McpDash>,       // lineStyle solid|dashed|dotted
    pub fill_color: Option<String>,  // fillColor (shapes)
    pub text_color: Option<String>, pub font_size: Option<f32>, pub opacity: Option<f32>,
    pub extend_left: Option<bool>, pub extend_right: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AiNewDrawing {
    pub kind: AiDrawingKind,
    pub anchors: Vec<AiAnchor>,          // exact count per kind (table 7.4); variable for polyline/freehand
    pub style: Option<AiStyle>,
    pub text: Option<String>,            // line label / text drawing (<=500 chars)
    pub name: Option<String>,
    pub locked: Option<bool>, pub hidden: Option<bool>,
    // kind-specific
    pub annotation: Option<AiAnnotation>,        // {title, body, sources[{title,url}], sentiment -1..1}
    pub profile: Option<AiProfile>,              // rows 1..500, volume updown|total|delta, value_area_percent 1..100, ...
    pub vwap: Option<AiVwap>,                    // source open|high|low|close|hl2|hlc3|ohlc4, mode stdev|percentage, bands
    pub client_id: Option<String>,               // idempotency key = OpenChart data.id; reuse -> update instead of duplicate
}
```
Validation (port `SavedItem`): exact anchor counts (table 7.4), finite prices, time within [-62167219200 s, 253402300800 s), distinctness rules per kind, fib price difference non-zero, rectangle/ellipse/triangle distinct time AND price, volume_profile distinct times, polyline/freehand not all-equal points, `lineWidth>=1` (but degenview min 0.5), opacity 0..1, annotation title/body non-empty, url regex `^https?://\S+$` (case-insens.), sentiment -1..1. Return a rejected-as-content error with `issues:[{path:"/anchors/1", message}]` (OpenChart style) so the model can fix and retry. Strict unknown-field rejection = `#[serde(deny_unknown_fields)]`.

### 10.4 Mapping table OpenChart `type` -> degenview
| OpenChart type | anchors | degenview `Geometry` / `Tool` | note |
|---|---|---|---|
| trend_line | 2 | `Geometry::TrendLine{a,b}` / `Tool::TrendLine` | already in MCP |
| ray | 2 | `Ray{a,b}` | already in MCP |
| extended_line | 2 | `ExtendedLine{a,b}` | already in MCP |
| horizontal_line | 1 | `HorizontalLine{at}` | already in MCP |
| horizontal_ray | 1 | `HorizontalRay{at}` | already in MCP |
| vertical_line | 1 | `VerticalLine{at}` | already in MCP |
| cross_line | 1 | `Crossline{at}` | already in MCP |
| parallel_channel | 3 | `ParallelChannel{a,b,c}` | degenview: 2nd edge keeps first edge's times, vertical price offset from c; OpenChart: perpendicular pixel-space offset through p2. For near-horizontal channels equal; else convert p2 so that the price offset = p2.price - line(p2.time) |
| fib_retracement | 2 | `Fib{kind:Retracement, points:[a,b]}` | already in MCP; levels same set 0..1 (check degenview's list) |
| fib_extension | 3 | `Fib{kind:Extension, points:[p0,p1,p2]}` | same 0,0.618,1,1.618,2.618 levels |
| fib_channel | 3 | `Fib{kind:Channel,..}` | levels 0,0.382,0.618,1 |
| rectangle | 2 | `Rectangle{a,b}` | already in MCP (fill_color, text) |
| ellipse | 2 | `Ellipse{a,b}` | bounding box |
| circle | 2 (bbox corners) | `Circle{center, edge}` | center = midpoint of corners; edge = point at distance r on the time axis side; radius semantics differ (OpenChart pixel radius = max(dx,dy)/2) |
| triangle | 2 (bbox) | `Triangle{points:[apex,(b.t,minP),(a.t,minP)]}` | apex = (mid time, max price) |
| polyline | >=3 | `Polyline{points, closed:false}` | |
| curved_line | 3 (start, control, end) | `Curve{a:p0, b:p2, control:p1}` | quadratic Bezier |
| freehand | >=2 | `Path{points}` or `Drawing::Brush` | MAX_POINTS=5000 in degenview |
| text | 1 | `Geometry::Annotation{kind:Text, at}` + `text` on `Drawing::Shape{text}` | text<=500 chars |
| annotation (event marker, title/body/sources/sentiment) | 0 + time | no direct equivalent: closest `Leader{kind:Note|Callout, at, label}` / `Signpost` / `Pin` ; put "title\\n\\nbody\\nSources: ..." into `text` (2000 char limit for Pin/Note/Callout) ; anchor price = bar high (or low if sentiment<0) at `time` ; sentiment -> colour (green/red) | add `sources`/`sentiment` to `Label` or a new `EventMarker` geometry if you want parity |
| volume_profile | 2 (times) | `FixedProfile{a,b}` | style.profile options |
| anchored_volume_profile | 1 | `AnchoredProfile{at}` | |
| anchored_vwap | 1 | `Vwap{at}` + `style.vwap (VwapOptions)` | same formulas (`vwap.ts` 5-line algorithm) |
| agent_session | range | none (not a drawing) | model as UI state: `AiRunBand{from_ms,to_ms,color,lines}` painted by the chart card while a run is active |
Anchor conversion: `Anchor{time_ms: i64, price: f64}` in degenview; OpenChart seconds*1000. Ids: degenview `u64` per chart (`next_drawing_id` one counter; ids unique per chart across markets); expose as strings in tool JSON (`drawing_id` already is). Drawings belong to a MARKET (`Chart::drawings` = set for the market on screen; `parked_drawings` keyed by `InstrumentId::key()`) - equivalent to OpenChart's (dashboard, provider, listing) scope; the tool must act on the chart's CURRENT market and say so in its description ("each market keeps its own set").
Style mapping: `lineColor->stroke.color (Rgba)` (parse CSS hex incl. `#RRGGBBAA` via `crate::mcp::types::parse_color`), `lineWidth->stroke.width`, `lineStyle->stroke.dash (LineDash)`, `fillColor->fill{enabled:true,color}`, `textColor->text.color`, `fontSize->text.size`, `opacity->multiply alpha`, `startCap/endCap->head_start/head_end (LineEnd)`, `middlePoint->middle_point`, `priceLabels->price_labels`, `extend (modal)->extend_left/extend_right` (OpenChart "extend" attribute for lines; ray/extended_line fixed).

### 10.5 Tool set to register for the chart assistant (names, schemas, descriptions to adapt)
Prefix tool names like the MCP ones when exposed via rmcp; in-app names may be shorter. Suggested (all take `workspace_id`, `chart_id` strings unless noted):
- `chart_features` {`pivot?`: `{mode:"atr",multiple?,period?}|{mode:"percent",percent}`, `count_back? 1..2000`, `resolution?` (only if degenview can fetch other timeframes), `align_window? 0..10`, `max_pivots? 5..100`, `include? ["levels","fib"]`, `include_drawings?`, `include_indicators?`} -> section 4.4 JSON. Reuse the OpenChart description text almost verbatim (section 4.2), replacing "dashboard/cell" with "chart".
- `bars_slice` {`at` (ISO or ms), `before/after 0..100`, `fields`, `indicators`}.
- `elliott_check` {`count:{pattern, points:[{t, price}]}`, window params}.
- `chart_snapshot` {`width/height`, `include_drawings`, `include_indicators`, `from/to`}.
- `get_candles` (exists), `list_drawings` (exists; add `owner`, `kind` for all geometries it can describe), `add_drawings`, `update_drawing`, `delete_drawings` (exist; extend).
Anthropic tool_use mapping: each as `{name, description, input_schema: <schemars JSON schema, additionalProperties:false>}` through `ToolSpec`; results as `tool_result` blocks (text JSON, or image block for the snapshot).

### 10.6 Suggested module layout in degenview
```
src/chart_ai/mod.rs              # Mode::Chart prompt + ToolBox (specs(), run()) reusing pine_studio/ai/agent.rs loop (generalize ToolBox into a trait)
src/chart_ai/features/{mod,atr,pivots,structure,levels,fib,divergence,elliott,drawing_checks}.rs   # pure, #[cfg(test)] fixtures from OpenChart tests
src/chart_ai/tools/{chart_features,bars_slice,elliott_check,chart_snapshot,drawings}.rs
src/chart_ai/prompt.rs            # charts segment (9.1) + workflow + safety wording
src/mcp/chart/*                   # expose the same tools over MCP (already the pattern); share arg structs
```
Crates: `serde, serde_json, schemars` (already in tree for MCP), `chrono`/`time` for ISO formatting (`timeText`: 'YYYY-MM-DD' for 1d/1W/1M else 'YYYY-MM-DDTHH:MM' UTC; degenview has `crate::format::parse_timestamp`), `base64` (`crate::model::encoding::base64_encode` exists). No tokio needed inside pure functions; if the AI panel runs tools off-thread keep `std::thread` + `AtomicBool` cancel as `agent.rs` does (async not required). HTTP for the LLM stays in `service/llm/anthropic.rs`.
Number rounding helper `sig6` for the JSON (6 significant digits for prices, 4 for indicator values) - keeps tool output small (token budget matters; OpenChart returns tables, not objects).
Context hygiene rules worth copying: never return raw bars >~200 by default; tables as columns+rows; cap every list (pivots 40 default/100 max, divergences 30, drawings 30, zones 8, confluences 8, bars 1000/2000); report truncation counts (`drawingsOmitted`, `hasMoreBefore`).

### 10.7 Error handling summary (what the model sees)
- Chart tools: domain errors are thrown as Effect failures with readable messages: `Chart snapshot unavailable: <reason>` (no chart / cell missing / no bars in window / point outside bars / from>=to / rendering failed), `Market data returned N bars, exceeding the M-bar maximum. Shorten the time window or use a coarser resolution.`, feed/source errors "fail the call". Invalid arguments: `InvalidArgumentsError` (schema message).
- Per-indicator failures never fail the call (reported in `indicators[].error` / `indicatorErrors`).
- Resource tools: rejected-as-result JSON (6.4).
- Never auto-retry writes (tool/AGENTS.md: "Never retry writes automatically or swallow cancellation/Permission outcomes").
Rust: a `ToolError{code:&'static str, message:String, issues:Vec<Issue>}` -> `Outcome::error(json)` (existing `Outcome::error` in `pine_studio/ai/tools.rs` takes a message); decide per tool whether a failure is content (self-correctable) or aborts.

---

## 11. Edge cases, gotchas and gaps

Edge cases to replicate/test:
- Time units: drawings epoch SECONDS; tool inputs ms; `agent_session.range` ms; Rust: use i64 ms internally, convert at the boundary.
- `from` inclusive, `to` exclusive; `countBack` is a MINIMUM (Feed extends backwards; loader then trims to `from` when `from` was given, unless that leaves <2 bars).
- Bars with any non-finite OHLC are dropped before analysis, which shifts bar indexes; all `i` values in outputs index the RETURNED window (0-based), not the feed.
- ATR is None for the first period-1 bars: zigzag ATR mode cannot confirm anything until ATR exists; short windows (<~20 bars) -> empty pivots, trend "range".
- Pivots are confirmed late (`confirmedI` > `i`); the provisional extreme is reported separately and excluded from structure/divergence/levels/fib.
- `featureSeries` drops constant indicator outputs (e.g. flat zero lines); duplicate display names are suffixed " #2"; overlay (price-pane) indicator outputs are in the pivot table but excluded from divergences (reason "overlay").
- Drawing visibility: hidden drawings and drawings of other listings are excluded from snapshot/features; locked drawings are still editable through the Resource API (locked is a UI hint only) - decide your own policy for AI edits of locked drawings (degenview MCP: "editable ... when not locked").
- Drawing identity: `data.id` unique per (dashboard, provider, listing); duplicate create -> rejection with path `/data/id`.
- Strictness: unknown properties rejected everywhere (tool args, drawing JSON, annotation).
- Style defaults decode only when keys are missing; wrong types are rejected, not coerced.
- Renderer-ignored fields (startCap, endCap, middlePoint, priceLabels, name) are persisted; do not promise visual effect.

Gaps (not found / not fully traced):
- The "visible range" page context (`visible.from/to`) referenced in chart_snapshot/chart_features descriptions: only the generic `ContextPart{kind:"resource", scope:"current"}` framing was found (`model-message-user-parts.ts:188`); I did not find code that supplies visible.from/to. Treat it as optional UI-provided context; in degenview pass the chart's visible time range in the system/user context each turn.
- Full JSON schema of `AlertRule.alertable`, `Indicator`, `Dashboard`, `Workspace` resources and the Tea script language were not documented here (out of scope: tea tools only summarized).
- Volume-profile computation (`common/chart-core/src/vertical-profile/*`) and `anchored_volume_profile` painting math not read; only settings schema.
- Exact `Listing` schema fields (`common/market/src/listing.ts`) beyond `{id?, symbol, venue?, currency}` and the `ProviderListing` asset-class vocabulary were not enumerated.
- `@openchart/feed` capability negotiation (session/adjustment combos) only summarized by tool descriptions.
- Permission service internals (allow/ask/deny rules, "always" semantics) only seen from the call side (`ctx.ask({permission, patterns, always, metadata})` and `builtin.ts` static allow rules).
- No unit-test fixtures were copied; the `*.test.ts` files next to each algorithm (`server/agent/chart-features/*.test.ts`) are the best source of golden cases for the Rust port.
