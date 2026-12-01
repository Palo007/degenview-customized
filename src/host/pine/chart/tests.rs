use super::*;

fn candle(open: f64, close: f64) -> Kline {
    Kline {
        open_time: 0,
        close_time: 59_999,
        open,
        high: open.max(close),
        low: open.min(close),
        close,
        volume: 1.0,
    }
}

fn hourly(count: usize) -> Vec<Kline> {
    (0..count)
        .map(|index| {
            let close = 100.0 + index as f64;
            Kline {
                open_time: index as i64 * 3_600_000,
                close_time: (index as i64 + 1) * 3_600_000 - 1,
                open: close - 1.0,
                high: close + 1.0,
                low: close - 2.0,
                close,
                volume: 10.0,
            }
        })
        .collect()
}

const PLAIN: &str = "//@version=6\nindicator(\"Plain\", overlay = true)\nplot(close)\n";

fn symbol() -> SymbolInfo {
    SymbolInfo {
        ticker: "TEST".into(),
        ticker_id: "BINANCE:TEST".into(),
        currency: "USD".into(),
        kind: "crypto".into(),
        ..SymbolInfo::default()
    }
}

fn frame<'a>(bars: &'a [Kline], symbol: &'a SymbolInfo) -> ChartFrame<'a> {
    ChartFrame {
        bars,
        standard_bars: None,
        symbol,
        bar_seconds: None,
        theme: ChartTheme::DARK,
        visible_range: None,
        strategy: &StrategyProperties::NONE,
        timeframe: None,
    }
}

