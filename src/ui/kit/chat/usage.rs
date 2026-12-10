//! The strip under the header: a usage-limit banner when the CLI warned of one, and one quiet row
//! with what the conversation has used. A click on the row opens the table behind it.

use crate::model::copilot::usage::{format_cost, format_tokens, model_label};
use crate::model::copilot::{LimitNotice, UsageTotals};
use crate::service::system::timezone::local_utc_offset_secs;
use crate::ui::kit::time_text::{clock_time, date_time_text, weekday_text};
use crate::ui::{kit, theme};
use eframe::egui::{self, Sense, Ui};

const FOOTER: &str =
    "Token count per model = in + out + cache. Cost uses catalog prices: an estimate, not a bill.";
const HEADINGS: [&str; 5] = ["Model", "In", "Out", "Cache", "Cost"];

/// Draws the banner and the usage row, top down. Nothing when there is nothing to say. `prefix`
/// names the chat's surface ("copilot" or "ai") in the ids.
pub fn usage_strip(ui: &mut Ui, prefix: &str, usage: &UsageTotals, limit: Option<&LimitNotice>) {
    if let Some(limit) = limit {
        banner(ui, limit);
    }
    if !usage.is_empty() {
        row(ui, prefix, usage);
    }
}

/// The banner's words: the headline, and when the window resets in the viewer's time zone: the
/// time today, the weekday and time within a week, else the date.
pub fn usage_banner_text(limit: &LimitNotice, now_ms: i64, utc_offset_secs: i64) -> String {
    let Some(secs) = limit.resets_at else {
        return limit.headline();
    };
    let reset_ms = secs.saturating_mul(1_000);
    let day = |ms: i64| (ms.div_euclid(1_000) + utc_offset_secs).div_euclid(86_400);
    let ahead = day(reset_ms) - day(now_ms);
    let when = match ahead {
        ..=0 => format!("at {}", clock_time(reset_ms, utc_offset_secs)),
        1..=6 => format!(
            "{} {}",
            weekday_text(reset_ms, utc_offset_secs),
            clock_time(reset_ms, utc_offset_secs)
        ),
        _ => date_time_text(reset_ms, utc_offset_secs),
    };
    format!("{} Resets {when}.", limit.headline())
}

fn banner(ui: &mut Ui, limit: &LimitNotice) {
    let offset = limit
        .resets_at
        .map_or(0, |secs| local_utc_offset_secs(secs.saturating_mul(1_000)));
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    let color = if limit.rejected {
        kit::RED
    } else {
        kit::ORANGE
    };
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(
                egui::Label::new(kit::text(
                    usage_banner_text(limit, now_ms, offset),
                    kit::size::SUBHEADLINE,
                    kit::REGULAR,
                    color,
                ))
                .wrap(),
            );
        });
}

/// The rows of the table: one per model, then the total.
pub fn usage_table(usage: &UsageTotals) -> Vec<[String; 5]> {
    let line = |name: String, row: &crate::model::copilot::ModelUsage| {
        [
            name,
            format_tokens(row.input),
            format_tokens(row.output),
            format_tokens(row.cache()),
            format_cost(row.cost_usd),
        ]
    };
    let mut rows: Vec<[String; 5]> = usage
        .models()
        .iter()
        .map(|row| line(model_label(&row.model).to_lowercase(), row))
        .collect();
    rows.push(line("Total".to_owned(), &usage.total()));
    rows
}

/// The row text: the context part amber when it is long, the rest quiet.
fn row_job(usage: &UsageTotals) -> egui::text::LayoutJob {
    let size = kit::size::SUBHEADLINE;
    let font = egui::FontId::proportional(size);
    let quiet = theme::text_secondary();
    let mut job = egui::text::LayoutJob::default();
    let mut put = |text: String, color: egui::Color32| {
        job.append(
            &text,
            0.0,
            egui::TextFormat {
                font_id: font.clone(),
                color,
                ..Default::default()
            },
        );
    };
    let mut rest = usage.rest_text().join(" \u{b7} ");
    if let Some(context) = usage.context_text() {
        let tone = if usage.is_long() { kit::ORANGE } else { quiet };
        put(context, tone);
        rest.insert_str(0, " \u{b7} ");
    }
    put(rest, quiet);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job
}

fn section(ui: &mut Ui, text: &str) {
    ui.label(kit::text(
        text,
        kit::size::SUBHEADLINE,
        kit::BOLD,
        theme::text_primary(),
    ));
}

