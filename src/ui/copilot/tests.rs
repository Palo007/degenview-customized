use super::transcript::{self, query_of};
use super::*;
use crate::model::copilot::{
    AgentEvent, Effort, LimitNotice, LimitWindow, ModelOption, ModelUsage, Pick, TurnUsage,
    UsageTotals,
};
use crate::service::llm::backend::scripted;
use crate::ui::kit::{
    ASK_OTHER, ASK_SEND, ASK_SKIP, ask_rect_id, usage_banner_text, usage_table, working_label,
};
use crate::ui::render_tests::{Screen, gallery_dir};
use crate::ui::theme::{self, AppTheme};
use serde_json::json;

const WIDTH: f32 = 420.0;
const HEIGHT: f32 = 760.0;

/// A conversation: the question, then the first `events` of the scripted run, a second apart.
fn conversation(events: usize) -> (Transcript, i64) {
    let mut transcript = Transcript::default();
    transcript.push_user("What is the momentum on BTC?", 1000);
    let mut now = 1000;
    for (index, event) in scripted::events().into_iter().take(events).enumerate() {
        now = 1000 + index as i64 * 1000;
        transcript.apply(event, now);
    }
    (transcript, now)
}

fn run_frame(
    screen: &mut Screen,
    draft: &mut String,
    view: &View<'_>,
    events: Vec<egui::Event>,
) -> (Vec<Action>, egui::FullOutput) {
    let mut actions = Vec::new();
    let output = screen.run(events, |ui| {
        actions = show(ui, draft, &mut crate::ui::kit::Tray::default(), view);
    });
    (actions, output)
}

fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

static NO_PICK: Pick = Pick {
    model: None,
    effort: None,
};

fn no_picker() -> Picker<'static> {
    Picker {
        models: &[],
        pick: &NO_PICK,
        default_model: "sonnet",
        effort_supported: true,
    }
}

fn empty_view<'a>(transcript: &'a Transcript, running: bool) -> View<'a> {
    View {
        transcript,
        sessions: &[],
        current: None,
        running,
        queue: &[],
        compacting: false,
        notice: None,
        approval: None,
        picker: no_picker(),
        now_ms: 0,
        has_run_log: false,
    }
}

#[test]
fn working_label_counts_seconds_and_minutes() {
    assert_eq!(working_label(true, 400), "Working…");
    assert_eq!(working_label(true, 5_200), "Working… 5s");
    assert_eq!(working_label(false, 12_000), "Worked for 12s");
    assert_eq!(working_label(false, 125_000), "Worked for 2m 05s");
}

#[test]
fn the_apps_own_tools_read_as_words_and_others_are_left_alone() {
    use super::transcript::tool_label;
    assert_eq!(tool_label("degenview_get_candles"), "Market data");
    assert_eq!(tool_label("degenview_chart_features"), "Chart features");
    assert_eq!(tool_label("degenview_add_drawings"), "Draw on chart");
    assert_eq!(tool_label("degenview_delete_drawings"), "Delete drawings");
    assert_eq!(tool_label("get_candles"), "get_candles");
    assert_eq!(tool_label("Bash"), "Bash");
}

#[test]
fn a_helper_row_counts_its_calls_tokens_and_time() {
    use super::transcript::{elapsed_label, helper_stats};
    assert_eq!(helper_stats(0, 0, 4_000), "4s");
    assert_eq!(helper_stats(1, 900, 4_000), "1 call · 900 tok · 4s");
    assert_eq!(
        helper_stats(3, 5_414, 75_000),
        "3 calls · 5.4k tok · 1m 15s"
    );
    assert_eq!(elapsed_label(-5), "0s");
}

#[test]
fn the_chip_names_what_a_call_was_about() {
    use super::transcript::chip_of;
    assert_eq!(
        chip_of(
            "WebSearch",
            &json!({"query": "bitcoin  price\nnews", "x": "y"})
        )
        .as_deref(),
        Some("bitcoin price news")
    );
    assert_eq!(
        chip_of(
            "WebFetch",
            &json!({"prompt": "summarise", "url": "https://www.cnbc.com/a"})
        )
        .as_deref(),
        Some("https://www.cnbc.com/a")
    );
    assert_eq!(
        chip_of(
            "degenview_chart_features",
            &json!({"chart_id": "c1", "symbol": "BTCUSDT"})
        )
        .as_deref(),
        Some("BTCUSDT")
    );
    assert_eq!(chip_of("degenview_list_charts", &json!({})), None);
}

#[test]
fn a_query_is_the_first_text_argument() {
    assert_eq!(
        query_of(&json!({"limit": 5, "symbol": "BTCUSDT"})),
        Some("BTCUSDT")
    );
    assert_eq!(query_of(&json!({"limit": 5})), None);
    assert_eq!(query_of(&json!({"q": "  "})), None);
    assert_eq!(query_of(&json!("text")), None);
}

#[test]
fn a_missing_key_sends_the_user_to_settings_and_a_failure_does_not() {
    let config = LlmError::Config("Add your OpenAI API key in Settings ▸ AI.".into());
    assert_eq!(
        Notice::from_error(&config),
        Notice::NoModel("Add your OpenAI API key in Settings ▸ AI.".into())
    );
    assert!(matches!(
        Notice::from_error(&LlmError::auth("bad")),
        Notice::Failed(_)
    ));
}

#[test]
fn a_missing_or_signed_out_claude_code_sends_the_user_to_the_settings_card() {
    for error in [LlmError::NotInstalled, LlmError::SignedOut] {
        assert!(
            matches!(Notice::from_error(&error), Notice::SetUp(_)),
            "{error:?}"
        );
    }
}

