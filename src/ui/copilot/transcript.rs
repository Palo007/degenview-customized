//! The conversation: what the user sent, the working trace of each turn (reasoning and tool
//! cards, one collapsible block) and the final answer under it.

use super::pine_cards;
use super::{Action, Approval, Choice, Notice, View};
use crate::model::attachment::Attachment;
use crate::model::copilot::pine;
use crate::model::copilot::usage::format_tokens;
use crate::model::copilot::{Message, Part, Role, Status, ToolState, model_title};
use crate::ui::icons::{self, Icon};
use crate::ui::kit::error_notice::{self, ErrorEvent, ErrorNotice};
use crate::ui::kit::loading::LoadingIndicator;
use crate::ui::kit::markdown_view;
use crate::ui::{kit, theme};
use eframe::egui::{self, Align, FontId, Id, Layout, Margin, Rect, Sense, Ui, pos2, vec2};
use serde_json::Value;

/// The most characters of a tool's request or result drawn.
const BLOCK_LIMIT: usize = 4000;

pub(super) fn show(ui: &mut Ui, view: &View<'_>, actions: &mut Vec<Action>) {
    egui::ScrollArea::vertical()
        .id_salt("copilot-transcript")
        .auto_shrink([false, false])
        .stick_to_bottom(true)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 10.0;
            ui.add_space(8.0);
            for message in view.transcript.messages() {
                if let Some(summary) = message.compaction() {
                    kit::summary_divider(ui, Id::unique(("copilot-compaction", message.id)), summary);
                    continue;
                }
                match message.role {
                    Role::User => {
                        ui.with_layout(Layout::top_down(Align::Max), |ui| {
                            images_row(ui, message);
                            let text = message.text();
                            if !text.is_empty() || message.images().is_empty() {
                                kit::user_bubble(ui, &text);
                            }
                        });
                    }
                    Role::Assistant => assistant(ui, message, view.now_ms, actions),
                }
            }
            if let Some(approval) = view.approval {
                approval_card(ui, approval, actions);
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs(1));
            }
            // The request is out and nothing has come back yet.
            let waiting = view.running
                && view.approval.is_none()
                && !view.compacting
                && view
                    .transcript
                    .messages()
                    .last()
                    .is_none_or(|last| last.role == Role::User);
            if waiting {
                thinking_row(ui, "Thinking");
            }
            if view.compacting {
                thinking_row(ui, "Summarising the earlier messages");
            }
            for (index, text) in view.queue.iter().enumerate() {
                let shown = if text.is_empty() {
                    "[image]"
                } else {
                    text.as_str()
                };
                if kit::queued_bubble(ui, shown, !view.running) {
                    actions.push(Action::Unqueue(index));
                }
            }
            if let Some(notice) = view.notice {
                notice_card(ui, notice, actions);
            }
            ui.add_space(8.0);
        });
}

/// "1:42" for 102 seconds.
pub(super) fn countdown(seconds: u64) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// The question a tool call is waiting on, under its card: what it would do, and Deny, Allow for
/// this chat and Always allow (when they may be offered) and Allow once. Flat, with no accent colour.
fn approval_card(ui: &mut Ui, approval: &Approval, actions: &mut Vec<Action>) {
    kit::card_frame(false).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            icons::inline(ui, Icon::LockFill, 14.0, theme::text_secondary());
            ui.add(
                egui::Label::new(kit::text(
                    format!("Allow the co-pilot to {}?", sentence(&approval.action)),
                    kit::size::BODY,
                    kit::SEMIBOLD,
                    theme::text_primary(),
                ))
                .wrap(),
            );
        });
        for line in std::iter::once(&approval.target).chain(approval.note.as_ref()) {
            if !line.is_empty() {
                ui.add(
                    egui::Label::new(kit::text(
                        line,
                        kit::size::SUBHEADLINE + 1.0,
                        kit::REGULAR,
                        theme::text_secondary(),
                    ))
                    .wrap(),
                );
            }
        }
        ui.label(kit::text(
            format!("Expires in {}.", countdown(approval.seconds_left)),
            kit::size::CAPTION + 0.5,
            kit::REGULAR,
            theme::text_tertiary(),
        ));
        ui.add_space(2.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if kit::sheet_button(ui, "Deny", false, true).clicked() {
                actions.push(Action::Answer(approval.id, Choice::Deny));
            }
            if approval.reusable
                && kit::sheet_button(ui, "Allow for this chat", false, true).clicked()
            {
                actions.push(Action::Answer(approval.id, Choice::ForChat));
            }
            if approval.reusable && kit::sheet_button(ui, "Always allow", false, true).clicked() {
                actions.push(Action::Answer(approval.id, Choice::Always));
            }
            if kit::sheet_button(ui, "Allow once", true, true).clicked() {
                actions.push(Action::Answer(approval.id, Choice::Once));
            }
        });
    });
}