/// Updates until the instance's run has a result.
fn wait(runs: &mut ChartRuns, chart: &ChartFrame<'_>, instances: &[PineInstance], id: u64) {
    let ctx = egui::Context::default();
    for _ in 0..500 {
        runs.update(&ctx, chart, instances);
        if runs.status(id).is_some() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("instance {id} did not finish");
}

#[test]
fn a_run_is_busy_only_once_it_is_slow() {
    let start = Instant::now();
    assert!(!is_slow(None, start + PINE_BUSY_AFTER * 10));
    assert!(!is_slow(Some(start), start));
    assert!(!is_slow(
        Some(start),
        start + PINE_BUSY_AFTER - Duration::from_millis(1)
    ));
    assert!(is_slow(Some(start), start + PINE_BUSY_AFTER));
}

#[test]
fn pine_revision_changes_for_intrabar_values_viewports_and_close_transition() {
    let first = candle(10.0, 11.0);
    let mut updated = first.clone();
    updated.close = 12.0;
    let base = RunRevision::of(std::slice::from_ref(&first), Some((0, 0)), 0);
    assert_ne!(base, RunRevision::of(&[updated], Some((0, 0)), 0));
    assert_ne!(base, RunRevision::of(std::slice::from_ref(&first), None, 0));
    assert_ne!(base, RunRevision::of(&[first], Some((0, 0)), 60_000));
}

#[test]
fn the_same_bars_are_what_equal_fingerprints_say() {
    let bars = hourly(50);
    assert!(same_bars(&bars, &bars.clone()));
    let mut inner = bars.clone();
    inner[10].volume = 11.0;
    assert!(!same_bars(&bars, &inner));
    assert_ne!(candles_fingerprint(&bars), candles_fingerprint(&inner));
    assert!(!same_bars(&bars, &bars[1..]));
    // Bits, not numbers: a negative zero is another bar, as it is another fingerprint.
    let mut zero = bars.clone();
    zero[0].volume = 0.0;
    let mut negative = bars.clone();
    negative[0].volume = -0.0;
    assert!(!same_bars(&zero, &negative));
    let mut nan = bars.clone();
    nan[0].close = f64::NAN;
    assert!(same_bars(&nan, &nan.clone()));
}

#[test]
fn the_bars_are_copied_and_hashed_again_only_when_they_change() {
    let mut runs = ChartRuns::default();
    let bars = hourly(20);
    let first = Arc::clone(&runs.handed_bars(&bars).bars);
    let again = Arc::clone(&runs.handed_bars(&bars.clone()).bars);
    assert!(
        Arc::ptr_eq(&first, &again),
        "the same bars are handed again"
    );
    let mut inner = bars.clone();
    inner[3].high += 1.0;
    let handed = runs.handed_bars(&inner);
    assert!(!Arc::ptr_eq(&first, &handed.bars));
    assert_eq!(handed.fingerprint, candles_fingerprint(&inner));
}

#[test]
fn a_run_restarts_when_any_bar_changes_and_never_for_the_same_bars() {
    let ctx = egui::Context::default();
    let symbol = symbol();
    let mut runs = ChartRuns::default();
    let instances = vec![PineInstance::new(1, None, "Plain", PLAIN)];
    let bars = hourly(30);
    wait(&mut runs, &frame(&bars, &symbol), &instances, 1);
    let requested = runs.generation_for_tests(1).unwrap();
    runs.update(&ctx, &frame(&bars.clone(), &symbol), &instances);
    assert_eq!(runs.generation_for_tests(1), Some(requested));
    // A change behind the newest bar is a change of data too, as it was with every bar hashed.
    let mut inner = bars.clone();
    inner[5].close += 0.5;
    runs.update(&ctx, &frame(&inner, &symbol), &instances);
    assert_eq!(runs.generation_for_tests(1), Some(requested + 1));
}

#[test]
fn a_chart_with_no_visible_script_keeps_no_runs_and_no_bars() {
    let ctx = egui::Context::default();
    let symbol = symbol();
    let mut runs = ChartRuns::default();
    let mut instances = vec![PineInstance::new(1, None, "Plain", PLAIN)];
    let bars = hourly(10);
    runs.update(&ctx, &frame(&bars, &symbol), &instances);
    assert!(runs.handed.is_some() && runs.generation_for_tests(1).is_some());
    instances[0].visible = false;
    assert!(
        runs.update(&ctx, &frame(&bars, &symbol), &instances)
            .is_empty()
    );
    assert!(runs.handed.is_none() && runs.generation_for_tests(1).is_none());
    assert!(!runs.busy(1, Instant::now()));
}

#[test]
fn an_instance_hidden_on_days_runs_on_hours_only() {
    use crate::model::drawings::style::VisibilityRow;
    let ctx = egui::Context::default();
    let symbol = symbol();
    let bars = hourly(10);
    let mut instances = vec![
        PineInstance::new(1, None, "A", PLAIN),
        PineInstance::new(2, None, "B", PLAIN),
    ];
    instances[1].visibility = instances[1].visibility.with_row(VisibilityRow::Days, false);
    let mut runs = ChartRuns::default();
    let mut chart = frame(&bars, &symbol);
    chart.timeframe = Some(Timeframe::DAY_1);
    runs.update(&ctx, &chart, &instances);
    assert!(runs.generation_for_tests(1).is_some());
    assert!(runs.generation_for_tests(2).is_none());
    chart.timeframe = Some(Timeframe::HOUR_1);
    runs.update(&ctx, &chart, &instances);
    assert!(runs.generation_for_tests(1).is_some());
    assert!(runs.generation_for_tests(2).is_some());
}

#[test]
fn a_restart_is_a_new_epoch_and_keeps_the_last_valid_output_up() {
    let symbol = symbol();
    let mut runs = ChartRuns::default();
    let bars = hourly(30);
    let mut instances = vec![PineInstance::new(1, None, "Plain", PLAIN)];
    wait(&mut runs, &frame(&bars, &symbol), &instances, 1);
    let epoch = runs.logs(1).unwrap().epoch;
    assert!(runs.has_valid_output(1));
    instances[0].source =
        "//@version=6\nindicator(\"Broken\", overlay = true)\nplot(close / na_function())\n".into();
    let ctx = egui::Context::default();
    let shown = runs.update(&ctx, &frame(&bars, &symbol), &instances);
    assert_eq!(
        shown.len(),
        1,
        "the old output stays while the new run goes"
    );
    assert!(runs.logs(1).unwrap().epoch > epoch);
}

const FAILING: &str = "//@version=6\nindicator(\"Fails\", overlay = true)\nif barstate.islast\n    runtime.error(\"x\")\nplot(close)\n";

/// Updates until the instance has a finished run or an error.
fn settle(runs: &mut ChartRuns, chart: &ChartFrame<'_>, instances: &[PineInstance], id: u64) {
    let ctx = egui::Context::default();
    for _ in 0..500 {
        runs.update(&ctx, chart, instances);
        if runs.finished(id).is_some() || runs.status(id).is_some_and(|s| s.error.is_some()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("instance {id} did not finish");
}

#[test]
fn a_finished_run_is_exact_and_carries_what_it_was_handed() {
    let ctx = egui::Context::default();
    let symbol = symbol();
    let mut runs = ChartRuns::default();
    let bars = hourly(30);
    let mut instances = vec![PineInstance::new(1, None, "Plain", PLAIN)];
    assert!(runs.finished(1).is_none(), "no run before the first update");
    runs.update(&ctx, &frame(&bars, &symbol), &instances);
    assert!(runs.finished(1).is_none(), "the run was just requested");
    settle(&mut runs, &frame(&bars, &symbol), &instances, 1);
    let done = runs.finished(1).expect("finished");
    assert_eq!(done.source, PLAIN);
    assert_eq!(done.candles, candles_fingerprint(&bars));
    assert_eq!(*done.inputs, instances[0].inputs);
    assert_eq!(*done.strategy, StrategyProperties::NONE);
    // A new source is not finished until its own result is in.
    let other = format!("{PLAIN}// again\n");
    instances[0].source = other.clone();
    runs.update(&ctx, &frame(&bars, &symbol), &instances);
    assert!(runs.finished(1).is_none());
    settle(&mut runs, &frame(&bars, &symbol), &instances, 1);
    assert_eq!(runs.finished(1).expect("finished").source, other);
}

#[test]
fn a_script_that_fails_at_runtime_is_never_finished() {
    let symbol = symbol();
    let mut runs = ChartRuns::default();
    let bars = hourly(30);
    let instances = vec![PineInstance::new(1, None, "Fails", FAILING)];
    settle(&mut runs, &frame(&bars, &symbol), &instances, 1);
    assert!(runs.status(1).is_some_and(|s| s.error.is_some()));
    assert!(runs.finished(1).is_none());
}

#[test]
fn a_heikin_ashi_chart_hands_its_strategy_the_market_candles() {
    use crate::model::ChartKind;
    use crate::model::chart::synthetic::{Construction, build_with};
    const STRATEGY: &str = "//@version=6\nstrategy(\"S\", overlay = true, fill_orders_on_standard_ohlc = true)\n\
        if bar_index == 1\n    strategy.entry(\"L\", strategy.long)\n\
        if bar_index == 3\n    strategy.close(\"L\")";
    let market = hourly(8);
    let ha = build_with(Construction::HeikinAshi, &market, i64::MAX / 2).klines();
    assert_ne!(ha[2].open, market[2].open);
    let symbol = SymbolInfo {
        chart: ChartKind::HeikinAshi,
        ..symbol()
    };
    let instances = [PineInstance::new(1, None, "S", STRATEGY)];
    let entry = |standard: Option<&[Kline]>| {
        let mut runs = ChartRuns::default();
        let chart = ChartFrame {
            standard_bars: standard,
            ..frame(&ha, &symbol)
        };
        settle(&mut runs, &chart, &instances, 1);
        let output = runs.output(1).expect("an output");
        let report = output.strategy.as_ref().expect("a strategy report");
        (report.standard_fills(), report.trades[0].entry_price)
    };
    assert_eq!(entry(Some(&market)), (true, market[2].open));
    // Without the candles the order fills at the Heikin Ashi bar, and the notice stays.
    assert_eq!(entry(None), (false, ha[2].open));
}
