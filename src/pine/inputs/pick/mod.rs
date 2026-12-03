//! Which `confirm` inputs a chart asks for with a click, and in what order. The same steps are the
//! drag handles of a selected script.

use std::collections::HashMap;

use crate::pine::compiler::program::{InputControl, InputDefinition, InputSchema, InputValue};
use crate::pine::syntax::token::ValueType;

/// What one step asks the user to click.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Want {
    Time,
    Price,
    Point,
}

/// One click: a time, a price, or both together (a point).
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub want: Want,
    /// Input id of the time input.
    pub time: Option<String>,
    /// Input id of the price input.
    pub price: Option<String>,
    pub title: String,
    pub tooltip: Option<String>,
    pub time_default: Option<i64>,
    pub price_default: Option<f64>,
}

/// The clicks a script asks for when it is added.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub steps: Vec<Step>,
    /// A `confirm` input that is not a time or a price: the settings open after the add.
    pub opens_settings: bool,
}

fn is_time(input: &InputDefinition) -> bool {
    input.confirm && input.kind == ValueType::Time
}

fn is_price(input: &InputDefinition) -> bool {
    input.confirm && input.control == InputControl::Price
}

fn title_of(input: &InputDefinition) -> String {
    input.title.clone().unwrap_or_else(|| input.id.clone())
}

fn time_default(input: &InputDefinition) -> Option<i64> {
    match input.default_value {
        InputValue::Int(v) => Some(v),
        _ => None,
    }
}

fn price_default(input: &InputDefinition) -> Option<f64> {
    match input.default_value {
        InputValue::Float(v) => Some(v),
        InputValue::Int(v) => Some(v as f64),
        _ => None,
    }
}

impl Plan {
    pub fn of(schema: &InputSchema) -> Self {
        // (declaration position, step)
        let mut found: Vec<(usize, Step)> = Vec::new();
        let mut opens_settings = false;
        // Inputs of one inline id that still wait for a partner: (position of the time or price).
        let mut waiting_time: HashMap<&str, Vec<usize>> = HashMap::new();
        let mut waiting_price: HashMap<&str, Vec<usize>> = HashMap::new();
        let mut inline_order: Vec<&str> = Vec::new();
        let mut singles: Vec<usize> = Vec::new();
        for (at, input) in schema.inputs.iter().enumerate() {
            let time = is_time(input);
            let price = is_price(input);
            if !time && !price {
                opens_settings |= input.confirm;
                continue;
            }
            match input.inline.as_deref().filter(|inline| !inline.is_empty()) {
                Some(inline) => {
                    if !inline_order.contains(&inline) {
                        inline_order.push(inline);
                    }
                    let waiting = if time {
                        &mut waiting_time
                    } else {
                        &mut waiting_price
                    };
                    waiting.entry(inline).or_default().push(at);
                }
                None => singles.push(at),
            }
        }
        for at in singles {
            let input = &schema.inputs[at];
            found.push((at, Self::single(input)));
        }
        for inline in inline_order {
            let times = waiting_time.remove(inline).unwrap_or_default();
            let prices = waiting_price.remove(inline).unwrap_or_default();
            let paired = times.len().min(prices.len());
            for n in 0..paired {
                let (t, p) = (&schema.inputs[times[n]], &schema.inputs[prices[n]]);
                found.push((
                    times[n].min(prices[n]),
                    Step {
                        want: Want::Point,
                        time: Some(t.id.clone()),
                        price: Some(p.id.clone()),
                        title: title_of(t),
                        tooltip: t.tooltip.clone().or_else(|| p.tooltip.clone()),
                        time_default: time_default(t),
                        price_default: price_default(p),
                    },
                ));
            }
            for &at in times.iter().skip(paired).chain(prices.iter().skip(paired)) {
                found.push((at, Self::single(&schema.inputs[at])));
            }
        }
        found.sort_by_key(|(at, _)| *at);
        Self {
            steps: found.into_iter().map(|(_, step)| step).collect(),
            opens_settings,
        }
    }

    fn single(input: &InputDefinition) -> Step {
        let time = is_time(input);
        Step {
            want: if time { Want::Time } else { Want::Price },
            time: time.then(|| input.id.clone()),
            price: (!time).then(|| input.id.clone()),
            title: title_of(input),
            tooltip: input.tooltip.clone(),
            time_default: if time { time_default(input) } else { None },
            price_default: if time { None } else { price_default(input) },
        }
    }
}

impl Step {
    /// The time and price this step holds now: an override of the right shape, else the default.
    pub fn current(&self, overrides: &HashMap<String, InputValue>) -> (Option<i64>, Option<f64>) {
        let time = self.time.as_ref().and_then(|id| match overrides.get(id) {
            Some(InputValue::Int(v)) => Some(*v),
            _ => None,
        });
        let price = self.price.as_ref().and_then(|id| match overrides.get(id) {
            Some(InputValue::Float(v)) => Some(*v),
            _ => None,
        });
        (time.or(self.time_default), price.or(self.price_default))
    }

    /// The input values a click (or a drag) sets.
    pub fn values(&self, time_ms: Option<i64>, price: Option<f64>) -> Vec<(String, InputValue)> {
        let mut out = Vec::new();
        if let (Some(id), Some(ms)) = (&self.time, time_ms) {
            out.push((id.clone(), InputValue::Int(ms)));
        }
        if let (Some(id), Some(value)) = (&self.price, price) {
            out.push((id.clone(), InputValue::Float(value)));
        }
        out
    }
}

#[cfg(test)]
mod tests;
