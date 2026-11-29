//! Adding a script that asks for points on the chart: the add waits until each confirm time and
//! price has been clicked, then happens once, as one undo step.

use super::super::ChartWorkspace;
use crate::ui::{InputPickEnd, input_plan};
use eframe::egui;
use std::collections::HashMap;

/// An add that is waiting for its clicks.
pub(in crate::workspace) struct PendingScriptAdd {
    pub chart_id: u64,
    pub script_id: Option<String>,
    pub name: String,
    pub source: String,
    pub opens_settings: bool,
    pub record_undo: bool,
}

/// What `add_script_by_person` did.
pub(in crate::workspace) enum AddStart {
    /// Added at once; the instance id (not read yet).
    #[allow(dead_code)]
    Added(u64),
    Picking,
    Refused,
}

impl ChartWorkspace {
    /// The one add a person makes: the picker, a chart command, Pine Studio. A script with
    /// interactive inputs is not added until each has been clicked on the chart.
    pub(in crate::workspace) fn add_script_by_person(
        &mut self,
        chart_id: u64,
        script_id: Option<String>,
        name: &str,
        source: &str,
        record_undo: bool,
    ) -> AddStart {
        if !self
            .charts
            .iter()
            .any(|chart| chart.id == chart_id && chart.takes_indicators())
        {
            return AddStart::Refused;
        }
        let plan = input_plan(source);
        if plan.steps.is_empty() {
            let Some(id) = self.add_for_person(chart_id, script_id, name, source, record_undo)
            else {
                return AddStart::Refused;
            };
            if plan.opens_settings {
                self.toggle_script_popover(chart_id, id, egui::Rect::NOTHING);
            }
            return AddStart::Added(id);
        }
        if let Some(pending) = self.pending_script_add.take()
            && let Some(chart) = self.charts.iter_mut().find(|c| c.id == pending.chart_id)
        {
            chart.chart.cancel_input_pick();
        }
        self.pending_script_add = Some(PendingScriptAdd {
            chart_id,
            script_id,
            name: name.to_owned(),
            source: source.to_owned(),
            opens_settings: plan.opens_settings,
            record_undo,
        });
        if let Some(chart) = self.charts.iter_mut().find(|c| c.id == chart_id) {
            chart.chart.begin_input_pick(plan);
        }
        self.focus_chart(chart_id);
        AddStart::Picking
    }

    /// Ends the add a chart was asking points for: nothing on cancel, the script with the picked
    /// values on done.
    pub(in crate::workspace) fn finish_input_pick(&mut self, chart_id: u64, end: InputPickEnd) {
        if self
            .pending_script_add
            .as_ref()
            .is_none_or(|pending| pending.chart_id != chart_id)
        {
            return;
        }
        let Some(pending) = self.pending_script_add.take() else {
            return;
        };
        let InputPickEnd::Done(values) = end else {
            return;
        };
        let Some(id) = self.add_for_person(
            chart_id,
            pending.script_id,
            &pending.name,
            &pending.source,
            pending.record_undo,
        ) else {
            return;
        };
        if let Some(chart) = self.charts.iter_mut().find(|c| c.id == chart_id) {
            let mut inputs = chart
                .chart
                .pine_instances()
                .iter()
                .find(|instance| instance.id == id)
                .map(|instance| instance.input_values())
                .unwrap_or_default();
            inputs.extend(values);
            chart.chart.set_pine_instance_inputs(id, &inputs);
        }
        if pending.opens_settings {
            self.toggle_script_popover(chart_id, id, egui::Rect::NOTHING);
        }
    }

