use super::*;

const ON: Env = Env {
    web: true,
    helpers: true,
};

fn built(text: &str) -> Built {
    build(text, ON).expect("a command").expect("builds")
}

fn error(text: &str) -> CommandError {
    build(text, ON).expect("a command").expect_err("refused")
}

#[test]
fn the_catalog_matches_the_pop_up_and_names_real_helpers() {
    for workflow in &WORKFLOWS {
        let entry = crate::model::copilot::SLASH_COMMANDS
            .iter()
            .find(|c| c.name.strip_prefix('/') == Some(workflow.name))
            .unwrap_or_else(|| panic!("{} is not in the pop-up", workflow.name));
        assert_eq!(entry.description, workflow.description);
        assert!(entry.takes_arguments);
        assert!(workflow.hint.starts_with("Usage:"));
        assert!(!workflow.agents.is_empty());
    }
    let mut names: Vec<_> = WORKFLOWS.iter().map(|w| w.name).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), WORKFLOWS.len());
}

#[test]
fn tokens_group_quotes_like_openchart() {
    assert_eq!(tokens("3 research Google"), ["3", "research", "Google"]);
    assert_eq!(
        tokens("2 \"is gold a hedge\" now"),
        ["2", "is gold a hedge", "now"]
    );
    assert_eq!(tokens("'a b' c"), ["a b", "c"]);
    assert_eq!(tokens("it's fine"), ["it", "'", "s", "fine"]);
    assert!(tokens("   ").is_empty());
}

#[test]
fn templates_expand_with_the_rest_in_the_last_slot() {
    assert_eq!(
        expand("$1 $2", "3 research this company"),
        "3 research this company"
    );
    assert_eq!(expand("$1 $2", "3 \"a b\" c"), "3 a b c");
    assert_eq!(expand("$1 $2", "3"), "3");
    assert_eq!(expand("$ARGUMENTS", "  NVDA 12m  "), "NVDA 12m".to_owned());
    assert_eq!(expand("$2", "x y z"), "y z");
}

#[test]
fn a_command_is_found_only_at_the_start_in_any_case() {
    assert_eq!(
        find("/Best-Of-N 2 q").map(|(w, a)| (w.name, a)),
        Some(("best-of-n", "2 q"))
    );
    assert_eq!(
        find("  /dispatch  x ").map(|(w, a)| (w.name, a)),
        Some(("dispatch", "x"))
    );
    assert!(find("hello /dispatch x").is_none());
    assert!(find("/dispatchx y").is_none());
    assert!(find("/compact").is_none());
    assert!(build("/new", ON).is_none());
}

#[test]
fn counts_must_be_positive_whole_numbers_within_the_limits() {
    for bad in [
        "/best-of-n",
        "/best-of-n 0 q",
        "/best-of-n -1 q",
        "/best-of-n 2.5 q",
        "/best-of-n 1e1 q",
        "/best-of-n x q",
        "/multi-turn-debate abc topic",
    ] {
        match error(bad) {
            CommandError::Arguments(text) => assert!(text.contains("Usage:"), "{bad}: {text}"),
            other => panic!("{bad}: {other:?}"),
        }
    }
    assert!(matches!(error("/best-of-n 3"), CommandError::Arguments(t) if t.contains("question")));
    assert!(matches!(
        error("/multi-turn-debate 2"),
        CommandError::Arguments(_)
    ));
    assert!(
        matches!(error("/best-of-n 7 q"), CommandError::Arguments(t) if t.contains("At most 6"))
    );
    assert!(
        matches!(error("/multi-turn-debate 6 q"), CommandError::Arguments(t) if t.contains("At most 5"))
    );
    assert!(build("/best-of-n 6 q", ON).unwrap().is_ok());
    assert!(build("/best-of-n +2 q", ON).unwrap().is_ok());
}

#[test]
fn free_text_commands_need_text() {
    for name in [
        "dispatch",
        "multi-angle-research",
        "thesis-killer",
        "hypothesis-race",
        "find-laggers",
    ] {
        assert!(
            matches!(error(&format!("/{name}")), CommandError::Arguments(_)),
            "{name}"
        );
        assert!(
            matches!(error(&format!("/{name}   ")), CommandError::Arguments(_)),
            "{name}"
        );
        assert!(
            build(&format!("/{name} NVDA"), ON).unwrap().is_ok(),
            "{name}"
        );
    }
}

#[test]
fn the_message_shows_what_was_typed_and_the_hidden_part_carries_the_task() {
    let one = built("/best-of-n 2 \"why did gold rally?\"");
    assert_eq!(one.visible, "/best-of-n 2 \"why did gold rally?\"");
    assert!(is_task(&one.hidden));
    assert!(one.hidden.contains("exactly 2 researcher helpers"));
    assert!(one.hidden.contains("Question: why did gold rally?"));
    assert!(one.hidden.contains("one fresh summariser"));
    assert!(!is_task("Facts about a range"));
    assert_eq!(built("/dispatch  BTC  ").visible, "/dispatch BTC");
}

