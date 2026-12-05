//! The assistant through the whole Pine Studio window: the panel opening and drawing, a
//! scripted reply becoming a proposal, accepting it, and the cases that must not change the
//! editor. A scripted provider stands in for the network.

use crate::service::work_queue::wait_until;
use std::sync::Arc;
use std::time::Duration;

use super::agent::AgentSetup;
use super::history::{Pending, store};
use super::host::diagnostics_of;
use super::models::ModelList;
use super::panel::PanelAction;
use super::prompt::{Mode, Turn};
use super::review_view::ReviewAction;
use super::tools::ToolBox;
use crate::pine_studio::debug::studio_tests::Rig;
use crate::pine_studio::*;
use crate::service::llm::mock::{MockProvider, Scripted};
use crate::service::llm::prefs::{AiPrefs, PineBackend};
use crate::service::llm::{ChatMessage, ChatRequest, LlmError, ProviderKind};
use eframe::egui;

fn request() -> ChatRequest {
    ChatRequest {
        model: "m".to_owned(),
        system: "s".to_owned(),
        messages: vec![ChatMessage::user("hi")],
        max_tokens: 10,
        tools: Vec::new(),
    }
}

fn source(rig: &Rig) -> String {
    rig.manager.open.as_ref().unwrap().editor.source.clone()
}

/// Sends an Edit request that the scripted provider answers with `reply`, and runs frames until it
/// ends.
fn ask(rig: &mut Rig, reply: Result<Vec<String>, LlmError>) {
    ask_in(rig, Mode::Edit, reply);
}

fn ask_in(rig: &mut Rig, mode: Mode, reply: Result<Vec<String>, LlmError>) {
    // As a user would: choose the mode, then send.
    assert!(rig.manager.ai.set_mode(mode));
    let base = source(rig);
    rig.manager.ai.start(
        Box::new(MockProvider::replying(vec![reply])),
        request(),
        "make a change".to_owned(),
        base,
        mode,
        Arc::new(|| {}),
    );
    note_started(rig, "make a change", mode);
    wait_until("the reply never finished", || {
        rig.frame();
        !rig.manager.ai.is_running()
    });
}

/// Sends a request with tools, answered by `turns`, and runs frames until it ends.
fn ask_with_tools(rig: &mut Rig, mode: Mode, turns: Vec<Result<Scripted, LlmError>>) {
    begin_with_tools(rig, mode, turns);
    wait_for_request(rig);
}

/// Sends a request with tools without waiting for it.
fn begin_with_tools(rig: &mut Rig, mode: Mode, turns: Vec<Result<Scripted, LlmError>>) {
    assert!(rig.manager.ai.set_mode(mode));
    let base = source(rig);
    let feed = rig
        .manager
        .preview
        .debug_feed(crate::clock::now_ms(), false);
    let tools = ToolBox::new(mode, &base, diagnostics_of).with_bars(feed);
    let request = ChatRequest {
        tools: tools.specs(),
        ..request()
    };
    rig.manager.ai.start_agent(
        Box::new(MockProvider::turns(turns)),
        request,
        Some(AgentSetup {
            tools,
            fallback_system: Some(String::new()),
        }),
        "make a change".to_owned(),
        base,
        mode,
        Arc::new(|| {}),
    );
    note_started(rig, "make a change", mode);
}

/// What `ai_send` does once a request has started: the store learns of it. The tests start requests
/// by hand, so they say it themselves.
fn note_started(rig: &mut Rig, typed: &str, mode: Mode) {
    let id = rig
        .manager
        .ai
        .chat_id
        .clone()
        .unwrap_or_else(crate::host::copilot::history::new_id);
    rig.manager.ai_note_request(id, typed, mode);
}

/// A provider that never answers: the request runs until it is stopped.
struct Hangs;

impl crate::service::llm::LlmProvider for Hangs {
    fn stream_chat(
        &self,
        _request: &ChatRequest,
        cancel: &std::sync::atomic::AtomicBool,
        _on_text: &mut dyn FnMut(&str),
    ) -> Result<crate::service::llm::Done, LlmError> {
        while !cancel.load(std::sync::atomic::Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(5));
        }
        Err(LlmError::Cancelled)
    }

    fn list_models(&self) -> Result<Vec<String>, LlmError> {
        Ok(Vec::new())
    }
}

/// Starts a request that never ends, as a user's Send would.
fn begin_hanging(rig: &mut Rig, typed: &str) {
    let base = source(rig);
    rig.manager.ai.start(
        Box::new(Hangs),
        request(),
        typed.to_owned(),
        base,
        Mode::Ask,
        Arc::new(|| {}),
    );
    note_started(rig, typed, Mode::Ask);
    rig.frame();
}

fn wait_for_request(rig: &mut Rig) {
    wait_until("the request never finished", || {
        rig.frame();
        !rig.manager.ai.is_running()
    });
}

fn script_reply(script: &str) -> Result<Vec<String>, LlmError> {
    MockProvider::text(&["Changed it.\n```pine\n", script, "\n```\n"])
}

fn open_panel(rig: &mut Rig) {
    rig.manager.cmds.push(Cmd::ToggleAiPanel);
    rig.frame();
    assert!(rig.manager.prefs.ai_open);
}

#[test]
fn the_panel_opens_closes_and_remembers_it() {
    let mut rig = Rig::new("ai-open");
    assert!(!rig.manager.prefs.ai_open);
    open_panel(&mut rig);
    rig.manager.ai_action(PanelAction::Close, &rig.ctx.clone());
    assert!(!rig.manager.prefs.ai_open);
}

#[test]
fn the_panel_draws_in_every_state_at_a_small_size() {
    let mut rig = Rig::new("ai-draw");
    rig.screen = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(700.0, 420.0),
    ));
    open_panel(&mut rig);
    // Empty, with the key missing.
    rig.frame();
    // A conversation with a proposal, a notice and a long diff.
    let base = source(&rig);
    let long: String = (0..120).map(|i| format!("v{i} = {i}\n")).collect();
    ask(&mut rig, script_reply(&format!("{base}{long}")));
    assert!(rig.manager.ai.proposal.is_some());
    rig.manager.ai.notice = Some(ai::Notice::error("Something failed."));
    rig.frame();
    rig.frame();
    // Two saved chats, one being renamed.
    let id = rig.manager.ai.chat_id.clone().expect("a saved chat");
    rig.manager.cmds.push(Cmd::Ai(PanelAction::NewChat));
    rig.frame();
    ask_in(&mut rig, Mode::Ask, MockProvider::text(&["Another."]));
    rig.frame();
    assert_eq!(rig.manager.ai.chats.chats.len(), 2);
    let renaming = egui::Id::unique(("ai-rename", rig.manager.ai.chat_id.clone().unwrap()));
    rig.ctx
        .data_mut(|d| d.insert_temp(renaming, "Half a na".to_owned()));
    rig.frame();
    rig.frame();
    assert!(store::load(&rig.shared, &id).is_some());
}

#[test]
fn a_reply_becomes_a_proposal_that_changes_nothing_until_accepted() {
    let mut rig = Rig::new("ai-propose");
    open_panel(&mut rig);
    let before = source(&rig);
    let new = format!("{before}// by the assistant\n");
    ask(&mut rig, script_reply(&new));
    let proposal = rig.manager.ai.proposal.clone().expect("a proposal");
    assert_eq!(proposal.base, before);
    assert_eq!(proposal.script, new);
    assert_eq!(source(&rig), before, "nothing is applied yet");
}

#[test]
fn accepting_puts_the_script_in_the_editor_and_clears_the_proposal() {
    let mut rig = Rig::new("ai-accept");
    open_panel(&mut rig);
    let before = source(&rig);
    let new = format!("{before}// by the assistant\n");
    ask(&mut rig, script_reply(&new));
    rig.manager.cmds.push(Cmd::Ai(PanelAction::Accept));
    rig.frame();
    assert_eq!(source(&rig), new);
    assert!(rig.manager.ai.proposal.is_none());
    assert!(!rig.manager.ai.notice.as_ref().unwrap().error);
    assert!(rig.manager.open.as_ref().unwrap().editor.is_dirty());
}

#[test]
fn accepting_is_refused_when_the_editor_changed_since() {
    let mut rig = Rig::new("ai-stale");
    open_panel(&mut rig);
    let before = source(&rig);
    ask(
        &mut rig,
        script_reply(&format!("{before}// by the assistant\n")),
    );
    let typed = format!("{before}// typed meanwhile\n");
    rig.set_source(&typed);
    rig.manager.cmds.push(Cmd::Ai(PanelAction::Accept));
    rig.frame();
    assert_eq!(source(&rig), typed, "the user's typing is untouched");
    assert!(rig.manager.ai.proposal.is_none());
    assert!(rig.manager.ai.notice.as_ref().unwrap().error);
}

#[test]
fn discard_drops_the_proposal_and_keeps_the_conversation() {
    let mut rig = Rig::new("ai-discard");
    open_panel(&mut rig);
    let before = source(&rig);
    ask(&mut rig, script_reply(&format!("{before}// x\n")));
    rig.manager.cmds.push(Cmd::Ai(PanelAction::Discard));
    rig.frame();
    assert!(rig.manager.ai.proposal.is_none());
    assert_eq!(rig.manager.ai.turns.len(), 2);
    assert_eq!(source(&rig), before);
}

#[test]
fn opening_another_script_starts_a_new_conversation() {
    let mut rig = Rig::new("ai-switch");
    open_panel(&mut rig);
    let before = source(&rig);
    ask(&mut rig, script_reply(&format!("{before}// x\n")));
    assert!(rig.manager.ai.proposal.is_some());
    let other = rig.manager.scripts[1].id.clone();
    rig.manager.open_script(&other);
    rig.frame();
    assert!(rig.manager.ai.proposal.is_none());
    assert!(rig.manager.ai.turns.is_empty());
    assert_eq!(rig.manager.ai.script_id.as_deref(), Some(other.as_str()));
}

#[test]
fn new_chat_starts_a_draft_and_keeps_the_old_chat_in_the_menu() {
    let mut rig = Rig::new("ai-clear");
    open_panel(&mut rig);
    let before = source(&rig);
    ask(&mut rig, script_reply(&format!("{before}// x\n")));
    rig.manager.cmds.push(Cmd::Ai(PanelAction::NewChat));
    rig.frame();
    assert!(rig.manager.ai.turns.is_empty() && rig.manager.ai.proposal.is_none());
    assert_eq!(rig.manager.ai.chats.chats.len(), 1);
}

#[test]
fn a_failed_reply_leaves_the_editor_alone_and_says_why() {
    let mut rig = Rig::new("ai-fail");
    open_panel(&mut rig);
    let before = source(&rig);
    ask(&mut rig, Err(LlmError::auth("bad key")));
    assert_eq!(source(&rig), before);
    let notice = rig.manager.ai.notice.clone().unwrap();
    assert!(notice.error && notice.error_report().detail.contains("bad key"));
}

#[test]
fn the_panel_says_what_is_missing_before_a_request_can_be_made() {
    let mut rig = Rig::new("ai-setup");
    // The test key store is empty and no environment variable is set.
    let setup = rig.manager.ai_setup();
    assert_eq!(
        setup.problem.as_deref(),
        Some("Add your OpenAI API key to start")
    );

    rig.manager.ai.prefs.provider = ProviderKind::Compatible;
    assert!(rig.manager.ai_setup().problem.unwrap().contains("address"));
    rig.manager.ai.prefs.compatible_base_url = "http://localhost:11434/v1".to_owned();
    assert!(rig.manager.ai_setup().problem.unwrap().contains("model"));
    rig.manager
        .ai
        .prefs
        .set_model(ProviderKind::Compatible, "llama3");
    assert_eq!(rig.manager.ai_setup().problem, None);
}

#[test]
fn sending_without_a_key_explains_instead_of_sending() {
    let mut rig = Rig::new("ai-nokey");
    open_panel(&mut rig);
    rig.manager.ai.input = "make it red".to_owned();
    rig.manager.cmds.push(Cmd::Ai(PanelAction::Send));
    rig.frame();
    assert!(!rig.manager.ai.is_running());
    let notice = rig.manager.ai.notice.clone().unwrap();
    assert!(
        notice.error && notice.text.contains("API key"),
        "{}",
        notice.text
    );
    // The message waits, not sent, for Send to try again.
    assert_eq!(
        rig.manager.ai.queue,
        [ai::Queued {
            text: "make it red".to_owned(),
            images: Vec::new(),
            mode: Mode::Ask
        }]
    );
    assert!(rig.manager.ai.queue_held);
}

