use super::rules::{AllowRules, KEY, Scope};

#[test]
fn a_rule_is_added_once_and_removed_by_its_tool() {
    let mut rules = AllowRules::default();
    assert!(rules.add("degenview_add_drawings"));
    assert!(!rules.add("degenview_add_drawings"), "no duplicate");
    assert!(rules.add("degenview_set_timeframe"));
    assert_eq!(
        rules.tools(),
        ["degenview_add_drawings", "degenview_set_timeframe"]
    );
    assert!(
        rules
            .rules()
            .iter()
            .all(|rule| rule.scope == Scope::AnyChart)
    );
    assert!(rules.remove("degenview_add_drawings"));
    assert!(!rules.remove("degenview_add_drawings"));
    assert_eq!(rules.tools(), ["degenview_set_timeframe"]);
    rules.clear();
    assert!(rules.is_empty());
}

#[test]
fn rules_round_trip_and_an_older_or_empty_setting_reads_as_none() {
    let mut rules = AllowRules::default();
    rules.add("degenview_add_drawings");
    let text = serde_json::to_string(&rules).unwrap();
    assert_eq!(serde_json::from_str::<AllowRules>(&text).unwrap(), rules);
    assert!(serde_json::from_str::<AllowRules>("{}").unwrap().is_empty());
    let no_scope: AllowRules =
        serde_json::from_str(r#"{"rules":[{"tool":"degenview_add_drawings"}]}"#).unwrap();
    assert_eq!(no_scope, rules);
    assert_eq!(KEY, "copilot.allowRules");
}
