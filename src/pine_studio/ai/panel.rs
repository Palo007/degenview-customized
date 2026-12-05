//! The assistant's panel under the editor: the conversation, the change it proposes as a diff, and
//! the box to ask for the next one. A view only: it reads the [`Assistant`] and reports what was
//! pressed; `ai::host` acts on it.

use super::models::{self, ModelList};
use super::plan::Plan;
use super::prompt::{self, Mode, Turn};
use super::{Assistant, Entry, Notice, Proposal, ToolStep};
use crate::clock::now_ms;
use crate::i18n::{tr, tr_c, tr_n};
use crate::model::attachment::{Attachment, AttachmentRef};
use crate::model::copilot::{
    COMPACT_COMMAND, Effort, ModelOption, NEW_COMMAND, Reply, SlashCommand, is_exact_command,
};
use crate::pine_studio::editor::diff_view;
use crate::service::llm::ProviderKind;
use crate::service::llm::prefs::{PINE_AUTO_MODEL, PineBackend};
use crate::ui::icons::{self, Icon};
use crate::ui::kit::attach;
use crate::ui::kit::bar;
use crate::ui::kit::error_notice::{self, ErrorEvent, ErrorNotice};
use crate::ui::kit::loading::LoadingIndicator;
use crate::ui::kit::markdown_view;
use crate::ui::{kit, theme};
use eframe::egui::{
    self, Align, Align2, Color32, FontId, Id, Key, Layout, Margin, Rect, Sense, Ui, pos2, vec2,
};
use std::time::{Duration, Instant};

/// The loading indicator beside "Thinking…" and "Writing the script…".
const INDICATOR: f32 = 28.0;
const HEADER_HEIGHT: f32 = 38.0;
/// The composer (the box and its controls) and the line under it.
const BOTTOM_HEIGHT: f32 = 128.0;
/// The model menu's width. A text field inside a menu must not ask for more, or the menu grows to
/// fill the window.
const MENU_WIDTH: f32 = 300.0;
/// Space between the menu's edge and its fields and cards.
const MENU_INSET: f32 = 8.0;
/// Where a menu's text starts: the headings' and rows' own inset.
const MENU_TEXT_INSET: f32 = 14.0;
/// The least room the header gives the model chip: under it the chip is left out.
const MIN_CHIP: f32 = 76.0;
/// How long a Copy button says "Copied".
const COPIED_FOR: Duration = Duration::from_millis(1400);

/// Starting points for an empty conversation, for each mode.
fn examples(mode: Mode) -> [&'static str; 3] {
    match mode {
        Mode::Ask => [
            tr!("Explain what this script does"),
            tr!("What could go wrong with this logic?"),
            tr!("How would I add an alert to this?"),
        ],
        Mode::Plan => [
            tr!("Find what makes this script slow"),
            tr!("Plan how to add a stop loss"),
            tr!("Suggest how to simplify this script"),
        ],
        Mode::Edit => [
            tr!("Add an input for the length"),
            tr!("Plot a marker when the signal crosses"),
            tr!("Tidy up the names and add comments"),
        ],
    }
}

/// What the panel needs to know about the provider, worked out by the host.
pub struct Setup {
    /// What answers: the API provider's name, or "Claude Code".
    pub provider: String,
    /// The model as the chip shows it.
    pub model: String,
    pub backend: PineBackend,
    /// The models Claude Code offers, and the one in use (as the CLI names it).
    pub claude_models: Vec<ModelOption>,
    pub claude_model: String,
    /// Why a request cannot be made yet ("Add your OpenAI API key"), if it cannot.
    pub problem: Option<String>,
    /// How hard the chat's requests think, when the person chose; else Auto.
    pub effort: Option<Effort>,
    /// The model in use takes an effort, so the effort chip is offered (Claude Code only).
    pub effort_applies: bool,
    /// What a request sends, in a line: "Bollinger Squeeze · 42 lines · No problems".
    pub context: String,
    /// Each provider, and whether it can be used now (it has a key, or needs none).
    pub providers: Vec<(ProviderKind, bool)>,
    pub current: ProviderKind,
}