#[test]
fn a_346k_script_is_accepted_for_sending_and_a_million_and_one_is_not() {
    let mut rig = Rig::new("ai-long");
    open_panel(&mut rig);
    let line = "plot(close, title = \"a long enough line to add up\")\n";
    let long = line.repeat(346_584 / line.len());
    rig.set_source(&long);
    rig.manager.ai.input = "make it red".to_owned();
    rig.manager.cmds.push(Cmd::Ai(PanelAction::Send));
    rig.frame();
    let notice = rig.manager.ai.notice.clone().unwrap();
    assert!(notice.text.contains("API key"), "{}", notice.text);

    rig.set_source(&"x".repeat(1_000_001));
    rig.manager.cmds.push(Cmd::Ai(PanelAction::Send));
    rig.frame();
    let notice = rig.manager.ai.notice.clone().unwrap();
    assert!(notice.text.contains("too long"), "{}", notice.text);
}

#[test]
fn choosing_claude_code_is_saved_asks_for_no_key_and_choosing_a_provider_undoes_it() {
    let mut rig = Rig::new("ai-claude-code");
    open_panel(&mut rig);
    assert_eq!(rig.manager.ai_setup().backend, PineBackend::Api);
    assert!(rig.manager.ai_setup().problem.is_some(), "no key yet");

    rig.manager
        .cmds
        .push(Cmd::Ai(PanelAction::SetClaudeModel("opus".into())));
    rig.frame();
    let saved = AiPrefs::load(&rig.shared.lock().unwrap());
    assert_eq!(saved.pine_backend, PineBackend::ClaudeCode);
    assert_eq!(saved.pine_claude_code_model, "opus");
    // The co-pilot's own model and the API provider's are left alone.
    assert_eq!(
        saved.claude_code_model,
        AiPrefs::default().claude_code_model
    );
    assert_eq!(saved.provider, AiPrefs::default().provider);
    let setup = rig.manager.ai_setup();
    assert_eq!(setup.problem, None);
    assert_eq!(
        (setup.provider.as_str(), setup.model.as_str()),
        ("Claude Code", "Opus")
    );
    assert_eq!(setup.claude_model, "opus");
    let offered: Vec<&str> = setup
        .claude_models
        .iter()
        .map(|model| model.value.as_str())
        .collect();
    assert_eq!(&offered[..3], ["opus", "sonnet", "haiku"]);

    // Its models are not an API provider's: opening the menu fetches nothing.
    rig.manager.cmds.push(Cmd::Ai(PanelAction::LoadModels));
    rig.frame();
    assert!(rig.manager.ai.models.is_empty());

    rig.manager
        .cmds
        .push(Cmd::Ai(PanelAction::SetProvider(ProviderKind::Anthropic)));
    rig.frame();
    let saved = AiPrefs::load(&rig.shared.lock().unwrap());
    assert_eq!(saved.pine_backend, PineBackend::Api);
    assert_eq!(saved.pine_claude_code_model, "opus", "the pick is kept");
    assert_eq!(rig.manager.ai_setup().provider, "Anthropic");
}

#[test]
fn a_claude_code_request_that_cannot_start_says_why_and_keeps_the_message() {
    let mut rig = Rig::new("ai-claude-code-start");
    open_panel(&mut rig);
    rig.manager
        .cmds
        .push(Cmd::Ai(PanelAction::SetClaudeModel("sonnet".into())));
    rig.frame();
    rig.manager.ai.input = "make it red".to_owned();

    // The app has not handed over its tools yet.
    rig.manager.cmds.push(Cmd::Ai(PanelAction::Send));
    rig.frame();
    assert!(!rig.manager.ai.is_running());
    assert!(rig.manager.ai.notice.clone().unwrap().error);

    // The CLI is not where the settings say.
    rig.manager
        .set_chart_tools(&crate::mcp::state::McpShared::new());
    {
        let store = rig.shared.lock().unwrap();
        let mut prefs = AiPrefs::load(&store);
        prefs.claude_code_path = Some("/no/such/claude".to_owned());
        prefs.save(&store).unwrap();
    }
    rig.manager.cmds.push(Cmd::Ai(PanelAction::Send));
    rig.frame();
    assert!(!rig.manager.ai.is_running());
    let notice = rig.manager.ai.notice.clone().unwrap();
    assert!(
        notice.error && notice.text.contains("Claude Code path"),
        "{}",
        notice.text
    );
    // Still kept, and Send with an empty box tried the kept message again.
    assert_eq!(rig.manager.ai.queue.len(), 1);
    assert_eq!(rig.manager.ai.queue[0].text, "make it red");
    assert!(rig.manager.ai.input.is_empty());
}

#[test]
fn open_settings_asks_the_app_for_the_ai_page() {
    let mut rig = Rig::new("ai-settings");
    let ctx = rig.ctx.clone();
    rig.manager.ai_action(PanelAction::OpenSettings, &ctx);
    assert!(
        rig.manager
            .actions
            .contains(&PineStudioAction::OpenAiSettings)
    );
}

#[test]
fn the_panel_state_is_saved_with_the_layout() {
    let mut rig = Rig::new("ai-prefs");
    open_panel(&mut rig);
    rig.frame();
    let saved = LayoutPrefs::load(&rig.shared);
    assert!(saved.ai_open);
}

#[test]
fn the_panel_opens_in_ask_mode() {
    let mut rig = Rig::new("ai-plan-default");
    open_panel(&mut rig);
    assert_eq!(rig.manager.ai.mode, Mode::Ask);
}

#[test]
fn a_question_in_ask_mode_leaves_the_editor_and_the_proposal_alone() {
    let mut rig = Rig::new("ai-plan-asks");
    open_panel(&mut rig);
    let before = source(&rig);
    // Even a model that answers with a whole new script changes nothing.
    ask_in(
        &mut rig,
        Mode::Ask,
        script_reply(&format!("{before}// sneaky\n")),
    );
    assert!(rig.manager.ai.proposal.is_none());
    assert_eq!(source(&rig), before);
    // And Apply, were it ever sent, does nothing in Ask.
    rig.manager.cmds.push(Cmd::Ai(PanelAction::Accept));
    rig.frame();
    assert_eq!(source(&rig), before);
}

#[test]
fn accept_is_refused_in_ask_even_if_a_proposal_somehow_exists() {
    let mut rig = Rig::new("ai-plan-accept");
    open_panel(&mut rig);
    let before = source(&rig);
    ask(&mut rig, script_reply(&format!("{before}// x\n")));
    assert!(rig.manager.ai.proposal.is_some());
    rig.manager.ai.mode = Mode::Ask;
    rig.manager.cmds.push(Cmd::Ai(PanelAction::Accept));
    rig.frame();
    assert_eq!(source(&rig), before, "Ask mode applies nothing");
}

#[test]
fn the_mode_switch_works_and_is_locked_while_a_change_waits() {
    let mut rig = Rig::new("ai-mode-switch");
    open_panel(&mut rig);
    rig.manager
        .cmds
        .push(Cmd::Ai(PanelAction::SetMode(Mode::Edit)));
    rig.frame();
    assert_eq!(rig.manager.ai.mode, Mode::Edit);

    let before = source(&rig);
    ask(&mut rig, script_reply(&format!("{before}// x\n")));
    rig.manager
        .cmds
        .push(Cmd::Ai(PanelAction::SetMode(Mode::Ask)));
    rig.frame();
    assert_eq!(
        rig.manager.ai.mode,
        Mode::Edit,
        "locked while a change waits"
    );

    rig.manager.cmds.push(Cmd::Ai(PanelAction::Discard));
    rig.frame();
    rig.manager
        .cmds
        .push(Cmd::Ai(PanelAction::SetMode(Mode::Ask)));
    rig.frame();
    assert_eq!(rig.manager.ai.mode, Mode::Ask);
}

#[test]
fn implement_switches_to_edit_and_asks_for_the_plan() {
    let mut rig = Rig::new("ai-implement");
    open_panel(&mut rig);
    ask_in(
        &mut rig,
        Mode::Ask,
        MockProvider::text(&["Plan:\n1. Add an input\n2. Use it\n"]),
    );
    assert!(rig.manager.ai.can_implement());
    rig.manager.cmds.push(Cmd::Ai(PanelAction::Implement));
    rig.frame();
    // The test key store is empty, so the request itself is refused; what matters is that it was
    // made as an Edit request carrying the implement message.
    assert_eq!(rig.manager.ai.mode, Mode::Edit);
    assert_eq!(rig.manager.ai.input, super::prompt::IMPLEMENT_MESSAGE);
    assert!(rig.manager.ai.notice.as_ref().unwrap().error);
}

#[test]
fn implement_does_nothing_without_a_plan() {
    let mut rig = Rig::new("ai-implement-none");
    open_panel(&mut rig);
    rig.manager.cmds.push(Cmd::Ai(PanelAction::Implement));
    rig.frame();
    assert_eq!(rig.manager.ai.mode, Mode::Ask);
    assert!(rig.manager.ai.input.is_empty());
}

#[test]
fn the_panel_draws_a_plan_reply_with_code_and_the_implement_button() {
    let mut rig = Rig::new("ai-plan-draw");
    rig.screen = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(700.0, 460.0),
    ));
    open_panel(&mut rig);
    ask_in(
        &mut rig,
        Mode::Ask,
        MockProvider::text(&[
            "## Plan\nThe **length** is hard-coded. See [docs](https://example.com).\n",
            "1. Add `input.int`\n2. Use it:\n```pine\nlength = input.int(14)\n```\n- done *soon*\n",
        ]),
    );
    rig.frame();
    rig.frame();
    assert!(rig.manager.ai.can_implement());
}

/// A script of 33 lines, and the same with three changes far enough apart to be three hunks.
fn base_and_three_changes() -> (String, String) {
    let mut lines: Vec<String> = vec!["//@version=6".into(), "indicator(\"t\")".into()];
    lines.extend((1..=30).map(|i| format!("v{i} = {i}")));
    lines.push("plot(v1)".into());
    let base = lines.join("\n") + "\n";
    let new = base
        .replace("v3 = 3\n", "v3 = 33\n")
        .replace("v15 = 15\n", "v15 = 1500\n")
        .replace("v28 = 28\n", "v28 = 2800\n");
    (base, new)
}

/// A rig with the assistant panel open and `new` proposed over `base`.
fn proposing(tag: &str, base: &str, new: &str) -> Rig {
    let mut rig = Rig::new(tag);
    open_panel(&mut rig);
    rig.set_source(base);
    ask(&mut rig, script_reply(new));
    assert_eq!(
        rig.manager
            .ai
            .proposal
            .as_ref()
            .unwrap()
            .changes
            .hunks()
            .len(),
        3
    );
    rig
}

fn review(rig: &mut Rig, action: ReviewAction) {
    let ctx = rig.ctx.clone();
    rig.manager.ai_review_action(action, &ctx);
}

fn open_review(rig: &mut Rig) {
    rig.manager.cmds.push(Cmd::Ai(PanelAction::Review));
    rig.frame();
    assert!(rig.manager.ai.review.is_some());
}

#[test]
fn the_review_sheet_opens_over_a_proposal_and_draws_at_both_sizes() {
    let (base, new) = base_and_three_changes();
    let mut rig = proposing("ai-review-open", &base, &new);
    for size in [egui::vec2(1400.0, 900.0), egui::vec2(700.0, 420.0)] {
        rig.screen = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size));
        open_review(&mut rig);
        rig.frame();
        rig.frame();
        let review = rig.manager.ai.review.as_ref().unwrap();
        assert_eq!(review.accepted, vec![true; 3]);
        assert!(!review.rows.is_empty());
        rig.manager.ai.review = None;
    }
    assert_eq!(source(&rig), base, "looking changes nothing");
}

#[test]
fn applying_a_subset_applies_only_the_accepted_changes() {
    let (base, new) = base_and_three_changes();
    let mut rig = proposing("ai-review-subset", &base, &new);
    open_review(&mut rig);
    review(&mut rig, ReviewAction::Toggle(1));
    review(&mut rig, ReviewAction::Apply);
    let expected = base
        .replace("v3 = 3\n", "v3 = 33\n")
        .replace("v28 = 28\n", "v28 = 2800\n");
    assert_eq!(
        source(&rig),
        expected,
        "the rejected middle change is not applied"
    );
    assert!(rig.manager.ai.proposal.is_none() && rig.manager.ai.review.is_none());
    let notice = rig.manager.ai.notice.clone().unwrap();
    assert!(
        !notice.error && notice.text.contains("2 of 3"),
        "{}",
        notice.text
    );
}

#[test]
fn accepting_everything_in_the_sheet_equals_apply_all() {
    let (base, new) = base_and_three_changes();
    let mut rig = proposing("ai-review-all", &base, &new);
    open_review(&mut rig);
    review(&mut rig, ReviewAction::Apply);
    assert_eq!(source(&rig), new);
    assert!(
        rig.manager
            .ai
            .notice
            .as_ref()
            .unwrap()
            .text
            .contains("all changes")
    );
}

