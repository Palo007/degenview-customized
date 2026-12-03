//! The Claude Code card on Settings > AI: whether the chart co-pilot's subscription backend is
//! installed and signed in, a sign-in that runs here, the model it uses and how full the plan's
//! limits are. The page only draws what the host found (see `host::claude_code`) and asks for
//! what the person clicked; it starts no process and reads no file.

use crate::service::llm::claude_code::check::{Health, Snapshot};
use crate::service::llm::claude_code::login::{LoginEnd, MAX_CODE};
use crate::service::llm::claude_code::models::ModelChoice;
use crate::service::llm::claude_code::usage::{Meter, Quota};
use crate::service::llm::prefs::AiPrefs;
use crate::ui::icons::{self, Icon};
use crate::ui::kit::loading::LoadingIndicator;
use crate::ui::kit::{Autosave, field};
use crate::ui::settings::brokers::gray_link;
use crate::ui::settings::window::card;
use crate::ui::{kit, theme};
use eframe::egui;

/// Where Claude Code is installed from.
pub const SETUP_URL: &str = "https://docs.claude.com/en/docs/claude-code/setup";

/// What the card asks the host to do.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ClaudeCodeAction {
    /// Look again: where it is, the sign-in, the models, the limits.
    CheckAgain,
    SignIn,
    /// The text the person pasted from the browser.
    SendCode(String),
    /// End the sign-in, or close what it said once it has ended.
    CancelSignIn,
}

/// A sign-in the host is running or has just seen end.
pub struct SignInView<'a> {
    /// What the CLI wrote, without escape codes.
    pub output: &'a str,
    pub end: Option<LoginEnd>,
}

pub struct ClaudeCodeView<'a> {
    /// What the last check found; none before the first one ends.
    pub snapshot: Option<&'a Snapshot>,
    pub checking: bool,
    pub sign_in: Option<SignInView<'a>>,
    pub now_ms: i64,
}

/// What the card itself holds between frames.
#[derive(Default)]
pub struct ClaudeCodeState {
    code: String,
}

/// The card. Edits to `draft` (the path and the model) are saved as they are made, by the page's
/// `autosave`.
pub fn show(
    ui: &mut egui::Ui,
    state: &mut ClaudeCodeState,
    view: &ClaudeCodeView,
    draft: &mut AiPrefs,
    autosave: &mut Autosave,
    actions: &mut Vec<ClaudeCodeAction>,
) {
    card(ui, |ui| {
        status_row(ui, view, actions);
        path_rows(ui, view, draft, autosave);
        if let Some(sign_in) = &view.sign_in {
            sign_in_panel(ui, state, sign_in, actions);
        }
        let Some(snapshot) = view.snapshot else {
            return;
        };
        if snapshot.exe.is_some() {
            model_row(ui, &snapshot.models, draft, autosave);
            web_row(ui, draft, autosave);
            helpers_row(ui, draft, autosave);
            logs_row(ui, draft, autosave);
        }
        if snapshot.health == Health::SignedIn {
            quota_rows(ui, snapshot, view.now_ms);
        }
    });
}

fn caption(ui: &mut egui::Ui, text: &str, color: egui::Color32) {
    ui.add(
        egui::Label::new(kit::text(
            text,
            kit::size::SUBHEADLINE + 1.0,
            kit::REGULAR,
            color,
        ))
        .wrap(),
    );
}

fn title(ui: &mut egui::Ui, text: &str) {
    ui.label(kit::text(
        text,
        kit::size::BODY,
        kit::SEMIBOLD,
        theme::text_primary(),
    ));
}