impl Setup {
    /// Who a request is sent to, as the line under the composer says it.
    fn destination(&self) -> &str {
        match self.backend {
            PineBackend::Api => &self.provider,
            PineBackend::ClaudeCode => "Claude Code (your subscription)",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PanelAction {
    Send,
    Stop,
    Accept,
    Discard,
    /// Start a new chat (a draft, saved when its first message is sent).
    NewChat,
    /// Open one of this script's saved chats.
    OpenChat(String),
    /// Give the open chat a name of the person's choosing.
    RenameChat(String),
    /// Delete the open chat.
    DeleteChat,
    /// Copy the path of the log of the open chat's latest run.
    CopyRunLogPath,
    /// The user's answer to a question the model asked.
    AnswerAsk(String, Reply),
    OpenSettings,
    Close,
    SetMode(Mode),
    /// Carry out the plan in the last reply: switch to Edit and ask for it.
    Implement,
    /// Carry out the plan the assistant submitted in Plan mode.
    ApprovePlan,
    /// Manual (false) or Auto (true): whether a clean change is applied without a review.
    SetAuto(bool),
    /// Change the plan: the box takes the keyboard, ready for what to change.
    RevisePlan,
    DiscardPlan,
    /// Open the review sheet over the proposed change.
    Review,
    /// The model menu opened: fetch the current provider's models.
    LoadModels,
    SetModel(String),
    SetProvider(ProviderKind),
    /// Use Claude Code with this model (the CLI's name for it).
    SetClaudeModel(String),
    /// How hard the chat's requests think; none is Auto (by mode).
    SetEffort(Option<Effort>),
    /// Ask the last message again.
    Retry,
    /// Put the last message back in the box to change it.
    EditLast,
    DismissNotice,
    /// Take the queued message at this index out of the queue.
    Unqueue(usize),
}

/// The slash commands the pop-up offers, which depend on what the backend can do.
pub fn commands(backend: PineBackend) -> &'static [SlashCommand] {
    match backend {
        // Only a Claude Code chat can be compacted: through the API only the last six exchanges
        // are sent anyway.
        PineBackend::ClaudeCode => &[COMPACT_COMMAND, NEW_COMMAND],
        PineBackend::Api => &[NEW_COMMAND],
    }
}

/// The toolbar's assistant button: lit while its panel is open.
pub fn panel_button<A, M>(panel_open: bool, on_click: A) -> bar::Button<A, M> {
    let tip = if panel_open {
        tr!("Hide the assistant")
    } else {
        tr!("Ask an AI assistant to change this script")
    };
    bar::Button::new("ai", tip)
        .icon(Icon::Sparkles)
        .active(panel_open)
        .on_click(on_click)
}

pub fn show(ui: &mut Ui, ai: &mut Assistant, setup: &Setup, script_name: &str) -> Vec<PanelAction> {
    let mut actions = Vec::new();
    let full = ui.available_rect_before_wrap();
    ui.allocate_rect(full, Sense::hover());
    ui.painter().rect_filled(full, 0.0, theme::background());
    let header = egui::Rect::from_min_size(full.min, vec2(full.width(), HEADER_HEIGHT));
    let bottom = BOTTOM_HEIGHT;
    let body = egui::Rect::from_min_max(
        header.left_bottom(),
        egui::pos2(full.right(), (full.bottom() - bottom).max(header.bottom())),
    );
    let input = egui::Rect::from_min_max(body.left_bottom(), full.right_bottom());

    header_bar(
        &mut ui.new_child(egui::UiBuilder::new().max_rect(header)),
        ai,
        setup,
        &mut actions,
    );
    ui.painter().hline(
        full.x_range(),
        header.bottom(),
        egui::Stroke::new(1.0, kit::hairline()),
    );

    // The usage-limit banner and the usage row sit between the header and the conversation.
    let strip_area = egui::Rect::from_min_max(
        header.left_bottom(),
        egui::pos2(full.right(), body.bottom()),
    );
    let mut strip_ui = ui.new_child(egui::UiBuilder::new().max_rect(strip_area));
    strip_ui.spacing_mut().item_spacing.y = 0.0;
    kit::usage_strip(&mut strip_ui, "ai", &ai.usage, ai.limit.as_ref());
    let body = egui::Rect::from_min_max(
        egui::pos2(
            full.left(),
            strip_ui
                .min_rect()
                .bottom()
                .max(header.bottom())
                .min(body.bottom()),
        ),
        body.right_bottom(),
    );
    let mut body_ui = ui.new_child(egui::UiBuilder::new().max_rect(body.shrink2(vec2(12.0, 0.0))));
    body_ui.set_clip_rect(body.intersect(ui.clip_rect()));
    transcript(&mut body_ui, ai, setup, script_name, &mut actions);

    let mut input_ui =
        ui.new_child(egui::UiBuilder::new().max_rect(input.shrink2(vec2(12.0, 6.0))));
    composer(&mut input_ui, ai, setup, &mut actions);
    // Files dropped on the panel and pictures pasted into the box join the tray.
    let composer_focused = ui.memory(|memory| memory.has_focus(Id::unique("ai-input")));
    ai.tray.intake(ui.ctx(), full, composer_focused);
    actions
}

fn header_bar(ui: &mut Ui, ai: &mut Assistant, setup: &Setup, actions: &mut Vec<PanelAction>) {
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        ui.add_space(12.0);
        icons::inline(ui, Icon::Sparkles, 13.0, kit::ACCENT);
        let title = kit::chats_title(
            ui,
            &kit::ChatsMenu {
                prefix: "ai",
                placeholder: tr!("Assistant"),
                chats: &ai.chats.chats,
                current: ai.chats.current.as_ref(),
                idle: !ai.is_busy(),
                has_run_log: ai.has_run_log(),
            },
        );
        actions.extend(title.action.map(|action| match action {
            kit::ChatsAction::New => PanelAction::NewChat,
            kit::ChatsAction::Open(id) => PanelAction::OpenChat(id),
            kit::ChatsAction::Rename(title) => PanelAction::RenameChat(title),
            kit::ChatsAction::Delete => PanelAction::DeleteChat,
            kit::ChatsAction::CopyRunLogPath => PanelAction::CopyRunLogPath,
        }));
        let close = |ui: &mut Ui, actions: &mut Vec<PanelAction>| {
            if icons::button(
                ui,
                Icon::Xmark,
                24.0,
                theme::text_secondary(),
                tr!("Hide the assistant"),
            )
            .clicked()
            {
                actions.push(PanelAction::Close);
            }
        };
        if title.renaming {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(6.0);
                close(ui, actions);
            });
            return;
        }
        ui.add_space(2.0);
        // What the buttons on the right need; the chip takes what is left, shortens to fit, and
        // gives way when there is almost nothing (the model is also chosen in Settings).
        let buttons = 6.0 + 24.0 + 8.0 + 24.0 + 24.0;
        let room = ui.available_width() - buttons;
        // The effort chip, for Claude Code and a model that thinks, only when the model chip still
        // has its minimum beside it.
        let effort_label = format!("Effort: {}", setup.effort.map_or("Auto", Effort::label));
        let effort_width = chip_width(ui, &effort_label) + 6.0;
        let with_effort = setup.effort_applies && room - effort_width >= MIN_CHIP;
        let model_room = if with_effort {
            room - effort_width
        } else {
            room
        };
        if model_room >= MIN_CHIP {
            let chip = model_chip(
                ui,
                &format!("{} · {}", setup.provider, setup.model),
                model_room,
                "ai-model-chip",
                "Choose the model",
            );
            if chip.clicked() {
                actions.push(PanelAction::LoadModels);
            }
            kit::menu_popup(&chip)
                .width(MENU_WIDTH)
                .show(|ui| model_menu(ui, ai, setup, actions));
            if with_effort {
                let busy = ai.is_busy();
                let chip = model_chip(
                    ui,
                    &effort_label,
                    effort_width + 30.0,
                    "ai-effort-chip",
                    if busy {
                        "Wait for the reply to finish"
                    } else {
                        "How hard the model thinks"
                    },
                );
                if !busy {
                    effort_menu(ui, &chip, setup.effort, actions);
                }
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(6.0);
            close(ui, actions);
            if !ai.is_busy()
                && (!ai.turns.is_empty() || ai.notice.is_some())
                && icons::button(ui, Icon::Plus, 24.0, theme::text_secondary(), "New chat")
                    .clicked()
            {
                actions.push(PanelAction::NewChat);
            }
        });
    });
}

/// The width a header chip needs for `label`.
fn chip_width(ui: &Ui, label: &str) -> f32 {
    kit::galley_rows(
        ui,
        label,
        kit::size::SUBHEADLINE,
        kit::MEDIUM,
        theme::text_secondary(),
        240.0,
        1,
    )
    .size()
    .x + 30.0
}

/// The menu of the effort chip: Auto (low to ask, medium to edit, high to plan), then each level.
fn effort_menu(
    ui: &Ui,
    chip: &egui::Response,
    current: Option<Effort>,
    actions: &mut Vec<PanelAction>,
) {
    const AUTO_HINT: &str = "Low to ask, Medium to edit, High to plan";
    let mut rows: Vec<(&str, Option<&str>)> = vec![("Auto", Some(AUTO_HINT))];
    rows.extend(Effort::ALL.iter().map(|effort| (effort.label(), None)));
    kit::fitted_menu_rows(ui, chip, egui::RectAlign::BOTTOM_START, &rows, |ui| {
        let mut choices: Vec<Option<Effort>> = vec![None];
        choices.extend(Effort::ALL.iter().copied().map(Some));
        for choice in choices {
            let mut row = kit::MenuRow::new(choice.map_or("Auto", Effort::label));
            row.current = choice == current;
            row.reserve_icon = false;
            if choice.is_none() {
                row.shortcut = Some(AUTO_HINT);
            }
            if kit::menu_row(ui, row).clicked() {
                actions.push(PanelAction::SetEffort(choice));
                ui.close();
            }
        }
    });
}

