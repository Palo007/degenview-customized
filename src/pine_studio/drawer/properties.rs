//! The Properties form of a strategy: the backtest settings a user can override for the preview
//! (capital, order size, commission, slippage, pyramiding, date range). It is a synthetic input
//! list shown with the same cards as a script's inputs; edits save as typed through
//! `PreviewState::set_property_values`. A value equal to the declared default is no override.

use crate::i18n::tr;
use crate::pine::compiler::program::{InputControl, InputDefinition, InputSchema, InputValue};
use crate::pine::inputs::values::InputValues;
use crate::pine::strategy::StrategyReport;
use crate::pine::strategy::{CommissionType, QuantityType, StrategySettings};
use crate::pine::syntax::token::ValueType;
use crate::pine_studio::ai::backtest::date_text;
use crate::pine_studio::inputs;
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
        display: crate::pine::outputs::DISPLAY_ALL,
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
/// How many bars the preview loads: the first Property of a strategy, and of an indicator too.
fn bars_definition() -> InputDefinition {
    let mut d = definition(
        BARS,
        tr!("Bars"),
        &tr!(
            "How many bars of history to load and run on, at most {max}. A From date below loads back to that day instead.",
            max = MAX_BARS
        ),
        tr!("History"),
        ValueType::Int,
        InputValue::Int(DEFAULT_BARS as i64),
    );
    d.min_value = Some(50.0);
    d.max_value = Some(MAX_BARS as f64);
    d
}

/// The Properties of an indicator: only the history the preview loads, as it has no backtest.
/// The same values as a strategy's, so a script keeps them when it turns into the other kind.
pub fn history_schema() -> InputSchema {
    InputSchema {
        inputs: vec![
            bars_definition(),
            definition(
                FROM,
                tr!("From"),
                &tr!(
                    "History loads back to this day (UTC), at most {max} bars. Empty loads the Bars count.",
                    max = MAX_BARS
                ),
                tr!("History"),
                ValueType::String,
                InputValue::String(String::new()),
            ),
        ],
    }
}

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
    let bars = bars_definition();
    let date = |id, title, tip| {
        definition(
            id,
            title,
            tip,
            tr!("Date range"),
            ValueType::String,
            InputValue::String(String::new()),
        )
    };
    InputSchema {
        inputs: vec![
            bars,
            float(
                INITIAL_CAPITAL,
                tr!("Initial capital"),
                tr!("Starting equity of the backtest."),
                tr!("Capital"),
                base.initial_capital,
            ),
            float(
                ORDER_SIZE,
                tr!("Order size"),
                tr!("How much each entry order buys or sells."),
                tr!("Orders"),
                base.quantity_value,
            ),
            choice(
                definition(
                    ORDER_SIZE_TYPE,
                    tr!("Order size type"),
                    tr!("What the order size counts."),
                    tr!("Orders"),
                    ValueType::String,
                    InputValue::String(quantity_name(base.quantity_type).into()),
                ),
                &[
                    ("fixed", tr!("Contracts")),
                    ("cash", tr!("Cash")),
                    ("percent_of_equity", "% of equity"),
                ],
            ),
            int(
                PYRAMIDING,
                tr!("Pyramiding"),
                tr!("How many entries in the same direction may be open at once."),
                tr!("Orders"),
                base.pyramiding,
            ),
            definition(
                FILL_ON_STANDARD_OHLC,
                tr!("Fill orders using standard OHLC"),
                tr!("Heikin Ashi charts: orders fill at the real market prices."),
                tr!("Orders"),
                ValueType::Bool,
                InputValue::Bool(base.fill_orders_on_standard_ohlc),
            ),
            float(
                COMMISSION,
                tr!("Commission"),
                tr!("The fee charged on each order."),
                tr!("Costs"),
                base.commission_value,
            ),
            choice(
                definition(
                    COMMISSION_TYPE,
                    tr!("Commission type"),
                    tr!("What the commission counts."),
                    tr!("Costs"),
                    ValueType::String,
                    InputValue::String(commission_name(base.commission_type).into()),
                ),
                &[
                    ("percent", tr!("% of order value")),
                    ("cash_per_order", tr!("Cash per order")),
                    ("cash_per_contract", tr!("Cash per contract")),
                ],
            ),
            int(
                SLIPPAGE,
                tr!("Slippage"),
                tr!("Adverse ticks on market and stop fills."),
                tr!("Costs"),
                base.slippage,
            ),
            date(
                FROM,
                tr!("From"),
                tr!(
                    "No new entries before this day (UTC), and history loads back to it (at most the Bars maximum). Empty is no limit."
                ),
            ),
            date(
                TO,
                tr!("To"),
                tr!("No new entries from this day on (UTC). Empty is no limit."),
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
        None => tr!(
            "Testing on {span} · {bars} bars (all loaded bars)",
            span = span,
            bars = report.times.len()
        ),
        Some(range) => tr!(
            "Testing on {from} – {to} · new entries only in this range, {bars} bars loaded",
            from = range.from.map_or_else(|| date_text(first), date_text),
            to = range.to.map_or_else(|| date_text(last), date_text),
            bars = report.times.len()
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
        tr!("Chart"),
        kit::size::CAPTION,
        kit::REGULAR,
        theme::text_secondary(),
    ));
    ui.add_space(4.0);
    let mut value = on;
    ui.horizontal(|ui| {
        kit::switch(ui, &mut value, tr!("Trades on chart"));
        ui.label(kit::text(
            tr!("Trades on chart"),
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
    show_schema(ui, &schema(base), values)
}

/// [`show`] for an indicator: the history alone.
pub fn show_history(ui: &mut Ui, values: &InputValues) -> Option<InputValues> {
    show_schema(ui, &history_schema(), values)
}

fn show_schema(ui: &mut Ui, schema: &InputSchema, values: &InputValues) -> Option<InputValues> {
    let edits = inputs::show_cards(ui, schema, values);
    if edits.is_empty() {
        return None;
    }
    let mut next = values.clone();
    for edit in edits {
        crate::pine::inputs::values::apply_edit(&mut next, schema, edit);
    }
    (next != *values).then_some(next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pine::inputs::values::InputEdit;
    use crate::pine_studio::properties::to_properties;

    #[test]
    fn an_indicator_has_only_the_history_it_loads() {
        let schema = history_schema();
        let ids: Vec<&str> = schema
            .inputs
            .iter()
            .map(|input| input.id.as_str())
            .collect();
        assert_eq!(ids, [BARS, FROM]);
        let mut values = InputValues::new();
        crate::pine::inputs::values::apply_edit(
            &mut values,
            &history_schema(),
            InputEdit::Set(BARS.into(), InputValue::Int(3_000)),
        );
        assert_eq!(
            crate::pine_studio::properties::History::of(&values).bars,
            3_000
        );
    }

    #[test]
    fn the_form_shows_the_declared_values_and_saves_only_changes() {
        let base = StrategySettings::default();
        let schema = schema(&base);
        assert_eq!(schema.inputs.len(), 11);
        let mut values = InputValues::new();
        crate::pine::inputs::values::apply_edit(
            &mut values,
            &schema,
            InputEdit::Set(
                INITIAL_CAPITAL.into(),
                InputValue::Float(base.initial_capital),
            ),
        );
        assert!(values.is_empty(), "the default is no override");
        crate::pine::inputs::values::apply_edit(
            &mut values,
            &schema,
            InputEdit::Set(COMMISSION.into(), InputValue::Float(0.1)),
        );
        crate::pine::inputs::values::apply_edit(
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
