use super::resume::*;
use crate::model::copilot::{AgentEvent, CliSession, Transcript};

fn answered(transcript: &mut Transcript, question: &str, reply: &str, at: i64) {
    transcript.push_user(question, at);
    transcript.apply(AgentEvent::RunStarted, at);
    transcript.apply(AgentEvent::TextStart, at);
    transcript.apply(AgentEvent::TextDelta(reply.into()), at);
    transcript.apply(AgentEvent::TextEnd, at);
    transcript.apply(AgentEvent::RunFinished, at);
}

/// A chat with one answered turn, and the session that turn left.
fn chat() -> (Transcript, CliSession) {
    let mut transcript = Transcript::default();
    answered(&mut transcript, "hello", "hi", 10);
    let cli = remember("abc-123".into(), "haiku", transcript.messages(), 10);
    (transcript, cli)
}

#[test]
fn the_next_message_continues_the_session() {
    let (mut transcript, cli) = chat();
    assert_eq!(cli.covers, 2);
    transcript.push_user_with("and now?", Some("<view/>".into()), 20);
    let plan = plan(Some(&cli), transcript.messages(), "haiku");
    assert_eq!(plan, Ok("abc-123".to_owned()));
}

#[test]
fn the_model_is_compared_without_spaces() {
    let (mut transcript, cli) = chat();
    transcript.push_user("more", 20);
    assert_eq!(
        plan(Some(&cli), transcript.messages(), " haiku "),
        Ok("abc-123".into())
    );
}

#[test]
fn a_chat_with_no_session_or_an_odd_id_replays() {
    let (mut transcript, mut cli) = chat();
    transcript.push_user("more", 20);
    assert_eq!(
        plan(None, transcript.messages(), "haiku"),
        Err(Fallback::NoSession)
    );
    for id in ["", "../x", "a b"] {
        cli.id = id.into();
        assert_eq!(
            plan(Some(&cli), transcript.messages(), "haiku"),
            Err(Fallback::NoSession),
            "{id:?}"
        );
    }
}

#[test]
fn another_model_replays() {
    let (mut transcript, cli) = chat();
    transcript.push_user("more", 20);
    assert_eq!(
        plan(Some(&cli), transcript.messages(), "sonnet"),
        Err(Fallback::ModelChanged)
    );
}

#[test]
fn a_compaction_after_the_session_replays() {
    let (mut transcript, cli) = chat();
    assert!(transcript.insert_compaction(2, "we said hello", 30));
    transcript.push_user("more", 40);
    assert_eq!(
        plan(Some(&cli), transcript.messages(), "haiku"),
        Err(Fallback::Compacted)
    );
}

#[test]
fn a_compaction_before_the_session_does_not_matter() {
    let mut transcript = Transcript::default();
    answered(&mut transcript, "hello", "hi", 1);
    assert!(transcript.insert_compaction(2, "we said hello", 5));
    answered(&mut transcript, "again", "yes", 10);
    let cli = remember("abc-123".into(), "haiku", transcript.messages(), 10);
    transcript.push_user("more", 20);
    assert_eq!(
        plan(Some(&cli), transcript.messages(), "haiku"),
        Ok("abc-123".into())
    );
}

#[test]
fn an_edited_chat_replays() {
    let (_, cli) = chat();
    let mut other = Transcript::default();
    answered(&mut other, "hello", "something else", 10);
    other.push_user("more", 20);
    assert_eq!(
        plan(Some(&cli), other.messages(), "haiku"),
        Err(Fallback::Edited)
    );
    // A retried turn leaves fewer messages than the session covers.
    let (mut transcript, cli) = chat();
    transcript.retract_last_turn();
    transcript.push_user("hello again", 20);
    assert_eq!(
        plan(Some(&cli), transcript.messages(), "haiku"),
        Err(Fallback::Edited)
    );
}

#[test]
fn anything_but_one_new_user_message_replays() {
    let (mut transcript, cli) = chat();
    assert_eq!(
        plan(Some(&cli), transcript.messages(), "haiku"),
        Err(Fallback::NotNext)
    );
    transcript.push_user("one", 20);
    transcript.push_user("two", 21);
    assert_eq!(
        plan(Some(&cli), transcript.messages(), "haiku"),
        Err(Fallback::NotNext)
    );
}

#[test]
fn the_fingerprint_follows_what_the_model_is_told() {
    let (transcript, cli) = chat();
    assert_eq!(fingerprint(transcript.messages()), cli.fingerprint);
    assert_ne!(fingerprint(&transcript.messages()[..1]), cli.fingerprint);
}
