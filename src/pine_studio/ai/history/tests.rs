use super::*;
use crate::store::Store;

fn exchange(n: usize) -> Vec<Turn> {
    (0..n)
        .flat_map(|i| {
            [
                Turn::User(format!("question {i}")),
                Turn::Assistant {
                    text: format!("answer {i}"),
                    mode: Mode::Ask,
                },
            ]
        })
        .collect()
}

fn pending(text: &str) -> Pending {
    Pending {
        text: text.to_owned(),
        mode: Mode::Ask,
        started_ms: 1,
    }
}

/// A library with chat `id` of `script` holding `turns`, last updated at `at`.
fn library_with(id: &str, script: &str, turns: &[Turn], at: i64) -> Library {
    let mut library = Library::default();
    library.create(id, script, pending("q"), at, &Pick::default());
    library.save(id, turns, &UsageTotals::default(), at);
    library
}

fn add(library: &mut Library, id: &str, script: &str, turns: &[Turn], at: i64) {
    library.create(id, script, pending("q"), at, &Pick::default());
    library.save(id, turns, &UsageTotals::default(), at);
}

const OLD: &str = r#"{"conversations":[
    {"script_id":"s1","used_ms":5,"turns":[
        {"role":"user","text":"why does it repaint?"},
        {"role":"assistant","text":"because","mode":"ask"}]},
    {"script_id":"s2","used_ms":9,"turns":[
        {"role":"assistant","text":"x","mode":"ask"},
        {"role":"user","text":"why?"},
        {"role":"assistant","text":"because","mode":"planning"}]}
]}"#;

#[test]
fn an_old_one_per_script_history_becomes_one_chat_per_script() {
    let mut library: Library = serde_json::from_str(OLD).unwrap();
    library.settle();
    assert_eq!(library.chats.len(), 2);
    let one = library.chat("legacy-s1").unwrap();
    assert_eq!(one.script_id, "s1");
    assert_eq!(
        one.turns(),
        [
            Turn::User("why does it repaint?".into()),
            Turn::Assistant {
                text: "because".into(),
                mode: Mode::Ask
            }
        ]
    );
    assert_eq!(one.title, normalize_title("why does it repaint?").unwrap());
    // The leading reply is dropped, and "planning" is a plan.
    assert_eq!(
        library.chat("legacy-s2").unwrap().turns(),
        [
            Turn::User("why?".into()),
            Turn::Assistant {
                text: "because".into(),
                mode: Mode::Plan
            }
        ]
    );
    assert!(
        !serde_json::to_string(&library)
            .unwrap()
            .contains("conversations")
    );
}

#[test]
fn migrating_twice_changes_nothing() {
    let mut once: Library = serde_json::from_str(OLD).unwrap();
    once.settle();
    let mut twice: Library = serde_json::from_str(&serde_json::to_string(&once).unwrap()).unwrap();
    twice.settle();
    assert_eq!(once, twice);
    let mut again: Library = serde_json::from_str(OLD).unwrap();
    again.settle();
    assert_eq!(once, again);
}

#[test]
fn a_chat_round_trips_with_modes_interrupted_turns_and_pending() {
    let mut library = Library::default();
    library.create("a", "s", pending("what next"), 3, &Pick::default());
    library.save(
        "a",
        &[
            Turn::User("a".into()),
            Turn::Assistant {
                text: "b".into(),
                mode: Mode::Edit,
            },
            Turn::User("c".into()),
            Turn::Interrupted { mode: Mode::Plan },
        ],
        &UsageTotals::default(),
        4,
    );
    library.begin("a", pending("again"), 6);
    let json = serde_json::to_string(&library).unwrap();
    let back: Library = serde_json::from_str(&json).unwrap();
    assert_eq!(back, library);
    let chat = back.chat("a").unwrap();
    assert_eq!(chat.pending, Some(pending("again")));
    assert_eq!(chat.opened_ms, 6);
    assert!(matches!(
        chat.turns()[3],
        Turn::Interrupted { mode: Mode::Plan }
    ));
}

