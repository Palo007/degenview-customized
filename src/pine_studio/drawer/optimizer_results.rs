//! The Optimizer's results: a table of the ranked combinations (best first), and under it the
//! selected row with "Apply these inputs" and the one run of those inputs over every bar, which
//! feeds the Monte Carlo card. Everything is borrowed from `optimizer::View`; clicks come back as
//! `Action`s.

use super::optimizer::thousands;
use super::simulation::simulation_card;
use super::tab_chrome::{self as chrome, SECTION, card, hairline};
use crate::i18n::tr;
use crate::pine::compiler::program::InputValue;
use crate::pine::strategy::StrategyReport;
use crate::pine::strategy::optimizer::{Axis, Metric, Row, is_eligible};
use crate::pine_studio::optimizer::{Action, PickView, View};
use crate::ui::kit::loading::LoadingIndicator;
use crate::ui::pine::report::PineReportFormat;
use crate::ui::{kit, theme};
use eframe::egui::{self, Color32, Rect, Sense, Ui, pos2, vec2};

/// The most rows drawn; the rest are counted under the table.
pub(super) const MAX_ROWS_SHOWN: usize = 100;
/// Under this width the profit factor and max drawdown columns are left out.
const WIDE: f32 = 600.0;
const ROW_HEIGHT: f32 = 26.0;
const PAD_X: f32 = 10.0;
const GAP: f32 = 6.0;
const DASH: &str = "\u{2014}";

/// What a column shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Kind {
    Rank,
    Axis(usize),
    Score,
    OutOfSample,
    Trades,
    Net,
    ProfitFactor,
    MaxDrawdown,
}

/// A column and the width it is given.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Column {
    pub kind: Kind,
    pub width: f32,
}

fn natural_width(kind: Kind) -> f32 {
    match kind {
        Kind::Rank => 26.0,
        Kind::Axis(_) => 46.0,
        Kind::Score => 62.0,
        // Wide enough for the "Out-of-sample" header.
        Kind::OutOfSample => 90.0,
        Kind::Trades => 40.0,
        Kind::Net => 66.0,
        Kind::ProfitFactor => 44.0,
        Kind::MaxDrawdown => 56.0,
    }
}

/// The columns for a card `width` wide: `#`, one per axis, the score, the out-of-sample score when
/// the split is on, trades and net profit (unless that is the score), and on a wide card also profit factor and max drawdown.
/// When they do not fit, every column but `#` gets narrower (text is cut with an ellipsis).
#[cfg(test)]
pub(super) fn columns(width: f32, axes: usize, split: bool, metric: Metric) -> Vec<Column> {
    columns_for(width, &vec![0; axes], split, metric)
}

/// Like [`columns`], with the length of each input's title so those columns get room to read it.
/// The row is filled: what the columns do not need is shared among all but `#`.
pub(super) fn columns_for(
    width: f32,
    title_chars: &[usize],
    split: bool,
    metric: Metric,
) -> Vec<Column> {
    let axes = title_chars.len();
    let mut kinds = vec![Kind::Rank];
    kinds.extend((0..axes).map(Kind::Axis));
    kinds.push(Kind::Score);
    if split {
        kinds.push(Kind::OutOfSample);
    }
    kinds.push(Kind::Trades);
    // The score column already is the net profit when that is the metric.
    if metric != Metric::NetProfit {
        kinds.push(Kind::Net);
    }
    if width >= WIDE {
        kinds.extend([Kind::ProfitFactor, Kind::MaxDrawdown]);
    }
    // What each column would like (its title), and the least it keeps before everything shrinks.
    let wanted = |kind: Kind| match kind {
        // The narrow header reads "OOS".
        Kind::OutOfSample if width < WIDE => 56.0,
        Kind::Axis(i) => {
            natural_width(kind).max(title_chars.get(i).map_or(0.0, |&n| n as f32 * 6.6 + 4.0))
        }
        kind => natural_width(kind),
    };
    let mut out: Vec<Column> = kinds
        .into_iter()
        .map(|kind| Column {
            kind,
            width: wanted(kind),
        })
        .collect();
    let floors: Vec<f32> = out
        .iter()
        .map(|c| match c.kind {
            Kind::Axis(_) => natural_width(c.kind),
            kind => wanted(kind) * 0.8,
        })
        .collect();
    let gaps = GAP * (out.len() - 1) as f32;
    let room = (width - PAD_X * 2.0 - gaps - out[0].width).max(0.0);
    let others: f32 = out[1..].iter().map(|c| c.width).sum();
    if others > room {
        let floor_sum: f32 = floors[1..].iter().sum();
        if floor_sum >= room {
            let scale = if floor_sum > 0.0 {
                room / floor_sum
            } else {
                1.0
            };
            for (column, floor) in out[1..].iter_mut().zip(&floors[1..]) {
                column.width = floor * scale;
            }
        } else {
            // Shrink every column toward its floor by the same share of what it can give.
            let give = others - floor_sum;
            let share = (others - room) / give;
            for (column, floor) in out[1..].iter_mut().zip(&floors[1..]) {
                column.width -= (column.width - floor) * share;
            }
        }
    } else if out.len() > 1 {
        let extra = (room - others) / (out.len() - 1) as f32;
        for column in &mut out[1..] {
            column.width += extra;
        }
    }
    out
}

