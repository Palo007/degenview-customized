//! Pine scripts and built-in indicators on a chart: the views the app and MCP take, and applying, changing and removing them.

pub(in crate::workspace) mod input_pick;
pub(in crate::workspace) mod logs;
mod scripts;
mod selection;
pub mod setup;
mod volume;

use super::ChartWorkspace;
use super::chart::Chart;
use super::undo::Snapshot;
use crate::host::pine::subscription::{ChartFeed, ChartRun};
use crate::model::alert::pine::ChartKey;
use crate::model::overlay::OverlayCommand;
use crate::model::pine::bundled::{self, BundledIndicator};
use crate::model::pine::command::{NewScript, ScriptChange, ScriptCommand};
use crate::model::{BuiltIn, EMA_PERIODS, IndicatorConfig};
use crate::ui::chart::indicator_strip::Kind;
use crate::ui::chart::settings::ChartSettingsState;
use crate::ui::pine::settings_popover::{self, PineSettingsPopover};
use crate::ui::{self};
use crate::workspace::pine::setup::AddOutcome;
use degenview_market_core::{InstrumentId, Timeframe};
use eframe::egui;

/// The focused chart's identity, read by the Pine integration (alert subscription + tick loop).
pub struct PineChartTarget {
    pub on: ChartKey,
    pub instrument: InstrumentId,
    pub timeframe: Timeframe,
    pub instances: Vec<crate::model::pine::instance::PineInstance>,
}

/// What a chart's run of one applied Pine script produced for the script, inputs and bars the chart
/// has now. A script runs only while its chart is drawn, so a chart nobody has looked at since one
/// of those changed has none.
#[derive(Clone, Debug)]
pub struct PineRunView {
    /// The last run's failure; the chart keeps showing the previous good output meanwhile.
    pub error: Option<crate::pine::syntax::token::Diagnostic>,
    pub bar_count: usize,
    pub is_strategy: bool,
    /// The backtest report, only when it was asked for (it can be large).
    pub strategy: Option<crate::pine::strategy::StrategyReport>,
}

/// One Pine script applied to a chart, with the context it runs in.
#[derive(Clone, Debug)]
pub struct PineInstanceView {
    pub chart_id: u64,
    pub instrument: InstrumentId,
    pub timeframe: Timeframe,
    pub instance: crate::model::pine::instance::PineInstance,
    pub run: Option<PineRunView>,
    /// What the script lets the user restyle, whatever bars it last ran over; `None` until it has
    /// run.
    pub style_rows: Option<Vec<crate::pine::outputs::style_overrides::StyleRow>>,
}

/// What [`ChartWorkspace::remove_indicator`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemoveOutcome {
    Removed,
    /// It was not on the chart, so nothing changed.
    NotApplied,
}

/// What [`ChartWorkspace::apply_indicator`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndicatorOutcome {
    Added,
    /// Already applied; it was shown again or its EMA period changed.
    Updated,
    AlreadyApplied,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndicatorError {
    NoSuchChart,
    /// Any indicator on a chart that takes none (prediction markets, CoinMarketCap).
    UnsupportedOnLineChart,
    /// A period for an indicator that has none (only EMA takes one).
    NoParameters,
    /// An EMA period outside `EMA_PERIODS`.
    InvalidEmaPeriod,
}

/// One script's plotted series on a chart, for the analysis tools: each plot as `(title, value per
/// bar the script ran over)`.
#[derive(Clone, Debug)]
pub struct ScriptPlots {
    pub name: String,
    /// The script draws in a pane of its own, not over the price.
    pub own_pane: bool,
    /// Bars the script ran over; its plots hold this many values.
    pub bar_count: usize,
    /// Why there are no plots: the script has not run, or its last run failed.
    pub error: Option<String>,
    pub plots: Vec<(String, Vec<Option<f64>>)>,
}

impl ChartWorkspace {
    /// The Pine scripts applied to a chart (or just `only` instance), with each one's latest run.
    /// `None` when the chart does not exist. Cloning the strategy report is opt-in.
    pub fn pine_instance_views(
        &self,
        chart_id: u64,
        only: Option<u64>,
        with_report: bool,
    ) -> Option<Vec<PineInstanceView>> {
        let chart = self.charts.iter().find(|chart| chart.id == chart_id)?;
        let instrument = InstrumentId::new(chart.source, &chart.symbol);
        Some(
            chart
                .chart
                .pine_instances()
                .iter()
                .filter(|instance| only.is_none_or(|id| instance.id == id))
                .map(|instance| PineInstanceView {
                    chart_id,
                    instrument: instrument.clone(),
                    timeframe: self.timeframe,
                    instance: instance.clone(),
                    run: chart
                        .chart
                        .current_pine_status(
                            instance,
                            &chart.symbol,
                            chart.source,
                            self.timeframe,
                            &chart.candles,
                        )
                        .map(|status| PineRunView {
                            error: status.error.cloned(),
                            bar_count: status.output.bar_count,
                            is_strategy: status.output.strategy.is_some(),
                            strategy: if with_report {
                                status.output.strategy.clone()
                            } else {
                                None
                            },
                        }),
                    style_rows: chart.chart.pine_style_rows(instance.id),
                })
                .collect(),
        )
    }

    /// The plots of the scripts drawn on a market chart (hidden scripts do not run, so they are
    /// left out). `None` for an unknown chart or a portfolio card.
    pub fn script_plots(&self, chart_id: u64) -> Option<Vec<ScriptPlots>> {
        let chart = self
            .charts
            .iter()
            .find(|chart| chart.id == chart_id && chart.is_market())?;
        Some(
            chart
                .chart
                .pine_instances()
                .iter()
                .filter(|instance| instance.visible)
                .map(|instance| {
                    let mut plots = ScriptPlots {
                        name: instance.name.clone(),
                        own_pane: false,
                        bar_count: 0,
                        error: None,
                        plots: Vec::new(),
                    };
                    match chart.chart.pine_status(instance.id) {
                        None => plots.error = Some("The script has not run yet".to_owned()),
                        Some(status) if status.error.is_some() => {
                            plots.error = status.error.map(|error| error.message.clone());
                        }
                        Some(status) => {
                            let output = status.output;
                            plots.bar_count = output.bar_count;
                            plots.own_pane = !output.overlay
                                && output.plots.iter().any(|plot| !plot.force_overlay);
                            plots.plots = output
                                .plots
                                .iter()
                                .map(|plot| {
                                    let title = plot
                                        .title
                                        .clone()
                                        .filter(|title| !title.trim().is_empty())
                                        .unwrap_or_else(|| format!("plot {}", plot.id));
                                    (title, plot.values.clone())
                                })
                                .collect();
                        }
                    }
                    plots
                })
                .collect(),
        )
    }

