# Strategy Lab phase 2: backtest tool, metrics, Properties (2026-11-25)

Branch: feat/pine-strategy-lab-backtest (from 2d70ea78). Source: pine-strategy-lab.html section 5 (B1, B2, B3).
Built in PACKETS by separate sonnet helpers; each packet stays under ~100k tokens of context
(hook ~/.claude/hooks/context_budget.py warns at 120k, stops at 140k). Every packet ends with its
check command green, rustfmt --edition 2024 on edited files only (never cargo fmt), and a report:
done / NOT done / check output.

Build env (Git Bash): export PATH="/c/Users/user/.tools/w64devkit/bin:$HOME/.cargo/bin:$PATH"; export RUSTFLAGS="-L native=C:/Users/user/.tools/mingw-shim"
Rules: no new crates, no Cargo.toml/Cargo.lock edits, layering test src/layout_tests.rs, never blue, flat UI, kit::fitted_menu for menus.

## Decisions (defaults taken; owner may change)
1. Sharpe and Sortino follow TradingView: monthly returns (UTC calendar months), risk-free rate 2 %/year (monthly = 2/12 %), not annualised. Fewer than 2 months -> None.
2. The date range blocks only NEW ENTRY orders on bars outside the range. The script still runs on every bar (warm-up and plots stay aligned); exits and closes still fill.

## Packets
- P1a: StrategyReport (src/pine/strategy/mod.rs:194) gets times: Vec<i64> and closes: Vec<f64>; Broker::record_bar(open_time, close) called from running.rs:368. Patch the 7 struct literals: host/mcp/tests/pine.rs:48, monte_carlo.rs:172, drawer/simulation.rs:286, drawer/tabs_tests.rs:128, ui/pine/chart_render/mod.rs:2408, ui/pine/report.rs:479, broker.rs:257 (grep "StrategyReport {" to confirm). running.rs:438 also builds StrategyReport { chart, ..w.broker.report() }: no patch needed, the new fields come through `..`. Add empty modules metrics and properties. Check: cargo check --all-targets; cargo test --lib pine::strategy.
- P1b: new src/pine/strategy/metrics.rs: Sharpe, Sortino (decision 1), All/Long/Short split, buy and hold, max run-up, commission paid, average bars in trade, largest win/loss. Pure functions over StrategyReport + unit tests. Check: cargo test --lib pine::strategy::metrics.
- P2a (parallel with P1b): new src/pine/strategy/properties.rs: StrategyProperties (all fields Option: initial_capital, order size + type, commission + type, slippage, pyramiding, date_range), apply(&mut StrategySettings), merged(), const NONE. StrategySettings gets date_range. broker.rs place() (:371) drops entry orders outside the range (decision 2). Check: cargo test --lib pine::strategy.
- P2b: Session::override_strategy (session/build.rs, rebuild fresh_state :216), ExecutionController::with_strategy, host::pine::run_strategy beside run_script_checked_in_range (:198). Check: cargo test --lib pine:: and host::pine.
- P3a: new src/pine_studio/ai/backtest.rs (add `mod backtest;` to pine_studio/ai/mod.rs lines 9-27) BacktestTool, modelled on ai/profile.rs: runs the draft with input overrides + optional properties; returns key figures (metrics) + short trade summary (text, bounded size). Check: cargo test --lib pine_studio::ai::backtest.
- P4a: ChartFrame / WorkerConfig / Run carry StrategyProperties; ChartCard::set_pine_strategy. Check: cargo check --all-targets; cargo test --lib pine_studio.
- P4b: PreviewState keeps per-script properties in a second InputsStore saved to script_preview_properties.json (follow docs/agent-guides/storage.md). Check: cargo test --lib pine_studio.
- P3b (parallel with P5a): add backtest to TOOLS (tools.rs:124, kind Read) and ToolBox::with_properties (call from host.rs:753). Update tool lists in tests tools.rs:682, cli.rs:399, prompt text prompt.rs:177,194,864. Claude Code gets it via PineRunTools serving ToolBox::specs(). Check: cargo test --lib pine_studio::ai.
- P5a: new drawer/properties.rs (add `mod properties;` to drawer/mod.rs): Properties form built as a synthetic input list shown with existing inputs::cards; edits save as typed. Check: cargo test --lib drawer.
- P5b: new drawer/performance.rs (add `mod performance;` to drawer/mod.rs): All / Long / Short table with the new metrics; Sharpe and Sortino added to figures.rs. Check: cargo test --lib drawer.
- P5c: Report tab gets an Overview / Performance / Properties switch (drawer/mod.rs:600, workspace.rs:443). Check: cargo test --lib drawer; cargo clippy --all-targets.
- P6: gallery scenes (follow drawer/problems/gallery.rs) for Performance and Properties + size checks in tabs_tests.rs; render pictures to the session scratchpad. Existing gallery tests are #[ignore] (gallery.rs:56-58, gallery_of_a_runtime_failure): name the new tests gallery_of_the_strategy_performance and gallery_of_the_strategy_properties. Check: cargo test --lib gallery_of_the_strategy -- --ignored.
- P7: docs (docs/ai-assistant.md backtest tool; docs/agent-guides/pine.md or the strategy doc for metrics and Properties) and changes/strategy-lab-backtest.md (new: lines). Final: full cargo test --lib and cargo clippy --all-targets.

Order (one at a time; all packets share one worktree and target/, so no parallel builds): P1a -> P1b -> P2a -> P2b -> P3a -> P4a -> P4b -> P3b -> P5a -> P5b -> P5c -> P6 -> P7.
Risk: date range + property override change strategy runs -> next release is a release candidate. A backtest cannot be stopped mid-run. Sharpe/Sortino may differ from TradingView at month edges.