/// "Draw on a chart" as "draw on a chart", for use inside a sentence.
pub(super) fn sentence(action: &str) -> String {
    let mut chars = action.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_lowercase().chain(chars).collect()
    })
}

/// The side of a thumbnail in a sent message.
const THUMB: f32 = 96.0;

/// The images of a user message as thumbnails, above its bubble. A file that is gone (or was
/// never on this machine) is a small grey box. Each image is read once and kept for the frames
/// after, so the disk is not touched while drawing.
fn images_row(ui: &mut Ui, message: &Message) {
    let images = message.images();
    if images.is_empty() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        for image in images {
            let key = Id::unique(("copilot-image", &image.id));
            let cached: Option<Option<Attachment>> = ui.ctx().data(|d| d.get_temp(key));
            let loaded = cached.unwrap_or_else(|| {
                let found = crate::service::attachment::dir()
                    .and_then(|dir| crate::service::attachment::load(&dir, image).ok());
                ui.ctx().data_mut(|d| d.insert_temp(key, found.clone()));
                found
            });
            match loaded {
                Some(attachment) => {
                    kit::thumbnail(ui, &attachment, THUMB);
                }
                None => missing_image(ui),
            }
        }
    });
}

fn missing_image(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(THUMB * 0.75, THUMB * 0.5), Sense::hover());
    ui.painter()
        .rect_filled(rect, 6.0, theme::with_alpha(theme::text_tertiary(), 0.18));
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        "Image not found",
        egui::FontId::proportional(kit::size::CAPTION),
        theme::text_tertiary(),
    );
}

fn assistant(ui: &mut Ui, message: &Message, now_ms: i64, actions: &mut Vec<Action>) {
    let id = Id::unique(("copilot-message", message.id));
    let running = message.is_running();
    if !message.trace().is_empty() || (running && message.parts.is_empty()) {
        working_block(ui, id, message, now_ms);
    }
    for part in message.answer() {
        match part {
            Part::Text { id, text } if !text.trim().is_empty() => {
                markdown_view::show(
                    ui,
                    Id::unique(("copilot-part", *id)),
                    &markdown_view::parse(text),
                );
            }
            Part::Ask {
                id,
                request_id,
                questions,
                reply: None,
            } => {
                if let Some(reply) = kit::ask_card(ui, "copilot", *id, questions) {
                    actions.push(Action::AnswerAsk(request_id.to_owned(), reply));
                }
            }
            Part::Ask {
                questions,
                reply: Some(reply),
                ..
            } => kit::ask_answered(ui, questions, reply),
            _ => {}
        }
    }
    match &message.status {
        Status::Stopped => caption(ui, "Stopped"),
        Status::Done if message.parts.iter().all(is_blank) => caption(ui, "No reply"),
        _ => {}
    }
}

fn is_blank(part: &Part) -> bool {
    matches!(part, Part::Text { text, .. } if text.trim().is_empty())
}

fn caption(ui: &mut Ui, text: &str) {
    ui.label(kit::text(
        text,
        kit::size::SUBHEADLINE,
        kit::REGULAR,
        theme::text_tertiary(),
    ));
}