/// A quiet pill with a chevron that opens a menu: the provider and model, or the effort. `id` is
/// where it records its rectangle, for the gallery to click it.
fn model_chip(ui: &mut Ui, label: &str, widest: f32, id: &str, tip: &str) -> egui::Response {
    let galley = kit::galley_rows(
        ui,
        label,
        kit::size::SUBHEADLINE,
        kit::MEDIUM,
        theme::text_secondary(),
        (widest - 30.0).clamp(40.0, 240.0),
        1,
    );
    let size = vec2(galley.size().x + 30.0, 22.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    // Where the chip is, for the gallery to click it.
    ui.data_mut(|data| data.insert_temp(Id::unique(id), rect));
    let response = response
        .on_hover_text(tip)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let painter = ui.painter();
    painter.rect_filled(
        rect,
        11.0,
        theme::ink(if response.hovered() { 16 } else { 9 }),
    );
    painter.galley(
        pos2(rect.left() + 10.0, rect.center().y - galley.size().y / 2.0),
        galley,
        theme::text_secondary(),
    );
    icons::paint(
        painter,
        Rect::from_center_size(pos2(rect.right() - 11.0, rect.center().y), vec2(9.0, 9.0)),
        Icon::ChevronDown,
        theme::text_tertiary(),
    );
    response
}

/// The menu behind the chip: Claude Code's models, then which API provider, and which of its models.
fn model_menu(ui: &mut Ui, ai: &mut Assistant, setup: &Setup, actions: &mut Vec<PanelAction>) {
    kit::menu_scope(ui, MENU_WIDTH);
    // However long a provider's error is, the menu is this wide and no wider.
    ui.set_max_width(MENU_WIDTH);
    let using_claude = setup.backend == PineBackend::ClaudeCode;
    kit::menu_heading(ui, "Claude Code \u{b7} your subscription");
    let mut auto = kit::MenuRow::new("Auto");
    auto.current = using_claude && setup.claude_model == PINE_AUTO_MODEL;
    auto.reserve_icon = false;
    auto.shortcut = Some("Sonnet; Opus to plan");
    if kit::menu_row(ui, auto).clicked() {
        actions.push(PanelAction::SetClaudeModel(PINE_AUTO_MODEL.to_owned()));
        ui.close();
    }
    for option in &setup.claude_models {
        let mut row = kit::MenuRow::new(&option.name);
        row.current = using_claude && option.value == setup.claude_model;
        row.reserve_icon = false;
        if kit::menu_row(ui, row).clicked() {
            actions.push(PanelAction::SetClaudeModel(option.value.clone()));
            ui.close();
        }
    }
    kit::menu_separator(ui);
    kit::menu_heading(ui, tr!("Provider"));
    for (kind, ready) in &setup.providers {
        let mut row = kit::MenuRow::new(kind.title());
        row.current = !using_claude && *kind == setup.current;
        row.reserve_icon = false;
        row.shortcut = (!ready).then_some(tr!("needs a key"));
        if kit::menu_row(ui, row).clicked() {
            actions.push(if *ready {
                PanelAction::SetProvider(*kind)
            } else {
                PanelAction::OpenSettings
            });
            ui.close();
        }
    }
    // The CLI picks its own models; only an API provider has a list to filter.
    if !using_claude {
        kit::menu_separator(ui);
        api_models(ui, ai, setup, actions);
    }
}

/// The model section of the menu for an API provider: a filter, and the models its key can use.
fn api_models(ui: &mut Ui, ai: &mut Assistant, setup: &Setup, actions: &mut Vec<PanelAction>) {
    let inner = MENU_WIDTH - 2.0 * MENU_INSET;
    kit::menu_heading(ui, tr!("Model"));
    egui::Frame::new()
        .inner_margin(Margin::symmetric(MENU_INSET as i8, 4))
        .show(ui, |ui| {
            let field = kit::search_field(
                ui,
                Id::unique("ai-model-filter"),
                &mut ai.model_filter,
                tr!("Filter, or type a model name"),
                inner,
            );
            let typed = ai.model_filter.trim().to_owned();
            if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !typed.is_empty() {
                actions.push(PanelAction::SetModel(typed));
                ai.model_filter.clear();
                ui.close();
            }
        });
    let note = |ui: &mut Ui, text: &str, color: Color32| {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_space(MENU_TEXT_INSET);
            ui.add(
                egui::Label::new(kit::text(text, kit::size::SUBHEADLINE, kit::REGULAR, color))
                    .wrap(),
            );
        });
        ui.add_space(4.0);
    };
    let typed = ai.model_filter.trim().to_owned();
    let mut listed = false;
    match ai.models.get(&setup.current).cloned().unwrap_or_default() {
        ModelList::Unloaded | ModelList::Loading => {
            ui.horizontal(|ui| {
                ui.add_space(MENU_TEXT_INSET);
                ui.add(LoadingIndicator::new().size(12.0));
                ui.add_space(6.0);
                ui.label(kit::text(
                    tr!("Loading models…"),
                    kit::size::SUBHEADLINE,
                    kit::REGULAR,
                    theme::text_secondary(),
                ));
            });
            ui.add_space(6.0);
        }
        ModelList::Failed(report) => {
            ui.add_space(4.0);
            egui::Frame::new()
                .inner_margin(Margin::symmetric(MENU_INSET as i8, 0))
                .show(ui, |ui| {
                    ui.set_width(inner);
                    let notice = ErrorNotice::new("models", &report).retry(tr!("Try again"));
                    if error_notice::show(ui, &notice) == Some(ErrorEvent::Retry) {
                        actions.push(PanelAction::LoadModels);
                    }
                });
            ui.add_space(6.0);
        }
        ModelList::Ready(ids) => {
            listed = ids.contains(&typed);
            let shown = models::matching(&ids, &ai.model_filter);
            if shown.is_empty() {
                note(ui, tr!("No model matches."), theme::text_tertiary());
            }
            egui::ScrollArea::vertical()
                .max_height(240.0)
                .auto_shrink([true, true])
                .show(ui, |ui| {
                    for id in shown {
                        let mut row = kit::MenuRow::new(id);
                        row.current = *id == setup.model;
                        row.reserve_icon = false;
                        if kit::menu_row(ui, row).clicked() {
                            actions.push(PanelAction::SetModel(id.clone()));
                            ui.close();
                        }
                    }
                });
        }
    }
    // A name the provider's list does not show: a new model, or a compatible server's own.
    if !typed.is_empty() && !listed {
        let label = tr!("Use \"{model}\"", model = typed);
        let mut row = kit::MenuRow::new(&label);
        row.reserve_icon = false;
        if kit::menu_row(ui, row).clicked() {
            actions.push(PanelAction::SetModel(typed));
            ai.model_filter.clear();
            ui.close();
        }
    }
}
fn transcript(
    ui: &mut Ui,
    ai: &mut Assistant,
    setup: &Setup,
    script_name: &str,
    actions: &mut Vec<PanelAction>,
) {
    let output = egui::ScrollArea::vertical()
        .id_salt("ai-transcript")
        .auto_shrink([false, false])
        // Follows a growing reply, but a card or hint on an empty panel stays at the top.
        .stick_to_bottom(!ai.turns.is_empty() || ai.is_busy())
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 10.0;
            ui.add_space(8.0);
            if let Some(problem) = &setup.problem
                && setup_card(ui, problem)
            {
                actions.push(PanelAction::OpenSettings);
            }
            if ai.turns.is_empty() && !ai.is_busy() && ai.proposal.is_none() {
                empty_state(ui, ai, script_name);
            }
            let count = ai.turns.len();
            let busy = ai.is_busy();
            let can_implement = ai.can_implement();
            for (index, turn) in ai.turns.iter().enumerate() {
                match turn {
                    Turn::User(_) | Turn::UserWith { .. } => {
                        // The last message can be changed and sent again once it has an answer.
                        let editable = !busy && index + 2 == count;
                        let (text, images) = match turn {
                            Turn::UserWith { text, images } => (text.as_str(), images.as_slice()),
                            Turn::User(text) => (text.as_str(), &[][..]),
                            _ => continue,
                        };
                        if user_message(ui, text, images, editable) {
                            actions.push(PanelAction::EditLast);
                        }
                    }
                    Turn::Interrupted { .. } => {
                        if interrupted_row(ui, index + 1 == count && !busy) {
                            actions.push(PanelAction::Retry);
                        }
                    }
                    Turn::Summary(text) => {
                        kit::summary_divider(ui, Id::unique(("ai-compaction", index)), text);
                    }
                    Turn::Assistant { text, mode } => {
                        let id = Id::unique(("ai-turn", index));
                        if index + 1 == count && !busy {
                            working(ui, ai, id, false);
                        }
                        assistant_message(ui, id, text, *mode, true);
                        if index + 1 == count && !busy {
                            if reply_actions(ui, id, text) {
                                actions.push(PanelAction::Retry);
                            }
                            if can_implement && implement_button(ui) {
                                actions.push(PanelAction::Implement);
                            }
                        }
                    }
                }
            }
            if let Some(request) = ai.pending_request() {
                let images: Vec<AttachmentRef> = ai
                    .pending_images()
                    .iter()
                    .map(|image| image.meta.clone())
                    .collect();
                user_message(ui, request, &images, false);
            }
            if ai.is_running() {
                working(ui, ai, Id::unique("ai-streaming"), true);
                open_questions(ui, ai, actions);
                // The header's indicator already says it works until there is text to show.
                if !ai.streaming.trim().is_empty() {
                    assistant_message(ui, Id::unique("ai-streaming"), &ai.streaming, ai.mode, false);
                }
            }
            if let Some(plan) = &ai.plan {
                plan_card(ui, plan, actions);
            }
            if let Some(notice) = &ai.notice {
                let can_retry =
                    !ai.input.trim().is_empty() || (ai.queue_held && !ai.queue.is_empty());
                notice_banner(ui, notice, can_retry, actions);
            }
            if let Some(proposal) = &ai.proposal {
                proposal_card(ui, proposal, actions);
            }
            if ai.compaction.is_some() {
                summarising(ui);
            }
            // What waits to be sent: "Queued" while something runs, "Not sent" when it is held or
            // waiting for a change or plan to be answered.
            let waiting = ai.queue_held || !ai.is_busy();
            for (index, item) in ai.queue.iter().enumerate() {
                let mut shown = item.text.clone();
                for image in &item.images {
                    if !shown.is_empty() {
                        shown.push('\n');
                    }
                    shown.push_str(&image.placeholder());
                }
                if kit::queued_bubble(ui, &shown, waiting) {
                    actions.push(PanelAction::Unqueue(index));
                }
            }
            ui.add_space(8.0);
            if std::mem::take(&mut ai.scroll_to_end) {
                ui.scroll_to_cursor(Some(Align::BOTTOM));
            }
        });
    // For the tests: whether the end of the conversation is what is on screen.
    let at_end =
        output.state.clamped_offset().y + output.inner_rect.height() >= output.content_size.y - 1.0;
    ui.data_mut(|data| data.insert_temp(Id::unique("ai-transcript-at-end"), at_end));
}
/// What to do before the first request, with the button under the text so it never crowds it.
fn setup_card(ui: &mut Ui, problem: &str) -> bool {
    let mut clicked = false;
    egui::Frame::new()
        .fill(theme::with_alpha(kit::ACCENT, 0.08))
        .corner_radius(10.0)
        .stroke(egui::Stroke::new(1.0, theme::with_alpha(kit::ACCENT, 0.25)))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                icons::inline(ui, Icon::Key, 14.0, kit::ACCENT);
                ui.label(kit::text(
                    problem,
                    kit::size::SUBHEADLINE + 1.0,
                    kit::SEMIBOLD,
                    theme::text_primary(),
                ));
            });
            ui.add(
                egui::Label::new(kit::text(
                    tr!(
                        "{stored} The script is sent to the provider you pick.",
                        stored = crate::platform::key_stays_stored()
                    ),
                    kit::size::CAPTION + 0.5,
                    kit::REGULAR,
                    theme::text_secondary(),
                ))
                .wrap(),
            );
            ui.add_space(4.0);
            clicked = kit::sheet_button(ui, tr!("Open Settings"), true, true).clicked();
        });
    clicked
}

