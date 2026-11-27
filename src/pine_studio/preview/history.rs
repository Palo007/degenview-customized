//! The preview's run history: which finished run may be recorded, the optimizer hand-off and
//! applying a stored run's inputs. See `run_history` and the plan's recording rule.

use super::PreviewState;
use crate::host::pine::chart::FinishedRun;
use crate::model::pine::instance::StoredInput;
use crate::model::pine::script::now_ms;
use crate::pine::compiler::program::InputValue;
use crate::pine::strategy::properties::StrategyProperties;
use crate::pine_studio::inputs::InputEdit;
use crate::pine_studio::properties::{to_properties, to_values};
use crate::pine_studio::run_history::panel::{Apply, HistoryLink};
use crate::pine_studio::run_history::record::{self, RunParts, effective_inputs, properties_map};
use crate::pine_studio::run_history::{Action, Entry, Origin, View};
use eframe::egui;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// The rows of an applied run, and the extra values of one optimizer row.
type AppliedValues = (Vec<(String, StoredInput)>, Vec<(String, StoredInput)>);

/// How often the preview looks at the run on screen for the history.
const CHECK_EVERY: Duration = Duration::from_millis(500);

/// Whether a finished run is the one on screen: the script, the bars, the Properties and the
/// inputs it was run with are the ones now in force.
pub(super) fn is_current(
    run: &FinishedRun,
    applied: Option<&str>,
    fingerprint: u64,
    properties: &StrategyProperties,
    inputs: &HashMap<String, StoredInput>,
) -> bool {
    applied == Some(run.source)
        && run.candles == fingerprint
        && run.strategy == properties
        && run.inputs == inputs
}

impl PreviewState {
    /// The inputs now set, as the chart hands them to a run.
    fn stored_inputs(&self) -> HashMap<String, StoredInput> {
        self.input_values
            .iter()
            .map(|(id, value)| (id.clone(), StoredInput::from(value)))
            .collect()
    }

    /// The backtest on screen as a history entry with its key, only when it is final and its
    /// configuration is the one on screen. None otherwise.
    pub(super) fn history_candidate(&self) -> Option<(String, Entry)> {
        self.script_id.as_ref()?;
        if self.compile_failed || self.loading || self.candles.is_empty() {
            return None;
        }
        let run = self.card.pine_finished()?;
        let report = run.output.strategy.as_ref()?;
        let properties = to_properties(&self.property_values);
        if !is_current(
            &run,
            self.applied_source.as_deref(),
            self.candles_fingerprint,
            &properties,
            &self.stored_inputs(),
        ) {
            return None;
        }
        let parts = RunParts {
            origin: Origin::Preview,
            source_hash: self.history.hash()?.to_owned(),
            symbol: self.market.ticker.clone(),
            data_source: self.market.source,
            timeframe: self.timeframe.label(),
            bars: self.candles.len(),
            first_bar_ms: self.candles.first()?.open_time,
            last_bar_ms: self.candles.last()?.open_time,
            inputs: effective_inputs(&self.input_schema, &self.input_values),
            properties: properties_map(&to_values(&properties)),
            now_ms: now_ms(),
        };
        let entry = record::backtest_entry(parts, report)?;
        Some((entry.key.clone(), entry))
    }

    /// Records the run on screen once it has held still, and an optimizer run that just ended.
    pub(super) fn history_tick(&mut self, ctx: &egui::Context) {
        if let Some((request, summary)) = self.optimizer.take_finished()
            && let Some(store) = self.history.store()
            && let Some(hash) = self.history.hash()
            && let Some(first) = self.candles.first()
            && let Some(last) = self.candles.last()
        {
            let parts = RunParts {
                origin: Origin::Optimizer,
                source_hash: hash.to_owned(),
                symbol: self.market.ticker.clone(),
                data_source: self.market.source,
                timeframe: self.timeframe.label(),
                bars: self.candles.len(),
                first_bar_ms: first.open_time,
                last_bar_ms: last.open_time,
                inputs: effective_inputs(&self.input_schema, &self.input_values),
                properties: properties_map(&to_values(&to_properties(&self.property_values))),
                now_ms: now_ms(),
            };
            if let Some(entry) = record::optimizer_entry(parts, &request, &summary) {
                crate::pine_studio::run_history::panel::lock(&store).add(entry);
                crate::pine_studio::run_history::panel::flush(&store);
            }
        }
        if self.compile_failed {
            self.history.reset_candidate();
        } else if self
            .history_checked_at
            .is_none_or(|at| at.elapsed() >= CHECK_EVERY)
        {
            self.history_checked_at = Some(Instant::now());
            if self
                .card
                .pine_finished()
                .is_some_and(|run| run.output.strategy.is_none())
            {
                self.history.reset_candidate();
            } else {
                let candidate = self.history_candidate();
                self.history.offer(candidate, Instant::now());
            }
        }
        if self.history.is_pending() {
            ctx.request_repaint_after(CHECK_EVERY);
        }
    }

    /// What the assistant needs to read and record runs of this script.
    #[allow(dead_code)] // R5b: consumed by R6/R8 (History view, assistant); remove then
    pub(in crate::pine_studio) fn history_link(&self) -> Option<HistoryLink> {
        self.history.link(
            self.market.source,
            &self.timeframe.label(),
            properties_map(&to_values(&to_properties(&self.property_values))),
        )
    }

    /// What the History view draws.
    pub(in crate::pine_studio) fn history_view(&self) -> View<'_> {
        self.history.view_ref()
    }

    /// Brings the History view up to date; call before [`history_view`](Self::history_view).
    pub(in crate::pine_studio) fn history_refresh(&mut self) {
        self.history.refresh();
    }

    /// Handles a History action; a stored run's inputs go on the chart.
    pub(in crate::pine_studio) fn history_action(&mut self, action: Action) {
        if let Some(apply) = self.history.apply(action) {
            self.apply_history(apply);
        }
    }

    /// Puts a stored run's inputs on the chart, like an Optimizer row. An input the script no
    /// longer has, or whose kind changed, is skipped and counted. Properties never change.
    pub(in crate::pine_studio) fn apply_history(&mut self, apply: Apply) {
        let (rows, extra): AppliedValues = match apply {
            Apply::Inputs(rows) => (
                rows.into_iter().map(|r| (r.id, r.value)).collect(),
                Vec::new(),
            ),
            Apply::Row(rows, values) => {
                (rows.into_iter().map(|r| (r.id, r.value)).collect(), values)
            }
        };
        let mut values = self.input_values.clone();
        let mut skipped = std::collections::HashSet::new();
        for (id, stored) in rows.into_iter().chain(extra) {
            let value = InputValue::from(stored);
            let fits = self.input_schema.inputs.iter().any(|def| {
                def.id == id
                    && std::mem::discriminant(&def.default_value) == std::mem::discriminant(&value)
            });
            if fits {
                crate::pine_studio::inputs::apply_edit(
                    &mut values,
                    &self.input_schema,
                    InputEdit::Set(id, value),
                );
            } else {
                skipped.insert(id);
            }
        }
        self.history.note = (!skipped.is_empty())
            .then(|| format!("{} inputs no longer exist in the script", skipped.len()));
        self.set_input_values(values);
    }
}
