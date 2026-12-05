use super::session::{INTERRUPTED, RESTART_TOOL};
use super::*;
use serde_json::json;

fn exchange(question: &str, answer: &str) -> Vec<Message> {
    let mut transcript = Transcript::default();
    transcript.push_user(question, 1);
    transcript.apply(AgentEvent::RunStarted, 2);
    transcript.apply(AgentEvent::TextStart, 2);
    transcript.apply(AgentEvent::TextDelta(answer.to_owned()), 2);
    transcript.apply(AgentEvent::TextEnd, 2);
    transcript.apply(AgentEvent::RunFinished, 3);
    transcript.messages().to_vec()
}

fn open_turn() -> Vec<Message> {
    let mut transcript = Transcript::default();
    transcript.push_user("q", 1);
    transcript.apply(AgentEvent::RunStarted, 2);
    transcript.apply(
        AgentEvent::ToolStart {
            call_id: "c".into(),
            name: "get_candles".into(),
            input: json!({"n": 1}),
        },
        2,
    );
    transcript.apply(AgentEvent::TextStart, 2);
    transcript.apply(AgentEvent::TextDelta("half".into()), 2);
    transcript.messages().to_vec()
}

#[test]
fn a_library_survives_a_round_trip_through_json() {
    let mut library = Library::default();
    library.create("a", &exchange("hi", "hello"), 10);
    let json = serde_json::to_string(&library).unwrap();
    let back: Library = serde_json::from_str(&json).unwrap();
    assert_eq!(back, library);
    let session = back.get("a").unwrap();
    assert_eq!(session.title, DEFAULT_TITLE);
    assert_eq!(session.messages.len(), 2);
    assert!(!session.archived);
}

#[test]
fn a_restored_transcript_continues_its_ids_and_closes_a_running_reply() {
    let mut restored = Transcript::restore(open_turn(), 99);
    assert!(!restored.is_running());
    let last = restored.messages().last().unwrap();
    assert_eq!(last.status, Status::Stopped);
    assert!(matches!(
        &last.parts[0],
        Part::Tool {
            state: ToolState::Cancelled,
            ..
        }
    ));
    let before = restored.messages().iter().map(|m| m.id).max().unwrap();
    restored.push_user("again", 100);
    assert!(restored.messages().last().unwrap().id > before);
}

#[test]
fn saving_messages_to_a_missing_session_does_not_bring_it_back() {
    let mut library = Library::default();
    assert!(!library.save_messages("gone", &exchange("a", "b"), 5));
    assert!(library.is_empty());
    library.create("x", &exchange("a", "b"), 1);
    assert!(library.save_messages("x", &exchange("c", "d"), 7));
    assert_eq!(library.get("x").unwrap().updated_ms, 7);
    assert!(library.remove("x"));
    assert!(!library.save_messages("x", &exchange("e", "f"), 9));
}

#[test]
fn the_menu_lists_newest_first_and_at_most_the_limit() {
    let mut library = Library::default();
    for (id, at) in [("a", 1), ("b", 3), ("c", 2)] {
        library.create(id, &exchange("q", "a"), at);
    }
    let ids: Vec<_> = library.summaries(2).into_iter().map(|s| s.id).collect();
    assert_eq!(ids, ["b", "c"]);
}

#[test]
fn caps_trim_the_oldest_and_never_start_with_a_reply() {
    let mut library = Library::default();
    let mut messages = Vec::new();
    for n in 0..150 {
        messages.extend(exchange(&format!("q{n}"), "a"));
    }
    library.create("long", &messages, 1);
    let kept = &library.get("long").unwrap().messages;
    assert_eq!(kept.len(), 200);
    assert_eq!(kept[0].role, Role::User);
    // 300 messages cut to 200 would start on a reply when the cut is odd.
    messages.remove(0);
    library.save_messages("long", &messages, 2);
    assert_eq!(library.get("long").unwrap().messages[0].role, Role::User);

    let mut many = Library::default();
    for n in 0..60 {
        many.create(&format!("s{n}"), &exchange("q", "a"), n);
    }
    assert_eq!(many.len(), 50);
    assert!(many.contains("s59") && !many.contains("s0"));
}