/// The state in words, with the Sign in and Check again buttons beside it.
fn status_row(ui: &mut egui::Ui, view: &ClaudeCodeView, actions: &mut Vec<ClaudeCodeAction>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        match view.snapshot {
            None => {
                ui.add(LoadingIndicator::new().size(14.0));
                title(ui, "Checking Claude Code");
            }
            Some(snapshot) => {
                let (icon, color, text) = match &snapshot.health {
                    Health::NotInstalled => {
                        (Icon::TriangleFill, kit::ORANGE, "Not installed".to_owned())
                    }
                    Health::SignedOut => (Icon::TriangleFill, kit::ORANGE, "Signed out".to_owned()),
                    Health::SignedIn => (
                        Icon::CheckCircleFill,
                        kit::GREEN,
                        match &snapshot.plan {
                            Some(plan) => format!("Signed in \u{b7} {plan}"),
                            None => "Signed in".to_owned(),
                        },
                    ),
                    Health::Error(_) => {
                        (Icon::TriangleFill, kit::RED, "Could not check".to_owned())
                    }
                };
                if view.checking {
                    ui.add(LoadingIndicator::new().size(14.0));
                } else {
                    icons::inline(ui, icon, 13.0, color);
                }
                title(ui, &text);
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if kit::sheet_button(ui, "Check again", false, !view.checking).clicked() {
                actions.push(ClaudeCodeAction::CheckAgain);
            }
            let can_sign_in = view.sign_in.is_none()
                && !view.checking
                && view.snapshot.is_some_and(|s| s.health == Health::SignedOut);
            if can_sign_in && kit::sheet_button(ui, "Sign in", true, true).clicked() {
                actions.push(ClaudeCodeAction::SignIn);
            }
        });
    });
    let Some(snapshot) = view.snapshot else {
        return;
    };
    match &snapshot.health {
        Health::NotInstalled => {
            caption(
                ui,
                "Claude Code is not on this computer. Install it, then check again.",
                theme::text_secondary(),
            );
            gray_link(ui, "How to install Claude Code", SETUP_URL);
        }
        Health::SignedOut => caption(
            ui,
            "Sign in with your Claude account to use the chart co-pilot.",
            theme::text_secondary(),
        ),
        Health::Error(reason) => caption(ui, reason, kit::RED),
        Health::SignedIn => {
            if let Some(problem) = &snapshot.probe_problem {
                caption(ui, problem, kit::RED);
            }
        }
    }
}

/// Where the CLI was found and the field that overrides it.
fn path_rows(
    ui: &mut egui::Ui,
    view: &ClaudeCodeView,
    draft: &mut AiPrefs,
    autosave: &mut Autosave,
) {
    if let Some(exe) = view.snapshot.and_then(|snapshot| snapshot.exe.as_ref()) {
        caption(
            ui,
            &format!("Found at {}", exe.display()),
            theme::text_secondary(),
        );
    }
    let mut path = draft.claude_code_path.clone().unwrap_or_default();
    let edit = ui
        .vertical(|ui| {
            field(
                ui,
                "claude-code-path",
                "Claude Code path",
                Some("Leave empty to find it automatically."),
                "Path to the claude program",
                &mut path,
                false,
            )
        })
        .inner;
    autosave.watch(&edit, false);
    draft.claude_code_path = (!path.is_empty()).then_some(path);
    // A path that does not exist is said by the check that ran with it, not by a file test here.
    if draft.claude_code_path.is_some()
        && let Some(Snapshot {
            exe: None,
            health: Health::Error(reason),
            ..
        }) = view.snapshot
    {
        crate::ui::settings::window::status_message(ui, reason, true);
    }
}

/// The sign-in that is running, or what it ended with.
fn sign_in_panel(
    ui: &mut egui::Ui,
    state: &mut ClaudeCodeState,
    sign_in: &SignInView,
    actions: &mut Vec<ClaudeCodeAction>,
) {
    ui.separator();
    match sign_in.end {
        None => {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.add(LoadingIndicator::new().size(14.0));
                title(ui, "Complete sign-in in your browser. Keep this open.");
            });
        }
        Some(end) => {
            let text = match end {
                LoginEnd::Exited(Some(code)) => format!("Sign-in exited with code {code}."),
                LoginEnd::Exited(None) => "Sign-in was stopped.".to_owned(),
                LoginEnd::TimedOut => "Sign-in took too long and was stopped.".to_owned(),
                LoginEnd::Cancelled => "Sign-in was cancelled.".to_owned(),
            };
            crate::ui::settings::window::status_message(ui, &text, true);
        }
    }
    if !sign_in.output.trim().is_empty() {
        output_box(ui, sign_in.output);
    }
    if sign_in.end.is_none() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let edit = ui
                .vertical(|ui| {
                    ui.set_max_width((ui.available_width() - 190.0).max(160.0));
                    field(
                        ui,
                        "claude-code-auth-code",
                        "Auth code",
                        Some("Only if the browser shows a code to paste."),
                        "Paste the code",
                        &mut state.code,
                        false,
                    )
                })
                .inner;
            // The field's own limit; the CLI never gets more than the service allows.
            state.code.truncate(MAX_CODE);
            let entered =
                edit.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            let ready = !state.code.trim().is_empty();
            ui.vertical(|ui| {
                ui.add_space(20.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if kit::sheet_button(ui, "Send", true, ready).clicked() || (entered && ready) {
                        actions.push(ClaudeCodeAction::SendCode(std::mem::take(&mut state.code)));
                    }
                    if kit::sheet_button(ui, "Cancel", false, true).clicked() {
                        state.code.clear();
                        actions.push(ClaudeCodeAction::CancelSignIn);
                    }
                });
            });
        });
    } else if kit::sheet_button(ui, "Close", false, true).clicked() {
        actions.push(ClaudeCodeAction::CancelSignIn);
    }
}

