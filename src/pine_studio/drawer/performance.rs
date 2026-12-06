//! The Report tab's performance view: the trade statistics for all trades, long ones and short
//! ones side by side, then the figures that belong to the whole run (buy and hold, run-up,
//! drawdown, Sharpe and Sortino).

use super::figures::{self, BLOCK_GAP, Emphasis, Figure};
use super::tab_chrome::{self as chrome, SECTION, card, hairline, panel};
use crate::i18n::tr;
use crate::pine::strategy::StrategyReport;
use crate::pine::strategy::metrics::{self, Side, SideMetrics};
use crate::ui::pine::report::{self, PineReportFormat};
use crate::ui::{kit, theme};
use eframe::egui::{Color32, Sense, Ui, pos2, vec2};

const ROW_HEIGHT: f32 = 26.0;
const PAD_X: f32 = 12.0;
/// The space between two value columns.
const GAP: f32 = 10.0;
const DASH: &str = "\u{2014}";

/// A table cell: its text and the colour it is drawn in.
struct Cell {
    text: String,
    color: Color32,
}

/// One row of the table: a name and a cell for each of All, Long and Short.
struct Row {
    label: &'static str,
    cells: [Cell; 3],
}

/// The performance cards for a strategy run.
pub(super) fn performance(ui: &mut Ui, report: &StrategyReport) {
    if report.trades.is_empty() && report.equity.len() < 2 {
        chrome::caption(ui, tr!("Performance"));
        panel(ui, |ui| {
            ui.label(kit::text(
                "Nothing to measure yet",
                kit::size::CALLOUT,
                kit::MEDIUM,
                theme::text_secondary(),
            ));
            ui.add_space(3.0);
            ui.label(kit::text(
                "Performance is measured once the strategy has run.",
                kit::size::CAPTION,
                kit::REGULAR,
                theme::text_tertiary(),
            ));
        });
        return;
    }
    super::properties::range_caption(ui, report);
    ui.add_space(6.0);
    chrome::caption(ui, tr!("Trades by side"));
    let rows = rows(report);
    table(ui, &rows);
    ui.add_space(SECTION);
    chrome::caption(ui, tr!("Whole run"));
    panel(ui, |ui| {
        let key = run_figures(report);
        figures::grid(ui, "performance-key", &key, key.len(), Emphasis::Key);
        ui.add_space(BLOCK_GAP);
        chrome::rule(ui);
        ui.add_space(BLOCK_GAP);
        let quiet = risk_figures(report);
        figures::grid(ui, "performance-quiet", &quiet, key.len(), Emphasis::Quiet);
    });
}

fn dash(color: Color32) -> Cell {
    Cell {
        text: DASH.to_owned(),
        color,
    }
}

fn money(value: Option<f64>) -> Cell {
    match value {
        Some(value) => Cell {
            text: PineReportFormat::signed_money(value),
            color: report::tint(value, theme::text_primary()),
        },
        None => dash(theme::text_tertiary()),
    }
}

fn plain_money(value: f64) -> Cell {
    Cell {
        text: PineReportFormat::money(value),
        color: theme::text_primary(),
    }
}

fn count(value: usize) -> Cell {
    Cell {
        text: value.to_string(),
        color: theme::text_primary(),
    }
}

fn percent(value: Option<f64>) -> Cell {
    match value {
        Some(value) => Cell {
            text: PineReportFormat::percent(value, false),
            color: theme::text_primary(),
        },
        None => dash(theme::text_tertiary()),
    }
}

fn ratio(value: Option<f64>) -> Cell {
    match value {
        Some(value) => Cell {
            text: PineReportFormat::ratio(value),
            color: theme::text_primary(),
        },
        None => dash(theme::text_tertiary()),
    }
}

fn bars(value: Option<f64>) -> Cell {
    match value {
        Some(value) => Cell {
            text: format!("{value:.1}"),
            color: theme::text_primary(),
        },
        None => dash(theme::text_tertiary()),
    }
}