/// The reasoning and tool cards of one turn under a header that opens and closes them. Open while
/// the turn runs, and when it did not end well; closed once it is done. The user's choice is
/// kept for each of those states.
fn working_block(ui: &mut Ui, id: Id, message: &Message, now_ms: i64) {
    let running = message.is_running();
    let model = message.model.as_deref().map(model_title);
    let open = kit::working_header(
        ui,
        id,
        running,
        message.worked_ms(now_ms),
        model.as_deref(),
        running || message.status != Status::Done,
    );
    if !open {
        return;
    }
    egui::Frame::new()
        .inner_margin(Margin {
            left: kit::CHAT_TRACE_INDENT,
            ..Margin::ZERO
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 6.0;
            let trace = message.trace();
            for part in trace {
                match part {
                    Part::Reasoning { text, .. } => {
                        kit::chat_note(ui, text, theme::text_tertiary())
                    }
                    Part::Text { text, .. } => kit::chat_note(ui, text, theme::text_secondary()),
                    // A helper's own calls are drawn inside its card.
                    Part::Tool {
                        parent: Some(_), ..
                    } => {}
                    Part::Tool {
                        id: part_id,
                        name,
                        input,
                        state,
                        ..
                    } => tool_card(ui, Id::unique(("copilot-tool", *part_id)), name, input, state),
                    Part::Helper { .. } => helper_card(ui, part, trace, now_ms),
                    Part::Compaction { .. }
                    | Part::Image { .. }
                    | Part::Ask { reply: None, .. } => {}
                    Part::Ask {
                        questions,
                        reply: Some(reply),
                        ..
                    } => kit::ask_answered(ui, questions, reply),
                }
            }
            if let Some(hint) = message.thinking_hint() {
                thinking_row(ui, &hint);
            }
        });
}

/// "12s" or "1m 05s".
pub(super) fn elapsed_label(ms: i64) -> String {
    let seconds = ms.max(0) / 1000;
    if seconds >= 60 {
        format!("{}m {:02}s", seconds / 60, seconds % 60)
    } else {
        format!("{seconds}s")
    }
}

/// What a helper card says at its right: its calls, tokens and time, whatever is known.
pub(super) fn helper_stats(tool_uses: u32, tokens: u64, elapsed_ms: i64) -> String {
    let mut parts = Vec::new();
    if tool_uses > 0 {
        parts.push(format!(
            "{tool_uses} {}",
            if tool_uses == 1 { "call" } else { "calls" }
        ));
    }
    if tokens > 0 {
        parts.push(format!("{} tok", format_tokens(tokens)));
    }
    parts.push(elapsed_label(elapsed_ms));
    parts.join(" · ")
}

/// A text on one line, cut with … at `max_width`.
fn one_line(
    ui: &Ui,
    text: &str,
    font: FontId,
    color: egui::Color32,
    max_width: f32,
) -> std::sync::Arc<egui::Galley> {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut job = egui::text::LayoutJob::simple(flat, font, color, max_width.max(10.0));
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    ui.painter().layout_job(job)
}

/// A small gray chip with the model's name: faint fill and hairline, like an argument chip.
fn model_chip(ui: &Ui, left_center: egui::Pos2, text: &str) -> f32 {
    const PAD: f32 = 6.0;
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        FontId::proportional(kit::size::CAPTION + 0.5),
        theme::text_secondary(),
    );
    let size = galley.size() + vec2(2.0 * PAD, 4.0);
    let rect = Rect::from_min_size(pos2(left_center.x, left_center.y - size.y / 2.0), size);
    ui.painter().rect(
        rect,
        4.0,
        theme::with_alpha(theme::text_primary(), 0.04),
        egui::Stroke::new(1.0, kit::hairline()),
        egui::StrokeKind::Inside,
    );
    ui.painter().galley(
        pos2(rect.left() + PAD, rect.center().y - galley.size().y / 2.0),
        galley,
        theme::text_secondary(),
    );
    size.x
}

