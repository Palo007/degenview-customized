//! The script's text and inputs reaching the chart: the debounced apply, the inputs store, and
//! what the run left (its runtime error, logs and output).

use super::{APPLY_DELAY, PreviewState};
use crate::host::pine::optimize::Request;
use crate::model::pine::script::ScriptType;
use crate::pine::compiler;
use crate::pine::compiler::program::VisualOutput;
use crate::pine::inputs::values::{self, InputEdit, InputValues};
use crate::pine::syntax::token::{DiagnosticSeverity, Limits};
use crate::pine_studio::optimizer;
use crate::pine_studio::workspace::PreviewInput;
use crate::store::scripts::registry::LibraryRegistry;
use crate::ui::PREVIEW_INSTANCE;
use crate::ui::theme;
use eframe::egui;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

impl PreviewState {
    pub(super) fn source_changed(&mut self, input: &PreviewInput) {
        self.script_type = Some(input.script_type);
        self.script_title = Some(input.name.clone());
        if self.latest_source.as_deref() == Some(input.source.as_str()) {
            return;
        }
        let first = self.latest_source.is_none();
        self.latest_source = Some(input.source.clone());
        self.changed_at = Some(if first {
            // The first source after opening a script applies at once.
            Instant::now() - APPLY_DELAY
        } else {
            Instant::now()
        });
    }

    /// Applies the latest source once typing pauses. Source that doesn't compile leaves the last
    /// working output on screen and shows the stale banner.
    pub(super) fn maybe_apply(&mut self, input: &PreviewInput) {
        let Some(at) = self.changed_at else {
            return;
        };
        // The diagnostics below decide whether the source may run; wait until they describe it.
        if at.elapsed() < APPLY_DELAY || input.compile_pending {
            return;
        }
        self.changed_at = None;
        if input.script_type == ScriptType::Library {
            self.card.set_pine_source(None);
            self.applied_source = None;
            return;
        }
        let has_errors = input
            .diagnostics
            .iter()
            .any(|d| d.severity == DiagnosticSeverity::Error);
        if has_errors {
            self.compile_failed = true;
            self.stale = self.applied_source.is_some();
            return;
        }
        self.compile_failed = false;
        self.stale = false;
        if self.applied_source.as_deref() != Some(input.source.as_str()) {
            // The script's declared inputs, with the user's overrides kept where they still fit.
            let program = compiler::compile(&input.source, Limits::default(), &LibraryRegistry);
            self.input_values = values::prune_values(&self.input_values, &program.input_schema);
            self.input_schema = program.input_schema;
            self.optimizer.prune(&self.input_schema);
            self.optimizer.source_changed(&input.source);
            self.history.source_changed(&input.source);
            self.card.set_pine_inputs(self.input_values.clone());
            self.card.set_pine_source(Some(input.source.clone()));
            self.applied_source = Some(input.source.clone());
        }
    }

    /// Applies a card's change: a value equal to the default is no override at all.
    pub(in crate::pine_studio) fn apply_input_edit(&mut self, edit: InputEdit) {
        values::apply_edit(&mut self.input_values, &self.input_schema, edit);
        self.card.set_pine_inputs(self.input_values.clone());
        self.inputs_dirty_at = Some(Instant::now());
    }

    /// Replaces the script's input values (the Optimizer's "Apply these inputs"): the chart
    /// reruns and they are saved like an edit of the Inputs form.
    pub(in crate::pine_studio) fn set_input_values(&mut self, values: InputValues) {
        let values = values::prune_values(&values, &self.input_schema);
        if values == self.input_values {
            return;
        }
        self.input_values = values;
        self.card.set_pine_inputs(self.input_values.clone());
        self.inputs_dirty_at = Some(Instant::now());
    }

