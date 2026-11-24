use super::question::{Answer, MAX_OPTIONS, MAX_QUESTIONS, QuestionOption};
use super::*;
use serde_json::json;

fn option(label: &str) -> QuestionOption {
    QuestionOption {
        label: label.to_owned(),
        description: String::new(),
    }
}

fn question(text: &str, multi: bool) -> Question {
    Question {
        question: text.to_owned(),
        header: "H".to_owned(),
        options: vec![option("A"), option("B"), option("C")],
        multi_select: multi,
    }
}

fn answers(reply: Option<Reply>) -> Vec<(String, String)> {
    match reply {
        Some(Reply::Answered(list)) => list
            .into_iter()
            .map(|Answer { question, value }| (question, value))
            .collect(),
        other => panic!("not answered: {other:?}"),
    }
}

// MARK: Reading the tool's input

#[test]
fn the_input_is_cut_to_four_questions_of_four_options_and_blanks_are_dropped() {
    let many: Vec<_> = (0..MAX_QUESTIONS + 2)
        .map(|n| {
            json!({"question": format!("q{n}"), "options": (0..MAX_OPTIONS + 2).map(|o| json!({"label": format!("o{o}")})).collect::<Vec<_>>()})
        })
        .collect();
    let questions = question::parse(&json!({"questions": many})).unwrap();
    assert_eq!(questions.len(), MAX_QUESTIONS);
    assert!(questions.iter().all(|q| q.options.len() == MAX_OPTIONS));
    let blanks = json!({"questions": [
        {"question": " "},
        {"question": "ok", "options": [{"label": ""}, {"label": "x"}]},
    ]});
    let kept = question::parse(&blanks).unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].options, [option("x")]);
    assert!(question::parse(&json!({"questions": []})).is_none());
    assert!(question::parse(&json!({})).is_none());
}

// MARK: The card's state

#[test]
fn a_single_choice_holds_one_pick_and_the_last_click_wins() {
    let questions = vec![question("q", false)];
    let mut draft = Draft::new(&questions);
    assert!(!draft.is_complete());
    draft.pick(0, &questions[0], 0);
    draft.pick(0, &questions[0], 2);
    assert!(!draft.is_picked(0, 0) && draft.is_picked(0, 2));
    assert_eq!(answers(draft.reply(&questions)), [("q".into(), "C".into())]);
}

#[test]
fn a_multiple_choice_toggles_and_joins_the_labels_in_option_order() {
    let questions = vec![question("q", true)];
    let mut draft = Draft::new(&questions);
    draft.pick(0, &questions[0], 2);
    draft.pick(0, &questions[0], 0);
    draft.pick(0, &questions[0], 1);
    draft.pick(0, &questions[0], 1);
    assert_eq!(
        answers(draft.reply(&questions)),
        [("q".into(), "A, C".into())]
    );
    draft.pick(0, &questions[0], 0);
    draft.pick(0, &questions[0], 2);
    assert!(!draft.is_complete());
    assert!(draft.reply(&questions).is_none());
}

#[test]
fn other_needs_words_replaces_a_single_pick_and_adds_to_a_multiple_one() {
    let single = vec![question("one", false)];
    let mut draft = Draft::new(&single);
    draft.pick(0, &single[0], 1);
    draft.toggle_other(0, &single[0]);
    assert!(draft.other_open(0) && !draft.is_picked(0, 1));
    assert!(!draft.is_complete(), "an empty Other is no answer");
    *draft.other_mut(0).unwrap() = "  four hours  ".into();
    assert_eq!(
        answers(draft.reply(&single)),
        [("one".into(), "four hours".into())]
    );
    draft.pick(0, &single[0], 0);
    assert!(!draft.other_open(0), "picking an option closes Other");

    let multi = vec![question("many", true)];
    let mut draft = Draft::new(&multi);
    draft.pick(0, &multi[0], 0);
    draft.toggle_other(0, &multi[0]);
    *draft.other_mut(0).unwrap() = "custom".into();
    assert_eq!(
        answers(draft.reply(&multi)),
        [("many".into(), "A, custom".into())]
    );
    draft.toggle_other(0, &multi[0]);
    assert_eq!(answers(draft.reply(&multi)), [("many".into(), "A".into())]);
}

