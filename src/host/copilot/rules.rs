//! The "Always allow" rules in the one local setting [KEY]. Every change reads the setting again
//! first, so a rule Settings removed meanwhile is not brought back by a copy a pane kept.

use crate::model::copilot::AllowRules;
use crate::model::copilot::rules::KEY;
use crate::store::Store;

pub fn load(store: &Store) -> AllowRules {
    store.setting(KEY).unwrap_or_default()
}

fn change(store: &Store, edit: impl FnOnce(&mut AllowRules) -> bool) -> Result<(), String> {
    let mut rules = load(store);
    if !edit(&mut rules) {
        return Ok(());
    }
    store
        .set_setting(KEY, &rules)
        .map_err(|error| error.to_string())
}

/// The tools a run starts with no question about: what the user allowed for this chat, then
/// the saved rules, each once. A rule only ever matters for a call the confirmation layer marks
/// as easy to undo (`confirm::needs_approval` looks at it for those alone).
pub fn merged(chat: &[String], rules: &AllowRules) -> Vec<String> {
    let mut tools = chat.to_vec();
    for tool in rules.tools() {
        if !tools.contains(&tool) {
            tools.push(tool);
        }
    }
    tools
}

/// Saves a rule for `tool`.
pub fn add(store: &Store, tool: &str) -> Result<(), String> {
    change(store, |rules| rules.add(tool))
}

/// Removes the rule for `tool`.
pub fn remove(store: &Store, tool: &str) -> Result<(), String> {
    change(store, |rules| rules.remove(tool))
}

/// Removes every rule.
pub fn clear(store: &Store) -> Result<(), String> {
    change(store, |rules| {
        let any = !rules.is_empty();
        rules.clear();
        any
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_are_saved_removed_and_cleared_in_the_store() {
        let store = Store::open_in_memory().unwrap();
        assert!(load(&store).is_empty());
        add(&store, "degenview_add_drawings").unwrap();
        add(&store, "degenview_add_drawings").unwrap();
        add(&store, "degenview_set_timeframe").unwrap();
        assert_eq!(
            load(&store).tools(),
            ["degenview_add_drawings", "degenview_set_timeframe"]
        );
        remove(&store, "degenview_add_drawings").unwrap();
        assert_eq!(load(&store).tools(), ["degenview_set_timeframe"]);
        clear(&store).unwrap();
        assert!(load(&store).is_empty());
    }

    #[test]
    fn a_run_starts_with_the_chat_and_the_saved_tools_once_each() {
        let mut rules = AllowRules::default();
        rules.add("a");
        rules.add("b");
        assert_eq!(
            merged(&["b".to_owned(), "c".to_owned()], &rules),
            ["b", "c", "a"]
        );
        assert!(merged(&[], &AllowRules::default()).is_empty());
    }

    #[test]
    fn a_change_starts_from_what_is_saved_now() {
        let store = Store::open_in_memory().unwrap();
        add(&store, "degenview_add_drawings").unwrap();
        let stale = load(&store);
        remove(&store, "degenview_add_drawings").unwrap();
        add(&store, "degenview_set_timeframe").unwrap();
        assert!(!stale.is_empty());
        assert_eq!(load(&store).tools(), ["degenview_set_timeframe"]);
    }
}
