//! The pieces of a chat that say what the model did: the header over its work ("Worked for 12s ·
//! Sonnet"), the quiet notes inside it, the divider where earlier messages were summarised, and
//! the bubble of a message waiting to be sent. The co-pilot and the Pine Studio assistant share
//! them.

use crate::ui::icons::{self, Icon};
use crate::ui::kit::loading::LoadingIndicator;
use crate::ui::kit::markdown_view;
use crate::ui::{kit, theme};
use eframe::egui::{self, Align, Align2, FontId, Id, Layout, Margin, Rect, Sense, Ui, pos2, vec2};

/// The height of a collapsible header row.
pub const CHAT_ROW_HEIGHT: f32 = 22.0;
/// The size of the working indicator.
pub const CHAT_INDICATOR: f32 = 12.0;
/// How far the trace's contents sit in from its header.
pub const CHAT_TRACE_INDENT: i8 = 18;

/// "Working… 5s" while it runs, "Worked for 12s" after.
pub fn working_label(running: bool, worked_ms: i64) -> String {
    let seconds = worked_ms / 1000;
    let time = if seconds >= 60 {
        format!("{}m {:02}s", seconds / 60, seconds % 60)
    } else {
        format!("{seconds}s")
    };
    match (running, seconds) {
        (true, 0) => "Working…".to_owned(),
        (true, _) => format!("Working… {time}"),
        (false, _) => format!("Worked for {time}"),
    }
}

/// The header row over the work of one turn: a chevron, the candle indicator while it runs, the
/// label and "· model". Clicking it opens or closes the block; the choice is kept under `id` for
/// each of the running and the finished state, and `default_open` is used until there is one.
/// Returns whether the block is open.
pub fn working_header(
    ui: &mut Ui,
    id: Id,
    running: bool,
    worked_ms: i64,
    model: Option<&str>,
    default_open: bool,
) -> bool {
    let choice_id = id.with(("trace-open", running));
    let open = ui
        .data(|data| data.get_temp::<bool>(choice_id))
        .unwrap_or(default_open);
    let label = working_label(running, worked_ms);

    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), CHAT_ROW_HEIGHT), Sense::click());
    let painter = ui.painter();
    let center = rect.center().y;
    icons::paint(
        painter,
        Rect::from_center_size(pos2(rect.left() + 6.0, center), vec2(10.0, 10.0)),
        if open {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        },
        theme::text_tertiary(),
    );
    let mut x = rect.left() + 18.0;
    if running {
        LoadingIndicator::new().size(CHAT_INDICATOR).paint_at(
            ui,
            Rect::from_center_size(
                pos2(x + CHAT_INDICATOR / 2.0, center),
                vec2(CHAT_INDICATOR, CHAT_INDICATOR),
            ),
        );
        x += CHAT_INDICATOR + 6.0;
    }
    let label_rect = ui.painter().text(
        pos2(x, center),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(kit::size::SUBHEADLINE + 1.0),
        theme::text_secondary(),
    );
    // The model that did the work, small and gray after the time.
    if let Some(model) = model {
        ui.painter().text(
            pos2(label_rect.right() + 6.0, center),
            Align2::LEFT_CENTER,
            format!("· {model}"),
            FontId::proportional(kit::size::SUBHEADLINE),
            theme::text_tertiary(),
        );
    }
    if response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
    {
        ui.data_mut(|data| data.insert_temp(choice_id, !open));
    }
    open
}

/// Muted text for the inside of a working block.
pub fn chat_note(ui: &mut Ui, text: &str, color: egui::Color32) {
    if text.trim().is_empty() {
        return;
    }
    // Muted text, so emphasis marks are dropped rather than drawn bold.
    let plain: String = markdown_view::inline(text.trim())
        .iter()
        .map(|span| span.text.as_str())
        .collect();
    ui.add(
        egui::Label::new(kit::text(
            plain,
            kit::size::SUBHEADLINE,
            kit::REGULAR,
            color,
        ))
        .selectable(true),
    );
}

/// A quiet divider where the conversation was compacted: it opens to the summary the model reads
/// in place of everything above it. The open state is kept under `id`.
pub fn summary_divider(ui: &mut Ui, id: Id, summary: &str) {
    let open_id = id.with("open");
    let open: bool = ui.data(|data| data.get_temp(open_id)).unwrap_or(false);
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), CHAT_ROW_HEIGHT), Sense::click());
    let center = rect.center().y;
    let color = theme::text_tertiary();
    let galley = kit::galley(
        ui,
        "Earlier messages summarised",
        kit::size::SUBHEADLINE,
        kit::REGULAR,
        color,
        rect.width(),
    );
    let width = galley.size().x + 18.0;
    let left = (rect.center().x - width / 2.0).max(rect.left());
    let line = egui::Stroke::new(1.0, kit::hairline());
    let painter = ui.painter();
    if left - 8.0 > rect.left() {
        painter.hline(egui::Rangef::new(rect.left(), left - 8.0), center, line);
        painter.hline(
            egui::Rangef::new(left + width + 8.0, rect.right()),
            center,
            line,
        );
    }
    icons::paint(
        painter,
        Rect::from_center_size(pos2(left + 5.0, center), vec2(10.0, 10.0)),
        if open {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        },
        color,
    );
    painter.galley(
        pos2(left + 18.0, center - galley.size().y / 2.0),
        galley,
        color,
    );
    if response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
    {
        ui.data_mut(|data| data.insert_temp(open_id, !open));
    }
    if open {
        egui::Frame::new()
            .inner_margin(Margin::symmetric(CHAT_TRACE_INDENT, 0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                chat_note(ui, summary, theme::text_secondary());
            });
    }
}

/// A message waiting for the current work to end, with a cross that takes it out of the queue
/// (true when the cross was clicked). With nothing running (after Stop, an error or a restart) it
/// is `held`, not waiting: Send goes on.
pub fn queued_bubble(ui: &mut Ui, text: &str, held: bool) -> bool {
    let mut removed = false;
    ui.with_layout(Layout::top_down(Align::Max), |ui| {
        egui::Frame::new()
            .fill(theme::with_alpha(theme::text_tertiary(), 0.08))
            .stroke(egui::Stroke::new(1.0, kit::hairline()))
            .corner_radius(12.0)
            .inner_margin(Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.set_max_width(ui.available_width() * 0.85);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(kit::text(
                        if held { "Not sent" } else { "Queued" },
                        kit::size::CAPTION + 0.5,
                        kit::REGULAR,
                        theme::text_tertiary(),
                    ));
                    removed = icons::button(
                        ui,
                        Icon::Xmark,
                        16.0,
                        theme::text_tertiary(),
                        "Remove from the queue",
                    )
                    .clicked();
                });
                ui.add(
                    egui::Label::new(kit::text(
                        text,
                        kit::size::BODY,
                        kit::REGULAR,
                        theme::text_secondary(),
                    ))
                    .wrap(),
                );
            });
    });
    removed
}
