//! The Optimizer's settings and the data its view reads: the synthetic settings form (a search
//! group, then one group per input the optimizer can vary), the request parts those settings stand
//! for, and the panel that holds a run's rows. Behaviour (polling a run, saving, switching script)
//! is added around these types; nothing here starts a thread.
use super::inputs::InputsStore;
use crate::host::pine::optimize::{
    Event, Job, OptimizeError, PickJob, Progress, Request, Summary, start, start_pick,
};
use crate::i18n::tr;
use crate::pine::compiler::program::{InputControl, InputDefinition, InputSchema, InputValue};
use crate::pine::inputs::values::InputValues;
use crate::pine::strategy::StrategyReport;
use crate::pine::strategy::optimizer::{
    Axis, DEFAULT_IN_SAMPLE, DEFAULT_MIN_TRADES, DEFAULT_SAMPLES, Heatmap, MAX_COMBINATIONS,
    Metric, Range, Row, Search, SpaceError, combination_count, default_range, heatmap, pickable,
};
use crate::pine::syntax::token::ValueType;
use eframe::egui;
use std::time::{Duration, Instant};

/// How long after the last edit the settings are written to the store.
const SAVE_DELAY: Duration = Duration::from_millis(500);

pub const METRIC: &str = "metric";
/// `grid` or `random`.
pub const SEARCH: &str = "search";
pub const SAMPLES: &str = "samples";
pub const MIN_TRADES: &str = "min_trades";
/// Percent of the bars to rank on; 0 is off, else 50 to 90.
pub const IN_SAMPLE: &str = "in_sample";
pub const GRID: &str = "grid";
pub const RANDOM: &str = "random";

/// Whether the input at `id` is varied.
pub fn opt_key(id: &str) -> String {
    format!("opt:{id}")
}
pub fn from_key(id: &str) -> String {
    format!("from:{id}")
}
pub fn to_key(id: &str) -> String {
    format!("to:{id}")
}
pub fn step_key(id: &str) -> String {
    format!("step:{id}")
}

fn definition(
    id: &str,
    title: &str,
    tooltip: &str,
    group: &str,
    kind: ValueType,
    default: InputValue,
) -> InputDefinition {
    InputDefinition {
        id: id.into(),
        kind,
        control: InputControl::Standard,
        default_value: default,
        title: Some(title.into()),
        tooltip: Some(tooltip.into()),
        group: Some(group.into()),
        inline: None,
        confirm: false,
        min_value: None,
        max_value: None,
        step: None,
        options: None,
        option_titles: None,
        display: crate::pine::outputs::DISPLAY_ALL,
        active: None,
    }
}

fn choice(mut d: InputDefinition, choices: &[(&str, &str)]) -> InputDefinition {
    d.options = Some(
        choices
            .iter()
            .map(|(value, _)| InputValue::String((*value).into()))
            .collect(),
    );
    d.option_titles = Some(choices.iter().map(|(_, title)| (*title).into()).collect());
    d
}

fn int_input(
    id: &str,
    title: &str,
    tip: &str,
    group: &str,
    value: usize,
    min: f64,
    max: f64,
) -> InputDefinition {
    let mut d = definition(
        id,
        title,
        tip,
        group,
        ValueType::Int,
        InputValue::Int(value as i64),
    );
    d.min_value = Some(min);
    d.max_value = Some(max);
    d
}

fn title_of(def: &InputDefinition) -> String {
    def.title.clone().unwrap_or_else(|| def.id.clone())
}

fn number(value: &InputValue) -> Option<f64> {
    match value {
        InputValue::Int(v) => Some(*v as f64),
        InputValue::Float(v) => Some(*v),
        _ => None,
    }
}

fn number_of(values: &InputValues, id: &str, fallback: f64) -> f64 {
    values.get(id).and_then(number).unwrap_or(fallback)
}

fn text_of<'a>(values: &'a InputValues, id: &str) -> Option<&'a str> {
    match values.get(id)? {
        InputValue::String(v) => Some(v.as_str()),
        _ => None,
    }
}

fn count_of(values: &InputValues, id: &str, fallback: usize) -> usize {
    match values.get(id) {
        Some(InputValue::Int(v)) => usize::try_from(*v).unwrap_or(fallback),
        _ => fallback,
    }
}

fn is_on(values: &InputValues, id: &str) -> bool {
    matches!(values.get(&opt_key(id)), Some(InputValue::Bool(true)))
}

fn number_value(x: f64, int: bool) -> InputValue {
    if int {
        InputValue::Int(x.round() as i64)
    } else {
        InputValue::Float(x)
    }
}