#[test]
fn enter_sends_the_draft_and_shift_enter_does_not() {
    let mut screen = Screen::new(egui::vec2(WIDTH, HEIGHT));
    let transcript = Transcript::default();
    let mut draft = "  hello  ".to_owned();
    let view = empty_view(&transcript, false);
    // The first frame makes the field; focus it, then press the keys.
    run_frame(&mut screen, &mut draft, &view, Vec::new());
    screen
        .ctx
        .memory_mut(|memory| memory.request_focus(egui::Id::unique("copilot-input")));
    run_frame(&mut screen, &mut draft, &view, Vec::new());
    let (actions, _) = run_frame(
        &mut screen,
        &mut draft,
        &view,
        vec![key(egui::Key::Enter, egui::Modifiers::SHIFT)],
    );
    assert!(!actions.contains(&Action::Send("hello".into())));
    let (actions, _) = run_frame(
        &mut screen,
        &mut draft,
        &view,
        vec![key(egui::Key::Enter, egui::Modifiers::NONE)],
    );
    assert_eq!(actions, vec![Action::Send("hello".into())]);
}

struct Scene {
    name: &'static str,
    transcript: Transcript,
    running: bool,
    notice: Option<Notice>,
    now_ms: i64,
    draft: &'static str,
    /// A tool card to open, by the id of its part.
    open_tool: Option<u64>,
    /// Every helper card is open.
    open_helper: bool,
}

/// A turn with two helpers: a chart reader that is done and, unless `done`, a news scout still
/// searching.
fn helper_conversation(done: bool) -> (Transcript, i64) {
    let mut transcript = Transcript::default();
    transcript.push_user("What is BTC doing, and any news behind it?", 0);
    let mut at = 1_000;
    let mut apply = |transcript: &mut Transcript, event: AgentEvent| {
        at += 1_500;
        transcript.apply(event, at);
    };
    apply(&mut transcript, AgentEvent::RunStarted);
    apply(
        &mut transcript,
        AgentEvent::Model("claude-sonnet-5-5".into()),
    );
    apply(
        &mut transcript,
        AgentEvent::HelperStart {
            call_id: "h1".into(),
            agent: "chart-reader".into(),
            title: "Last 50 daily candles".into(),
            task: "Fetch the last 50 daily candles of BTCUSDT (chart_id 2) and report the high, low and last close, and the trend of the closes.".into(),
        },
    );
    apply(
        &mut transcript,
        AgentEvent::HelperModel {
            call_id: "h1".into(),
            model: "claude-haiku-5-5".into(),
        },
    );
    apply(
        &mut transcript,
        AgentEvent::SubToolStart {
            parent: "h1".into(),
            call_id: "c1".into(),
            name: "degenview_get_candles".into(),
            input: json!({"chart_id": "2", "count": 50, "symbol": "BTCUSDT"}),
        },
    );
    apply(
        &mut transcript,
        AgentEvent::ToolResult {
            call_id: "c1".into(),
            preview: "50 candles".into(),
            error: None,
        },
    );
    apply(
        &mut transcript,
        AgentEvent::HelperDone {
            call_id: "h1".into(),
            report: "High 67,120 (Nov 9), low 60,480 (Oct 17), last close 64,210. Closes rose 6.1% over the 50 bars.".into(),
            tokens: 5_414,
            tool_uses: 1,
        },
    );
    apply(
        &mut transcript,
        AgentEvent::ToolResult {
            call_id: "h1".into(),
            preview: "High 67,120".into(),
            error: None,
        },
    );
    apply(
        &mut transcript,
        AgentEvent::HelperStart {
            call_id: "h2".into(),
            agent: "news-scout".into(),
            title: "Bitcoin news this week".into(),
            task: "Find dated news about Bitcoin from the last 7 days with source URLs.".into(),
        },
    );
    apply(
        &mut transcript,
        AgentEvent::HelperModel {
            call_id: "h2".into(),
            model: "claude-haiku-5-5".into(),
        },
    );
    apply(
        &mut transcript,
        AgentEvent::SubToolStart {
            parent: "h2".into(),
            call_id: "c2".into(),
            name: "WebSearch".into(),
            input: json!({"query": "bitcoin news November 2026"}),
        },
    );
    if done {
        apply(
            &mut transcript,
            AgentEvent::ToolResult {
                call_id: "c2".into(),
                preview: "results".into(),
                error: None,
            },
        );
        apply(
            &mut transcript,
            AgentEvent::HelperDone {
                call_id: "h2".into(),
                report: "2026-11-21: Spot ETF inflows hit a monthly high (https://example.com/etf)"
                    .into(),
                tokens: 4_122,
                tool_uses: 1,
            },
        );
        apply(
            &mut transcript,
            AgentEvent::ToolResult {
                call_id: "h2".into(),
                preview: "2026-11-21".into(),
                error: None,
            },
        );
        apply(
            &mut transcript,
            AgentEvent::TextDelta(
                "BTC closed at 64,210, up 6.1% over 50 days, with ETF inflows behind it.".into(),
            ),
        );
        apply(&mut transcript, AgentEvent::RunFinished);
    } else {
        apply(
            &mut transcript,
            AgentEvent::HelperProgress {
                call_id: "h2".into(),
                tokens: 3_062,
                tool_uses: 1,
            },
        );
    }
    (transcript, at + 2_000)
}

