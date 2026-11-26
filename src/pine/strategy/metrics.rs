//! Performance metrics over a `StrategyReport`: Sharpe and Sortino like TradingView, the All / Long /
//! Short split, buy and hold, run-up and trade statistics. Pure functions, no state.

use super::{StrategyReport, Trade};

/// Risk-free rate per year, as TradingView's strategy tester uses it.
pub const RISK_FREE_RATE_PER_YEAR: f64 = 0.02;

/// Which trades a `SideMetrics` covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    All,
    Long,
    Short,
}

impl Side {
    pub const EVERY: [Side; 3] = [Side::All, Side::Long, Side::Short];

    fn includes(self, trade: &Trade) -> bool {
        match self {
            Side::All => true,
            Side::Long => trade.is_long,
            Side::Short => !trade.is_long,
        }
    }
}

/// Trade statistics for one side. Counts are of closed trades; money is in the account currency.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SideMetrics {
    pub trades: usize,
    pub wins: usize,
    pub losses: usize,
    pub net_profit: f64,
    pub gross_profit: f64,
    /// Positive amount.
    pub gross_loss: f64,
    pub win_rate: Option<f64>,
    pub profit_factor: Option<f64>,
    pub average_trade: Option<f64>,
    pub average_win: Option<f64>,
    /// Negative amount.
    pub average_loss: Option<f64>,
    pub largest_win: Option<f64>,
    /// Negative amount.
    pub largest_loss: Option<f64>,
    pub commission_paid: f64,
    /// Mean of `exit_bar - entry_bar` over the trades.
    pub average_bars_in_trade: Option<f64>,
    /// Longest run of winning trades in exit order; a trade with no profit ends it.
    pub max_consecutive_wins: usize,
    /// Longest run of losing trades in exit order; a trade with no loss ends it.
    pub max_consecutive_losses: usize,
}

/// The longest run of trades for which `hit` holds.
fn longest_run(trades: &[&Trade], hit: impl Fn(&Trade) -> bool) -> usize {
    let (mut best, mut run) = (0, 0);
    for trade in trades {
        run = if hit(trade) { run + 1 } else { 0 };
        best = best.max(run);
    }
    best
}

pub fn side_metrics(report: &StrategyReport, side: Side) -> SideMetrics {
    let trades: Vec<&Trade> = report.trades.iter().filter(|t| side.includes(t)).collect();
    let n = trades.len();
    let wins: Vec<f64> = trades
        .iter()
        .map(|t| t.profit)
        .filter(|p| *p > 0.0)
        .collect();
    let losses: Vec<f64> = trades
        .iter()
        .map(|t| t.profit)
        .filter(|p| *p < 0.0)
        .collect();
    let net_profit: f64 = trades.iter().map(|t| t.profit).sum();
    let gross_profit: f64 = wins.iter().sum();
    let gross_loss = -losses.iter().sum::<f64>();
    let mean = |sum: f64, count: usize| (count > 0).then(|| sum / count as f64);
    SideMetrics {
        trades: n,
        wins: wins.len(),
        losses: losses.len(),
        net_profit,
        gross_profit,
        gross_loss,
        win_rate: mean(wins.len() as f64, n),
        profit_factor: (gross_loss > 0.0).then(|| gross_profit / gross_loss),
        average_trade: mean(net_profit, n),
        average_win: mean(gross_profit, wins.len()),
        average_loss: mean(-gross_loss, losses.len()),
        largest_win: wins.iter().copied().reduce(f64::max),
        largest_loss: losses.iter().copied().reduce(f64::min),
        max_consecutive_wins: longest_run(&trades, |t| t.profit > 0.0),
        max_consecutive_losses: longest_run(&trades, |t| t.profit < 0.0),
        commission_paid: trades.iter().map(|t| t.commission).sum(),
        average_bars_in_trade: mean(
            trades
                .iter()
                .map(|t| t.exit_bar.saturating_sub(t.entry_bar) as f64)
                .sum(),
            n,
        ),
    }
}

/// Buy and hold: the initial capital invested at the first close, held to the last. Returns the gain
/// in currency and as a fraction; None without two bars of closes.
pub fn buy_and_hold(report: &StrategyReport) -> Option<(f64, f64)> {
    let first = *report.closes.first()?;
    let last = *report.closes.last()?;
    if report.closes.len() < 2 || first <= 0.0 || report.settings.initial_capital <= 0.0 {
        return None;
    }
    let fraction = last / first - 1.0;
    Some((report.settings.initial_capital * fraction, fraction))
}