    /// Applies a built-in indicator to a chart, as the chart's indicator menu does: it is drawn
    /// (shown again if its eye was off), and an EMA takes `ema_period`. Each indicator exists
    /// once per chart, so applying one again only updates it. Returns the chart's resulting
    /// configuration.
    pub fn apply_indicator(
        &mut self,
        chart_id: u64,
        kind: BuiltIn,
        ema_period: Option<usize>,
    ) -> Result<(IndicatorOutcome, IndicatorConfig), IndicatorError> {
        let saved_volume = self.saved_volume_default();
        let chart = self
            .charts
            .iter_mut()
            .find(|chart| chart.id == chart_id)
            .ok_or(IndicatorError::NoSuchChart)?;
        if !chart.takes_indicators() {
            return Err(IndicatorError::UnsupportedOnLineChart);
        }
        if let Some(period) = ema_period {
            if kind != BuiltIn::Ema {
                return Err(IndicatorError::NoParameters);
            }
            if !EMA_PERIODS.contains(&period) {
                return Err(IndicatorError::InvalidEmaPeriod);
            }
        }
        let before = chart.indicators;
        kind.set_applied(&mut chart.indicators, true);
        if kind == BuiltIn::Volume
            && !kind.applied(&before)
            && let Some(saved) = saved_volume
        {
            chart.indicators.volume = saved;
        }
        if let Some(period) = ema_period {
            chart.indicators.ema_period = period;
        }
        let outcome = if !kind.applied(&before) {
            IndicatorOutcome::Added
        } else if chart.indicators != before {
            IndicatorOutcome::Updated
        } else {
            IndicatorOutcome::AlreadyApplied
        };
        Ok((outcome, chart.indicators))
    }

    /// Takes a built-in indicator off a chart (its chip's close button). A hidden indicator
    /// counts as applied. Returns the chart's resulting configuration.
    pub fn remove_indicator(
        &mut self,
        chart_id: u64,
        kind: BuiltIn,
    ) -> Result<(RemoveOutcome, IndicatorConfig), IndicatorError> {
        let chart = self
            .charts
            .iter_mut()
            .find(|chart| chart.id == chart_id)
            .ok_or(IndicatorError::NoSuchChart)?;
        if !kind.applied(&chart.indicators) {
            return Ok((RemoveOutcome::NotApplied, chart.indicators));
        }
        kind.set_applied(&mut chart.indicators, false);
        Ok((RemoveOutcome::Removed, chart.indicators))
    }

    /// Applies a bundled indicator the way a built-in one is applied: once per chart, shown again
    /// if its eye was off. An undoable step.
    pub fn apply_bundled_indicator(
        &mut self,
        chart_id: u64,
        indicator: &'static BundledIndicator,
    ) -> Result<IndicatorOutcome, IndicatorError> {
        let chart = self
            .charts
            .iter()
            .find(|chart| chart.id == chart_id)
            .ok_or(IndicatorError::NoSuchChart)?;
        if !chart.takes_indicators() {
            return Err(IndicatorError::UnsupportedOnLineChart);
        }
        let script_id = bundled::script_id(indicator);
        // The picker may have added it more than once: it is on the chart when any copy is drawn.
        let copies: Vec<(u64, bool)> = chart
            .chart
            .pine_instances()
            .iter()
            .filter(|instance| instance.script_id.as_deref() == Some(script_id.as_str()))
            .map(|instance| (instance.id, instance.visible))
            .collect();
        if copies.iter().any(|(_, visible)| *visible) {
            return Ok(IndicatorOutcome::AlreadyApplied);
        }
        match copies.first() {
            Some((instance, _)) => {
                self.edit_script(chart_id, &ScriptCommand::show(*instance, true));
                Ok(IndicatorOutcome::Updated)
            }
            None => self
                .insert_script(chart_id, bundled_script(indicator))
                .map(|_| IndicatorOutcome::Added)
                .ok_or(IndicatorError::NoSuchChart),
        }
    }

    /// Takes an applied script off a chart (its saved source and alerts are left alone). Undo
    /// brings it back. Returns whether the instance existed.
    pub fn remove_pine_instance_from(&mut self, chart_id: u64, instance_id: u64) -> bool {
        let Some(chart) = self.charts.iter_mut().find(|chart| chart.id == chart_id) else {
            return false;
        };
        let Some(pane) = chart
            .chart
            .pine_instances()
            .iter()
            .find(|instance| instance.id == instance_id)
            .map(|instance| instance.pane_ref())
        else {
            return false;
        };
        // The drawings in the instance's pane go with it, in the same undo step.
        let scripts = Snapshot::scripts_of(chart);
        let removed = if chart.names_pane(&pane) {
            chart.take_pane_drawings(&pane)
        } else {
            Vec::new()
        };
        chart.chart.remove_pine_instance(instance_id);
        let gone: Vec<u64> = removed
            .iter()
            .map(|(_, _, drawing)| drawing.stored_id())
            .collect();
        let before = if removed.is_empty() {
            scripts
        } else {
            Snapshot::All(vec![
                scripts,
                Snapshot::PaneDrawings {
                    removed,
                    put_back: true,
                },
            ])
        };
        self.history.record(chart_id, before);
        if !gone.is_empty() {
            for id in gone {
                self.tools.deselect(id);
            }
            self.layout.drawings_edited();
        }
        true
    }

    /// Takes every copy of a bundled indicator off a chart, as one undo step. A hidden copy
    /// counts as on the chart.
    pub fn remove_bundled_indicator(
        &mut self,
        chart_id: u64,
        indicator: &'static BundledIndicator,
    ) -> Result<RemoveOutcome, IndicatorError> {
        let chart = self
            .charts
            .iter()
            .find(|chart| chart.id == chart_id)
            .ok_or(IndicatorError::NoSuchChart)?;
        let script_id = bundled::script_id(indicator);
        let copies: Vec<u64> = chart
            .chart
            .pine_instances()
            .iter()
            .filter(|instance| instance.script_id.as_deref() == Some(script_id.as_str()))
            .map(|instance| instance.id)
            .collect();
        if copies.is_empty() {
            return Ok(RemoveOutcome::NotApplied);
        }
        let before = Snapshot::scripts_of(chart);
        self.history.record(chart_id, before);
        if let Some(chart) = self.charts.iter_mut().find(|chart| chart.id == chart_id) {
            for instance in copies {
                chart.chart.remove_pine_instance(instance);
            }
        }
        Ok(RemoveOutcome::Removed)
    }

    /// The chart the indicator picker adds to: the focused market chart, with what is already on
    /// it. `None` when the focused chart is a portfolio card.
    pub fn indicator_target(&self) -> Option<ui::chart::indicator_picker::Target> {
        let id = self.resolved_focused_id()?;
        let chart = self
            .charts
            .iter()
            .find(|chart| chart.id == id && chart.is_market())?;
        Some(ui::chart::indicator_picker::Target {
            config: chart.indicators,
            source: chart.source,
            on_chart: chart
                .chart
                .pine_instances()
                .iter()
                .filter_map(|instance| instance.script_id.clone())
                .collect(),
        })
    }

