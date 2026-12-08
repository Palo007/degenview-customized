//! The optimizer's blocking runner: compiles a strategy once and backtests every input combination
//! on a pool of std threads, one run per combination (two with an in-sample split). The pure model
//! (axes, combinations, scores, ranking) lives in `pine::strategy::optimizer`; the background
//! job (`start`) and the one-run pick job (`start_pick`) wrap it for the views.

use super::{SeriesHold, run_compiled};
use crate::pine::compiler::program::{InputValue, ScriptType, SymbolInfo};
use crate::pine::compiler::{self, program::CompiledProgram};
use crate::pine::strategy::StrategyReport;
use crate::pine::strategy::optimizer::{
    Axis, Figures, Metric, Row, Search, SpaceError, combination_count, combinations, in_sample_cut,
};
use crate::pine::strategy::properties::{DateRange, StrategyProperties};
use crate::pine::syntax::token::{DiagnosticSeverity, Limits};
use crate::service::work_queue::{self, Pending};
use crate::store::scripts::registry::LibraryRegistry;
use degenview_market_core::Kline;
use degenview_market_core::lock::lock;
use eframe::egui;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

/// What to optimise: the script, the bars, the base inputs and Properties, and the search.
#[derive(Clone, Debug)]
pub struct Request {
    pub source: String,
    pub bars: Arc<Vec<Kline>>,
    pub symbol: SymbolInfo,
    /// The preview's input values; the picked inputs are replaced per combination.
    pub base_inputs: HashMap<String, InputValue>,
    pub properties: StrategyProperties,
    pub axes: Vec<Axis>,
    pub search: Search,
    pub metric: Metric,
    pub min_trades: usize,
    /// Percent of the bars the in-sample run uses; 0 = no split.
    pub in_sample: u8,
}

#[derive(thiserror::Error, Debug, Clone, PartialEq)]
pub enum OptimizeError {
    #[error("There are no bars to run the script on: the chart has not loaded any.")]
    NoBars,
    #[error("The script is not a strategy, so there is nothing to optimise.")]
    NotAStrategy,
    #[error("The script does not compile: {0}")]
    Compile(String),
    #[error("{0}")]
    Space(#[from] SpaceError),
    #[error("The optimizer could not start a background thread.")]
    CouldNotStart,
}

/// How far a run has got.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
    pub failed: usize,
}

#[derive(Clone, Debug)]
pub struct Summary {
    /// Sorted by combination index; fewer than `total` when cancelled.
    pub rows: Vec<Row>,
    /// Combinations asked for.
    pub total: usize,
    /// Backtests actually run (two per combination with a split).
    pub runs: usize,
    pub failed: usize,
    pub elapsed: Duration,
    /// Open time of the first out-of-sample bar, when the split is on.
    pub cut_time: Option<i64>,
    pub cancelled: bool,
}

/// Worker threads: every core but one, 1 to 16.
pub fn worker_count() -> usize {
    std::thread::available_parallelism()
        .map_or(2, |n| n.get())
        .saturating_sub(1)
        .clamp(1, 16)
}

/// The outcome of one backtest.
enum Outcome {
    Report(Box<StrategyReport>),
    Failed(String),
    Cancelled,
}

fn execute(
    program: &CompiledProgram,
    bars: &[Kline],
    request: &Request,
    inputs: &HashMap<String, InputValue>,
    properties: &StrategyProperties,
    stop: &Arc<AtomicBool>,
) -> Outcome {
    let (output, failure) = run_compiled(
        program.clone(),
        bars,
        &request.symbol,
        inputs,
        None,
        Some(properties),
        Some(Arc::clone(stop)),
        SeriesHold::default(),
    );
    if let Some(error) = failure {
        if error.code == "PINE8008" && stop.load(Ordering::Acquire) {
            return Outcome::Cancelled;
        }
        return Outcome::Failed(error.message);
    }
    match output.strategy {
        Some(report) => Outcome::Report(Box::new(report)),
        None => Outcome::Failed("The script produced no strategy report.".to_owned()),
    }
}