#[test]
fn a_summary_round_trips_and_may_open_a_chat() {
    let mut turns = exchange(2);
    turns.push(Turn::Summary("Gist.".into()));
    turns.extend(exchange(1));
    let library = library_with("a", "s", &turns, 1);
    let json = serde_json::to_string(&library).unwrap();
    assert!(json.contains(r#""role":"summary""#), "{json}");
    let back: Library = serde_json::from_str(&json).unwrap();
    assert_eq!(back.chat("a").unwrap().turns(), turns);
    // Old turns go first, and the summary that is left at the front stays: it is not a reply.
    let mut long = exchange(30);
    long.push(Turn::Summary("Gist.".into()));
    long.extend(exchange(1));
    let library = library_with("b", "s", &long, 1);
    let kept = library.chat("b").unwrap().turns();
    assert!(kept.len() <= MAX_TURNS);
    assert!(kept.iter().any(|turn| matches!(turn, Turn::Summary(_))));
    let mut opening = vec![Turn::Summary("Gist.".into())];
    opening.extend(exchange(1));
    let library = library_with("c", "s", &opening, 1);
    assert_eq!(library.chat("c").unwrap().turns(), opening);
}

#[test]
fn a_pick_round_trips_and_unknown_values_are_dropped() {
    let mut library = Library::default();
    let pick = Pick {
        model: Some("opus".to_owned()),
        effort: Some(Effort::Max),
    };
    library.create("a", "s", pending("q"), 1, &pick);
    let back: Library = serde_json::from_str(&serde_json::to_string(&library).unwrap()).unwrap();
    assert_eq!(back.chat("a").unwrap().pick(), pick);
    // Changed later.
    assert!(library.set_pick("a", &Pick::default()));
    let json = serde_json::to_string(&library).unwrap();
    assert!(
        !json.contains("\"model\"") && !json.contains("\"effort\""),
        "{json}"
    );
    assert!(!library.set_pick("gone", &pick));
    // A saved effort this version does not know, and a blank model, mean the defaults.
    let old: Library = serde_json::from_str(
        r#"{"chats":[{"id":"x","script_id":"s","turns":[{"role":"user","text":"q"}],"model":"  ","effort":"turbo"},
        {"id":"y","script_id":"s","turns":[{"role":"user","text":"q"}]}]}"#,
    )
    .unwrap();
    assert_eq!(old.chat("x").unwrap().pick(), Pick::default());
    assert_eq!(old.chat("y").unwrap().pick(), Pick::default());
}

#[test]
fn turns_and_characters_are_capped_oldest_first_and_a_chat_never_starts_with_a_reply() {
    let library = library_with("a", "s", &exchange(60), 1);
    let turns = library.chat("a").unwrap().turns();
    assert!(turns.len() <= MAX_TURNS);
    assert!(matches!(turns[0], Turn::User(_)));
    assert!(matches!(
        turns.last(),
        Some(Turn::Assistant { text, .. }) if text == "answer 59"
    ));
    let chunk = "x".repeat(30_000);
    let big: Vec<Turn> = (0..10)
        .flat_map(|_| {
            [
                Turn::User(chunk.clone()),
                Turn::Assistant {
                    text: chunk.clone(),
                    mode: Mode::Ask,
                },
            ]
        })
        .collect();
    let library = library_with("b", "s", &big, 1);
    let chat = library.chat("b").unwrap();
    assert!(chat.chars() <= MAX_CHAT_CHARS);
    assert!(matches!(chat.turns[0], Stored::User { .. }));
    let huge = library_with(
        "c",
        "s",
        &[Turn::User("日".repeat(MAX_TURN_CHARS + 500))],
        1,
    );
    let Turn::User(text) = &huge.chat("c").unwrap().turns()[0] else {
        panic!("a user turn")
    };
    assert_eq!(text.chars().count(), MAX_TURN_CHARS + 1);
    assert!(text.ends_with('…'));
}

#[test]
fn the_least_recently_updated_chats_go_first_over_the_count_and_the_total() {
    let mut library = Library::default();
    for i in 0..70 {
        add(&mut library, &format!("c{i}"), "s", &exchange(1), i);
    }
    assert_eq!(library.chats.len(), MAX_CHATS);
    assert!(library.chat("c69").is_some(), "the newest stays");
    assert!(library.chat("c0").is_none(), "the oldest goes");
    let chunk = "y".repeat(35_000);
    let mut library = Library::default();
    for i in 0..20 {
        add(
            &mut library,
            &format!("t{i}"),
            "s",
            &[
                Turn::User(chunk.clone()),
                Turn::Assistant {
                    text: chunk.clone(),
                    mode: Mode::Ask,
                },
            ],
            i,
        );
    }
    let total: usize = library.chats.iter().map(Chat::chars).sum();
    assert!(total <= MAX_TOTAL_CHARS, "{total}");
    assert!(library.chat("t19").is_some(), "the newest survives");
}

#[test]
fn a_pending_request_left_by_a_closed_app_becomes_an_interrupted_exchange() {
    let mut library = Library::default();
    library.create(
        "a",
        "s",
        Pending {
            text: "fix it".into(),
            mode: Mode::Edit,
            started_ms: 50,
        },
        50,
        &Pick::default(),
    );
    assert!(library.recover());
    let chat = library.chat("a").unwrap();
    assert_eq!(
        chat.turns(),
        [
            Turn::User("fix it".into()),
            Turn::Interrupted { mode: Mode::Edit }
        ]
    );
    assert!(chat.pending.is_none());
    assert!(!library.recover());
}