    /// Does what a chart's indicator chips, menus or the indicator picker asked for on
    /// `chart_id`: every action there is, so none can be dropped on the way. Returns whether the
    /// chart's indicators or scripts were added, taken off or changed, or points are being asked.
    pub fn apply_indicator_action(
        &mut self,
        chart_id: u64,
        action: &ui::chart::indicator_strip::Action,
    ) -> bool {
        use ui::chart::indicator_strip::{Action, Kind};
        let saved_volume = self.saved_volume_default();
        // A chart that takes no indicators (a prediction market, a gauge) can still be told to
        // take one off, to clear what an older layout left on it; adding is refused.
        let takes_indicators = self
            .charts
            .iter()
            .find(|chart| chart.id == chart_id)
            .is_some_and(Chart::takes_indicators);
        match action {
            Action::Add(kind) => {
                if !takes_indicators {
                    return false;
                }
                self.remember_built_ins(chart_id);
                if let Some(chart) = self.charts.iter_mut().find(|chart| chart.id == chart_id) {
                    let was_applied = kind.applied(&chart.indicators);
                    kind.set_applied(&mut chart.indicators, true);
                    if *kind == BuiltIn::Volume
                        && !was_applied
                        && let Some(saved) = saved_volume
                    {
                        chart.indicators.volume = saved;
                    }
                }
                true
            }
            Action::Remove(kind) => {
                if !self.charts.iter().any(|chart| chart.id == chart_id) {
                    return false;
                }
                self.remember_built_ins(chart_id);
                if let Some(chart) = self.charts.iter_mut().find(|chart| chart.id == chart_id) {
                    kind.set_applied(&mut chart.indicators, false);
                }
                true
            }
            Action::AddScript(_) | Action::AddBundled(_) if !takes_indicators => false,
            Action::AddScript(script) => {
                let script = NewScript::new(Some(script.id.clone()), &script.name, &script.source);
                self.add_script(chart_id, script) != AddOutcome::Refused
            }
            Action::AddBundled(indicator) => {
                self.add_script(chart_id, bundled_script(indicator)) != AddOutcome::Refused
            }
            Action::RemoveScript(id) => {
                self.cancel_pending_script(chart_id, *id)
                    || self.remove_pine_instance_from(chart_id, *id)
            }
            Action::ConfigureVolume => {
                self.toggle_volume_dialog(chart_id);
                true
            }
            Action::ResetPoints(id) => {
                self.reset_points(chart_id, *id);
                true
            }
            // A handle of the script was dragged on the chart: one undo step, none if unchanged.
            Action::SetScriptInputs(id, inputs) => self
                .edit_script(
                    chart_id,
                    &ScriptCommand::Change(
                        *id,
                        ScriptChange {
                            inputs: Some(inputs.clone()),
                            ..ScriptChange::default()
                        },
                    ),
                )
                .unwrap_or(false),
            Action::ToggleVisible(Kind::Script(id)) => {
                self.toggle_script(chart_id, *id);
                true
            }
            Action::ToggleVisible(Kind::Overlay(id)) => {
                let visible = self
                    .charts
                    .iter()
                    .find(|chart| chart.id == chart_id)
                    .and_then(|chart| chart.overlays.get(*id))
                    .map(|overlay| overlay.visible);
                match visible {
                    Some(visible) => {
                        self.apply_overlay_command(
                            chart_id,
                            OverlayCommand::SetVisible(*id, !visible),
                        );
                        true
                    }
                    None => false,
                }
            }
            Action::ToggleVisible(Kind::BuiltIn(kind)) => {
                let chart = self.charts.iter_mut().find(|chart| chart.id == chart_id);
                chart
                    .map(|chart| kind.toggle_visible(&mut chart.indicators))
                    .is_some()
            }
            Action::EmaPeriod(period) => {
                let chart = self.charts.iter_mut().find(|chart| chart.id == chart_id);
                chart
                    .map(|chart| chart.indicators.ema_period = *period)
                    .is_some()
            }
            Action::OpenIndicatorSettings => {
                self.settings_state = ChartSettingsState::default();
                self.settings_chart = Some(chart_id);
                false
            }
            Action::ConfigureScript(id, anchor) => {
                self.toggle_script_popover(chart_id, *id, *anchor);
                false
            }
            Action::OpenPineLogs(id) => {
                self.open_pine_logs(chart_id, Some(*id));
                false
            }
            Action::Select(kind) => {
                self.select_indicator(chart_id, *kind);
                false
            }
            Action::ConfigureOverlay(id, anchor) => {
                self.toggle_overlay_popover(chart_id, *id, *anchor);
                false
            }
            Action::Overlay(command) => {
                self.apply_overlay_command(chart_id, *command);
                true
            }
        }
    }

    /// The focused chart's identity for the Pine integration (alert subscription creation).
    pub fn focused_pine_target(&self) -> Option<PineChartTarget> {
        let id = self.resolved_focused_id()?;
        let chart = self.charts.iter().find(|chart| chart.id == id)?;
        Some(PineChartTarget {
            on: self.chart_key(chart.id),
            instrument: InstrumentId::new(chart.source, &chart.symbol),
            timeframe: self.timeframe,
            instances: chart.chart.pine_instances().to_vec(),
        })
    }

    fn chart_key(&self, chart_id: u64) -> ChartKey {
        ChartKey {
            workspace_id: self.id(),
            chart_id,
        }
    }

    /// Each chart's `(key, symbol_key, timeframe)`, so script alerts can say whether their
    /// chart is open and still on their market.
    pub fn pine_datasets(&self) -> Vec<(ChartKey, String, String)> {
        self.charts
            .iter()
            .filter(|chart| chart.is_market())
            .map(|chart| {
                (
                    self.chart_key(chart.id),
                    InstrumentId::new(chart.source, &chart.symbol).key(),
                    self.timeframe.interval().to_owned(),
                )
            })
            .collect()
    }