#[test]
fn a_partly_applied_review_is_one_undo_step() {
    let (base, new) = base_and_three_changes();
    let mut rig = proposing("ai-review-undo", &base, &new);
    open_review(&mut rig);
    review(&mut rig, ReviewAction::Toggle(0));
    review(&mut rig, ReviewAction::Apply);
    let applied = source(&rig);
    assert_ne!(applied, base);
    rig.frame();
    rig.frame();
    rig.frame_with(vec![egui::Event::Key {
        key: egui::Key::Z,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    }]);
    assert_eq!(source(&rig), base, "one undo brings back the whole base");
}

#[test]
fn rejecting_everything_leaves_apply_with_nothing_to_do() {
    let (base, new) = base_and_three_changes();
    let mut rig = proposing("ai-review-none", &base, &new);
    open_review(&mut rig);
    review(&mut rig, ReviewAction::SetAll(false));
    review(&mut rig, ReviewAction::Apply);
    assert_eq!(source(&rig), base);
    assert!(rig.manager.ai.review.is_some(), "the sheet stays open");
    assert!(rig.manager.ai.proposal.is_some());
}

#[test]
fn the_sheet_refuses_to_apply_over_text_typed_since() {
    let (base, new) = base_and_three_changes();
    let mut rig = proposing("ai-review-stale", &base, &new);
    open_review(&mut rig);
    let typed = format!("{base}// typed meanwhile\n");
    rig.set_source(&typed);
    review(&mut rig, ReviewAction::Apply);
    assert_eq!(source(&rig), typed);
    assert!(rig.manager.ai.proposal.is_none() && rig.manager.ai.review.is_none());
    assert!(rig.manager.ai.notice.as_ref().unwrap().error);
}

#[test]
fn escape_closes_the_sheet_and_keeps_the_proposal() {
    let (base, new) = base_and_three_changes();
    let mut rig = proposing("ai-review-esc", &base, &new);
    open_review(&mut rig);
    rig.press(egui::Key::Escape);
    assert!(rig.manager.ai.review.is_none());
    assert!(rig.manager.ai.proposal.is_some());
    assert_eq!(source(&rig), base);
}

#[test]
fn discard_all_in_the_sheet_drops_the_proposal() {
    let (base, new) = base_and_three_changes();
    let mut rig = proposing("ai-review-discard", &base, &new);
    open_review(&mut rig);
    review(&mut rig, ReviewAction::DiscardAll);
    assert!(rig.manager.ai.proposal.is_none() && rig.manager.ai.review.is_none());
    assert_eq!(source(&rig), base);
}

#[test]
fn keys_move_between_changes_and_toggle_without_typing_into_the_editor() {
    let (base, new) = base_and_three_changes();
    let mut rig = proposing("ai-review-keys", &base, &new);
    open_review(&mut rig);
    rig.press(egui::Key::J);
    assert_eq!(rig.manager.ai.review.as_ref().unwrap().current, 1);
    rig.press(egui::Key::ArrowDown);
    assert_eq!(rig.manager.ai.review.as_ref().unwrap().current, 2);
    rig.press(egui::Key::K);
    assert_eq!(rig.manager.ai.review.as_ref().unwrap().current, 1);
    rig.press(egui::Key::Space);
    assert_eq!(
        rig.manager.ai.review.as_ref().unwrap().accepted,
        vec![true, false, true]
    );
    assert_eq!(source(&rig), base, "no key reached the editor");
}

#[test]
fn the_footer_recounts_compile_errors_for_the_selection() {
    let (base, new) = base_and_three_changes();
    // The middle change breaks the script; the others are harmless.
    let new = new.replace("v15 = 1500\n", "v15 = (1500\n");
    let mut rig = proposing("ai-review-recount", &base, &new);
    open_review(&mut rig);
    assert!(rig.manager.ai.review.as_ref().unwrap().errors > 0);
    review(&mut rig, ReviewAction::Toggle(1));
    assert_eq!(rig.manager.ai.review.as_ref().unwrap().errors, 0);
    review(&mut rig, ReviewAction::Toggle(1));
    assert!(rig.manager.ai.review.as_ref().unwrap().errors > 0);
}

#[test]
fn opening_a_fold_adds_the_hidden_lines() {
    let (base, new) = base_and_three_changes();
    let mut rig = proposing("ai-review-fold", &base, &new);
    open_review(&mut rig);
    let (before, key) = {
        let review = rig.manager.ai.review.as_ref().unwrap();
        let key = review
            .rows
            .iter()
            .find_map(|row| match row {
                super::review::Row::Collapsed { key, .. } => Some(*key),
                _ => None,
            })
            .expect("a long script folds");
        (review.rows.len(), key)
    };
    review(&mut rig, ReviewAction::Expand(key));
    assert!(rig.manager.ai.review.as_ref().unwrap().rows.len() > before);
}

#[test]
fn the_sheet_does_not_open_in_ask_mode_or_without_a_proposal() {
    let (base, new) = base_and_three_changes();
    let mut rig = proposing("ai-review-plan", &base, &new);
    rig.manager.ai.mode = Mode::Ask;
    rig.manager.cmds.push(Cmd::Ai(PanelAction::Review));
    rig.frame();
    assert!(rig.manager.ai.review.is_none());

    let mut bare = Rig::new("ai-review-bare");
    open_panel(&mut bare);
    bare.manager.cmds.push(Cmd::Ai(PanelAction::Review));
    bare.frame();
    assert!(bare.manager.ai.review.is_none());
}

#[test]
fn a_new_request_or_start_over_closes_the_sheet() {
    let (base, new) = base_and_three_changes();
    let mut rig = proposing("ai-review-close", &base, &new);
    open_review(&mut rig);
    rig.manager.ai.clear();
    assert!(rig.manager.ai.review.is_none() && rig.manager.ai.proposal.is_none());
}

fn script_of(rig: &Rig) -> String {
    rig.manager.ai.script_id.clone().expect("a script is open")
}

fn saved_turns(rig: &Rig) -> Vec<Turn> {
    store::latest(&rig.shared, &script_of(rig))
        .map(|chat| chat.turns())
        .unwrap_or_default()
}

/// Opens script `id` and runs a frame, as a click in the library does.
fn switch_to(rig: &mut Rig, id: &str) {
    rig.manager.open_script(id);
    rig.frame();
}

fn titles(rig: &Rig) -> Vec<String> {
    rig.manager
        .ai
        .chats
        .chats
        .iter()
        .map(|chat| chat.title.clone())
        .collect()
}

#[test]
fn a_finished_reply_is_saved_and_comes_back_for_that_script_only() {
    let mut rig = Rig::new("ai-history");
    open_panel(&mut rig);
    ask_in(
        &mut rig,
        Mode::Ask,
        MockProvider::text(&["Because it is a moving average."]),
    );
    let saved = saved_turns(&rig);
    assert_eq!(saved.len(), 2);
    assert_eq!(saved, rig.manager.ai.turns);
    assert!(
        store::latest(&rig.shared, &script_of(&rig))
            .unwrap()
            .pending
            .is_none()
    );

    // Another script has its own, empty conversation; coming back restores this one.
    let first = script_of(&rig);
    let other = rig.manager.scripts[1].id.clone();
    switch_to(&mut rig, &other);
    assert!(rig.manager.ai.turns.is_empty());
    assert_eq!(rig.manager.ai.mode, Mode::Ask);
    switch_to(&mut rig, &first);
    assert_eq!(rig.manager.ai.turns, saved);
}

#[test]
fn a_restarted_app_reopens_the_last_chat_of_the_script() {
    let mut rig = Rig::new("ai-history-restart");
    open_panel(&mut rig);
    ask_in(&mut rig, Mode::Ask, MockProvider::text(&["An answer."]));
    let before = rig.manager.ai.turns.clone();
    let id = rig.manager.ai.chat_id.clone();
    let rig = rig.restarted();
    assert_eq!(rig.manager.ai.turns, before);
    assert_eq!(rig.manager.ai.chat_id, id);
}

#[test]
fn start_over_is_new_chat_and_keeps_the_old_chat_in_the_menu() {
    let mut rig = Rig::new("ai-new-chat");
    open_panel(&mut rig);
    ask_in(&mut rig, Mode::Ask, MockProvider::text(&["An answer."]));
    let old = rig.manager.ai.chat_id.clone().unwrap();
    rig.manager.cmds.push(Cmd::Ai(PanelAction::NewChat));
    rig.frame();
    assert!(rig.manager.ai.turns.is_empty() && rig.manager.ai.chat_id.is_none());
    assert!(rig.manager.ai.chats.current.is_none());
    assert_eq!(rig.manager.ai.chats.chats.len(), 1);
    assert_eq!(rig.manager.ai.chats.chats[0].id, old);
    assert!(store::load(&rig.shared, &old).is_some());
}

#[test]
fn deleting_the_open_chat_leaves_a_draft() {
    let mut rig = Rig::new("ai-history-clear");
    open_panel(&mut rig);
    ask_in(&mut rig, Mode::Ask, MockProvider::text(&["An answer."]));
    assert!(!saved_turns(&rig).is_empty());
    rig.manager.cmds.push(Cmd::Ai(PanelAction::DeleteChat));
    rig.frame();
    assert!(saved_turns(&rig).is_empty());
    assert!(rig.manager.ai.chat_id.is_none() && rig.manager.ai.chats.chats.is_empty());
}

#[test]
fn deleting_a_script_deletes_its_chats() {
    let mut rig = Rig::new("ai-history-delete");
    open_panel(&mut rig);
    ask_in(&mut rig, Mode::Ask, MockProvider::text(&["An answer."]));
    let id = script_of(&rig);
    rig.manager.delete_script(&id);
    assert!(store::latest(&rig.shared, &id).is_none());
}

#[test]
fn a_chat_cleared_in_settings_becomes_a_draft_on_the_next_frame() {
    let mut rig = Rig::new("ai-history-settings");
    open_panel(&mut rig);
    ask_in(&mut rig, Mode::Ask, MockProvider::text(&["An answer."]));
    assert!(rig.manager.ai.chat_id.is_some());
    // Settings clears the saved chats while the conversation is on screen.
    store::clear(&rig.shared.lock().unwrap()).unwrap();
    rig.frame();
    assert!(rig.manager.ai.turns.is_empty() && rig.manager.ai.chat_id.is_none());
    let first = script_of(&rig);
    let other = rig.manager.scripts[1].id.clone();
    switch_to(&mut rig, &other);
    switch_to(&mut rig, &first);
    assert!(rig.manager.ai.turns.is_empty(), "it stays cleared");
}

#[test]
fn a_first_request_that_fails_leaves_a_draft_and_no_saved_chat() {
    let mut rig = Rig::new("ai-first-fails");
    open_panel(&mut rig);
    ask_in(&mut rig, Mode::Ask, Err(LlmError::auth("bad key")));
    assert!(rig.manager.ai.chat_id.is_none());
    assert!(store::latest(&rig.shared, &script_of(&rig)).is_none());
    assert!(rig.manager.ai.chats.chats.is_empty());
}

#[test]
fn a_stopped_first_request_leaves_a_draft_and_no_pending() {
    let mut rig = Rig::new("ai-first-stopped");
    open_panel(&mut rig);
    begin_hanging(&mut rig, "make a change");
    assert!(rig.manager.ai.is_running());
    let id = rig
        .manager
        .ai
        .chat_id
        .clone()
        .expect("saved when it started");
    assert!(store::load(&rig.shared, &id).unwrap().pending.is_some());
    rig.manager.cmds.push(Cmd::Ai(PanelAction::Stop));
    rig.frame();
    assert!(!rig.manager.ai.is_running());
    assert!(rig.manager.ai.chat_id.is_none());
    assert!(store::load(&rig.shared, &id).is_none());
    assert_eq!(rig.manager.ai.input, "make a change");
}

#[test]
fn a_request_dropped_with_its_script_leaves_no_pending_message() {
    let mut rig = Rig::new("ai-dropped");
    open_panel(&mut rig);
    ask_in(&mut rig, Mode::Ask, MockProvider::text(&["First."]));
    let id = rig.manager.ai.chat_id.clone().unwrap();
    begin_hanging(&mut rig, "second");
    assert!(store::load(&rig.shared, &id).unwrap().pending.is_some());
    let other = rig.manager.scripts[1].id.clone();
    switch_to(&mut rig, &other);
    let chat = store::load(&rig.shared, &id).unwrap();
    assert!(chat.pending.is_none());
    assert_eq!(chat.turns.len(), 2);
}

