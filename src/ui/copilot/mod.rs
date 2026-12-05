//! The chart co-pilot's pane: a docked column with a conversation, a notice when something is
//! wrong, and a composer. View code only: it reads what it is given and returns [Action]s, and the
//! workspace acts on them after the frame.

pub use crate::mcp::session::Choice;
use crate::model::copilot::{Effort, ModelOption, Pick, Reply, SessionSummary, Transcript};
use crate::service::llm::LlmError;
use crate::service::llm::report::ErrorReport;
use crate::ui::icons::Icon;
use crate::ui::kit::Tray;
use crate::ui::{icons, kit, theme};
use eframe::egui::{self, Align, Layout, Sense, Ui, vec2};

mod composer;
mod pine_cards;
#[cfg(test)]
mod tests;
mod transcript;
pub use transcript::tool_label;

/// The narrowest, widest and first width of the pane.
pub const MIN_WIDTH: f32 = 320.0;
pub const MAX_WIDTH: f32 = 800.0;
pub const DEFAULT_WIDTH: f32 = 400.0;

const HEADER_HEIGHT: f32 = 38.0;
const COMPOSER_HEIGHT: f32 = 132.0;
/// What the box grows by while images wait in it.
const ATTACHED_HEIGHT: f32 = 44.0;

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
pub fn show(ui: &mut Ui, draft: &mut String, tray: &mut Tray, view: &View<'_>) -> Vec<Action> {
    let mut actions = Vec::new();
    let full = ui.available_rect_before_wrap();
    ui.allocate_rect(full, Sense::hover());
    ui.painter().rect_filled(full, 0.0, theme::background());
    let header = egui::Rect::from_min_size(full.min, vec2(full.width(), HEADER_HEIGHT));
    // The chips row, and the line of a refused image, make the box taller.
    let attached = if tray.is_empty() && tray.error.is_none() {
        0.0
    } else {
        ATTACHED_HEIGHT
    };
    let input_top = (full.bottom() - COMPOSER_HEIGHT - attached).max(header.bottom());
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
    kit::usage_strip(
        &mut strip_ui,
        "copilot",
        view.transcript.usage(),
        view.transcript.limit().as_ref(),
    );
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
    composer::show(&mut input_ui, draft, tray, full, view, &mut actions);
    actions
}

fn header_bar(ui: &mut Ui, view: &View<'_>, actions: &mut Vec<Action>) {
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        ui.add_space(12.0);
        let title = kit::chats_title(
            ui,
            &kit::ChatsMenu {
                prefix: "copilot",
                placeholder: "Co-pilot",
                chats: view.sessions,
                current: view.current,
                idle: !view.running,
                has_run_log: view.has_run_log,
            },
        );
        actions.extend(title.action.map(|action| match action {
            kit::ChatsAction::New => Action::NewChat,
            kit::ChatsAction::Open(id) => Action::OpenSession(id),
            kit::ChatsAction::Rename(title) => Action::RenameSession(title),
            kit::ChatsAction::Delete => Action::DeleteSession,
            kit::ChatsAction::CopyRunLogPath => Action::CopyRunLogPath,
        }));
        if title.renaming {
            return;
        }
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
