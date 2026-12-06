//! The History view with two runs picked: the older as "Before", the newer as "After", the
//! figures side by side with what changed, then which inputs, properties and market differ.
//! Everything is borrowed from the two entries; the buttons come back as `Action::Apply`.

use super::history::{date_of, market_text, run_name, small};
use super::tab_chrome::{self as chrome, SECTION, card, hairline};
use crate::i18n::tr;
use crate::pine_studio::inputs::format_time;
use crate::pine_studio::run_history::compare::{self, Diff, FigureRow, Format, Tone, figure_rows};
use crate::pine_studio::run_history::{Action, Entry};
use crate::ui::pine::report::PineReportFormat;
use crate::ui::{kit, theme};
use eframe::egui::{Color32, Sense, Ui, pos2, vec2};

const ROW_HEIGHT: f32 = 26.0;
const PAD_X: f32 = 10.0;
const DASH: &str = "\u{2014}";
/// The figure's name takes this share of the row; the three value columns share the rest.
const NAME_SHARE: f32 = 0.30;

/// The colour of a change: green when better, red when worse, quiet when equal or not comparable.
pub(super) fn tone_color(tone: Tone) -> Color32 {
    match tone {
        Tone::Better => theme::UP,
        Tone::Worse => theme::DOWN,
        Tone::Same | Tone::Unknown => theme::text_secondary(),
    }
}

/// A value as its figure reads. Net % is stored in percent units, Win % as a fraction.
fn value_text(row: &FigureRow, value: f64) -> String {
    match row.format {
        Format::Money => PineReportFormat::money(value),
        Format::Percent => PineReportFormat::percent(percent_fraction(row, value), false),
        Format::Ratio => PineReportFormat::ratio(value),
        Format::Count => PineReportFormat::count(value.max(0.0) as usize),
    }
}

fn change_text(row: &FigureRow, change: f64) -> String {
    match row.format {
        Format::Money => PineReportFormat::signed_money(change),
        Format::Percent => PineReportFormat::percent(percent_fraction(row, change), true),
        Format::Ratio => format!("{change:+.2}"),
        Format::Count => format!("{:+}", change as i64),
    }
}

fn percent_fraction(row: &FigureRow, value: f64) -> f64 {
    if row.title == "Net %" {
        value / 100.0
    } else {
        value
    }
}

/// The two runs, their figures and what changed between them.
pub(super) fn show(ui: &mut Ui, first: &Entry, second: &Entry) -> Vec<Action> {
    let mut actions = Vec::new();
    let (before, after) = compare::ordered(first, second);
    chrome::caption(ui, tr!("Compare"));
    chrome::panel(ui, |ui| {
        for (side, entry) in [(tr!("Before"), before), (tr!("After"), after)] {
            small(
                ui,
                format!(
                    "{side}: {} \u{b7} {} \u{b7} {}",
                    run_name(entry),
                    format_time(entry.at_ms),
                    market_text(entry)
                ),
                theme::text_secondary(),
            );
        }
        ui.add_space(2.0);
        small(
            ui,
            format!(
                "{} bars, {} - {} / {} bars, {} - {}",
                before.bars,
                date_of(before.first_bar_ms),
                date_of(before.last_bar_ms),
                after.bars,
                date_of(after.first_bar_ms),
                date_of(after.last_bar_ms),
            ),
            theme::text_tertiary(),
        );
    });
    ui.add_space(SECTION);
    match (&before.figures, &after.figures) {
        (Some(b), Some(a)) => table(ui, &figure_rows(b, a)),
        _ => chrome::footnote(ui, tr!("No figures were kept for one of these runs")),
    }
    ui.add_space(SECTION);
    chrome::caption(ui, tr!("What changed"));
    let mut diffs = compare::input_diffs(before, after);
    diffs.extend(compare::property_diffs(before, after));
    diffs.extend(compare::context_diffs(before, after));
    chrome::panel(ui, |ui| {
        if diffs.is_empty() {
            small(
                ui,
                tr!("Same inputs, properties, market and script"),
                theme::text_tertiary(),
            );
        }
        for diff in &diffs {
            small(ui, diff_text(diff), theme::text_secondary());
        }
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if kit::push_button(ui, None, tr!("Apply Before inputs"), true).clicked() {
                actions.push(Action::Apply(before.id));
            }
            if kit::push_button(ui, None, tr!("Apply After inputs"), true).clicked() {
                actions.push(Action::Apply(after.id));
            }
        });
    });
    actions
}