fn scenes() -> Vec<Scene> {
    let (streaming, streaming_now) = conversation(7);
    let (done, done_now) = conversation(scripted::events().len());
    vec![
        Scene {
            name: "copilot_empty",
            transcript: Transcript::default(),
            running: false,
            notice: None,
            now_ms: 0,
            draft: "",
            open_tool: None,
            open_helper: false,
        },
        Scene {
            name: "copilot_streaming",
            transcript: streaming,
            running: true,
            notice: None,
            now_ms: streaming_now,
            draft: "",
            open_tool: None,
            open_helper: false,
        },
        Scene {
            name: "copilot_tool_open",
            transcript: conversation(7).0,
            running: true,
            notice: None,
            now_ms: streaming_now,
            draft: "",
            open_tool: Some(5),
            open_helper: false,
        },
        Scene {
            name: "copilot_done",
            transcript: done,
            running: false,
            notice: None,
            now_ms: done_now,
            draft: "",
            open_tool: None,
            open_helper: false,
        },
        Scene {
            name: "copilot_helpers_running",
            transcript: helper_conversation(false).0,
            running: true,
            notice: None,
            now_ms: helper_conversation(false).1,
            draft: "",
            open_tool: None,
            open_helper: false,
        },
        Scene {
            name: "copilot_helpers_open",
            transcript: helper_conversation(true).0,
            running: false,
            notice: None,
            now_ms: helper_conversation(true).1,
            draft: "",
            open_tool: None,
            open_helper: true,
        },
        Scene {
            name: "copilot_set_up",
            transcript: Transcript::default(),
            running: false,
            notice: Some(Notice::SetUp(LlmError::SignedOut.report())),
            now_ms: 0,
            draft: "What is BTC doing today?",
            open_tool: None,
            open_helper: false,
        },
        Scene {
            name: "copilot_no_model",
            transcript: Transcript::default(),
            running: false,
            notice: Some(Notice::NoModel(
                "Add your OpenAI API key in Settings ▸ AI.".to_owned(),
            )),
            now_ms: 0,
            draft: "What is BTC doing today?",
            open_tool: None,
            open_helper: false,
        },
    ]
}

#[test]
#[ignore = "writes images for a person to look at"]
fn gallery_of_the_copilot() {
    if gallery_dir().is_none() {
        return;
    }
    for (theme_name, app_theme) in [("light", AppTheme::Light), ("dark", AppTheme::Dark)] {
        for scene in scenes() {
            let mut screen = Screen::new(egui::vec2(WIDTH, HEIGHT));
            theme::apply(&screen.ctx, app_theme);
            let mut draft = scene.draft.to_owned();
            if scene.open_helper {
                for message in scene.transcript.messages() {
                    let trace = egui::Id::unique(("copilot-message", message.id))
                        .with(("trace-open", message.is_running()));
                    screen.ctx.data_mut(|data| data.insert_temp(trace, true));
                    for part in &message.parts {
                        if let crate::model::copilot::Part::Helper { id, .. } = part {
                            let open = egui::Id::unique(("copilot-helper", *id)).with("open");
                            screen.ctx.data_mut(|data| data.insert_temp(open, true));
                        }
                    }
                }
            }
            if let Some(part) = scene.open_tool {
                let open = egui::Id::unique(("copilot-tool", part)).with("open");
                screen.ctx.data_mut(|data| data.insert_temp(open, true));
            }
            let view = View {
                transcript: &scene.transcript,
                sessions: &[],
                current: None,
                running: scene.running,
                queue: &[],
                compacting: false,
                notice: scene.notice.as_ref(),
                approval: None,
                picker: no_picker(),
                now_ms: scene.now_ms,
                has_run_log: false,
            };
            let mut last = None;
            for _ in 0..4 {
                theme::sync(&screen.ctx);
                last = Some(run_frame(&mut screen, &mut draft, &view, Vec::new()).1);
            }
            screen.save(
                &format!("{}_{theme_name}", scene.name),
                last.expect("a frame"),
            );
        }
    }
}

#[test]
fn every_scene_draws_without_panicking() {
    let mut screen = Screen::new(egui::vec2(WIDTH, HEIGHT));
    for scene in scenes() {
        let mut draft = scene.draft.to_owned();
        let view = View {
            transcript: &scene.transcript,
            sessions: &[],
            current: None,
            running: scene.running,
            queue: &[],
            compacting: false,
            notice: scene.notice.as_ref(),
            approval: None,
            picker: no_picker(),
            now_ms: scene.now_ms,
            has_run_log: false,
        };
        run_frame(&mut screen, &mut draft, &view, Vec::new());
    }
    let mut stopped = Transcript::default();
    stopped.push_user("hi", 0);
    stopped.apply(AgentEvent::RunStarted, 1);
    stopped.finish_cancelled(2);
    let mut draft = String::new();
    run_frame(
        &mut screen,
        &mut draft,
        &empty_view(&stopped, false),
        Vec::new(),
    );
}

#[test]
fn the_banner_names_the_reset_time_in_the_viewers_zone() {
    let warn = LimitNotice {
        rejected: false,
        resets_at: Some(3_600 * 14 + 60 * 5),
        ..Default::default()
    };
    assert_eq!(
        usage_banner_text(&warn, 0, 3_600),
        "You are close to your Claude usage limit. Resets at 15:05."
    );
    let rejected = LimitNotice {
        rejected: true,
        resets_at: None,
        ..Default::default()
    };
    assert_eq!(
        usage_banner_text(&rejected, 0, 0),
        "Claude usage limit reached."
    );
}

#[test]
fn the_banner_names_the_limit_and_the_reset_day() {
    // 2024-01-17 10:00 UTC is a Wednesday; 2024-01-20 03:00 UTC a Saturday.
    let wed = 1_705_485_600_000;
    let weekly = |resets_secs| LimitNotice {
        rejected: false,
        resets_at: Some(resets_secs),
        window: LimitWindow::Weekly,
        used: Some(93),
    };
    assert_eq!(
        usage_banner_text(&weekly(1_705_719_600), wed, 0),
        "You have used 93% of your weekly Claude limit. Resets Sat 03:00."
    );
    assert_eq!(
        usage_banner_text(&weekly(1_705_485_600 + 3_600), wed, 0),
        "You have used 93% of your weekly Claude limit. Resets at 11:00."
    );
    assert_eq!(
        usage_banner_text(&weekly(1_705_485_600 + 10 * 86_400), wed, 0),
        "You have used 93% of your weekly Claude limit. Resets Jan 27, 2024 10:00."
    );
}

