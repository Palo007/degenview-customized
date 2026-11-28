//! What a position line says on a chart: its profit or loss in the user's chosen unit, and where
//! the label sits along the plot. Pure; the choices come from Settings ▸ Trading.

use crate::model::paper::PaperCurrency;
use crate::model::paper::format::{amount, round_half_even};

/// The unit a profit or loss is written in.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PnlUnit {
    Money,
    Ticks,
    Percent,
}

/// Where along the plot a label sits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LabelSide {
    Left,
    Center,
    Right,
}

const LABEL_MARGIN: f32 = 8.0;

/// The label's text: the sign is always shown, zero has none. `pnl_money` is the open profit in
/// the account currency; ticks and percent are worked out from `entry`, `price` and the sign of
/// `signed_qty` (a short gains when the price falls).
pub fn pnl_text(
    unit: PnlUnit,
    pnl_money: f64,
    entry: f64,
    price: f64,
    signed_qty: f64,
    tick: f64,
    currency: PaperCurrency,
) -> String {
    let direction = if signed_qty < 0.0 { -1.0 } else { 1.0 };
    let (value, body) = match unit {
        PnlUnit::Money => (
            pnl_money,
            format!("{} {}", amount(pnl_money, currency), currency.code()),
        ),
        PnlUnit::Ticks => {
            let ticks = if tick > 0.0 && tick.is_finite() {
                round_half_even((price - entry) * direction / tick, 0)
            } else {
                0.0
            };
            (ticks, format!("{} ticks", ticks.abs()))
        }
        PnlUnit::Percent => {
            let percent = if entry > 0.0 && entry.is_finite() {
                round_half_even((price - entry) * direction / entry * 100.0, 2)
            } else {
                0.0
            };
            (percent, format!("{:.2}%", percent.abs()))
        }
    };
    // A value that rounds to zero has no sign.
    let is_zero = !body.chars().any(|c| c.is_ascii_digit() && c != '0');
    let sign = match value {
        v if is_zero || v == 0.0 => "",
        v if v > 0.0 => "+",
        _ => "-",
    };
    format!("{sign}{body}")
}

/// The left edge of a label `width` wide on a plot from `plot_left` to `plot_right`.
pub fn label_x(side: LabelSide, plot_left: f32, plot_right: f32, width: f32) -> f32 {
    match side {
        LabelSide::Left => plot_left + LABEL_MARGIN,
        LabelSide::Center => (plot_left + plot_right - width) / 2.0,
        LabelSide::Right => plot_right - width - LABEL_MARGIN,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const USD: PaperCurrency = PaperCurrency::Usd;

    #[test]
    fn money_shows_its_sign_and_the_currency_code() {
        assert_eq!(
            pnl_text(PnlUnit::Money, 4.0, 1.0, 1.0, 1.0, 0.01, USD),
            "+4.00 USD"
        );
        assert_eq!(
            pnl_text(PnlUnit::Money, -1234.5, 1.0, 1.0, 1.0, 0.01, USD),
            "-1,234.50 USD"
        );
        assert_eq!(
            pnl_text(PnlUnit::Money, 0.0, 1.0, 1.0, 1.0, 0.01, USD),
            "0.00 USD"
        );
        assert_eq!(
            pnl_text(PnlUnit::Money, -0.001, 1.0, 1.0, 1.0, 0.01, USD),
            "0.00 USD"
        );
    }

    #[test]
    fn ticks_follow_the_side() {
        assert_eq!(
            pnl_text(PnlUnit::Ticks, 0.0, 100.0, 100.12, 1.0, 0.01, USD),
            "+12 ticks"
        );
        assert_eq!(
            pnl_text(PnlUnit::Ticks, 0.0, 100.0, 100.12, -1.0, 0.01, USD),
            "-12 ticks"
        );
        assert_eq!(
            pnl_text(PnlUnit::Ticks, 0.0, 100.0, 100.0, 1.0, 0.01, USD),
            "0 ticks"
        );
        assert_eq!(
            pnl_text(PnlUnit::Ticks, 0.0, 100.0, 101.0, 1.0, 0.0, USD),
            "0 ticks"
        );
    }

    #[test]
    fn percent_is_of_the_entry() {
        assert_eq!(
            pnl_text(PnlUnit::Percent, 0.0, 6.474, 6.478, 1.0, 0.001, USD),
            "+0.06%"
        );
        assert_eq!(
            pnl_text(PnlUnit::Percent, 0.0, 100.0, 99.0, 1.0, 0.01, USD),
            "-1.00%"
        );
        assert_eq!(
            pnl_text(PnlUnit::Percent, 0.0, 100.0, 99.0, -1.0, 0.01, USD),
            "+1.00%"
        );
        assert_eq!(
            pnl_text(PnlUnit::Percent, 0.0, 100.0, 100.0, 1.0, 0.01, USD),
            "0.00%"
        );
    }

    #[test]
    fn the_label_sits_where_the_alignment_says() {
        assert_eq!(label_x(LabelSide::Left, 10.0, 510.0, 100.0), 18.0);
        assert_eq!(label_x(LabelSide::Center, 10.0, 510.0, 100.0), 210.0);
        assert_eq!(label_x(LabelSide::Right, 10.0, 510.0, 100.0), 402.0);
    }
}