fn diff_text(diff: &Diff) -> String {
    if diff.name == "Script" {
        return tr!("Script: changed").to_owned();
    }
    let side = |v: &Option<String>| v.clone().unwrap_or_else(|| "not set".to_owned());
    format!(
        "{}: {} \u{2192} {}",
        diff.name,
        side(&diff.before),
        side(&diff.after)
    )
}

fn table(ui: &mut Ui, rows: &[FigureRow]) {
    card(ui, |ui| {
        header(ui);
        for row in rows {
            hairline(ui);
            data_row(ui, row);
        }
    });
}

/// The left of each column and the width of a value column, for a row of `width`.
fn columns(left: f32, width: f32) -> (f32, [f32; 3], f32) {
    let inner = (width - 2.0 * PAD_X).max(0.0);
    let name = inner * NAME_SHARE;
    let value = (inner - name) / 3.0;
    let at = |i: f32| left + PAD_X + name + value * i;
    (name, [at(0.0), at(1.0), at(2.0)], value)
}

fn header(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::hover());
    let painter = ui.painter().with_clip_rect(rect);
    let (name, lefts, value) = columns(rect.left(), rect.width());
    let cell = |ui: &Ui, text: &str, width: f32| {
        kit::digits(
            ui,
            text,
            kit::size::CAPTION,
            kit::SEMIBOLD,
            theme::text_secondary(),
            width,
        )
    };
    let title = cell(ui, tr!("Figure"), name);
    painter.galley(
        pos2(rect.left() + PAD_X, rect.center().y - title.size().y / 2.0),
        title,
        Color32::PLACEHOLDER,
    );
    for (text, left) in [tr!("Before"), tr!("After"), tr!("Change")]
        .into_iter()
        .zip(lefts)
    {
        let galley = cell(ui, text, value);
        painter.galley(
            pos2(
                left + value - galley.size().x,
                rect.center().y - galley.size().y / 2.0,
            ),
            galley,
            Color32::PLACEHOLDER,
        );
    }
}

fn data_row(ui: &mut Ui, row: &FigureRow) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::hover());
    let painter = ui.painter().with_clip_rect(rect);
    let (name, lefts, value) = columns(rect.left(), rect.width());
    let text_of = |v: Option<f64>| v.map_or_else(|| DASH.to_owned(), |v| value_text(row, v));
    let change = row
        .change
        .map_or_else(|| DASH.to_owned(), |c| change_text(row, c));
    let cells = [
        (text_of(row.before), theme::text_primary()),
        (text_of(row.after), theme::text_primary()),
        (change, tone_color(row.tone)),
    ];
    let title = kit::digits(
        ui,
        row.title,
        kit::size::SUBHEADLINE,
        kit::MEDIUM,
        theme::text_secondary(),
        name,
    );
    painter.galley(
        pos2(rect.left() + PAD_X, rect.center().y - title.size().y / 2.0),
        title,
        Color32::PLACEHOLDER,
    );
    for ((text, color), left) in cells.into_iter().zip(lefts) {
        let galley = kit::digits(ui, &text, kit::size::SUBHEADLINE, kit::MEDIUM, color, value);
        painter.galley(
            pos2(
                left + value - galley.size().x,
                rect.center().y - galley.size().y / 2.0,
            ),
            galley,
            Color32::PLACEHOLDER,
        );
    }
}