/// What a figure to rank by is called in the form.
pub(crate) fn metric_label(metric: Metric) -> &'static str {
    match metric {
        Metric::NetProfit => tr!("Net profit"),
        Metric::NetPercent => tr!("Net profit %"),
        Metric::ProfitFactor => tr!("Profit factor"),
        Metric::Sharpe => tr!("Sharpe"),
        Metric::Sortino => tr!("Sortino"),
        Metric::WinRate => tr!("Win rate"),
        Metric::MaxDrawdown => tr!("Max drawdown"),
        Metric::ReturnOverDrawdown => tr!("Return / drawdown"),
    }
}

/// The settings form for a script whose inputs are `script`: the search group, then one group
/// per input the optimizer can vary, with the range it starts on.
pub fn schema(script: &InputSchema) -> InputSchema {
    let mut inputs = vec![
        choice(
            definition(
                METRIC,
                tr!("Maximise"),
                tr!("The figure to rank the combinations by."),
                tr!("Search"),
                ValueType::String,
                InputValue::String(Metric::default().key().into()),
            ),
            &Metric::ALL.map(|m| (m.key(), metric_label(m))),
        ),
        choice(
            definition(
                SEARCH,
                tr!("Search"),
                tr!("Grid tries every combination; random tries a sample of them."),
                tr!("Search"),
                ValueType::String,
                InputValue::String(GRID.into()),
            ),
            &[(GRID, tr!("Grid")), (RANDOM, tr!("Random"))],
        ),
        int_input(
            SAMPLES,
            tr!("Samples"),
            tr!("How many random combinations to try."),
            tr!("Search"),
            DEFAULT_SAMPLES,
            1.0,
            MAX_COMBINATIONS as f64,
        ),
        int_input(
            MIN_TRADES,
            tr!("Minimum trades"),
            tr!("A combination with fewer trades is never called the best."),
            tr!("Search"),
            DEFAULT_MIN_TRADES,
            0.0,
            1000.0,
        ),
        int_input(
            IN_SAMPLE,
            tr!("In-sample %"),
            tr!("Rank on this share of the bars and show the rest as a check. 0 turns it off."),
            tr!("Search"),
            usize::from(DEFAULT_IN_SAMPLE),
            0.0,
            90.0,
        ),
    ];
    for def in script.inputs.iter().filter(|d| pickable(d)) {
        let Some(range) = default_range(def) else {
            continue;
        };
        let group = title_of(def);
        inputs.push(definition(
            &opt_key(&def.id),
            &tr!("Optimize {group}", group = group),
            tr!("Try several values of this input."),
            &group,
            ValueType::Bool,
            InputValue::Bool(false),
        ));
        if let Range::Numeric {
            from,
            to,
            step,
            int,
        } = range
        {
            let kind = if int {
                ValueType::Int
            } else {
                ValueType::Float
            };
            for (key, title, tip, value) in [
                (
                    from_key(&def.id),
                    tr!("From"),
                    tr!("The first value."),
                    from,
                ),
                (to_key(&def.id), tr!("To"), tr!("The last value."), to),
                (
                    step_key(&def.id),
                    tr!("Step"),
                    tr!("The gap between values."),
                    step,
                ),
            ] {
                inputs.push(definition(
                    &key,
                    title,
                    tip,
                    &group,
                    kind,
                    number_value(value, int),
                ));
            }
        }
    }
    InputSchema { inputs }
}

/// What the settings ask for: the axes to vary, the search, the metric, the minimum trades and the
/// in-sample percent (0 = no split).
pub type Parts = (Vec<Axis>, Search, Metric, usize, u8);

pub fn request_parts(script: &InputSchema, values: &InputValues) -> Result<Parts, SpaceError> {
    let mut axes = Vec::new();
    for def in script.inputs.iter().filter(|d| pickable(d)) {
        if !is_on(values, &def.id) {
            continue;
        }
        let Some(range) = default_range(def) else {
            continue;
        };
        let range = match range {
            Range::List(list) => Range::List(list),
            Range::Numeric {
                from,
                to,
                step,
                int,
            } => Range::Numeric {
                from: number_of(values, &from_key(&def.id), from),
                to: number_of(values, &to_key(&def.id), to),
                step: number_of(values, &step_key(&def.id), step),
                int,
            },
        };
        axes.push(Axis {
            id: def.id.clone(),
            title: title_of(def),
            range,
        });
    }
    if axes.is_empty() {
        return Err(SpaceError::NoInputs);
    }
    let search = match text_of(values, SEARCH) {
        Some(RANDOM) => Search::Random {
            samples: count_of(values, SAMPLES, DEFAULT_SAMPLES),
        },
        _ => Search::Grid,
    };
    let metric = text_of(values, METRIC)
        .and_then(Metric::from_key)
        .unwrap_or_default();
    let min_trades = count_of(values, MIN_TRADES, DEFAULT_MIN_TRADES);
    let in_sample = match count_of(values, IN_SAMPLE, usize::from(DEFAULT_IN_SAMPLE)) {
        0 => 0,
        n => n.clamp(50, 90) as u8,
    };
    Ok((axes, search, metric, min_trades, in_sample))
}