/// The user's Properties with entries allowed only from `cut_time` on (never earlier than the
/// user's own start); the user's end is kept.
fn out_of_sample_properties(user: &StrategyProperties, cut_time: i64) -> StrategyProperties {
    let range = user.date_range.unwrap_or_default();
    StrategyProperties {
        date_range: Some(DateRange {
            from: Some(range.from.map_or(cut_time, |from| from.max(cut_time))),
            to: range.to,
        }),
        ..user.clone()
    }
}

fn first_error(program: &CompiledProgram) -> String {
    program
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.severity == DiagnosticSeverity::Error)
        .map_or_else(
            || "The script has nothing to run.".to_owned(),
            |diagnostic| diagnostic.message.clone(),
        )
}

/// Backtests every combination of `request`, blocking until done or `cancel` is set.
/// `on_row` is called from worker threads, once per finished combination, outside any lock.
pub fn run(
    request: &Request,
    cancel: &AtomicBool,
    on_row: &(dyn Fn(&Row, Progress) + Sync),
) -> Result<Summary, OptimizeError> {
    if request.bars.is_empty() {
        return Err(OptimizeError::NoBars);
    }
    let program = compiler::compile(&request.source, Limits::default(), &LibraryRegistry);
    if !program.is_valid() || program.statements.is_empty() {
        return Err(OptimizeError::Compile(first_error(&program)));
    }
    if program.declaration.script_type != ScriptType::Strategy {
        return Err(OptimizeError::NotAStrategy);
    }
    let combos = combinations(&request.axes, request.search)?;
    let total = combos.len();
    let bars: &[Kline] = &request.bars;
    let cut = in_sample_cut(bars.len(), request.in_sample);
    let cut_time = cut.map(|cut| bars[cut].open_time);
    let oos_properties = cut_time.map(|time| out_of_sample_properties(&request.properties, time));

    let started = Instant::now();
    let stop = Arc::new(AtomicBool::new(cancel.load(Ordering::Acquire)));
    let next = AtomicUsize::new(0);
    let runs = AtomicUsize::new(0);
    let finished = AtomicBool::new(false);
    let rows: Mutex<(Vec<Row>, usize)> = Mutex::new((Vec::new(), 0));
    let workers = worker_count().min(total).max(1);

    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !finished.load(Ordering::Acquire) {
                if cancel.load(Ordering::Acquire) {
                    stop.store(true, Ordering::Release);
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        });
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    loop {
                        if stop.load(Ordering::Acquire) || cancel.load(Ordering::Acquire) {
                            break;
                        }
                        let index = next.fetch_add(1, Ordering::Relaxed);
                        if index >= total {
                            break;
                        }
                        let values = &combos[index];
                        let mut inputs = request.base_inputs.clone();
                        for (axis, value) in request.axes.iter().zip(values) {
                            inputs.insert(axis.id.clone(), value.clone());
                        }
                        let in_bars = cut.map_or(bars, |cut| &bars[..cut]);
                        runs.fetch_add(1, Ordering::Relaxed);
                        let in_sample = match execute(
                            &program,
                            in_bars,
                            request,
                            &inputs,
                            &request.properties,
                            &stop,
                        ) {
                            Outcome::Report(report) => Ok(Figures::of(&report)),
                            Outcome::Failed(message) => Err(message),
                            Outcome::Cancelled => break,
                        };
                        let out_of_sample = match &oos_properties {
                            Some(properties) => {
                                runs.fetch_add(1, Ordering::Relaxed);
                                match execute(&program, bars, request, &inputs, properties, &stop) {
                                    Outcome::Report(report) => Some(Ok(Figures::of(&report))),
                                    Outcome::Failed(message) => Some(Err(message)),
                                    Outcome::Cancelled => break,
                                }
                            }
                            None => None,
                        };
                        let row = Row {
                            index,
                            values: values.clone(),
                            in_sample,
                            out_of_sample,
                        };
                        let progress = {
                            let mut guard = lock(&rows);
                            if row.in_sample.is_err() {
                                guard.1 += 1;
                            }
                            guard.0.push(row.clone());
                            Progress {
                                done: guard.0.len(),
                                total,
                                failed: guard.1,
                            }
                        };
                        on_row(&row, progress);
                    }
                })
            })
            .collect();
        for handle in handles {
            let _ = handle.join();
        }
        finished.store(true, Ordering::Release);
    });

    let (mut rows, failed) = rows.into_inner().unwrap_or_else(|e| e.into_inner());
    rows.sort_by_key(|row| row.index);
    Ok(Summary {
        cancelled: stop.load(Ordering::Acquire) && rows.len() < total,
        total,
        runs: runs.load(Ordering::Relaxed),
        failed,
        elapsed: started.elapsed(),
        cut_time,
        rows,
    })
}