/// The left edge of each column in a row from `left` to `right`: `#` at the left, the rest packed
/// against the right edge.
fn lefts(left: f32, right: f32, columns: &[Column]) -> Vec<f32> {
    let mut out = vec![0.0; columns.len()];
    let mut x = right - PAD_X;
    for (i, column) in columns.iter().enumerate().skip(1).rev() {
        out[i] = x - column.width;
        x = out[i] - GAP;
    }
    out[0] = left + PAD_X;
    out
}

/// How a row is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Tone {
    Normal,
    /// Scored but under the minimum trades, or unscored.
    Dimmed,
    Failed,
}

/// The tone of a row: ineligible rows are quieter, failed rows quieter still.
pub(super) fn row_tone(row: &Row, metric: Metric, min_trades: usize) -> Tone {
    if row.in_sample.is_err() {
        Tone::Failed
    } else if is_eligible(row, metric, min_trades) {
        Tone::Normal
    } else {
        Tone::Dimmed
    }
}

fn tone_color(tone: Tone) -> Color32 {
    match tone {
        Tone::Normal => theme::text_primary(),
        Tone::Dimmed => theme::text_secondary(),
        Tone::Failed => theme::text_tertiary(),
    }
}

fn value_text(value: &InputValue) -> String {
    match value {
        InputValue::Int(v) => v.to_string(),
        InputValue::Float(v) => v.to_string(),
        InputValue::Bool(v) => v.to_string(),
        InputValue::String(v) | InputValue::Source(v) => v.clone(),
        InputValue::Color(v) => format!("#{v:06x}"),
    }
}

fn optional(value: Option<f64>, text: impl Fn(f64) -> String) -> String {
    value.map_or_else(|| DASH.to_owned(), text)
}

/// A score as the metric reads: money, a percent, a fraction as a percent or a ratio.
pub(super) fn score_text(metric: Metric, score: f64) -> String {
    match metric {
        Metric::NetProfit => PineReportFormat::signed_money(score),
        Metric::NetPercent => format!("{score:+.2}%"),
        Metric::WinRate => PineReportFormat::percent(score, false),
        // The score is minus the drawdown fraction: lowest drawdown is best.
        Metric::MaxDrawdown => PineReportFormat::percent(-score, false),
        Metric::ProfitFactor | Metric::Sharpe | Metric::Sortino | Metric::ReturnOverDrawdown => {
            PineReportFormat::ratio(score)
        }
    }
}

fn header_text(kind: Kind, axes: &[Axis], metric: Metric, wide: bool) -> String {
    match kind {
        Kind::Rank => "#".to_owned(),
        Kind::Axis(i) => axes.get(i).map_or_else(String::new, |a| a.title.clone()),
        Kind::Score => crate::pine_studio::optimizer::metric_label(metric).to_owned(),
        Kind::OutOfSample if wide => tr!("Out-of-sample").to_owned(),
        Kind::OutOfSample => tr!("OOS").to_owned(),
        Kind::Trades => tr!("Trades").to_owned(),
        Kind::Net => tr!("Net profit").to_owned(),
        Kind::ProfitFactor => tr!("PF").to_owned(),
        Kind::MaxDrawdown => tr!("Max DD").to_owned(),
    }
}