fn empty_state(ui: &mut Ui, ai: &mut Assistant, script_name: &str) {
    ui.add_space(6.0);
    let (line, examples) = match ai.mode {
        Mode::Ask => (
            tr!(
                "Ask about {script}. Nothing is edited in Ask mode.",
                script = script_name
            ),
            examples(Mode::Ask),
        ),
        Mode::Plan => (
            tr!(
                "Say what you want from {script}. The assistant looks at it and measures it, then gives you a plan to approve. Nothing is edited in Plan mode.",
                script = script_name
            ),
            examples(Mode::Plan),
        ),
        Mode::Edit => (
            tr!("Describe a change to {script}.", script = script_name),
            examples(Mode::Edit),
        ),
    };
    ui.add(
        egui::Label::new(kit::text(
            line,
            kit::size::BODY,
            kit::REGULAR,
            theme::text_secondary(),
        ))
        .wrap(),
    );
    ui.spacing_mut().item_spacing.y = 6.0;
    for example in examples {
        if suggestion(ui, example) {
            ai.input = example.to_owned();
            ai.focus_input = true;
        }
    }
}

/// One suggested question, as a full-width row.
fn suggestion(ui: &mut Ui, text: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    let painter = ui.painter();
    painter.rect(
        rect,
        8.0,
        theme::ink(if response.hovered() { 14 } else { 7 }),
        egui::Stroke::new(1.0, kit::hairline()),
        egui::StrokeKind::Inside,
    );
    painter.text(
        pos2(rect.left() + 12.0, rect.center().y),
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(kit::size::BODY),
        theme::text_primary(),
    );
    icons::paint(
        painter,
        Rect::from_center_size(pos2(rect.right() - 16.0, rect.center().y), vec2(10.0, 10.0)),
        Icon::ChevronRight,
        theme::text_tertiary(),
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}
/// A sent image read from disk, kept for the session by id. None when its file is gone.
fn sent_image(ui: &Ui, reference: &AttachmentRef) -> Option<Attachment> {
    let key = Id::unique(("ai-sent-image", reference.id.as_str()));
    if let Some(found) = ui.data(|data| data.get_temp::<Option<Attachment>>(key)) {
        return found;
    }
    let loaded = crate::service::attachment::dir()
        .and_then(|dir| crate::service::attachment::load(&dir, reference).ok());
    ui.data_mut(|data| data.insert_temp(key, loaded.clone()));
    loaded
}

/// What the user sent, as a bubble on the right, its pictures above the words. Returns whether
/// Edit was pressed.
fn user_message(ui: &mut Ui, text: &str, images: &[AttachmentRef], editable: bool) -> bool {
    let mut edit = false;
    ui.with_layout(Layout::top_down(Align::Max), |ui| {
        if !images.is_empty() {
            ui.horizontal_wrapped(|ui| {
                for reference in images {
                    match sent_image(ui, reference) {
                        Some(image) => {
                            attach::thumbnail(ui, &image, 96.0);
                        }
                        None => {
                            ui.label(kit::text(
                                tr!("Image not found"),
                                kit::size::CAPTION,
                                kit::REGULAR,
                                theme::text_tertiary(),
                            ));
                        }
                    }
                }
            });
        }
        if !text.trim().is_empty() {
            kit::user_bubble(ui, text);
        }
        if editable
            && icons::button(
                ui,
                Icon::Pencil,
                20.0,
                theme::text_tertiary(),
                tr!("Edit and send again"),
            )
            .clicked()
        {
            edit = true;
        }
    });
    edit
}

/// A reply the app closed on: what happened, and when it is the last turn a button to ask again.
/// Returns whether ask-again was pressed.
fn interrupted_row(ui: &mut Ui, can_retry: bool) -> bool {
    let mut again = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        icons::inline(ui, Icon::Xmark, 12.0, theme::text_tertiary());
        ui.add(
            egui::Label::new(kit::text(
                crate::model::copilot::session::INTERRUPTED,
                kit::size::SUBHEADLINE,
                kit::REGULAR,
                theme::text_secondary(),
            ))
            .wrap(),
        );
    });
    if can_retry {
        again =
            icons::button(ui, Icon::Repeat, 22.0, theme::text_tertiary(), "Ask again").clicked();
    }
    again
}

