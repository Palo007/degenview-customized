//! The clicks of an input pick: which step is next and what a click on the plot means.

use super::InputPickEnd;
use crate::model::PriceFormat;
use crate::pine::compiler::program::InputValue;
use crate::pine::inputs::pick::{Plan, Step, Want};
use crate::ui::chart::card::{View, overlay};
use eframe::egui::{Pos2, Rect};
use std::collections::HashMap;

/// A pick under way: the plan, the step asked now and the values taken so far.
pub(in crate::ui::chart::card) struct InputPick {
    plan: Plan,
    next: usize,
    values: HashMap<String, InputValue>,
}

/// What a click on the plot says: the bar's open time (none over blank space) and the price.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::ui::chart::card) struct PickClick {
    pub time_ms: Option<i64>,
    pub price: f64,
}

impl InputPick {
    pub(in crate::ui::chart::card) fn new(plan: Plan) -> Self {
        Self {
            plan,
            next: 0,
            values: HashMap::new(),
        }
    }

    pub(in crate::ui::chart::card) fn step(&self) -> &Step {
        &self.plan.steps[self.next.min(self.plan.steps.len().saturating_sub(1))]
    }

    /// The step asked now, from 1, and how many there are.
    pub(in crate::ui::chart::card) fn position(&self) -> (usize, usize) {
        (self.next + 1, self.plan.steps.len())
    }

    /// Takes a click for the current step; `Done` once the last step has its values. A time or
    /// point step ignores a click over blank space.
    pub(in crate::ui::chart::card) fn take(&mut self, click: PickClick) -> Option<InputPickEnd> {
        let step = self.plan.steps.get(self.next)?;
        let time = match step.want {
            Want::Price => None,
            Want::Time | Want::Point => Some(click.time_ms?),
        };
        let price = match step.want {
            Want::Time => None,
            Want::Price | Want::Point => Some(click.price),
        };
        self.values.extend(step.values(time, price));
        self.next += 1;
        (self.next >= self.plan.steps.len())
            .then(|| InputPickEnd::Done(std::mem::take(&mut self.values)))
    }
}

/// What a click at `pointer` picks: nothing outside the plot. The bar is found as the chart's
/// other bar picks do; the price is the one the chart shows at that height, at its precision.
pub(in crate::ui::chart::card) fn click_at(
    pointer: Pos2,
    plot: Rect,
    view: &View,
    format: PriceFormat,
    time_of: &dyn Fn(usize) -> i64,
) -> Option<PickClick> {
    if !plot.contains(pointer) {
        return None;
    }
    let time_ms = overlay::candle_at(
        pointer.x,
        plot.left(),
        view.slot_width,
        view.lead,
        view.start,
        view.end,
    )
    .map(time_of);
    let price = view.scale.price(pointer.y);
    let price = format.plain(price).parse::<f64>().unwrap_or(price);
    Some(PickClick { time_ms, price })
}
