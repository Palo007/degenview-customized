//! The chart co-pilot's pane: a docked column with a conversation, a notice when something is
//! wrong, and a composer. View code only: it reads what it is given and returns [Action]s, and the
//! workspace acts on them after the frame.

pub use crate::mcp::session::Choice;
use crate::model::copilot::{
    DEFAULT_TITLE, Effort, ModelOption, Pick, Reply, SessionSummary, Transcript,
};
use crate::service::llm::LlmError;
use crate::service::llm::report::ErrorReport;
use crate::ui::icons::Icon;
use crate::ui::{icons, kit, theme};
use eframe::egui::{self, Align, Layout, Sense, Ui, vec2};

mod ask;
mod composer;
mod pine_cards;
#[cfg(test)]
mod tests;
mod transcript;
pub use transcript::tool_label;
mod usage;

/// The narrowest, widest and first width of the pane.
pub const MIN_WIDTH: f32 = 320.0;
pub const MAX_WIDTH: f32 = 800.0;
pub const DEFAULT_WIDTH: f32 = 400.0;

const HEADER_HEIGHT: f32 = 38.0;
const COMPOSER_HEIGHT: f32 = 132.0;

/// Something the pane has to tell the user instead of a reply.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Notice {
    /// No AI model is set up yet: nothing was sent.
    NoModel(String),
    /// The request failed.
    Failed(ErrorReport),
    /// Claude Code is not installed or not signed in: the card in Settings fixes both.
    SetUp(ErrorReport),
    /// The summary of a compaction could not be written; the conversation is unchanged.
    CompactFailed(ErrorReport),
    /// Something to say that is not a failure: an unknown command, nothing to compact.
    Info(String),
}

impl Notice {
    /// What an error means for the pane, decided by its variant: settings that are incomplete
    /// send the user to Settings, anything else is a failed request.
    pub fn from_error(error: &LlmError) -> Self {
        match error {
            LlmError::Config(message) => Self::NoModel(message.clone()),
            LlmError::NotInstalled | LlmError::SignedOut => Self::SetUp(error.report()),
            other => Self::Failed(other.report()),
        }
    }
}

/// A question the chart tools raised, put to the user inside the pane.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Approval {
    pub id: u64,
    /// "Draw on a chart".
    pub action: String,
    /// What it applies to: "16 drawings on BTC/USDT".
    pub target: String,
    pub note: Option<String>,
    /// Whole seconds left to answer.
    pub seconds_left: u64,
    /// "Allow for this chat" is offered.
    pub reusable: bool,
}

/// What the composer's model and effort buttons show.
pub struct Picker<'a> {
    /// The models the CLI offers, once a check has listed them; empty until then.
    pub models: &'a [ModelOption],
    /// What this chat was given; none leaves the default.
    pub pick: &'a Pick,
    /// The model of Settings, which a chat with no pick uses.
    pub default_model: &'a str,
    /// Whether the chosen model takes an effort; the button is hidden when it does not.
    pub effort_supported: bool,
}

/// What the pane shows.
pub struct View<'a> {
    pub transcript: &'a Transcript,
    /// The saved conversations, newest first.
    pub sessions: &'a [SessionSummary],
    /// The saved conversation that is open; none for a draft.
    pub current: Option<&'a SessionSummary>,
    /// A request is in flight, even if its first event has not arrived.
    pub running: bool,
    /// What is queued to be sent when the current work ends, oldest first.
    pub queue: &'a [String],
    /// A compaction is writing its summary (which also counts as `running`).
    pub compacting: bool,
    pub notice: Option<&'a Notice>,
    /// A tool call that waits for the user's answer.
    pub approval: Option<&'a Approval>,
    pub picker: Picker<'a>,
    pub now_ms: i64,
    /// The latest run of the open chat has a log file whose path can be copied.
    pub has_run_log: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Action {
    Send(String),
    Stop,
    /// Ask this chat's next replies of that model (the CLI's name for it).
    SetModel(String),
    /// Ask for that effort; none goes back to the CLI's default.
    SetEffort(Option<Effort>),
    /// Remove the queued message at this index.
    Unqueue(usize),
    NewChat,
    /// Open a saved conversation.
    OpenSession(String),
    /// Give the open conversation a name of the person's choosing.
    RenameSession(String),
    /// Delete the open conversation.
    DeleteSession,
    /// Ask the last question again after a failure.
    Retry,
    DismissNotice,
    OpenAiSettings,
    /// The answer to the open question (`Approval::id`).
    Answer(u64, Choice),
    /// What the user said to the questions the model asked (its request id).
    AnswerAsk(String, Reply),
    /// Copy the path of the log of the open chat's latest run.
    CopyRunLogPath,
}