    /// Adds the script to the chart. With `record_undo` the add is one undo step; Pine Studio's
    /// add is not (it never was).
    fn add_for_person(
        &mut self,
        chart_id: u64,
        script_id: Option<String>,
        name: &str,
        source: &str,
        record_undo: bool,
    ) -> Option<u64> {
        let id = match (record_undo, script_id) {
            (true, Some(script_id)) => {
                let id = self.add_pine_instance_to(
                    chart_id,
                    script_id.clone(),
                    name,
                    source,
                    &HashMap::new(),
                    true,
                )?;
                self.apply_saved_default(chart_id, id, &script_id);
                id
            }
            (true, None) => {
                self.remember_indicators(chart_id);
                let chart = self.charts.iter_mut().find(|c| c.id == chart_id)?;
                chart.chart.add_pine_instance(None, name, source)
            }
            (false, script_id) => {
                let chart = self.charts.iter_mut().find(|c| c.id == chart_id)?;
                let id = chart
                    .chart
                    .add_pine_instance(script_id.clone(), name, source);
                if let Some(script_id) = script_id {
                    self.apply_saved_default(chart_id, id, &script_id);
                }
                id
            }
        };
        Some(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::pine::defaults::ScriptDefault;
    use crate::model::pine::instance::StoredInput;
    use crate::model::pine::script::{LocalScript, ScriptType};
    use crate::model::{DataSource, InstrumentId};
    use crate::pine::compiler::program::InputValue;
    use crate::ui::chart::indicator_strip::Action;
    use crate::workspace::test_support::empty_workspace;
    use std::sync::Arc;

    const PIVOT: &str = "//@version=6
indicator(\"Pivot\", overlay = true)
t = input.time(timestamp(\"2020-01-01\"), \"HIGHEST Pivot Point/Price\", confirm = true, inline = \"p\", tooltip = \"Choose a strong RESISTANCE level\")
p = input.price(0.0, \"Level\", confirm = true, inline = \"p\")
s = input.time(timestamp(\"2020-01-01\"), \"Start\", confirm = true)
plot(close)
";

    fn script(source: &str) -> Arc<LocalScript> {
        Arc::new(LocalScript {
            id: "pv".into(),
            name: "Pivot".into(),
            script_type: ScriptType::Indicator,
            source: source.into(),
            latest_revision_id: None,
            created_at_ms: 0,
            modified_at_ms: 0,
            is_favorite: false,
            compile_record: None,
        })
    }

    fn rig() -> (ChartWorkspace, u64, u64) {
        let ctx = egui::Context::default();
        let mut workspace = empty_workspace(9);
        let a = workspace
            .add_chart_for(&InstrumentId::new(DataSource::Binance, "BTCUSDT"), &ctx)
            .chart_id;
        let b = workspace
            .add_chart_for(&InstrumentId::new(DataSource::Binance, "ETHUSDT"), &ctx)
            .chart_id;
        (workspace, a, b)
    }

    fn instances(workspace: &ChartWorkspace, chart_id: u64) -> usize {
        workspace
            .charts
            .iter()
            .find(|c| c.id == chart_id)
            .unwrap()
            .chart
            .pine_instances()
            .len()
    }

    fn picking(workspace: &ChartWorkspace, chart_id: u64) -> bool {
        workspace
            .charts
            .iter()
            .find(|c| c.id == chart_id)
            .unwrap()
            .chart
            .is_picking_inputs()
    }

    fn values() -> HashMap<String, InputValue> {
        HashMap::from([
            ("t".to_owned(), InputValue::Int(1)),
            ("p".to_owned(), InputValue::Float(2.5)),
            ("s".to_owned(), InputValue::Int(3)),
        ])
    }

    #[test]
    fn a_script_with_confirm_points_is_not_added_until_picked() {
        let (mut workspace, a, _) = rig();
        assert!(workspace.apply_indicator_action(a, &Action::AddScript(script(PIVOT))));
        assert_eq!(instances(&workspace, a), 0);
        assert!(picking(&workspace, a));
        assert!(!workspace.history.can_undo());
    }

    #[test]
    fn finishing_the_pick_adds_it_once_with_the_values() {
        let (mut workspace, a, _) = rig();
        workspace.apply_indicator_action(a, &Action::AddScript(script(PIVOT)));
        workspace.finish_input_pick(a, InputPickEnd::Done(values()));
        assert_eq!(instances(&workspace, a), 1);
        let inputs = workspace.charts[0].chart.pine_instances()[0].input_values();
        assert_eq!(inputs.get("t"), Some(&InputValue::Int(1)));
        assert_eq!(inputs.get("p"), Some(&InputValue::Float(2.5)));
        assert_eq!(inputs.get("s"), Some(&InputValue::Int(3)));
        assert!(workspace.pending_script_add.is_none());
        assert!(workspace.history.can_undo());
        workspace.undo(&egui::Context::default());
        assert_eq!(instances(&workspace, a), 0);
        assert!(!workspace.history.can_undo());
    }

    #[test]
    fn a_pine_studio_add_is_not_an_undo_step_after_the_pick() {
        let (mut workspace, a, _) = rig();
        workspace.add_script_by_person(a, None, "Pivot", PIVOT, false);
        workspace.finish_input_pick(a, InputPickEnd::Done(values()));
        assert_eq!(instances(&workspace, a), 1);
        assert!(!workspace.history.can_undo());
    }

    #[test]
    fn cancelling_adds_nothing() {
        let (mut workspace, a, _) = rig();
        workspace.apply_indicator_action(a, &Action::AddScript(script(PIVOT)));
        workspace.finish_input_pick(a, InputPickEnd::Cancelled);
        assert_eq!(instances(&workspace, a), 0);
        assert!(!workspace.history.can_undo());
        assert!(workspace.pending_script_add.is_none());
    }

    #[test]
    fn a_finish_for_another_chart_is_ignored() {
        let (mut workspace, a, b) = rig();
        workspace.apply_indicator_action(a, &Action::AddScript(script(PIVOT)));
        workspace.finish_input_pick(b, InputPickEnd::Done(values()));
        assert_eq!(instances(&workspace, a) + instances(&workspace, b), 0);
        assert!(workspace.pending_script_add.is_some());
    }

    #[test]
    fn a_saved_default_is_kept_and_the_picks_win() {
        let (mut workspace, a, _) = rig();
        let saved = ScriptDefault {
            inputs: HashMap::from([
                ("t".to_owned(), StoredInput::Int(9)),
                ("other".to_owned(), StoredInput::Int(4)),
            ]),
            style: HashMap::new(),
        };
        workspace
            .store
            .lock()
            .unwrap()
            .save_pine_default("pv", saved)
            .unwrap();
        workspace.apply_indicator_action(a, &Action::AddScript(script(PIVOT)));
        workspace.finish_input_pick(
            a,
            InputPickEnd::Done(HashMap::from([("t".to_owned(), InputValue::Int(1))])),
        );
        let inputs = workspace.charts[0].chart.pine_instances()[0].input_values();
        assert_eq!(inputs.get("t"), Some(&InputValue::Int(1)));
        assert_eq!(inputs.get("other"), Some(&InputValue::Int(4)));
    }

    #[test]
    fn a_confirm_bool_opens_the_settings_after_the_add() {
        let (mut workspace, a, _) = rig();
        let source = "//@version=6
indicator(\"Flag\")
x = input.bool(true, \"X\", confirm = true)
plot(close)
";
        assert!(workspace.apply_indicator_action(a, &Action::AddScript(script(source))));
        assert_eq!(instances(&workspace, a), 1);
        assert!(workspace.script_popover.is_some());
    }

    #[test]
    fn mcp_adds_never_ask() {
        let (mut workspace, a, _) = rig();
        let id = workspace.add_pine_instance_to(
            a,
            "pv".into(),
            "Pivot",
            PIVOT,
            &HashMap::new(),
            true,
        );
        assert!(id.is_some());
        assert_eq!(instances(&workspace, a), 1);
        assert!(!picking(&workspace, a));
    }

    #[test]
    fn the_picker_closes_when_a_pick_starts() {
        let (mut workspace, a, _) = rig();
        workspace.focus_chart(a);
        workspace.indicator_picker.open();
        workspace.apply_picker_output(&Action::AddScript(script(PIVOT)));
        assert!(!workspace.indicator_picker.is_open());

        workspace.charts[0].chart.cancel_input_pick();
        workspace.indicator_picker.open();
        let macd = crate::model::pine::bundled::find("macd").unwrap();
        workspace.apply_picker_output(&Action::AddBundled(macd));
        assert!(workspace.indicator_picker.is_open());
    }

    #[test]
    fn a_second_add_replaces_the_pending_one() {
        let (mut workspace, a, b) = rig();
        workspace.apply_indicator_action(a, &Action::AddScript(script(PIVOT)));
        workspace.apply_indicator_action(b, &Action::AddScript(script(PIVOT)));
        assert!(!picking(&workspace, a));
        assert!(picking(&workspace, b));
    }
    fn picked_add() -> (ChartWorkspace, u64, u64) {
        let (mut workspace, a, _) = rig();
        workspace.apply_indicator_action(a, &Action::AddScript(script(PIVOT)));
        workspace.finish_input_pick(a, InputPickEnd::Done(values()));
        let id = workspace.charts[0].chart.pine_instances()[0].id;
        (workspace, a, id)
    }

    fn dragged() -> Action {
        let mut inputs = values();
        inputs.insert("t".to_owned(), InputValue::Int(5));
        Action::SetScriptInputs(0, inputs)
    }

    fn with_id(action: Action, id: u64) -> Action {
        match action {
            Action::SetScriptInputs(_, inputs) => Action::SetScriptInputs(id, inputs),
            other => other,
        }
    }

    #[test]
    fn a_dragged_input_is_one_undo_step() {
        let (mut workspace, a, id) = picked_add();
        assert!(workspace.apply_indicator_action(a, &with_id(dragged(), id)));
        let t = |w: &ChartWorkspace| w.charts[0].chart.pine_instances()[0].input_values()["t"].clone();
        assert_eq!(t(&workspace), InputValue::Int(5));
        workspace.undo(&egui::Context::default());
        assert_eq!(t(&workspace), InputValue::Int(1));
        assert_eq!(instances(&workspace, a), 1);
    }

    #[test]
    fn an_unchanged_drag_records_nothing() {
        let (mut workspace, a, id) = picked_add();
        assert!(workspace.apply_indicator_action(a, &with_id(dragged(), id)));
        let depth = workspace.history.can_undo();
        assert!(!workspace.apply_indicator_action(a, &with_id(dragged(), id)));
        assert_eq!(workspace.history.can_undo(), depth);
        workspace.undo(&egui::Context::default());
        let t = workspace.charts[0].chart.pine_instances()[0].input_values()["t"].clone();
        assert_eq!(t, InputValue::Int(1));
    }

    #[test]
    fn a_drag_for_a_removed_instance_does_nothing() {
        let (mut workspace, a, id) = picked_add();
        assert!(!workspace.apply_indicator_action(a, &with_id(dragged(), id + 100)));
    }
}
