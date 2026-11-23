//! Everything the Claude Code card shows, found by one blocking call: where the CLI is, whether it
//! is signed in, the plan, the models it offers and how full the limits are. It runs on a worker.
//! Nothing here keeps a token, an email address or an organisation.

use super::locate;
use super::models::{self, ModelChoice};
use super::probe;
use super::status::{self, AuthStatus};
use super::usage::Usage;
use crate::service::llm::LlmError;
use std::path::PathBuf;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Health {
    NotInstalled,
    SignedOut,
    SignedIn,
    /// The check itself could not be made: the reason, as it is shown.
    Error(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    /// The CLI that was found.
    pub exe: Option<PathBuf>,
    pub health: Health,
    /// The plan's name.
    pub plan: Option<String>,
    pub models: Vec<ModelChoice>,
    pub usage: Option<Usage>,
    /// Why the models and usage could not be read from a CLI that is signed in.
    pub probe_problem: Option<String>,
}

impl Snapshot {
    /// A check that could not be made, for the reason given.
    pub fn failed(reason: impl Into<String>) -> Self {
        Self::without_cli(None, Health::Error(reason.into()))
    }

    fn without_cli(exe: Option<PathBuf>, health: Health) -> Self {
        Self {
            exe,
            health,
            plan: None,
            models: models::fallback(),
            usage: None,
            probe_problem: None,
        }
    }
}

/// Looks for the CLI (at `configured` when set) and asks it. Blocking: seconds.
pub fn run(configured: Option<&str>) -> Snapshot {
    match locate::locate(configured) {
        Err(LlmError::NotInstalled) => Snapshot::without_cli(None, Health::NotInstalled),
        Err(error) => Snapshot::without_cli(None, Health::Error(error.to_string())),
        Ok(exe) => inspect(exe),
    }
}

fn inspect(exe: PathBuf) -> Snapshot {
    let account = match status::check_account(&exe) {
        Ok(account) => account,
        Err(error) => return Snapshot::without_cli(Some(exe), Health::Error(error.to_string())),
    };
    if account.status == AuthStatus::LoggedOut {
        return Snapshot::without_cli(Some(exe), Health::SignedOut);
    }
    let mut snapshot = Snapshot::without_cli(Some(exe.clone()), Health::SignedIn);
    snapshot.plan = account.plan;
    match probe::probe(&exe) {
        Ok(probe) => {
            snapshot.models = probe.models;
            snapshot.plan = snapshot
                .plan
                .or_else(|| probe.usage.as_ref().and_then(|usage| usage.plan.clone()));
            snapshot.usage = probe.usage;
        }
        Err(error) => snapshot.probe_problem = Some(error.to_string()),
    }
    snapshot
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_cli_is_not_installed_and_a_bad_configured_path_is_an_error() {
        let snapshot = Snapshot::without_cli(None, Health::NotInstalled);
        assert_eq!(snapshot.models, models::fallback());
        let missing = std::env::temp_dir()
            .join("degenview-no-such-claude")
            .join("claude");
        let snapshot = run(Some(&missing.to_string_lossy()));
        assert!(
            matches!(snapshot.health, Health::Error(_)),
            "{:?}",
            snapshot.health
        );
        assert!(snapshot.exe.is_none());
    }
}