/// Draws the pane into the space `ui` has.
pub fn show(ui: &mut Ui, draft: &mut String, view: &View<'_>) -> Vec<Action> {
    let mut actions = Vec::new();
    let full = ui.available_rect_before_wrap();
    ui.allocate_rect(full, Sense::hover());
    ui.painter().rect_filled(full, 0.0, theme::background());
    let header = egui::Rect::from_min_size(full.min, vec2(full.width(), HEADER_HEIGHT));
    let input_top = (full.bottom() - COMPOSER_HEIGHT).max(header.bottom());
    let input = egui::Rect::from_min_max(egui::pos2(full.left(), input_top), full.right_bottom());

    header_bar(
        &mut ui.new_child(egui::UiBuilder::new().max_rect(header)),
        view,
        &mut actions,
    );
    ui.painter().hline(
        full.x_range(),
        header.bottom(),
        egui::Stroke::new(1.0, kit::hairline()),
    );

    // The usage-limit banner and the usage row sit between the header and the conversation.
    let strip_area =
        egui::Rect::from_min_max(header.left_bottom(), egui::pos2(full.right(), input_top));
    let mut strip_ui = ui.new_child(egui::UiBuilder::new().max_rect(strip_area));
    strip_ui.spacing_mut().item_spacing.y = 0.0;
    usage::show(&mut strip_ui, view, &mut actions);
    let body = egui::Rect::from_min_max(
        egui::pos2(
            full.left(),
            strip_ui
                .min_rect()
                .bottom()
                .max(header.bottom())
                .min(input_top),
        ),
        egui::pos2(full.right(), input_top),
    );

    let mut body_ui = ui.new_child(egui::UiBuilder::new().max_rect(body.shrink2(vec2(12.0, 0.0))));
    body_ui.set_clip_rect(body.intersect(ui.clip_rect()));
    if view.transcript.is_empty() && view.notice.is_none() && !view.running && view.queue.is_empty()
    {
        kit::empty_state(
            ui,
            body,
            Icon::Sparkles,
            "Ask the co-pilot",
            "A chat with your own AI model. It cannot see your chart or use tools yet.",
        );
    } else {
        transcript::show(&mut body_ui, view, &mut actions);
    }

    let mut input_ui =
        ui.new_child(egui::UiBuilder::new().max_rect(input.shrink2(vec2(12.0, 6.0))));
    composer::show(&mut input_ui, draft, view, &mut actions);
    actions
}

/// The longest title the header and the menu rows show before an ellipsis.
const SHOWN_TITLE: usize = 32;

fn shown(title: &str) -> String {
    if title.chars().count() <= SHOWN_TITLE {
        return title.to_owned();
    }
    let kept: String = title.chars().take(SHOWN_TITLE - 1).collect();
    format!("{}\u{2026}", kept.trim_end())
}

