//! Whether the CLI is signed in, from `claude auth status --json`.

use super::process;
use crate::service::llm::LlmError;
use serde_json::Value;
use std::io::Read;
use std::path::Path;
use std::process::Stdio;
use std::sync::mpsc;
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuthStatus {
    LoggedIn,
    LoggedOut,
}

/// What the status says about the login that the page shows: whether, and the plan's name. The
/// answer also carries an email address and an organisation, which are dropped here and never kept.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Account {
    pub status: AuthStatus,
    pub plan: Option<String>,
}

/// Asks the CLI. A check that cannot be made (no start, a timeout, an answer that is not the
/// JSON) is an error, never "logged out".
pub fn check(exe: &Path) -> Result<AuthStatus, LlmError> {
    check_account(exe).map(|account| account.status)
}

/// [`check`] with the plan.
pub fn check_account(exe: &Path) -> Result<Account, LlmError> {
    let mut child = process::command(exe)
        .args(["auth", "status", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| LlmError::Protocol(format!("Could not start Claude Code: {error}")))?;
    let (sender, output) = mpsc::channel();
    if let Some(mut stdout) = child.stdout.take() {
        std::thread::spawn(move || {
            let mut text = String::new();
            let _ = stdout.read_to_string(&mut text);
            let _ = sender.send(text);
        });
    }
    let started = Instant::now();
    let code = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.code(),
            Ok(None) if started.elapsed() < TIMEOUT => {
                std::thread::sleep(Duration::from_millis(25));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(unknown());
            }
        }
    };
    let text = output
        .recv_timeout(Duration::from_secs(2))
        .unwrap_or_default();
    parse_account(code, &text)
}

/// Exit 0 (signed in) or 1 (signed out), with the JSON on stdout. Anything else is unknown.
#[cfg(test)]
pub fn parse(exit_code: Option<i32>, stdout: &str) -> Result<AuthStatus, LlmError> {
    parse_account(exit_code, stdout).map(|account| account.status)
}

pub fn parse_account(exit_code: Option<i32>, stdout: &str) -> Result<Account, LlmError> {
    if !matches!(exit_code, Some(0 | 1)) {
        return Err(unknown());
    }
    let json: Value = serde_json::from_str(stdout).map_err(|_| unknown())?;
    let status = match json.get("loggedIn").and_then(Value::as_bool) {
        Some(true) => AuthStatus::LoggedIn,
        Some(false) => AuthStatus::LoggedOut,
        None => return Err(unknown()),
    };
    let plan = json
        .get("subscriptionType")
        .and_then(Value::as_str)
        .and_then(super::usage::plan_name);
    Ok(Account { status, plan })
}

fn unknown() -> LlmError {
    LlmError::Protocol("Could not check whether Claude Code is signed in.".to_owned())
}
