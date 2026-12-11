//! The strategy Properties a user set for a script, kept as typed input values so the form can
//! reuse the input cards and the store can reuse `InputsStore`. An id that is absent is no
//! override: the script's own `strategy()` declaration applies.

use super::ai::backtest::parse_date;
use crate::pine::compiler::program::InputValue;
use crate::pine::inputs::values::InputValues;
use crate::pine::strategy::properties::{DateRange, StrategyProperties};
use crate::pine::strategy::{CommissionType, QuantityType};

pub const INITIAL_CAPITAL: &str = "initial_capital";
pub const ORDER_SIZE: &str = "order_size";
/// `fixed`, `cash` or `percent_of_equity`.
pub const ORDER_SIZE_TYPE: &str = "order_size_type";
pub const COMMISSION: &str = "commission";
/// `percent`, `cash_per_order` or `cash_per_contract`.
pub const COMMISSION_TYPE: &str = "commission_type";
/// Ticks, an Int.
pub const SLIPPAGE: &str = "slippage";
pub const PYRAMIDING: &str = "pyramiding";
/// A Bool: Heikin Ashi charts fill orders at the market's real prices.
pub const FILL_ON_STANDARD_OHLC: &str = "fill_on_standard_ohlc";
/// How many bars the preview loads (an Int); absent is [`DEFAULT_BARS`].
pub const BARS: &str = "bars";
pub const DEFAULT_BARS: usize = 5_000;
/// The fewest bars a From date loads, warm-up included (the fork's old default).
pub const MIN_FROM_BARS: usize = 500;
/// Bars before a `From` date that the indicators warm up on.
pub const WARM_UP_BARS: usize = 300;
/// The most bars the preview loads: a chart's full series, origin's longest history range.
pub const MAX_BARS: usize = degenview_market_core::market::history::FULL_CANDLES;
/// The Bars counts the Pine Studio bar offers (origin's history ranges). Properties takes any other.
pub const BAR_CHOICES: [usize; 4] = [MIN_FROM_BARS, DEFAULT_BARS, 20_000, MAX_BARS];
/// `YYYY-MM-DD`, UTC; an empty text is no limit.
pub const FROM: &str = "from";
/// `YYYY-MM-DD`, UTC, exclusive.
pub const TO: &str = "to";

fn number(values: &InputValues, id: &str) -> Option<f64> {
    match values.get(id)? {
        InputValue::Float(v) => Some(*v),
        InputValue::Int(v) => Some(*v as f64),
        _ => None,
    }
}

fn count(values: &InputValues, id: &str) -> Option<usize> {
    match values.get(id)? {
        InputValue::Int(v) => usize::try_from(*v).ok(),
        InputValue::Float(v) if *v >= 0.0 => Some(*v as usize),
        _ => None,
    }
}

fn flag(values: &InputValues, id: &str) -> Option<bool> {
    match values.get(id)? {
        InputValue::Bool(v) => Some(*v),
        _ => None,
    }
}

fn text<'a>(values: &'a InputValues, id: &str) -> Option<&'a str> {
    match values.get(id)? {
        InputValue::String(v) => Some(v.as_str()),
        _ => None,
    }
}

/// The overrides the saved values stand for; anything malformed is ignored.
pub fn to_properties(values: &InputValues) -> StrategyProperties {
    let from = text(values, FROM).and_then(parse_date);
    let to = text(values, TO).and_then(parse_date);
    StrategyProperties {
        initial_capital: number(values, INITIAL_CAPITAL).filter(|v| *v > 0.0),
        quantity_type: text(values, ORDER_SIZE_TYPE).and_then(|t| match t {
            "fixed" => Some(QuantityType::Fixed),
            "cash" => Some(QuantityType::Cash),
            "percent_of_equity" => Some(QuantityType::PercentOfEquity),
            _ => None,
        }),
        quantity_value: number(values, ORDER_SIZE).filter(|v| *v > 0.0),
        commission_type: text(values, COMMISSION_TYPE).and_then(|t| match t {
            "percent" => Some(CommissionType::Percent),
            "cash_per_order" => Some(CommissionType::CashPerOrder),
            "cash_per_contract" => Some(CommissionType::CashPerContract),
            _ => None,
        }),
        commission_value: number(values, COMMISSION).filter(|v| *v >= 0.0),
        slippage: count(values, SLIPPAGE),
        pyramiding: count(values, PYRAMIDING),
        fill_on_standard_ohlc: flag(values, FILL_ON_STANDARD_OHLC),
        date_range: (from.is_some() || to.is_some()).then_some(DateRange { from, to }),
    }
}

/// What history the preview loads: the Bars setting, and the From date that reaches further back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct History {
    pub bars: usize,
    pub from: Option<i64>,
}

impl History {
    /// The history the saved values ask for; a malformed Bars is the default.
    pub fn of(values: &InputValues) -> Self {
        Self {
            bars: count(values, BARS)
                .filter(|n| *n > 0)
                .map_or(DEFAULT_BARS, |n| n.min(MAX_BARS)),
            from: text(values, FROM).and_then(parse_date),
        }
    }

    /// How many bars of `bar_ms` to load at `now_ms`: back to `From` plus the warm-up when it is
    /// set, else Bars; at least [`MIN_FROM_BARS`] and at most [`MAX_BARS`].
    pub fn wanted(self, now_ms: i64, bar_ms: i64) -> usize {
        match self.from {
            Some(from) => {
                let span = (now_ms - from).max(0) / bar_ms.max(1);
                (usize::try_from(span).unwrap_or(MAX_BARS))
                    .saturating_add(WARM_UP_BARS)
                    .clamp(MIN_FROM_BARS, MAX_BARS)
            }
            None => self.bars,
        }
    }
}

