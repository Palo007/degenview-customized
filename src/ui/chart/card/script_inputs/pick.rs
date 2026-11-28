//! The clicks of an input pick: which step is next and what a click on the plot means.

use super::InputPickEnd;
use crate::model::PriceFormat;
use crate::pine::compiler::program::InputValue;
use crate::pine::inputs::pick::{Plan, Step, Want};
use crate::ui::chart::canvas::CanvasStyle;
use crate::ui::chart::card::crosshair::{
    paint_price_tag, paint_time_tag, price_tag_rect, time_tag_rect,
};
use crate::ui::chart::card::{View, overlay};
use crate::ui::theme;
use eframe::egui::{Painter, Pos2, Rect, Stroke};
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

/// The pointer's marker while a step is asked: a line at the hovered bar for a time, one at the
/// pointer's height for a price, a ring where they cross for a point, and the axis tags that name
/// them. `x` is the hovered bar's centre (none over blank space).
#[allow(clippy::too_many_arguments)]
pub(in crate::ui::chart::card) fn paint_marker(
    painter: &Painter,
    plot: Rect,
    rect: Rect,
    style: &CanvasStyle,
    want: Want,
    x: Option<f32>,
    y: f32,
    time_text: Option<&str>,
    price_text: &str,
) {
    let line = Stroke::new(1.0, theme::with_alpha_byte(theme::text_secondary(), 110));
    let clipped = painter.with_clip_rect(plot);
    let shows_time = want != Want::Price;
    let shows_price = want != Want::Time;
    if let (true, Some(x)) = (shows_time, x) {
        clipped.line_segment(
            [Pos2::new(x, plot.top()), Pos2::new(x, plot.bottom())],
            line,
        );
        if let Some(text) = time_text {
            let tag = time_tag_rect(plot, rect, x, style);
            paint_time_tag(
                painter,
                tag,
                text,
                style,
                theme::text_secondary(),
                theme::surface(),
            );
        }
    }
    if shows_price {
        clipped.line_segment(
            [Pos2::new(plot.left(), y), Pos2::new(plot.right(), y)],
            line,
        );
        let tag = price_tag_rect(plot, rect, y, style);
        paint_price_tag(
            painter,
            tag,
            price_text,
            style,
            theme::text_secondary(),
            theme::surface(),
        );
    }
    if let (Want::Point, Some(x)) = (want, x) {
        clipped.circle(
            Pos2::new(x, y),
            5.0,
            theme::surface(),
            Stroke::new(1.5, theme::text_primary()),
        );
    }
}