/// What the CLI printed, in a small scrolling box; a web address in it opens in the browser.
fn output_box(ui: &mut egui::Ui, output: &str) {
    egui::Frame::new()
        .fill(theme::quaternary(0.45))
        .corner_radius(8.0)
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 3.0;
            egui::ScrollArea::vertical()
                .id_salt("claude-code-sign-in-output")
                .max_height(150.0)
                .stick_to_bottom(true)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for line in output.lines().filter(|line| !line.trim().is_empty()) {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(0.0, 2.0);
                            for piece in pieces(line) {
                                match piece {
                                    Piece::Text(text) => {
                                        ui.label(kit::text(
                                            text,
                                            kit::size::CAPTION + 0.5,
                                            kit::REGULAR,
                                            theme::text_secondary(),
                                        ));
                                    }
                                    Piece::Url(url) => {
                                        link(ui, url);
                                    }
                                }
                            }
                        });
                    }
                });
        });
}

/// A gray underlined address that opens in the browser.
fn link(ui: &mut egui::Ui, url: &str) {
    let response = ui
        .add(
            egui::Label::new(
                kit::text(
                    url,
                    kit::size::CAPTION + 0.5,
                    kit::REGULAR,
                    theme::text_secondary(),
                )
                .underline(),
            )
            .sense(egui::Sense::click()),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Open in the browser");
    if response.clicked() {
        ui.ctx().open_url(egui::OpenUrl::new_tab(url));
    }
}

#[derive(Debug, Eq, PartialEq)]
enum Piece<'a> {
    Text(&'a str),
    Url(&'a str),
}

/// A line cut into text and `http(s)://` addresses; only those two schemes are links.
fn pieces(line: &str) -> Vec<Piece<'_>> {
    let mut out = Vec::new();
    let mut rest = line;
    while let Some(start) = ["https://", "http://"]
        .iter()
        .filter_map(|scheme| rest.find(scheme))
        .min()
    {
        if start > 0 {
            out.push(Piece::Text(&rest[..start]));
        }
        let end = rest[start..]
            .find(char::is_whitespace)
            .map_or(rest.len(), |at| start + at);
        out.push(Piece::Url(&rest[start..end]));
        rest = &rest[end..];
    }
    if !rest.is_empty() {
        out.push(Piece::Text(rest));
    }
    out
}

/// The model the co-pilot asks for, chosen from what the CLI offers.
fn model_row(
    ui: &mut egui::Ui,
    models: &[ModelChoice],
    draft: &mut AiPrefs,
    autosave: &mut Autosave,
) {
    let current = models
        .iter()
        .find(|model| model.value == draft.claude_code_model);
    let shown = current.map_or_else(
        || draft.claude_code_model.clone(),
        |model| model.name.clone(),
    );
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        title(ui, "Model");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let galley = kit::galley(
                ui,
                &shown,
                kit::size::BODY,
                kit::REGULAR,
                theme::text_primary(),
                260.0,
            );
            let (rect, response) = ui
                .allocate_exact_size(galley.size() + egui::vec2(34.0, 10.0), egui::Sense::click());
            let response = crate::ui::accessibility::label(response, "Claude Code model")
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            ui.painter().rect_filled(
                rect,
                7.0,
                theme::quaternary(if response.hovered() { 0.7 } else { 0.45 }),
            );
            ui.painter().galley(
                egui::pos2(rect.left() + 11.0, rect.center().y - galley.size().y / 2.0),
                galley,
                theme::text_primary(),
            );
            icons::paint(
                ui.painter(),
                egui::Rect::from_center_size(
                    egui::pos2(rect.right() - 12.0, rect.center().y),
                    egui::Vec2::splat(9.0),
                ),
                Icon::ChevronUpDown,
                theme::text_secondary(),
            );
            let labels: Vec<&str> = models.iter().map(|model| model.name.as_str()).collect();
            kit::fitted_menu(ui, &response, egui::RectAlign::BOTTOM_END, &labels, |ui| {
                for model in models {
                    let chosen = model.value == draft.claude_code_model;
                    let icon = if chosen { Icon::Check } else { Icon::Circle };
                    if kit::menu_item_marked(ui, icon, &model.name, chosen) {
                        draft.claude_code_model = model.value.clone();
                        autosave.touch();
                        ui.close();
                    }
                }
            });
        });
    });
    if let Some(model) = current.filter(|model| !model.description.is_empty()) {
        caption(ui, &model.description, theme::text_secondary());
    }
}