/// `values` with Bars set to `bars`; the default is no override, so it is removed. From is kept.
pub fn with_bars(values: &InputValues, bars: usize) -> InputValues {
    let mut v = values.clone();
    if bars == DEFAULT_BARS {
        v.remove(BARS);
    } else {
        v.insert(BARS.into(), InputValue::Int(bars.min(MAX_BARS) as i64));
    }
    v
}

/// The saved values for some overrides: the inverse of [`to_properties`].
pub fn to_values(p: &StrategyProperties) -> InputValues {
    let mut v = InputValues::new();
    if let Some(x) = p.initial_capital {
        v.insert(INITIAL_CAPITAL.into(), InputValue::Float(x));
    }
    if let Some(x) = p.quantity_value {
        v.insert(ORDER_SIZE.into(), InputValue::Float(x));
    }
    if let Some(t) = p.quantity_type {
        let name = match t {
            QuantityType::Fixed => "fixed",
            QuantityType::Cash => "cash",
            QuantityType::PercentOfEquity => "percent_of_equity",
        };
        v.insert(ORDER_SIZE_TYPE.into(), InputValue::String(name.into()));
    }
    if let Some(x) = p.commission_value {
        v.insert(COMMISSION.into(), InputValue::Float(x));
    }
    if let Some(t) = p.commission_type {
        let name = match t {
            CommissionType::Percent => "percent",
            CommissionType::CashPerOrder => "cash_per_order",
            CommissionType::CashPerContract => "cash_per_contract",
        };
        v.insert(COMMISSION_TYPE.into(), InputValue::String(name.into()));
    }
    if let Some(x) = p.slippage {
        v.insert(SLIPPAGE.into(), InputValue::Int(x as i64));
    }
    if let Some(x) = p.pyramiding {
        v.insert(PYRAMIDING.into(), InputValue::Int(x as i64));
    }
    if let Some(x) = p.fill_on_standard_ohlc {
        v.insert(FILL_ON_STANDARD_OHLC.into(), InputValue::Bool(x));
    }
    if let Some(range) = &p.date_range {
        if let Some(from) = range.from {
            v.insert(
                FROM.into(),
                InputValue::String(super::ai::backtest::date_text(from)),
            );
        }
        if let Some(to) = range.to {
            v.insert(
                TO.into(),
                InputValue::String(super::ai::backtest::date_text(to)),
            );
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overrides_round_trip_through_values() {
        let p = StrategyProperties {
            initial_capital: Some(5000.0),
            quantity_type: Some(QuantityType::Cash),
            quantity_value: Some(100.0),
            commission_type: Some(CommissionType::CashPerOrder),
            commission_value: Some(1.5),
            slippage: Some(2),
            pyramiding: Some(3),
            fill_on_standard_ohlc: Some(true),
            date_range: Some(DateRange {
                from: parse_date("2024-01-02"),
                to: parse_date("2024-06-30"),
            }),
        };
        assert_eq!(to_properties(&to_values(&p)), p);
    }

    #[test]
    fn history_follows_bars_and_a_from_date() {
        let day = 86_400_000;
        let mut v = InputValues::new();
        assert_eq!(History::of(&v).wanted(0, day), DEFAULT_BARS);
        v.insert(BARS.into(), InputValue::Int(500));
        assert_eq!(History::of(&v).wanted(0, day), 500);
        v.insert(BARS.into(), InputValue::Int(1_000_000));
        assert_eq!(History::of(&v).wanted(0, day), MAX_BARS);
        v.insert(BARS.into(), InputValue::Int(0));
        assert_eq!(History::of(&v).bars, DEFAULT_BARS);
        // From wins: 1,000 days back is 1,000 + the warm-up, capped at the maximum.
        v.insert(FROM.into(), InputValue::String("2024-01-01".into()));
        let from = parse_date("2024-01-01").unwrap();
        assert_eq!(
            History::of(&v).wanted(from + 1_000 * day, day),
            1_000 + WARM_UP_BARS
        );
        assert_eq!(
            History::of(&v).wanted(from + 1_000_000 * day, day),
            MAX_BARS
        );
        assert_eq!(History::of(&v).wanted(from - day, day), MIN_FROM_BARS);
    }

    #[test]
    fn a_bar_choice_sets_bars_keeps_the_from_date_and_the_default_is_no_override() {
        let mut v = InputValues::new();
        v.insert(FROM.into(), InputValue::String("2024-01-01".into()));
        let longer = with_bars(&v, 20_000);
        assert_eq!(History::of(&longer).bars, 20_000);
        assert_eq!(longer.get(FROM), v.get(FROM), "From keeps working");
        let back = with_bars(&longer, DEFAULT_BARS);
        assert_eq!(back, v, "the default is no override");
        assert_eq!(History::of(&with_bars(&v, MAX_BARS)).bars, 99_000);
        assert_eq!(BAR_CHOICES, [500, 5_000, 20_000, 99_000]);
    }

    #[test]
    fn nothing_saved_is_no_override_and_junk_is_ignored() {
        assert!(to_properties(&InputValues::new()).is_none());
        let mut v = InputValues::new();
        v.insert(INITIAL_CAPITAL.into(), InputValue::Float(-1.0));
        v.insert(FROM.into(), InputValue::String("soon".into()));
        v.insert(COMMISSION_TYPE.into(), InputValue::String("x".into()));
        assert!(to_properties(&v).is_none());
    }
}
