//! The Report tab's History view: the runs kept for this script as a list (newest first, pinned
//! on top), and under it the selected run with its figures, inputs and the actions on it. Everything
//! is borrowed from `run_history::View`; clicks come back as `Action`s.

use super::figures::{self, Emphasis, Figure};
use super::history_compare;
use super::optimizer::thousands;
use super::tab_chrome::{self as chrome, SECTION, hairline};
use super::{optimizer_heatmap, optimizer_results};
use crate::i18n::tr;
use crate::pine::compiler::program::InputSchema;
use crate::pine::inputs::values::InputValues;
use crate::pine_studio::inputs::format_time;
use crate::pine_studio::optimizer::{self as optimizer_panel, PickView};
use crate::pine_studio::run_history::compare::value_text;
use crate::pine_studio::run_history::{
    Action, Entry, MAX_ROWS_KEPT, OptimizerRecord, StoredFigures, StoredSearch, View,
};
use crate::ui::icons::{self, Icon};
use crate::ui::pine::report::{self, PineReportFormat};
use crate::ui::{kit, theme};
use eframe::egui::{self, Color32, Rect, Sense, Ui, pos2, vec2};

/// Under this width the market, profit factor, drawdown and win columns are left out.
const WIDE: f32 = 700.0;
const ROW_HEIGHT: f32 = 26.0;
const PAD_X: f32 = 10.0;
const GAP: f32 = 6.0;
const DASH: &str = "\u{2014}";

/// What a column shows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    When,
    Run,
    Market,
    Net,
    ProfitFactor,
    MaxDrawdown,
    Trades,
    WinRate,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Column {
    kind: Kind,
    width: f32,
}

fn fixed_width(kind: Kind) -> f32 {
    match kind {
        Kind::When => 108.0,
        Kind::Run => 0.0,
        Kind::Market => 104.0,
        Kind::Net => 74.0,
        Kind::ProfitFactor => 46.0,
        Kind::MaxDrawdown => 58.0,
        Kind::Trades => 44.0,
        Kind::WinRate => 50.0,
    }
}

/// The columns for `width`: the run column takes what the fixed ones leave.
fn columns_for(width: f32) -> Vec<Column> {
    let kinds: &[Kind] = if width >= WIDE {
        &[
            Kind::When,
            Kind::Run,
            Kind::Market,
            Kind::Net,
            Kind::ProfitFactor,
            Kind::MaxDrawdown,
            Kind::Trades,
            Kind::WinRate,
        ]
    } else {
        &[Kind::When, Kind::Run, Kind::Net, Kind::Trades]
    };
    let fixed: f32 = kinds.iter().map(|&k| fixed_width(k)).sum();
    let gaps = GAP * (kinds.len() as f32 - 1.0);
    let run = (width - fixed - gaps - 2.0 * PAD_X).max(40.0);
    kinds
        .iter()
        .map(|&kind| Column {
            kind,
            width: if kind == Kind::Run {
                run
            } else {
                fixed_width(kind)
            },
        })
        .collect()
}

fn lefts(left: f32, columns: &[Column]) -> Vec<f32> {
    let mut x = left + PAD_X;
    columns
        .iter()
        .map(|c| {
            let at = x;
            x += c.width + GAP;
            at
        })
        .collect()
}

fn header_text(kind: Kind) -> &'static str {
    match kind {
        Kind::When => tr!("When"),
        Kind::Run => tr!("Run"),
        Kind::Market => tr!("Market"),
        Kind::Net => tr!("Net profit"),
        Kind::ProfitFactor => tr!("PF"),
        Kind::MaxDrawdown => tr!("Max DD"),
        Kind::Trades => tr!("Trades"),
        Kind::WinRate => tr!("Win"),
    }
}

/// The run's name: its label, else where it came from.
pub(super) fn run_name(entry: &Entry) -> String {
    match (&entry.label, &entry.optimizer) {
        (Some(label), _) if !label.is_empty() => label.clone(),
        (_, Some(record)) => tr!("Optimizer · {runs} runs", runs = record.runs),
        _ => entry.origin.title().to_owned(),
    }
}

