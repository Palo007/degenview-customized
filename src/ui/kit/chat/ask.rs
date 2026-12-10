//! The questions the model puts to the user: a card with one block per question, a button per
//! option (the description under its label), multiple choice with check marks and a Send button,
//! and "Other…" for the user's own words. Once answered, the card is a quiet record of what was
//! asked and said. Flat, no accent colour.

use crate::model::copilot::question::Answer;
use crate::model::copilot::{Draft, Question, Reply};
use crate::ui::icons::{self, Icon};
use crate::ui::{kit, theme};
use eframe::egui::{self, Id, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

/// The room around an option's text, and the square a multiple choice marks itself in.
const PAD: f32 = 8.0;
const MARK: f32 = 14.0;
const LINES: usize = 3;
pub const ASK_OTHER: &str = "Other…";
pub const ASK_SKIP: &str = "Skip";
pub const ASK_SEND: &str = "Send";

/// Where a button of the card was drawn, for the tests to click it.
pub fn ask_rect_id(prefix: &str, part_id: u64, label: &str) -> Id {
    Id::unique((format!("{prefix}-ask-rect"), part_id, label.to_owned()))
}

fn remember(ui: &Ui, prefix: &str, part_id: u64, label: &str, response: &egui::Response) {
    ui.data_mut(|data| data.insert_temp(ask_rect_id(prefix, part_id, label), response.rect));
}

/// The open questions of `part_id`: what the model asks, with the user's picks so far. The reply
/// once the user answers or skips. `prefix` names the surface ("copilot" or "ai") in the ids.
pub fn ask_card(ui: &mut Ui, prefix: &str, part_id: u64, questions: &[Question]) -> Option<Reply> {
    let draft_id = Id::unique((format!("{prefix}-ask"), part_id));
    let mut draft: Draft = ui
        .data(|data| data.get_temp(draft_id))
        .filter(|draft: &Draft| draft.fits(questions))
        .unwrap_or_else(|| Draft::new(questions));
    let mut reply = None;
    kit::card_frame(false).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 6.0;
        for (at, question) in questions.iter().enumerate() {
            if at > 0 {
                ui.add_space(4.0);
            }
            if let Some(chosen) = block(ui, prefix, part_id, at, question, questions, &mut draft) {
                reply = Some(chosen);
            }
        }
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let skip = kit::sheet_button(ui, ASK_SKIP, false, true);
            remember(ui, prefix, part_id, ASK_SKIP, &skip);
            if skip.clicked() {
                reply = Some(Reply::Skipped);
            }
            let other_open = (0..questions.len()).any(|at| draft.other_open(at));
            if !Draft::answers_on_click(questions) || other_open {
                let send = kit::sheet_button(ui, ASK_SEND, true, draft.is_complete());
                remember(ui, prefix, part_id, ASK_SEND, &send);
                if send.clicked() {
                    reply = draft.reply(questions);
                }
            }
        });
    });
    ui.data_mut(|data| data.insert_temp(draft_id, draft));
    reply
}

/// One question: its chip, its text and its options. The reply when a click answers at once.
fn block(
    ui: &mut Ui,
    prefix: &str,
    part_id: u64,
    at: usize,
    question: &Question,
    all: &[Question],
    draft: &mut Draft,
) -> Option<Reply> {
    let mut sent = None;
    if !question.header.trim().is_empty() {
        header_chip(ui, &question.header);
    }
    ui.add(
        egui::Label::new(kit::text(
            &question.question,
            kit::size::BODY,
            kit::SEMIBOLD,
            theme::text_primary(),
        ))
        .wrap(),
    );
    for (index, option) in question.options.iter().enumerate() {
        let picked = draft.is_picked(at, index);
        let row = option_row(
            ui,
            &option.label,
            &option.description,
            picked,
            question.multi_select,
        );
        remember(ui, prefix, part_id, &option.label, &row);
        if row.clicked() {
            draft.pick(at, question, index);
            if Draft::answers_on_click(all) {
                sent = draft.reply(all);
            }
        }
    }
    let other = draft.other_open(at);
    let row = option_row(ui, ASK_OTHER, "", other, question.multi_select);
    remember(ui, prefix, part_id, ASK_OTHER, &row);
    if row.clicked() {
        draft.toggle_other(at, question);
    }
    if let Some(text) = draft.other_mut(at) {
        let id = Id::unique((format!("{prefix}-ask-other"), part_id, at));
        let focused = ui.memory(|memory| memory.has_focus(id));
        let width = ui.available_width() - 24.0;
        let field = kit::field_frame(focused)
            .show(ui, |ui| {
                kit::plain_field(
                    ui,
                    id,
                    text,
                    "Your answer",
                    kit::size::BODY,
                    kit::REGULAR,
                    width,
                )
            })
            .inner;
        if field.lost_focus()
            && ui.input(|input| input.key_pressed(egui::Key::Enter))
            && let Some(reply) = draft.reply(all)
        {
            sent = Some(reply);
        }
    }
    sent
}