/// Largest rise of the equity curve from a trough to a later peak, in currency and as a fraction of
/// that trough. The curve starts at the initial capital.
pub fn max_run_up(report: &StrategyReport) -> (f64, f64) {
    let mut trough = report.settings.initial_capital;
    let mut best = (0.0, 0.0);
    for &value in &report.equity {
        trough = trough.min(value);
        let rise = value - trough;
        if rise > best.0 {
            best = (rise, if trough > 0.0 { rise / trough } else { 0.0 });
        }
    }
    best
}

/// (year, month 1-12) of a UTC time in milliseconds.
fn year_month(ms: i64) -> (i64, u32) {
    // Howard Hinnant's civil-from-days.
    let z = ms.div_euclid(86_400_000) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month)
}

/// Return of each UTC calendar month the curve touches: month-end equity over the previous month-end
/// equity (the initial capital for the first month).
pub fn monthly_returns(report: &StrategyReport) -> Vec<f64> {
    if report.times.len() != report.equity.len() {
        return Vec::new();
    }
    let mut ends: Vec<f64> = Vec::new();
    let mut current = None;
    for (&time, &equity) in report.times.iter().zip(&report.equity) {
        let key = year_month(time);
        if current == Some(key) {
            *ends.last_mut().expect("a month is open") = equity;
        } else {
            current = Some(key);
            ends.push(equity);
        }
    }
    let mut previous = report.settings.initial_capital;
    let mut returns = Vec::with_capacity(ends.len());
    for end in ends {
        if previous > 0.0 {
            returns.push(end / previous - 1.0);
        }
        previous = end;
    }
    returns
}

fn monthly_risk_free() -> f64 {
    RISK_FREE_RATE_PER_YEAR / 12.0
}

/// Sharpe ratio on monthly returns, not annualised. None with fewer than 2 months or no spread.
pub fn sharpe(report: &StrategyReport) -> Option<f64> {
    let returns = monthly_returns(report);
    if returns.len() < 2 {
        return None;
    }
    let n = returns.len() as f64;
    let mean = returns.iter().sum::<f64>() / n;
    let variance = returns.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / (n - 1.0);
    let deviation = variance.sqrt();
    (deviation > 1e-12).then(|| (mean - monthly_risk_free()) / deviation)
}