pub(super) fn market_text(entry: &Entry) -> String {
    format!("{} \u{b7} {}", entry.symbol, entry.timeframe)
}

fn cell_text(entry: &Entry, kind: Kind) -> String {
    let figures = entry.figures.as_ref();
    let optional =
        |f: Option<f64>, show: fn(f64) -> String| f.map_or_else(|| DASH.to_owned(), show);
    match kind {
        Kind::When => format_time(entry.at_ms),
        Kind::Run => run_name(entry),
        Kind::Market => market_text(entry),
        Kind::Net => optional(
            figures.map(|f| f.net_profit),
            PineReportFormat::signed_money,
        ),
        Kind::ProfitFactor => optional(
            figures.and_then(|f| f.profit_factor),
            PineReportFormat::ratio,
        ),
        Kind::MaxDrawdown => optional(figures.map(|f| f.max_drawdown_fraction), |v| {
            PineReportFormat::percent(v, false)
        }),
        Kind::Trades => figures.map_or_else(|| DASH.to_owned(), |f| f.trades.to_string()),
        Kind::WinRate => optional(figures.and_then(|f| f.win_rate), |v| {
            PineReportFormat::percent(v, false)
        }),
    }
}

/// The list, the selected run's detail and the footnotes. Returns the clicks.
pub(super) fn show(ui: &mut Ui, view: &View) -> Vec<Action> {
    let mut actions = Vec::new();
    if view.entries.is_empty() {
        chrome::footnote(
            ui,
            tr!(
                "Each strategy result you stop at is kept here, to compare before and after a change."
            ),
        );
        return actions;
    }
    let mut order: Vec<&Entry> = view.entries.iter().collect();
    order.sort_by_key(|e| !e.pinned);
    let columns = columns_for(ui.available_width());
    chrome::caption(ui, tr!("Runs"));
    chrome::card(ui, |ui| {
        header(ui, &columns);
        for entry in &order {
            hairline(ui);
            let selected = view.selected.contains(&entry.id);
            let response = data_row(ui, view, entry, selected, &columns);
            if response.clicked() {
                let command = ui.input(|i| i.modifiers.command);
                actions.push(if command {
                    Action::ToggleCompare(entry.id)
                } else {
                    Action::Select(entry.id)
                });
            }
        }
    });
    let key = if cfg!(target_os = "macos") {
        "Cmd"
    } else {
        "Ctrl"
    };
    chrome::footnote(ui, &tr!("{key}-click a second run to compare", key = key));
    if let Some(note) = view.note {
        chrome::footnote(ui, note);
    }
    match view.selected {
        [id] => {
            if let Some(entry) = view.entries.iter().find(|e| e.id == *id) {
                ui.add_space(SECTION);
                detail(ui, view, entry, &mut actions);
                if let Some(record) = &entry.optimizer {
                    optimizer_detail(ui, view, entry, record, &mut actions);
                }
            }
        }
        [a, b] => {
            let find = |id: &u64| view.entries.iter().find(|e| e.id == *id);
            if let (Some(a), Some(b)) = (find(a), find(b)) {
                ui.add_space(SECTION);
                actions.extend(history_compare::show(ui, a, b));
            }
        }
        _ => {}
    }
    actions
}

fn header(ui: &mut Ui, columns: &[Column]) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::hover());
    let painter = ui.painter().with_clip_rect(rect);
    for (column, left) in columns.iter().zip(lefts(rect.left(), columns)) {
        let galley = kit::digits(
            ui,
            header_text(column.kind),
            kit::size::CAPTION,
            kit::SEMIBOLD,
            theme::text_secondary(),
            column.width,
        );
        let x = if matches!(column.kind, Kind::When | Kind::Run | Kind::Market) {
            left
        } else {
            left + column.width - galley.size().x
        };
        painter.galley(
            pos2(x, rect.center().y - galley.size().y / 2.0),
            galley,
            Color32::PLACEHOLDER,
        );
    }
}