    /// What the Optimizer view draws now, with why it cannot run yet when it cannot.
    pub(in crate::pine_studio) fn optimizer_view(&self) -> optimizer::View<'_> {
        let can_run = if self.candles.is_empty() {
            Err("The preview has no bars yet")
        } else if self.applied_source.is_none() {
            Err("The script is not a strategy")
        } else {
            Ok(())
        };
        self.optimizer.view(&self.input_schema, can_run)
    }

    /// Runs the optimizer on the preview's bars and the script now on the chart. A refusal
    /// shows as the panel's outcome.
    pub(in crate::pine_studio) fn start_optimizer(&mut self, ctx: &egui::Context) {
        let Some(source) = self.applied_source.clone() else {
            return;
        };
        let Some(feed) = self.debug_feed(crate::clock::now_ms(), theme::is_light()) else {
            return;
        };
        let parts = optimizer::request_parts(&self.input_schema, &self.optimizer.values);
        let (axes, search, metric, min_trades, in_sample) = match parts {
            Ok(parts) => parts,
            Err(e) => {
                self.optimizer.outcome = Some(Err(e.to_string()));
                return;
            }
        };
        let request = Request {
            source,
            bars: Arc::new(feed.bars),
            symbol: feed.symbol,
            base_inputs: feed.inputs,
            properties: self.strategy_properties(),
            axes,
            search,
            metric,
            min_trades,
            in_sample,
        };
        self.optimizer.start(request, ctx);
    }

    /// New Optimizer settings from the form.
    pub(in crate::pine_studio) fn set_optimizer_values(&mut self, values: InputValues) {
        self.optimizer.set_values(values);
    }

    /// Stops a running Optimizer job.
    pub(in crate::pine_studio) fn cancel_optimizer(&self) {
        self.optimizer.cancel();
    }

    /// Selects an Optimizer row and runs its inputs over all bars.
    pub(in crate::pine_studio) fn select_optimizer_row(&mut self, pos: usize, ctx: &egui::Context) {
        self.optimizer.select(pos, ctx);
    }

    /// Puts an Optimizer row's inputs on the chart.
    pub(in crate::pine_studio) fn apply_optimizer_row(&mut self, pos: usize) {
        let mut values = self.input_values.clone();
        for (id, value) in self.optimizer.row_inputs(pos) {
            values::apply_edit(&mut values, &self.input_schema, InputEdit::Set(id, value));
        }
        self.set_input_values(values);
    }

    /// Brings the Swift app's saved preview inputs across (script id → values); a script that
    /// already has values here keeps them.
    pub(in crate::pine_studio) fn import_inputs(&mut self, imported: HashMap<String, InputValues>) {
        self.inputs_store.import_missing(imported);
    }

    /// Replaces the script's Properties overrides (the Properties form's values): the chart reruns
    /// with them and they are saved after a pause.
    pub(in crate::pine_studio) fn set_property_values(&mut self, values: InputValues) {
        if values == self.property_values {
            return;
        }
        self.card
            .set_pine_strategy(crate::pine_studio::properties::to_properties(&values));
        self.property_values = values;
        self.properties_dirty_at = Some(Instant::now());
    }

    /// Sets the Bars Property to `bars`, as the bar's history menu picks it. The other Properties,
    /// the From date among them, stay as they are.
    pub(in crate::pine_studio) fn set_bars(&mut self, bars: usize) {
        let values = crate::pine_studio::properties::with_bars(&self.property_values, bars);
        self.set_property_values(values);
    }

    /// The Properties overrides now in force, as the backtest tool's defaults.
    pub(in crate::pine_studio) fn strategy_properties(
        &self,
    ) -> crate::pine::strategy::properties::StrategyProperties {
        crate::pine_studio::properties::to_properties(&self.property_values)
    }

    pub(super) fn flush_properties(&mut self) {
        if self.properties_dirty_at.take().is_some()
            && let Some(id) = self.script_id.clone()
        {
            self.properties_store.set_inputs(&id, &self.property_values);
        }
    }

    pub(super) fn flush_inputs(&mut self) {
        if self.inputs_dirty_at.take().is_some()
            && let Some(id) = self.script_id.clone()
        {
            self.inputs_store.set_inputs(&id, &self.input_values);
        }
    }

    /// The runtime failure of the script on the chart, if its last run stopped early.
    pub(in crate::pine_studio) fn runtime_error(
        &self,
    ) -> Option<&crate::pine::syntax::token::Diagnostic> {
        self.card.pine_error()
    }

    /// The chart's runtime failure, if its run was of `source`. A run of older text has offsets
    /// that mean nothing in the text now in the editor, so it is not reported against it.
    pub(in crate::pine_studio) fn runtime_error_for(
        &self,
        source: &str,
    ) -> Option<&crate::pine::syntax::token::Diagnostic> {
        if self.applied_source.as_deref() == Some(source) {
            self.runtime_error()
        } else {
            None
        }
    }

    /// The messages the preview's script wrote with `log.*()` in its current run.
    pub(in crate::pine_studio) fn logs(&self) -> Option<crate::host::pine::chart::PineLogs<'_>> {
        self.card.pine_logs(PREVIEW_INSTANCE)
    }

    pub(in crate::pine_studio) fn clear_logs(&mut self) {
        self.card.clear_pine_logs(PREVIEW_INSTANCE);
    }

    pub(in crate::pine_studio) fn logging(&self) -> bool {
        self.card.pine_logging(PREVIEW_INSTANCE)
    }

    pub(in crate::pine_studio) fn set_logging(&mut self, enabled: bool) {
        self.card.set_pine_logging(PREVIEW_INSTANCE, enabled);
    }

    /// Scrolls the preview chart to the bar holding `time_ms`.
    pub(in crate::pine_studio) fn scroll_to_time(&mut self, time_ms: i64) -> crate::ui::Scrolled {
        self.card.scroll_to_time(time_ms, &self.candles)
    }

    /// Scrolls the preview chart to centre the bars from `start_ms` to `end_ms` (0: the newest).
    pub(in crate::pine_studio) fn scroll_to_span(
        &mut self,
        start_ms: i64,
        end_ms: i64,
    ) -> crate::ui::Scrolled {
        self.trade_focus = Some((start_ms, end_ms));
        self.card.scroll_to_span(start_ms, end_ms, &self.candles)
    }

    /// Turns the trades on the chart on or off, and keeps the choice.
    pub(in crate::pine_studio) fn set_trades_on_chart(&mut self, on: bool) {
        if self.trades_on_chart != on {
            self.trades_on_chart = on;
            self.save(super::TRADES_KEY, &on);
        }
    }

    /// The last run's output, for the Report tab.
    pub(in crate::pine_studio) fn visual(&self) -> Option<&VisualOutput> {
        self.card.pine_visual()
    }
}