/// The word or two over a question, as a quiet capsule.
fn header_chip(ui: &mut Ui, label: &str) {
    let text = kit::galley(
        ui,
        label,
        kit::size::CAPTION + 0.5,
        kit::MEDIUM,
        theme::text_secondary(),
        f32::INFINITY,
    );
    let size = vec2(text.size().x + 16.0, text.size().y + 6.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(
        rect,
        size.y / 2.0,
        theme::with_alpha(theme::text_tertiary(), 0.14),
    );
    ui.painter().galley(
        rect.center() - text.size() / 2.0,
        text,
        theme::text_secondary(),
    );
}

/// An option as a full-width button: the label, the description under it in gray, and when it is
/// picked a tint and a check mark. A multiple choice shows an empty box when it is not.
fn option_row(
    ui: &mut Ui,
    label: &str,
    description: &str,
    picked: bool,
    multiple: bool,
) -> egui::Response {
    let gutter = if multiple { MARK + PAD } else { 0.0 };
    let width = ui.available_width();
    let inner = (width - 2.0 * PAD - gutter).max(40.0);
    let title = kit::galley_rows(
        ui,
        label,
        kit::size::BODY,
        kit::MEDIUM,
        theme::text_primary(),
        inner,
        LINES,
    );
    let note = (!description.trim().is_empty()).then(|| {
        kit::galley_rows(
            ui,
            description,
            kit::size::CAPTION + 0.5,
            kit::REGULAR,
            theme::text_secondary(),
            inner,
            LINES,
        )
    });
    let height = title.size().y + note.as_ref().map_or(0.0, |note| note.size().y + 2.0) + 12.0;
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let response = crate::ui::accessibility::label(response, label)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let painter = ui.painter();
    if picked {
        painter.rect_filled(rect, 8.0, theme::selected_tint(response.hovered()));
        painter.rect_stroke(rect, 8.0, theme::selected_stroke(), StrokeKind::Inside);
    } else {
        let fill = if response.hovered() { 0.1 } else { 0.05 };
        painter.rect_filled(rect, 8.0, kit::primary(fill));
    }
    if multiple {
        let mark = Rect::from_center_size(
            pos2(
                rect.left() + PAD + MARK / 2.0,
                rect.top() + 6.0 + title.size().y / 2.0,
            ),
            vec2(MARK, MARK),
        );
        painter.rect_stroke(
            mark,
            3.0,
            Stroke::new(1.0, theme::text_tertiary()),
            StrokeKind::Inside,
        );
        if picked {
            icons::paint(
                painter,
                mark.shrink(1.5),
                Icon::Check,
                theme::text_primary(),
            );
        }
    }
    let left = rect.left() + PAD + gutter;
    let below = title.size().y + 2.0;
    painter.galley(pos2(left, rect.top() + 6.0), title, theme::text_primary());
    if let Some(note) = note {
        painter.galley(
            pos2(left, rect.top() + 6.0 + below),
            note,
            theme::text_secondary(),
        );
    }
    response
}

/// What was asked and what the user said, once the card is answered.
pub fn ask_answered(ui: &mut Ui, questions: &[Question], reply: &Reply) {
    egui::Frame::new()
        .fill(theme::with_alpha(theme::text_tertiary(), 0.06))
        .stroke(Stroke::new(1.0, kit::hairline()))
        .corner_radius(10.0)
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            match reply {
                Reply::Answered(answers) => {
                    for Answer { question, value } in answers {
                        line(ui, question, kit::REGULAR, theme::text_secondary());
                        line(ui, value, kit::SEMIBOLD, theme::text_primary());
                    }
                }
                Reply::Skipped => {
                    let asked = questions
                        .first()
                        .map_or("", |first| first.question.as_str());
                    line(ui, asked, kit::REGULAR, theme::text_secondary());
                    line(ui, "Skipped", kit::REGULAR, theme::text_tertiary());
                }
            }
        });
}

fn line(ui: &mut Ui, text: &str, weight: f32, color: egui::Color32) {
    ui.add(egui::Label::new(kit::text(text, kit::size::SUBHEADLINE + 1.0, weight, color)).wrap());
}