#[test]
fn a_part_and_the_total_are_capped() {
    let mut library = Library::default();
    let big = "x".repeat(70_000);
    library.create("a", &exchange("q", &big), 1);
    let Part::Text { text, .. } = &library.get("a").unwrap().messages[1].parts[0] else {
        panic!("text part");
    };
    assert!(text.chars().count() <= 60_001);

    let mut library = Library::default();
    for n in 0..40 {
        library.create(&format!("s{n}"), &exchange("q", &"y".repeat(59_000)), n);
    }
    // 40 * 59k is over the 2M total: the oldest conversations went.
    assert!(library.len() < 40 && library.len() > 20);
    assert!(library.contains("s39") && !library.contains("s0"));

    let mut transcript = Transcript::default();
    transcript.push_user("q", 1);
    transcript.apply(AgentEvent::RunStarted, 1);
    transcript.apply(
        AgentEvent::ToolStart {
            call_id: "c".into(),
            name: "t".into(),
            input: json!({"blob": "z".repeat(9_000)}),
        },
        1,
    );
    transcript.apply(
        AgentEvent::ToolResult {
            call_id: "c".into(),
            preview: "ok".into(),
            error: Some("e".repeat(9_000)),
        },
        1,
    );
    let mut library = Library::default();
    library.create("t", transcript.messages(), 1);
    let Part::Tool { input, state, .. } = &library.get("t").unwrap().messages[1].parts[0] else {
        panic!("tool part");
    };
    assert!(input.as_str().is_some_and(|s| s.chars().count() <= 4_001));
    assert!(matches!(state, ToolState::Failed { error } if error.chars().count() <= 4_001));
}

#[test]
fn recovery_marks_an_open_reply_and_running_tools_and_replays_nothing() {
    let mut library = Library::default();
    library.create("a", &open_turn(), 1);
    assert!(library.recover());
    let reply = &library.get("a").unwrap().messages[1];
    assert_eq!(reply.status, Status::Failed(INTERRUPTED.to_owned()));
    assert!(reply.completed_ms.is_some());
    assert!(matches!(
        &reply.parts[0],
        Part::Tool { state: ToolState::Failed { error }, .. } if error == RESTART_TOOL
    ));
    assert_eq!(library.get("a").unwrap().messages.len(), 2);
    assert!(!library.recover(), "a second pass finds nothing to repair");
}

#[test]
fn a_chosen_name_wins_over_a_generated_one() {
    let mut library = Library::default();
    library.create("a", &exchange("q", "a"), 1);
    assert!(library.rename("a", "  My   plan "));
    assert_eq!(library.get("a").unwrap().title, "My plan");
    assert!(!library.set_generated_title("a", "Something Else"));
    assert!(!library.rename("a", "   "));
    library.create("b", &exchange("q", "a"), 1);
    assert!(library.set_generated_title("b", "Generated"));
    assert_eq!(library.get("b").unwrap().title, "Generated");
}

#[test]
fn titles_are_cleaned_up() {
    let n = |raw: &str| normalize_title(raw);
    assert_eq!(
        n("Title: \"BTC momentum check\"\nmore"),
        Some("BTC Momentum Check".into())
    );
    assert_eq!(
        n("<think>hmm\nlines</think>\n\n  `Setting up an alert`  "),
        Some("Setting Up an Alert".into())
    );
    assert_eq!(
        n("**Conversation:** Reading the RSI of SOL/USDT"),
        Some("Reading the RSI of SOL/USDT".into())
    );
    assert_eq!(
        n("the plan for the week"),
        Some("The Plan for the Week".into())
    );
    assert_eq!(
        n("Why does BTCUSD gap?"),
        Some("Why Does BTCUSD Gap?".into())
    );
    assert_eq!(n("   \n  "), None);
    assert_eq!(n("<think>never closed"), None);
    let long = n(&"word ".repeat(30)).unwrap();
    assert_eq!(long.chars().count(), 50);
    assert!(long.ends_with("..."));
}

#[test]
fn the_title_request_quotes_both_sides_and_is_capped() {
    let request = title_request("my question", &"r".repeat(5_000));
    assert!(request.contains("<user>\nmy question\n</user>"));
    assert!(request.len() < 3_300);
}

#[test]
fn a_chat_saved_before_the_pickers_loads_with_no_pick_and_a_pick_round_trips() {
    let old = json!({"sessions": [{"id": "a", "title": "Old", "messages": []}]});
    let mut library: Library = serde_json::from_value(old).unwrap();
    assert_eq!(library.get("a").unwrap().pick(), Pick::default());
    let pick = Pick {
        model: Some("opus".into()),
        effort: Some(Effort::XHigh),
    };
    assert!(library.set_pick("a", &pick));
    assert!(!library.set_pick("gone", &pick));
    let again: Library = serde_json::from_str(&serde_json::to_string(&library).unwrap()).unwrap();
    assert_eq!(again.get("a").unwrap().pick(), pick);
    assert_eq!(again.get("a").unwrap().effort.as_deref(), Some("xhigh"));
}

#[test]
fn an_effort_or_model_this_version_cannot_use_is_dropped_when_read() {
    let odd = json!({"sessions": [{"id": "a", "model": "  ", "effort": "turbo"}]});
    let library: Library = serde_json::from_value(odd).unwrap();
    assert_eq!(library.get("a").unwrap().pick(), Pick::default());
}