/// The text of every column of a row. A failed row carries its message in the score column and
/// leaves the figures empty.
pub(super) fn cell_texts(
    row: &Row,
    rank: usize,
    metric: Metric,
    columns: &[Column],
) -> Vec<String> {
    columns
        .iter()
        .map(|column| match (column.kind, &row.in_sample) {
            (Kind::Rank, _) => rank.to_string(),
            (Kind::Axis(i), _) => row.values.get(i).map_or_else(String::new, value_text),
            (Kind::Score, Err(message)) => message.clone(),
            (_, Err(_)) => String::new(),
            (Kind::Score, Ok(f)) => optional(metric.score(f), |s| score_text(metric, s)),
            (Kind::OutOfSample, Ok(_)) => match &row.out_of_sample {
                Some(Ok(f)) => optional(metric.score(f), |s| score_text(metric, s)),
                Some(Err(_)) => "failed".to_owned(),
                None => DASH.to_owned(),
            },
            (Kind::Trades, Ok(f)) => f.trades.to_string(),
            (Kind::Net, Ok(f)) => PineReportFormat::signed_money(f.net_profit),
            (Kind::ProfitFactor, Ok(f)) => optional(f.profit_factor, PineReportFormat::ratio),
            (Kind::MaxDrawdown, Ok(f)) => PineReportFormat::percent(f.max_drawdown_fraction, false),
        })
        .collect()
}

/// The results card, the "more not shown" line and the selected row. Returns the clicks.
pub(super) fn show(ui: &mut Ui, view: &View) -> Vec<Action> {
    let mut actions = Vec::new();
    if view.rows.is_empty() {
        return actions;
    }
    ui.add_space(SECTION);
    chrome::caption(ui, tr!("Results"));
    let split = view.rows.iter().any(|r| r.out_of_sample.is_some());
    let wide = ui.available_width() >= WIDE;
    let title_chars: Vec<usize> = view.axes.iter().map(|a| a.title.chars().count()).collect();
    let columns = columns_for(ui.available_width(), &title_chars, split, view.metric);
    card(ui, |ui| {
        header(ui, view, &columns, wide);
        for (i, &pos) in view.order.iter().take(MAX_ROWS_SHOWN).enumerate() {
            let Some(row) = view.rows.get(pos) else {
                continue;
            };
            hairline(ui);
            if data_row(ui, view, row, i + 1, view.selected == Some(pos), &columns) {
                actions.push(Action::Select(pos));
            }
        }
    });
    if view.order.len() > MAX_ROWS_SHOWN {
        chrome::footnote(
            ui,
            &format!(
                "{} more not shown",
                thousands(view.order.len() - MAX_ROWS_SHOWN)
            ),
        );
    }
    if let Some(pos) = view.selected.filter(|&p| p < view.rows.len()) {
        ui.add_space(SECTION);
        selected_card(ui, view, pos, &mut actions);
    }
    actions
}

fn header(ui: &mut Ui, view: &View, columns: &[Column], wide: bool) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::hover());
    let painter = ui.painter().with_clip_rect(rect);
    let at = lefts(rect.left(), rect.right(), columns);
    for (i, (column, left)) in columns.iter().zip(at).enumerate() {
        let cell = Rect::from_min_size(pos2(left, rect.top()), vec2(column.width, ROW_HEIGHT));
        let tip = match column.kind {
            Kind::OutOfSample => format!("Out-of-sample {}", view.metric.title().to_lowercase()),
            kind => header_text(kind, view.axes, view.metric, true),
        };
        ui.interact(cell, ui.scope_id().with(("optimizer-header", i)), Sense::hover())
            .on_hover_text(tip);
        let text = header_text(column.kind, view.axes, view.metric, wide);
        let galley = kit::digits(
            ui,
            &text,
            kit::size::CAPTION,
            kit::SEMIBOLD,
            theme::text_secondary(),
            column.width,
        );
        let x = match column.kind {
            Kind::Rank => left,
            _ => left + column.width - galley.size().x,
        };
        painter.galley(
            pos2(x, rect.center().y - galley.size().y / 2.0),
            galley,
            Color32::PLACEHOLDER,
        );
    }
}

