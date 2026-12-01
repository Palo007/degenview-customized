//! The Properties form of a strategy: the backtest settings a user can override for the preview
//! (capital, order size, commission, slippage, pyramiding, date range). It is a synthetic input
//! list shown with the same cards as a script's inputs; edits save as typed through
//! `PreviewState::set_property_values`. A value equal to the declared default is no override.

use crate::pine::compiler::program::{InputControl, InputDefinition, InputSchema, InputValue};
use crate::pine::strategy::StrategyReport;
use crate::pine::strategy::{CommissionType, QuantityType, StrategySettings};
use crate::pine::syntax::token::ValueType;
use crate::pine_studio::ai::backtest::date_text;
use crate::pine_studio::inputs::{self, InputValues};
use crate::pine_studio::properties::{
    BARS, COMMISSION, COMMISSION_TYPE, DEFAULT_BARS, FILL_ON_STANDARD_OHLC, FROM, INITIAL_CAPITAL,
    MAX_BARS, ORDER_SIZE, ORDER_SIZE_TYPE, PYRAMIDING, SLIPPAGE, TO,
};
use crate::ui::{kit, theme};
use eframe::egui::Ui;

fn quantity_name(t: QuantityType) -> &'static str {
    match t {
        QuantityType::Fixed => "fixed",
        QuantityType::Cash => "cash",
        QuantityType::PercentOfEquity => "percent_of_equity",
    }
}

fn commission_name(t: CommissionType) -> &'static str {
    match t {
        CommissionType::Percent => "percent",
        CommissionType::CashPerOrder => "cash_per_order",
        CommissionType::CashPerContract => "cash_per_contract",
    }
}

fn definition(
    id: &str,
    title: &str,
    tooltip: &str,
    group: &str,
    kind: ValueType,
    default: InputValue,
) -> InputDefinition {
    InputDefinition {
        id: id.into(),
        kind,
        control: InputControl::Standard,
        default_value: default,
        title: Some(title.into()),
        tooltip: Some(tooltip.into()),
        group: Some(group.into()),
        inline: None,
        confirm: false,
        min_value: None,
        max_value: None,
        step: None,
        options: None,
        option_titles: None,
        active: None,
    }
}

fn choice(mut d: InputDefinition, choices: &[(&str, &str)]) -> InputDefinition {
    d.options = Some(
        choices
            .iter()
            .map(|(value, _)| InputValue::String((*value).into()))
            .collect(),
    );
    d.option_titles = Some(choices.iter().map(|(_, title)| (*title).into()).collect());
    d
}

/// The form's inputs. `base` is what the script declares (or the defaults), so a card shows the
/// value in force until the user changes it.
pub fn schema(base: &StrategySettings) -> InputSchema {
    let float = |id, title, tip, group, value: f64| {
        let mut d = definition(
            id,
            title,
            tip,
            group,
            ValueType::Float,
            InputValue::Float(value),
        );
        d.min_value = Some(0.0);
        d
    };
    let int = |id, title, tip, group, value: usize| {
        let mut d = definition(
            id,
            title,
            tip,
            group,
            ValueType::Int,
            InputValue::Int(value as i64),
        );
        d.min_value = Some(0.0);
        d
    };
    let bars = {
        let mut d = definition(
            BARS,
            "Bars",
            &format!(
                "How many bars of history to load and run on, at most {MAX_BARS}. A From date below loads back to that day instead."
            ),
            "History",
            ValueType::Int,
            InputValue::Int(DEFAULT_BARS as i64),
        );
        d.min_value = Some(50.0);
        d.max_value = Some(MAX_BARS as f64);
        d
    };
    let date = |id, title, tip| {
        definition(
            id,
            title,
            tip,
            "Date range",
            ValueType::String,
            InputValue::String(String::new()),
        )
    };
    InputSchema {
        inputs: vec![
            bars,
            float(
                INITIAL_CAPITAL,
                "Initial capital",
                "Starting equity of the backtest.",
                "Capital",
                base.initial_capital,
            ),
            float(
                ORDER_SIZE,
                "Order size",
                "How much each entry order buys or sells.",
                "Orders",
                base.quantity_value,
            ),
            choice(
                definition(
                    ORDER_SIZE_TYPE,
                    "Order size type",
                    "What the order size counts.",
                    "Orders",
                    ValueType::String,
                    InputValue::String(quantity_name(base.quantity_type).into()),
                ),
                &[
                    ("fixed", "Contracts"),
                    ("cash", "Cash"),
                    ("percent_of_equity", "% of equity"),
                ],
            ),
            int(
                PYRAMIDING,
                "Pyramiding",
                "How many entries in the same direction may be open at once.",
                "Orders",
                base.pyramiding,
            ),
            definition(
                FILL_ON_STANDARD_OHLC,
                "Fill orders using standard OHLC",
                "Heikin Ashi charts: orders fill at the real market prices.",
                "Orders",
                ValueType::Bool,
                InputValue::Bool(base.fill_orders_on_standard_ohlc),
            ),
            float(
                COMMISSION,
                "Commission",
                "The fee charged on each order.",
                "Costs",
                base.commission_value,
            ),
            choice(
                definition(
                    COMMISSION_TYPE,
                    "Commission type",
                    "What the commission counts.",
                    "Costs",
                    ValueType::String,
                    InputValue::String(commission_name(base.commission_type).into()),
                ),
                &[
                    ("percent", "% of order value"),
                    ("cash_per_order", "Cash per order"),
                    ("cash_per_contract", "Cash per contract"),
                ],
            ),
            int(
                SLIPPAGE,
                "Slippage",
                "Adverse ticks on market and stop fills.",
                "Costs",
                base.slippage,
            ),
            date(
                FROM,
                "From",
                "No new entries before this day (UTC), and history loads back to it (at most the Bars maximum). Empty is no limit.",
            ),
            date(
                TO,
                "To",
                "No new entries from this day on (UTC). Empty is no limit.",
            ),
        ],
    }
}