/// Copy and ask-again under the last reply. Returns whether ask-again was pressed.
fn reply_actions(ui: &mut Ui, id: Id, text: &str) -> bool {
    let copied_id = id.with("reply-copied");
    let copied: Option<Instant> = ui.data(|data| data.get_temp(copied_id));
    let just_copied = copied.is_some_and(|at| at.elapsed() < COPIED_FOR);
    let mut again = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let (icon, tip, color) = if just_copied {
            (Icon::Check, tr!("Copied"), kit::GREEN)
        } else {
            (Icon::CopyDoc, tr!("Copy reply"), theme::text_tertiary())
        };
        if icons::button(ui, icon, 22.0, color, tip).clicked() {
            ui.ctx().copy_text(text.to_owned());
            ui.data_mut(|data| data.insert_temp(copied_id, Instant::now()));
            ui.ctx().request_repaint_after(COPIED_FOR);
        }
        if icons::button(
            ui,
            Icon::Repeat,
            22.0,
            theme::text_tertiary(),
            tr!("Ask again"),
        )
        .clicked()
        {
            again = true;
        }
    });
    again
}
/// The header over the latest exchange's work ("Worked for 12s · Sonnet 5.5") and, open, its trail.
/// Open while it runs and after a failure, closed once it went well; a click changes that.
fn working(ui: &mut Ui, ai: &Assistant, id: Id, running: bool) {
    let Some(work) = &ai.work else {
        return;
    };
    if !running && ai.steps.is_empty() {
        return;
    }
    let open = kit::working_header(
        ui,
        id,
        running,
        work.worked_ms(now_ms()),
        work.model.as_deref(),
        running || !work.ok,
    );
    if open {
        egui::Frame::new()
            .inner_margin(Margin {
                left: kit::CHAT_TRACE_INDENT,
                ..Margin::ZERO
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                steps_view(ui, id, &ai.steps, running);
            });
    }
}

/// The questions the model is waiting on, each a card whose answer goes back to the run.
fn open_questions(ui: &mut Ui, ai: &Assistant, actions: &mut Vec<PanelAction>) {
    for entry in &ai.steps {
        let Entry::Ask {
            request_id,
            questions,
            reply: None,
        } = entry
        else {
            continue;
        };
        let part_id = Id::unique(("ai-ask", request_id)).value();
        if let Some(reply) = kit::ask_card(ui, "ai", part_id, questions) {
            actions.push(PanelAction::AnswerAsk(request_id.clone(), reply));
        }
    }
}

/// What the assistant did before it answered: the tools it called, each a line that opens to what
/// the model was told. `running` keeps a call that has not come back spinning.
fn steps_view(ui: &mut Ui, id: Id, steps: &[Entry], running: bool) {
    if steps.is_empty() {
        return;
    }
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 4.0;
        for (index, entry) in steps.iter().enumerate() {
            match entry {
                Entry::Said(text) => {
                    ui.add(
                        egui::Label::new(kit::text(
                            text.trim(),
                            kit::size::SUBHEADLINE,
                            kit::REGULAR,
                            theme::text_tertiary(),
                        ))
                        .selectable(true),
                    );
                }
                Entry::Reasoning(text) => kit::chat_note(ui, text, theme::text_tertiary()),
                // An open question is drawn under the header, where it cannot be missed.
                Entry::Ask { reply: None, .. } => {}
                Entry::Ask {
                    questions,
                    reply: Some(reply),
                    ..
                } => kit::ask_answered(ui, questions, reply),
                Entry::Tool(step) => tool_step(ui, id.with(("step", index)), step, running),
            }
        }
    });
}

fn tool_step(ui: &mut Ui, id: Id, step: &ToolStep, running: bool) {
    let open_id = id.with("open");
    let open: bool = ui.data(|data| data.get_temp(open_id)).unwrap_or(false);
    let pending = step.outcome.is_none();
    let line = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            match &step.outcome {
                None if running => {
                    ui.add(LoadingIndicator::new().size(12.0));
                }
                None => {
                    icons::inline(ui, Icon::Xmark, 12.0, theme::text_tertiary());
                }
                Some(outcome) if outcome.ok => {
                    icons::inline(ui, Icon::Check, 12.0, kit::GREEN);
                }
                Some(_) => {
                    icons::inline(ui, Icon::Xmark, 12.0, kit::RED);
                }
            }
            let text = match &step.outcome {
                Some(outcome) => outcome.summary.as_str(),
                None => step.label.as_str(),
            };
            ui.add(
                egui::Label::new(kit::text(
                    text,
                    kit::size::SUBHEADLINE,
                    kit::REGULAR,
                    theme::text_secondary(),
                ))
                .truncate()
                .sense(Sense::click()),
            )
        })
        .inner;
    if !pending
        && line
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
    {
        ui.data_mut(|data| data.insert_temp(open_id, !open));
    }
    if open && let Some(outcome) = &step.outcome {
        kit::mono_block(ui, outcome.detail.trim_end(), theme::text_secondary());
    }
}

fn thinking(ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.add(LoadingIndicator::new().size(INDICATOR));
        ui.label(kit::text(
            tr!("Thinking…"),
            kit::size::BODY,
            kit::REGULAR,
            theme::text_secondary(),
        ));
    });
}

/// What shows while the earlier messages are being summarised.
fn summarising(ui: &mut Ui) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.add(LoadingIndicator::new().size(16.0));
        ui.label(kit::text(
            "Summarising earlier messages…",
            kit::size::SUBHEADLINE,
            kit::REGULAR,
            theme::text_secondary(),
        ));
    });
}

/// A reply. An Ask reply is shown whole, code blocks and all. An Edit reply's script is not shown
/// in the transcript (the proposal below it is where it is read), only a line saying it was written.
fn assistant_message(ui: &mut Ui, id: Id, text: &str, mode: Mode, done: bool) {
    if text.trim().is_empty() {
        thinking(ui);
        return;
    }
    if mode != Mode::Edit {
        markdown_view::show(ui, id, &markdown_view::parse(text));
        return;
    }
    let reply = prompt::split_reply(text);
    if reply.prose.is_empty() && reply.script.is_none() {
        thinking(ui);
        return;
    }
    if !reply.prose.is_empty() {
        markdown_view::show(ui, id, &markdown_view::parse(&reply.prose));
    }
    if let Some(script) = &reply.script {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if reply.complete || done {
                icons::inline(ui, Icon::Code, 12.0, theme::text_secondary());
                let lines = script.lines().count();
                ui.label(kit::text(
                    tr_n!(
                        lines,
                        "Wrote a script · {count} line",
                        "Wrote a script · {count} lines"
                    ),
                    kit::size::SUBHEADLINE,
                    kit::REGULAR,
                    theme::text_secondary(),
                ));
            } else {
                ui.add(LoadingIndicator::new().size(INDICATOR));
                ui.label(kit::text(
                    tr_n!(
                        script.lines().count(),
                        "Writing the script… {count} line so far",
                        "Writing the script… {count} lines so far"
                    ),
                    kit::size::SUBHEADLINE,
                    kit::REGULAR,
                    theme::text_secondary(),
                ));
            }
        });
    }
}

