use super::usage::{format_cost, format_tokens, model_label};
use super::*;

fn row(model: &str, input: u64, output: u64, cache: u64, cost: f64) -> ModelUsage {
    ModelUsage {
        model: model.to_owned(),
        input,
        output,
        cache_read: cache,
        cache_write: 0,
        cost_usd: cost,
    }
}

#[test]
fn the_context_window_follows_the_context_and_stays_when_a_turn_reports_none() {
    let mut totals = UsageTotals::default();
    totals.add(&TurnUsage {
        models: Vec::new(),
        context: 237_000,
        window: 1_000_000,
    });
    assert_eq!(
        totals.summary().split(" \u{b7} ").next(),
        Some("Context 237.0k / 1.0M \u{2014} long")
    );
    totals.add(&TurnUsage {
        models: Vec::new(),
        context: 250_000,
        window: 0,
    });
    assert!(
        totals
            .summary()
            .starts_with("Context 250.0k / 1.0M \u{2014} long")
    );
    let mut unknown = UsageTotals::default();
    unknown.add(&TurnUsage {
        models: Vec::new(),
        context: 45_200,
        window: 0,
    });
    assert!(unknown.summary().starts_with("Context 45.2k"));
    assert!(!unknown.summary().contains(" / "));
}

fn turn(models: Vec<ModelUsage>, context: u64) -> TurnUsage {
    TurnUsage {
        models,
        context,
        window: 0,
    }
}

#[test]
fn tokens_and_costs_are_formatted_by_size() {
    assert_eq!(format_tokens(0), "0");
    assert_eq!(format_tokens(999), "999");
    assert_eq!(format_tokens(1_000), "1.0k");
    assert_eq!(format_tokens(45_230), "45.2k");
    assert_eq!(format_tokens(1_000_000), "1.0M");
    assert_eq!(format_tokens(2_460_000), "2.5M");
    assert_eq!(format_cost(0.0), "$0.0000");
    assert_eq!(format_cost(0.12345), "$0.1235");
    assert_eq!(format_cost(0.99999), "$1.0000");
    assert_eq!(format_cost(1.0), "$1.00");
    assert_eq!(format_cost(12.345), "$12.35");
}

#[test]
fn a_model_id_is_shown_as_its_family() {
    assert_eq!(model_label("claude-haiku-5-5"), "Haiku");
    assert_eq!(model_label("claude-sonnet-5-5[1m]"), "Sonnet");
    assert_eq!(model_label("claude-3-5-sonnet-20241022"), "Sonnet");
    assert_eq!(model_label(""), "Claude");
    assert_eq!(model_label("12345"), "12345");
}

#[test]
fn totals_sum_per_model_across_turns_and_keep_the_latest_context() {
    let mut totals = UsageTotals::default();
    assert!(totals.is_empty());
    totals.add(&turn(
        vec![row("claude-sonnet-5-5", 10, 20, 30, 0.5)],
        40_000,
    ));
    totals.add(&turn(
        vec![
            row("claude-sonnet-5-5", 1, 2, 3, 0.25),
            row("claude-haiku-5-5", 4, 5, 6, 0.01),
        ],
        50_000,
    ));
    assert!(!totals.is_empty());
    assert_eq!(totals.turns(), 2);
    assert_eq!(totals.context(), 50_000);
    assert_eq!(totals.models().len(), 2);
    assert_eq!(totals.models()[0].tokens(), 10 + 20 + 30 + 1 + 2 + 3);
    let total = totals.total();
    assert_eq!((total.input, total.output, total.cache_read), (15, 27, 39));
    assert!((total.cost_usd - 0.76).abs() < 1e-9);
    // A turn with no known context keeps the last one.
    totals.add(&turn(vec![row("claude-haiku-5-5", 1, 1, 0, 0.0)], 0));
    assert_eq!(totals.context(), 50_000);
}

#[test]
fn the_summary_reads_as_one_line_and_warns_when_long() {
    let mut totals = UsageTotals::default();
    totals.add(&turn(
        vec![
            row("claude-sonnet-5-5", 80_000, 100, 0, 0.12),
            row("claude-haiku-5-5", 3_000, 200, 0, 0.0),
        ],
        45_200,
    ));
    assert_eq!(
        totals.summary(),
        "Context 45.2k \u{b7} sonnet: 80.1k \u{b7} haiku: 3.2k \u{b7} $0.1200"
    );
    assert!(!totals.is_long());
    totals.add(&turn(vec![row("claude-sonnet-5-5", 1, 1, 0, 0.0)], 200_001));
    assert!(totals.is_long());
    assert!(totals.summary().starts_with("Context 200.0k \u{2014} long"));
}

#[test]
fn the_popover_lines_name_the_window_and_warn_only_when_long() {
    let mut totals = UsageTotals::default();
    totals.add(&TurnUsage {
        models: Vec::new(),
        context: 237_000,
        window: 1_000_000,
    });
    assert_eq!(totals.context_line(), "237.0k tokens now of 1.0M window.");
    assert_eq!(
        totals.long_note().as_deref(),
        Some("Above 200.0k quality can drop; consider /compact or a new chat.")
    );
    let mut small = UsageTotals::default();
    small.add(&TurnUsage {
        models: Vec::new(),
        context: 45_200,
        window: 0,
    });
    assert_eq!(small.context_line(), "45.2k tokens now.");
    assert_eq!(small.long_note(), None);
}