fn binding() -> RangeBinding {
    RangeBinding {
        chart_id: "7".to_owned(),
        from_ms: 1_000,
        to_ms: 9_000,
    }
}

#[test]
fn a_bound_session_keeps_its_range_and_name_through_a_round_trip() {
    let mut library = Library::default();
    let mut transcript = Transcript::default();
    transcript.push_user_with("Explain this range", Some("facts".to_owned()), 1);
    library.create_bound("a", transcript.messages(), "Explain BTC", &binding(), 10);
    let back: Library = serde_json::from_str(&serde_json::to_string(&library).unwrap()).unwrap();
    assert_eq!(back, library);
    let session = back.get("a").unwrap();
    assert_eq!(session.range, Some(binding()));
    assert_eq!(session.title, "Explain BTC");
    assert!(!session.has_default_title());
    assert_eq!(session.messages[0].hidden.as_deref(), Some("facts"));
}

#[test]
fn a_generated_title_does_not_replace_the_name_of_a_bound_chat() {
    let mut library = Library::default();
    library.create_bound("a", &exchange("q", "a"), "Explain BTC", &binding(), 10);
    assert!(!library.set_generated_title("a", "Something else"));
    assert_eq!(library.get("a").unwrap().title, "Explain BTC");
}

#[test]
fn a_save_from_before_ranges_still_loads_with_none() {
    let old = r#"{"sessions":[{"id":"a","title":"Old","created_ms":1,"updated_ms":2,"archived":false,
        "messages":[{"id":1,"role":"User","parts":[{"Text":{"id":2,"text":"hi"}}],"created_ms":1,
        "completed_ms":1,"status":"Done"}]}]}"#;
    let library: Library = serde_json::from_str(old).expect("an old save loads");
    let session = library.get("a").unwrap();
    assert_eq!(session.range, None);
    assert_eq!(session.messages[0].hidden, None);
}

#[test]
fn an_ordinary_chat_saves_no_range_and_no_hidden_text() {
    let mut library = Library::default();
    library.create("a", &exchange("hi", "hello"), 10);
    let json = serde_json::to_string(&library).unwrap();
    assert!(!json.contains("hidden"), "{json}");
    assert_eq!(library.get("a").unwrap().range, None);
}

fn photo(name: &str) -> crate::model::attachment::AttachmentRef {
    crate::model::attachment::AttachmentRef {
        id: format!("id-{name}"),
        media_type: "image/png".into(),
        name: name.into(),
        width: 4,
        height: 3,
    }
}

#[test]
fn a_chat_saved_before_images_still_loads() {
    let old = serde_json::to_string(&exchange("q", "a")).unwrap();
    assert!(!old.contains("Image"));
    let back: Vec<Message> = serde_json::from_str(&old).unwrap();
    assert_eq!(back.len(), 2);
    assert!(back.iter().all(|message| message.images().is_empty()));
}

#[test]
fn an_image_part_survives_saving_and_loading() {
    let mut transcript = Transcript::default();
    transcript.push_user_images("look", None, vec![photo("a.png"), photo("b.png")], 1);
    let json = serde_json::to_string(transcript.messages()).unwrap();
    let back: Vec<Message> = serde_json::from_str(&json).unwrap();
    assert_eq!(back, transcript.messages());
    let message = &back[0];
    assert!(matches!(message.parts[0], Part::Image { .. }));
    assert!(matches!(message.parts[1], Part::Image { .. }));
    assert!(matches!(message.parts[2], Part::Text { .. }));
    assert_eq!(message.text(), "look");
    assert_eq!(
        message.text_with_images(),
        "look\n\n[image: a.png]\n\n[image: b.png]"
    );
    let mut restored = Transcript::restore(back, 9);
    restored.push_user("next", 10);
    let ids: Vec<u64> = restored
        .messages()
        .iter()
        .flat_map(|message| message.parts.iter())
        .map(|part| match part {
            Part::Text { id, .. } | Part::Image { id, .. } => *id,
            _ => 0,
        })
        .collect();
    let mut unique = ids.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(ids.len(), unique.len(), "ids stay unique after a restore");
}

#[test]
fn an_image_only_message_keeps_no_empty_text_part() {
    let mut transcript = Transcript::default();
    transcript.push_user_images("", None, vec![photo("a.png")], 1);
    let message = &transcript.messages()[0];
    assert_eq!(message.parts.len(), 1);
    assert_eq!(message.text_with_images(), "[image: a.png]");
    assert_eq!(transcript.last_user_images(), vec![photo("a.png")]);
}