/// How many combinations the settings make and how many backtests that takes (two each with the
/// in-sample split on).
pub fn estimate(script: &InputSchema, values: &InputValues) -> Result<(usize, usize), SpaceError> {
    let (axes, search, _, _, in_sample) = request_parts(script, values)?;
    let combos = combination_count(&axes, search)?;
    Ok((combos, combos * if in_sample > 0 { 2 } else { 1 }))
}

/// The line under the table after a run.
#[derive(Clone, Debug, PartialEq)]
pub struct RunNote {
    pub total: usize,
    pub runs: usize,
    pub failed: usize,
    pub elapsed: Duration,
    pub cut_time: Option<i64>,
    pub cancelled: bool,
}

impl From<&Summary> for RunNote {
    fn from(s: &Summary) -> Self {
        Self {
            total: s.total,
            runs: s.runs,
            failed: s.failed,
            elapsed: s.elapsed,
            cut_time: s.cut_time,
            cancelled: s.cancelled,
        }
    }
}

/// What the view asks the preview to do.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Edit(InputValues),
    Run,
    Cancel,
    /// A position in `OptimizerPanel.rows`.
    Select(usize),
    Apply(usize),
}

/// The picked row's own run over all bars.
pub enum PickView<'a> {
    None,
    Running,
    Ready(&'a StrategyReport),
    Failed(&'a str),
}

/// Everything the Optimizer view draws, borrowed from the panel for one frame.
pub struct View<'a> {
    pub schema: InputSchema,
    pub values: &'a InputValues,
    pub estimate: Result<(usize, usize), String>,
    pub running: Option<Progress>,
    pub outcome: Option<&'a Result<RunNote, String>>,
    pub rows: &'a [Row],
    pub order: &'a [usize],
    pub axes: &'a [Axis],
    pub metric: Metric,
    pub min_trades: usize,
    pub heatmap: Option<Heatmap>,
    pub selected: Option<usize>,
    pub pick: PickView<'a>,
    pub stale: bool,
    pub can_run: Result<(), &'static str>,
}

/// The Optimizer's state for the open script. `rows` only grows during a run and is never
/// re-sorted: `order` holds positions into it, best first.
pub struct OptimizerPanel {
    pub store: InputsStore,
    pub values: InputValues,
    pub dirty_at: Option<Instant>,
    pub job: Option<Job>,
    pub rows: Vec<Row>,
    pub order: Vec<usize>,
    pub axes: Vec<Axis>,
    pub metric: Metric,
    pub min_trades: usize,
    pub progress: Option<Progress>,
    pub outcome: Option<Result<RunNote, String>>,
    pub selected: Option<usize>,
    pub pick: Option<PickJob>,
    pub picked: Option<Result<StrategyReport, String>>,
    pub stale: bool,
    /// The script the settings belong to.
    pub script_id: Option<String>,
    /// The request of the last run: the pick job reuses it with a row's values.
    pub request: Option<Request>,
    /// The last run that produced rows, until the run history takes it.
    finished_run: Option<Summary>,
}

impl OptimizerPanel {
    pub fn new(store: InputsStore) -> Self {
        Self {
            store,
            values: InputValues::new(),
            dirty_at: None,
            job: None,
            rows: Vec::new(),
            order: Vec::new(),
            axes: Vec::new(),
            metric: Metric::default(),
            min_trades: DEFAULT_MIN_TRADES,
            progress: None,
            outcome: None,
            selected: None,
            pick: None,
            picked: None,
            stale: false,
            script_id: None,
            request: None,
            finished_run: None,
        }
    }

    /// The view of this panel for a script with inputs `script`.
    pub fn view(&self, script: &InputSchema, can_run: Result<(), &'static str>) -> View<'_> {
        let pick = match (&self.picked, &self.pick) {
            (Some(Ok(report)), _) => PickView::Ready(report),
            (Some(Err(message)), _) => PickView::Failed(message),
            (None, Some(_)) => PickView::Running,
            (None, None) => PickView::None,
        };
        View {
            schema: schema(script),
            values: &self.values,
            estimate: estimate(script, &self.values).map_err(|e| e.to_string()),
            running: self
                .job
                .is_some()
                .then(|| self.progress.unwrap_or_default()),
            outcome: self.outcome.as_ref(),
            rows: &self.rows,
            order: &self.order,
            axes: &self.axes,
            metric: self.metric,
            min_trades: self.min_trades,
            heatmap: heatmap(&self.rows, &self.axes, self.metric, self.min_trades),
            selected: self.selected,
            pick,
            stale: self.stale,
            can_run,
        }
    }
}

impl OptimizerPanel {
    /// Points the panel at another script: saves the old settings, drops a running job and the
    /// results, and loads the new script's settings.
    pub fn switch_script(&mut self, id: &str) {
        if self.script_id.as_deref() == Some(id) {
            return;
        }
        self.flush();
        self.clear_results();
        self.script_id = Some(id.to_owned());
        self.values = self.store.inputs(id);
    }