fn data_row(
    ui: &mut Ui,
    view: &View,
    entry: &Entry,
    selected: bool,
    columns: &[Column],
) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
    if selected {
        ui.painter()
            .rect_filled(rect.shrink2(vec2(4.0, 1.0)), 6.0, theme::card_fill(true));
    } else if response.hovered() {
        ui.painter()
            .rect_filled(rect.shrink2(vec2(4.0, 1.0)), 6.0, theme::ink(10));
    }
    let painter = ui.painter().with_clip_rect(rect);
    let neutral = theme::text_secondary();
    for (column, left) in columns.iter().zip(lefts(rect.left(), columns)) {
        let text = cell_text(entry, column.kind);
        let color = match column.kind {
            Kind::Net => entry
                .figures
                .as_ref()
                .map_or(neutral, |f| report::tint(f.net_profit, neutral)),
            Kind::When | Kind::Market => neutral,
            _ => theme::text_primary(),
        };
        let mut left = left;
        let mut width = column.width;
        if column.kind == Kind::Run && entry.pinned {
            let side = 12.0;
            icons::paint(
                &painter,
                Rect::from_center_size(pos2(left + side / 2.0, rect.center().y), vec2(side, side)),
                Icon::StarFill,
                theme::text_secondary(),
            );
            left += side + 4.0;
            width -= side + 4.0;
        }
        let galley = kit::digits(ui, &text, kit::size::SUBHEADLINE, kit::MEDIUM, color, width);
        let name_width = galley.size().x;
        let at_left = matches!(column.kind, Kind::When | Kind::Run | Kind::Market);
        let x = if at_left {
            left
        } else {
            left + width - name_width
        };
        painter.galley(
            pos2(x, rect.center().y - galley.size().y / 2.0),
            galley,
            Color32::PLACEHOLDER,
        );
        if column.kind == Kind::Run {
            let tags = tags_of(view, entry);
            let room = width - name_width - 6.0;
            if !tags.is_empty() && room > 30.0 {
                let tag = kit::digits(
                    ui,
                    &tags.join(" \u{b7} "),
                    kit::size::CAPTION,
                    kit::REGULAR,
                    theme::text_tertiary(),
                    room,
                );
                painter.galley(
                    pos2(
                        left + name_width + 6.0,
                        rect.center().y - tag.size().y / 2.0,
                    ),
                    tag,
                    Color32::PLACEHOLDER,
                );
            }
        }
    }
    response
}

/// The small gray tags after a run's name.
fn tags_of(view: &View, entry: &Entry) -> Vec<&'static str> {
    let mut tags = Vec::new();
    if view.now_key == Some(entry.key.as_str()) {
        tags.push("Now");
    }
    if view.current_hash.is_some_and(|h| h != entry.source_hash) {
        tags.push(tr!("edited"));
    }
    tags
}

/// A square icon button that can be unavailable: faint, and answering only with its tooltip.
fn icon_button(ui: &mut Ui, icon: Icon, enabled: bool, tooltip: &str) -> bool {
    if enabled {
        return icons::button(ui, icon, 22.0, theme::text_secondary(), tooltip).clicked();
    }
    let (rect, response) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
    response.on_hover_text(tooltip);
    icons::paint(
        ui.painter(),
        Rect::from_center_size(rect.center(), vec2(22.0 * 0.62, 22.0 * 0.62)),
        icon,
        theme::text_tertiary().gamma_multiply(0.5),
    );
    false
}

pub(super) fn small(ui: &mut Ui, text: impl Into<String>, color: Color32) {
    ui.add(egui::Label::new(kit::text(text, kit::size::CAPTION, kit::REGULAR, color)).wrap());
}

/// The first ten characters of a `format_time` stamp: the date.
pub(super) fn date_of(ms: i64) -> String {
    format_time(ms).chars().take(10).collect()
}