/// A task the co-pilot handed to a helper agent: a row with its name and model, the task on one
/// line, its calls, tokens and time, and its state. Opens to the task, the helper's own tool rows
/// under a faint rule, and its report.
fn helper_card(ui: &mut Ui, part: &Part, trace: &[Part], now_ms: i64) {
    let Part::Helper {
        id,
        call_id,
        agent,
        model,
        task,
        title,
        state,
        report,
        tokens,
        tool_uses,
        started_ms,
        ended_ms,
    } = part
    else {
        return;
    };
    let open_id = Id::unique(("copilot-helper", *id)).with("open");
    let open: bool = ui.data(|data| data.get_temp(open_id)).unwrap_or(false);
    let elapsed = ended_ms.unwrap_or(now_ms) - started_ms;
    let calls: Vec<&Part> = trace
        .iter()
        .filter(
            |child| matches!(child, Part::Tool { parent: Some(parent), .. } if parent == call_id),
        )
        .collect();
    let calls_made = (*tool_uses).max(calls.len() as u32);
    let (rect, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), kit::CHAT_ROW_HEIGHT),
        Sense::click(),
    );
    let center = rect.center().y;
    icons::paint(
        ui.painter(),
        Rect::from_center_size(pos2(rect.left() + 6.0, center), vec2(10.0, 10.0)),
        if open {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        },
        theme::text_tertiary(),
    );
    let state_rect = Rect::from_center_size(pos2(rect.right() - 8.0, center), vec2(12.0, 12.0));
    let (stats_color, name_color) = match state {
        ToolState::Cancelled => (theme::text_tertiary(), theme::text_tertiary()),
        _ => (theme::text_tertiary(), theme::text_secondary()),
    };
    match state {
        ToolState::Running => LoadingIndicator::new()
            .size(kit::CHAT_INDICATOR)
            .paint_at(ui, state_rect),
        ToolState::Completed { .. } => {
            icons::paint(ui.painter(), state_rect, Icon::Check, kit::GREEN);
        }
        ToolState::Failed { .. } => icons::paint(ui.painter(), state_rect, Icon::Xmark, kit::RED),
        ToolState::AwaitingApproval => {
            icons::paint(
                ui.painter(),
                state_rect,
                Icon::Clock,
                theme::text_secondary(),
            );
        }
        ToolState::Cancelled => {
            icons::paint(
                ui.painter(),
                state_rect,
                Icon::Xmark,
                theme::text_tertiary(),
            );
        }
    }
    let stats = helper_stats(calls_made, *tokens, elapsed);
    let stats_galley = ui.painter().layout_no_wrap(
        stats,
        FontId::proportional(kit::size::CAPTION + 0.5),
        stats_color,
    );
    let stats_left = state_rect.left() - 8.0 - stats_galley.size().x;
    ui.painter().galley(
        pos2(stats_left, center - stats_galley.size().y / 2.0),
        stats_galley,
        stats_color,
    );
    let mut x = rect.left() + 20.0;
    icons::paint(
        ui.painter(),
        Rect::from_center_size(pos2(x + 6.0, center), vec2(12.0, 12.0)),
        Icon::Sparkles,
        name_color,
    );
    x += 18.0;
    let name = kit::galley(
        ui,
        agent,
        kit::size::SUBHEADLINE,
        kit::SEMIBOLD,
        name_color,
        (stats_left - x).max(20.0),
    );
    let name_width = name.size().x;
    ui.painter()
        .galley(pos2(x, center - name.size().y / 2.0), name, name_color);
    x += name_width + 6.0;
    if let Some(model) = model {
        x += model_chip(ui, pos2(x, center), &model_title(model)) + 8.0;
    }
    let said = if title.trim().is_empty() { task } else { title };
    if stats_left - 8.0 - x > 40.0 {
        let galley = one_line(
            ui,
            said,
            FontId::proportional(kit::size::SUBHEADLINE),
            theme::text_tertiary(),
            stats_left - 8.0 - x,
        );
        ui.painter().galley(
            pos2(x, center - galley.size().y / 2.0),
            galley,
            theme::text_tertiary(),
        );
    }
    if response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
    {
        ui.data_mut(|data| data.insert_temp(open_id, !open));
    }
    if !open {
        return;
    }
    let inner = egui::Frame::new()
        .inner_margin(Margin {
            left: 14,
            ..Margin::ZERO
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            if !task.trim().is_empty() {
                caption(ui, "Task");
                kit::chat_note(ui, task, theme::text_secondary());
            }
            for child in &calls {
                if let Part::Tool {
                    id: child_id,
                    name,
                    input,
                    state,
                    ..
                } = child
                {
                    tool_card(ui, Id::unique(("copilot-tool", *child_id)), name, input, state);
                }
            }
            match state {
                ToolState::Failed { error } => {
                    caption(ui, "Error");
                    kit::mono_block(ui, &clipped(error.trim_end()), kit::RED);
                }
                _ if !report.trim().is_empty() => {
                    caption(ui, "Report");
                    kit::chat_note(ui, report, theme::text_secondary());
                }
                _ => {}
            }
        });
    // The faint rule that ties the helper's work to its row.
    let rule = inner.response.rect;
    ui.painter().vline(
        rule.left() + 5.0,
        rule.y_range(),
        egui::Stroke::new(1.0, kit::hairline()),
    );
}