/// What a background job tells the view.
pub enum Event {
    /// One combination finished.
    Row(Row, Progress),
    /// The run ended, with every row it finished (or the reason it could not start).
    Done(Result<Summary, OptimizeError>),
}

/// Fewest milliseconds between two repaint requests for finished rows.
const ROW_REPAINT_MS: u64 = 100;

/// A running optimisation. The view polls [`Job::events`] each frame; dropping the job cancels it.
pub struct Job {
    events: mpsc::Receiver<Event>,
    cancel: Arc<AtomicBool>,
    #[cfg(test)]
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Job {
    /// Everything that arrived since the last call, oldest first.
    pub fn events(&self) -> impl Iterator<Item = Event> + '_ {
        self.events.try_iter()
    }

    /// Asks the run to stop; rows already finished still arrive, then `Done` with `cancelled`.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// Checks the request cheaply, then runs it on a thread named `strategy-optimizer`. An error here
/// means nothing was started.
pub fn start(request: Request, repaint: egui::Context) -> Result<Job, OptimizeError> {
    if request.bars.is_empty() {
        return Err(OptimizeError::NoBars);
    }
    combination_count(&request.axes, request.search)?;
    let (sender, events) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&cancel);
    let thread = std::thread::Builder::new()
        .name("strategy-optimizer".to_owned())
        .spawn(move || {
            let begun = Instant::now();
            let last_repaint = AtomicU64::new(0);
            let on_row = |row: &Row, progress: Progress| {
                let _ = sender.send(Event::Row(row.clone(), progress));
                let now = begun.elapsed().as_millis() as u64 + ROW_REPAINT_MS;
                let last = last_repaint.load(Ordering::Relaxed);
                if now.saturating_sub(last) >= ROW_REPAINT_MS
                    && last_repaint
                        .compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed)
                        .is_ok()
                {
                    repaint.request_repaint();
                }
            };
            let result = run(&request, &flag, &on_row);
            let _ = sender.send(Event::Done(result));
            repaint.request_repaint();
        })
        .map_err(|_| OptimizeError::CouldNotStart)?;
    #[cfg(not(test))]
    drop(thread);
    Ok(Job {
        events,
        cancel,
        #[cfg(test)]
        thread: Some(thread),
    })
}

/// One backtest of a picked row over all bars, for the Monte Carlo and summary beside the table.
pub struct PickJob {
    pending: Pending<Result<StrategyReport, String>>,
    cancel: Arc<AtomicBool>,
    answer: Option<Result<StrategyReport, String>>,
}

impl PickJob {
    /// The report once the run ended (also when it was cancelled: an error then). Polls each call.
    pub fn result(&mut self) -> Option<&Result<StrategyReport, String>> {
        if self.answer.is_none() {
            let lost = || Err("The run was interrupted.".to_owned());
            self.answer = self.pending.poll_or(lost);
        }
        self.answer.as_ref()
    }
}