fn detail(ui: &mut Ui, view: &View, entry: &Entry, actions: &mut Vec<Action>) {
    chrome::caption(ui, tr!("Selected run"));
    chrome::panel(ui, |ui| {
        title_row(ui, view, entry, actions);
        ui.add_space(2.0);
        small(
            ui,
            format!(
                "{} \u{b7} {} \u{b7} {} bars, {} - {}",
                format_time(entry.at_ms),
                market_text(entry),
                entry.bars,
                date_of(entry.first_bar_ms),
                date_of(entry.last_bar_ms),
            ),
            theme::text_secondary(),
        );
        if view.current_hash.is_some_and(|h| h != entry.source_hash) {
            small(
                ui,
                tr!("The script has changed since this run"),
                theme::text_tertiary(),
            );
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if kit::push_button(ui, None, tr!("Apply these inputs"), true).clicked() {
                actions.push(Action::Apply(entry.id));
            }
            ui.add_space(4.0);
            let (star, tip) = if entry.pinned {
                (Icon::StarFill, "Unpin")
            } else {
                (Icon::Star, "Pin")
            };
            let can_pin = entry.pinned || !view.pinned_full;
            let tip = if can_pin {
                tip
            } else {
                "20 runs are pinned already"
            };
            if icon_button(ui, star, can_pin, tip) {
                actions.push(Action::Pin(entry.id, !entry.pinned));
            }
            if icon_button(ui, Icon::Pencil, true, "Rename") {
                actions.push(Action::StartRename(entry.id));
            }
            let tip = if entry.pinned {
                "Unpin it first"
            } else {
                "Delete"
            };
            if icon_button(ui, Icon::Trash, !entry.pinned, tip) {
                actions.push(Action::Delete(entry.id));
            }
        });
        ui.add_space(10.0);
        if let Some(figures) = &entry.figures {
            figure_grid(ui, figures);
        } else {
            small(
                ui,
                tr!("No figures were kept for this run"),
                theme::text_tertiary(),
            );
        }
        ui.add_space(10.0);
        chrome::rule(ui);
        ui.add_space(8.0);
        for row in &entry.inputs {
            small(
                ui,
                format!("{}: {}", row.title, value_text(&row.value)),
                theme::text_secondary(),
            );
        }
        if entry.inputs.is_empty() {
            small(ui, tr!("No inputs"), theme::text_tertiary());
        }
        ui.add_space(8.0);
        if entry.properties.is_empty() {
            small(ui, tr!("Script defaults"), theme::text_tertiary());
        } else {
            for (name, value) in &entry.properties {
                small(
                    ui,
                    format!("{name}: {}", value_text(value)),
                    theme::text_tertiary(),
                );
            }
        }
    });
}

/// The run's name, or the field it is renamed in.
fn title_row(ui: &mut Ui, view: &View, entry: &Entry, actions: &mut Vec<Action>) {
    match view.renaming {
        Some((id, text)) if id == entry.id => {
            let mut buffer = text.to_owned();
            let field = ui.add(
                egui::TextEdit::singleline(&mut buffer)
                    .font(egui::FontId::proportional(kit::size::BODY))
                    .desired_width(ui.available_width())
                    .hint_text(entry.origin.title()),
            );
            if buffer != text {
                actions.push(Action::EditRename(buffer));
            }
            let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
            if escape {
                actions.push(Action::CancelRename);
            } else if field.lost_focus() {
                actions.push(Action::CommitRename);
            } else if !field.has_focus() {
                field.request_focus();
            }
        }
        _ => {
            ui.add(
                egui::Label::new(kit::text(
                    run_name(entry),
                    kit::size::BODY,
                    kit::SEMIBOLD,
                    theme::text_primary(),
                ))
                .truncate(),
            );
        }
    }
}