fn header_bar(ui: &mut Ui, view: &View<'_>, actions: &mut Vec<Action>) {
    let rename_id = view
        .current
        .map(|current| egui::Id::new(("copilot-rename", &current.id)));
    let edit_id = view
        .current
        .map(|current| egui::Id::new(("copilot-rename-edit", &current.id)));
    let renaming = rename_id.and_then(|id| ui.data(|data| data.get_temp::<String>(id)));
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        ui.add_space(12.0);
        if let (Some(mut text), Some(rename_id), Some(edit_id)) = (renaming, rename_id, edit_id) {
            let edit = ui.add(
                egui::TextEdit::singleline(&mut text)
                    .id(edit_id)
                    .desired_width((ui.available_width() - 12.0).max(80.0))
                    .char_limit(80)
                    .hint_text("Name this chat"),
            );
            if edit.lost_focus() {
                if ui.input(|input| input.key_pressed(egui::Key::Enter)) && !text.trim().is_empty()
                {
                    actions.push(Action::RenameSession(text));
                }
                ui.data_mut(|data| data.remove::<String>(rename_id));
            } else {
                ui.data_mut(|data| data.insert_temp(rename_id, text));
            }
            return;
        }
        let title = view.current.map_or("Co-pilot", |current| &current.title);
        ui.label(kit::text(
            shown(title),
            kit::size::HEADLINE,
            kit::SEMIBOLD,
            theme::text_primary(),
        ));
        let chats = icons::button(
            ui,
            Icon::ChevronDown,
            20.0,
            theme::text_secondary(),
            "Chats",
        );
        session_menu(ui, &chats, view, rename_id.zip(edit_id), actions);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(6.0);
            if !view.running
                && (!view.transcript.is_empty() || view.notice.is_some())
                && icons::button(ui, Icon::Plus, 24.0, theme::text_secondary(), "New chat")
                    .clicked()
            {
                actions.push(Action::NewChat);
            }
        });
    });
}

/// The pull-down under the title: a new chat, the saved ones, and what can be done to the open
/// one. While a request runs the rows are there but cannot be used, since switching would drop it.
fn session_menu(
    ui: &mut Ui,
    anchor: &egui::Response,
    view: &View<'_>,
    rename: Option<(egui::Id, egui::Id)>,
    actions: &mut Vec<Action>,
) {
    let titles: Vec<String> = view.sessions.iter().map(|s| shown(&s.title)).collect();
    let mut labels: Vec<&str> = vec!["New chat", "Rename", "Delete chat", "Copy run log path"];
    labels.extend(titles.iter().map(String::as_str));
    kit::fitted_menu(ui, anchor, egui::RectAlign::BOTTOM_START, &labels, |ui| {
        let idle = !view.running;
        if kit::menu_item(ui, Icon::Plus, "New chat", idle, false) {
            actions.push(Action::NewChat);
            ui.close();
        }
        if !view.sessions.is_empty() {
            kit::menu_separator(ui);
        }
        for (session, title) in view.sessions.iter().zip(&titles) {
            let open = view.current.is_some_and(|current| current.id == session.id);
            let row = kit::menu_row(
                ui,
                kit::MenuRow {
                    checked: open,
                    enabled: idle,
                    ..kit::MenuRow::new(title)
                },
            );
            if row.clicked() {
                if !open {
                    actions.push(Action::OpenSession(session.id.clone()));
                }
                ui.close();
            }
        }
        if let Some(current) = view.current {
            kit::menu_separator(ui);
            if kit::menu_item(ui, Icon::Pencil, "Rename", true, false) {
                if let Some((rename_id, edit_id)) = rename {
                    let start = if current.title == DEFAULT_TITLE {
                        String::new()
                    } else {
                        current.title.clone()
                    };
                    ui.data_mut(|data| data.insert_temp(rename_id, start));
                    ui.memory_mut(|memory| memory.request_focus(edit_id));
                }
                ui.close();
            }
            if view.has_run_log
                && kit::menu_item(ui, Icon::CopyDoc, "Copy run log path", true, false)
            {
                actions.push(Action::CopyRunLogPath);
                ui.close();
            }
            if kit::menu_item(ui, Icon::Trash, "Delete chat", idle, true) {
                actions.push(Action::DeleteSession);
                ui.close();
            }
        }
    });
}
