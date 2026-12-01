//! User overrides of a strategy's properties: what the Properties form and the backtest tool set
//! on top of the `strategy()` declaration. Every field is optional; `None` keeps the script's own.

use super::{CommissionType, QuantityType, StrategySettings};

/// A window of bar open times, in milliseconds. `from` is inclusive, `to` is exclusive.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DateRange {
    pub from: Option<i64>,
    pub to: Option<i64>,
}

impl DateRange {
    pub fn contains(&self, time: i64) -> bool {
        self.from.is_none_or(|from| time >= from) && self.to.is_none_or(|to| time < to)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StrategyProperties {
    pub initial_capital: Option<f64>,
    pub quantity_type: Option<QuantityType>,
    pub quantity_value: Option<f64>,
    pub commission_type: Option<CommissionType>,
    pub commission_value: Option<f64>,
    pub slippage: Option<usize>,
    pub pyramiding: Option<usize>,
    /// Heikin Ashi charts: fill orders at the market's real prices.
    pub fill_on_standard_ohlc: Option<bool>,
    pub date_range: Option<DateRange>,
}

impl StrategyProperties {
    /// No override at all.
    pub const NONE: Self = Self {
        initial_capital: None,
        quantity_type: None,
        quantity_value: None,
        commission_type: None,
        commission_value: None,
        slippage: None,
        pyramiding: None,
        fill_on_standard_ohlc: None,
        date_range: None,
    };

    #[cfg(test)]
    pub fn is_none(&self) -> bool {
        *self == Self::NONE
    }

    /// Writes every set field over `settings`.
    pub fn apply(&self, settings: &mut StrategySettings) {
        if let Some(v) = self.initial_capital {
            settings.initial_capital = v;
        }
        if let Some(v) = self.quantity_type {
            settings.quantity_type = v;
        }
        if let Some(v) = self.quantity_value {
            settings.quantity_value = v;
        }
        if let Some(v) = self.commission_type {
            settings.commission_type = v;
        }
        if let Some(v) = self.commission_value {
            settings.commission_value = v;
        }
        if let Some(v) = self.slippage {
            settings.slippage = v;
        }
        if let Some(v) = self.pyramiding {
            settings.pyramiding = v;
        }
        if let Some(v) = self.fill_on_standard_ohlc {
            settings.fill_orders_on_standard_ohlc = v;
        }
        if let Some(v) = self.date_range {
            settings.date_range = Some(v);
        }
    }

    /// `self` with the fields of `over` laid on top: a field `over` sets wins.
    pub fn merged(&self, over: &Self) -> Self {
        Self {
            initial_capital: over.initial_capital.or(self.initial_capital),
            quantity_type: over.quantity_type.or(self.quantity_type),
            quantity_value: over.quantity_value.or(self.quantity_value),
            commission_type: over.commission_type.or(self.commission_type),
            commission_value: over.commission_value.or(self.commission_value),
            slippage: over.slippage.or(self.slippage),
            pyramiding: over.pyramiding.or(self.pyramiding),
            fill_on_standard_ohlc: over.fill_on_standard_ohlc.or(self.fill_on_standard_ohlc),
            date_range: over.date_range.or(self.date_range),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn none_changes_nothing() {
        let mut s = StrategySettings::default();
        StrategyProperties::NONE.apply(&mut s);
        assert_eq!(s, StrategySettings::default());
        assert!(StrategyProperties::NONE.is_none());
    }

    #[test]
    fn apply_overrides_only_set_fields() {
        let mut s = StrategySettings::default();
        let p = StrategyProperties {
            initial_capital: Some(5_000.0),
            pyramiding: Some(3),
            date_range: Some(DateRange {
                from: Some(10),
                to: None,
            }),
            ..StrategyProperties::NONE
        };
        p.apply(&mut s);
        assert_eq!(s.initial_capital, 5_000.0);
        assert_eq!(s.pyramiding, 3);
        assert_eq!(s.commission_value, 0.0);
        assert_eq!(s.date_range, p.date_range);
    }

    #[test]
    fn standard_ohlc_override_applies_over_the_declaration() {
        let mut s = StrategySettings {
            fill_orders_on_standard_ohlc: true,
            ..StrategySettings::default()
        };
        StrategyProperties::NONE.apply(&mut s);
        assert!(
            s.fill_orders_on_standard_ohlc,
            "no override keeps the script's"
        );
        let off = StrategyProperties {
            fill_on_standard_ohlc: Some(false),
            ..StrategyProperties::NONE
        };
        off.apply(&mut s);
        assert!(!s.fill_orders_on_standard_ohlc);
        let on = StrategyProperties {
            fill_on_standard_ohlc: Some(true),
            ..StrategyProperties::NONE
        };
        on.apply(&mut s);
        assert!(s.fill_orders_on_standard_ohlc);
        assert_eq!(off.merged(&on).fill_on_standard_ohlc, Some(true));
    }

    #[test]
    fn merged_prefers_the_overlay() {
        let a = StrategyProperties {
            slippage: Some(1),
            pyramiding: Some(2),
            ..StrategyProperties::NONE
        };
        let b = StrategyProperties {
            slippage: Some(5),
            ..StrategyProperties::NONE
        };
        let m = a.merged(&b);
        assert_eq!(m.slippage, Some(5));
        assert_eq!(m.pyramiding, Some(2));
    }

    #[test]
    fn date_range_bounds() {
        let r = DateRange {
            from: Some(10),
            to: Some(20),
        };
        assert!(!r.contains(9) && r.contains(10) && r.contains(19) && !r.contains(20));
    }
}
