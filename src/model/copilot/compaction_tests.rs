use super::compaction::AUTO_COMPACT_TOKENS;
use super::*;

fn turn(transcript: &mut Transcript, question: &str, answer: &str, context: u64) {
    transcript.push_user(question, 0);
    transcript.apply(AgentEvent::RunStarted, 1);
    transcript.apply(AgentEvent::TextDelta(answer.to_owned()), 2);
    transcript.apply(
        AgentEvent::Usage(TurnUsage {
            models: Vec::new(),
            context,
            window: 0,
        }),
        3,
    );
    transcript.apply(AgentEvent::RunFinished, 4);
}

#[test]
fn only_an_exact_compact_is_the_command() {
    assert_eq!(parse_command("/new"), Some(Command::New));
    assert_eq!(parse_command(" /new \n"), Some(Command::New));
    assert_eq!(
        parse_command("/new chat"),
        Some(Command::Unknown("new".into()))
    );
    assert_eq!(parse_command("/compact"), Some(Command::Compact));
    assert_eq!(parse_command("  /compact \n"), Some(Command::Compact));
    assert_eq!(
        parse_command("/compact now"),
        Some(Command::Unknown("compact".into()))
    );
    assert_eq!(
        parse_command("/Compact"),
        Some(Command::Unknown("Compact".into()))
    );
    assert_eq!(
        parse_command("/help"),
        Some(Command::Unknown("help".into()))
    );
}

#[test]
fn text_that_only_starts_with_a_slash_is_a_message() {
    for text in [
        "compact",
        "/",
        "  /  ",
        "/usr/bin is what?",
        "/1/2 of it",
        "what is /compact",
    ] {
        assert_eq!(parse_command(text), None, "{text}");
    }
}

#[test]
fn nothing_is_compacted_in_an_empty_or_running_conversation() {
    let mut transcript = Transcript::default();
    assert_eq!(transcript.compaction_point(), None);
    transcript.push_user("hi", 0);
    transcript.apply(AgentEvent::RunStarted, 1);
    assert_eq!(transcript.compaction_point(), None);
}

#[test]
fn a_short_conversation_is_summarised_whole() {
    let mut transcript = Transcript::default();
    turn(&mut transcript, "one", "a", 10);
    turn(&mut transcript, "two", "b", 10);
    assert_eq!(transcript.messages().len(), 4);
    assert_eq!(transcript.compaction_point(), Some(4));
}

#[test]
fn the_last_two_user_turns_stay_out_of_a_long_summary() {
    let mut transcript = Transcript::default();
    for i in 0..4 {
        turn(&mut transcript, &format!("q{i}"), &format!("a{i}"), 10);
    }
    // q0 a0 q1 a1 q2 a2 q3 a3: q2 and q3 are kept.
    assert_eq!(transcript.compaction_point(), Some(4));
    assert!(transcript.insert_compaction(4, "  the gist  ", 9));
    let marker = &transcript.messages()[4];
    assert_eq!(marker.compaction(), Some("the gist"));
    assert_eq!(marker.text(), "");
    assert_eq!(transcript.messages().len(), 9);
    assert_eq!(transcript.messages()[5].text(), "q2");
}

#[test]
fn a_second_compaction_counts_from_the_first_marker() {
    let mut transcript = Transcript::default();
    for i in 0..4 {
        turn(&mut transcript, &format!("q{i}"), "a", 10);
    }
    transcript.insert_compaction(4, "first", 9);
    // After the marker: q2 a q3 a (4 messages), so all of them are summarised.
    assert_eq!(transcript.compaction_point(), Some(9));
    for i in 4..6 {
        turn(&mut transcript, &format!("q{i}"), "a", 10);
    }
    // After the marker: q2 a q3 a q4 a q5 a: keep q4 and q5.
    assert_eq!(transcript.compaction_point(), Some(9));
    transcript.insert_compaction(9, "second", 10);
    assert_eq!(
        transcript.compaction_point(),
        Some(transcript.messages().len())
    );
}

#[test]
fn nothing_new_after_a_marker_is_nothing_to_compact() {
    let mut transcript = Transcript::default();
    turn(&mut transcript, "one", "a", 10);
    transcript.insert_compaction(2, "gist", 9);
    assert_eq!(transcript.compaction_point(), None);
}

#[test]
fn an_empty_summary_or_a_running_reply_changes_nothing() {
    let mut transcript = Transcript::default();
    turn(&mut transcript, "one", "a", 10);
    assert!(!transcript.insert_compaction(2, "   ", 9));
    assert!(!transcript.insert_compaction(99, "gist", 9));
    assert_eq!(transcript.messages().len(), 2);
    transcript.push_user("again", 5);
    transcript.apply(AgentEvent::RunStarted, 6);
    assert!(!transcript.insert_compaction(2, "gist", 9));
    assert_eq!(transcript.messages().len(), 4);
}

#[test]
fn automatic_compaction_starts_above_the_threshold() {
    let mut transcript = Transcript::default();
    turn(&mut transcript, "one", "a", AUTO_COMPACT_TOKENS);
    assert!(!transcript.wants_compaction());
    let mut over = Transcript::default();
    turn(&mut over, "one", "a", AUTO_COMPACT_TOKENS + 1);
    assert!(over.wants_compaction());
    over.insert_compaction(2, "gist", 9);
    assert!(
        !over.wants_compaction(),
        "the context is forgotten and nothing is new"
    );
    assert_eq!(over.usage().context(), 0);
}

#[test]
fn a_marker_is_not_the_users_last_turn_and_is_saved_and_read_back() {
    let mut transcript = Transcript::default();
    turn(&mut transcript, "one", "a", 10);
    transcript.insert_compaction(2, "gist", 9);
    assert_eq!(transcript.user_messages(), 1);
    assert_eq!(transcript.retract_last_turn().as_deref(), Some("one"));
    assert!(transcript.messages().is_empty());

    let mut again = Transcript::default();
    turn(&mut again, "one", "a", 10);
    again.insert_compaction(2, "gist", 9);
    let json = serde_json::to_string(again.messages()).unwrap();
    let back: Vec<Message> = serde_json::from_str(&json).unwrap();
    assert_eq!(back, again.messages());
    let restored = Transcript::restore(back, 20);
    let next = restored.messages().iter().flat_map(|m| &m.parts).count();
    assert_eq!(next, 3);
}

#[test]
fn a_save_without_markers_loads_as_before() {
    let old = r#"[{"id":1,"role":"User","parts":[{"Text":{"id":2,"text":"hi"}}],"created_ms":0,"completed_ms":0,"status":"Done"}]"#;
    let messages: Vec<Message> = serde_json::from_str(old).unwrap();
    assert!(messages[0].compaction().is_none());
    assert_eq!(messages[0].text(), "hi");
}

#[test]
fn the_point_rule_works_on_bare_turn_kinds() {
    use super::compaction::{TurnKind::*, compaction_point};
    assert_eq!(
        compaction_point(&[User, Reply, User, Reply, User, Reply]),
        Some(2)
    );
    assert_eq!(compaction_point(&[User, Reply]), Some(2));
    assert_eq!(compaction_point(&[User, Reply, Marker]), None);
    assert_eq!(compaction_point(&[]), None);
}