#[test]
fn the_usage_table_ends_with_a_total_row() {
    let mut totals = UsageTotals::default();
    let model = |name: &str, input, cost| ModelUsage {
        model: name.to_owned(),
        input,
        output: 10,
        cache_read: 1_000,
        cache_write: 500,
        cost_usd: cost,
    };
    totals.add(&TurnUsage {
        models: vec![
            model("claude-sonnet-5-5", 100, 0.5),
            model("claude-haiku-5-5", 50, 0.25),
        ],
        context: 1_600,
        window: 0,
    });
    let rows = usage_table(&totals);
    assert_eq!(rows.len(), 3);
    assert_eq!(
        rows[0],
        ["sonnet", "100", "10", "1.5k", "$0.5000"].map(String::from)
    );
    assert_eq!(
        rows[2],
        ["Total", "150", "20", "3.0k", "$0.7500"].map(String::from)
    );
}

#[test]
fn a_waiting_tool_call_shows_its_question_with_the_three_answers() {
    let mut screen = Screen::new(egui::vec2(WIDTH, HEIGHT));
    let transcript = Transcript::default();
    let mut view = empty_view(&transcript, true);
    let approval = Approval {
        id: 9,
        action: "Draw on a chart".into(),
        target: "16 drawings".into(),
        note: Some("The chart co-pilot asks before it changes your chart.".into()),
        seconds_left: 102,
        reusable: true,
    };
    view.approval = Some(&approval);
    let mut draft = String::new();
    let (actions, _) = run_frame(&mut screen, &mut draft, &view, Vec::new());
    assert!(actions.is_empty(), "nothing is answered by drawing it");
    assert_eq!(transcript::countdown(102), "1:42");
    assert_eq!(transcript::sentence("Draw on a chart"), "draw on a chart");
}

/// A pane with a box holding `text`, focused, after a few frames.
fn typed(text: &str) -> (Screen, String, Transcript) {
    let mut screen = Screen::new(egui::vec2(WIDTH, HEIGHT));
    let transcript = Transcript::default();
    let mut draft = text.to_owned();
    let view = empty_view(&transcript, false);
    run_frame(&mut screen, &mut draft, &view, Vec::new());
    screen
        .ctx
        .memory_mut(|memory| memory.request_focus(egui::Id::unique("copilot-input")));
    run_frame(&mut screen, &mut draft, &view, Vec::new());
    (screen, draft, transcript)
}

fn press(
    screen: &mut Screen,
    draft: &mut String,
    transcript: &Transcript,
    k: egui::Key,
) -> Vec<Action> {
    let view = empty_view(transcript, false);
    run_frame(screen, draft, &view, vec![key(k, egui::Modifiers::NONE)]).0
}

#[test]
fn tab_completes_the_highlighted_command_and_down_moves_the_highlight() {
    let (mut screen, mut draft, transcript) = typed("/");
    press(&mut screen, &mut draft, &transcript, egui::Key::ArrowDown);
    let actions = press(&mut screen, &mut draft, &transcript, egui::Key::Tab);
    assert!(actions.is_empty());
    assert_eq!(draft, "/new ");
    // The pop-up is gone once the command has its space: Enter now sends it.
    let actions = press(&mut screen, &mut draft, &transcript, egui::Key::Enter);
    assert_eq!(actions, vec![Action::Send("/new".into())]);
}

#[test]
fn enter_completes_a_half_typed_command_and_runs_an_exact_one() {
    let (mut screen, mut draft, transcript) = typed("/co");
    let actions = press(&mut screen, &mut draft, &transcript, egui::Key::Enter);
    assert!(actions.is_empty(), "completing sends nothing");
    assert_eq!(draft, "/compact ");
    let (mut screen, mut draft, transcript) = typed("/new");
    let actions = press(&mut screen, &mut draft, &transcript, egui::Key::Enter);
    assert_eq!(actions, vec![Action::Send("/new".into())]);
}

#[test]
fn escape_closes_the_pop_up_so_enter_sends_what_is_typed() {
    let (mut screen, mut draft, transcript) = typed("/ne");
    press(&mut screen, &mut draft, &transcript, egui::Key::Escape);
    let actions = press(&mut screen, &mut draft, &transcript, egui::Key::Enter);
    assert_eq!(actions, vec![Action::Send("/ne".into())]);
    assert_eq!(draft, "/ne");
}

#[test]
fn a_slash_that_matches_nothing_does_not_trap_enter() {
    let (mut screen, mut draft, transcript) = typed("/zzz");
    let actions = press(&mut screen, &mut draft, &transcript, egui::Key::Enter);
    assert_eq!(actions, vec![Action::Send("/zzz".into())]);
}

/// A click at the centre of the composer's button `name`, then a few frames.
fn click_chip(screen: &mut Screen, draft: &mut String, view: &View<'_>, name: &str) -> bool {
    let rect = screen
        .ctx
        .data(|data| data.get_temp::<egui::Rect>(egui::Id::unique(("copilot-chip", name))));
    let Some(rect) = rect else {
        return false;
    };
    let pos = rect.center();
    let button = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    run_frame(screen, draft, view, vec![egui::Event::PointerMoved(pos)]);
    run_frame(screen, draft, view, vec![button(true)]);
    run_frame(screen, draft, view, vec![button(false)]);
    for _ in 0..3 {
        run_frame(screen, draft, view, Vec::new());
    }
    true
}