/// An optimizer run's settings, its ranked table and its heatmap, drawn by the Optimizer's own
/// cards from the stored record. Clicks come back as `SelectRow` and `ApplyRow`.
fn optimizer_detail(
    ui: &mut Ui,
    view: &View,
    entry: &Entry,
    record: &OptimizerRecord,
    actions: &mut Vec<Action>,
) {
    let rows = record.rows();
    let order: Vec<usize> = (0..rows.len()).collect();
    let axes = record.axes();
    let metric = record.metric();
    ui.add_space(SECTION);
    chrome::caption(ui, tr!("Optimizer"));
    chrome::footnote(ui, &settings_line(record));
    let values = InputValues::new();
    let results = optimizer_panel::View {
        schema: InputSchema::default(),
        values: &values,
        estimate: Ok((0, 0)),
        running: None,
        outcome: None,
        rows: &rows,
        order: &order,
        axes: &axes,
        metric,
        min_trades: record.min_trades,
        heatmap: None,
        selected: view.opt_selected,
        pick: PickView::None,
        stale: false,
        can_run: Err(""),
    };
    for action in optimizer_results::show(ui, &results) {
        match action {
            optimizer_panel::Action::Select(pos) => actions.push(Action::SelectRow(pos)),
            optimizer_panel::Action::Apply(pos) => actions.push(Action::ApplyRow(entry.id, pos)),
            _ => {}
        }
    }
    if record.runs > MAX_ROWS_KEPT {
        chrome::footnote(
            ui,
            &tr!(
                "Top {shown} of {runs} kept",
                shown = thousands(rows.len()),
                runs = thousands(record.runs)
            ),
        );
    }
    if let Some(heatmap) = record.heatmap()
        && let Some(optimizer_panel::Action::Select(pos)) =
            optimizer_heatmap::show(ui, &heatmap, &axes, metric, view.opt_selected)
        && pos < rows.len()
    {
        actions.push(Action::SelectRow(pos));
    }
}

/// "Net profit · Grid · 2,500 combinations · 2,480 runs, 3 failed · 42 s", plus "cancelled".
fn settings_line(record: &OptimizerRecord) -> String {
    let search = match record.search {
        StoredSearch::Grid => tr!("Grid").to_owned(),
        StoredSearch::Random { samples } => {
            tr!("Random, {samples} samples", samples = thousands(samples))
        }
    };
    let mut runs = tr!("{runs} runs", runs = thousands(record.runs));
    if record.failed > 0 {
        runs.push_str(&tr!(", {failed} failed", failed = thousands(record.failed)));
    }
    let seconds = record.elapsed_ms / 1000;
    let elapsed = match seconds {
        0 => tr!("under 1 s").to_owned(),
        1..=59 => format!("{seconds} s"),
        _ => format!("{} min {} s", seconds / 60, seconds % 60),
    };
    let mut line = format!(
        "{} \u{b7} {search} \u{b7} {} combinations \u{b7} {runs} \u{b7} {elapsed}",
        crate::pine_studio::optimizer::metric_label(record.metric()),
        thousands(record.total),
    );
    if record.cancelled {
        line.push_str(&format!(" · {}", tr!("cancelled")));
    }
    line
}

fn figure_grid(ui: &mut Ui, f: &StoredFigures) {
    let primary = theme::text_primary();
    let neutral = theme::text_secondary();
    let dash = || DASH.to_owned();
    let list = [
        Figure::new(
            tr!("Net profit"),
            PineReportFormat::signed_money(f.net_profit),
            report::tint(f.net_profit, neutral),
        ),
        Figure::new(
            tr!("Net %"),
            PineReportFormat::percent(f.net_percent / 100.0, true),
            report::tint(f.net_percent, neutral),
        ),
        Figure::new(
            tr!("Profit factor"),
            f.profit_factor.map_or_else(dash, PineReportFormat::ratio),
            primary,
        ),
        Figure::new(
            tr!("Max drawdown"),
            PineReportFormat::percent(f.max_drawdown_fraction, false),
            primary,
        ),
        Figure::new(tr!("Trades"), f.trades.to_string(), primary),
        Figure::new(
            tr!("Win rate"),
            f.win_rate
                .map_or_else(dash, |v| PineReportFormat::percent(v, false)),
            primary,
        ),
        Figure::new(
            tr!("Sharpe"),
            f.sharpe.map_or_else(dash, PineReportFormat::ratio),
            neutral,
        ),
        Figure::new(
            tr!("Sortino"),
            f.sortino.map_or_else(dash, PineReportFormat::ratio),
            neutral,
        ),
    ];
    figures::grid(ui, "history-detail", &list, list.len(), Emphasis::Key);
}
