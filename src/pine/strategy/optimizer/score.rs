//! Scores, ranking, the in-sample cut and the heatmap of an optimizer run. Pure: no threads.

use super::space::Axis;
use crate::pine::compiler::program::InputValue;
use crate::pine::strategy::{StrategyReport, metrics};

/// What an optimizer run tries to make as large as possible.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Metric {
    #[default]
    NetProfit,
    NetPercent,
    ProfitFactor,
    Sharpe,
    Sortino,
    WinRate,
    MaxDrawdown,
    ReturnOverDrawdown,
}

impl Metric {
    pub const ALL: [Metric; 8] = [
        Metric::NetProfit,
        Metric::NetPercent,
        Metric::ProfitFactor,
        Metric::Sharpe,
        Metric::Sortino,
        Metric::WinRate,
        Metric::MaxDrawdown,
        Metric::ReturnOverDrawdown,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Metric::NetProfit => "net_profit",
            Metric::NetPercent => "net_percent",
            Metric::ProfitFactor => "profit_factor",
            Metric::Sharpe => "sharpe",
            Metric::Sortino => "sortino",
            Metric::WinRate => "win_rate",
            Metric::MaxDrawdown => "max_drawdown",
            Metric::ReturnOverDrawdown => "return_over_drawdown",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Metric::NetProfit => "Net profit",
            Metric::NetPercent => "Net profit %",
            Metric::ProfitFactor => "Profit factor",
            Metric::Sharpe => "Sharpe",
            Metric::Sortino => "Sortino",
            Metric::WinRate => "Win rate",
            Metric::MaxDrawdown => "Max drawdown",
            Metric::ReturnOverDrawdown => "Return / drawdown",
        }
    }

    pub fn from_key(key: &str) -> Option<Metric> {
        Metric::ALL.into_iter().find(|m| m.key() == key)
    }

    /// The score of one run; larger is better. Max drawdown is minus the fraction, so the smallest
    /// drawdown wins. None when the figure does not exist or is not finite.
    pub fn score(self, figures: &Figures) -> Option<f64> {
        let value = match self {
            Metric::NetProfit => Some(figures.net_profit),
            Metric::NetPercent => Some(figures.net_percent),
            Metric::ProfitFactor => figures.profit_factor,
            Metric::Sharpe => figures.sharpe,
            Metric::Sortino => figures.sortino,
            Metric::WinRate => figures.win_rate,
            Metric::MaxDrawdown => Some(-figures.max_drawdown_fraction),
            Metric::ReturnOverDrawdown => (figures.max_drawdown_fraction > 1e-12)
                .then(|| figures.net_percent / 100.0 / figures.max_drawdown_fraction),
        };
        value.filter(|v| v.is_finite())
    }
}

/// The figures of one run that the optimizer keeps (never the whole report).
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Figures {
    pub trades: usize,
    pub net_profit: f64,
    /// Net profit as a percent of the initial capital.
    pub net_percent: f64,
    pub profit_factor: Option<f64>,
    pub max_drawdown: f64,
    /// Largest drawdown as a fraction of the peak (0.25 = 25 %).
    pub max_drawdown_fraction: f64,
    pub win_rate: Option<f64>,
    pub sharpe: Option<f64>,
    pub sortino: Option<f64>,
}

impl Figures {
    pub fn of(report: &StrategyReport) -> Figures {
        let (max_drawdown, max_drawdown_fraction) = report.max_drawdown();
        Figures {
            trades: report.trades.len(),
            net_profit: report.net_profit(),
            net_percent: report.return_fraction() * 100.0,
            profit_factor: report.profit_factor(),
            max_drawdown,
            max_drawdown_fraction,
            win_rate: report.win_rate(),
            sharpe: metrics::sharpe(report),
            sortino: metrics::sortino(report),
        }
    }
}

/// One combination's outcome.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// Position in the combination list.
    pub index: usize,
    pub values: Vec<InputValue>,
    pub in_sample: Result<Figures, String>,
    pub out_of_sample: Option<Result<Figures, String>>,
}

fn row_score(row: &Row, metric: Metric) -> Option<f64> {
    row.in_sample.as_ref().ok().and_then(|f| metric.score(f))
}

/// A row that may be called a result: it ran, has enough trades and a score.
pub fn is_eligible(row: &Row, metric: Metric, min_trades: usize) -> bool {
    matches!(&row.in_sample, Ok(f) if f.trades >= min_trades) && row_score(row, metric).is_some()
}