#[test]
fn a_request_cut_by_a_restart_shows_interrupted_and_ask_again_sends_it() {
    let mut rig = Rig::new("ai-interrupted");
    open_panel(&mut rig);
    let script = script_of(&rig);
    let pending = Pending {
        text: "why is it slow".to_owned(),
        mode: Mode::Ask,
        started_ms: 5,
    };
    store::create(
        &rig.shared,
        "cut",
        &script,
        pending,
        5,
        &crate::model::copilot::Pick::default(),
    );
    assert!(store::recover_stored(&rig.shared.lock().unwrap()));
    let other = rig.manager.scripts[1].id.clone();
    switch_to(&mut rig, &other);
    switch_to(&mut rig, &script);
    assert_eq!(
        rig.manager.ai.turns,
        [
            Turn::User("why is it slow".to_owned()),
            Turn::Interrupted { mode: Mode::Ask }
        ]
    );
    // The panel draws it.
    rig.frame();
    // Ask again takes the exchange back and sends the message (refused here: no key).
    rig.manager.cmds.push(Cmd::Ai(PanelAction::Retry));
    rig.frame();
    assert!(rig.manager.ai.turns.is_empty());
    assert_eq!(rig.manager.ai.input, "why is it slow");
}

#[test]
fn the_store_is_not_read_while_nothing_changes() {
    let mut rig = Rig::new("ai-epoch");
    open_panel(&mut rig);
    ask_in(&mut rig, Mode::Ask, MockProvider::text(&["An answer."]));
    // Writes of other tests move the epoch too, so only a quiet moment counts.
    for _ in 0..50 {
        rig.frame();
        if store::epoch() == rig.manager.ai.chats_epoch {
            break;
        }
    }
    let epoch = rig.manager.ai.chats_epoch;
    rig.manager.ai.chats.chats.clear();
    if store::epoch() == epoch {
        rig.frame();
        if store::epoch() == epoch {
            assert!(
                rig.manager.ai.chats.chats.is_empty(),
                "a frame with no change did not read the store"
            );
        }
    }
    store::rename(
        &rig.shared,
        rig.manager.ai.chat_id.as_deref().unwrap(),
        "Moved",
    );
    rig.frame();
    assert_eq!(titles(&rig), ["Moved"]);
}

#[test]
fn a_draft_is_saved_only_when_its_first_message_is_sent() {
    let mut rig = Rig::new("ai-draft");
    open_panel(&mut rig);
    rig.manager.cmds.push(Cmd::Ai(PanelAction::NewChat));
    rig.frame();
    assert!(store::latest(&rig.shared, &script_of(&rig)).is_none());
    begin_hanging(&mut rig, "hello");
    let id = rig.manager.ai.chat_id.clone().expect("saved once sent");
    assert!(store::load(&rig.shared, &id).is_some());
}

#[test]
fn opening_a_chat_restores_its_turns_in_ask_mode() {
    let mut rig = Rig::new("ai-open-chat");
    open_panel(&mut rig);
    ask_in(&mut rig, Mode::Ask, MockProvider::text(&["First."]));
    let first = rig.manager.ai.chat_id.clone().unwrap();
    let turns = rig.manager.ai.turns.clone();
    rig.manager.cmds.push(Cmd::Ai(PanelAction::NewChat));
    rig.frame();
    ask_in(&mut rig, Mode::Edit, MockProvider::text(&["Second."]));
    assert_ne!(rig.manager.ai.chat_id.as_deref(), Some(first.as_str()));
    rig.manager
        .cmds
        .push(Cmd::Ai(PanelAction::OpenChat(first.clone())));
    rig.frame();
    assert_eq!(rig.manager.ai.chat_id.as_deref(), Some(first.as_str()));
    assert_eq!(rig.manager.ai.turns, turns);
    assert_eq!(rig.manager.ai.mode, Mode::Ask);
    assert_eq!(
        rig.manager.ai.chats.current.as_ref().map(|c| c.id.as_str()),
        Some(first.as_str())
    );
}

#[test]
fn rename_changes_the_menu_and_delete_leaves_a_draft() {
    let mut rig = Rig::new("ai-rename");
    open_panel(&mut rig);
    ask_in(&mut rig, Mode::Ask, MockProvider::text(&["An answer."]));
    rig.manager
        .cmds
        .push(Cmd::Ai(PanelAction::RenameChat("  My   chat ".to_owned())));
    rig.frame();
    rig.frame();
    assert_eq!(titles(&rig), ["My chat"]);
    rig.manager.cmds.push(Cmd::Ai(PanelAction::DeleteChat));
    rig.frame();
    assert!(rig.manager.ai.chats.chats.is_empty() && rig.manager.ai.chat_id.is_none());
}

#[test]
fn switching_and_deleting_are_ignored_while_a_request_runs() {
    let mut rig = Rig::new("ai-busy");
    open_panel(&mut rig);
    ask_in(&mut rig, Mode::Ask, MockProvider::text(&["First."]));
    let first = rig.manager.ai.chat_id.clone().unwrap();
    rig.manager.cmds.push(Cmd::Ai(PanelAction::NewChat));
    rig.frame();
    begin_hanging(&mut rig, "second");
    let second = rig.manager.ai.chat_id.clone().unwrap();
    for action in [
        PanelAction::OpenChat(first.clone()),
        PanelAction::DeleteChat,
        PanelAction::NewChat,
    ] {
        rig.manager.cmds.push(Cmd::Ai(action));
        rig.frame();
    }
    assert!(rig.manager.ai.is_running());
    assert_eq!(rig.manager.ai.chat_id.as_deref(), Some(second.as_str()));
    assert!(store::load(&rig.shared, &second).is_some());
    assert!(store::load(&rig.shared, &first).is_some());
}

#[test]
fn an_api_chat_is_named_from_its_first_question() {
    let mut rig = Rig::new("ai-title");
    open_panel(&mut rig);
    ask_in(&mut rig, Mode::Ask, MockProvider::text(&["An answer."]));
    rig.frame();
    let expected = crate::model::copilot::normalize_title("make a change").unwrap();
    assert_eq!(titles(&rig), std::slice::from_ref(&expected));
    assert_eq!(
        rig.manager
            .ai
            .chats
            .current
            .as_ref()
            .map(|c| c.title.clone()),
        Some(expected)
    );
}

#[test]
fn switching_scripts_opens_that_scripts_last_chat() {
    let mut rig = Rig::new("ai-per-script");
    open_panel(&mut rig);
    let first = script_of(&rig);
    ask_in(&mut rig, Mode::Ask, MockProvider::text(&["One."]));
    let chat_one = rig.manager.ai.chat_id.clone().unwrap();
    let other = rig.manager.scripts[1].id.clone();
    switch_to(&mut rig, &other);
    ask_in(&mut rig, Mode::Ask, MockProvider::text(&["Two."]));
    let chat_two = rig.manager.ai.chat_id.clone().unwrap();
    assert_ne!(chat_one, chat_two);
    switch_to(&mut rig, &first);
    assert_eq!(rig.manager.ai.chat_id.as_deref(), Some(chat_one.as_str()));
    switch_to(&mut rig, &other);
    assert_eq!(rig.manager.ai.chat_id.as_deref(), Some(chat_two.as_str()));
}

#[test]
fn the_menu_lists_only_the_open_scripts_chats() {
    let mut rig = Rig::new("ai-menu-scope");
    open_panel(&mut rig);
    ask_in(&mut rig, Mode::Ask, MockProvider::text(&["One."]));
    rig.manager.cmds.push(Cmd::Ai(PanelAction::NewChat));
    rig.frame();
    ask_in(&mut rig, Mode::Ask, MockProvider::text(&["Two."]));
    rig.frame();
    assert_eq!(rig.manager.ai.chats.chats.len(), 2);
    let other = rig.manager.scripts[1].id.clone();
    switch_to(&mut rig, &other);
    assert!(rig.manager.ai.chats.chats.is_empty());
    ask_in(&mut rig, Mode::Ask, MockProvider::text(&["Three."]));
    rig.frame();
    assert_eq!(rig.manager.ai.chats.chats.len(), 1);
}

#[test]
fn usage_is_saved_with_the_chat_and_restored_when_it_is_opened() {
    use crate::model::copilot::{ModelUsage, TurnUsage};
    let mut rig = Rig::new("ai-usage-saved");
    open_panel(&mut rig);
    ask_in(&mut rig, Mode::Ask, MockProvider::text(&["First."]));
    let first = rig.manager.ai.chat_id.clone().unwrap();
    rig.manager.ai.usage.add(&TurnUsage {
        models: vec![ModelUsage {
            model: "claude-sonnet-5-5".to_owned(),
            input: 10,
            output: 4,
            ..ModelUsage::default()
        }],
        context: 45_200,
        window: 1_000_000,
    });
    rig.manager.ai_save_chat();
    rig.manager.cmds.push(Cmd::Ai(PanelAction::NewChat));
    rig.frame();
    assert!(rig.manager.ai.usage.is_empty());
    rig.manager.cmds.push(Cmd::Ai(PanelAction::OpenChat(first)));
    rig.frame();
    assert_eq!(rig.manager.ai.usage.total().output, 4);
    assert_eq!(rig.manager.ai.usage.context(), 45_200);
}

#[test]
fn the_usage_row_shows_only_after_a_claude_code_turn() {
    use crate::model::copilot::{ModelUsage, TurnUsage};
    let mut rig = Rig::new("ai-usage-row");
    open_panel(&mut rig);
    let row = egui::Id::unique("ai-usage-row");
    ask_in(&mut rig, Mode::Ask, MockProvider::text(&["An answer."]));
    rig.frame();
    let seen = |rig: &Rig| rig.ctx.data(|d| d.get_temp::<egui::Rect>(row));
    assert!(seen(&rig).is_none(), "an API turn reports no usage");
    rig.manager.ai.usage.add(&TurnUsage {
        models: vec![ModelUsage {
            model: "claude-sonnet-5-5".to_owned(),
            input: 5,
            output: 2,
            ..ModelUsage::default()
        }],
        context: 1_000,
        window: 200_000,
    });
    rig.frame();
    assert!(seen(&rig).is_some());
}

#[test]
fn edit_last_puts_the_message_back_and_forgets_the_exchange() {
    let mut rig = Rig::new("ai-edit-last");
    open_panel(&mut rig);
    ask_in(&mut rig, Mode::Ask, MockProvider::text(&["An answer."]));
    rig.manager.cmds.push(Cmd::Ai(PanelAction::EditLast));
    rig.frame();
    assert_eq!(rig.manager.ai.input, "make a change");
    assert!(rig.manager.ai.turns.is_empty());
    // The chat keeps its id, title and saved exchange until the message is sent again.
    assert!(rig.manager.ai.chat_id.is_some());
    assert_eq!(saved_turns(&rig).len(), 2);
}

#[test]
fn retry_asks_the_last_message_again() {
    let mut rig = Rig::new("ai-retry");
    open_panel(&mut rig);
    ask_in(&mut rig, Mode::Ask, MockProvider::text(&["An answer."]));
    rig.manager.cmds.push(Cmd::Ai(PanelAction::Retry));
    rig.frame();
    // The test key store is empty, so the new request is refused; the exchange is gone and the
    // message is waiting to be sent again.
    assert!(rig.manager.ai.turns.is_empty());
    assert_eq!(rig.manager.ai.input, "make a change");
    assert!(rig.manager.ai.notice.as_ref().unwrap().error);
}

#[test]
fn retry_and_edit_do_nothing_without_an_exchange() {
    let mut rig = Rig::new("ai-retry-none");
    open_panel(&mut rig);
    for action in [PanelAction::Retry, PanelAction::EditLast] {
        rig.manager.cmds.push(Cmd::Ai(action));
        rig.frame();
    }
    assert!(rig.manager.ai.input.is_empty() && rig.manager.ai.notice.is_none());
}

#[test]
fn dismissing_a_notice_clears_it() {
    let mut rig = Rig::new("ai-dismiss");
    open_panel(&mut rig);
    rig.manager.ai.notice = Some(ai::Notice::error("Something."));
    rig.manager.cmds.push(Cmd::Ai(PanelAction::DismissNotice));
    rig.frame();
    assert!(rig.manager.ai.notice.is_none());
}

#[test]
fn choosing_a_model_or_provider_is_saved_where_settings_reads_it() {
    let mut rig = Rig::new("ai-model");
    open_panel(&mut rig);
    rig.manager
        .cmds
        .push(Cmd::Ai(PanelAction::SetModel("gpt-5-mini".into())));
    rig.frame();
    let saved = AiPrefs::load(&rig.shared.lock().unwrap());
    assert_eq!(saved.model(ProviderKind::OpenAi), "gpt-5-mini");
    assert_eq!(rig.manager.ai_setup().model, "gpt-5-mini");

    rig.manager
        .cmds
        .push(Cmd::Ai(PanelAction::SetProvider(ProviderKind::Anthropic)));
    rig.frame();
    let saved = AiPrefs::load(&rig.shared.lock().unwrap());
    assert_eq!(saved.provider, ProviderKind::Anthropic);
    assert_eq!(
        saved.model(ProviderKind::OpenAi),
        "gpt-5-mini",
        "the other model is kept"
    );
    assert_eq!(rig.manager.ai_setup().provider, "Anthropic");
}

