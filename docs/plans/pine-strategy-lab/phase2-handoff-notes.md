# Phase 2 packet hand-off notes (read before you start; append your own short section at the end)

## P1a
StrategyReport (src/pine/strategy/mod.rs) has times: Vec<i64> (bar open time ms) and closes: Vec<f64>, parallel to equity. Broker::record_bar(open_time, close) is called in running.rs:370. Test fixtures leave times/closes empty.

## P1b (src/pine/strategy/metrics.rs, all pub)
enum Side { All, Long, Short } + Side::EVERY. side_metrics(&StrategyReport, Side) -> SideMetrics { trades, wins, losses, net_profit, gross_profit, gross_loss(+), commission_paid, win_rate?, profit_factor?, average_trade?, average_win?, average_loss?(neg), largest_win?, largest_loss?(neg), average_bars_in_trade? } (? = Option).
buy_and_hold(&r) -> Option<(f64 currency, f64 fraction)>; max_run_up(&r) -> (f64, f64); monthly_returns(&r) -> Vec<f64>; sharpe(&r), sortino(&r) -> Option<f64>; RISK_FREE_RATE_PER_YEAR = 0.02.

## P2a (src/pine/strategy/properties.rs)
DateRange { from: Option<i64>, to: Option<i64> } (ms, from inclusive, to exclusive), contains(time). StrategyProperties { initial_capital, quantity_type, quantity_value, commission_type, commission_value, slippage, pyramiding, date_range } all Option; Default, StrategyProperties::NONE, is_none(), apply(&self, &mut StrategySettings), merged(&self, over:&Self)->Self. StrategySettings.date_range: Option<DateRange>. Broker has bar_time (set in process()); place() drops entry-like orders outside the range.

## P2b
Session::override_strategy(&mut self, StrategyProperties) (pub; session/build.rs; field strategy_override re-applied in fresh_state so rebuilds keep it). ExecutionController::with_strategy(self, StrategyProperties) -> Self. host::pine::run_strategy(source, &[Kline], &SymbolInfo, &HashMap<String,InputValue>, &StrategyProperties) -> (VisualOutput, Option<Diagnostic>); report in output.strategy.

## P3a (src/pine_studio/ai/backtest.rs, mod added in ai/mod.rs)
BacktestTool::new(Option<DebugFeed>); run(&self, source:&str, args:&serde_json::Value, cancel:&AtomicBool) -> Outcome (same shape as ProfileTool but takes the call's JSON input). Args: inputs{varName:value}, initial_capital, order_size, order_size_type(fixed|cash|percent_of_equity), commission, commission_type(percent|cash_per_order|cash_per_contract), slippage(ticks), pyramiding, from/to (YYYY-MM-DD UTC, to exclusive). pub fn properties_from(&Value)->Result<StrategyProperties,String>. P3b: add "backtest" to TOOLS (kind Read) with a JSON schema for those args, ToolBox field Arc<BacktestTool>, with_properties/with_bars feed, run arm: self.backtest.run(&self.draft.text(), &call.input, cancel), label "Backtesting the draft". Tool not yet wired, so it may warn dead_code until P3b.

## P4a
ChartFrame has `strategy: &'a StrategyProperties` (host/pine/chart/mod.rs); Run stores a clone and restarts when it changes; WorkerConfig.strategy applied via ExecutionController::with_strategy. ChartCard::set_pine_strategy(StrategyProperties) (ui/chart/card/scripts.rs; field pine_strategy, applies to all the chart's scripts). P4b must call card.set_pine_strategy(props) from the preview (pine_studio/preview/state.rs / source.rs).

## P4b
New src/pine_studio/properties.rs (pub mod): id consts INITIAL_CAPITAL, ORDER_SIZE, ORDER_SIZE_TYPE (fixed|cash|percent_of_equity), COMMISSION, COMMISSION_TYPE (percent|cash_per_order|cash_per_contract), SLIPPAGE, PYRAMIDING (Int), FROM, TO (String YYYY-MM-DD); to_properties(&InputValues)->StrategyProperties, to_values(&StrategyProperties)->InputValues. Absent id = no override. PreviewState: pub(super) property_values: InputValues; set_property_values(&mut self, InputValues) (pub(in pine_studio), applies card.set_pine_strategy, saves after 500 ms to script_preview_properties.json via second InputsStore); loaded on script switch. backtest.rs parse_date/date_text now pub(in crate::pine_studio). P5a must call set_property_values from the Properties form edits.

## P3b
"backtest" is in TOOLS (Kind::Read, now 9 tools) with a JSON schema, label "Backtesting the draft", ToolBox::backtest_draft (compile check first, output capped). ToolBox::with_bars(feed) now feeds both profile and backtest (DebugFeed got #[derive(Clone)]); no separate with_properties was added: properties come per call as tool args. Prompt text (Plan, Ask, Edit) and tool-list tests (tools.rs, cli.rs) updated.

## P5a
New src/pine_studio/drawer/properties.rs (private mod in drawer/mod.rs, #[allow(dead_code)] until P5c; remove the allow when wired): schema(&StrategySettings)->InputSchema (9 inputs, ids from pine_studio::properties, defaults from the settings passed in); show(ui, &StrategySettings, &InputValues)->Option<InputValues> (Some = new values after an edit, defaults removed; includes Reset to Defaults). P5c: call it in the Report tab's Properties view, pass report.settings (or StrategySettings::default()), and hand the result to PreviewState::set_property_values. Fit test properties_fit_the_drawer in tabs_tests.rs.
Extra: BacktestTool::with_saved(StrategyProperties), saved(), feed(); ToolBox::with_properties(StrategyProperties) (keeps the feed; with_bars keeps saved); PreviewState::strategy_properties() -> StrategyProperties; host.rs:753 wires it. Tool args win via saved.merged(args).

## P5b
New drawer/performance.rs (private mod in drawer/mod.rs, #[allow(dead_code)] until P5c; remove when wired): pub(super) fn performance(ui, &StrategyReport) draws the "Trades by side" table (All/Long/Short, 15 rows) and a "Whole run" panel (buy and hold, run-up, drawdown, final equity, Sharpe, Sortino); empty state when no trades and <2 equity points. It does NOT scroll itself: P5c wraps it in tab_chrome::scroll. figures.rs quiet_figures now has 5 figures (adds Sharpe, Sortino); Figure::note is pub(super). Test performance_fits_the_drawer in tabs_tests.rs (wraps in chrome::scroll).

## P5c
drawer::report(ui, visual, &InputValues) -> Option<InputValues> (new overrides after an edit); workspace.rs passes preview.property_values and calls set_property_values. Switch Overview/Performance/Properties (enum ReportView, egui temp state "script-report-view") shown at the top of the scroll body for strategies only. StrategyReport.declared: StrategySettings (script's own, before overrides; Broker::with_declared, set in Session::fresh_state) feeds the Properties form defaults. is_none and to_values are #[cfg(test)]. allow(dead_code) removed from performance/properties mods. cargo clippy --all-targets clean; drawer and pine::strategy tests pass.