#[test]
fn every_question_must_be_answered_before_the_reply_is_ready() {
    let questions = vec![question("first", false), question("second", true)];
    let mut draft = Draft::new(&questions);
    draft.pick(0, &questions[0], 0);
    assert!(draft.reply(&questions).is_none());
    draft.pick(1, &questions[1], 1);
    assert_eq!(
        answers(draft.reply(&questions)),
        [("first".into(), "A".into()), ("second".into(), "B".into())]
    );
    assert!(draft.fits(&questions) && !draft.fits(&questions[..1]));
}

#[test]
fn only_one_single_choice_question_answers_on_a_click() {
    assert!(Draft::answers_on_click(&[question("q", false)]));
    assert!(!Draft::answers_on_click(&[question("q", true)]));
    assert!(!Draft::answers_on_click(&[
        question("a", false),
        question("b", false)
    ]));
}

#[test]
fn a_click_past_the_options_changes_nothing() {
    let questions = vec![question("q", false)];
    let mut draft = Draft::new(&questions);
    draft.pick(0, &questions[0], 9);
    draft.pick(5, &questions[0], 0);
    assert!(!draft.is_complete());
}

// MARK: In the transcript

fn asked() -> Vec<AgentEvent> {
    vec![
        AgentEvent::RunStarted,
        AgentEvent::TextDelta("Let me check.".into()),
        AgentEvent::Ask {
            request_id: "r1".into(),
            questions: vec![question("q", false)],
        },
    ]
}

fn ask_part(transcript: &Transcript) -> (&str, &Option<Reply>) {
    transcript
        .messages()
        .iter()
        .flat_map(|message| &message.parts)
        .find_map(|part| match part {
            Part::Ask {
                request_id, reply, ..
            } => Some((request_id.as_str(), reply)),
            _ => None,
        })
        .expect("an ask part")
}

#[test]
fn a_question_waits_in_the_message_until_it_is_answered() {
    let mut transcript = Transcript::default();
    transcript.push_user("hi", 0);
    for event in asked() {
        transcript.apply(event, 1);
    }
    assert_eq!(ask_part(&transcript), ("r1", &None));
    let reply = Reply::Answered(vec![Answer {
        question: "q".into(),
        value: "A".into(),
    }]);
    assert!(transcript.answer_ask("r1", reply.clone()));
    assert_eq!(ask_part(&transcript), ("r1", &Some(reply)));
    assert!(
        !transcript.answer_ask("r1", Reply::Skipped),
        "an answer is given once"
    );
    assert!(!transcript.answer_ask("nope", Reply::Skipped));
}

#[test]
fn a_question_left_open_is_skipped_when_the_run_stops_fails_or_is_read_back() {
    for end in [
        AgentEvent::RunFinished,
        AgentEvent::RunError {
            message: "x".into(),
        },
    ] {
        let mut transcript = Transcript::default();
        transcript.push_user("hi", 0);
        for event in asked() {
            transcript.apply(event, 1);
        }
        transcript.apply(end, 2);
        assert_eq!(ask_part(&transcript).1, &Some(Reply::Skipped));
    }
    let mut stopped = Transcript::default();
    stopped.push_user("hi", 0);
    for event in asked() {
        stopped.apply(event, 1);
    }
    stopped.finish_cancelled(2);
    assert_eq!(ask_part(&stopped).1, &Some(Reply::Skipped));

    let mut running = Transcript::default();
    running.push_user("hi", 0);
    for event in asked() {
        running.apply(event, 1);
    }
    let restored = Transcript::restore(running.messages().to_vec(), 5);
    assert_eq!(ask_part(&restored).1, &Some(Reply::Skipped));
}

#[test]
fn the_question_is_not_in_what_the_model_is_replayed() {
    let mut transcript = Transcript::default();
    transcript.push_user("hi", 0);
    for event in asked() {
        transcript.apply(event, 1);
    }
    transcript.apply(AgentEvent::RunFinished, 2);
    let text = transcript.messages().last().unwrap().text();
    assert_eq!(text, "Let me check.");
}
