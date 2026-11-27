//! The settings a user saved as a script's defaults (`pine.defaults`), one portable setting for
//! every chart. A write reads the stored map again first, so a change from another Mac or window
//! is not undone, and a value this build cannot read is never written over.

use super::Store;
use crate::model::pine::defaults::{PineDefaults, ScriptDefault};

pub const KEY: &str = "pine.defaults";

impl Store {
    /// Every saved default; none when nothing is saved or the value cannot be read.
    pub fn pine_defaults(&self) -> PineDefaults {
        self.setting(KEY).unwrap_or_default()
    }

    /// Saves `default` as the one for `script_id`.
    pub fn save_pine_default(
        &self,
        script_id: &str,
        default: ScriptDefault,
    ) -> rusqlite::Result<()> {
        let mut all = self
            .setting_strict::<PineDefaults>(KEY)?
            .unwrap_or_default();
        all.set(script_id, default);
        self.set_setting(KEY, &all)
    }

    /// Forgets the default of `script_id`; nothing is written when there was none.
    pub fn remove_pine_default(&self, script_id: &str) -> rusqlite::Result<()> {
        let mut all = self
            .setting_strict::<PineDefaults>(KEY)?
            .unwrap_or_default();
        if all.remove(script_id) {
            self.set_setting(KEY, &all)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::pine::instance::StoredInput;
    use std::collections::HashMap;

    fn store() -> Store {
        Store::open_in_memory().expect("store")
    }

    fn sample(length: i64) -> ScriptDefault {
        ScriptDefault {
            inputs: HashMap::from([("len".to_owned(), StoredInput::Int(length))]),
            style: HashMap::new(),
        }
    }

    #[test]
    fn a_default_is_saved_replaced_and_removed() {
        let store = store();
        assert!(store.pine_defaults().is_empty());
        store.save_pine_default("rsi", sample(7)).unwrap();
        store.save_pine_default("ema", sample(9)).unwrap();
        store.save_pine_default("rsi", sample(21)).unwrap();
        let all = store.pine_defaults();
        assert_eq!(all.get("rsi"), Some(&sample(21)));
        assert_eq!(all.get("ema"), Some(&sample(9)));
        store.remove_pine_default("rsi").unwrap();
        assert!(store.pine_defaults().get("rsi").is_none());
        assert!(store.pine_defaults().get("ema").is_some());
    }

    #[test]
    fn an_unreadable_value_is_never_written_over() {
        let store = store();
        store.set_setting(KEY, &["not", "a", "map"]).unwrap();
        assert!(store.save_pine_default("rsi", sample(7)).is_err());
        assert!(store.remove_pine_default("rsi").is_err());
        let raw: Vec<String> = store.setting(KEY).unwrap();
        assert_eq!(raw, ["not", "a", "map"]);
    }

    #[test]
    fn removing_what_is_not_there_writes_nothing() {
        let store = store();
        store.remove_pine_default("rsi").unwrap();
        assert!(store.setting::<PineDefaults>(KEY).is_none());
    }
}
