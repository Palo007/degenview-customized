//! Tools that exist for one run only.
//!
//! The routed tools of the server act on the user's charts, alerts and money, and a credential
//! holds some of them by permission. A run can also bring tools of its own that work on something
//! it alone owns (the assistant's private draft of a script): they are listed and called through
//! the same server, with the run's token, and by no other credential.

use crate::service::llm::ToolSpec;
use serde_json::Value;
use std::sync::atomic::AtomicBool;

/// What a run-scoped tool answered.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RunToolAnswer {
    pub content: String,
    pub is_error: bool,
}

/// The tools one run brings. Calls arrive on a worker thread, one per request, and may overlap.
pub trait RunTools: Send + Sync {
    /// What the model is offered.
    fn specs(&self) -> Vec<ToolSpec>;

    /// Runs `name` with `input`. `cancel` is set when the client hangs up or cancels the call,
    /// so a long tool can stop early; its answer is then discarded.
    fn call(&self, name: &str, input: Value, cancel: &AtomicBool) -> RunToolAnswer;
}
