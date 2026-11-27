//! Which indicator pane a drawing belongs to.
//!
//! A drawing without a pane is on the price chart. One with a pane is drawn in that script's pane,
//! in time and in the indicator's own values instead of a price. The pane is named by the script
//! instance's id and by a key for the script, so an id reused for another script (or minted twice on
//! two Macs) never shows a drawing in the wrong pane.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The most characters a pane key keeps.
pub const MAX_KEY_CHARS: usize = 120;

/// The indicator pane a drawing belongs to: the script instance and the script's key.
#[derive(Clone, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub struct PaneRef {
    pub instance: u64,
    pub script: String,
}

impl PaneRef {
    /// A pane reference with `script` cleaned: control characters dropped, trimmed, at most
    /// [`MAX_KEY_CHARS`] characters.
    pub fn new(instance: u64, script: impl AsRef<str>) -> Self {
        Self {
            instance,
            script: clean_key(script.as_ref()),
        }
    }
}

/// A script key as stored: control characters dropped, trimmed, at most [`MAX_KEY_CHARS`] characters.
pub fn clean_key(text: &str) -> String {
    let kept: String = text.chars().filter(|c| !c.is_control()).collect();
    kept.trim().chars().take(MAX_KEY_CHARS).collect()
}

/// The `pane` object of a stored row's body (`{"Shape": {"pane": {...}}}`).
fn raw_pane(value: &Value) -> Option<&Value> {
    value.as_object()?.values().next()?.get("pane")
}

/// The script instance a stored row's pane names, whether or not this build can decode the row.
pub fn raw_pane_instance(value: &Value) -> Option<u64> {
    raw_pane(value)?.get("instance")?.as_u64()
}

/// The pane a stored row names (instance and script, both required), whether or not this build can
/// decode the row.
pub fn raw_pane_ref(value: &Value) -> Option<PaneRef> {
    let pane = raw_pane(value)?;
    Some(PaneRef {
        instance: pane.get("instance")?.as_u64()?,
        script: pane.get("script")?.as_str()?.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_key_loses_control_characters_and_is_cut() {
        let pane = PaneRef::new(3, "a\u{7}b".repeat(100));
        assert!(!pane.script.chars().any(char::is_control));
        assert_eq!(pane.script.chars().count(), MAX_KEY_CHARS);
        assert_eq!(PaneRef::new(1, "  RSI \n").script, "RSI");
    }

    #[test]
    fn a_stored_row_names_its_pane_without_being_decoded() {
        let row = json!({"Shape": {"id": 1, "since": 4, "pane": {"instance": 7, "script": "rsi"}}});
        assert_eq!(raw_pane_instance(&row), Some(7));
        assert_eq!(raw_pane_ref(&row), Some(PaneRef::new(7, "rsi")));
        let main = json!({"Shape": {"id": 1, "since": 2}});
        assert_eq!(raw_pane_instance(&main), None);
        assert_eq!(raw_pane_ref(&main), None);
        let keyless = json!({"Shape": {"id": 1, "pane": {"instance": 7}}});
        assert_eq!(raw_pane_instance(&keyless), Some(7));
        assert_eq!(raw_pane_ref(&keyless), None);
    }
}
