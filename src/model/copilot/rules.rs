//! The "Always allow" rules: tools the user said to stop asking about, for the chart co-pilot's
//! own runs. Saved on this Mac only. A rule never makes a destructive call skip its question: the
//! confirmation layer decides that, and only calls it marks as easy to undo ever look at a rule.

use serde::{Deserialize, Serialize};

/// The local setting the rules are saved in.
pub const KEY: &str = "copilot.allowRules";

/// Where a rule applies.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum Scope {
    /// On every chart.
    #[default]
    AnyChart,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct AllowRule {
    /// The tool the rule is for, as the server names it (`degenview_add_drawings`).
    pub tool: String,
    #[serde(default)]
    pub scope: Scope,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct AllowRules {
    rules: Vec<AllowRule>,
}

impl AllowRules {
    pub fn rules(&self) -> &[AllowRule] {
        &self.rules
    }

    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// The tools with a rule, for a run to start with.
    pub fn tools(&self) -> Vec<String> {
        self.rules.iter().map(|rule| rule.tool.clone()).collect()
    }

    /// Saves a rule for `tool` on any chart. False when there was one already.
    pub fn add(&mut self, tool: &str) -> bool {
        if self.rules.iter().any(|rule| rule.tool == tool) {
            return false;
        }
        self.rules.push(AllowRule {
            tool: tool.to_owned(),
            scope: Scope::AnyChart,
        });
        true
    }

    /// Removes the rule for `tool`. False when there was none.
    pub fn remove(&mut self, tool: &str) -> bool {
        let before = self.rules.len();
        self.rules.retain(|rule| rule.tool != tool);
        self.rules.len() != before
    }

    pub fn clear(&mut self) {
        self.rules.clear();
    }
}