fn thinking_row(ui: &mut Ui, text: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        ui.add(LoadingIndicator::new().size(kit::CHAT_INDICATOR));
        ui.add(
            egui::Label::new(kit::text(
                text,
                kit::size::SUBHEADLINE,
                kit::REGULAR,
                theme::text_tertiary(),
            ))
            .truncate(),
        );
    });
}

/// The first text among a call's arguments (they are kept in key order), which says what it was
/// about.
pub(super) fn query_of(input: &Value) -> Option<&str> {
    input
        .as_object()?
        .values()
        .find_map(Value::as_str)
        .filter(|text| !text.trim().is_empty())
}

fn clipped(text: &str) -> String {
    if text.chars().count() <= BLOCK_LIMIT {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(BLOCK_LIMIT).collect();
    cut.push('…');
    cut
}

/// One tool call: a row with its state, name and query, opening to what it was asked and what it
/// answered.
fn tool_card(ui: &mut Ui, id: Id, name: &str, input: &Value, state: &ToolState) {
    let raw_name = name;
    let name = tool_label(name);
    let name = name.as_str();
    let open_id = id.with("open");
    let open: bool = ui.data(|data| data.get_temp(open_id)).unwrap_or(false);
    let (label, color) = match state {
        ToolState::Running => (format!("Running {name}"), theme::text_secondary()),
        ToolState::Completed { .. } => (name.to_owned(), theme::text_secondary()),
        ToolState::Failed { .. } => (format!("Failed: {name}"), theme::text_secondary()),
        ToolState::AwaitingApproval => (
            format!("Waiting for your approval in DegenView: {name}"),
            theme::text_secondary(),
        ),
        ToolState::Cancelled => (format!("Cancelled: {name}"), theme::text_tertiary()),
    };

    let (rect, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), kit::CHAT_ROW_HEIGHT),
        Sense::click(),
    );
    let center = rect.center().y;
    let icon_rect = Rect::from_center_size(pos2(rect.right() - 8.0, center), vec2(12.0, 12.0));
    icons::paint(
        ui.painter(),
        Rect::from_center_size(pos2(rect.left() + 6.0, center), vec2(10.0, 10.0)),
        if open {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        },
        theme::text_tertiary(),
    );
    match state {
        ToolState::Running => LoadingIndicator::new()
            .size(kit::CHAT_INDICATOR)
            .paint_at(ui, icon_rect),
        ToolState::Completed { .. } => {
            icons::paint(ui.painter(), icon_rect, Icon::Check, kit::GREEN);
        }
        ToolState::Failed { .. } => icons::paint(ui.painter(), icon_rect, Icon::Xmark, kit::RED),
        ToolState::AwaitingApproval => {
            icons::paint(
                ui.painter(),
                icon_rect,
                Icon::Clock,
                theme::text_secondary(),
            );
        }
        ToolState::Cancelled => {
            icons::paint(ui.painter(), icon_rect, Icon::Xmark, theme::text_tertiary());
        }
    }
    // Room for the state mark at the right edge.
    let right = rect.right() - 22.0;
    let mut x = rect.left() + 20.0;
    let name_galley = kit::galley(
        ui,
        &label,
        kit::size::SUBHEADLINE,
        kit::REGULAR,
        color,
        (right - x).max(20.0),
    );
    let name_width = name_galley.size().x;
    ui.painter().galley(
        pos2(x, center - name_galley.size().y / 2.0),
        name_galley,
        color,
    );
    x += name_width + 8.0;
    if let Some(argument) = chip_of(raw_name, input)
        && right - x > 40.0
    {
        arg_chip(ui, pos2(x, center), right - x, &argument);
    }
    if response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
    {
        ui.data_mut(|data| data.insert_temp(open_id, !open));
    }
    // A compile or a backtest report reads as a card under its row, open or not.
    if let ToolState::Completed { preview } = state
        && let Some(card) = pine::card(preview)
    {
        egui::Frame::new()
            .inner_margin(Margin {
                left: 20,
                top: 2,
                bottom: 4,
                ..Margin::ZERO
            })
            .show(ui, |ui| pine_cards::show(ui, &card));
    }
    if !open {
        return;
    }
    egui::Frame::new()
        .inner_margin(Margin {
            left: 20,
            ..Margin::ZERO
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            caption(ui, "Request");
            let request = serde_json::to_string_pretty(input).unwrap_or_default();
            kit::mono_block(ui, &clipped(&request), theme::text_secondary());
            match state {
                ToolState::Completed { preview } => {
                    caption(ui, "Result");
                    kit::mono_block(ui, &clipped(preview.trim_end()), theme::text_secondary());
                }
                ToolState::Failed { error } => {
                    caption(ui, "Error");
                    kit::mono_block(ui, &clipped(error.trim_end()), kit::RED);
                }
                ToolState::Running | ToolState::AwaitingApproval | ToolState::Cancelled => {}
            }
        });
}