#[test]
fn each_command_states_its_limits() {
    assert!(built("/dispatch x").hidden.contains("1 to 4"));
    assert!(
        built("/multi-turn-debate 3 topic")
            .hidden
            .contains("3 round(s)")
    );
    assert!(
        built("/multi-turn-debate 3 topic")
            .hidden
            .contains("advocate")
    );
    assert!(
        built("/multi-angle-research NVDA")
            .hidden
            .contains("exactly three")
    );
    assert!(built("/thesis-killer t").hidden.contains("one to five"));
    assert!(built("/hypothesis-race q").hidden.contains("ONE follow-up"));
    let laggers = built("/find-laggers x").hidden;
    assert!(laggers.contains("at most eight") && laggers.contains("unresolved"));
    for workflow in &WORKFLOWS {
        let hidden = built(&format!("/{} 2 NVDA", workflow.name)).hidden;
        assert!(hidden.contains("only read"), "{}", workflow.name);
        for agent in workflow.agents {
            assert!(
                hidden.contains(agent)
                    || ["researcher", "summariser", "advocate", "critic"].contains(agent),
                "{} {agent}",
                workflow.name
            );
        }
    }
}

#[test]
fn research_commands_stop_with_the_web_tools_off_and_all_stop_without_helpers() {
    let off = Env {
        web: false,
        helpers: true,
    };
    for workflow in &WORKFLOWS {
        let result = build(&format!("/{} 2 NVDA", workflow.name), off).unwrap();
        if workflow.needs_web {
            let err = result.expect_err(workflow.name);
            assert_eq!(err, CommandError::NeedsWeb(workflow.name));
            assert!(err.message().contains("web tools"));
        } else {
            assert!(result.is_ok(), "{}", workflow.name);
        }
    }
    let none = Env {
        web: true,
        helpers: false,
    };
    let err = build("/dispatch x", none).unwrap().unwrap_err();
    assert!(err.message().contains("helper agents"));
}

#[test]
fn elliott_takes_an_optional_focus_and_is_in_the_catalog() {
    let (workflow, rest) = find("/Elliott 4h only").unwrap();
    assert_eq!((workflow.name, rest), ("elliott", "4h only"));
    assert!(workflow.optional_arguments);
    assert!(!workflow.needs_web);
    assert!(WORKFLOWS.iter().filter(|w| w.optional_arguments).count() == 1);
    let bare = built("/elliott");
    assert_eq!(bare.visible, "/elliott");
    assert!(bare.hidden.ends_with("Focus: none (the whole chart)"));
    let focused = built("/elliott since the 2022 low");
    assert_eq!(focused.visible, "/elliott since the 2022 low");
    assert!(focused.hidden.ends_with("Focus: since the 2022 low"));
    // The others still need their text.
    assert!(matches!(error("/dispatch"), CommandError::Arguments(_)));
}

#[test]
fn the_elliott_hidden_part_carries_the_steps_the_rule_sheet_the_order_and_the_caveat() {
    let hidden = built("/elliott").hidden;
    assert!(is_task(&hidden));
    for wanted in [
        "degenview_chart_features",
        "degenview_elliott_check",
        "degenview_elliott_projections",
        "degenview_plan_elliott_drawings",
        "add_drawings_arguments",
        "ONE degenview_add_drawings call",
        "never force one",
        "you never compute a price",
        "Rule sheet",
        "wave 2 never goes beyond the start of wave 1",
        "zigzag A-B-C is 5-3-5",
        "flat is 3-3-5",
        "3-3-3-3-3",
        "leading diagonal",
        "ending diagonal",
        "double (W-X-Y) and triple",
        "Subminuette",
        "Grand Supercycle",
        "0.618",
        "1.618",
        "1D gives 1W, 1D, 4h",
        "1h gives 1D, 4h, 1h",
        "not a forecast or advice",
        "you draw only as the task below says",
    ] {
        assert!(hidden.contains(wanted), "{wanted}");
    }
    assert!(!hidden.contains("neither may you"));
    let order = [
        "Big picture (HTF)",
        "Middle (MTF)",
        "Now",
        "Scenarios table",
        "Why these rules",
        "glossary",
        "End with the caveat",
    ];
    let mut at = 0;
    for part in order {
        let found = hidden[at..].find(part).unwrap_or_else(|| panic!("{part}"));
        at += found;
    }
    assert!(hidden.len() < 7_000, "{} bytes", hidden.len());
}