fn row(ui: &mut Ui, prefix: &str, usage: &UsageTotals) {
    let response = egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(12, 4))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let mut job = row_job(usage);
            job.wrap.max_width = ui.available_width();
            ui.add(egui::Label::new(job).sense(Sense::click()))
        })
        .inner
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    // The gallery clicks the row to show the popover.
    ui.data_mut(|data| {
        data.insert_temp(egui::Id::unique(format!("{prefix}-usage-row")), response.rect)
    });
    let rows = usage_table(usage);
    let mut labels: Vec<String> = rows.iter().map(|cells| cells.join("   ")).collect();
    labels.push(usage.context_line());
    if let Some(note) = usage.long_note() {
        labels.push(note.chars().take(40).collect());
    }
    labels.push(FOOTER.chars().take(48).collect());
    kit::fitted_menu(
        ui,
        &response,
        egui::RectAlign::BOTTOM_START,
        &labels,
        |ui| popover(ui, usage, &rows),
    );
}

/// What the row opens: the main session's context, then every model with its tokens and cost.
fn popover(ui: &mut Ui, usage: &UsageTotals, rows: &[[String; 5]]) {
    ui.spacing_mut().item_spacing.y = 4.0;
    section(ui, "Main session context");
    let line = |ui: &mut Ui, text: String, color: egui::Color32| {
        ui.add(
            egui::Label::new(kit::text(text, kit::size::SUBHEADLINE, kit::REGULAR, color)).wrap(),
        );
    };
    line(ui, usage.context_line(), theme::text_secondary());
    if let Some(note) = usage.long_note() {
        line(ui, note, kit::ORANGE);
    }
    ui.add_space(6.0);
    section(ui, "All models, subagents included");
    ui.add_space(2.0);
    grid(ui, rows);
    ui.add_space(4.0);
    ui.add(
        egui::Label::new(kit::text(
            FOOTER,
            kit::size::SUBHEADLINE,
            kit::REGULAR,
            theme::text_secondary(),
        ))
        .wrap(),
    );
}

/// The table, painted by hand: normal line height, the model name at the left, the numbers right
/// aligned, the last column ending at the popover's right edge.
fn grid(ui: &mut Ui, rows: &[[String; 5]]) {
    const MIN_GAP: f32 = 14.0;
    const SPLIT: f32 = 6.0;
    let size = kit::size::SUBHEADLINE;
    let line = (size * 1.3).ceil();
    let last = rows.len() - 1;
    let mut cells = Vec::new();
    for (column, heading) in HEADINGS.iter().enumerate() {
        let galley = kit::galley(
            ui,
            heading,
            size,
            kit::SEMIBOLD,
            theme::text_secondary(),
            f32::INFINITY,
        );
        cells.push((0, column, galley));
    }
    for (index, row) in rows.iter().enumerate() {
        let weight = if index == last {
            kit::BOLD
        } else {
            kit::REGULAR
        };
        for (column, text) in row.iter().enumerate() {
            let galley = kit::galley(ui, text, size, weight, theme::text_primary(), f32::INFINITY);
            cells.push((index + 1, column, galley));
        }
    }
    let mut widths = [0.0_f32; 5];
    for (_, column, galley) in &cells {
        widths[*column] = widths[*column].max(galley.size().x);
    }
    let width = ui.available_width();
    let gap = ((width - widths.iter().sum::<f32>()) / 4.0).max(MIN_GAP);
    let height = line * (rows.len() + 1) as f32 + SPLIT;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());
    // Right edges, laid from the Cost column inwards; the name column starts at the left.
    let mut right = [0.0_f32; 5];
    let mut edge = rect.right();
    for column in (1..5).rev() {
        right[column] = edge;
        edge -= widths[column] + gap;
    }
    for (row, column, galley) in cells {
        let split = if row == rows.len() { SPLIT } else { 0.0 };
        let y = rect.top() + line * row as f32 + split + (line - galley.size().y) / 2.0;
        let x = if column == 0 {
            rect.left()
        } else {
            right[column] - galley.size().x
        };
        ui.painter()
            .galley(egui::pos2(x, y), galley, theme::text_primary());
    }
    let y = rect.top() + line * rows.len() as f32 + SPLIT / 2.0 + 1.0;
    ui.painter()
        .hline(rect.x_range(), y, egui::Stroke::new(1.0, kit::hairline()));
}