/// Positions into `rows` best first: eligible rows by score (ties by index), then scored
/// rows under the trade minimum, then unscored rows, then failed rows.
pub fn rank(rows: &[Row], metric: Metric, min_trades: usize) -> Vec<usize> {
    let group = |row: &Row| -> u8 {
        if is_eligible(row, metric, min_trades) {
            0
        } else if row_score(row, metric).is_some() {
            1
        } else if row.in_sample.is_ok() {
            2
        } else {
            3
        }
    };
    let mut order: Vec<usize> = (0..rows.len()).collect();
    order.sort_by(|&a, &b| {
        let (ra, rb) = (&rows[a], &rows[b]);
        group(ra).cmp(&group(rb)).then_with(|| {
            let (sa, sb) = (
                row_score(ra, metric).unwrap_or(0.0),
                row_score(rb, metric).unwrap_or(0.0),
            );
            sb.total_cmp(&sa).then(ra.index.cmp(&rb.index))
        })
    });
    order
}

/// The bar count of the in-sample run. None when the split is off or a side would hold under 2 bars.
pub fn in_sample_cut(bar_count: usize, percent: u8) -> Option<usize> {
    if percent == 0 || percent >= 100 {
        return None;
    }
    let cut = bar_count * percent as usize / 100;
    (cut >= 2 && bar_count - cut >= 2).then_some(cut)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub score: f64,
    /// Position in the rows slice given to `heatmap`.
    pub row: usize,
    pub net_profit: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Heatmap {
    pub xs: Vec<InputValue>,
    pub ys: Vec<InputValue>,
    /// Row-major, y outer: `cells[y * xs.len() + x]`.
    pub cells: Vec<Option<Cell>>,
}

/// Cells for exactly two axes; only eligible rows fill a cell.
pub fn heatmap(rows: &[Row], axes: &[Axis], metric: Metric, min_trades: usize) -> Option<Heatmap> {
    let [ax, ay] = axes else { return None };
    let xs = ax.values().ok()?;
    let ys = ay.values().ok()?;
    let mut cells = vec![None; xs.len() * ys.len()];
    for (position, row) in rows.iter().enumerate() {
        if row.values.len() != 2 || !is_eligible(row, metric, min_trades) {
            continue;
        }
        let (Some(x), Some(y)) = (
            xs.iter().position(|v| *v == row.values[0]),
            ys.iter().position(|v| *v == row.values[1]),
        ) else {
            continue;
        };
        let (Ok(figures), Some(score)) = (&row.in_sample, row_score(row, metric)) else {
            continue;
        };
        cells[y * xs.len() + x] = Some(Cell {
            score,
            row: position,
            net_profit: figures.net_profit,
        });
    }
    Some(Heatmap { xs, ys, cells })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pine::strategy::optimizer::space::Range;
    use crate::pine::strategy::{StrategySettings, Trade};

    const DAY: i64 = 86_400_000;

    fn trade(profit: f64) -> Trade {
        Trade {
            is_long: true,
            profit,
            ..Trade::default()
        }
    }

    fn report(trades: Vec<Trade>, equity: Vec<f64>) -> StrategyReport {
        let times = (0..equity.len() as i64).map(|i| i * 20 * DAY).collect();
        StrategyReport {
            declared: Default::default(),
            settings: StrategySettings {
                initial_capital: 100.0,
                ..StrategySettings::default()
            },
            trades,
            open_trades: Vec::new(),
            closes: vec![1.0; equity.len()],
            equity,
            times,
            open_profit: 0.0,
            chart: Default::default(),
        }
    }

    fn sample() -> StrategyReport {
        // +20, -10, +30: net 40, gross profit 50, gross loss 10, peak 120 -> 110 drawdown 10.
        report(
            vec![trade(20.0), trade(-10.0), trade(30.0)],
            vec![100.0, 120.0, 110.0, 140.0],
        )
    }

    fn figs(trades: usize, net: f64, dd: f64) -> Figures {
        Figures {
            trades,
            net_profit: net,
            net_percent: net,
            max_drawdown: dd * 100.0,
            max_drawdown_fraction: dd,
            ..Figures::default()
        }
    }

    fn row(index: usize, values: Vec<InputValue>, f: Result<Figures, String>) -> Row {
        Row {
            index,
            values,
            in_sample: f,
            out_of_sample: None,
        }
    }

    #[test]
    fn figures_and_scores_of_a_known_report() {
        let f = Figures::of(&sample());
        assert_eq!(f.trades, 3);
        assert!((f.net_profit - 40.0).abs() < 1e-9);
        assert!((f.net_percent - 40.0).abs() < 1e-9);
        assert!((f.max_drawdown - 10.0).abs() < 1e-9);
        assert!((f.max_drawdown_fraction - 10.0 / 120.0).abs() < 1e-9);
        assert!((Metric::NetProfit.score(&f).unwrap() - 40.0).abs() < 1e-9);
        assert!((Metric::NetPercent.score(&f).unwrap() - 40.0).abs() < 1e-9);
        assert!((Metric::ProfitFactor.score(&f).unwrap() - 5.0).abs() < 1e-9);
        assert!((Metric::WinRate.score(&f).unwrap() - 2.0 / 3.0).abs() < 1e-9);
        assert!((Metric::MaxDrawdown.score(&f).unwrap() + 10.0 / 120.0).abs() < 1e-9);
        let rod = Metric::ReturnOverDrawdown.score(&f).unwrap();
        assert!((rod - 0.4 / (10.0 / 120.0)).abs() < 1e-9);
        assert_eq!(Metric::Sharpe.score(&f), metrics::sharpe(&sample()));
        assert_eq!(Metric::Sortino.score(&f), metrics::sortino(&sample()));
    }

    #[test]
    fn missing_and_non_finite_scores_are_none() {
        let mut f = figs(5, 1.0, 0.0);
        assert_eq!(Metric::ReturnOverDrawdown.score(&f), None);
        assert_eq!(Metric::ProfitFactor.score(&f), None);
        f.profit_factor = Some(f64::INFINITY);
        assert_eq!(Metric::ProfitFactor.score(&f), None);
        f.net_profit = f64::NAN;
        assert_eq!(Metric::NetProfit.score(&f), None);
    }

    #[test]
    fn keys_round_trip() {
        for m in Metric::ALL {
            assert_eq!(Metric::from_key(m.key()), Some(m));
            assert!(!m.title().is_empty());
        }
        assert_eq!(Metric::from_key("nope"), None);
        assert_eq!(Metric::default(), Metric::NetProfit);
    }

    #[test]
    fn max_drawdown_prefers_the_smaller_drawdown() {
        let small = figs(10, 5.0, 0.05);
        let big = figs(10, 50.0, 0.30);
        assert!(Metric::MaxDrawdown.score(&small) > Metric::MaxDrawdown.score(&big));
    }

    #[test]
    fn rank_orders_groups_and_ties() {
        let v = |n: i64| vec![InputValue::Int(n)];
        let rows = vec![
            row(0, v(0), Err("boom".into())),
            row(1, v(1), Ok(figs(3, 99.0, 0.1))), // under min trades
            row(2, v(2), Ok(figs(20, 10.0, 0.1))),
            row(3, v(3), Ok(figs(20, 30.0, 0.1))),
            row(4, v(4), Ok(figs(20, 10.0, 0.1))), // ties with index 2
            row(5, v(5), Ok(figs(20, f64::NAN, 0.1))), // unscored
        ];
        assert_eq!(rank(&rows, Metric::NetProfit, 10), vec![3, 2, 4, 1, 5, 0]);
        assert!(is_eligible(&rows[2], Metric::NetProfit, 10));
        assert!(!is_eligible(&rows[1], Metric::NetProfit, 10));
    }

    #[test]
    fn cut_follows_the_percent() {
        assert_eq!(in_sample_cut(100, 70), Some(70));
        assert_eq!(in_sample_cut(100, 0), None);
        assert_eq!(in_sample_cut(3, 90), None);
        assert_eq!(in_sample_cut(10, 90), Some(9).filter(|c| 10 - c >= 2));
    }

    fn axis(id: &str, values: Vec<i64>) -> Axis {
        Axis {
            id: id.into(),
            title: id.into(),
            range: Range::List(values.into_iter().map(InputValue::Int).collect()),
        }
    }

    #[test]
    fn heatmap_places_rows_and_leaves_ineligible_cells_empty() {
        let axes = vec![axis("a", vec![1, 2, 3]), axis("b", vec![10, 20])];
        let mut rows = Vec::new();
        for (i, y) in [10, 20].into_iter().enumerate() {
            for (j, x) in [1, 2, 3].into_iter().enumerate() {
                let index = i * 3 + j;
                let trades = if index == 4 { 1 } else { 20 };
                rows.push(row(
                    index,
                    vec![InputValue::Int(x), InputValue::Int(y)],
                    Ok(figs(trades, index as f64, 0.1)),
                ));
            }
        }
        let map = heatmap(&rows, &axes, Metric::NetProfit, 10).unwrap();
        assert_eq!(map.xs.len(), 3);
        assert_eq!(map.ys.len(), 2);
        assert_eq!(map.cells.len(), 6);
        for (i, cell) in map.cells.iter().enumerate() {
            if i == 4 {
                assert!(cell.is_none());
            } else {
                let c = cell.as_ref().unwrap();
                assert_eq!(c.row, i);
                assert_eq!(c.score, i as f64);
            }
        }
    }

    #[test]
    fn heatmap_needs_exactly_two_axes() {
        let one = vec![axis("a", vec![1, 2])];
        let three = vec![axis("a", vec![1]), axis("b", vec![1]), axis("c", vec![1])];
        assert!(heatmap(&[], &one, Metric::NetProfit, 1).is_none());
        assert!(heatmap(&[], &three, Metric::NetProfit, 1).is_none());
    }
}