/// What the last run covered: every loaded bar, or the cut the From and To dates make. None when the
/// run has no bars.
pub fn range_text(report: &StrategyReport) -> Option<String> {
    let (first, last) = (*report.times.first()?, *report.times.last()?);
    let span = format!("{} \u{2013} {}", date_text(first), date_text(last));
    Some(match report.settings.date_range {
        None => format!(
            "Testing on {span} \u{b7} {} bars (all loaded bars)",
            report.times.len()
        ),
        Some(range) => format!(
            "Testing on {} \u{2013} {} \u{b7} new entries only in this range, {} bars loaded",
            range.from.map_or_else(|| date_text(first), date_text),
            range.to.map_or_else(|| date_text(last), date_text),
            report.times.len()
        ),
    })
}

/// The range as one gray line, no box, so it is not mistaken for a setting.
pub fn range_caption(ui: &mut Ui, report: &StrategyReport) {
    if let Some(text) = range_text(report) {
        ui.label(kit::text(
            &text,
            kit::size::CAPTION,
            kit::REGULAR,
            theme::text_secondary(),
        ));
    }
}

/// The "Chart" heading with the switch that draws each closed trade on the preview chart. Returns
/// the new state when it was flipped.
pub fn chart_section(ui: &mut Ui, on: bool) -> Option<bool> {
    ui.label(kit::text(
        "Chart",
        kit::size::CAPTION,
        kit::REGULAR,
        theme::text_secondary(),
    ));
    ui.add_space(4.0);
    let mut value = on;
    ui.horizontal(|ui| {
        kit::switch(ui, &mut value, "Trades on chart");
        ui.label(kit::text(
            "Trades on chart",
            kit::size::BODY,
            kit::REGULAR,
            theme::text_primary(),
        ));
    });
    (value != on).then_some(value)
}

/// Draws the form. Returns the values after an edit (equal to the defaults removed), or None
/// when nothing changed; the caller hands them to `set_property_values`.
pub fn show(ui: &mut Ui, base: &StrategySettings, values: &InputValues) -> Option<InputValues> {
    let schema = schema(base);
    let edits = inputs::show_cards(ui, &schema, values);
    if edits.is_empty() {
        return None;
    }
    let mut next = values.clone();
    for edit in edits {
        inputs::apply_edit(&mut next, &schema, edit);
    }
    (next != *values).then_some(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pine_studio::inputs::InputEdit;
    use crate::pine_studio::properties::to_properties;

    #[test]
    fn the_form_shows_the_declared_values_and_saves_only_changes() {
        let base = StrategySettings::default();
        let schema = schema(&base);
        assert_eq!(schema.inputs.len(), 11);
        let mut values = InputValues::new();
        inputs::apply_edit(
            &mut values,
            &schema,
            InputEdit::Set(
                INITIAL_CAPITAL.into(),
                InputValue::Float(base.initial_capital),
            ),
        );
        assert!(values.is_empty(), "the default is no override");
        inputs::apply_edit(
            &mut values,
            &schema,
            InputEdit::Set(COMMISSION.into(), InputValue::Float(0.1)),
        );
        inputs::apply_edit(
            &mut values,
            &schema,
            InputEdit::Set(FROM.into(), InputValue::String("2024-01-02".into())),
        );
        let p = to_properties(&values);
        assert_eq!(p.commission_value, Some(0.1));
        assert!(p.date_range.is_some_and(|r| r.from.is_some()));
        assert_eq!(p.slippage, None);
    }
}