fn implement_button(ui: &mut Ui) -> bool {
    ui.add_space(2.0);
    kit::push_button(ui, Some(Icon::PlayFill), tr!("Implement this plan"), true)
        .on_hover_text(tr!("Switches to Edit mode and asks for these changes."))
        .clicked()
}

/// A message about the last request: an error (with Try again) or a note. Dismissable.
fn notice_banner(ui: &mut Ui, notice: &Notice, can_retry: bool, actions: &mut Vec<PanelAction>) {
    if notice.error {
        let report = notice.error_report();
        let mut card = ErrorNotice::new("panel", &report).dismissable();
        if can_retry {
            card = card.retry(tr!("Try again"));
        }
        match error_notice::show(ui, &card) {
            Some(ErrorEvent::Retry) => actions.push(PanelAction::Send),
            Some(ErrorEvent::Dismiss) => actions.push(PanelAction::DismissNotice),
            None => {}
        }
        if notice.needs_setup && kit::push_button(ui, None, "Open AI settings", true).clicked() {
            actions.push(PanelAction::OpenSettings);
        }
        return;
    }
    let tint = theme::text_secondary();
    egui::Frame::new()
        .fill(theme::with_alpha(tint, 0.1))
        .corner_radius(10.0)
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                icons::inline(ui, Icon::InfoCircle, 13.0, tint);
                ui.vertical(|ui| {
                    ui.set_max_width((ui.available_width() - 30.0).max(40.0));
                    ui.add(
                        egui::Label::new(kit::text(
                            &notice.text,
                            kit::size::SUBHEADLINE + 0.5,
                            kit::REGULAR,
                            theme::text_primary(),
                        ))
                        .selectable(true),
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
                    if icons::button(
                        ui,
                        Icon::Xmark,
                        18.0,
                        theme::text_tertiary(),
                        tr!("Dismiss"),
                    )
                    .clicked()
                    {
                        actions.push(PanelAction::DismissNotice);
                    }
                });
            });
        });
}
/// What the user does with a plan: the plan itself is the reply above it.
fn plan_card(ui: &mut Ui, plan: &Plan, actions: &mut Vec<PanelAction>) {
    egui::Frame::new()
        .fill(theme::with_alpha(theme::text_primary(), 0.04))
        .stroke(egui::Stroke::new(1.0, kit::hairline()))
        .corner_radius(10.0)
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.label(kit::text(
                    tr!("Plan ready"),
                    kit::size::BODY,
                    kit::SEMIBOLD,
                    theme::text_primary(),
                ));
                let steps = plan.steps.len();
                ui.label(kit::text(
                    tr_n!(steps, "{count} step", "{count} steps"),
                    kit::size::SUBHEADLINE,
                    kit::REGULAR,
                    theme::text_secondary(),
                ));
            });
            ui.add(
                egui::Label::new(kit::text(
                    tr!(
                        "Nothing has been changed. Approving switches to Edit and makes these changes as a proposal you review."
                    ),
                    kit::size::SUBHEADLINE,
                    kit::REGULAR,
                    theme::text_secondary(),
                ))
                .wrap(),
            );
            ui.add_space(2.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                if kit::sheet_button(ui, tr!("Approve and implement"), true, true).clicked() {
                    actions.push(PanelAction::ApprovePlan);
                }
                if kit::sheet_button(ui, tr!("Revise"), false, true)
                    .on_hover_text(tr!("Tell the assistant what to change in the plan"))
                    .clicked()
                {
                    actions.push(PanelAction::RevisePlan);
                }
                if kit::sheet_button(ui, tr!("Discard"), false, true).clicked() {
                    actions.push(PanelAction::DiscardPlan);
                }
            });
        });
}

fn proposal_card(ui: &mut Ui, proposal: &Proposal, actions: &mut Vec<PanelAction>) {
    let hunks = proposal.changes.hunks();
    let added = proposal.changes.lines_added();
    let removed = proposal.changes.lines_removed();
    egui::Frame::new()
        .fill(theme::with_alpha(theme::text_primary(), 0.04))
        .stroke(egui::Stroke::new(1.0, kit::hairline()))
        .corner_radius(10.0)
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.label(kit::text(
                    tr!("Proposed change"),
                    kit::size::BODY,
                    kit::SEMIBOLD,
                    theme::text_primary(),
                ));
                let (text, color) = compile_summary(proposal);
                ui.label(kit::text(text, kit::size::SUBHEADLINE, kit::MEDIUM, color));
            });
            if let Some(note) = &proposal.note {
                ui.label(kit::text(
                    note,
                    kit::size::SUBHEADLINE,
                    kit::MEDIUM,
                    kit::ORANGE,
                ));
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.label(kit::text(
                    tr_n!(hunks.len(), "{count} change", "{count} changes"),
                    kit::size::SUBHEADLINE,
                    kit::REGULAR,
                    theme::text_secondary(),
                ));
                ui.label(kit::text(
                    format!("+{added}"),
                    kit::size::SUBHEADLINE,
                    kit::MEDIUM,
                    kit::GREEN,
                ));
                ui.label(kit::text(
                    format!("−{removed}"),
                    kit::size::SUBHEADLINE,
                    kit::MEDIUM,
                    kit::RED,
                ));
            });
            // A glance at what changes; the sheet is where it is read.
            for hunk in hunks.iter().take(3) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let color = match hunk.kind {
                        crate::pine_studio::editor::diff::ChangeKind::Added => {
                            theme::editor_diff_added()
                        }
                        crate::pine_studio::editor::diff::ChangeKind::Deleted => {
                            theme::editor_diff_deleted()
                        }
                        crate::pine_studio::editor::diff::ChangeKind::Modified => {
                            theme::editor_diff_modified()
                        }
                    };
                    let (dot, _) = ui.allocate_exact_size(vec2(8.0, 14.0), Sense::hover());
                    ui.painter().circle_filled(dot.center(), 3.0, color);
                    ui.label(kit::text(
                        diff_view::title(hunk),
                        kit::size::SUBHEADLINE,
                        kit::REGULAR,
                        theme::text_secondary(),
                    ));
                });
            }
            if hunks.len() > 3 {
                ui.label(kit::text(
                    tr!("and {count} more", count = hunks.len() - 3),
                    kit::size::SUBHEADLINE,
                    kit::REGULAR,
                    theme::text_tertiary(),
                ));
            }
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                if kit::sheet_button(ui, tr!("Review changes"), true, true).clicked() {
                    actions.push(PanelAction::Review);
                }
                let label = if proposal.errors > 0 {
                    tr!("Apply anyway")
                } else {
                    tr!("Apply all")
                };
                if kit::sheet_button(ui, label, false, true)
                    .on_hover_text(tr!("Applies every change as one undo step"))
                    .clicked()
                {
                    actions.push(PanelAction::Accept);
                }
                if kit::sheet_button(ui, tr!("Discard"), false, true).clicked() {
                    actions.push(PanelAction::Discard);
                }
            });
        });
}