    /// Every chart's `(symbol_key, candles)`, so the Pine subscription tick loop fires on any open
    /// chart, not just the focused one.
    pub fn charts_candles(&self) -> Vec<ChartFeed> {
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_millis() as i64);
        self.charts
            .iter()
            .filter(|chart| chart.is_market())
            .map(|chart| {
                let (bars, run) = ChartRun::feed(
                    chart.chart.construction(chart.source),
                    &chart.candles,
                    self.timeframe,
                    now_ms,
                );
                ChartFeed {
                    on: self.chart_key(chart.id),
                    symbol_key: InstrumentId::new(chart.source, &chart.symbol).key(),
                    timeframe: self.timeframe.interval().to_owned(),
                    bars,
                    run,
                    instances: chart.chart.pine_instances().to_vec(),
                }
            })
            .collect()
    }

    /// What the user saved as `script_id`'s default, when they did.
    pub(super) fn saved_default(
        &self,
        script_id: Option<&str>,
    ) -> Option<crate::model::pine::defaults::ScriptDefault> {
        let script_id = script_id?;
        let store = self.store.lock().ok()?;
        store.pine_defaults_cached().get(script_id).cloned()
    }

    /// Puts away the script popover and Volume's dialog, keeping nothing either previewed.
    pub(super) fn cancel_script_dialog(&mut self) {
        self.cancel_volume_dialog();
        self.close_script_popover();
    }

    /// Puts the script popover away and the chart back as the script was when it opened: its edits
    /// are previewed live, so closing without OK must undo them.
    pub(in crate::workspace) fn close_script_popover(&mut self) {
        let Some(popover) = self.script_popover.take() else {
            return;
        };
        if let Some(chart) = self
            .charts
            .iter_mut()
            .find(|chart| chart.id == popover.chart_id())
        {
            Self::restore_script(chart, popover.original());
        }
    }

    /// Puts back the settings the popover may have previewed.
    fn restore_script(chart: &mut Chart, original: &crate::model::pine::instance::PineInstance) {
        chart
            .chart
            .set_pine_instance_inputs(original.id, &original.input_values());
        chart
            .chart
            .set_pine_instance_style(original.id, original.style_overrides.clone());
        chart
            .chart
            .set_pine_instance_visibility(original.id, original.visibility);
    }

    /// Opens an applied script's Inputs and Style popover beside `anchor`, or puts it away when it
    /// is already up for that script.
    pub(super) fn toggle_script_popover(
        &mut self,
        chart_id: u64,
        instance_id: u64,
        anchor: egui::Rect,
    ) {
        if self
            .script_popover
            .as_ref()
            .is_some_and(|popover| popover.is_for(chart_id, instance_id))
        {
            self.close_script_popover();
            return;
        }
        self.close_script_popover();
        self.script_popover = self
            .charts
            .iter()
            .find(|chart| chart.id == chart_id)
            .and_then(|chart| {
                let instance = chart
                    .chart
                    .pine_instances()
                    .iter()
                    .find(|instance| instance.id == instance_id)?;
                Some(PineSettingsPopover::open(
                    chart_id,
                    instance,
                    chart.chart.pine_style_rows(instance_id).unwrap_or_default(),
                    anchor,
                ))
            });
        let saved = self
            .script_popover
            .as_ref()
            .and_then(|popover| self.saved_default(popover.script_id()));
        if let Some(popover) = self.script_popover.as_mut() {
            popover.set_saved_default(saved);
        }
        if self.script_popover.is_some() {
            self.select_indicator(chart_id, Kind::Script(instance_id));
        }
    }

    /// Draws the script popover, if one is up, and applies what it returns.
    pub(super) fn show_script_popover(&mut self, ctx: &egui::Context) {
        // The Confirm Inputs sheet takes over: the same inputs are never edited in two places.
        if self.script_setups.dialog_open() {
            self.close_script_popover();
        }
        let Some(mut popover) = self.script_popover.take() else {
            ui::chart::indicator_strip::set_open_script_popover(ctx, None);
            return;
        };
        let (chart_id, instance_id) = (popover.chart_id(), popover.instance_id());
        let applied = self
            .charts
            .iter()
            .find(|chart| chart.id == chart_id)
            .and_then(|chart| {
                chart
                    .chart
                    .pine_instances()
                    .iter()
                    .find(|instance| instance.id == instance_id)
            });
        let Some(applied) = applied else {
            // The script is gone: nothing to put back.
            ui::chart::indicator_strip::set_open_script_popover(ctx, None);
            return;
        };
        popover.follow(applied);
        let outcome = popover.show(ctx);
        self.script_popover_outcome(popover, outcome, ctx);
    }

    /// Does what the script popover asked for after a frame.
    fn script_popover_outcome(
        &mut self,
        mut popover: PineSettingsPopover,
        outcome: settings_popover::Outcome,
        ctx: &egui::Context,
    ) {
        let (chart_id, instance_id) = (popover.chart_id(), popover.instance_id());
        match outcome {
            settings_popover::Outcome::Open => {
                ui::chart::indicator_strip::set_open_script_popover(
                    ctx,
                    Some((chart_id, instance_id)),
                );
                self.script_popover = Some(popover);
            }
            settings_popover::Outcome::Preview(preview) => {
                ui::chart::indicator_strip::set_open_script_popover(
                    ctx,
                    Some((chart_id, instance_id)),
                );
                if let Some(chart) = self.charts.iter_mut().find(|chart| chart.id == chart_id) {
                    if let Some(inputs) = preview.inputs {
                        chart.chart.set_pine_instance_inputs(instance_id, &inputs);
                    }
                    if let Some(style) = preview.style {
                        chart.chart.set_pine_instance_style(instance_id, style);
                    }
                    if let Some(visibility) = preview.visibility {
                        chart
                            .chart
                            .set_pine_instance_visibility(instance_id, visibility);
                    }
                }
                self.script_popover = Some(popover);
            }
            settings_popover::Outcome::Cancel => {
                ui::chart::indicator_strip::set_open_script_popover(ctx, None);
                if let Some(chart) = self.charts.iter_mut().find(|chart| chart.id == chart_id) {
                    Self::restore_script(chart, popover.original());
                }
            }
            settings_popover::Outcome::Defaults(request) => {
                ui::chart::indicator_strip::set_open_script_popover(
                    ctx,
                    Some((chart_id, instance_id)),
                );
                if let Some(script_id) = popover.script_id().map(str::to_owned)
                    && let Ok(store) = self.store.lock()
                {
                    // A failed write leaves the menu showing what is really saved.
                    let _ = match request {
                        settings_popover::DefaultsRequest::Save(default) => {
                            store.save_pine_default(&script_id, default)
                        }
                        settings_popover::DefaultsRequest::Remove => {
                            store.remove_pine_default(&script_id)
                        }
                    };
                    popover.set_saved_default(store.pine_defaults().get(&script_id).cloned());
                }
                self.script_popover = Some(popover);
            }
            settings_popover::Outcome::Apply {
                inputs,
                style,
                visibility,
            } => {
                ui::chart::indicator_strip::set_open_script_popover(ctx, None);
                let original = popover.original();
                let changed = inputs.is_some() || style.is_some() || visibility.is_some();
                let Some(chart) = self.charts.iter_mut().find(|chart| chart.id == chart_id) else {
                    return;
                };
                // The chart already shows the draft (it was previewed), so the undo step is
                // filed by hand: it goes back to the chart as it is now, but with this script's
                // settings as they were. Other edits made meanwhile are not part of it.
                let mut before = Snapshot::scripts_of(chart);
                if let Snapshot::Scripts(scripts) = &mut before
                    && let Some(script) = scripts.iter_mut().find(|s| s.id == instance_id)
                {
                    script.set_input_values(&original.input_values());
                    script.style_overrides = original.style_overrides.clone();
                    script.visibility = original.visibility;
                }
                chart.chart.set_pine_instance_inputs(
                    instance_id,
                    &inputs.unwrap_or_else(|| original.input_values()),
                );
                chart.chart.set_pine_instance_style(
                    instance_id,
                    style.unwrap_or_else(|| original.style_overrides.clone()),
                );
                chart.chart.set_pine_instance_visibility(
                    instance_id,
                    visibility.unwrap_or(original.visibility),
                );
                if changed {
                    self.history.record(chart_id, before);
                }
            }
        }
    }
}