#[test]
#[ignore = "writes images for a person to look at"]
fn gallery_of_the_usage_popover() {
    if gallery_dir().is_none() {
        return;
    }
    let model = |name: &str, input, output, cache, cost| ModelUsage {
        model: name.to_owned(),
        input,
        output,
        cache_read: cache,
        cache_write: 0,
        cost_usd: cost,
    };
    let (mut transcript, _) = conversation(scripted::events().len() - 1);
    assert_eq!(scripted::events().last(), Some(&AgentEvent::RunFinished));
    transcript.apply(
        AgentEvent::Usage(TurnUsage {
            models: vec![
                model("claude-sonnet-5-5", 12_000, 8_000, 590_000, 0.2845),
                model("claude-haiku-5-5", 3_000, 500, 1_000, 0.03),
            ],
            context: 237_000,
            window: 1_000_000,
        }),
        20_000,
    );
    transcript.apply(AgentEvent::RunFinished, 20_500);
    for (theme_name, app_theme) in [("light", AppTheme::Light), ("dark", AppTheme::Dark)] {
        let mut screen = Screen::new(egui::vec2(WIDTH, HEIGHT));
        theme::apply(&screen.ctx, app_theme);
        let mut draft = String::new();
        let mut view = empty_view(&transcript, false);
        view.now_ms = 21_000;
        for _ in 0..3 {
            theme::sync(&screen.ctx);
            run_frame(&mut screen, &mut draft, &view, Vec::new());
        }
        let rect = screen
            .ctx
            .data(|data| data.get_temp::<egui::Rect>(egui::Id::unique("copilot-usage-row")))
            .expect("the usage row was drawn");
        let pos = rect.center();
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        run_frame(
            &mut screen,
            &mut draft,
            &view,
            vec![egui::Event::PointerMoved(pos)],
        );
        run_frame(&mut screen, &mut draft, &view, vec![button(true)]);
        run_frame(&mut screen, &mut draft, &view, vec![button(false)]);
        let mut last = None;
        for _ in 0..4 {
            last = Some(run_frame(&mut screen, &mut draft, &view, Vec::new()).1);
        }
        screen.save(
            &format!("copilot_usage_popover_{theme_name}"),
            last.expect("a frame"),
        );
    }
}

#[test]
fn the_model_and_effort_menus_open_when_idle_and_not_while_a_reply_runs() {
    for (running, opens) in [(false, true), (true, false)] {
        for name in ["model", "effort"] {
            let mut screen = Screen::new(egui::vec2(WIDTH, HEIGHT));
            let transcript = Transcript::default();
            let mut draft = String::new();
            let view = empty_view(&transcript, running);
            for _ in 0..3 {
                run_frame(&mut screen, &mut draft, &view, Vec::new());
            }
            assert!(click_chip(&mut screen, &mut draft, &view, name), "{name}");
            assert_eq!(
                egui::Popup::is_any_open(&screen.ctx),
                opens,
                "{name}, running {running}"
            );
        }
    }
}

#[test]
fn the_effort_button_is_hidden_for_a_model_that_takes_none() {
    let mut screen = Screen::new(egui::vec2(WIDTH, HEIGHT));
    let transcript = Transcript::default();
    let mut draft = String::new();
    let mut view = empty_view(&transcript, false);
    view.picker.effort_supported = false;
    for _ in 0..3 {
        run_frame(&mut screen, &mut draft, &view, Vec::new());
    }
    let chip = |name: &str| {
        screen
            .ctx
            .data(|data| data.get_temp::<egui::Rect>(egui::Id::unique(("copilot-chip", name))))
    };
    assert!(chip("model").is_some());
    assert!(chip("effort").is_none());
}

#[test]
#[ignore = "writes images for a person to look at"]
fn gallery_of_the_composer() {
    if gallery_dir().is_none() {
        return;
    }
    let loaded: Vec<ModelOption> = [
        ("opus", "Opus 4.7"),
        ("sonnet", "Sonnet 5.5"),
        ("haiku", "Haiku 4.5"),
        ("opus[1m]", "Opus 4.7 (1M context)"),
        ("claude-sonnet-4-6", "Sonnet 4.6"),
    ]
    .into_iter()
    .map(|(value, name)| ModelOption::new(value, name))
    .collect();
    let picked = Pick {
        model: Some("claude-sonnet-4-6".into()),
        effort: Some(Effort::XHigh),
    };
    // (scene, draft, running, menu to open, models loaded)
    let scenes: [(&str, &str, bool, Option<&str>, bool); 7] = [
        ("composer_slash_all", "/", false, None, false),
        ("composer_slash_filtered", "/co", false, None, false),
        ("composer_model_menu", "", false, Some("model"), false),
        ("composer_model_menu_loaded", "", false, Some("model"), true),
        ("composer_effort_menu", "", false, Some("effort"), false),
        ("composer_picked", "", false, None, true),
        ("composer_running", "Next question", true, None, true),
    ];
    for (theme_name, app_theme) in [("light", AppTheme::Light), ("dark", AppTheme::Dark)] {
        for (name, text, running, menu, with_models) in scenes {
            let mut screen = Screen::new(egui::vec2(WIDTH, HEIGHT));
            theme::apply(&screen.ctx, app_theme);
            let transcript = Transcript::default();
            let mut draft = text.to_owned();
            let mut view = empty_view(&transcript, running);
            let none = Pick::default();
            let models: Vec<ModelOption> = if with_models {
                loaded.clone()
            } else {
                Vec::new()
            };
            view.picker = Picker {
                models: &models,
                pick: if name == "composer_picked" || name == "composer_running" {
                    &picked
                } else {
                    &none
                },
                default_model: "sonnet",
                effort_supported: true,
            };
            for _ in 0..3 {
                theme::sync(&screen.ctx);
                run_frame(&mut screen, &mut draft, &view, Vec::new());
            }
            if text.starts_with('/') {
                screen
                    .ctx
                    .memory_mut(|memory| memory.request_focus(egui::Id::unique("copilot-input")));
            }
            if let Some(menu) = menu {
                click_chip(&mut screen, &mut draft, &view, menu);
            }
            let mut last = None;
            for _ in 0..3 {
                last = Some(run_frame(&mut screen, &mut draft, &view, Vec::new()).1);
            }
            screen.save(&format!("{name}_{theme_name}"), last.expect("a frame"));
        }
    }
}