impl Drop for PickJob {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}

/// Runs the script once over all bars (no split) with `values` set on the request's axes, the
/// preview's other inputs and the user's Properties.
pub fn start_pick(request: &Request, values: &[InputValue], repaint: &egui::Context) -> PickJob {
    let request = request.clone();
    let values = values.to_vec();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&cancel);
    let pending = work_queue::start(Some(repaint.into()), move || pick(&request, &values, flag));
    PickJob {
        pending,
        cancel,
        answer: None,
    }
}

fn pick(
    request: &Request,
    values: &[InputValue],
    cancel: Arc<AtomicBool>,
) -> Result<StrategyReport, String> {
    let program = compiler::compile(&request.source, Limits::default(), &LibraryRegistry);
    if !program.is_valid() || program.statements.is_empty() {
        return Err(first_error(&program));
    }
    let mut inputs = request.base_inputs.clone();
    for (axis, value) in request.axes.iter().zip(values) {
        inputs.insert(axis.id.clone(), value.clone());
    }
    let (output, failure) = run_compiled(
        program,
        &request.bars,
        &request.symbol,
        &inputs,
        None,
        Some(&request.properties),
        Some(cancel),
        SeriesHold::default(),
    );
    if let Some(error) = failure {
        return Err(error.message);
    }
    output
        .strategy
        .ok_or_else(|| "The script produced no strategy report.".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::pine::run_strategy;
    use crate::pine::strategy::optimizer::{MAX_COMBINATIONS, Range};

    const CROSS: &str = "//@version=6\nstrategy(\"T\", overlay = true)\nlen = input.int(5, \"Len\")\nfast = ta.sma(close, len)\nslow = ta.sma(close, 12)\nif ta.crossover(fast, slow)\n    strategy.entry(\"L\", strategy.long)\nif ta.crossunder(fast, slow)\n    strategy.close(\"L\")\n";
    const DAY: i64 = 86_400_000;
    const START: i64 = 1_704_067_200_000;

    fn bars(count: usize) -> Vec<Kline> {
        (0..count)
            .map(|index| {
                let base = 100.0 + (index as f64 * 0.5).sin() * 10.0;
                Kline {
                    open_time: START + index as i64 * DAY,
                    close_time: START + (index as i64 + 1) * DAY - 1,
                    open: base,
                    high: base + 1.0,
                    low: base - 1.0,
                    close: base + 0.5,
                    volume: 10.0,
                }
            })
            .collect()
    }

    fn len_axis(from: f64, to: f64) -> Axis {
        Axis {
            id: "len".to_owned(),
            title: "Len".to_owned(),
            range: Range::Numeric {
                from,
                to,
                step: 1.0,
                int: true,
            },
        }
    }

    fn request(source: &str, count: usize, in_sample: u8) -> Request {
        Request {
            source: source.to_owned(),
            bars: Arc::new(bars(count)),
            symbol: SymbolInfo::default(),
            base_inputs: HashMap::new(),
            properties: StrategyProperties::NONE,
            axes: vec![len_axis(3.0, 7.0)],
            search: Search::Grid,
            metric: Metric::NetProfit,
            min_trades: 1,
            in_sample,
        }
    }

    fn go(request: &Request) -> Result<Summary, OptimizeError> {
        run(request, &AtomicBool::new(false), &|_, _| {})
    }

    #[test]
    fn grid_rows_match_a_direct_run_on_the_in_sample_bars() {
        let request = request(CROSS, 200, 70);
        let summary = go(&request).unwrap();
        assert_eq!(summary.rows.len(), 5);
        assert_eq!(summary.total, 5);
        assert_eq!(summary.runs, 10);
        assert!(!summary.cancelled);
        let cut = in_sample_cut(200, 70).unwrap();
        for (position, row) in summary.rows.iter().enumerate() {
            assert_eq!(row.index, position);
            let mut inputs = HashMap::new();
            inputs.insert("len".to_owned(), row.values[0].clone());
            let (output, failure) = run_strategy(
                CROSS,
                &request.bars[..cut],
                &request.symbol,
                &inputs,
                &StrategyProperties::NONE,
            );
            assert!(failure.is_none());
            let expected = Figures::of(&output.strategy.unwrap());
            assert_eq!(row.in_sample.as_ref().unwrap(), &expected);
        }
        assert_eq!(summary.cut_time, Some(START + cut as i64 * DAY));
    }

    #[test]
    fn no_split_means_no_out_of_sample() {
        let summary = go(&request(CROSS, 200, 0)).unwrap();
        assert_eq!(summary.rows.len(), 5);
        assert_eq!(summary.runs, 5);
        assert!(summary.cut_time.is_none());
        assert!(summary.rows.iter().all(|row| row.out_of_sample.is_none()));
    }

    #[test]
    fn split_gives_out_of_sample_figures() {
        let summary = go(&request(CROSS, 200, 70)).unwrap();
        assert!(summary.rows.iter().all(|row| row.out_of_sample.is_some()));
    }

    #[test]
    fn out_of_sample_enters_nothing_before_the_cut() {
        let request = request(CROSS, 200, 70);
        let cut_time = START + 140 * DAY;
        let properties = out_of_sample_properties(&request.properties, cut_time);
        let (output, failure) = run_strategy(
            CROSS,
            &request.bars,
            &request.symbol,
            &HashMap::new(),
            &properties,
        );
        assert!(failure.is_none());
        let report = output.strategy.unwrap();
        assert!(!report.trades.is_empty());
        assert!(
            report
                .trades
                .iter()
                .all(|trade| trade.entry_time >= cut_time)
        );
    }

    #[test]
    fn out_of_sample_range_keeps_the_users_bounds() {
        let user = StrategyProperties {
            date_range: Some(DateRange {
                from: Some(500),
                to: Some(900),
            }),
            ..StrategyProperties::NONE
        };
        let merged = out_of_sample_properties(&user, 700).date_range.unwrap();
        assert_eq!((merged.from, merged.to), (Some(700), Some(900)));
        let later = out_of_sample_properties(&user, 100).date_range.unwrap();
        assert_eq!((later.from, later.to), (Some(500), Some(900)));
        let open = out_of_sample_properties(&StrategyProperties::NONE, 100)
            .date_range
            .unwrap();
        assert_eq!((open.from, open.to), (Some(100), None));
    }

    #[test]
    fn an_indicator_is_not_a_strategy() {
        let source = "//@version=6\nindicator(\"I\")\nplot(close)\n";
        assert_eq!(
            go(&request(source, 50, 0)).unwrap_err(),
            OptimizeError::NotAStrategy
        );
    }

    #[test]
    fn a_syntax_error_is_a_compile_error() {
        let source = "//@version=6\nstrategy(\"T\"\nif (";
        assert!(matches!(
            go(&request(source, 50, 0)),
            Err(OptimizeError::Compile(_))
        ));
    }

    #[test]
    fn empty_bars_are_refused() {
        assert_eq!(
            go(&request(CROSS, 0, 0)).unwrap_err(),
            OptimizeError::NoBars
        );
    }

    #[test]
    fn a_grid_over_the_cap_runs_nothing() {
        let mut request = request(CROSS, 50, 0);
        request.axes = vec![
            len_axis(1.0, 30.0),
            len_axis(1.0, 30.0),
            len_axis(1.0, 30.0),
        ];
        let ran = AtomicUsize::new(0);
        let result = run(&request, &AtomicBool::new(false), &|_, _| {
            ran.fetch_add(1, Ordering::Relaxed);
        });
        assert!(matches!(
            result,
            Err(OptimizeError::Space(SpaceError::TooMany { cap, .. })) if cap == MAX_COMBINATIONS
        ));
        assert_eq!(ran.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn a_cancel_flag_already_set_stops_before_the_work() {
        let summary = run(&request(CROSS, 200, 70), &AtomicBool::new(true), &|_, _| {}).unwrap();
        assert!(summary.cancelled);
        assert!(summary.rows.len() < summary.total);
    }

    #[test]
    fn progress_counts_up_to_the_total() {
        let last = Mutex::new(Progress::default());
        let summary = run(
            &request(CROSS, 200, 0),
            &AtomicBool::new(false),
            &|_, progress| {
                let mut last = lock(&last);
                if progress.done > last.done {
                    *last = progress;
                }
            },
        )
        .unwrap();
        let last = *lock(&last);
        assert_eq!((last.done, last.total), (5, 5));
        assert_eq!(summary.failed, 0);
    }

    fn drain(job: &Job) -> (usize, Option<Result<Summary, OptimizeError>>) {
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut rows = 0;
        while Instant::now() < deadline {
            for event in job.events() {
                match event {
                    Event::Row(..) => rows += 1,
                    Event::Done(result) => return (rows, Some(result)),
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        (rows, None)
    }

    #[test]
    fn a_started_job_sends_every_row_then_done() {
        let job = start(request(CROSS, 200, 0), egui::Context::default()).unwrap();
        let (rows, done) = drain(&job);
        let summary = done.expect("done within 10 s").unwrap();
        assert_eq!(rows, 5);
        assert_eq!(summary.rows.len(), 5);
    }

    #[test]
    fn start_refuses_a_bad_request_at_once() {
        let mut empty = request(CROSS, 0, 0);
        assert!(matches!(
            start(empty.clone(), egui::Context::default()),
            Err(OptimizeError::NoBars)
        ));
        empty = request(CROSS, 50, 0);
        empty.axes = vec![
            len_axis(1.0, 30.0),
            len_axis(1.0, 30.0),
            len_axis(1.0, 30.0),
        ];
        assert!(matches!(
            start(empty, egui::Context::default()),
            Err(OptimizeError::Space(SpaceError::TooMany { .. }))
        ));
    }

    #[test]
    fn dropping_a_job_ends_its_thread_quickly() {
        let mut request = request(CROSS, 400, 0);
        request.axes = vec![len_axis(1.0, 100.0), len_axis(1.0, 5.0)];
        let mut job = start(request, egui::Context::default()).unwrap();
        let thread = job.thread.take().unwrap();
        let begun = Instant::now();
        drop(job);
        thread.join().unwrap();
        assert!(begun.elapsed() < Duration::from_secs(8));
    }

    #[test]
    fn cancel_ends_with_a_cancelled_summary() {
        let mut request = request(CROSS, 400, 0);
        request.axes = vec![len_axis(1.0, 100.0), len_axis(1.0, 5.0)];
        let job = start(request, egui::Context::default()).unwrap();
        job.cancel();
        let (_, done) = drain(&job);
        let summary = done.expect("done within 10 s").unwrap();
        assert!(summary.cancelled);
    }

    #[test]
    fn a_pick_matches_a_direct_run_over_all_bars() {
        let request = request(CROSS, 200, 70);
        let values = [InputValue::Int(4)];
        let mut job = start_pick(&request, &values, &egui::Context::default());
        let deadline = Instant::now() + Duration::from_secs(10);
        while job.result().is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        let report = job.result().expect("answer within 10 s").clone().unwrap();
        let inputs = HashMap::from([("len".to_owned(), InputValue::Int(4))]);
        let (output, failure) = run_strategy(
            CROSS,
            &request.bars,
            &request.symbol,
            &inputs,
            &request.properties,
        );
        assert!(failure.is_none());
        let direct = output.strategy.unwrap();
        assert_eq!(report.trades.len(), direct.trades.len());
    }

    #[test]
    fn worker_count_is_within_bounds() {
        assert!((1..=16).contains(&worker_count()));
    }
}