/// Draws one row. Returns true when it was clicked.
fn data_row(
    ui: &mut Ui,
    view: &View,
    row: &Row,
    rank: usize,
    selected: bool,
    columns: &[Column],
) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
    if selected {
        ui.painter()
            .rect_filled(rect.shrink2(vec2(4.0, 1.0)), 6.0, theme::card_fill(true));
    } else if response.hovered() {
        ui.painter()
            .rect_filled(rect.shrink2(vec2(4.0, 1.0)), 6.0, theme::ink(10));
    }
    let tone = row_tone(row, view.metric, view.min_trades);
    let color = tone_color(tone);
    let painter = ui.painter().with_clip_rect(rect);
    let at = lefts(rect.left(), rect.right(), columns);
    let texts = cell_texts(row, rank, view.metric, columns);
    for (i, ((column, left), text)) in columns.iter().zip(&at).zip(&texts).enumerate() {
        let failed_message = tone == Tone::Failed && column.kind == Kind::Score;
        let (max_width, cell_color) = if failed_message {
            (rect.right() - PAD_X - left, theme::DOWN)
        } else {
            (column.width, color)
        };
        let galley = kit::digits(
            ui,
            text,
            kit::size::SUBHEADLINE,
            kit::MEDIUM,
            cell_color,
            max_width,
        );
        if galley.elided {
            let cell = Rect::from_min_size(pos2(*left, rect.top()), vec2(max_width, ROW_HEIGHT));
            ui.interact(
                cell,
                ui.scope_id().with(("optimizer-cell", rank, i)),
                Sense::hover(),
            )
            .on_hover_text(text.as_str());
        }
        let x = match column.kind {
            Kind::Rank => *left,
            _ if failed_message => *left,
            _ => left + column.width - galley.size().x,
        };
        painter.galley(
            pos2(x, rect.center().y - galley.size().y / 2.0),
            galley,
            Color32::PLACEHOLDER,
        );
    }
    response.clicked()
}

fn selected_card(ui: &mut Ui, view: &View, pos: usize, actions: &mut Vec<Action>) {
    chrome::caption(ui, tr!("Selected inputs"));
    let row = &view.rows[pos];
    let inputs = view
        .axes
        .iter()
        .zip(&row.values)
        .map(|(axis, value)| format!("{} = {}", axis.title, value_text(value)))
        .collect::<Vec<_>>()
        .join(" \u{b7} ");
    chrome::panel(ui, |ui| {
        ui.add(
            egui::Label::new(kit::text(
                inputs,
                kit::size::SUBHEADLINE,
                kit::MEDIUM,
                theme::text_primary(),
            ))
            .wrap(),
        );
        ui.add_space(8.0);
        if kit::push_button(ui, None, tr!("Apply these inputs"), row.in_sample.is_ok()).clicked() {
            actions.push(Action::Apply(pos));
        }
        ui.add_space(8.0);
        match &view.pick {
            PickView::None => {}
            PickView::Running => {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.add(LoadingIndicator::new().size(14.0));
                    ui.label(kit::text(
                        tr!("Running these inputs on every bar"),
                        kit::size::CAPTION,
                        kit::REGULAR,
                        theme::text_secondary(),
                    ));
                });
            }
            PickView::Ready(report) => {
                ui.add(
                    egui::Label::new(kit::text(
                        pick_summary(report),
                        kit::size::CAPTION,
                        kit::REGULAR,
                        theme::text_secondary(),
                    ))
                    .wrap(),
                );
            }
            PickView::Failed(message) => {
                ui.label(kit::text(
                    *message,
                    kit::size::CAPTION,
                    kit::REGULAR,
                    theme::DOWN,
                ));
            }
        }
    });
    if let PickView::Ready(report) = &view.pick {
        ui.add_space(SECTION);
        simulation_card(ui, report);
    }
}