// MARK: Questions

fn ask_question(text: &str, options: &[&str], multi: bool) -> crate::model::copilot::Question {
    use crate::model::copilot::question::QuestionOption;
    crate::model::copilot::Question {
        question: text.to_owned(),
        header: "Frame".to_owned(),
        options: options
            .iter()
            .map(|label| QuestionOption {
                label: (*label).to_owned(),
                description: format!("About {label}"),
            })
            .collect(),
        multi_select: multi,
    }
}

/// A running reply that has put §questions§ to the user.
fn asking(questions: Vec<crate::model::copilot::Question>) -> (Transcript, u64) {
    let mut transcript = Transcript::default();
    transcript.push_user("Chart BTC", 0);
    transcript.apply(AgentEvent::RunStarted, 1);
    transcript.apply(
        AgentEvent::Ask {
            request_id: "r1".into(),
            questions,
        },
        2,
    );
    let id = transcript
        .messages()
        .iter()
        .flat_map(|message| &message.parts)
        .find_map(|part| match part {
            crate::model::copilot::Part::Ask { id, .. } => Some(*id),
            _ => None,
        })
        .expect("an ask part");
    (transcript, id)
}

/// Draws the pane a few times, clicks the card's button §label§ and returns what the frames
/// answered. None when the button was not drawn.
fn click_ask(
    screen: &mut Screen,
    transcript: &Transcript,
    part_id: u64,
    label: &str,
) -> Option<Vec<Action>> {
    let mut draft = String::new();
    let view = empty_view(transcript, true);
    for _ in 0..3 {
        run_frame(screen, &mut draft, &view, Vec::new());
    }
    let rect = screen
        .ctx
        .data(|data| data.get_temp::<egui::Rect>(ask_rect_id("copilot", part_id, label)))?;
    let pos = rect.center();
    let button = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let mut actions = run_frame(
        screen,
        &mut draft,
        &view,
        vec![egui::Event::PointerMoved(pos)],
    )
    .0;
    for events in [vec![button(true)], vec![button(false)], Vec::new()] {
        actions.extend(run_frame(screen, &mut draft, &view, events).0);
    }
    Some(actions)
}

fn answered(question: &str, value: &str) -> Action {
    use crate::model::copilot::question::Answer;
    Action::AnswerAsk(
        "r1".into(),
        Reply::Answered(vec![Answer {
            question: question.into(),
            value: value.into(),
        }]),
    )
}

#[test]
fn one_single_choice_question_is_answered_by_clicking_an_option() {
    let (transcript, id) = asking(vec![ask_question(
        "Which timeframe?",
        &["Daily", "Weekly"],
        false,
    )]);
    let mut screen = Screen::new(egui::vec2(WIDTH, HEIGHT));
    let actions = click_ask(&mut screen, &transcript, id, "Weekly").expect("drawn");
    assert_eq!(actions, vec![answered("Which timeframe?", "Weekly")]);
}

#[test]
fn a_multiple_choice_is_sent_with_the_button_once_something_is_picked() {
    let (transcript, id) = asking(vec![ask_question(
        "Which levels?",
        &["Pivots", "Fib", "Volume"],
        true,
    )]);
    let mut screen = Screen::new(egui::vec2(WIDTH, HEIGHT));
    assert_eq!(
        click_ask(&mut screen, &transcript, id, "Pivots"),
        Some(Vec::new()),
        "a pick alone sends nothing"
    );
    assert_eq!(
        click_ask(&mut screen, &transcript, id, "Volume"),
        Some(Vec::new())
    );
    let actions = click_ask(&mut screen, &transcript, id, ASK_SEND).expect("drawn");
    assert_eq!(actions, vec![answered("Which levels?", "Pivots, Volume")]);
}

#[test]
fn send_does_nothing_until_every_question_is_answered() {
    let (transcript, id) = asking(vec![
        ask_question("First?", &["A", "B"], false),
        ask_question("Second?", &["C", "D"], false),
    ]);
    let mut screen = Screen::new(egui::vec2(WIDTH, HEIGHT));
    click_ask(&mut screen, &transcript, id, "A");
    assert_eq!(
        click_ask(&mut screen, &transcript, id, ASK_SEND),
        Some(Vec::new())
    );
    click_ask(&mut screen, &transcript, id, "D");
    let actions = click_ask(&mut screen, &transcript, id, ASK_SEND).expect("drawn");
    let Some(Action::AnswerAsk(request, Reply::Answered(answers))) = actions.first() else {
        panic!("not answered: {actions:?}");
    };
    assert_eq!(request, "r1");
    let given: Vec<_> = answers.iter().map(|a| a.value.as_str()).collect();
    assert_eq!(given, ["A", "D"]);
}