/// The switch that lets the co-pilot search the web and read public pages.
fn web_row(ui: &mut egui::Ui, draft: &mut AiPrefs, autosave: &mut Autosave) {
    ui.horizontal(|ui| {
        title(ui, "Let the co-pilot search the web");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if crate::ui::settings::card::switch(ui, &mut draft.copilot_web_tools) {
                autosave.touch();
            }
        });
    });
    caption(
        ui,
        "For news and sources. It searches and reads public pages only, never this computer or a private network, and never an address you have not seen in its tool rows.",
        theme::text_secondary(),
    );
}

/// The switch that lets the co-pilot hand bulk work to Haiku helper agents.
fn helpers_row(ui: &mut egui::Ui, draft: &mut AiPrefs, autosave: &mut Autosave) {
    ui.horizontal(|ui| {
        title(ui, "Use Haiku helpers for data and news");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if crate::ui::settings::card::switch(ui, &mut draft.copilot_helpers) {
                autosave.touch();
            }
        });
    });
    caption(
        ui,
        "The co-pilot hands reading many candles and searching the news to cheaper Haiku agents, which only read and never draw. Each shows in the chat with its model.",
        theme::text_secondary(),
    );
}

/// The switch that keeps a log of each run of the co-pilot or the Pine Studio assistant, and the
/// link to its folder.
fn logs_row(ui: &mut egui::Ui, draft: &mut AiPrefs, autosave: &mut Autosave) {
    ui.horizontal(|ui| {
        title(ui, "Keep Claude Code run logs");
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if crate::ui::settings::card::switch(ui, &mut draft.copilot_run_logs) {
                autosave.touch();
            }
        });
    });
    caption(
        ui,
        "One file per run of the co-pilot or the Pine Studio assistant, with every message between DegenView and Claude Code, for troubleshooting. They stay on this computer, never sync, and the newest 50 from the last 14 days are kept.",
        theme::text_secondary(),
    );
    if let Some(root) = crate::service::llm::claude_code::runlog::root() {
        let response = ui
            .add(
                egui::Label::new(
                    kit::text(
                        "Open log folder",
                        kit::size::BODY,
                        kit::REGULAR,
                        theme::text_secondary(),
                    )
                    .underline(),
                )
                .sense(egui::Sense::click()),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(root.display().to_string());
        if response.clicked() {
            let _ = std::fs::create_dir_all(&root);
            crate::platform::reveal_in_file_manager(&root);
        }
    }
}

/// The 5-hour and weekly meters, or why there are none.
fn quota_rows(ui: &mut egui::Ui, snapshot: &Snapshot, now_ms: i64) {
    title(ui, "Plan usage");
    match snapshot.usage.as_ref().map(|usage| &usage.quota) {
        Some(Quota::Meters { five_hour, weekly }) => {
            meter_row(ui, "5-hour", five_hour.as_ref(), now_ms);
            meter_row(ui, "Weekly", weekly.as_ref(), now_ms);
        }
        Some(Quota::NotApplicable) => caption(
            ui,
            "This account has no usage limits to show.",
            theme::text_secondary(),
        ),
        None => caption(
            ui,
            "Usage is not available right now.",
            theme::text_secondary(),
        ),
    }
}