#[test]
fn latest_is_the_chat_opened_last_for_that_script_only() {
    let mut library = Library::default();
    add(&mut library, "a", "s", &exchange(1), 1);
    add(&mut library, "b", "s", &exchange(1), 2);
    add(&mut library, "z", "other", &exchange(1), 9);
    assert_eq!(library.latest("s").unwrap().id, "b");
    library.opened("a", 20);
    assert_eq!(library.latest("s").unwrap().id, "a");
    assert_eq!(library.latest("other").unwrap().id, "z");
    assert!(library.latest("none").is_none());
}

#[test]
fn summaries_list_only_the_scripts_chats_newest_first() {
    let mut library = Library::default();
    add(&mut library, "a", "s", &exchange(1), 1);
    add(&mut library, "b", "s", &exchange(1), 3);
    add(&mut library, "c", "s", &exchange(1), 2);
    add(&mut library, "z", "other", &exchange(1), 9);
    let ids: Vec<String> = library
        .summaries("s", 10)
        .into_iter()
        .map(|s| s.id)
        .collect();
    assert_eq!(ids, ["b", "c", "a"]);
    assert_eq!(library.summaries("s", 2).len(), 2);
}

#[test]
fn saving_into_a_chat_that_is_gone_does_not_bring_it_back() {
    let mut library = library_with("a", "s", &exchange(1), 1);
    assert!(library.remove("a"));
    assert!(!library.save("a", &exchange(1), &UsageTotals::default(), 2));
    assert!(library.chat("a").is_none());
}

#[test]
fn a_generated_title_never_replaces_a_chosen_one() {
    let mut library = library_with("a", "s", &exchange(1), 1);
    assert!(library.set_generated_title("a", "Generated"));
    assert!(!library.set_generated_title("a", "Another"));
    assert!(library.rename("a", "  Mine   now "));
    assert_eq!(library.chat("a").unwrap().title, "Mine now");
    assert!(!library.set_generated_title("a", "Theirs"));
}

#[test]
fn an_empty_rename_is_refused() {
    let mut library = library_with("a", "s", &exchange(1), 1);
    assert!(!library.rename("a", "   "));
    assert_eq!(library.chat("a").unwrap().title, DEFAULT_TITLE);
}

#[test]
fn scripts_that_are_gone_are_forgotten() {
    let mut library = Library::default();
    add(&mut library, "k", "keep", &exchange(1), 1);
    add(&mut library, "g", "gone", &exchange(1), 2);
    library.retain_scripts(&|id| id == "keep");
    assert!(library.chat("g").is_none());
    assert!(library.chat("k").is_some());
    library.remove_script("keep");
    assert!(library.is_empty());
}

#[test]
fn it_saves_loads_and_never_syncs() {
    let store = Store::open_in_memory().unwrap();
    assert!(store::read_for_tests(&store).is_empty());
    let library = library_with("a", "s", &exchange(2), 5);
    store.set_setting(KEY, &library).unwrap();
    assert_eq!(store::read_for_tests(&store), library);
    assert_eq!(
        crate::sync::record::policy::setting_policy(KEY),
        crate::sync::record::policy::SettingPolicy::Local
    );
}

#[test]
fn an_unreadable_saved_history_loads_as_empty() {
    let store = Store::open_in_memory().unwrap();
    store.set_setting(KEY, &"not a history").unwrap();
    assert!(store::read_for_tests(&store).is_empty());
    store
        .set_setting(KEY, &serde_json::json!({"chats": [{"script_id": 5}]}))
        .unwrap();
    assert!(store::read_for_tests(&store).is_empty());
}

#[test]
fn a_plan_reply_survives_a_save_as_a_plan() {
    let turns = vec![
        Turn::User("speed it up".to_owned()),
        Turn::Assistant {
            text: "1. a\n2. b".to_owned(),
            mode: Mode::Plan,
        },
    ];
    let stored: Vec<Stored> = turns.iter().map(Stored::from).collect();
    let text = serde_json::to_string(&stored).unwrap();
    assert!(text.contains("planning"));
    let back: Vec<Stored> = serde_json::from_str(&text).unwrap();
    let loaded: Vec<Turn> = back.into_iter().map(Turn::from).collect();
    assert_eq!(loaded, turns);
}

#[test]
fn a_chat_saved_before_usage_was_kept_loads_with_none() {
    let library: Library = serde_json::from_str(
        r#"{"chats":[{"id":"a","script_id":"s","title":"T","turns":[{"role":"user","text":"q"}]}]}"#,
    )
    .unwrap();
    assert!(library.chats[0].usage.is_empty());
}

#[test]
fn a_local_title_is_made_of_the_first_line_of_the_question() {
    assert_eq!(
        local_title("\n  explain the rsi length please\nand more"),
        normalize_title("explain the rsi length please")
    );
    assert_eq!(local_title("   "), None);
}