#[test]
fn other_takes_the_users_own_words() {
    let (transcript, id) = asking(vec![ask_question(
        "Which timeframe?",
        &["Daily", "Weekly"],
        false,
    )]);
    let mut screen = Screen::new(egui::vec2(WIDTH, HEIGHT));
    assert_eq!(
        click_ask(&mut screen, &transcript, id, ASK_OTHER),
        Some(Vec::new())
    );
    assert_eq!(
        click_ask(&mut screen, &transcript, id, ASK_SEND),
        Some(Vec::new()),
        "an empty Other is no answer"
    );
    screen.ctx.memory_mut(|memory| {
        memory.request_focus(egui::Id::unique(("copilot-ask-other", id, 0usize)))
    });
    let mut draft = String::new();
    let view = empty_view(&transcript, true);
    run_frame(&mut screen, &mut draft, &view, Vec::new());
    run_frame(
        &mut screen,
        &mut draft,
        &view,
        vec![egui::Event::Text("4h".into())],
    );
    let actions = click_ask(&mut screen, &transcript, id, ASK_SEND).expect("drawn");
    assert_eq!(actions, vec![answered("Which timeframe?", "4h")]);
}

#[test]
fn skip_declines_the_questions() {
    let (transcript, id) = asking(vec![ask_question(
        "Which timeframe?",
        &["Daily", "Weekly"],
        false,
    )]);
    let mut screen = Screen::new(egui::vec2(WIDTH, HEIGHT));
    let actions = click_ask(&mut screen, &transcript, id, ASK_SKIP).expect("drawn");
    assert_eq!(
        actions,
        vec![Action::AnswerAsk("r1".into(), Reply::Skipped)]
    );
}

#[test]
fn an_answered_question_is_a_record_with_no_buttons() {
    let (mut transcript, id) = asking(vec![ask_question(
        "Which timeframe?",
        &["Daily", "Weekly"],
        false,
    )]);
    assert!(transcript.answer_ask(
        "r1",
        Reply::Answered(vec![crate::model::copilot::question::Answer {
            question: "Which timeframe?".into(),
            value: "Weekly".into(),
        }])
    ));
    let mut screen = Screen::new(egui::vec2(WIDTH, HEIGHT));
    assert_eq!(click_ask(&mut screen, &transcript, id, "Weekly"), None);
}

fn ask_scenes() -> Vec<(&'static str, Transcript)> {
    let long = ask_question(
        "Which levels should I draw, and how far back should I look for the pivots?",
        &["Pivots", "Fibonacci", "Volume profile", "Moving averages"],
        true,
    );
    let (single, _) = asking(vec![ask_question(
        "Which timeframe should I chart?",
        &["Daily", "Weekly"],
        false,
    )]);
    let (multi, _) = asking(vec![
        long.clone(),
        ask_question("Mark news too?", &["Yes", "No"], false),
    ]);
    let (mut done, _) = asking(vec![
        long,
        ask_question("Mark news too?", &["Yes", "No"], false),
    ]);
    done.answer_ask(
        "r1",
        Reply::Answered(vec![
            crate::model::copilot::question::Answer {
                question:
                    "Which levels should I draw, and how far back should I look for the pivots?"
                        .into(),
                value: "Pivots, Fibonacci".into(),
            },
            crate::model::copilot::question::Answer {
                question: "Mark news too?".into(),
                value: "No".into(),
            },
        ]),
    );
    done.apply(
        AgentEvent::TextDelta("Drawing the pivots and the Fibonacci levels.".into()),
        3,
    );
    vec![
        ("question_single", single),
        ("question_multi", multi),
        ("question_answered", done),
    ]
}

#[test]
fn every_question_scene_draws_without_panicking() {
    let mut screen = Screen::new(egui::vec2(WIDTH, HEIGHT));
    for (_, transcript) in ask_scenes() {
        let mut draft = String::new();
        let view = empty_view(&transcript, true);
        for _ in 0..3 {
            run_frame(&mut screen, &mut draft, &view, Vec::new());
        }
    }
}

#[test]
#[ignore = "writes images for a person to look at"]
fn gallery_of_the_question_card() {
    let Some(dir) = gallery_dir() else {
        return;
    };
    std::fs::create_dir_all(&dir).expect("the gallery folder");
    for (theme_name, app_theme) in [("light", AppTheme::Light), ("dark", AppTheme::Dark)] {
        for (name, transcript) in ask_scenes() {
            let mut screen = Screen::new(egui::vec2(WIDTH, HEIGHT));
            theme::apply(&screen.ctx, app_theme);
            let mut draft = String::new();
            let view = empty_view(&transcript, true);
            let mut last = None;
            for _ in 0..4 {
                theme::sync(&screen.ctx);
                last = Some(run_frame(&mut screen, &mut draft, &view, Vec::new()).1);
            }
            screen.save(&format!("{name}_{theme_name}"), last.expect("a frame"));
        }
    }
}