    /// Drops the job, the pick and every row (dropping a job cancels it).
    fn clear_results(&mut self) {
        self.job = None;
        self.pick = None;
        self.picked = None;
        self.rows.clear();
        self.order.clear();
        self.axes.clear();
        self.progress = None;
        self.outcome = None;
        self.selected = None;
        self.stale = false;
        self.request = None;
        self.finished_run = None;
    }

    /// Replaces the settings (an edit of the form); they are saved after a pause.
    pub fn set_values(&mut self, values: InputValues) {
        if values != self.values {
            self.values = values;
            self.dirty_at = Some(Instant::now());
        }
    }

    /// Keeps the settings that still fit the script's inputs (after an edit of the script).
    pub fn prune(&mut self, script: &InputSchema) {
        let pruned = crate::pine::inputs::values::prune_values(&self.values, &schema(script));
        self.set_values(pruned);
    }

    /// Writes the settings to the store once edits have paused (or at once with `force`).
    pub fn flush(&mut self) {
        if self.dirty_at.take().is_some()
            && let Some(id) = self.script_id.clone()
        {
            self.store.set_inputs(&id, &self.values);
        }
    }

    /// Marks the results as made from an older script when `source` is not the one they ran on.
    pub fn source_changed(&mut self, source: &str) {
        self.stale = !self.rows.is_empty()
            && self
                .request
                .as_ref()
                .is_some_and(|request| request.source != source);
    }

    /// Starts a run, replacing earlier results. A refusal (no bars, too many combinations) is
    /// kept as the outcome.
    pub fn start(&mut self, request: Request, ctx: &egui::Context) {
        self.clear_results();
        self.axes = request.axes.clone();
        self.metric = request.metric;
        self.min_trades = request.min_trades;
        match start(request.clone(), ctx.clone()) {
            Ok(job) => {
                self.job = Some(job);
                self.progress = Some(Progress::default());
                self.request = Some(request);
            }
            Err(e) => self.outcome = Some(Err(e.to_string())),
        }
    }

    /// Asks a running job to stop; the rows already done stay.
    pub fn cancel(&self) {
        if let Some(job) = &self.job {
            job.cancel();
        }
    }

    /// Selects the row at `pos` and runs its inputs over all bars.
    pub fn select(&mut self, pos: usize, ctx: &egui::Context) {
        let Some(row) = self.rows.get(pos) else {
            return;
        };
        self.selected = Some(pos);
        self.picked = None;
        self.pick = self
            .request
            .as_ref()
            .map(|request| start_pick(request, &row.values, ctx));
    }

    /// The inputs of the row at `pos` as (input id, value).
    pub fn row_inputs(&self, pos: usize) -> Vec<(String, InputValue)> {
        let Some(row) = self.rows.get(pos) else {
            return Vec::new();
        };
        self.axes
            .iter()
            .zip(&row.values)
            .map(|(axis, value)| (axis.id.clone(), value.clone()))
            .collect()
    }

    /// A run ended: the note under the table, and the summary for the run history when it has
    /// rows (a cancelled run with rows counts).
    fn on_done(&mut self, result: Result<Summary, OptimizeError>) {
        self.outcome = Some(match &result {
            Ok(summary) => Ok(RunNote::from(summary)),
            Err(e) => Err(e.to_string()),
        });
        self.finished_run = result.ok().filter(|s| !s.rows.is_empty());
    }

    /// The request and summary of the run that just ended, once; None when it had no rows.
    pub fn take_finished(&mut self) -> Option<(Request, Summary)> {
        let summary = self.finished_run.take()?;
        Some((self.request.clone()?, summary))
    }

    /// Takes what the job and the pick produced since the last frame, re-ranks, and saves settings.
    pub fn poll(&mut self, ctx: &egui::Context) {
        let mut changed = false;
        let mut finished = false;
        let mut done = None;
        if let Some(job) = &self.job {
            for event in job.events() {
                match event {
                    Event::Row(row, progress) => {
                        self.rows.push(row);
                        self.progress = Some(progress);
                        changed = true;
                    }
                    Event::Done(result) => {
                        done = Some(result);
                        finished = true;
                    }
                }
            }
        }
        if let Some(result) = done {
            self.on_done(result);
        }
        if finished {
            self.job = None;
            self.progress = None;
        }
        if changed {
            self.order = rank_rows(&self.rows, self.metric, self.min_trades);
        }
        if let Some(pick) = &mut self.pick
            && let Some(report) = pick.result()
        {
            self.picked = Some(report.clone());
            self.pick = None;
        }
        match self.dirty_at {
            Some(at) if at.elapsed() >= SAVE_DELAY => self.flush(),
            Some(_) => ctx.request_repaint_after(SAVE_DELAY),
            None => {}
        }
    }
}

fn rank_rows(rows: &[Row], metric: Metric, min_trades: usize) -> Vec<usize> {
    crate::pine::strategy::optimizer::rank(rows, metric, min_trades)
}

#[cfg(test)]
#[allow(unused_imports)]
pub(crate) use samples::{Sample, Scene, sample_view};

#[cfg(test)]
mod samples {
    use super::*;
    use crate::pine::strategy::optimizer::{Figures, rank};