/// One line about the pick over all bars.
pub(super) fn pick_summary(report: &StrategyReport) -> String {
    format!(
        "{} trades \u{b7} net {} \u{b7} PF {} \u{b7} max DD {} \u{b7} over {} bars",
        thousands(report.trades.len()),
        PineReportFormat::signed_money(report.net_profit()),
        optional(report.profit_factor(), PineReportFormat::ratio),
        PineReportFormat::percent(report.max_drawdown().1, false),
        thousands(report.times.len()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pine::strategy::optimizer::Figures;

    fn figures(net: f64, trades: usize) -> Figures {
        Figures {
            trades,
            net_profit: net,
            net_percent: net / 10.0,
            profit_factor: Some(1.5),
            max_drawdown: 50.0,
            max_drawdown_fraction: 0.05,
            win_rate: Some(0.5),
            sharpe: Some(1.0),
            sortino: Some(1.2),
        }
    }

    fn row(in_sample: Result<Figures, String>) -> Row {
        Row {
            index: 0,
            values: vec![InputValue::Int(9), InputValue::Float(0.5)],
            in_sample,
            out_of_sample: None,
        }
    }

    #[test]
    fn narrow_cards_drop_profit_factor_and_drawdown_and_fit() {
        for width in [300.0, 380.0, 599.0] {
            let cols = columns(width, 2, true, Metric::NetPercent);
            assert!(!cols.iter().any(|c| c.kind == Kind::ProfitFactor));
            assert!(!cols.iter().any(|c| c.kind == Kind::MaxDrawdown));
            let total: f32 = cols.iter().map(|c| c.width).sum::<f32>()
                + GAP * (cols.len() - 1) as f32
                + PAD_X * 2.0;
            assert!(total <= width + 0.01, "{width}: {total}");
        }
        let wide = columns(1000.0, 2, true, Metric::NetPercent);
        assert!(wide.iter().any(|c| c.kind == Kind::ProfitFactor));
        assert!(wide.iter().any(|c| c.kind == Kind::MaxDrawdown));
        assert!(wide.iter().any(|c| c.kind == Kind::OutOfSample));
        assert!(
            !columns(1000.0, 1, false, Metric::NetPercent)
                .iter()
                .any(|c| c.kind == Kind::OutOfSample)
        );
    }

    #[test]
    fn net_profit_is_not_shown_twice() {
        let has_net = |m| {
            columns(1000.0, 1, false, m)
                .iter()
                .any(|c| c.kind == Kind::Net)
        };
        assert!(!has_net(Metric::NetProfit));
        assert!(has_net(Metric::Sharpe));
    }

    #[test]
    fn columns_are_packed_inside_the_row() {
        let cols = columns(380.0, 2, true, Metric::NetPercent);
        let at = lefts(0.0, 380.0, &cols);
        assert!(at.windows(2).all(|w| w[0] < w[1]));
        let last = cols.len() - 1;
        assert!((at[last] + cols[last].width - (380.0 - PAD_X)).abs() < 0.01);
    }

    #[test]
    fn a_failed_row_shows_its_message_and_no_figures() {
        let cols = columns(1000.0, 2, true, Metric::NetPercent);
        let texts = cell_texts(
            &row(Err("Division by zero.".into())),
            3,
            Metric::NetProfit,
            &cols,
        );
        assert_eq!(texts[0], "3");
        assert_eq!(texts[1], "9");
        assert_eq!(texts[2], "0.5");
        assert_eq!(texts[3], "Division by zero.");
        assert!(texts[4..].iter().all(String::is_empty));
    }

    #[test]
    fn an_ok_row_reads_in_the_metric() {
        let cols = columns(1000.0, 1, true, Metric::NetPercent);
        let mut r = row(Ok(figures(1234.5, 12)));
        r.out_of_sample = Some(Ok(figures(-20.0, 4)));
        let texts = cell_texts(&r, 1, Metric::NetProfit, &cols);
        assert_eq!(texts[2], "+1,234.50");
        assert_eq!(texts[3], "-20.00");
        assert_eq!(texts[4], "12");
        assert_eq!(score_text(Metric::MaxDrawdown, -0.25), "25.00%");
        assert_eq!(score_text(Metric::NetPercent, 12.5), "+12.50%");
    }

    #[test]
    fn rows_under_the_minimum_trades_and_failures_are_quieter() {
        let good = row(Ok(figures(100.0, 20)));
        let few = row(Ok(figures(100.0, 3)));
        let failed = row(Err("x".into()));
        assert_eq!(row_tone(&good, Metric::NetProfit, 10), Tone::Normal);
        assert_eq!(row_tone(&few, Metric::NetProfit, 10), Tone::Dimmed);
        assert_eq!(row_tone(&failed, Metric::NetProfit, 10), Tone::Failed);
        assert_ne!(tone_color(Tone::Normal), tone_color(Tone::Dimmed));
        assert_ne!(tone_color(Tone::Dimmed), tone_color(Tone::Failed));
    }
}
