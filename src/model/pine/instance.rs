//! A Pine script applied to a chart. A chart holds several, in order, each with its own inputs and
//! visibility, so the same script can run twice with different settings. A port of
//! `ChartScriptInstance`; the source is stored with the instance (as `PineAlertSubscription` does),
//! so a restored chart needs no script store to run it.

pub use crate::model::chart::pane::PaneLayout;
use crate::model::drawings::pane::{PaneRef, clean_key};
use crate::model::drawings::style::Visibility;
use crate::pine::compiler::program::InputValue;
use degenview_market_core::Timeframe;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;

/// An input value as persisted (the engine's `InputValue` carries no serde of its own).
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "kind", content = "value", rename_all = "camelCase")]
pub enum StoredInput {
    Int(i64),
    Float(f64),
    Bool(bool),
    String(String),
    Color(u32),
    Source(String),
}

impl From<&InputValue> for StoredInput {
    fn from(value: &InputValue) -> Self {
        match value {
            InputValue::Int(v) => Self::Int(*v),
            InputValue::Float(v) => Self::Float(*v),
            InputValue::Bool(v) => Self::Bool(*v),
            InputValue::String(v) => Self::String(v.clone()),
            InputValue::Color(v) => Self::Color(*v),
            InputValue::Source(v) => Self::Source(v.clone()),
        }
    }
}

impl From<StoredInput> for InputValue {
    fn from(value: StoredInput) -> Self {
        match value {
            StoredInput::Int(v) => Self::Int(v),
            StoredInput::Float(v) => Self::Float(v),
            StoredInput::Bool(v) => Self::Bool(v),
            StoredInput::String(v) => Self::String(v),
            StoredInput::Color(v) => Self::Color(v),
            StoredInput::Source(v) => Self::Source(v),
        }
    }
}

fn visible_by_default() -> bool {
    true
}

/// Where an overlay script's visuals sit against the chart's own candles.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VisualOrder {
    /// As the script declares it (`behind_chart`).
    #[default]
    Script,
    /// In front of the candles, whatever the script declares.
    Front,
    /// Behind the candles, whatever the script declares.
    Behind,
}