/// The rows of the side table, each over All, Long and Short.
fn rows(report: &StrategyReport) -> Vec<Row> {
    let sides: Vec<SideMetrics> = Side::EVERY
        .iter()
        .map(|side| metrics::side_metrics(report, *side))
        .collect();
    let row = |label: &'static str, cell: &dyn Fn(&SideMetrics) -> Cell| Row {
        label,
        cells: [cell(&sides[0]), cell(&sides[1]), cell(&sides[2])],
    };
    vec![
        row(tr!("Net profit"), &|s| money(Some(s.net_profit))),
        row(tr!("Gross profit"), &|s| plain_money(s.gross_profit)),
        row(tr!("Gross loss"), &|s| plain_money(s.gross_loss)),
        row(tr!("Commission paid"), &|s| plain_money(s.commission_paid)),
        row(tr!("Closed trades"), &|s| count(s.trades)),
        row(tr!("Winning trades"), &|s| count(s.wins)),
        row(tr!("Losing trades"), &|s| count(s.losses)),
        row(tr!("Win rate"), &|s| percent(s.win_rate)),
        row(tr!("Profit factor"), &|s| ratio(s.profit_factor)),
        row(tr!("Avg trade"), &|s| money(s.average_trade)),
        row(tr!("Avg winning trade"), &|s| money(s.average_win)),
        row(tr!("Avg losing trade"), &|s| money(s.average_loss)),
        row(tr!("Largest winning trade"), &|s| money(s.largest_win)),
        row(tr!("Largest losing trade"), &|s| money(s.largest_loss)),
        row(tr!("Avg bars in trade"), &|s| bars(s.average_bars_in_trade)),
        row(tr!("Max consecutive wins"), &|s| {
            count(s.max_consecutive_wins)
        }),
        row(tr!("Max consecutive losses"), &|s| {
            count(s.max_consecutive_losses)
        }),
    ]
}

/// Buy and hold, the best run-up, the worst drawdown and the equity: how the run did overall.
fn run_figures(report: &StrategyReport) -> [Figure; 4] {
    let primary = theme::text_primary();
    let (drawdown, drawdown_fraction) = report.max_drawdown();
    let (run_up, run_up_fraction) = metrics::max_run_up(report);
    let hold = match metrics::buy_and_hold(report) {
        Some((amount, fraction)) => Figure::new(
            tr!("Buy and hold"),
            PineReportFormat::percent(fraction, true),
            report::tint(fraction, primary),
        )
        .note(PineReportFormat::signed_money(amount)),
        None => Figure::new(tr!("Buy and hold"), DASH.to_owned(), primary),
    };
    [
        hold,
        Figure::new(
            tr!("Max run-up"),
            PineReportFormat::percent(run_up_fraction, false),
            primary,
        )
        .note(PineReportFormat::money(run_up)),
        Figure::new(
            tr!("Max drawdown"),
            PineReportFormat::percent(drawdown_fraction, false),
            primary,
        )
        .note(PineReportFormat::money(drawdown)),
        Figure::new(
            tr!("Final equity"),
            PineReportFormat::money(report.final_equity()),
            primary,
        ),
    ]
}

/// Sharpe and Sortino, from the monthly returns; a dash while there are fewer than two months.
fn risk_figures(report: &StrategyReport) -> [Figure; 2] {
    let neutral = theme::text_secondary();
    let figure = |label: &'static str, value: Option<f64>| {
        Figure::new(
            label,
            value.map_or_else(|| DASH.to_owned(), PineReportFormat::ratio),
            neutral,
        )
    };
    [
        figure(tr!("Sharpe ratio"), metrics::sharpe(report)),
        figure(tr!("Sortino ratio"), metrics::sortino(report)),
    ]
}