/// A strategy turn: a compile that fails, the fix, the save and apply questions, the report.
fn pine_conversation(report_available: bool) -> Transcript {
    let compile_failed = json!({
        "success": false, "version": "draft", "source_hash": "h", "error_count": 2,
        "warning_count": 1, "diagnostics_truncated": false,
        "diagnostics": [
            {"severity": "error", "code": "PINE3050", "category": "semantic",
             "message": "Undeclared variable 'fastt'", "line": 7, "column": 12,
             "end_line": 7, "end_column": 17},
            {"severity": "error", "code": "PINE0002", "category": "syntax",
             "message": "Expected ')' after the arguments of strategy.entry", "line": 11,
             "column": 40, "end_line": 11, "end_column": 41},
            {"severity": "warning", "code": "PINE1001", "category": "syntax",
             "message": "The input 'slow' is never used", "line": 3, "column": 1,
             "end_line": 3, "end_column": 5},
        ],
    });
    let compile_ok = json!({
        "success": true, "version": "draft", "source_hash": "h", "error_count": 0,
        "warning_count": 0, "diagnostics_truncated": false, "diagnostics": [],
    });
    let report = if report_available {
        json!({
            "available": true, "reason": null,
            "context": {"script_name": "SMA cross", "instrument": "BTCUSDT", "timeframe": "1d",
                        "inputs": {"fast": 10, "slow": 30}},
            "metrics": {"net_profit": 1234.5, "closed_trades": 17, "win_rate": 0.41,
                        "profit_factor": 1.8, "max_drawdown": 310.0},
        })
    } else {
        json!({"available": false, "reason": "No report yet"})
    };
    let calls = [
        (
            "a",
            "degenview_update_pine_script",
            json!({"script_id": "scr-12"}),
            json!({"script_id": "scr-12", "compile": compile_failed}).to_string(),
        ),
        (
            "b",
            "degenview_compile_pine_script",
            json!({"script_id": "scr-12"}),
            compile_ok.to_string(),
        ),
        (
            "c",
            "degenview_add_pine_script_to_chart",
            json!({"script_id": "scr-12"}),
            "{}".to_owned(),
        ),
        (
            "d",
            "degenview_get_pine_report",
            json!({"instance_id": "1"}),
            report.to_string(),
        ),
    ];
    let mut transcript = Transcript::default();
    transcript.push_user("Write an SMA cross strategy and test it.", 1000);
    let mut events = vec![AgentEvent::RunStarted];
    for (call_id, name, input, text) in calls {
        events.push(AgentEvent::ToolStart {
            call_id: call_id.into(),
            name: name.into(),
            input,
        });
        events.push(AgentEvent::ToolResult {
            call_id: call_id.into(),
            preview: text,
            error: None,
        });
    }
    events.extend([
        AgentEvent::TextStart,
        AgentEvent::TextDelta(
            "It ran on BTCUSDT, 1d, with fast 10 and slow 30: 17 trades and a net profit of \
             1,234.50. A backtest is not a forecast, and 17 trades is few."
                .into(),
        ),
        AgentEvent::TextEnd,
        AgentEvent::RunFinished,
    ]);
    for (index, event) in events.into_iter().enumerate() {
        transcript.apply(event, 1000 + index as i64 * 1000);
    }
    transcript
}

#[test]
fn the_pine_tools_read_as_words_and_chip_what_they_were_about() {
    use super::transcript::{chip_of, tool_label};
    assert_eq!(
        tool_label("degenview_compile_pine_script"),
        "Compile script"
    );
    assert_eq!(tool_label("degenview_get_pine_report"), "Strategy report");
    assert_eq!(
        tool_label("degenview_add_pine_script_to_chart"),
        "Apply script to chart"
    );
    assert_eq!(
        tool_label("degenview_remove_pine_instance"),
        "Remove script from chart"
    );
    assert_eq!(
        chip_of(
            "degenview_save_pine_script",
            &json!({"script_id": "scr-12", "expected_revision": "abc"})
        )
        .as_deref(),
        Some("scr-12")
    );
    assert_eq!(
        chip_of(
            "degenview_get_pine_report",
            &json!({"workspace_id": "1", "chart_id": "2", "instance_id": "7"})
        )
        .as_deref(),
        Some("7")
    );
}

#[test]
fn a_strategy_turn_draws_its_cards_without_panicking() {
    for available in [true, false] {
        let transcript = pine_conversation(available);
        let mut screen = Screen::new(egui::vec2(WIDTH, HEIGHT));
        let mut draft = String::new();
        let view = empty_view(&transcript, false);
        for _ in 0..4 {
            run_frame(&mut screen, &mut draft, &view, Vec::new());
        }
    }
}

#[test]
fn the_approval_for_removing_a_script_offers_no_standing_allowance() {
    let transcript = pine_conversation(true);
    let removal = Approval {
        id: 9,
        action: "Remove a script from a chart".into(),
        target: "SMA cross on BTCUSDT".into(),
        note: None,
        seconds_left: 90,
        reusable: false,
    };
    let mut screen = Screen::new(egui::vec2(WIDTH, HEIGHT));
    let mut draft = String::new();
    let mut view = empty_view(&transcript, true);
    view.approval = Some(&removal);
    for _ in 0..3 {
        run_frame(&mut screen, &mut draft, &view, Vec::new());
    }
}

#[test]
#[ignore = "writes images for a person to look at"]
fn gallery_of_the_pine_work() {
    let Some(dir) = gallery_dir() else {
        return;
    };
    std::fs::create_dir_all(&dir).expect("the gallery folder");
    let save = Approval {
        id: 3,
        action: "Save a script".into(),
        target: "SMA cross".into(),
        note: Some("The saved source is replaced by the draft.".into()),
        seconds_left: 100,
        reusable: false,
    };
    for (theme_name, app_theme) in [("light", AppTheme::Light), ("dark", AppTheme::Dark)] {
        for (name, available, approval) in [
            ("pine_report", true, None),
            ("pine_no_report", false, None),
            ("pine_save_question", true, Some(&save)),
        ] {
            let transcript = pine_conversation(available);
            let mut screen = Screen::new(egui::vec2(WIDTH, 900.0));
            theme::apply(&screen.ctx, app_theme);
            for message in transcript.messages() {
                let trace = egui::Id::unique(("copilot-message", message.id))
                    .with(("trace-open", message.is_running()));
                screen.ctx.data_mut(|data| data.insert_temp(trace, true));
            }
            let mut draft = String::new();
            let mut view = empty_view(&transcript, approval.is_some());
            view.approval = approval;
            let mut last = None;
            for _ in 0..4 {
                theme::sync(&screen.ctx);
                last = Some(run_frame(&mut screen, &mut draft, &view, Vec::new()).1);
            }
            screen.save(&format!("{name}_{theme_name}"), last.expect("a frame"));
        }
    }
}
