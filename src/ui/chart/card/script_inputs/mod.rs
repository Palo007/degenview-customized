//! A chart asking for an indicator's interactive inputs with clicks: the picks that follow adding
//! a script whose `confirm` time and price inputs mean "choose it on the chart".

use super::*;
use crate::pine::compiler;
use crate::pine::inputs::pick::Plan;
use crate::pine::syntax::token::Limits;
use crate::store::scripts::registry::LibraryRegistry;

mod handles;
mod note;
mod pick;

pub(super) use handles::show as show_handles;
pub(super) use handles::{HandleMove, HandleSet};
pub(super) use pick::{InputPick, PickClick, click_at, paint_marker};

/// Shows the note bar of `pick`'s current step; true when Cancel was clicked.
pub(super) fn show_note(ctx: &egui::Context, chart_id: u64, plot: Rect, pick: &InputPick) -> bool {
    note::show(ctx, chart_id, plot, pick.step(), pick.position())
}

#[cfg(test)]
mod tests;

/// How an input pick ended.
#[derive(Clone, Debug, PartialEq)]
pub enum InputPickEnd {
    /// Every step was clicked: the input values to set, by input id.
    Done(HashMap<String, InputValue>),
    Cancelled,
}

/// A source's interactive inputs, compiled once on the UI thread, as the settings dialog does.
pub fn input_plan(source: &str) -> Plan {
    let program = compiler::compile(source, Limits::default(), &LibraryRegistry);
    Plan::of(&program.input_schema)
}

impl ChartCard {
    /// Starts asking for `plan`'s steps, one click each. The indicator selection is dropped: a
    /// pick holds the chart.
    pub fn begin_input_pick(&mut self, plan: Plan) {
        self.selected_indicator = None;
        self.input_pick = Some(InputPick::new(plan));
    }

    pub fn cancel_input_pick(&mut self) {
        self.input_pick = None;
    }

    #[cfg(test)]
    pub fn is_picking_inputs(&self) -> bool {
        self.input_pick.is_some()
    }

    /// The step under way (1-based) and how many there are.
    #[cfg(test)]
    pub fn input_pick_position(&self) -> Option<(usize, usize)> {
        self.input_pick.as_ref().map(InputPick::position)
    }
}