/// The side table: a header over All, Long and Short, then a row for each statistic.
fn table(ui: &mut Ui, rows: &[Row]) {
    let measure = |ui: &Ui, text: &str, size: f32, weight: f32| {
        kit::digits(ui, text, size, weight, Color32::PLACEHOLDER, f32::INFINITY)
            .size()
            .x
    };
    let mut column = [tr!("All"), tr!("Long"), tr!("Short")]
        .map(|head| measure(ui, head, kit::size::CAPTION, kit::SEMIBOLD));
    for row in rows {
        for (width, cell) in column.iter_mut().zip(&row.cells) {
            *width = width.max(measure(ui, &cell.text, kit::size::SUBHEADLINE, kit::MEDIUM));
        }
    }
    card(ui, |ui| {
        header_row(ui, &column);
        for row in rows {
            hairline(ui);
            data_row(ui, row, &column);
        }
    });
}

/// The x of the right edge of value column `index`, counted from the card's right edge.
fn right_edge(rect_right: f32, column: &[f32; 3], index: usize) -> f32 {
    let after: f32 = column[index + 1..].iter().map(|w| w + GAP).sum();
    rect_right - PAD_X - after
}

fn header_row(ui: &mut Ui, column: &[f32; 3]) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::hover());
    let painter = ui.painter().with_clip_rect(rect);
    for (index, head) in [tr!("All"), tr!("Long"), tr!("Short")]
        .into_iter()
        .enumerate()
    {
        let galley = kit::digits(
            ui,
            head,
            kit::size::CAPTION,
            kit::SEMIBOLD,
            theme::text_secondary(),
            f32::INFINITY,
        );
        let right = right_edge(rect.right(), column, index);
        let top = rect.center().y - galley.size().y / 2.0;
        painter.galley(
            pos2(right - galley.size().x, top),
            galley,
            Color32::PLACEHOLDER,
        );
    }
}

fn data_row(ui: &mut Ui, row: &Row, column: &[f32; 3]) {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::hover());
    if response.hovered() {
        ui.painter()
            .rect_filled(rect.shrink2(vec2(4.0, 1.0)), 6.0, theme::ink(10));
    }
    let values_width: f32 = column.iter().map(|w| w + GAP).sum::<f32>() - GAP;
    let label_room = (rect.width() - PAD_X * 2.0 - values_width - GAP).max(0.0);
    let painter = ui.painter().with_clip_rect(rect);
    let label = kit::galley(
        ui,
        row.label,
        kit::size::SUBHEADLINE,
        kit::REGULAR,
        theme::text_secondary(),
        label_room,
    );
    painter.galley(
        pos2(rect.left() + PAD_X, rect.center().y - label.size().y / 2.0),
        label,
        Color32::PLACEHOLDER,
    );
    for (index, cell) in row.cells.iter().enumerate() {
        let galley = kit::digits(
            ui,
            &cell.text,
            kit::size::SUBHEADLINE,
            kit::MEDIUM,
            cell.color,
            f32::INFINITY,
        );
        let right = right_edge(rect.right(), column, index);
        let top = rect.center().y - galley.size().y / 2.0;
        painter.galley(
            pos2(right - galley.size().x, top),
            galley,
            Color32::PLACEHOLDER,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pine::strategy::StrategyReport;

    #[test]
    fn an_empty_report_has_rows_of_dashes_and_zeros() {
        let report = StrategyReport {
            declared: Default::default(),
            settings: Default::default(),
            trades: Vec::new(),
            open_trades: Vec::new(),
            equity: Vec::new(),
            times: Vec::new(),
            closes: Vec::new(),
            open_profit: 0.0,
            chart: crate::model::ChartKind::Standard,
        };
        let rows = rows(&report);
        assert_eq!(rows.len(), 17);
        let win_rate = rows.iter().find(|r| r.label == "Win rate").unwrap();
        assert!(win_rate.cells.iter().all(|c| c.text == DASH));
        let trades = rows.iter().find(|r| r.label == "Closed trades").unwrap();
        assert!(trades.cells.iter().all(|c| c.text == "0"));
    }

    #[test]
    fn right_edges_step_left_by_the_column_widths() {
        let column = [30.0, 40.0, 50.0];
        assert_eq!(right_edge(300.0, &column, 2), 300.0 - PAD_X);
        assert_eq!(right_edge(300.0, &column, 1), 300.0 - PAD_X - 50.0 - GAP);
    }
}