#[test]
fn opening_the_model_menu_without_a_key_says_why_instead_of_loading() {
    let mut rig = Rig::new("ai-models-nokey");
    open_panel(&mut rig);
    rig.manager.cmds.push(Cmd::Ai(PanelAction::LoadModels));
    rig.frame();
    let list = rig.manager.ai.models.get(&ProviderKind::OpenAi).cloned();
    assert!(
        matches!(list, Some(ModelList::Failed(report)) if report.headline.contains("API key")),
        "no key: nothing to ask"
    );
}

#[test]
fn a_loaded_model_list_is_not_asked_for_again() {
    let mut rig = Rig::new("ai-models-cached");
    open_panel(&mut rig);
    rig.manager.ai.models.insert(
        ProviderKind::OpenAi,
        ModelList::Ready(vec!["gpt-5".to_owned()]),
    );
    rig.manager.cmds.push(Cmd::Ai(PanelAction::LoadModels));
    rig.frame();
    assert_eq!(
        rig.manager.ai.models.get(&ProviderKind::OpenAi),
        Some(&ModelList::Ready(vec!["gpt-5".to_owned()]))
    );
}

#[test]
fn the_setup_describes_what_a_request_sends_and_which_providers_are_usable() {
    let mut rig = Rig::new("ai-setup-context");
    let setup = rig.manager.ai_setup();
    assert!(setup.context.contains("lines"), "{}", setup.context);
    assert!(setup.context.contains("problem"), "{}", setup.context);
    assert_eq!(setup.providers.len(), 3);
    // With no keys only the keyless provider is ready.
    let ready: Vec<ProviderKind> = setup
        .providers
        .iter()
        .filter(|(_, ready)| *ready)
        .map(|(kind, _)| *kind)
        .collect();
    assert_eq!(ready, vec![ProviderKind::Compatible]);
    let _ = &mut rig;
}

#[test]
fn an_assistant_with_tools_edits_a_draft_and_the_editor_waits_for_apply() {
    let mut rig = Rig::new("ai-agent-edit");
    open_panel(&mut rig);
    let before = source(&rig);
    // The first line is the version comment, which a demo script has exactly once.
    let first = before.lines().next().unwrap().to_owned();
    assert_eq!(before.matches(&first).count(), 1);
    let turns = vec![
        Ok(Scripted::call(
            "t1",
            "read_script",
            serde_json::json!({"start": 1, "end": 3}),
        )),
        Ok(Scripted::call(
            "t2",
            "edit_script",
            serde_json::json!({"old": first, "new": format!("{first}\n// by the assistant")}),
        )),
        Ok(Scripted::say("Added a comment.")),
    ];
    ask_with_tools(&mut rig, Mode::Edit, turns);
    assert_eq!(
        source(&rig),
        before,
        "the editor is not touched while the assistant works"
    );
    let proposal = rig
        .manager
        .ai
        .proposal
        .clone()
        .expect("a proposal from the draft");
    assert!(proposal.script.contains("// by the assistant"));
    assert_eq!(rig.manager.ai.steps.len(), 2);
    // The trail draws, closed and with one step opened.
    rig.frame();
    rig.manager.cmds.push(Cmd::Ai(PanelAction::Accept));
    rig.frame();
    assert_eq!(source(&rig), proposal.script);
}

#[test]
fn the_trail_draws_while_running_after_it_and_at_a_small_size() {
    let mut rig = Rig::new("ai-agent-draw");
    rig.screen = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(700.0, 420.0),
    ));
    open_panel(&mut rig);
    rig.manager.ai.steps = vec![
        ai::Entry::Said("Let me look at the inputs first.".to_owned()),
        ai::Entry::Tool(ai::ToolStep {
            id: "a".to_owned(),
            label: "Reading the script".to_owned(),
            outcome: Some(ai::StepOutcome {
                summary: "Read the script \u{b7} 12 lines".to_owned(),
                ok: true,
                detail: "1: //@version=6\n2: indicator(\"x\")".to_owned(),
            }),
        }),
        ai::Entry::Tool(ai::ToolStep {
            id: "b".to_owned(),
            label: "Editing the script".to_owned(),
            outcome: Some(ai::StepOutcome {
                summary: "`old` matches 2 places (lines 4, 5). Include more of the surrounding lines so it matches once.".to_owned(),
                ok: false,
                detail: String::new(),
            }),
        }),
        ai::Entry::Tool(ai::ToolStep {
            id: "c".to_owned(),
            label: "Compiling the draft".to_owned(),
            outcome: None,
        }),
    ];
    for _ in 0..3 {
        rig.frame();
    }
}

#[test]
fn the_work_is_timed_and_marked_failed_after_an_error() {
    let mut rig = Rig::new("ai-work-failed");
    open_panel(&mut rig);
    ask_in(&mut rig, Mode::Ask, MockProvider::text(&["Fine."]));
    let work = rig.manager.ai.work.clone().expect("timed");
    assert!(work.ok && work.ended_ms.is_some());
    // The API path names the model as configured.
    assert_eq!(work.model.as_deref(), Some("m"));
    assert!(work.worked_ms(i64::MAX / 2) < 60_000);
    ask_in(&mut rig, Mode::Ask, Err(LlmError::auth("bad key")));
    let work = rig.manager.ai.work.clone().expect("timed");
    assert!(!work.ok && work.ended_ms.is_some());
}

#[test]
fn a_stopped_request_leaves_the_block_open() {
    let mut rig = Rig::new("ai-work-stopped");
    rig.screen = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(700.0, 420.0),
    ));
    open_panel(&mut rig);
    begin_hanging(&mut rig, "slow one");
    // Running: the header is drawn, open by default.
    rig.manager.ai.steps = vec![ai::Entry::Reasoning("Thinking about it.".to_owned())];
    rig.frame();
    rig.manager.cmds.push(Cmd::Ai(PanelAction::Stop));
    rig.frame();
    let work = rig.manager.ai.work.clone().expect("timed");
    assert!(!work.ok && work.ended_ms.is_some());
    // Stopped: the block draws open, with its trail.
    rig.frame();
    rig.frame();
}

#[test]
fn the_working_block_draws_running_and_done_at_the_small_size() {
    let mut rig = Rig::new("ai-work-draw");
    rig.screen = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(700.0, 420.0),
    ));
    open_panel(&mut rig);
    ask_in(&mut rig, Mode::Ask, MockProvider::text(&["First."]));
    rig.manager.ai.steps = vec![ai::Entry::Reasoning("Looking.".to_owned())];
    rig.frame();
    begin_hanging(&mut rig, "second");
    rig.manager.ai.steps = vec![ai::Entry::Reasoning("Looking again.".to_owned())];
    rig.frame();
    rig.frame();
}

/// An API provider whose replies wait until `open` is set, shared by every request of a test so
/// the scripted replies are used in order.
struct Gated {
    inner: Arc<MockProvider>,
    open: Arc<std::sync::atomic::AtomicBool>,
}