    /// What a view test wants to see.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum Scene {
        /// Settings only, nothing run.
        Fresh,
        /// Two inputs ticked, finished run, a row selected.
        Results,
        /// One input ticked, run half done.
        Running,
    }

    /// A panel with rows made by hand, and the script inputs it is for.
    pub(crate) struct Sample {
        pub script: InputSchema,
        pub panel: OptimizerPanel,
    }

    impl Sample {
        pub(crate) fn view(&self) -> View<'_> {
            self.panel.view(&self.script, Ok(()))
        }
    }

    fn int(id: &str, default: i64) -> InputDefinition {
        let mut d = definition(
            id,
            &id.to_uppercase(),
            "",
            "",
            ValueType::Int,
            InputValue::Int(default),
        );
        d.group = None;
        d
    }

    fn figures(net: f64, trades: usize) -> Figures {
        Figures {
            trades,
            net_profit: net,
            net_percent: net / 100.0,
            profit_factor: Some(1.0 + net / 1000.0),
            max_drawdown: 120.0,
            max_drawdown_fraction: 0.12,
            win_rate: Some(0.5),
            sharpe: Some(net / 500.0),
            sortino: Some(net / 400.0),
        }
    }

    /// Builds a panel in `scene` without running anything.
    pub(crate) fn sample_view(scene: Scene) -> Sample {
        // Long titles, as real scripts have, so the picture shows how headers fit.
        let mut fast_input = int("fast", 5);
        fast_input.title = Some("Opening range minutes".into());
        let mut slow_input = int("slow", 20);
        slow_input.title = Some("Daily ATR length".into());
        let script = InputSchema {
            inputs: vec![fast_input, slow_input],
        };
        let mut panel = OptimizerPanel::new(InputsStore::open(None));
        if scene == Scene::Fresh {
            return Sample { script, panel };
        }
        panel.values.insert(opt_key("fast"), InputValue::Bool(true));
        if scene == Scene::Results {
            panel.values.insert(opt_key("slow"), InputValue::Bool(true));
        }
        let (axes, _, metric, min_trades, _) = request_parts(&script, &panel.values).expect("axes");
        panel.axes = axes;
        panel.metric = metric;
        panel.min_trades = min_trades;
        let fast: Vec<InputValue> = panel.axes[0].values().expect("values");
        let slow: Vec<InputValue> = match panel.axes.get(1) {
            Some(axis) => axis.values().expect("values"),
            None => vec![InputValue::Int(20)],
        };
        let take = if scene == Scene::Running {
            3
        } else {
            usize::MAX
        };
        for (i, (f, s)) in fast
            .iter()
            .flat_map(|f| slow.iter().map(move |s| (f, s)))
            .enumerate()
            .take(take)
        {
            let values = if panel.axes.len() == 2 {
                vec![f.clone(), s.clone()]
            } else {
                vec![f.clone()]
            };
            let (in_sample, out_of_sample) = match i % 7 {
                5 => (Err("Division by zero.".to_string()), None),
                n => (
                    Ok(figures(
                        500.0 - 40.0 * i as f64,
                        if n == 3 { 2 } else { 24 },
                    )),
                    Some(Ok(figures(120.0 - 10.0 * n as f64, 9))),
                ),
            };
            panel.rows.push(Row {
                index: i,
                values,
                in_sample,
                out_of_sample,
            });
        }
        panel.order = rank(&panel.rows, panel.metric, panel.min_trades);
        if scene == Scene::Running {
            panel.progress = Some(Progress {
                done: panel.rows.len(),
                total: 9,
                failed: 0,
            });
        } else {
            panel.outcome = Some(Ok(RunNote {
                total: panel.rows.len(),
                runs: panel.rows.len() * 2,
                failed: 1,
                elapsed: Duration::from_secs(3),
                cut_time: Some(1_700_000_000_000),
                cancelled: false,
            }));
            panel.selected = panel.order.first().copied();
        }
        Sample { script, panel }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pine::compiler;
    use crate::pine::syntax::token::Limits;
    use crate::store::scripts::registry::LibraryRegistry;

    const CROSS: &str = "//@version=6\nstrategy(\"T\", overlay = true)\nlen = input.int(5, \"Len\")\nlen2 = input.int(12, \"Slow\")\nfast = ta.sma(close, len)\nslow = ta.sma(close, len2)\nif ta.crossover(fast, slow)\n    strategy.entry(\"L\", strategy.long)\nif ta.crossunder(fast, slow)\n    strategy.close(\"L\")\n";

    fn cross() -> InputSchema {
        compiler::compile(CROSS, Limits::default(), &LibraryRegistry).input_schema
    }

    fn find<'a>(schema: &'a InputSchema, id: &str) -> &'a InputDefinition {
        schema
            .inputs
            .iter()
            .find(|d| d.id == id)
            .unwrap_or_else(|| panic!("no {id}"))
    }

    #[test]
    fn schema_has_a_search_group_and_one_group_per_input() {
        let script = cross();
        let form = schema(&script);
        for id in [METRIC, SEARCH, SAMPLES, MIN_TRADES, IN_SAMPLE] {
            assert_eq!(find(&form, id).group.as_deref(), Some("Search"));
        }
        let len = script.inputs.iter().find(|d| d.id == "len").unwrap();
        for key in [
            opt_key("len"),
            from_key("len"),
            to_key("len"),
            step_key("len"),
        ] {
            assert_eq!(find(&form, &key).group.as_deref(), Some("Len"), "{key}");
        }
        assert_eq!(
            find(&form, &opt_key("len")).default_value,
            InputValue::Bool(false)
        );
        let Some(Range::Numeric { from, to, step, .. }) = default_range(len) else {
            panic!("numeric");
        };
        assert_eq!(
            find(&form, &from_key("len")).default_value,
            InputValue::Int(from as i64)
        );
        assert_eq!(
            find(&form, &to_key("len")).default_value,
            InputValue::Int(to as i64)
        );
        assert_eq!(
            find(&form, &step_key("len")).default_value,
            InputValue::Int(step as i64)
        );
    }

    #[test]
    fn a_list_or_bool_input_has_only_a_tick() {
        let mut script = cross();
        let mut flag = int("flag", 0);
        flag.kind = ValueType::Bool;
        flag.default_value = InputValue::Bool(true);
        script.inputs.push(flag);
        let form = schema(&script);
        assert!(form.inputs.iter().any(|d| d.id == opt_key("flag")));
        assert!(!form.inputs.iter().any(|d| d.id == from_key("flag")));
    }

    fn int(id: &str, default: i64) -> InputDefinition {
        definition(id, id, "", "", ValueType::Int, InputValue::Int(default))
    }

    #[test]
    fn one_ticked_input_makes_one_axis_with_the_default_range() {
        let script = cross();
        let mut values = InputValues::new();
        values.insert(opt_key("len"), InputValue::Bool(true));
        let (axes, search, metric, min_trades, in_sample) =
            request_parts(&script, &values).unwrap();
        assert_eq!(axes.len(), 1);
        assert_eq!(axes[0].id, "len");
        assert_eq!(axes[0].title, "Len");
        let def = script.inputs.iter().find(|d| d.id == "len").unwrap();
        assert_eq!(Some(axes[0].range.clone()), default_range(def));
        assert_eq!(search, Search::Grid);
        assert_eq!(metric, Metric::default());
        assert_eq!(min_trades, DEFAULT_MIN_TRADES);
        assert_eq!(in_sample, DEFAULT_IN_SAMPLE);
    }

    #[test]
    fn edited_settings_reach_the_parts() {
        let script = cross();
        let mut values = InputValues::new();
        values.insert(opt_key("len"), InputValue::Bool(true));
        values.insert(from_key("len"), InputValue::Int(2));
        values.insert(to_key("len"), InputValue::Int(4));
        values.insert(step_key("len"), InputValue::Int(1));
        values.insert(SEARCH.into(), InputValue::String(RANDOM.into()));
        values.insert(SAMPLES.into(), InputValue::Int(7));
        values.insert(METRIC.into(), InputValue::String("sharpe".into()));
        values.insert(MIN_TRADES.into(), InputValue::Int(3));
        values.insert(IN_SAMPLE.into(), InputValue::Int(20));
        let (axes, search, metric, min_trades, in_sample) =
            request_parts(&script, &values).unwrap();
        assert_eq!(
            axes[0].range,
            Range::Numeric {
                from: 2.0,
                to: 4.0,
                step: 1.0,
                int: true
            }
        );
        assert_eq!(search, Search::Random { samples: 7 });
        assert_eq!(Some(metric), Metric::from_key("sharpe"));
        assert_eq!(min_trades, 3);
        assert_eq!(in_sample, 50, "a split under 50 is raised to 50");
        values.insert(IN_SAMPLE.into(), InputValue::Int(0));
        assert_eq!(request_parts(&script, &values).unwrap().4, 0);
    }

    #[test]
    fn nothing_ticked_is_an_error() {
        let script = cross();
        let values = InputValues::new();
        assert_eq!(
            request_parts(&script, &values).unwrap_err(),
            SpaceError::NoInputs
        );
        assert_eq!(
            estimate(&script, &values).unwrap_err(),
            SpaceError::NoInputs
        );
    }

    #[test]
    fn estimate_is_the_product_and_the_split_doubles_the_runs() {
        let script = cross();
        let mut values = InputValues::new();
        for id in ["len", "len2"] {
            values.insert(opt_key(id), InputValue::Bool(true));
            values.insert(from_key(id), InputValue::Int(1));
            values.insert(to_key(id), InputValue::Int(if id == "len" { 4 } else { 6 }));
            values.insert(step_key(id), InputValue::Int(1));
        }
        values.insert(IN_SAMPLE.into(), InputValue::Int(0));
        assert_eq!(estimate(&script, &values), Ok((24, 24)));
        values.insert(IN_SAMPLE.into(), InputValue::Int(70));
        assert_eq!(estimate(&script, &values), Ok((24, 48)));
    }

    #[test]
    fn a_grid_over_the_cap_is_an_estimate_error() {
        let source = CROSS.replace(
            "slow = ta.sma(close, len2)",
            "len3 = input.int(20, \"Third\")\nslow = ta.sma(close, len2 + len3)",
        );
        let script = compiler::compile(&source, Limits::default(), &LibraryRegistry).input_schema;
        let mut values = InputValues::new();
        for id in ["len", "len2", "len3"] {
            values.insert(opt_key(id), InputValue::Bool(true));
            values.insert(from_key(id), InputValue::Int(1));
            values.insert(to_key(id), InputValue::Int(30));
            values.insert(step_key(id), InputValue::Int(1));
        }
        assert!(matches!(
            estimate(&script, &values),
            Err(SpaceError::TooMany { .. })
        ));
    }

    #[test]
    fn sample_scenes_build_views_without_running_anything() {
        let fresh = sample_view(Scene::Fresh);
        let v = fresh.view();
        assert!(v.rows.is_empty() && v.running.is_none() && v.heatmap.is_none());
        assert!(v.estimate.is_err());

        let done = sample_view(Scene::Results);
        let v = done.view();
        assert!(!v.rows.is_empty());
        assert_eq!(v.order.len(), v.rows.len());
        assert!(v.heatmap.is_some(), "two axes make a heatmap");
        assert!(v.selected.is_some());
        assert!(matches!(v.outcome, Some(Ok(_))));
        assert!(v.rows.iter().any(|r| r.in_sample.is_err()));

        let running = sample_view(Scene::Running);
        let v = running.view();
        assert!(v.rows.len() < 9);
        assert!(running.panel.progress.is_some());
        assert!(v.heatmap.is_none());
    }

    const RUN_SOURCE: &str = "//@version=6\nstrategy(\"T\", overlay = true)\nlen = input.int(5, \"Len\")\nfast = ta.sma(close, len)\nslow = ta.sma(close, 12)\nif ta.crossover(fast, slow)\n    strategy.entry(\"L\", strategy.long)\nif ta.crossunder(fast, slow)\n    strategy.close(\"L\")\n";

    fn run_request(values: &InputValues) -> (InputSchema, Request) {
        use crate::pine::syntax::token::Limits;
        use crate::store::scripts::registry::LibraryRegistry;
        use degenview_market_core::Kline;
        let program =
            crate::pine::compiler::compile(RUN_SOURCE, Limits::default(), &LibraryRegistry);
        let schema = program.input_schema;
        let (axes, search, metric, min_trades, in_sample) = request_parts(&schema, values).unwrap();
        let bars = (0..120)
            .map(|i| {
                let base = 100.0 + (i as f64 * 0.5).sin() * 10.0;
                Kline {
                    open_time: 1_704_067_200_000 + i * 86_400_000,
                    close_time: 1_704_067_200_000 + (i + 1) * 86_400_000 - 1,
                    open: base,
                    high: base + 1.0,
                    low: base - 1.0,
                    close: base + 0.5,
                    volume: 10.0,
                }
            })
            .collect();
        let request = Request {
            source: RUN_SOURCE.to_owned(),
            bars: std::sync::Arc::new(bars),
            symbol: Default::default(),
            base_inputs: Default::default(),
            properties: crate::pine::strategy::properties::StrategyProperties::NONE,
            axes,
            search,
            metric,
            min_trades,
            in_sample,
        };
        (schema, request)
    }

    fn len_settings() -> InputValues {
        let mut values = InputValues::new();
        values.insert(opt_key("len"), InputValue::Bool(true));
        values.insert(from_key("len"), InputValue::Int(2));
        values.insert(to_key("len"), InputValue::Int(7));
        values.insert(step_key("len"), InputValue::Int(1));
        values.insert(IN_SAMPLE.into(), InputValue::Int(0));
        values
    }

    #[test]
    fn settings_round_trip_through_the_store() {
        let path = std::env::temp_dir().join(format!("dv-opt-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut panel = OptimizerPanel::new(InputsStore::open(Some(path.clone())));
        panel.switch_script("a");
        panel.set_values(len_settings());
        assert!(panel.dirty_at.is_some());
        panel.flush();
        assert!(panel.dirty_at.is_none());
        let mut again = OptimizerPanel::new(InputsStore::open(Some(path.clone())));
        again.switch_script("a");
        assert_eq!(again.values, len_settings());
        again.switch_script("b");
        assert!(again.values.is_empty());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn prune_drops_settings_of_inputs_that_are_gone() {
        let mut panel = OptimizerPanel::new(InputsStore::open(None));
        let mut values = len_settings();
        values.insert(opt_key("gone"), InputValue::Bool(true));
        panel.set_values(values);
        panel.prune(&cross());
        assert!(!panel.values.contains_key(&opt_key("gone")));
        assert!(panel.values.contains_key(&opt_key("len")));
    }

    #[test]
    fn switch_script_clears_the_rows() {
        let mut s = sample_view(Scene::Results);
        s.panel.switch_script("one");
        s.panel.switch_script("two");
        assert!(s.panel.rows.is_empty() && s.panel.order.is_empty());
        assert!(s.panel.selected.is_none() && s.panel.job.is_none());
    }

    #[test]
    fn a_run_fills_rows_and_order_and_a_pick_answers() {
        let ctx = egui::Context::default();
        let mut panel = OptimizerPanel::new(InputsStore::open(None));
        let (_, request) = run_request(&len_settings());
        panel.start(request, &ctx);
        assert!(panel.job.is_some());
        let limit = Instant::now() + Duration::from_secs(10);
        while panel.job.is_some() && Instant::now() < limit {
            panel.poll(&ctx);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(panel.job.is_none(), "the run finished");
        assert_eq!(panel.rows.len(), 6);
        assert_eq!(panel.order.len(), 6);
        assert!(matches!(panel.outcome, Some(Ok(_))));
        panel.source_changed("something else");
        assert!(panel.stale);
        panel.source_changed(RUN_SOURCE);
        assert!(!panel.stale);
        assert_eq!(panel.row_inputs(0).len(), 1);

        panel.select(panel.order[0], &ctx);
        assert!(panel.pick.is_some());
        while panel.picked.is_none() && Instant::now() < limit {
            panel.poll(&ctx);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(matches!(panel.picked, Some(Ok(_))));
        assert!(panel.pick.is_none());
    }

    #[test]
    fn a_refused_run_is_an_outcome_not_a_job() {
        let ctx = egui::Context::default();
        let mut panel = OptimizerPanel::new(InputsStore::open(None));
        let (_, mut request) = run_request(&len_settings());
        request.bars = std::sync::Arc::new(Vec::new());
        panel.start(request, &ctx);
        assert!(panel.job.is_none());
        assert!(matches!(panel.outcome, Some(Err(_))));
    }

    fn one_run(rows: usize) -> Summary {
        Summary {
            rows: (0..rows)
                .map(|index| Row {
                    index,
                    values: Vec::new(),
                    in_sample: Err("x".into()),
                    out_of_sample: None,
                })
                .collect(),
            total: rows,
            runs: rows,
            failed: rows,
            elapsed: Duration::from_millis(5),
            cut_time: None,
            cancelled: false,
        }
    }

    fn with_request() -> OptimizerPanel {
        let mut panel = OptimizerPanel::new(InputsStore::open(None));
        panel.request = Some(Request {
            source: String::new(),
            bars: std::sync::Arc::new(Vec::new()),
            symbol: Default::default(),
            base_inputs: Default::default(),
            properties: Default::default(),
            axes: Vec::new(),
            search: Search::Grid,
            metric: Metric::default(),
            min_trades: 1,
            in_sample: 0,
        });
        panel
    }

    #[test]
    fn a_finished_run_with_rows_is_taken_once() {
        let mut panel = with_request();
        panel.on_done(Ok(one_run(2)));
        assert!(matches!(panel.outcome, Some(Ok(_))));
        assert_eq!(panel.take_finished().map(|(_, s)| s.rows.len()), Some(2));
        assert!(panel.take_finished().is_none());
    }

    #[test]
    fn a_run_without_rows_or_with_an_error_is_not_kept() {
        let mut panel = with_request();
        panel.on_done(Ok(one_run(0)));
        assert!(panel.take_finished().is_none());
        panel.on_done(Err(OptimizeError::NoBars));
        assert!(panel.take_finished().is_none());
        assert!(matches!(panel.outcome, Some(Err(_))));
    }
}