/// How a tool reads in its row: the app's own tools get a plain name (`degenview_get_candles` is
/// "Market data"), the others lose their `degenview_` prefix and read as words; any other name
/// (`WebSearch`, `WebFetch`) is shown as it is.
pub fn tool_label(name: &str) -> String {
    let Some(rest) = name.strip_prefix("degenview_") else {
        return name.to_owned();
    };
    let friendly = match rest {
        "chart_features" => Some("Chart features"),
        "get_candles" => Some("Market data"),
        "add_drawings" => Some("Draw on chart"),
        "search_symbols" => Some("Search symbols"),
        "get_chart_snapshot" => Some("Chart snapshot"),
        "elliott_check" => Some("Elliott check"),
        "elliott_projections" => Some("Elliott projections"),
        "plan_elliott_drawings" => Some("Plan Elliott drawings"),
        "list_pine_scripts" => Some("Pine scripts"),
        "get_pine_script" => Some("Read script"),
        "update_pine_script" => Some("Write script draft"),
        "compile_pine_script" => Some("Compile script"),
        "save_pine_script" => Some("Save script"),
        "add_pine_script_to_chart" => Some("Apply script to chart"),
        "get_pine_inputs" => Some("Script inputs"),
        "list_chart_pine_instances" => Some("Scripts on chart"),
        "get_pine_instance" => Some("Script on chart"),
        "update_pine_instance" => Some("Change script settings"),
        "get_pine_report" => Some("Strategy report"),
        "remove_pine_instance" => Some("Remove script from chart"),
        _ => None,
    };
    if let Some(friendly) = friendly {
        return friendly.to_owned();
    }
    let mut words = rest.replace('_', " ");
    if let Some(first) = words.get_mut(0..1) {
        first.make_ascii_uppercase();
    }
    words
}