impl Gated {
    fn wait(&self, cancel: &std::sync::atomic::AtomicBool) -> Result<(), LlmError> {
        use std::sync::atomic::Ordering::Relaxed;
        while !self.open.load(Relaxed) {
            if cancel.load(Relaxed) {
                return Err(LlmError::Cancelled);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        Ok(())
    }
}

impl crate::service::llm::LlmProvider for Gated {
    fn stream_chat(
        &self,
        request: &ChatRequest,
        cancel: &std::sync::atomic::AtomicBool,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<crate::service::llm::Done, LlmError> {
        self.wait(cancel)?;
        self.inner.stream_chat(request, cancel, on_text)
    }

    fn stream_turn(
        &self,
        request: &ChatRequest,
        cancel: &std::sync::atomic::AtomicBool,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<crate::service::llm::TurnReply, LlmError> {
        self.wait(cancel)?;
        self.inner.stream_turn(request, cancel, on_text)
    }

    fn list_models(&self) -> Result<Vec<String>, LlmError> {
        Ok(Vec::new())
    }
}

/// What a test of the send queue holds: the panel's rig, the scripted provider behind it and the
/// gate that lets its replies through.
struct Queueing {
    rig: Rig,
    provider: Arc<MockProvider>,
    open: Arc<std::sync::atomic::AtomicBool>,
}

/// A panel whose API requests are answered by `replies`, one per request, after the gate opens.
fn queueing(name: &str, replies: Vec<Result<Vec<String>, LlmError>>) -> Queueing {
    let mut rig = Rig::new(name);
    open_panel(&mut rig);
    let provider = Arc::new(MockProvider::replying(replies));
    let open = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (shared, gate) = (provider.clone(), open.clone());
    rig.manager.ai.test_provider = Some(Arc::new(move || {
        Box::new(Gated {
            inner: shared.clone(),
            open: gate.clone(),
        })
    }));
    Queueing {
        rig,
        provider,
        open,
    }
}

impl Queueing {
    /// Types `text` and presses Send, as a person does.
    fn send(&mut self, text: &str) {
        self.rig.manager.ai.input = text.to_owned();
        self.rig.manager.cmds.push(Cmd::Ai(PanelAction::Send));
        self.rig.frame();
    }

    fn action(&mut self, action: PanelAction) {
        self.rig.manager.cmds.push(Cmd::Ai(action));
        self.rig.frame();
    }

    /// Lets the replies through and runs frames until nothing runs and nothing waits to go.
    fn finish(&mut self) {
        self.open.store(true, std::sync::atomic::Ordering::Relaxed);
        for _ in 0..600 {
            self.rig.frame();
            if !self.rig.manager.ai.is_running() && !self.rig.manager.ai.queue_ready() {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("the replies never finished");
    }

    fn ai(&self) -> &ai::Assistant {
        &self.rig.manager.ai
    }

    fn texts_sent(&self) -> Vec<String> {
        self.provider
            .requests
            .lock()
            .unwrap()
            .iter()
            .map(|request| request.messages.last().unwrap().content.clone())
            .collect()
    }
}

fn users(ai: &ai::Assistant) -> Vec<String> {
    ai.turns
        .iter()
        .filter_map(|turn| match turn {
            Turn::User(text) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_message_typed_while_a_reply_runs_is_queued_and_sent_when_it_ends() {
    let mut q = queueing(
        "ai-queue-basic",
        vec![MockProvider::text(&["One."]), MockProvider::text(&["Two."])],
    );
    q.send("first");
    assert!(q.ai().is_running());
    q.send("second");
    assert!(q.ai().is_running());
    assert_eq!(q.ai().queue.len(), 1);
    assert!(q.ai().input.is_empty(), "the box was emptied");
    assert!(!q.ai().queue_held);
    q.finish();
    assert_eq!(users(q.ai()), ["first", "second"]);
    assert!(q.ai().queue.is_empty());
    let sent = q.texts_sent();
    assert_eq!(sent.len(), 2);
    assert!(sent[1].contains("second"), "{sent:?}");
}

#[test]
fn queued_messages_go_in_order_and_keep_their_mode() {
    let mut q = queueing(
        "ai-queue-order",
        vec![MockProvider::text(&["One."]), MockProvider::text(&["Two."])],
    );
    q.rig.manager.ai.queue = vec![
        ai::Queued {
            text: "one".to_owned(),
            images: Vec::new(),
            mode: Mode::Ask,
        },
        ai::Queued {
            text: "two".to_owned(),
            images: Vec::new(),
            mode: Mode::Plan,
        },
    ];
    q.finish();
    assert_eq!(users(q.ai()), ["one", "two"]);
    let modes: Vec<Mode> = q
        .ai()
        .turns
        .iter()
        .filter_map(|turn| match turn {
            Turn::Assistant { mode, .. } => Some(*mode),
            _ => None,
        })
        .collect();
    assert_eq!(modes, [Mode::Ask, Mode::Plan]);
    assert_eq!(q.ai().mode, Mode::Plan);
}

#[test]
fn stop_keeps_the_queue_and_send_with_an_empty_box_goes_on() {
    let mut q = queueing("ai-queue-stop", vec![MockProvider::text(&["Two."])]);
    q.send("first");
    q.send("second");
    q.action(PanelAction::Stop);
    assert!(!q.ai().is_running());
    // The stopped message is back in the box (it was empty) and the queue waits.
    assert_eq!(q.ai().input, "first");
    assert_eq!(q.ai().queue.len(), 1);
    assert!(q.ai().queue_held);
    q.rig.frame();
    assert!(
        !q.ai().is_running(),
        "a held queue does not go on by itself"
    );
    q.rig.manager.ai.input.clear();
    q.action(PanelAction::Send);
    assert!(q.ai().is_running(), "Send with an empty box goes on");
    q.finish();
    assert_eq!(users(q.ai()), ["second"]);
}

#[test]
fn an_error_holds_the_queue_and_keeps_both_messages() {
    let mut q = queueing(
        "ai-queue-error",
        vec![
            Err(LlmError::auth("bad key")),
            MockProvider::text(&["Fine."]),
        ],
    );
    q.send("first");
    // Typed while the request ran.
    q.rig.manager.ai.input = "draft".to_owned();
    q.open.store(true, std::sync::atomic::Ordering::Relaxed);
    for _ in 0..400 {
        q.rig.frame();
        if !q.ai().is_running() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(q.ai().notice.as_ref().is_some_and(|notice| notice.error));
    assert_eq!(q.ai().input, "draft");
    assert_eq!(q.ai().queue.len(), 1);
    assert_eq!(
        q.ai().queue[0].text,
        "first",
        "the failed message is the front"
    );
    assert!(q.ai().queue_held);
    q.rig.frame();
    assert!(!q.ai().is_running());
    assert_eq!(q.provider.requests.lock().unwrap().len(), 1);
}

#[test]
fn the_queue_waits_for_a_proposal_and_goes_on_after_discard() {
    let mut q = queueing("ai-queue-proposal", vec![MockProvider::text(&["Done."])]);
    q.open.store(true, std::sync::atomic::Ordering::Relaxed);
    let base = source(&q.rig);
    ask(&mut q.rig, script_reply(&format!("{base}plot(open)\n")));
    assert!(q.ai().proposal.is_some());
    q.send("next");
    q.rig.frame();
    assert!(!q.ai().is_running(), "the change would be dropped");
    assert_eq!(q.ai().queue.len(), 1);
    assert!(q.ai().proposal.is_some());
    q.action(PanelAction::Discard);
    q.finish();
    assert!(q.ai().queue.is_empty());
    assert!(users(q.ai()).contains(&"next".to_owned()));
}

#[test]
fn the_cross_removes_a_queued_message() {
    let mut q = queueing("ai-queue-cross", vec![MockProvider::text(&["One."])]);
    q.send("first");
    q.send("second");
    q.send("third");
    assert_eq!(q.ai().queue.len(), 2);
    q.action(PanelAction::Unqueue(0));
    assert_eq!(q.ai().queue.len(), 1);
    assert_eq!(q.ai().queue[0].text, "third");
    q.action(PanelAction::Unqueue(7));
    assert_eq!(q.ai().queue.len(), 1, "an index that is gone does nothing");
}

#[test]
fn slash_new_starts_a_draft_and_is_refused_while_running() {
    let mut q = queueing("ai-slash-new", vec![MockProvider::text(&["One."])]);
    q.send("first");
    q.send("/new");
    assert!(q.ai().is_running());
    assert_eq!(q.ai().input, "/new", "the text stays");
    assert!(
        q.ai()
            .notice
            .as_ref()
            .is_some_and(|notice| notice.text.contains("Stop the reply"))
    );
    q.finish();
    assert!(q.ai().chat_id.is_some());
    q.rig.manager.ai.notice = None;
    q.send("/new");
    assert!(q.ai().turns.is_empty());
    assert!(q.ai().chat_id.is_none());
    assert!(q.ai().input.is_empty());
    assert!(q.ai().queue.is_empty());
    assert_eq!(q.ai().chats.chats.len(), 1, "the old chat is still saved");
}

#[test]
fn an_unknown_command_stays_in_the_box_with_the_available_ones() {
    let mut q = queueing("ai-slash-unknown", Vec::new());
    q.send("/dispatch find things");
    let notice = q.ai().notice.clone().expect("a notice");
    assert!(!notice.error);
    assert_eq!(notice.text, "Unknown command. Available: /new");
    assert_eq!(q.ai().input, "/dispatch find things");
    assert!(q.ai().queue.is_empty() && !q.ai().is_running());
}

/// Claude Code as the backend, in memory only (the panel's next reload from the store would undo it
/// otherwise), with no CLI to be found.
fn claude_code(rig: &mut Rig) {
    let prefs = &mut rig.manager.ai.prefs;
    prefs.pine_backend = PineBackend::ClaudeCode;
    prefs.claude_code_path = Some("/no/such/claude".to_owned());
    rig.manager.ai.prefs_loaded_at = Some(std::time::Instant::now());
}

/// Six exchanges, as a chat that has gone on a while.
fn long_chat(rig: &mut Rig) {
    rig.manager.ai.turns = (0..6)
        .flat_map(|n| {
            [
                Turn::User(format!("question {n}")),
                Turn::Assistant {
                    text: format!("answer {n}"),
                    mode: Mode::Ask,
                },
            ]
        })
        .collect();
}

fn heavy_usage() -> crate::model::copilot::UsageTotals {
    let mut usage = crate::model::copilot::UsageTotals::default();
    usage.add(&crate::model::copilot::TurnUsage {
        models: Vec::new(),
        context: crate::model::copilot::AUTO_COMPACT_TOKENS + 1,
        window: 1_000_000,
    });
    usage
}

/// The summary job's stand-in for Claude Code: answers once the gate opens, or fails, or waits
/// for the stop.
struct Summariser {
    answer: Option<Result<&'static str, LlmError>>,
    open: Arc<std::sync::atomic::AtomicBool>,
}

impl crate::service::llm::backend::AgentBackend for Summariser {
    fn run_turn(
        &self,
        _turn: crate::service::llm::backend::AgentTurn,
        cancel: &std::sync::atomic::AtomicBool,
        emit: &mut dyn FnMut(crate::model::copilot::AgentEvent),
    ) -> Result<(), LlmError> {
        use std::sync::atomic::Ordering::Relaxed;
        while !self.open.load(Relaxed) {
            if cancel.load(Relaxed) {
                return Err(LlmError::Cancelled);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        match self.answer.clone() {
            Some(Ok(text)) => {
                emit(crate::model::copilot::AgentEvent::TextDelta(
                    text.to_owned(),
                ));
                Ok(())
            }
            Some(Err(error)) => Err(error),
            None => loop {
                if cancel.load(Relaxed) {
                    return Err(LlmError::Cancelled);
                }
                std::thread::sleep(Duration::from_millis(2));
            },
        }
    }
}

/// Makes the summary job answer `answer` (never, for none) once the returned gate is opened.
fn summariser(
    rig: &mut Rig,
    answer: Option<Result<&'static str, LlmError>>,
) -> Arc<std::sync::atomic::AtomicBool> {
    let open = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let gate = open.clone();
    rig.manager.ai.compact_backend = Some(Arc::new(move || {
        Box::new(Summariser {
            answer: answer.clone(),
            open: gate.clone(),
        })
    }));
    open
}

fn frames_until(rig: &mut Rig, done: impl Fn(&Rig) -> bool) {
    for _ in 0..600 {
        rig.frame();
        if done(rig) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    panic!("it never happened");
}

fn send(rig: &mut Rig, text: &str) {
    rig.manager.ai.input = text.to_owned();
    rig.manager.cmds.push(Cmd::Ai(PanelAction::Send));
    rig.frame();
}

#[test]
fn slash_compact_inserts_the_marker() {
    let mut rig = Rig::new("ai-compact");
    open_panel(&mut rig);
    claude_code(&mut rig);
    long_chat(&mut rig);
    let open = summariser(&mut rig, Some(Ok("Gist.")));
    send(&mut rig, "/compact");
    assert!(rig.manager.ai.compaction.is_some(), "the job runs");
    assert!(rig.manager.ai.is_busy());
    assert!(rig.manager.ai.input.is_empty());
    // It draws while it runs, at the small size.
    rig.screen = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(700.0, 420.0),
    ));
    rig.frame();
    open.store(true, std::sync::atomic::Ordering::Relaxed);
    frames_until(&mut rig, |rig| rig.manager.ai.compaction.is_none());
    let turns = &rig.manager.ai.turns;
    assert_eq!(turns.len(), 13);
    assert_eq!(turns[8], Turn::Summary("Gist.".to_owned()));
    assert!(matches!(&turns[9], Turn::User(text) if text == "question 4"));
    // The next request starts with the summary.
    let messages = super::prompt::build_messages(turns, "src", "next", &[]);
    assert!(
        messages[0]
            .content
            .starts_with("Summary of the earlier conversation (from degenview):\nGist.\n\n"),
        "{}",
        messages[0].content
    );
    assert_eq!(
        messages.len(),
        5,
        "the summary, then the last two exchanges and the request"
    );
    rig.frame();
}

#[test]
fn a_long_context_compacts_before_the_next_message_is_sent() {
    let mut rig = Rig::new("ai-compact-auto");
    open_panel(&mut rig);
    claude_code(&mut rig);
    long_chat(&mut rig);
    rig.manager.ai.usage = heavy_usage();
    let open = summariser(&mut rig, Some(Ok("Gist.")));
    rig.manager.ai.queue = vec![ai::Queued {
        text: "next".to_owned(),
        images: Vec::new(),
        mode: Mode::Ask,
    }];
    rig.frame();
    assert!(rig.manager.ai.compaction.is_some());
    assert!(
        !rig.manager.ai.is_running(),
        "the message waits for the summary"
    );
    assert_eq!(rig.manager.ai.queue.len(), 1);
    open.store(true, std::sync::atomic::Ordering::Relaxed);
    frames_until(&mut rig, |rig| rig.manager.ai.compaction.is_none());
    assert!(
        rig.manager
            .ai
            .turns
            .iter()
            .any(|turn| matches!(turn, Turn::Summary(_)))
    );
    assert_eq!(rig.manager.ai.usage.context(), 0);
    // Then it went on to send (and could not start here: there is no Claude Code to run), without
    // losing the message.
    assert_eq!(rig.manager.ai.queue.len(), 1);
    assert_eq!(rig.manager.ai.queue[0].text, "next");
}

#[test]
fn a_failed_summary_changes_nothing_and_holds_the_queue() {
    let mut rig = Rig::new("ai-compact-fails");
    open_panel(&mut rig);
    claude_code(&mut rig);
    long_chat(&mut rig);
    rig.manager.ai.usage = heavy_usage();
    let before = rig.manager.ai.turns.clone();
    let open = summariser(&mut rig, Some(Err(LlmError::Protocol("x".to_owned()))));
    open.store(true, std::sync::atomic::Ordering::Relaxed);
    rig.manager.ai.queue = vec![ai::Queued {
        text: "next".to_owned(),
        images: Vec::new(),
        mode: Mode::Ask,
    }];
    frames_until(&mut rig, |rig| {
        rig.manager.ai.compaction.is_none() && rig.manager.ai.notice.is_some()
    });
    assert!(rig.manager.ai.notice.as_ref().unwrap().error);
    assert_eq!(rig.manager.ai.turns, before);
    assert!(rig.manager.ai.queue_held);
    assert_eq!(rig.manager.ai.queue.len(), 1);
    rig.frame();
    assert!(rig.manager.ai.compaction.is_none(), "held: no second try");
}

#[test]
fn a_locate_failure_holds_the_queue() {
    let mut rig = Rig::new("ai-compact-locate");
    open_panel(&mut rig);
    claude_code(&mut rig);
    long_chat(&mut rig);
    rig.manager.ai.usage = heavy_usage();
    rig.manager.ai.queue = vec![ai::Queued {
        text: "next".to_owned(),
        images: Vec::new(),
        mode: Mode::Ask,
    }];
    rig.frame();
    assert!(rig.manager.ai.compaction.is_none());
    assert!(rig.manager.ai.notice.as_ref().is_some_and(|n| n.error));
    assert!(
        rig.manager.ai.queue_held,
        "the CLI is not looked for every frame"
    );
    assert_eq!(rig.manager.ai.queue.len(), 1);
}

#[test]
fn stop_cancels_the_summary() {
    let mut rig = Rig::new("ai-compact-stop");
    open_panel(&mut rig);
    claude_code(&mut rig);
    long_chat(&mut rig);
    rig.manager.ai.usage = heavy_usage();
    let before = rig.manager.ai.turns.clone();
    summariser(&mut rig, None);
    rig.manager.ai.queue = vec![ai::Queued {
        text: "next".to_owned(),
        images: Vec::new(),
        mode: Mode::Ask,
    }];
    rig.frame();
    assert!(rig.manager.ai.compaction.is_some());
    rig.manager.cmds.push(Cmd::Ai(PanelAction::Stop));
    rig.frame();
    assert!(rig.manager.ai.compaction.is_none());
    assert!(!rig.manager.ai.is_busy());
    assert_eq!(rig.manager.ai.turns, before);
    // The message waits for Send; it does not start the same summary again.
    assert!(rig.manager.ai.queue_held);
    rig.frame();
    assert!(rig.manager.ai.compaction.is_none());
}

#[test]
fn slash_compact_on_the_api_path_explains() {
    let mut rig = Rig::new("ai-compact-api");
    open_panel(&mut rig);
    long_chat(&mut rig);
    send(&mut rig, "/compact");
    let notice = rig.manager.ai.notice.clone().expect("a notice");
    assert!(
        notice.text.starts_with("/compact needs Claude Code"),
        "{}",
        notice.text
    );
    assert!(rig.manager.ai.input.is_empty());
    assert!(rig.manager.ai.queue.is_empty());
    assert!(rig.manager.ai.compaction.is_none());
}

#[test]
fn nothing_to_compact_says_so() {
    let mut rig = Rig::new("ai-compact-nothing");
    open_panel(&mut rig);
    claude_code(&mut rig);
    send(&mut rig, "/compact");
    let notice = rig.manager.ai.notice.clone().expect("a notice");
    assert_eq!(notice.text, "Nothing to compact yet.");
    assert!(rig.manager.ai.compaction.is_none());
}

#[test]
fn a_chat_with_a_summary_is_saved_and_comes_back() {
    let mut rig = Rig::new("ai-compact-saved");
    open_panel(&mut rig);
    ask_in(&mut rig, Mode::Ask, MockProvider::text(&["One."]));
    let id = rig.manager.ai.chat_id.clone().expect("a saved chat");
    rig.manager
        .ai
        .turns
        .insert(2, Turn::Summary("Gist.".to_owned()));
    rig.manager.ai_save_chat();
    let chat = store::load(&rig.shared, &id).unwrap();
    assert!(matches!(&chat.turns[2], super::history::Stored::Summary { text } if text == "Gist."));
    assert!(matches!(chat.turns()[2], Turn::Summary(_)));
}

fn pick_of(rig: &Rig, id: &str) -> crate::model::copilot::Pick {
    store::load(&rig.shared, id).unwrap().pick()
}

#[test]
fn the_model_and_effort_are_kept_per_chat() {
    use crate::model::copilot::{Effort, Pick};
    let mut rig = Rig::new("ai-pick");
    open_panel(&mut rig);
    // Chat 1 is asked with Opus at Max.
    rig.manager
        .cmds
        .push(Cmd::Ai(PanelAction::SetClaudeModel("opus".into())));
    rig.frame();
    rig.manager
        .cmds
        .push(Cmd::Ai(PanelAction::SetEffort(Some(Effort::Max))));
    rig.frame();
    ask_in(&mut rig, Mode::Ask, MockProvider::text(&["One."]));
    let first = rig.manager.ai.chat_id.clone().unwrap();
    let chosen = Pick {
        model: Some("opus".to_owned()),
        effort: Some(Effort::Max),
    };
    assert_eq!(pick_of(&rig, &first), chosen);
    // What the request asks the CLI for: `--model opus --effort max`.
    rig.manager.ai.prefs.pine_backend = PineBackend::ClaudeCode;
    assert_eq!(
        rig.manager.ai_cli_model(Mode::Ask),
        ("opus".to_owned(), Some(Effort::Max))
    );
    // The model chosen in the menu is also the default of the chats that follow; the effort is not.
    rig.manager.cmds.push(Cmd::Ai(PanelAction::NewChat));
    rig.frame();
    assert_eq!(rig.manager.ai.pick, Pick::default());
    assert_eq!(rig.manager.ai.effective_model(), "opus");
    assert!(rig.manager.ai_setup().effort.is_none());
    // A second chat picks Haiku; the first keeps Opus and Max.
    rig.manager
        .cmds
        .push(Cmd::Ai(PanelAction::SetClaudeModel("haiku".into())));
    rig.frame();
    ask_in(&mut rig, Mode::Ask, MockProvider::text(&["Two."]));
    let second = rig.manager.ai.chat_id.clone().unwrap();
    assert_eq!(pick_of(&rig, &second).model.as_deref(), Some("haiku"));
    assert_eq!(pick_of(&rig, &first), chosen);
    // Reopening chat 1 restores its pick, and the panel says so.
    rig.manager
        .cmds
        .push(Cmd::Ai(PanelAction::OpenChat(first.clone())));
    rig.frame();
    assert_eq!(rig.manager.ai.pick, chosen);
    let setup = rig.manager.ai_setup();
    assert_eq!(setup.claude_model, "opus");
    assert_eq!(setup.effort, Some(Effort::Max));
    // Changing the effort of the open chat saves it with that chat only.
    rig.manager
        .cmds
        .push(Cmd::Ai(PanelAction::SetEffort(Some(Effort::Low))));
    rig.frame();
    assert_eq!(pick_of(&rig, &first).effort, Some(Effort::Low));
    assert_eq!(pick_of(&rig, &second).effort, None);
}

#[test]
fn a_drafts_pick_is_saved_with_its_first_message() {
    use crate::model::copilot::Effort;
    let mut rig = Rig::new("ai-pick-draft");
    open_panel(&mut rig);
    rig.manager
        .cmds
        .push(Cmd::Ai(PanelAction::SetEffort(Some(Effort::High))));
    rig.frame();
    assert!(rig.manager.ai.chat_id.is_none());
    assert!(
        rig.manager.ai.chats.chats.is_empty(),
        "nothing saved for a draft"
    );
    rig.manager
        .cmds
        .push(Cmd::Ai(PanelAction::SetClaudeModel("sonnet".into())));
    rig.frame();
    assert!(rig.manager.ai.chats.chats.is_empty());
    ask_in(&mut rig, Mode::Ask, MockProvider::text(&["Hi."]));
    let id = rig.manager.ai.chat_id.clone().unwrap();
    let pick = pick_of(&rig, &id);
    assert_eq!(pick.model.as_deref(), Some("sonnet"));
    assert_eq!(pick.effort, Some(Effort::High));
}

#[test]
fn a_saved_chat_with_an_unknown_effort_opens_with_auto() {
    let mut rig = Rig::new("ai-pick-unknown");
    open_panel(&mut rig);
    let script = script_of(&rig);
    store::create(
        &rig.shared,
        "old",
        &script,
        Pending {
            text: "q".to_owned(),
            mode: Mode::Ask,
            started_ms: 1,
        },
        1,
        &crate::model::copilot::Pick::default(),
    );
    {
        let guard = rig.shared.lock().unwrap();
        let mut value: serde_json::Value = guard.setting(super::history::KEY).unwrap();
        value["chats"][0]["effort"] = serde_json::json!("turbo");
        value["chats"][0]["pending"] = serde_json::Value::Null;
        value["chats"][0]["turns"] = serde_json::json!([{"role": "user", "text": "q"}]);
        guard.set_setting(super::history::KEY, &value).unwrap();
    }
    rig.manager
        .cmds
        .push(Cmd::Ai(PanelAction::OpenChat("old".into())));
    rig.frame();
    assert_eq!(rig.manager.ai.chat_id.as_deref(), Some("old"));
    assert_eq!(rig.manager.ai.pick.effort, None);
    assert!(rig.manager.ai_setup().effort.is_none());
}

#[test]
fn the_effort_chip_is_hidden_for_haiku_and_on_the_api_path() {
    let mut rig = Rig::new("ai-pick-chip");
    rig.screen = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(1100.0, 600.0),
    ));
    open_panel(&mut rig);
    let chip = |rig: &Rig| {
        rig.ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("ai-effort-chip")))
    };
    // The API path has no effort.
    assert!(!rig.manager.ai_setup().effort_applies);
    rig.manager
        .cmds
        .push(Cmd::Ai(PanelAction::SetClaudeModel("auto".into())));
    rig.frame();
    rig.frame();
    assert!(rig.manager.ai_setup().effort_applies);
    assert!(chip(&rig).is_some(), "Auto takes an effort");
    rig.ctx
        .data_mut(|d| d.remove::<egui::Rect>(egui::Id::unique("ai-effort-chip")));
    rig.manager
        .cmds
        .push(Cmd::Ai(PanelAction::SetClaudeModel("haiku".into())));
    rig.frame();
    rig.ctx
        .data_mut(|d| d.remove::<egui::Rect>(egui::Id::unique("ai-effort-chip")));
    rig.frame();
    assert!(!rig.manager.ai_setup().effort_applies);
    assert!(chip(&rig).is_none(), "Haiku has no effort chip");
}

#[test]
fn the_assistant_can_profile_its_draft_on_the_preview_bars_in_ask_mode_too() {
    let mut rig = Rig::new("ai-agent-profile");
    open_panel(&mut rig);
    if rig
        .manager
        .preview
        .debug_feed(crate::clock::now_ms(), false)
        .is_none()
    {
        // The preview has not loaded bars in this rig; the tool says so instead (covered in ai_profile).
        return;
    }
    let before = source(&rig);
    let turns = vec![
        Ok(Scripted::call("p1", "profile", serde_json::json!({}))),
        Ok(Scripted::say("Line 5 takes most of the time.")),
    ];
    ask_with_tools(&mut rig, Mode::Ask, turns);
    let ai::Entry::Tool(step) = &rig.manager.ai.steps[0] else {
        panic!("a tool step");
    };
    let outcome = step.outcome.as_ref().expect("it ran");
    assert!(outcome.ok, "{}", outcome.detail);
    assert!(outcome.summary.starts_with("Profiled the draft"));
    assert!(outcome.detail.contains("Hottest lines"));
    assert_eq!(source(&rig), before);
    assert!(rig.manager.ai.proposal.is_none());
    rig.frame();
}

fn plan_turns() -> Vec<Result<Scripted, LlmError>> {
    vec![
        Ok(Scripted::call("r1", "read_script", serde_json::json!({}))),
        Ok(Scripted::call(
            "p1",
            "submit_plan",
            serde_json::json!({
                "summary": "The script has no comment at the top.",
                "steps": [
                    {"title": "Add a comment", "detail": "Say what the script is for.", "lines": "1"},
                    {"title": "Check it compiles", "detail": "Compile the result."},
                ],
                "expected_effect": "No change in behaviour."
            }),
        )),
    ]
}

#[test]
fn a_plan_is_shown_with_its_card_and_changes_nothing() {
    let mut rig = Rig::new("ai-plan-card");
    rig.screen = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(700.0, 420.0),
    ));
    open_panel(&mut rig);
    let before = source(&rig);
    ask_with_tools(&mut rig, Mode::Plan, plan_turns());
    let plan = rig.manager.ai.plan.clone().expect("a plan");
    assert_eq!(plan.steps.len(), 2);
    assert_eq!(source(&rig), before);
    assert!(rig.manager.ai.proposal.is_none());
    // The mode cannot be switched under it.
    assert!(!rig.manager.ai.set_mode(Mode::Edit));
    rig.frame();
    rig.frame();
}

#[test]
fn approving_a_plan_switches_to_edit_asks_for_it_and_the_plan_stays_in_the_conversation() {
    let mut rig = Rig::new("ai-plan-approve");
    open_panel(&mut rig);
    ask_with_tools(&mut rig, Mode::Plan, plan_turns());
    rig.manager.cmds.push(Cmd::Ai(PanelAction::ApprovePlan));
    rig.frame();
    // The test key store is empty, so the request itself is refused; what matters is that it was
    // made as an Edit request carrying the implement message, with the plan in the history.
    assert!(rig.manager.ai.plan.is_none());
    assert_eq!(rig.manager.ai.mode, Mode::Edit);
    assert_eq!(rig.manager.ai.input, super::prompt::IMPLEMENT_MESSAGE);
    assert!(rig.manager.ai.notice.as_ref().unwrap().error);
    assert!(matches!(
        rig.manager.ai.turns.last(),
        Some(super::prompt::Turn::Assistant { text, mode: Mode::Plan }) if text.contains("**Add a comment**")
    ));
    // The implementing request then edits the draft as any Edit request does.
    let before = source(&rig);
    let first = before.lines().next().unwrap().to_owned();
    ask_with_tools(
        &mut rig,
        Mode::Edit,
        vec![
            Ok(Scripted::call(
                "e1",
                "edit_script",
                serde_json::json!({"old": first, "new": format!("// A script.\n{first}")}),
            )),
            Ok(Scripted::say("Added the comment.")),
        ],
    );
    assert_eq!(source(&rig), before);
    rig.manager.cmds.push(Cmd::Ai(PanelAction::Accept));
    rig.frame();
    assert!(source(&rig).starts_with("// A script.\n"));
}

#[test]
fn revising_a_plan_puts_the_cursor_in_the_box_and_discarding_drops_it() {
    let mut rig = Rig::new("ai-plan-revise");
    open_panel(&mut rig);
    ask_with_tools(&mut rig, Mode::Plan, plan_turns());
    rig.manager.cmds.push(Cmd::Ai(PanelAction::RevisePlan));
    rig.frame();
    assert!(rig.manager.ai.plan.is_none());
    assert_eq!(
        rig.manager.ai.mode,
        Mode::Plan,
        "revising stays in Plan mode"
    );
    assert!(rig.manager.ai.input.starts_with("Revise the plan: "));
    ask_with_tools(&mut rig, Mode::Plan, plan_turns());
    rig.manager.cmds.push(Cmd::Ai(PanelAction::DiscardPlan));
    rig.frame();
    assert!(rig.manager.ai.plan.is_none());
    assert!(rig.manager.ai.set_mode(Mode::Ask));
}

#[test]
fn approving_with_no_plan_waiting_does_nothing() {
    let mut rig = Rig::new("ai-plan-none");
    open_panel(&mut rig);
    rig.manager.cmds.push(Cmd::Ai(PanelAction::ApprovePlan));
    rig.frame();
    assert_eq!(rig.manager.ai.mode, Mode::Ask);
    assert!(rig.manager.ai.notice.is_none());
}

fn transcript_at_end(rig: &Rig) -> bool {
    rig.ctx
        .data(|data| data.get_temp(egui::Id::unique("ai-transcript-at-end")))
        .expect("the transcript was drawn")
}

#[test]
fn a_new_plan_or_proposal_scrolls_into_view_so_its_buttons_can_be_pressed() {
    let mut rig = Rig::new("ai-scroll-end");
    rig.screen = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(700.0, 520.0),
    ));
    open_panel(&mut rig);
    ask_with_tools(&mut rig, Mode::Plan, plan_turns());
    wait_for_request(&mut rig);
    // The transcript scrolls over a few frames.
    for _ in 0..40 {
        rig.frame();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(transcript_at_end(&rig), "the plan card is below the fold");
    rig.manager.ai.clear();
    let before = source(&rig);
    ask(
        &mut rig,
        script_reply(&format!("{before}// by the assistant\n")),
    );
    wait_for_request(&mut rig);
    for _ in 0..40 {
        rig.frame();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        transcript_at_end(&rig),
        "the proposal card is below the fold"
    );
}

// MARK: Auto

fn set_auto(rig: &mut Rig, on: bool) {
    rig.manager.cmds.push(Cmd::Ai(PanelAction::SetAuto(on)));
    rig.frame();
}

/// An edit that adds a comment line at the top: clean, and it compiles.
fn comment_edit(rig: &Rig) -> Scripted {
    let first = source(rig).lines().next().unwrap().to_owned();
    Scripted::call(
        "e1",
        "edit_script",
        serde_json::json!({"old": first, "new": format!("// auto\n{first}")}),
    )
}

#[test]
fn manual_is_the_default_and_keeps_the_review_card() {
    let mut rig = Rig::new("ai-manual-default");
    open_panel(&mut rig);
    assert!(!rig.manager.ai.prefs.auto_apply);
    let before = source(&rig);
    let turns = vec![Ok(comment_edit(&rig)), Ok(Scripted::say("Done."))];
    ask_with_tools(&mut rig, Mode::Edit, turns);
    assert_eq!(source(&rig), before);
    assert!(rig.manager.ai.proposal.is_some());
}

#[test]
fn auto_applies_a_clean_change_and_one_undo_brings_the_script_back() {
    let mut rig = Rig::new("ai-auto-apply");
    open_panel(&mut rig);
    set_auto(&mut rig, true);
    let before = source(&rig);
    let turns = vec![
        Ok(comment_edit(&rig)),
        Ok(Scripted::say("Added a comment.")),
    ];
    ask_with_tools(&mut rig, Mode::Edit, turns);
    rig.frame();
    assert!(source(&rig).starts_with("// auto\n"));
    assert!(rig.manager.ai.proposal.is_none());
    let notice = rig.manager.ai.notice.clone().expect("a notice");
    assert!(!notice.error);
    assert!(
        notice.text.starts_with("Applied automatically"),
        "{}",
        notice.text
    );
    assert!(notice.text.contains("Undo"));
    // It is applied to the editor, not saved.
    assert!(rig.manager.open.as_ref().unwrap().editor.is_dirty());
    rig.frame();
    rig.frame_with(vec![egui::Event::Key {
        key: egui::Key::Z,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::COMMAND,
    }]);
    assert_eq!(
        source(&rig),
        before,
        "one undo brings back the whole change"
    );
}

#[test]
fn auto_holds_a_result_that_does_not_compile() {
    let mut rig = Rig::new("ai-auto-errors");
    open_panel(&mut rig);
    set_auto(&mut rig, true);
    let before = source(&rig);
    let turns = vec![
        Ok(Scripted::call(
            "e1",
            "edit_script",
            serde_json::json!({"old": "plot(value)", "new": "plot(value"}),
        )),
        Ok(Scripted::say("Changed the plot.")),
    ];
    ask_with_tools(&mut rig, Mode::Edit, turns);
    rig.frame();
    assert_eq!(source(&rig), before, "nothing was applied");
    let proposal = rig.manager.ai.proposal.clone().expect("held for review");
    assert!(proposal.errors > 0);
    let note = proposal.note.unwrap();
    assert!(
        note.starts_with("Not applied automatically: it has"),
        "{note}"
    );
}

#[test]
fn auto_holds_a_request_that_did_not_finish() {
    let mut rig = Rig::new("ai-auto-incomplete");
    open_panel(&mut rig);
    set_auto(&mut rig, true);
    let before = source(&rig);
    let turns = vec![
        Ok(comment_edit(&rig)),
        Err(LlmError::rate_limited("slow down")),
    ];
    ask_with_tools(&mut rig, Mode::Edit, turns);
    rig.frame();
    assert_eq!(source(&rig), before);
    let note = rig.manager.ai.proposal.clone().unwrap().note.unwrap();
    assert!(note.starts_with("Incomplete"), "{note}");
    assert!(
        note.ends_with("Not applied automatically: it did not finish."),
        "{note}"
    );
}

#[test]
fn auto_does_not_overwrite_text_typed_while_the_assistant_worked() {
    let mut rig = Rig::new("ai-auto-typed");
    open_panel(&mut rig);
    set_auto(&mut rig, true);
    let turns = vec![Ok(comment_edit(&rig)), Ok(Scripted::say("Done."))];
    begin_with_tools(&mut rig, Mode::Edit, turns);
    let typed = format!("{}// typed meanwhile\n", source(&rig));
    rig.set_source(&typed);
    wait_for_request(&mut rig);
    rig.frame();
    assert_eq!(source(&rig), typed);
    let note = rig.manager.ai.proposal.clone().expect("held").note.unwrap();
    assert!(
        note.contains("the script changed while the assistant worked"),
        "{note}"
    );
}

#[test]
fn auto_leaves_ask_and_plan_alone() {
    let mut rig = Rig::new("ai-auto-ask-plan");
    open_panel(&mut rig);
    set_auto(&mut rig, true);
    let before = source(&rig);
    ask_in(
        &mut rig,
        Mode::Ask,
        script_reply(&format!("{before}// x\n")),
    );
    assert_eq!(source(&rig), before);
    assert!(rig.manager.ai.proposal.is_none());
    ask_with_tools(&mut rig, Mode::Plan, plan_turns());
    assert_eq!(source(&rig), before);
    assert!(rig.manager.ai.plan.is_some());
}

#[test]
fn an_approved_plan_ends_applied_when_auto_is_on() {
    let mut rig = Rig::new("ai-auto-plan");
    open_panel(&mut rig);
    set_auto(&mut rig, true);
    ask_with_tools(&mut rig, Mode::Plan, plan_turns());
    rig.manager.cmds.push(Cmd::Ai(PanelAction::ApprovePlan));
    rig.frame();
    assert_eq!(rig.manager.ai.mode, Mode::Edit);
    // The implementing request (the test key store is empty, so the real one is refused).
    let turns = vec![
        Ok(comment_edit(&rig)),
        Ok(Scripted::say("Added the comment.")),
    ];
    ask_with_tools(&mut rig, Mode::Edit, turns);
    rig.frame();
    assert!(source(&rig).starts_with("// auto\n"));
}

#[test]
fn the_switch_is_saved_on_this_mac_and_survives_a_reload() {
    let mut rig = Rig::new("ai-auto-saved");
    open_panel(&mut rig);
    set_auto(&mut rig, true);
    let saved = AiPrefs::load(&rig.shared.lock().unwrap());
    assert!(saved.auto_apply);
    // Another read of the store (the host does this every second and a half) keeps it.
    rig.manager.ai.prefs = AiPrefs::load(&rig.shared.lock().unwrap());
    assert!(rig.manager.ai.prefs.auto_apply);
    set_auto(&mut rig, false);
    assert!(!AiPrefs::load(&rig.shared.lock().unwrap()).auto_apply);
}

#[test]
fn the_switch_cannot_change_while_a_request_runs() {
    let mut rig = Rig::new("ai-auto-running");
    open_panel(&mut rig);
    let turns = vec![Ok(Scripted::say("thinking"))];
    begin_with_tools(&mut rig, Mode::Edit, turns);
    assert!(rig.manager.ai.is_running());
    let ctx = rig.ctx.clone();
    rig.manager.ai_action(PanelAction::SetAuto(true), &ctx);
    assert!(!rig.manager.ai.prefs.auto_apply);
    wait_for_request(&mut rig);
}

#[test]
fn the_switch_and_its_status_line_draw_in_a_small_panel() {
    let mut rig = Rig::new("ai-auto-draw");
    rig.screen = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(700.0, 420.0),
    ));
    open_panel(&mut rig);
    assert!(rig.manager.ai.set_mode(Mode::Edit));
    set_auto(&mut rig, true);
    rig.frame();
    rig.frame();
}

#[test]
fn a_file_edited_outside_makes_a_waiting_proposal_stale_instead_of_being_overwritten() {
    use std::time::{Duration, Instant};
    let mut rig = Rig::new("ai-outside-edit");
    open_panel(&mut rig);
    rig.manager.save_open();
    let before = source(&rig);
    ask(
        &mut rig,
        script_reply(&format!("{before}// by the assistant\n")),
    );
    assert!(rig.manager.ai.proposal.is_some());
    // Another tool rewrites the file, and the app picks it up.
    let id = rig.manager.open.as_ref().unwrap().id.clone();
    let path = rig
        .manager
        .script_store
        .as_mut()
        .unwrap()
        .file_path(&id)
        .unwrap()
        .unwrap();
    let outside = "//@version=6\nindicator(\"Outside\")\nplot(close)\n";
    std::fs::write(path, outside).unwrap();
    let t0 = Instant::now() + Duration::from_secs(10);
    let ctx = rig.ctx.clone();
    for ms in [0, 500, 1000] {
        let now = t0 + Duration::from_millis(ms);
        if rig.manager.external_scan_due(now) {
            rig.manager.refresh();
            rig.manager.reconcile_open(&ctx, now);
        }
    }
    assert_eq!(source(&rig), outside);
    // Applying the proposal now is refused, as it is when the person types: the outside edit stays.
    rig.manager.cmds.push(Cmd::Ai(PanelAction::Accept));
    rig.frame();
    assert_eq!(source(&rig), outside);
    assert!(rig.manager.ai.proposal.is_none());
    assert!(rig.manager.ai.notice.as_ref().unwrap().error);
}

#[test]
fn a_claude_code_run_logs_under_its_chat_id() {
    let root = std::env::temp_dir().join("degenview-pine-run-log-test");
    let path = super::host::run_log_path(&root, "abc-123", 0);
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.starts_with("abc-123-"), "{name}");
    assert!(name.ends_with(".ndjson"), "{name}");
    assert!(!name.contains("pine-studio"));
}

#[test]
fn copy_run_log_path_is_offered_only_for_the_open_chats_run() {
    let mut ai = super::Assistant::default();
    assert!(!ai.has_run_log(), "nothing ran yet");
    ai.run_log = Some(("abc".to_owned(), std::path::PathBuf::from("abc-1.ndjson")));
    assert!(!ai.has_run_log(), "a draft has no log");
    ai.chat_id = Some("xyz".to_owned());
    assert!(!ai.has_run_log(), "another chat's run");
    ai.chat_id = Some("abc".to_owned());
    assert!(ai.has_run_log());
    ai.run_log = None;
    assert!(!ai.has_run_log(), "a run that kept no log");
}

#[test]
fn copying_the_run_log_path_says_so_or_says_there_is_none() {
    let mut rig = Rig::new("ai-copy-run-log");
    open_panel(&mut rig);
    let ctx = egui::Context::default();
    let file = std::env::temp_dir().join("degenview-pine-copy-run-log.ndjson");
    std::fs::write(&file, "{}\n").unwrap();
    rig.manager.ai.chat_id = Some("abc".to_owned());
    rig.manager.ai.run_log = Some(("abc".to_owned(), file.clone()));
    rig.manager.ai_action(PanelAction::CopyRunLogPath, &ctx);
    let notice = rig.manager.ai.notice.take().expect("a notice");
    assert_eq!(notice.text, "Run log path copied.");
    std::fs::remove_file(&file).unwrap();
    rig.manager.ai_action(PanelAction::CopyRunLogPath, &ctx);
    let notice = rig.manager.ai.notice.take().expect("a notice");
    assert_eq!(notice.text, "This run kept no log.");
}