#[test]
fn usage_is_saved_with_a_session_and_an_old_save_loads_without_it() {
    let mut totals = UsageTotals::default();
    totals.add(&turn(vec![row("claude-haiku-5-5", 1, 2, 3, 0.5)], 6));
    let mut library = Library::default();
    library.create("a", &[], 1);
    assert!(library.save_transcript("a", &[], &totals, 2));
    let json = serde_json::to_string(&library).unwrap();
    let back: Library = serde_json::from_str(&json).unwrap();
    assert_eq!(back.get("a").unwrap().usage, totals);

    let old: Library =
        serde_json::from_str(r#"{"sessions":[{"id":"x","title":"t","messages":[]}]}"#).unwrap();
    let session = old.get("x").unwrap();
    assert!(session.usage.is_empty());
    assert_eq!(
        Transcript::restore(vec![], 0)
            .with_usage(session.usage.clone())
            .usage()
            .turns(),
        0
    );
}

#[test]
fn the_row_is_hidden_until_a_turn_has_finished() {
    let mut transcript = Transcript::default();
    transcript.push_user("hi", 0);
    transcript.apply(AgentEvent::RunStarted, 1);
    assert!(transcript.usage().is_empty());
    transcript.apply(AgentEvent::Usage(turn(vec![row("m", 1, 1, 0, 0.1)], 2)), 2);
    transcript.apply(AgentEvent::RunFinished, 3);
    assert_eq!(transcript.usage().turns(), 1);
    transcript.clear();
    assert!(transcript.usage().is_empty());
}

fn warned(rejected: bool) -> AgentEvent {
    AgentEvent::RateLimit(LimitNotice {
        rejected,
        resets_at: Some(100),
        ..Default::default()
    })
}

#[test]
fn a_limit_warning_stays_until_the_next_turn_finishes_well() {
    let mut transcript = Transcript::default();
    transcript.push_user("hi", 0);
    transcript.apply(AgentEvent::RunStarted, 1);
    transcript.apply(warned(false), 2);
    transcript.apply(AgentEvent::RunFinished, 3);
    assert_eq!(transcript.limit().map(|l| l.rejected), Some(false));
    // The next turn raises nothing: the banner goes when it finishes.
    transcript.apply(AgentEvent::RunStarted, 4);
    assert!(transcript.limit().is_some());
    transcript.apply(AgentEvent::RunFinished, 5);
    assert!(transcript.limit().is_none());
}

#[test]
fn a_rejection_survives_the_failed_turn_and_clears_on_a_good_one() {
    let mut transcript = Transcript::default();
    transcript.push_user("hi", 0);
    transcript.apply(AgentEvent::RunStarted, 1);
    transcript.apply(warned(true), 2);
    transcript.apply(
        AgentEvent::RunError {
            message: "limit".into(),
        },
        3,
    );
    assert_eq!(transcript.limit().map(|l| l.rejected), Some(true));
    transcript.apply(AgentEvent::RunStarted, 4);
    transcript.apply(AgentEvent::RunFinished, 5);
    assert!(transcript.limit().is_none());
}

#[test]
fn only_a_warning_or_a_rejection_makes_a_notice() {
    let notice = |status, window, used| LimitNotice::from_status(status, None, window, used);
    let other = LimitWindow::Other;
    assert!(LimitNotice::from_status("allowed", Some(1), other, None).is_none());
    assert!(notice("", other, None).is_none());
    assert!(!notice("allowed_warning", other, None).unwrap().rejected);
    assert!(notice("rejected", other, None).unwrap().rejected);
}

#[test]
fn the_headline_names_the_limit_and_the_share_used() {
    let notice = |status, window, used| {
        LimitNotice::from_status(status, None, window, used)
            .unwrap()
            .headline()
    };
    use LimitWindow::*;
    assert_eq!(
        notice("allowed_warning", Weekly, Some(0.93)),
        "You have used 93% of your weekly Claude limit."
    );
    assert_eq!(
        notice("allowed_warning", FiveHour, Some(0.9)),
        "You have used 90% of your 5-hour Claude limit."
    );
    assert_eq!(
        notice("allowed_warning", WeeklyModel("Opus"), Some(0.8)),
        "You have used 80% of your weekly Opus Claude limit."
    );
    assert_eq!(
        notice("rejected", Weekly, Some(1.0)),
        "Weekly Claude limit reached."
    );
    assert_eq!(
        notice("rejected", FiveHour, None),
        "5-hour Claude limit reached."
    );
    assert_eq!(
        notice("rejected", Other, None),
        "Claude usage limit reached."
    );
    assert_eq!(
        notice("allowed_warning", Other, Some(0.9)),
        "You are close to your Claude usage limit."
    );
    assert_eq!(
        notice("allowed_warning", Weekly, None),
        "You are close to your Claude usage limit."
    );
}

#[test]
fn two_warnings_in_one_run_keep_the_more_severe() {
    let at = |status, used| {
        AgentEvent::RateLimit(
            LimitNotice::from_status(status, Some(5), LimitWindow::FiveHour, Some(used)).unwrap(),
        )
    };
    let mut transcript = Transcript::default();
    transcript.push_user("hi", 0);
    transcript.apply(AgentEvent::RunStarted, 1);
    transcript.apply(at("allowed_warning", 0.95), 2);
    transcript.apply(at("allowed_warning", 0.7), 3);
    assert_eq!(transcript.limit().and_then(|l| l.used), Some(95));
    transcript.apply(at("rejected", 1.0), 4);
    assert!(transcript.limit().is_some_and(|l| l.rejected));
    transcript.apply(at("allowed_warning", 0.9), 5);
    assert!(transcript.limit().is_some_and(|l| l.rejected));
}