fn compile_summary(proposal: &Proposal) -> (String, Color32) {
    if proposal.errors > 0 {
        (
            tr_n!(
                proposal.errors,
                "{count} compile error",
                "{count} compile errors"
            ),
            kit::RED,
        )
    } else if proposal.warnings > 0 {
        (
            tr_n!(
                proposal.warnings,
                "Compiles · {count} warning",
                "Compiles · {count} warnings"
            ),
            Color32::from_rgb(255, 159, 10),
        )
    } else {
        (tr!("Compiles").to_owned(), kit::GREEN)
    }
}

fn composer(ui: &mut Ui, ai: &mut Assistant, setup: &Setup, actions: &mut Vec<PanelAction>) {
    let id = Id::unique("ai-input");
    let commands = commands(setup.backend);
    // The pop-up's keys are taken before the text box can see them.
    let mut slash = kit::slash_keys(ui, &mut ai.input, id, commands);
    // While a reply runs the message is queued; with an empty box, Send goes on with a queue that
    // was left waiting after a Stop or an error.
    let sendable = setup.problem.is_none()
        && !ai.tray.busy()
        && (!ai.input.trim().is_empty()
            || !ai.tray.is_empty()
            || (!ai.is_busy() && ai.queue_held && !ai.queue.is_empty()));
    // Enter sends; Shift+Enter adds a line. With the pop-up open and a half-typed command, Enter
    // completes the highlighted one instead.
    if kit::take_send_key(ui, id) {
        match &slash {
            Some(open) if !is_exact_command(commands, &ai.input) => {
                kit::slash_complete(ui.ctx(), &mut ai.input, id, &open.matches[open.selected]);
                slash = None;
            }
            _ if sendable => actions.push(PanelAction::Send),
            _ => {}
        }
    }
    let focused = ui.memory(|m| m.has_focus(id));
    let frame = egui::Frame::new()
        .fill(theme::with_alpha(theme::editor_background(), 0.7))
        .corner_radius(12.0)
        .stroke(egui::Stroke::new(
            1.0,
            if focused {
                theme::with_alpha(theme::text_secondary(), 0.7)
            } else {
                kit::primary(0.15)
            },
        ))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ai.tray.chips(ui);
            egui::ScrollArea::vertical()
                .id_salt("ai-input-scroll")
                .max_height(44.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    let response = ui.add(
                        egui::TextEdit::multiline(&mut ai.input)
                            .id(id)
                            .frame(egui::Frame::NONE)
                            .font(FontId::proportional(kit::size::BODY))
                            .text_color(theme::text_primary())
                            .hint_text(kit::text(
                                match ai.mode {
                                    Mode::Ask => tr!("Ask a question about the script"),
                                    Mode::Plan => tr!("What should be planned?"),
                                    Mode::Edit => tr!("Describe a change"),
                                },
                                kit::size::BODY,
                                kit::REGULAR,
                                theme::text_tertiary(),
                            ))
                            .desired_rows(2)
                            .desired_width(f32::INFINITY),
                    );
                    if ai.focus_input {
                        ai.focus_input = false;
                        response.request_focus();
                    }
                });
            ui.add_space(6.0);
            // The send button first, at the right end; the mode switch and the chip take what is
            // left of the row and are cut there, so a longer translation never draws over it.
            let row = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 28.0));
            let mut right = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(row)
                    .layout(Layout::right_to_left(Align::Center)),
            );
            {
                let ui = &mut right;
                    if ui
                        .add_enabled_ui(sendable, |ui| {
                            // Gray, like Stop and Discard; the dimming says there is nothing to send.
                            kit::sheet_button(ui, tr!("Send"), false, true)
                                .on_hover_text(if ai.is_busy() {
                                    "Enter: queue it"
                                } else {
                                    "Enter"
                                })
                                .clicked()
                        })
                        .inner
                    {
                        actions.push(PanelAction::Send);
                    }
                    if ai.is_busy()
                        && kit::sheet_button(ui, tr_c!("stop button", "Stop"), false, true).clicked()
                    {
                        actions.push(PanelAction::Stop);
                    }
                    // Left of Send: attach a picture.
                    ai.tray.button(ui, true);
            }
            let mut left_rect = row;
            left_rect.max.x = (right.min_rect().left() - 8.0).max(row.min.x);
            let mut left = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(left_rect)
                    .layout(Layout::left_to_right(Align::Center)),
            );
            left.set_clip_rect(left_rect.intersect(ui.clip_rect()));
            {
                let ui = &mut left;
                // The mode cannot change while a request runs or a change waits for an answer.
                let locked = ai.is_busy() || ai.proposal.is_some() || ai.plan.is_some();
                let mut mode = ai.mode;
                ui.add_enabled_ui(!locked, |ui| {
                    kit::segmented(
                        ui,
                        Id::unique("ai-mode"),
                        &[
                            (Mode::Ask, Mode::Ask.title()),
                            (Mode::Plan, Mode::Plan.title()),
                            (Mode::Edit, Mode::Edit.title()),
                        ],
                        &mut mode,
                    );
                })
                .response
                .on_disabled_hover_text(if ai.plan.is_some() {
                    tr!("Approve, revise or discard the plan first.")
                } else {
                    tr!("Answer or discard the proposed change first.")
                });
                if mode != ai.mode {
                    actions.push(PanelAction::SetMode(mode));
                }
                // Only Edit proposes changes, so only Edit has something to apply by itself. One chip
                // that names the current choice and flips it: a two-part switch beside the mode
                // switch and Send does not fit the narrow panel.
                if ai.mode == Mode::Edit {
                    let auto = ai.prefs.auto_apply;
                    let chip = ui
                        .add_enabled_ui(!ai.is_busy(), |ui| {
                            kit::value_chip(ui, if auto { tr!("Auto") } else { tr!("Manual") }, auto)
                        })
                        .inner
                        .on_hover_text(if auto {
                            tr!(
                                "Auto: a change that compiles is applied when the assistant finishes, as one undo step. Click to review each change yourself."
                            )
                        } else {
                            tr!(
                                "Manual: you review and apply each change. Click to apply changes that compile automatically."
                            )
                        })
                        .on_disabled_hover_text(tr!("Wait for the assistant to finish."));
                    if chip.clicked() {
                        actions.push(PanelAction::SetAuto(!auto));
                    }
                }
            }
            ui.allocate_rect(row, Sense::hover());
        });
    if slash.is_some() {
        kit::slash_lock(ui, id);
    }
    if let Some(open) = slash
        && let Some(picked) = kit::slash_popup(ui, id, frame.response.rect, &open)
    {
        kit::slash_complete(ui.ctx(), &mut ai.input, id, &open.matches[picked]);
    }
    ui.add_space(4.0);
    ui.add(
        egui::Label::new(kit::text(
            // What leaves this Mac comes first: a narrow panel cuts the end of the line.
            match ai.mode {
                Mode::Ask => tr!(
                    "Sent to {provider}  ·  Ask never edits  ·  {context}",
                    provider = setup.destination(),
                    context = setup.context
                ),
                Mode::Plan => tr!(
                    "Sent to {provider}  ·  Plan never edits  ·  {context}",
                    provider = setup.destination(),
                    context = setup.context
                ),
                Mode::Edit if ai.prefs.auto_apply => tr!(
                    "Sent to {provider}  ·  Auto-applies clean changes  ·  {context}",
                    provider = setup.destination(),
                    context = setup.context
                ),
                Mode::Edit => tr!(
                    "Sent to {provider}  ·  {context}",
                    provider = setup.destination(),
                    context = setup.context
                ),
            },
            kit::size::CAPTION + 0.5,
            kit::REGULAR,
            theme::text_tertiary(),
        ))
        .truncate(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pine_studio::ai::Queued;
    use crate::ui::render_tests::Screen;

    fn setup(backend: PineBackend) -> Setup {
        Setup {
            provider: "Anthropic".to_owned(),
            model: "m".to_owned(),
            backend,
            claude_models: Vec::new(),
            claude_model: String::new(),
            problem: None,
            effort: None,
            effort_applies: false,
            context: String::new(),
            providers: Vec::new(),
            current: ProviderKind::Anthropic,
        }
    }

    fn screen_with(
        ai: &mut Assistant,
        setup: &Setup,
        screen: &mut Screen,
        events: Vec<egui::Event>,
    ) -> Vec<PanelAction> {
        let mut actions = Vec::new();
        screen.run(events, |ui| {
            actions = show(ui, ai, setup, "Script");
        });
        actions
    }

    fn key(key: egui::Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    /// A panel with a box holding `text`, focused, after a few frames.
    fn typed(text: &str) -> (Screen, Assistant, Setup) {
        let mut screen = Screen::new(vec2(420.0, 600.0));
        let mut ai = Assistant {
            input: text.to_owned(),
            ..Assistant::default()
        };
        let setup = setup(PineBackend::Api);
        screen_with(&mut ai, &setup, &mut screen, Vec::new());
        screen
            .ctx
            .memory_mut(|memory| memory.request_focus(Id::unique("ai-input")));
        screen_with(&mut ai, &setup, &mut screen, Vec::new());
        (screen, ai, setup)
    }

    #[test]
    fn the_pop_up_lists_only_the_commands_the_backend_can_run() {
        let names = |backend| -> Vec<&'static str> {
            commands(backend)
                .iter()
                .map(|command| command.name)
                .collect()
        };
        assert_eq!(names(PineBackend::Api), ["/new"]);
        assert_eq!(names(PineBackend::ClaudeCode), ["/compact", "/new"]);
    }

    #[test]
    fn tab_completes_a_half_typed_command_and_enter_then_sends_it() {
        let (mut screen, mut ai, setup) = typed("/n");
        let actions = screen_with(&mut ai, &setup, &mut screen, vec![key(egui::Key::Tab)]);
        assert!(actions.is_empty());
        assert_eq!(ai.input, "/new ");
        let actions = screen_with(&mut ai, &setup, &mut screen, vec![key(egui::Key::Enter)]);
        assert_eq!(actions, vec![PanelAction::Send]);
    }

    #[test]
    fn enter_completes_a_half_typed_command_instead_of_sending_it() {
        let (mut screen, mut ai, setup) = typed("/n");
        let actions = screen_with(&mut ai, &setup, &mut screen, vec![key(egui::Key::Enter)]);
        assert!(actions.is_empty(), "completing sends nothing");
        assert_eq!(ai.input, "/new ");
    }

    #[test]
    fn escape_closes_the_pop_up_for_that_text_so_enter_sends_it() {
        let (mut screen, mut ai, setup) = typed("/n");
        screen_with(&mut ai, &setup, &mut screen, vec![key(egui::Key::Escape)]);
        let actions = screen_with(&mut ai, &setup, &mut screen, vec![key(egui::Key::Enter)]);
        assert_eq!(actions, vec![PanelAction::Send]);
        assert_eq!(ai.input, "/n");
    }

    #[test]
    fn a_held_queue_draws_in_a_narrow_panel() {
        let mut screen = Screen::new(vec2(420.0, 600.0));
        let mut ai = Assistant {
            queue: vec![
                Queued {
                    text: "and a plot".to_owned(),
                    images: Vec::new(),
                    mode: Mode::Edit,
                },
                Queued {
                    text: "then an alert for the cross, with a long enough text to wrap onto a second line"
                        .to_owned(),
                    images: Vec::new(),
                    mode: Mode::Ask,
                },
            ],
            queue_held: true,
            ..Assistant::default()
        };
        let setup = setup(PineBackend::Api);
        for _ in 0..3 {
            screen_with(&mut ai, &setup, &mut screen, Vec::new());
        }
    }

    /// A panel whose request waits on one question, with the options RSI and MACD.
    fn asking() -> (Assistant, Setup) {
        use crate::model::copilot::Question;
        use crate::model::copilot::question::QuestionOption;
        let (_tx, rx) = std::sync::mpsc::channel();
        let option = |label: &str| QuestionOption {
            label: label.to_owned(),
            description: String::new(),
        };
        let mut ai = Assistant {
            run: Some(super::super::Run {
                rx,
                cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
                base: String::new(),
                typed: "pick one".to_owned(),
                images: Vec::new(),
                mode: Mode::Ask,
                draft: None,
                auto: false,
                cli_model: None,
                cli_exe: None,
            }),
            work: Some(crate::pine_studio::ai::Work {
                started_ms: now_ms(),
                ended_ms: None,
                model: None,
                ok: true,
            }),
            ..Assistant::default()
        };
        ai.steps.push(Entry::Ask {
            request_id: "q1".to_owned(),
            questions: vec![Question {
                question: "Which indicator?".to_owned(),
                header: "Indicator".to_owned(),
                options: vec![option("RSI"), option("MACD")],
                multi_select: false,
            }],
            reply: None,
        });
        (ai, setup(PineBackend::ClaudeCode))
    }

    #[test]
    fn an_open_question_draws_at_the_small_size_and_clicking_an_option_answers_it() {
        let (mut ai, setup) = asking();
        let mut screen = Screen::new(vec2(320.0, 480.0));
        for _ in 0..3 {
            screen_with(&mut ai, &setup, &mut screen, Vec::new());
        }
        let part_id = Id::unique(("ai-ask", "q1")).value();
        let rect = screen
            .ctx
            .data(|data| data.get_temp::<egui::Rect>(kit::ask_rect_id("ai", part_id, "RSI")))
            .expect("the card is drawn");
        let pos = rect.center();
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let mut actions = screen_with(
            &mut ai,
            &setup,
            &mut screen,
            vec![egui::Event::PointerMoved(pos)],
        );
        for events in [vec![button(true)], vec![button(false)], Vec::new()] {
            actions.extend(screen_with(&mut ai, &setup, &mut screen, events));
        }
        let answer = Reply::Answered(vec![crate::model::copilot::question::Answer {
            question: "Which indicator?".to_owned(),
            value: "RSI".to_owned(),
        }]);
        assert!(
            actions.contains(&PanelAction::AnswerAsk("q1".to_owned(), answer)),
            "{actions:?}"
        );
    }

    #[test]
    fn the_line_under_the_composer_says_who_gets_the_script() {
        assert_eq!(setup(PineBackend::Api).destination(), "Anthropic");
        assert_eq!(
            setup(PineBackend::ClaudeCode).destination(),
            "Claude Code (your subscription)"
        );
    }
}
