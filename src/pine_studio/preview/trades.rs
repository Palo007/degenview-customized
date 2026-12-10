//! The strategy's closed trades as read-only position tools on the preview chart.
//!
//! Each trade is a long or short position drawing from its entry bar to its exit bar: the zone
//! that happened (to the exit price), and, when `strategy.exit` gave one, the level that was not
//! hit. Without that level the missing side sits at the entry price, a zero-height zone. The
//! drawings are rebuilt only when the report, the shown range or the focused trade changes, and
//! only for trades that overlap the bars on screen. They are never stored, selected or synced:
//! the chart's drawing layer paints them from `DrawingFrame::readonly` and never hit-tests them.
//! Their stats tags show on selection only, and nothing selects them, so no tag shows numbers
//! sized for a hypothetical position instead of the trade's own.

use crate::model::drawings::style::DrawingStyle;
use crate::model::forecast::position::Side;
use crate::model::{Anchor, Drawing, Geometry};
use crate::pine::strategy::{StrategyReport, Trade};

/// Ids of these drawings start here, far above any stored drawing's.
const FIRST_ID: u64 = 1 << 62;
/// The zone's alpha: the chart tool's own, and a stronger one for the trade clicked in the list.
const ALPHA: u8 = 51;
const ALPHA_FOCUS: u8 = 110;

/// What the drawings were built for.
#[derive(Clone, Debug, PartialEq)]
struct Key {
    trades: usize,
    last_exit: i64,
    capital: u64,
    focus: Option<(i64, i64)>,
    span: (i64, i64),
}

/// The drawings last built, kept while nothing they depend on changes.
#[derive(Default)]
pub struct Cache {
    key: Option<Key>,
    drawings: Vec<Drawing>,
}

impl Cache {
    /// The drawings of the closed trades that overlap `span` (the open times of the first and
    /// last bar on screen).
    pub fn drawings(
        &mut self,
        report: &StrategyReport,
        span: (i64, i64),
        focus: Option<(i64, i64)>,
    ) -> &[Drawing] {
        let key = Key {
            trades: report.trades.len(),
            last_exit: report.trades.last().map_or(0, |trade| trade.exit_time),
            capital: report.settings.initial_capital.to_bits(),
            focus,
            span,
        };
        if self.key.as_ref() != Some(&key) {
            self.drawings = visible(&report.trades, span, focus, report.settings.initial_capital);
            self.key = Some(key);
        }
        &self.drawings
    }
}

/// The position drawings of the trades in `trades` that overlap `span`.
pub fn visible(
    trades: &[Trade],
    span: (i64, i64),
    focus: Option<(i64, i64)>,
    capital: f64,
) -> Vec<Drawing> {
    trades
        .iter()
        .enumerate()
        .filter(|(_, trade)| {
            trade.entry_time <= span.1 && trade.exit_time.max(trade.entry_time) >= span.0
        })
        .map(|(index, trade)| {
            let focused = focus == Some((trade.entry_time, trade.exit_time));
            drawing(FIRST_ID + index as u64, trade, capital, focused)
        })
        .collect()
}