fn meter_row(ui: &mut egui::Ui, name: &str, meter: Option<&Meter>, now_ms: i64) {
    ui.horizontal(|ui| {
        ui.label(kit::text(
            name,
            kit::size::BODY,
            kit::REGULAR,
            theme::text_primary(),
        ));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let text = match meter {
                Some(meter) => meter_text(meter, now_ms),
                None => "Not available".to_owned(),
            };
            ui.label(kit::text(
                text,
                kit::size::SUBHEADLINE + 1.0,
                kit::REGULAR,
                theme::text_secondary(),
            ));
        });
    });
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 6.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 3.0, theme::quaternary(0.6));
    if let Some(meter) = meter {
        let fill = egui::Rect::from_min_size(
            rect.min,
            egui::vec2(
                rect.width() * (meter.percent / 100.0).clamp(0.0, 1.0),
                rect.height(),
            ),
        );
        ui.painter()
            .rect_filled(fill, 3.0, meter_color(meter.percent));
    }
}

/// Gray while there is room, then the state colours: it is data, so it may carry colour.
fn meter_color(percent: f32) -> egui::Color32 {
    if percent >= 100.0 {
        kit::RED
    } else if percent >= 80.0 {
        kit::ORANGE
    } else {
        theme::text_secondary()
    }
}

fn meter_text(meter: &Meter, now_ms: i64) -> String {
    let percent = format!("{}%", meter.percent.round() as i64);
    match meter.resets_at_ms {
        Some(at) => format!("{percent} \u{b7} {}", resets_in(at, now_ms)),
        None => percent,
    }
}

/// "resets in 2 h 14 min": the two largest units that are not zero.
pub fn resets_in(resets_at_ms: i64, now_ms: i64) -> String {
    let minutes = (resets_at_ms - now_ms).div_euclid(60_000);
    if minutes <= 0 {
        return "resets now".to_owned();
    }
    let (days, hours, mins) = (minutes / 1_440, minutes % 1_440 / 60, minutes % 60);
    let text = match (days, hours) {
        (0, 0) => format!("{mins} min"),
        (0, hours) => format!("{hours} h {mins} min"),
        (days, hours) => format!("{days} d {hours} h"),
    };
    format!("resets in {text}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reset_is_told_in_its_two_largest_units() {
        let now = 1_000_000_000;
        let after = |minutes: i64| resets_in(now + minutes * 60_000, now);
        assert_eq!(after(9), "resets in 9 min");
        assert_eq!(after(134), "resets in 2 h 14 min");
        assert_eq!(after(3 * 1_440 + 4 * 60 + 5), "resets in 3 d 4 h");
        assert_eq!(after(0), "resets now");
        assert_eq!(after(-30), "resets now");
    }

    #[test]
    fn only_web_addresses_in_the_output_are_links() {
        assert_eq!(
            pieces("Open https://claude.ai/oauth?x=1 to sign in"),
            [
                Piece::Text("Open "),
                Piece::Url("https://claude.ai/oauth?x=1"),
                Piece::Text(" to sign in"),
            ]
        );
        assert_eq!(
            pieces("javascript:alert(1) file:///c/x"),
            [Piece::Text("javascript:alert(1) file:///c/x")]
        );
        assert_eq!(
            pieces("http://a.test https://b.test"),
            [
                Piece::Url("http://a.test"),
                Piece::Text(" "),
                Piece::Url("https://b.test")
            ]
        );
    }

    #[test]
    fn a_meter_shows_the_percent_and_the_reset_and_turns_to_a_state_colour_near_the_limit() {
        let meter = Meter {
            percent: 64.6,
            resets_at_ms: Some(60_000 * 90),
        };
        assert_eq!(meter_text(&meter, 0), "65% \u{b7} resets in 1 h 30 min");
        assert_eq!(
            meter_text(
                &Meter {
                    percent: 130.0,
                    resets_at_ms: None
                },
                0
            ),
            "130%"
        );
        assert_eq!(meter_color(10.0), theme::text_secondary());
        assert_eq!(meter_color(85.0), kit::ORANGE);
        assert_eq!(meter_color(100.0), kit::RED);
    }
}
