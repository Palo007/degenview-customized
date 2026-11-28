//! How orders and positions look and behave on charts (Settings ▸ Trading). One value for every
//! venue: the paper account and each broker read the same choices. Local (`trading.chart` is
//! never synced): what a chart shows is a matter for this Mac.

use serde::{Deserialize, Serialize};

pub const KEY: &str = "trading.chart";

/// `trading.orderSizes`: the last size used per market (instrument key to size). Local.
pub const ORDER_SIZES_KEY: &str = "trading.orderSizes";

/// The size a quick order uses when the market has no remembered one.
pub const DEFAULT_ORDER_SIZE: f64 = 1.0;

/// A size as a quick-order row writes it: `1K`, `2.5K`, `1M`; below a thousand as it is.
pub fn compact_size(size: f64) -> String {
    fn trimmed(value: f64) -> String {
        let text = format!("{value:.2}");
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
    let magnitude = size.abs();
    if magnitude >= 1_000_000.0 {
        format!("{}M", trimmed(size / 1_000_000.0))
    } else if magnitude >= 1_000.0 {
        format!("{}K", trimmed(size / 1_000.0))
    } else if magnitude >= 1.0 {
        trimmed(size)
    } else {
        let text = format!("{size:.8}");
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

/// Whether a size can be ordered.
pub fn valid_size(size: f64) -> bool {
    size.is_finite() && size > 0.0
}

/// When the buttons on a position or order line are drawn.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub enum ControlsVisibility {
    #[default]
    OnHover,
    Always,
}

impl ControlsVisibility {
    pub const ALL: [Self; 2] = [Self::OnHover, Self::Always];

    pub fn title(self) -> &'static str {
        match self {
            Self::OnHover => "Visible on mouse over",
            Self::Always => "Always visible",
        }
    }
}

/// How a profit or loss is written on a line.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub enum PnlMode {
    #[default]
    Money,
    Ticks,
    Percent,
}

impl PnlMode {
    pub const ALL: [Self; 3] = [Self::Money, Self::Ticks, Self::Percent];

    pub fn title(self) -> &'static str {
        match self {
            Self::Money => "Money",
            Self::Ticks => "Ticks",
            Self::Percent => "Percent",
        }
    }
}

/// Where the pills of positions and orders sit along the chart.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Deserialize, Serialize)]
pub enum Alignment {
    Left,
    Center,
    #[default]
    Right,
}

impl Alignment {
    pub const ALL: [Self; 3] = [Self::Left, Self::Center, Self::Right];

    pub fn title(self) -> &'static str {
        match self {
            Self::Left => "Left",
            Self::Center => "Center",
            Self::Right => "Right",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct ChartTradingPrefs {
    /// SELL and BUY buttons on the chart.
    pub buy_sell_buttons: bool,
    /// Paper orders placed, changed and cancelled from the chart without the ticket. A live order
    /// still follows its broker's confirmation settings. On by default.
    pub one_click: bool,
    /// The size a quick order from the chart uses on a market where none was used before.
    pub default_order_size: f64,
    /// Live trading notices: only orders a broker rejected.
    pub rejections_only: bool,
    /// Position and order lines on the chart.
    pub positions_and_orders: bool,
    /// The Reverse button on a position line.
    pub reverse_button: bool,
    pub controls: ControlsVisibility,
    /// The profit or loss on a position line; `None` hides it.
    pub pnl_positions: Option<PnlMode>,
    /// The profit or loss on a take profit or stop loss line; `None` hides it.
    pub pnl_brackets: Option<PnlMode>,
    /// Price lines run across the whole chart width.
    pub extended_lines: bool,
    pub alignment: Alignment,
}

impl Default for ChartTradingPrefs {
    fn default() -> Self {
        Self {
            buy_sell_buttons: true,
            one_click: true,
            default_order_size: DEFAULT_ORDER_SIZE,
            rejections_only: false,
            positions_and_orders: true,
            reverse_button: true,
            controls: ControlsVisibility::OnHover,
            pnl_positions: Some(PnlMode::Money),
            pnl_brackets: Some(PnlMode::Money),
            extended_lines: true,
            alignment: Alignment::Right,
        }
    }
}

impl ChartTradingPrefs {
    /// The "Profit and loss value" master switch: on while either value is shown.
    pub fn pnl_shown(&self) -> bool {
        self.pnl_positions.is_some() || self.pnl_brackets.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_are_the_documented_ones() {
        let prefs = ChartTradingPrefs::default();
        assert!(prefs.buy_sell_buttons && prefs.positions_and_orders && prefs.reverse_button);
        assert!(prefs.extended_lines && prefs.pnl_shown());
        assert!(prefs.one_click && !prefs.rejections_only);
        assert_eq!(prefs.default_order_size, 1.0);
        assert_eq!(prefs.controls, ControlsVisibility::OnHover);
        assert_eq!(prefs.pnl_positions, Some(PnlMode::Money));
        assert_eq!(prefs.pnl_brackets, Some(PnlMode::Money));
        assert_eq!(prefs.alignment, Alignment::Right);
    }

    #[test]
    fn a_value_saved_without_fields_gets_the_defaults() {
        let saved: ChartTradingPrefs = serde_json::from_str("{}").unwrap();
        assert_eq!(saved, ChartTradingPrefs::default());
        let partial: ChartTradingPrefs = serde_json::from_str(r#"{"one_click":true}"#).unwrap();
        assert!(partial.one_click && partial.buy_sell_buttons);
        let off: ChartTradingPrefs = serde_json::from_str(r#"{"one_click":false}"#).unwrap();
        assert!(!off.one_click, "a stored false stays false");
    }

    #[test]
    fn sizes_are_written_compactly() {
        assert_eq!(compact_size(1000.0), "1K");
        assert_eq!(compact_size(2500.0), "2.5K");
        assert_eq!(compact_size(1_000_000.0), "1M");
        assert_eq!(compact_size(1.0), "1");
        assert_eq!(compact_size(0.5), "0.5");
        assert_eq!(compact_size(0.00012), "0.00012");
        assert_eq!(compact_size(12.5), "12.5");
        assert!(valid_size(1.0) && !valid_size(0.0) && !valid_size(f64::NAN));
    }

    #[test]
    fn a_choice_survives_a_round_trip() {
        let prefs = ChartTradingPrefs {
            one_click: true,
            controls: ControlsVisibility::Always,
            pnl_positions: Some(PnlMode::Percent),
            pnl_brackets: None,
            alignment: Alignment::Center,
            ..Default::default()
        };
        let text = serde_json::to_string(&prefs).unwrap();
        assert_eq!(
            serde_json::from_str::<ChartTradingPrefs>(&text).unwrap(),
            prefs
        );
    }

    #[test]
    fn the_pnl_switch_follows_the_two_values() {
        let positions_hidden = ChartTradingPrefs {
            pnl_positions: None,
            ..Default::default()
        };
        assert!(positions_hidden.pnl_shown());
        let both_hidden = ChartTradingPrefs {
            pnl_brackets: None,
            ..positions_hidden
        };
        assert!(!both_hidden.pnl_shown());
    }
}