impl VisualOrder {
    /// Whether the visuals go behind the chart for a script that declares `behind_chart`.
    pub fn behind(self, declared_behind: bool) -> bool {
        match self {
            Self::Script => declared_behind,
            Self::Front => false,
            Self::Behind => true,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct PineInstance {
    /// Unique within its chart; alerts and rows refer to an instance by it.
    pub id: u64,
    /// The saved script it came from, when it came from one.
    #[serde(default)]
    pub script_id: Option<String>,
    /// The script's name at the time it was added.
    pub name: String,
    /// Shared by every copy of the instance: undo steps and saved states must not each hold their
    /// own, however much their settings differ.
    pub source: Arc<str>,
    /// The user's input overrides by input id; an input with no entry runs at its default.
    #[serde(default)]
    pub inputs: HashMap<String, StoredInput>,
    #[serde(default = "visible_by_default")]
    pub visible: bool,
    /// The timeframes the script runs and draws on; the default is every one.
    #[serde(default)]
    pub visibility: Visibility,
    /// The user's style choices (`kind.id.attribute` → value) for the script's outputs; an output
    /// with no entry is drawn as the script has it.
    #[serde(default)]
    pub style_overrides: HashMap<String, String>,
    /// Where the script's visuals sit against the chart's candles.
    #[serde(default)]
    pub visual_order: VisualOrder,
    /// How the script's pane is laid out. Stored inline, as the instance's own fields.
    #[serde(flatten)]
    pub pane: PaneLayout,
    /// The pane's value axis is fitted to the plotted values in view alone, ignoring level lines
    /// and drawings, so a line that stays in a narrow band fills the pane. Layout: the script does
    /// not run again.
    #[serde(default)]
    pub pane_fit_visible: bool,
}

impl PineInstance {
    pub fn new(id: u64, script_id: Option<String>, name: &str, source: &str) -> Self {
        Self {
            id,
            script_id,
            name: name.to_owned(),
            source: source.into(),
            inputs: HashMap::new(),
            visible: true,
            visibility: Visibility::ALL,
            style_overrides: HashMap::new(),
            visual_order: VisualOrder::Script,
            pane: PaneLayout::default(),
            pane_fit_visible: false,
        }
    }

    /// Whether the script runs and draws on a chart of `timeframe` (any, when it is not known):
    /// the one predicate every place deciding that asks.
    pub fn shows_on(&self, timeframe: Option<Timeframe>) -> bool {
        self.visible && timeframe.is_none_or(|timeframe| self.visibility.shows(timeframe))
    }

    /// What a drawing in this script's pane is filed under: the script's id, else its name,
    /// cleaned as a stored pane key is.
    pub fn pane_key(&self) -> String {
        clean_key(self.script_id.as_deref().unwrap_or(&self.name))
    }

    /// The reference a drawing in this instance's pane carries.
    pub fn pane_ref(&self) -> PaneRef {
        PaneRef::new(self.id, self.pane_key())
    }

    /// What is on the chart: the instance without how its pane is laid out, which is no edit of
    /// the layout.
    pub fn without_pane_layout(&self) -> Self {
        Self {
            pane: PaneLayout::default(),
            ..self.clone()
        }
    }

    /// The overrides in the engine's own type.
    pub fn input_values(&self) -> HashMap<String, InputValue> {
        self.inputs
            .iter()
            .map(|(id, value)| (id.clone(), value.clone().into()))
            .collect()
    }

    /// The saved script of the user's this instance came from, whose source the editor can open:
    /// none for a bundled indicator, or a script put on the chart without being saved.
    pub fn saved_script_id(&self) -> Option<&str> {
        self.script_id
            .as_deref()
            .filter(|id| !id.starts_with(crate::model::pine::bundled::SCRIPT_ID_PREFIX))
    }

    pub fn set_input_values(&mut self, values: &HashMap<String, InputValue>) {
        self.inputs = values
            .iter()
            .map(|(id, value)| (id.clone(), value.into()))
            .collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_instance_round_trips_with_its_inputs_and_defaults_missing_fields() {
        let mut instance = PineInstance::new(3, Some("abc".into()), "RSI", "plot(close)");
        let mut values = HashMap::new();
        values.insert("length".to_owned(), InputValue::Int(21));
        values.insert("tint".to_owned(), InputValue::Color(0x11_22_33_ff));
        instance.set_input_values(&values);
        instance.visible = false;
        let json = serde_json::to_string(&instance).unwrap();
        let back: PineInstance = serde_json::from_str(&json).unwrap();
        assert_eq!(back, instance);
        assert_eq!(back.input_values(), values);

        // A row written without optional fields still decodes: visible, no overrides.
        let minimal: PineInstance =
            serde_json::from_str(r#"{"id":1,"name":"x","source":"plot(close)"}"#).unwrap();
        assert!(minimal.visible && minimal.inputs.is_empty() && minimal.script_id.is_none());
        assert!(minimal.style_overrides.is_empty());

        instance
            .style_overrides
            .insert("plot.0.visible".into(), "false".into());
        let json = serde_json::to_string(&instance).unwrap();
        assert_eq!(
            serde_json::from_str::<PineInstance>(&json).unwrap(),
            instance
        );
    }

    #[test]
    fn visual_order_defaults_to_the_script_and_overrides_it_either_way() {
        let minimal: PineInstance =
            serde_json::from_str(r#"{"id":1,"name":"x","source":"plot(close)"}"#).unwrap();
        assert_eq!(minimal.visual_order, VisualOrder::Script);
        assert!(VisualOrder::Script.behind(true));
        assert!(!VisualOrder::Script.behind(false));
        assert!(!VisualOrder::Front.behind(true));
        assert!(VisualOrder::Behind.behind(false));
        let mut instance = PineInstance::new(1, None, "x", "plot(close)");
        instance.visual_order = VisualOrder::Behind;
        let back: PineInstance =
            serde_json::from_str(&serde_json::to_string(&instance).unwrap()).unwrap();
        assert_eq!(back.visual_order, VisualOrder::Behind);
    }

    #[test]
    fn an_old_instance_reads_as_fitted() {
        let old: PineInstance =
            serde_json::from_str(r#"{"id":1,"name":"x","source":"plot(close)","pane_share":0.3}"#)
                .unwrap();
        assert!(old.pane.zoom.is_fit());
        let json = serde_json::to_value(&old).unwrap();
        assert!(json.get("pane_zoom").is_none(), "{json}");
        let mut zoomed = old;
        zoomed.pane.zoom = crate::model::chart::pane::PaneZoom::stretched(Default::default(), 0.5);
        let back: PineInstance =
            serde_json::from_str(&serde_json::to_string(&zoomed).unwrap()).unwrap();
        assert_eq!(back.pane.zoom, zoomed.pane.zoom);
    }

    #[test]
    fn the_pane_layout_is_stored_as_the_instances_own_fields() {
        let stored: PineInstance = serde_json::from_str(
            r#"{"id":1,"name":"x","source":"plot(close)","pane_collapsed":true}"#,
        )
        .unwrap();
        assert_eq!(
            stored.pane,
            PaneLayout {
                collapsed: true,
                ..PaneLayout::default()
            }
        );
        let minimal: PineInstance =
            serde_json::from_str(r#"{"id":1,"name":"x","source":"plot(close)"}"#).unwrap();
        assert_eq!(minimal.pane, PaneLayout::default());

        let mut instance = PineInstance::new(1, None, "x", "plot(close)");
        instance.pane.share = Some(0.25);
        let json: serde_json::Value = serde_json::to_value(&instance).unwrap();
        assert_eq!(json["pane_collapsed"], false);
        assert_eq!(json["pane_share"], 0.25);
        assert!(json.get("pane").is_none(), "no nested object: {json}");
        assert_eq!(
            serde_json::from_value::<PineInstance>(json).unwrap(),
            instance
        );
    }

    #[test]
    fn only_a_saved_script_has_source_to_open() {
        use crate::model::pine::bundled;
        let from = |script_id: Option<String>| PineInstance::new(1, script_id, "S", "src");
        let bundled_one = &bundled::ALL[0];
        assert_eq!(
            from(Some(bundled::script_id(bundled_one))).saved_script_id(),
            None
        );
        assert_eq!(from(None).saved_script_id(), None);
        assert_eq!(from(Some("mine".into())).saved_script_id(), Some("mine"));
    }

    #[test]
    fn visibility_defaults_to_every_timeframe_and_hides_by_row() {
        let minimal: PineInstance =
            serde_json::from_str(r#"{"id":1,"name":"A","source":"x"}"#).unwrap();
        assert!(minimal.visibility.is_all());
        assert!(minimal.shows_on(None) && minimal.shows_on(Some(Timeframe::DAY_1)));
        let mut instance = PineInstance::new(1, None, "A", "x");
        instance.visibility = instance
            .visibility
            .with_row(crate::model::drawings::style::VisibilityRow::Days, false);
        assert!(!instance.shows_on(Some(Timeframe::DAY_1)));
        assert!(instance.shows_on(Some(Timeframe::HOUR_1)) && instance.shows_on(None));
        instance.visible = false;
        assert!(!instance.shows_on(Some(Timeframe::HOUR_1)));
    }

    #[test]
    fn fit_to_visible_data_is_off_in_old_rows_and_saved_when_on() {
        let minimal: PineInstance =
            serde_json::from_str(r#"{"id":1,"name":"x","source":"plot(close)"}"#).unwrap();
        assert!(!minimal.pane_fit_visible);
        let mut instance = PineInstance::new(1, None, "x", "plot(close)");
        instance.pane_fit_visible = true;
        let back: PineInstance =
            serde_json::from_str(&serde_json::to_string(&instance).unwrap()).unwrap();
        assert!(back.pane_fit_visible);
    }
}