/// A bundled indicator as a script to put on a chart.
fn bundled_script(indicator: &BundledIndicator) -> NewScript {
    NewScript::new(
        Some(bundled::script_id(indicator)),
        indicator.name.text(),
        indicator.source,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::test_support::empty_workspace;
    use degenview_market_core::DataSource;
    use std::collections::HashMap;

    #[test]
    fn agent_script_changes_are_undoable_and_only_real_changes_take_a_step() {
        use crate::pine::compiler::program::InputValue;
        let ctx = egui::Context::default();
        let mut workspace = empty_workspace(7);
        let btc = InstrumentId::new(DataSource::Binance, "BTCUSDT");
        let chart_id = workspace.add_chart_for(&btc, &ctx).chart_id;
        let base = workspace.history.steps();

        let inputs = HashMap::from([("len".to_owned(), InputValue::Int(50))]);
        let script = NewScript {
            inputs: inputs.clone(),
            visible: false,
            ..NewScript::new(Some("s1".into()), "SMA", "src")
        };
        assert_eq!(workspace.insert_script(999, script.clone()), None);
        let id = workspace
            .insert_script(chart_id, script)
            .expect("market chart");
        let instance = |workspace: &ChartWorkspace| {
            workspace
                .pine_instance_views(chart_id, None, false)
                .unwrap()
                .into_iter()
                .map(|view| view.instance)
                .collect::<Vec<_>>()
        };
        let applied = instance(&workspace);
        assert_eq!(applied.len(), 1);
        assert_eq!(applied[0].script_id.as_deref(), Some("s1"));
        assert!(!applied[0].visible);
        assert_eq!(applied[0].input_values(), inputs);

        // Saying what is already true is not a change, so it is not an undo step.
        let change = |id, inputs: &HashMap<String, InputValue>, visible| {
            let change = ScriptChange {
                inputs: Some(inputs.clone()),
                visible: Some(visible),
                ..ScriptChange::default()
            };
            ScriptCommand::Change(id, change)
        };
        assert_eq!(
            workspace.edit_script(chart_id, &change(id, &inputs, false)),
            Some(false)
        );
        assert_eq!(workspace.history.steps(), base + 1);
        assert_eq!(
            workspace.edit_script(chart_id, &ScriptCommand::show(99, true)),
            None
        );
        assert_eq!(
            workspace.edit_script(chart_id, &change(id, &HashMap::new(), true)),
            Some(true)
        );
        assert!(instance(&workspace)[0].visible);
        assert!(instance(&workspace)[0].inputs.is_empty());

        let remove = ScriptCommand::Remove(id);
        assert_eq!(workspace.edit_script(chart_id, &remove), Some(true));
        assert_eq!(workspace.edit_script(chart_id, &remove), None);
        assert!(instance(&workspace).is_empty());

        workspace.undo(&eframe::egui::Context::default());
        assert_eq!(instance(&workspace).len(), 1);
        workspace.undo(&eframe::egui::Context::default());
        assert!(!instance(&workspace)[0].visible);
        assert_eq!(instance(&workspace)[0].input_values(), inputs);
        workspace.undo(&eframe::egui::Context::default());
        assert!(instance(&workspace).is_empty());
    }

    #[test]
    fn mcp_chart_control_changes_timeframe_type_and_removes_charts() {
        use crate::model::ChartType;
        use degenview_market_core::Timeframe;
        let ctx = egui::Context::default();
        let mut workspace = empty_workspace(5);
        let btc = workspace
            .add_chart_for(&InstrumentId::new(DataSource::Binance, "BTCUSDT"), &ctx)
            .chart_id;
        let gecko = workspace
            .add_chart_for(&InstrumentId::new(DataSource::CoinGecko, "bitcoin"), &ctx)
            .chart_id;

        let before = workspace.timeframe();
        assert!(
            !workspace.set_timeframe_for_mcp(before, &ctx),
            "same timeframe is a no-op"
        );
        let other = if before == Timeframe::WEEK_1 {
            Timeframe::DAY_1
        } else {
            Timeframe::WEEK_1
        };
        assert!(workspace.set_timeframe_for_mcp(other, &ctx));
        assert_eq!(workspace.timeframe(), other);

        assert_eq!(
            workspace.set_chart_type_for_mcp(btc, ChartType::Renko),
            Ok(true)
        );
        assert_eq!(
            workspace.set_chart_type_for_mcp(btc, ChartType::Renko),
            Ok(false)
        );
        let summary = workspace
            .chart_summaries()
            .into_iter()
            .find(|chart| chart.id == btc)
            .unwrap();
        assert_eq!(summary.chart_type, ChartType::Renko);
        // CoinGecko reports no volume, so volume candles are refused with the reason.
        assert!(matches!(
            workspace.set_chart_type_for_mcp(gecko, ChartType::VolumeCandles),
            Err(crate::workspace::ChartTypeError::Unsupported(_))
        ));
        assert_eq!(
            workspace.set_chart_type_for_mcp(999, ChartType::Bars),
            Err(crate::workspace::ChartTypeError::NoSuchChart)
        );

        assert!(workspace.remove_market_chart(btc));
        assert!(!workspace.remove_market_chart(btc));
        assert_eq!(workspace.chart_count(), 1);
    }

    #[test]
    fn remove_indicator_takes_it_off_and_reports_when_it_was_not_there() {
        let ctx = egui::Context::default();
        let mut workspace = empty_workspace(5);
        let btc = workspace
            .add_chart_for(&InstrumentId::new(DataSource::Binance, "BTCUSDT"), &ctx)
            .chart_id;
        assert_eq!(
            workspace
                .remove_indicator(btc, BuiltIn::Bollinger)
                .unwrap()
                .0,
            RemoveOutcome::NotApplied
        );
        workspace
            .apply_indicator(btc, BuiltIn::Bollinger, None)
            .unwrap();
        // A hidden indicator is still applied, so it can be removed.
        BuiltIn::Bollinger.toggle_visible(&mut workspace.charts[0].indicators);
        let (outcome, config) = workspace.remove_indicator(btc, BuiltIn::Bollinger).unwrap();
        assert_eq!(outcome, RemoveOutcome::Removed);
        assert!(!config.show_bollinger);
        assert_eq!(
            workspace
                .remove_indicator(btc, BuiltIn::Bollinger)
                .unwrap()
                .0,
            RemoveOutcome::NotApplied
        );
        assert_eq!(
            workspace.remove_indicator(999, BuiltIn::Bollinger),
            Err(IndicatorError::NoSuchChart)
        );
    }

    #[test]
    fn apply_indicator_adds_updates_and_validates() {
        let ctx = egui::Context::default();
        let mut workspace = empty_workspace(5);
        let btc = workspace
            .add_chart_for(&InstrumentId::new(DataSource::Binance, "BTCUSDT"), &ctx)
            .chart_id;

        let (outcome, config) = workspace
            .apply_indicator(btc, BuiltIn::Bollinger, None)
            .unwrap();
        assert_eq!(outcome, IndicatorOutcome::Added);
        assert!(config.show_bollinger);
        assert_eq!(
            workspace
                .apply_indicator(btc, BuiltIn::Bollinger, None)
                .unwrap()
                .0,
            IndicatorOutcome::AlreadyApplied
        );

        // EMA: added with a period, then re-configured; an unknown period changes nothing.
        let (outcome, config) = workspace
            .apply_indicator(btc, BuiltIn::Ema, Some(50))
            .unwrap();
        assert_eq!((outcome, config.ema_period), (IndicatorOutcome::Added, 50));
        let (outcome, config) = workspace
            .apply_indicator(btc, BuiltIn::Ema, Some(200))
            .unwrap();
        assert_eq!(
            (outcome, config.ema_period),
            (IndicatorOutcome::Updated, 200)
        );
        assert_eq!(
            workspace.apply_indicator(btc, BuiltIn::Ema, Some(21)),
            Err(IndicatorError::InvalidEmaPeriod)
        );
        assert_eq!(workspace.chart_summaries()[0].indicators.ema_period, 200);

        // Only EMA takes a parameter.
        assert_eq!(
            workspace.apply_indicator(btc, BuiltIn::TrendFlips, Some(20)),
            Err(IndicatorError::NoParameters)
        );
        assert!(!workspace.chart_summaries()[0].indicators.show_trend_flips);

        // A hidden indicator is shown again by applying it.
        BuiltIn::Bollinger.toggle_visible(&mut workspace.charts[0].indicators);
        assert!(workspace.charts[0].indicators.hide_bollinger);
        assert_eq!(
            workspace
                .apply_indicator(btc, BuiltIn::Bollinger, None)
                .unwrap()
                .0,
            IndicatorOutcome::Updated
        );
        assert!(!workspace.charts[0].indicators.hide_bollinger);

        assert_eq!(
            workspace.apply_indicator(999, BuiltIn::Bollinger, None),
            Err(IndicatorError::NoSuchChart)
        );
    }

    #[test]
    fn rsi_is_the_bundled_pane_indicator_applied_once_and_shown_again() {
        let ctx = egui::Context::default();
        let mut workspace = empty_workspace(5);
        let btc = workspace
            .add_chart_for(&InstrumentId::new(DataSource::Binance, "BTCUSDT"), &ctx)
            .chart_id;
        let rsi = bundled::find("rsi").unwrap();

        assert_eq!(
            workspace.remove_bundled_indicator(btc, rsi),
            Ok(RemoveOutcome::NotApplied)
        );
        assert_eq!(
            workspace.apply_bundled_indicator(btc, rsi),
            Ok(IndicatorOutcome::Added)
        );
        let chart = &workspace.charts[0];
        assert_eq!(chart.chart.pine_instances().len(), 1, "a pane, not a flag");
        assert_eq!(
            chart.chart.pine_instances()[0].script_id.as_deref(),
            Some("builtin:rsi")
        );
        assert_eq!(workspace.chart_summaries()[0].bundled_shown, ["rsi"]);
        assert_eq!(
            workspace.apply_bundled_indicator(btc, rsi),
            Ok(IndicatorOutcome::AlreadyApplied)
        );
        assert_eq!(workspace.charts[0].chart.pine_instances().len(), 1);

        // A hidden one is not drawn, still counts as on the chart, and applying shows it again.
        let instance = workspace.charts[0].chart.pine_instances()[0].id;
        workspace.charts[0].chart.set_pine_visible(instance, false);
        assert!(workspace.chart_summaries()[0].bundled_shown.is_empty());
        assert_eq!(
            workspace.apply_bundled_indicator(btc, rsi),
            Ok(IndicatorOutcome::Updated)
        );
        assert_eq!(workspace.chart_summaries()[0].bundled_shown, ["rsi"]);

        assert_eq!(
            workspace.remove_bundled_indicator(btc, rsi),
            Ok(RemoveOutcome::Removed)
        );
        assert!(workspace.charts[0].chart.pine_instances().is_empty());
        workspace.undo(&ctx);
        assert_eq!(workspace.charts[0].chart.pine_instances().len(), 1);
        assert_eq!(
            workspace.apply_bundled_indicator(999, rsi),
            Err(IndicatorError::NoSuchChart)
        );
    }

    #[test]
    fn applying_a_bundled_indicator_counts_any_visible_copy() {
        let ctx = egui::Context::default();
        let mut workspace = empty_workspace(5);
        let btc = workspace
            .add_chart_for(&InstrumentId::new(DataSource::Binance, "BTCUSDT"), &ctx)
            .chart_id;
        let rsi = bundled::find("rsi").unwrap();
        // The picker adds another copy of a bundled indicator each time it is asked.
        assert!(
            workspace
                .apply_indicator_action(btc, &ui::chart::indicator_strip::Action::AddBundled(rsi))
        );
        assert!(
            workspace
                .apply_indicator_action(btc, &ui::chart::indicator_strip::Action::AddBundled(rsi))
        );
        let ids: Vec<u64> = workspace.charts[0]
            .chart
            .pine_instances()
            .iter()
            .map(|instance| instance.id)
            .collect();
        assert_eq!(ids.len(), 2);
        let visible = |workspace: &ChartWorkspace| -> Vec<bool> {
            workspace.charts[0]
                .chart
                .pine_instances()
                .iter()
                .map(|instance| instance.visible)
                .collect()
        };

        workspace.charts[0].chart.set_pine_visible(ids[0], false);
        assert_eq!(
            workspace.apply_bundled_indicator(btc, rsi),
            Ok(IndicatorOutcome::AlreadyApplied),
            "one is drawn: nothing to do"
        );
        assert_eq!(
            visible(&workspace),
            [false, true],
            "the hidden one stays hidden"
        );

        workspace.charts[0].chart.set_pine_visible(ids[1], false);
        assert_eq!(
            workspace.apply_bundled_indicator(btc, rsi),
            Ok(IndicatorOutcome::Updated)
        );
        assert_eq!(
            visible(&workspace),
            [true, false],
            "exactly one is shown again"
        );
        assert_eq!(workspace.charts[0].chart.pine_instances().len(), 2);
    }

    #[test]
    fn rsi_is_added_beside_the_panes_a_chart_already_has() {
        let ctx = egui::Context::default();
        let mut workspace = empty_workspace(5);
        let btc = workspace
            .add_chart_for(&InstrumentId::new(DataSource::Binance, "BTCUSDT"), &ctx)
            .chart_id;
        for id in ["stochastic", "rsi", "macd"] {
            workspace
                .apply_bundled_indicator(btc, bundled::find(id).unwrap())
                .unwrap();
        }
        let ids: Vec<_> = workspace.charts[0]
            .chart
            .pine_instances()
            .iter()
            .filter_map(|instance| instance.script_id.clone())
            .collect();
        assert_eq!(ids, ["builtin:stochastic", "builtin:rsi", "builtin:macd"]);
    }

    /// A workspace restored from what `saved` holds, as a restart does.
    fn reopened(
        workspace: &ChartWorkspace,
        saved: crate::workspace::PersistedWorkspace,
        ctx: &egui::Context,
    ) -> ChartWorkspace {
        ChartWorkspace::restored(
            saved,
            workspace.watchlist.clone(),
            workspace.quote_book.clone(),
            workspace.quote_coordinator.clone(),
            workspace.store.clone(),
            ctx,
        )
    }

    #[test]
    fn a_layout_saved_with_the_old_rsi_flag_opens_with_the_rsi_pane() {
        let ctx = egui::Context::default();
        let mut workspace = empty_workspace(5);
        let btc = workspace
            .add_chart_for(&InstrumentId::new(DataSource::Binance, "BTCUSDT"), &ctx)
            .chart_id;
        workspace.insert_script(
            btc,
            NewScript::new(
                Some("script".into()),
                "Mine",
                "//@version=6\nindicator(\"Mine\")\nplot(close)",
            ),
        );
        let mut saved = workspace.persisted();
        saved.charts[0].indicators.show_rsi = true;
        saved.charts[0].indicators.show_ema = true;

        let restored = reopened(&workspace, saved, &ctx);
        let chart = &restored.charts[0];
        let scripts: Vec<_> = chart
            .chart
            .pine_instances()
            .iter()
            .map(|instance| (instance.script_id.clone().unwrap(), instance.visible))
            .collect();
        assert_eq!(
            scripts,
            [
                ("script".to_owned(), true),
                ("builtin:rsi".to_owned(), true)
            ],
            "the user's script is kept and the RSI is a pane beside it"
        );
        assert!(!chart.indicators.show_rsi, "the flag is spent");
        assert!(chart.indicators.show_ema, "the other built-ins stay");

        // Saved again it holds the pane and no flag, so the next open adds nothing.
        let saved_again = restored.persisted();
        assert!(!saved_again.charts[0].indicators.show_rsi);
        let reopened_again = reopened(&restored, saved_again, &ctx);
        assert_eq!(reopened_again.charts[0].chart.pine_instances().len(), 2);

        // A flag another build wrote back beside the pane does not add a second one.
        let mut mixed = restored.persisted();
        mixed.charts[0].indicators.show_rsi = true;
        let reopened_mixed = reopened(&restored, mixed, &ctx);
        assert_eq!(reopened_mixed.charts[0].chart.pine_instances().len(), 2);
    }

    #[test]
    fn an_rsi_hidden_with_its_eye_opens_as_a_hidden_pane() {
        let ctx = egui::Context::default();
        let mut workspace = empty_workspace(5);
        workspace.add_chart_for(&InstrumentId::new(DataSource::Binance, "BTCUSDT"), &ctx);
        let mut saved = workspace.persisted();
        saved.charts[0].indicators.show_rsi = true;
        saved.charts[0].indicators.hide_rsi = true;

        let restored = reopened(&workspace, saved, &ctx);
        let instances = restored.charts[0].chart.pine_instances();
        assert_eq!(instances.len(), 1);
        assert!(!instances[0].visible);
        assert!(!restored.charts[0].indicators.hide_rsi);
    }

    #[test]
    fn a_line_chart_takes_no_indicator() {
        let ctx = egui::Context::default();
        let mut workspace = empty_workspace(6);
        for (source, symbol) in [
            (DataSource::Polymarket, "some-market"),
            (DataSource::Kalshi, "some-event"),
            (DataSource::CoinMarketCap, "fear-greed"),
        ] {
            let market = workspace
                .add_chart_for(&InstrumentId::new(source, symbol), &ctx)
                .chart_id;
            for kind in BuiltIn::ALL {
                assert_eq!(
                    workspace.apply_indicator(market, kind, None),
                    Err(IndicatorError::UnsupportedOnLineChart),
                    "{kind:?} on {source:?}"
                );
            }
            assert_eq!(
                workspace.insert_script(
                    market,
                    NewScript::new(
                        Some("s".into()),
                        "S",
                        "//@version=6\nindicator(\"S\")\nplot(close)",
                    ),
                ),
                None
            );
            assert!(!workspace.history.can_undo(), "nothing was recorded");
        }
    }

    #[test]
    fn indicators_stay_on_their_own_chart_and_persist() {
        let ctx = egui::Context::default();
        let mut workspace = empty_workspace(8);
        let a = workspace
            .add_chart_for(&InstrumentId::new(DataSource::Binance, "BTCUSDT"), &ctx)
            .chart_id;
        let b = workspace
            .add_chart_for(&InstrumentId::new(DataSource::Binance, "ETHUSDT"), &ctx)
            .chart_id;
        workspace
            .apply_indicator(a, BuiltIn::Bollinger, None)
            .unwrap();
        let persisted = workspace.persisted();
        let of = |id| {
            persisted
                .charts
                .iter()
                .find(|c| c.id == id)
                .unwrap()
                .indicators
        };
        assert!(of(a).show_bollinger);
        assert!(!of(b).show_bollinger);
    }

    #[test]
    fn indicator_actions_apply_to_the_chart_they_name_only() {
        use crate::ui::chart::indicator_strip::Action;
        let ctx = egui::Context::default();
        let mut workspace = empty_workspace(9);
        let a = workspace
            .add_chart_for(&InstrumentId::new(DataSource::Binance, "BTCUSDT"), &ctx)
            .chart_id;
        let b = workspace
            .add_chart_for(&InstrumentId::new(DataSource::Binance, "ETHUSDT"), &ctx)
            .chart_id;
        let macd = crate::model::pine::bundled::find("macd").unwrap();

        assert!(workspace.apply_indicator_action(b, &Action::AddBundled(macd)));
        let scripts = |workspace: &ChartWorkspace, id: u64| -> Vec<Option<String>> {
            workspace
                .charts
                .iter()
                .find(|chart| chart.id == id)
                .unwrap()
                .chart
                .pine_instances()
                .iter()
                .map(|instance| instance.script_id.clone())
                .collect()
        };
        assert_eq!(scripts(&workspace, b), [Some("builtin:macd".to_owned())]);
        assert!(scripts(&workspace, a).is_empty());

        // A native one flips its flag, and takes it off again.
        assert!(workspace.apply_indicator_action(a, &Action::Add(BuiltIn::Bollinger)));
        assert!(workspace.charts[0].indicators.show_bollinger);
        assert!(workspace.apply_indicator_action(a, &Action::Remove(BuiltIn::Bollinger)));
        assert!(!workspace.charts[0].indicators.show_bollinger);

        // Opening a window changes nothing on the chart; neither does a missing chart.
        assert!(!workspace.apply_indicator_action(a, &Action::OpenIndicatorSettings));
        assert!(!workspace.apply_indicator_action(999, &Action::Add(BuiltIn::Bollinger)));
        assert!(!workspace.apply_indicator_action(999, &Action::AddBundled(macd)));

        // A line chart takes nothing.
        let line = workspace
            .add_chart_for(
                &InstrumentId::new(DataSource::Polymarket, "some-market"),
                &ctx,
            )
            .chart_id;
        assert!(!workspace.apply_indicator_action(line, &Action::AddBundled(macd)));
        assert!(!workspace.apply_indicator_action(line, &Action::Add(BuiltIn::Bollinger)));
        assert!(
            !workspace
                .charts
                .iter()
                .any(|c| c.id == line && c.indicators.show_bollinger)
        );
    }

    #[test]
    fn hiding_reordering_and_pane_buttons_are_undo_steps() {
        let ctx = egui::Context::default();
        let mut workspace = empty_workspace(7);
        let btc = InstrumentId::new(DataSource::Binance, "BTCUSDT");
        let chart_id = workspace.add_chart_for(&btc, &ctx).chart_id;
        let first = workspace
            .insert_script(chart_id, NewScript::new(None, "A", "plot(close)"))
            .unwrap();
        let second = workspace
            .insert_script(chart_id, NewScript::new(None, "B", "plot(close)"))
            .unwrap();
        let order = |workspace: &ChartWorkspace| {
            workspace.charts[0]
                .chart
                .pine_instances()
                .iter()
                .map(|instance| instance.id)
                .collect::<Vec<_>>()
        };
        let base = workspace.history.steps();

        workspace.toggle_script(chart_id, first);
        assert!(!workspace.charts[0].chart.pine_instances()[0].visible);
        assert_eq!(workspace.history.steps(), base + 1);

        let moved = ScriptCommand::MoveTo(second, 0);
        assert_eq!(workspace.edit_script(chart_id, &moved), Some(true));
        assert_eq!(order(&workspace), [second, first]);
        assert_eq!(workspace.edit_script(chart_id, &moved), Some(false));
        assert_eq!(workspace.history.steps(), base + 2);

        workspace.undo(&ctx);
        assert_eq!(order(&workspace), [first, second]);
        workspace.undo(&ctx);
        assert!(workspace.charts[0].chart.pine_instances()[0].visible);
    }

    const SETTINGS_SOURCE: &str =
        "//@version=5\nindicator(\"X\")\nlen = input.int(14, \"Length\")\nplot(close)";

    fn settings_rig() -> (ChartWorkspace, egui::Context, u64, u64) {
        let ctx = egui::Context::default();
        let mut workspace = empty_workspace(7);
        let btc = InstrumentId::new(DataSource::Binance, "BTCUSDT");
        let chart_id = workspace.add_chart_for(&btc, &ctx).chart_id;
        let id = workspace
            .insert_script(
                chart_id,
                NewScript::new(Some("s1".into()), "X", SETTINGS_SOURCE),
            )
            .expect("market chart");
        workspace.toggle_script_popover(chart_id, id, egui::Rect::NOTHING);
        assert!(workspace.script_popover.is_some());
        (workspace, ctx, chart_id, id)
    }

    fn send(
        workspace: &mut ChartWorkspace,
        ctx: &egui::Context,
        outcome: settings_popover::Outcome,
    ) {
        let popover = workspace.script_popover.take().expect("popover open");
        workspace.script_popover_outcome(popover, outcome, ctx);
    }

    fn len_of(
        workspace: &ChartWorkspace,
        chart_id: u64,
    ) -> Option<crate::pine::compiler::program::InputValue> {
        let views = workspace
            .pine_instance_views(chart_id, None, false)
            .unwrap();
        views[0].instance.input_values().get("len").cloned()
    }

    #[test]
    fn saved_default_is_written_applied_to_new_scripts_and_removed() {
        use crate::model::pine::defaults::ScriptDefault;
        use crate::model::pine::instance::StoredInput;
        use crate::pine::compiler::program::InputValue;
        let (mut workspace, ctx, chart_id, _) = settings_rig();
        let saved = ScriptDefault {
            inputs: HashMap::from([("len".to_owned(), StoredInput::Int(33))]),
            style: HashMap::new(),
        };
        send(
            &mut workspace,
            &ctx,
            settings_popover::Outcome::Defaults(settings_popover::DefaultsRequest::Save(
                saved.clone(),
            )),
        );
        assert!(workspace.script_popover.is_some());
        let stored = workspace.store.lock().unwrap().pine_defaults();
        assert_eq!(stored.get("s1"), Some(&saved));
        // An agent's add keeps exactly the inputs it passed; a person's add takes the default.
        let btc = InstrumentId::new(DataSource::Binance, "BTCUSDT");
        let other = workspace.add_chart_for(&btc, &ctx).chart_id;
        workspace
            .insert_script(
                other,
                NewScript::new(Some("s1".into()), "X", SETTINGS_SOURCE),
            )
            .unwrap();
        assert_eq!(len_of(&workspace, other), None);
        let third = workspace.add_chart_for(&btc, &ctx).chart_id;
        let AddOutcome::Added(added) = workspace.add_script(
            third,
            NewScript::new(Some("s1".into()), "X", SETTINGS_SOURCE),
        ) else {
            panic!("added at once");
        };
        let views = workspace
            .pine_instance_views(third, Some(added), false)
            .unwrap();
        assert_eq!(
            views[0].instance.input_values().get("len"),
            Some(&InputValue::Int(33))
        );
        send(
            &mut workspace,
            &ctx,
            settings_popover::Outcome::Defaults(settings_popover::DefaultsRequest::Remove),
        );
        assert!(
            workspace
                .store
                .lock()
                .unwrap()
                .pine_defaults()
                .get("s1")
                .is_none()
        );
        assert_eq!(len_of(&workspace, chart_id), None);
    }

    fn len_20() -> HashMap<String, crate::pine::compiler::program::InputValue> {
        HashMap::from([(
            "len".to_owned(),
            crate::pine::compiler::program::InputValue::Int(20),
        )])
    }

    fn preview_of(
        inputs: Option<HashMap<String, crate::pine::compiler::program::InputValue>>,
        style: Option<HashMap<String, String>>,
        visibility: Option<crate::model::drawings::style::Visibility>,
    ) -> settings_popover::Outcome {
        settings_popover::Outcome::Preview(settings_popover::Preview {
            inputs,
            style,
            visibility,
        })
    }

    #[test]
    fn unticking_days_hides_the_script_after_ok_and_cancel_restores_it() {
        use crate::model::drawings::style::{Visibility, VisibilityRow};
        let hidden = Visibility::ALL.with_row(VisibilityRow::Days, false);
        let shown_on_days = |workspace: &ChartWorkspace, chart_id: u64| {
            let views = workspace
                .pine_instance_views(chart_id, None, false)
                .unwrap();
            views[0].instance.shows_on(Some(Timeframe::DAY_1))
        };
        let (mut workspace, ctx, chart_id, _) = settings_rig();
        let base = workspace.history.steps();
        send(&mut workspace, &ctx, preview_of(None, None, Some(hidden)));
        assert!(!shown_on_days(&workspace, chart_id));
        send(&mut workspace, &ctx, settings_popover::Outcome::Cancel);
        assert!(shown_on_days(&workspace, chart_id));
        assert_eq!(workspace.history.steps(), base);

        workspace.toggle_script_popover(chart_id, 1, egui::Rect::NOTHING);
        send(
            &mut workspace,
            &ctx,
            settings_popover::Outcome::Apply {
                inputs: None,
                style: None,
                visibility: Some(hidden),
            },
        );
        assert!(!shown_on_days(&workspace, chart_id));
        assert_eq!(workspace.history.steps(), base + 1);
    }

    #[test]
    fn settings_preview_applies_live_and_cancel_restores() {
        use crate::pine::compiler::program::InputValue;
        let (mut workspace, ctx, chart_id, _) = settings_rig();
        let base = workspace.history.steps();
        send(&mut workspace, &ctx, preview_of(Some(len_20()), None, None));
        assert_eq!(len_of(&workspace, chart_id), Some(InputValue::Int(20)));
        assert!(workspace.script_popover.is_some());
        send(&mut workspace, &ctx, settings_popover::Outcome::Cancel);
        assert_eq!(len_of(&workspace, chart_id), None);
        assert!(workspace.script_popover.is_none());
        assert_eq!(workspace.history.steps(), base);
    }

    #[test]
    fn anything_that_takes_the_popover_away_puts_the_preview_back() {
        let (mut workspace, ctx, chart_id, _) = settings_rig();
        send(&mut workspace, &ctx, preview_of(Some(len_20()), None, None));
        workspace.cancel_script_dialog();
        assert!(workspace.script_popover.is_none());
        assert_eq!(len_of(&workspace, chart_id), None);
    }

    #[test]
    fn settings_ok_takes_one_undo_step() {
        use crate::pine::compiler::program::InputValue;
        let (mut workspace, ctx, chart_id, _) = settings_rig();
        let base = workspace.history.steps();
        send(&mut workspace, &ctx, preview_of(Some(len_20()), None, None));
        let style = HashMap::from([("plot.0.visible".to_owned(), "false".to_owned())]);
        send(
            &mut workspace,
            &ctx,
            settings_popover::Outcome::Apply {
                inputs: Some(len_20()),
                style: Some(style),
                visibility: None,
            },
        );
        assert_eq!(workspace.history.steps(), base + 1);
        assert_eq!(len_of(&workspace, chart_id), Some(InputValue::Int(20)));
        workspace.undo(&ctx);
        assert_eq!(len_of(&workspace, chart_id), None);
        let views = workspace
            .pine_instance_views(chart_id, None, false)
            .unwrap();
        assert!(views[0].instance.style_overrides.is_empty());
    }

    #[test]
    fn undo_key_is_ignored_while_settings_are_open() {
        use crate::pine::compiler::program::InputValue;
        let (mut workspace, ctx, chart_id, _) = settings_rig();
        // A step exists to undo; with the popover open, undo and redo do nothing.
        let first = workspace
            .insert_script(chart_id, NewScript::new(None, "Y", SETTINGS_SOURCE))
            .expect("market chart");
        let base = workspace.history.steps();
        workspace.undo(&ctx);
        workspace.redo(&ctx);
        assert_eq!(workspace.history.steps(), base);
        assert!(workspace.script_popover.is_some());
        let _ = (first, InputValue::Int(0));
    }

    #[test]
    fn settings_ok_without_change_takes_no_step() {
        let (mut workspace, ctx, _, _) = settings_rig();
        let base = workspace.history.steps();
        send(
            &mut workspace,
            &ctx,
            settings_popover::Outcome::Apply {
                inputs: None,
                style: None,
                visibility: None,
            },
        );
        assert_eq!(workspace.history.steps(), base);
    }
}
