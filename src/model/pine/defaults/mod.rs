//! What a user saved as a script's default settings: the inputs and style the script starts with
//! when it is added to a chart. Keyed by the script's id, so every copy of a script shares one.

use super::instance::StoredInput;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// One script's saved defaults.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct ScriptDefault {
    /// Input overrides by input id; an input with no entry runs at the script's own default.
    #[serde(default)]
    pub inputs: HashMap<String, StoredInput>,
    /// Style overrides (`kind.id.attribute` -> value).
    #[serde(default)]
    pub style: HashMap<String, String>,
}

/// Every script's saved defaults by script id. Stored as one JSON setting.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(transparent)]
pub struct PineDefaults(HashMap<String, ScriptDefault>);

impl PineDefaults {
    pub fn get(&self, script_id: &str) -> Option<&ScriptDefault> {
        self.0.get(script_id)
    }

    /// Saves `default` for `script_id`, replacing the one before.
    pub fn set(&mut self, script_id: &str, default: ScriptDefault) {
        self.0.insert(script_id.to_owned(), default);
    }

    /// Forgets the saved default; whether there was one.
    pub fn remove(&mut self, script_id: &str) -> bool {
        self.0.remove(script_id).is_some()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[cfg(test)]
mod tests;
