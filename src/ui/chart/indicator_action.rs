//! What the chart's indicator controls, menus and the indicator picker ask the workspace to do.

use crate::model::overlay::{OverlayCommand, OverlayId};
use crate::model::pine::bundled::BundledIndicator;
use crate::model::pine::script::LocalScript;
use crate::model::{BuiltIn, IndicatorKey};
use crate::ui::icons::Icon;
use eframe::egui::{self, Rect};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Add(BuiltIn),
    /// Apply a saved script to the chart, after the ones already there.
    AddScript(Arc<LocalScript>),
    /// Apply an indicator bundled with the app to the chart, after the ones already there.
    AddBundled(&'static BundledIndicator),
    ToggleVisible(IndicatorKey),
    /// Open the Volume indicator's settings (bar colours, moving average).
    ConfigureVolume,
    Remove(BuiltIn),
    /// Take a script off the chart (undoable; the saved script stays).
    RemoveScript(u64),
    EmaPeriod(usize),
    /// Open the saved script an instance came from in the editor.
    OpenSource(u64),
    /// Open (or put away) a script's settings popover, pointing at the row `Rect`.
    ConfigureScript(u64, Rect),
    /// Ask for every point of a script again, by clicks on the chart.
    ResetPoints(u64),
    /// Set a script's inputs (the whole set) after one of its handles was dragged on the chart.
    SetScriptInputs(
        u64,
        std::collections::HashMap<String, crate::pine::compiler::program::InputValue>,
    ),
    /// Open the Pine logs pane on a script.
    OpenPineLogs(u64),
    /// Select an indicator: a script then shows its points on the chart.
    Select(IndicatorKey),
    OpenIndicatorSettings,
    /// Open (or put away) a compared market's settings popover, pointing at its row `Rect` on
    /// the chart's overlay card.
    ConfigureOverlay(OverlayId, Rect),
    /// Change a compared market.
    Overlay(OverlayCommand),
}

/// What a pick on the chart, or a row, can stand for: a built-in, a script or a compared market.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Kind {
    BuiltIn(BuiltIn),
    Script(u64),
    /// A market compared on the chart.
    Overlay(OverlayId),
}

impl Kind {
    /// The legend's key for it; a compared market has no legend row.
    pub fn key(self) -> Option<IndicatorKey> {
        match self {
            Self::BuiltIn(kind) => Some(IndicatorKey::BuiltIn(kind)),
            Self::Script(id) => Some(IndicatorKey::Script(id)),
            Self::Overlay(_) => None,
        }
    }
}

impl From<IndicatorKey> for Kind {
    fn from(key: IndicatorKey) -> Self {
        match key {
            IndicatorKey::BuiltIn(kind) => Self::BuiltIn(kind),
            IndicatorKey::Script(id) => Self::Script(id),
        }
    }
}

/// Which script's settings popover is up, as (chart id, instance id), so its legend row keeps its
/// controls showing meanwhile. Instance ids are per chart, so the chart has to be part of it.
fn open_script_popover_id() -> egui::Id {
    egui::Id::unique("open-script-popover")
}

pub fn set_open_script_popover(ctx: &egui::Context, script: Option<(u64, u64)>) {
    ctx.data_mut(|data| data.insert_temp(open_script_popover_id(), script));
}

pub(in crate::ui) fn open_script_popover(ctx: &egui::Context) -> Option<(u64, u64)> {
    ctx.data(|data| data.get_temp::<Option<(u64, u64)>>(open_script_popover_id()))
        .flatten()
}

impl BuiltIn {
    pub(in crate::ui) fn icon(self) -> Icon {
        match self {
            Self::Volume => Icon::BarChart,
            Self::Rsi => Icon::Waveform,
            Self::Ema => Icon::ChartUptrend,
            Self::Bollinger => Icon::Bands,
            Self::TrendFlips => Icon::Cycle,
        }
    }
}