/// One trade as a long or short position drawing.
pub fn drawing(id: u64, trade: &Trade, capital: f64, focused: bool) -> Drawing {
    let side = if trade.is_long {
        Side::Long
    } else {
        Side::Short
    };
    let entry = Anchor {
        time_ms: trade.entry_time,
        price: trade.entry_price,
    };
    // On the profit side of the entry, then on the loss side.
    let beyond = |price: f64, profit: bool| {
        (price - trade.entry_price) * side.sign() * if profit { 1.0 } else { -1.0 } > 0.0
    };
    let won = beyond(trade.exit_price, true)
        || trade.exit_price == trade.entry_price && trade.profit >= 0.0;
    let planned = |level: Option<f64>, profit: bool| {
        level
            .filter(|price| price.is_finite() && beyond(*price, profit))
            .unwrap_or(trade.entry_price)
    };
    let (target, stop) = if won {
        (trade.exit_price, planned(trade.planned_stop, false))
    } else {
        (planned(trade.planned_limit, true), trade.exit_price)
    };
    // The right edge is the exit bar; a trade closed on its entry bar still gets a sliver.
    let time_ms = trade.exit_time.max(trade.entry_time.saturating_add(1));
    let mut style = DrawingStyle {
        price_labels: false,
        ..DrawingStyle::default()
    };
    style.position.account = capital;
    style.position.always_stats = false;
    let alpha = if focused { ALPHA_FOCUS } else { ALPHA };
    style.position.profit[3] = alpha;
    style.position.stop[3] = alpha;
    Drawing::Shape {
        id,
        geometry: Geometry::Position {
            side,
            entry,
            target: Anchor {
                time_ms,
                price: target,
            },
            stop: Anchor {
                time_ms,
                price: stop,
            },
        },
        style,
        text: String::new(),
        locked: true,
        hidden: false,
        visibility: Default::default(),
        filing: Default::default(),
        label: Default::default(),
        pane: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trade(is_long: bool, entry: f64, exit: f64, stop: Option<f64>, limit: Option<f64>) -> Trade {
        Trade {
            is_long,
            entry_time: 1_000,
            entry_price: entry,
            exit_time: 5_000,
            exit_price: exit,
            profit: (exit - entry) * if is_long { 1.0 } else { -1.0 },
            planned_stop: stop,
            planned_limit: limit,
            ..Trade::default()
        }
    }

    fn levels(drawing: &Drawing) -> (Side, f64, f64, f64, i64) {
        let Drawing::Shape {
            geometry:
                Geometry::Position {
                    side,
                    entry,
                    target,
                    stop,
                },
            ..
        } = drawing
        else {
            panic!("a position");
        };
        (*side, entry.price, target.price, stop.price, target.time_ms)
    }

    #[test]
    fn a_winning_long_ends_at_its_exit_with_the_planned_stop() {
        let d = drawing(
            1,
            &trade(true, 100.0, 110.0, Some(95.0), Some(110.0)),
            1000.0,
            false,
        );
        assert_eq!(levels(&d), (Side::Long, 100.0, 110.0, 95.0, 5_000));
    }

    #[test]
    fn a_losing_long_ends_at_its_exit_with_the_planned_target() {
        let d = drawing(
            1,
            &trade(true, 100.0, 95.0, Some(95.0), Some(120.0)),
            1000.0,
            false,
        );
        assert_eq!(levels(&d), (Side::Long, 100.0, 120.0, 95.0, 5_000));
    }

    #[test]
    fn a_short_mirrors_the_long() {
        let win = drawing(
            1,
            &trade(false, 100.0, 90.0, Some(105.0), None),
            1000.0,
            false,
        );
        assert_eq!(levels(&win), (Side::Short, 100.0, 90.0, 105.0, 5_000));
        let loss = drawing(
            1,
            &trade(false, 100.0, 105.0, Some(105.0), Some(80.0)),
            1000.0,
            false,
        );
        assert_eq!(levels(&loss), (Side::Short, 100.0, 80.0, 105.0, 5_000));
    }

    #[test]
    fn a_missing_level_sits_at_the_entry() {
        let win = drawing(1, &trade(true, 100.0, 110.0, None, None), 1000.0, false);
        assert_eq!(levels(&win), (Side::Long, 100.0, 110.0, 100.0, 5_000));
        let loss = drawing(1, &trade(false, 100.0, 104.0, None, None), 1000.0, false);
        assert_eq!(levels(&loss), (Side::Short, 100.0, 100.0, 104.0, 5_000));
        // A planned level on the wrong side of the entry is not used.
        let odd = drawing(
            1,
            &trade(true, 100.0, 110.0, Some(105.0), None),
            1000.0,
            false,
        );
        assert_eq!(levels(&odd).3, 100.0);
    }

    #[test]
    fn only_trades_in_view_get_a_drawing() {
        let mut early = trade(true, 100.0, 110.0, None, None);
        early.entry_time = 0;
        early.exit_time = 100;
        let mut late = trade(true, 100.0, 110.0, None, None);
        late.entry_time = 9_000;
        late.exit_time = 9_500;
        let inside = trade(true, 100.0, 110.0, None, None);
        let all = [early, inside, late];
        let shown = visible(&all, (500, 8_000), None, 1000.0);
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].id(), FIRST_ID + 1);
        // A trade that spans the whole view is shown too.
        assert_eq!(visible(&all, (2_000, 3_000), None, 1000.0).len(), 1);
    }

    #[test]
    fn the_focused_trade_has_a_stronger_zone() {
        let t = trade(true, 100.0, 110.0, None, None);
        let strong = visible(
            std::slice::from_ref(&t),
            (0, 9_999),
            Some((1_000, 5_000)),
            1.0,
        );
        let plain = visible(std::slice::from_ref(&t), (0, 9_999), None, 1.0);
        let alpha = |d: &Drawing| match d {
            Drawing::Shape { style, .. } => style.position.profit[3],
            _ => 0,
        };
        assert!(alpha(&strong[0]) > alpha(&plain[0]));
    }
}