/// What a call was about, for the chip after its name: the search of `WebSearch`, the address of
/// `WebFetch`, the symbol of a chart tool; else the first text among the arguments.
pub(super) fn chip_of(name: &str, input: &Value) -> Option<String> {
    let object = input.as_object()?;
    let keys: &[&str] = match name.strip_prefix("degenview_").unwrap_or(name) {
        "WebSearch" => &["query"],
        "WebFetch" => &["url"],
        // The ids are all a Pine call has to say what it is about.
        "get_pine_script"
        | "update_pine_script"
        | "compile_pine_script"
        | "save_pine_script"
        | "add_pine_script_to_chart"
        | "get_pine_inputs" => &["script_id"],
        "get_pine_instance"
        | "update_pine_instance"
        | "get_pine_report"
        | "remove_pine_instance" => &["instance_id"],
        _ => &["query", "url", "symbol", "market", "title", "name"],
    };
    let preferred = keys.iter().find_map(|key| {
        object
            .get(*key)
            .and_then(Value::as_str)
            .filter(|text| !text.trim().is_empty())
    });
    preferred
        .or_else(|| query_of(input))
        .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// The argument of a call as a monospace chip: faint fill, hairline, cut with … at `max_width`.
fn arg_chip(ui: &mut Ui, left_center: egui::Pos2, max_width: f32, text: &str) {
    const PAD: f32 = 6.0;
    let mut job = egui::text::LayoutJob::simple(
        text.to_owned(),
        FontId::monospace(11.0),
        theme::text_secondary(),
        (max_width - 2.0 * PAD).max(10.0),
    );
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = ui.painter().layout_job(job);
    let size = galley.size() + vec2(2.0 * PAD, 4.0);
    let rect = Rect::from_min_size(pos2(left_center.x, left_center.y - size.y / 2.0), size);
    ui.painter().rect(
        rect,
        4.0,
        theme::with_alpha(theme::text_primary(), 0.04),
        egui::Stroke::new(1.0, kit::hairline()),
        egui::StrokeKind::Inside,
    );
    ui.painter().galley(
        pos2(rect.left() + PAD, rect.center().y - galley.size().y / 2.0),
        galley,
        theme::text_secondary(),
    );
}

fn notice_card(ui: &mut Ui, notice: &Notice, actions: &mut Vec<Action>) {
    match notice {
        Notice::NoModel(reason) => {
            kit::card_frame(false).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    icons::inline(ui, Icon::Key, 14.0, theme::text_secondary());
                    ui.label(kit::text(
                        "Choose an AI model",
                        kit::size::BODY,
                        kit::SEMIBOLD,
                        theme::text_primary(),
                    ));
                });
                ui.add(
                    egui::Label::new(kit::text(
                        reason,
                        kit::size::SUBHEADLINE + 1.0,
                        kit::REGULAR,
                        theme::text_secondary(),
                    ))
                    .wrap(),
                );
                ui.add_space(2.0);
                if kit::sheet_button(ui, "Open AI settings", false, true).clicked() {
                    actions.push(Action::OpenAiSettings);
                }
            });
        }
        Notice::SetUp(report) => {
            let card = ErrorNotice::new("copilot-setup", report).dismissable();
            if error_notice::show(ui, &card) == Some(ErrorEvent::Dismiss) {
                actions.push(Action::DismissNotice);
            }
            ui.add_space(6.0);
            if kit::sheet_button(ui, "Open AI settings", true, true).clicked() {
                actions.push(Action::OpenAiSettings);
            }
        }
        Notice::CompactFailed(report) => {
            let card = ErrorNotice::new("copilot-compact", report).dismissable();
            if error_notice::show(ui, &card) == Some(ErrorEvent::Dismiss) {
                actions.push(Action::DismissNotice);
            }
        }
        Notice::Info(text) => {
            kit::card_frame(false).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.add(
                        egui::Label::new(kit::text(
                            text,
                            kit::size::SUBHEADLINE + 1.0,
                            kit::REGULAR,
                            theme::text_secondary(),
                        ))
                        .wrap(),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icons::button(ui, Icon::Xmark, 16.0, theme::text_tertiary(), "Dismiss")
                            .clicked()
                        {
                            actions.push(Action::DismissNotice);
                        }
                    });
                });
            });
        }
        Notice::Failed(report) => {
            let card = ErrorNotice::new("copilot", report)
                .retry("Try again")
                .dismissable();
            match error_notice::show(ui, &card) {
                Some(ErrorEvent::Retry) => actions.push(Action::Retry),
                Some(ErrorEvent::Dismiss) => actions.push(Action::DismissNotice),
                None => {}
            }
        }
    }
}