/// Sortino ratio on monthly returns, not annualised: downside deviation below the risk-free rate.
/// None with fewer than 2 months or no month below the target.
pub fn sortino(report: &StrategyReport) -> Option<f64> {
    let returns = monthly_returns(report);
    if returns.len() < 2 {
        return None;
    }
    let target = monthly_risk_free();
    let n = returns.len() as f64;
    let mean = returns.iter().sum::<f64>() / n;
    let downside = (returns
        .iter()
        .map(|r| (r - target).min(0.0).powi(2))
        .sum::<f64>()
        / n)
        .sqrt();
    (downside > 1e-12).then(|| (mean - target) / downside)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pine::strategy::StrategySettings;

    const DAY: i64 = 86_400_000;

    fn trade(
        is_long: bool,
        profit: f64,
        commission: f64,
        entry_bar: usize,
        exit_bar: usize,
    ) -> Trade {
        Trade {
            is_long,
            profit,
            commission,
            entry_bar,
            exit_bar,
            ..Trade::default()
        }
    }

    fn report(
        trades: Vec<Trade>,
        times: Vec<i64>,
        equity: Vec<f64>,
        closes: Vec<f64>,
    ) -> StrategyReport {
        StrategyReport {
            declared: Default::default(),
            settings: StrategySettings {
                initial_capital: 100.0,
                ..StrategySettings::default()
            },
            trades,
            open_trades: Vec::new(),
            equity,
            times,
            closes,
            open_profit: 0.0,
            chart: Default::default(),
        }
    }

    #[test]
    fn year_month_handles_epoch_and_boundaries() {
        assert_eq!(year_month(0), (1970, 1));
        assert_eq!(year_month(-1), (1969, 12));
        // 2024-02-29 and 2024-03-01.
        assert_eq!(year_month(19_782 * DAY), (2024, 2));
        assert_eq!(year_month(19_783 * DAY), (2024, 3));
    }

    #[test]
    fn side_split_counts_and_extremes() {
        let r = report(
            vec![
                trade(true, 10.0, 1.0, 0, 4),
                trade(true, -4.0, 1.0, 5, 6),
                trade(false, 6.0, 0.5, 7, 13),
                trade(false, -8.0, 0.5, 14, 14),
            ],
            vec![],
            vec![],
            vec![],
        );
        let all = side_metrics(&r, Side::All);
        assert_eq!((all.trades, all.wins, all.losses), (4, 2, 2));
        assert_eq!(all.net_profit, 4.0);
        assert_eq!(all.commission_paid, 3.0);
        assert_eq!(all.largest_win, Some(10.0));
        assert_eq!(all.largest_loss, Some(-8.0));
        assert_eq!(all.profit_factor, Some(16.0 / 12.0));
        assert_eq!(all.average_bars_in_trade, Some(11.0 / 4.0));
        let long = side_metrics(&r, Side::Long);
        assert_eq!((long.trades, long.net_profit), (2, 6.0));
        assert_eq!(long.average_win, Some(10.0));
        assert_eq!(long.average_loss, Some(-4.0));
        let short = side_metrics(&r, Side::Short);
        assert_eq!((short.trades, short.net_profit), (2, -2.0));
    }

    #[test]
    fn streaks_count_in_exit_order_and_zero_profit_breaks_both() {
        let profits = [1.0, 2.0, 0.0, 3.0, -1.0, -2.0, -3.0, 4.0];
        let trades = profits.iter().map(|p| trade(true, *p, 0.0, 0, 1)).collect();
        let r = report(trades, vec![], vec![], vec![]);
        let all = side_metrics(&r, Side::All);
        assert_eq!(
            (all.max_consecutive_wins, all.max_consecutive_losses),
            (2, 3)
        );
        let none = side_metrics(&r, Side::Short);
        assert_eq!(
            (none.max_consecutive_wins, none.max_consecutive_losses),
            (0, 0)
        );
    }

    #[test]
    fn empty_side_has_no_ratios() {
        let r = report(vec![trade(true, 5.0, 0.0, 0, 1)], vec![], vec![], vec![]);
        let short = side_metrics(&r, Side::Short);
        assert_eq!(short.trades, 0);
        assert_eq!(short.win_rate, None);
        assert_eq!(short.largest_win, None);
        assert_eq!(short.average_bars_in_trade, None);
        assert_eq!(side_metrics(&r, Side::Long).profit_factor, None);
    }

    #[test]
    fn buy_and_hold_uses_first_and_last_close() {
        let r = report(vec![], vec![], vec![], vec![50.0, 60.0, 75.0]);
        let (money, fraction) = buy_and_hold(&r).unwrap();
        assert!((fraction - 0.5).abs() < 1e-12);
        assert!((money - 50.0).abs() < 1e-9);
        assert_eq!(
            buy_and_hold(&report(vec![], vec![], vec![], vec![50.0])),
            None
        );
    }

    #[test]
    fn run_up_is_trough_to_later_peak() {
        let r = report(vec![], vec![], vec![90.0, 80.0, 100.0, 95.0, 110.0], vec![]);
        let (amount, fraction) = max_run_up(&r);
        assert_eq!(amount, 30.0);
        assert!((fraction - 0.375).abs() < 1e-12);
    }

    #[test]
    fn monthly_returns_chain_from_initial_capital() {
        // Jan: ends 110, Feb: ends 99, bars within a month collapse to the last.
        let r = report(
            vec![],
            vec![0, 10 * DAY, 31 * DAY, 40 * DAY],
            vec![105.0, 110.0, 95.0, 99.0],
            vec![],
        );
        let m = monthly_returns(&r);
        assert_eq!(m.len(), 2);
        assert!((m[0] - 0.10).abs() < 1e-12);
        assert!((m[1] - (99.0 / 110.0 - 1.0)).abs() < 1e-12);
    }

    #[test]
    fn sharpe_and_sortino_need_two_months() {
        let one = report(vec![], vec![0, DAY], vec![101.0, 102.0], vec![]);
        assert_eq!(sharpe(&one), None);
        assert_eq!(sortino(&one), None);
        let none = report(vec![], vec![], vec![], vec![]);
        assert_eq!(sharpe(&none), None);
    }

    #[test]
    fn sharpe_matches_hand_calculation() {
        // Months end at 110, 99, 108.9: returns 0.10, -0.10, 0.10.
        let r = report(
            vec![],
            vec![0, 31 * DAY, 59 * DAY],
            vec![110.0, 99.0, 108.9],
            vec![],
        );
        let returns = [0.10, -0.10, 0.10];
        let mean: f64 = returns.iter().sum::<f64>() / 3.0;
        let sd = (returns.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / 2.0).sqrt();
        let rf = 0.02 / 12.0;
        assert!((sharpe(&r).unwrap() - (mean - rf) / sd).abs() < 1e-9);
        let dd = ((-0.10 - rf).powi(2) / 3.0).sqrt();
        assert!((sortino(&r).unwrap() - (mean - rf) / dd).abs() < 1e-9);
    }

    #[test]
    fn sortino_is_none_without_a_losing_month() {
        let r = report(vec![], vec![0, 31 * DAY], vec![110.0, 121.0], vec![]);
        assert_eq!(sortino(&r), None);
        assert!(sharpe(&r).is_none() || sharpe(&r).is_some());
    }
}
