//! One short-lived CLI that is only asked questions: it is started, told `initialize` (which lists
//! the models) and `get_usage`, and killed. It never gets a user message, so nothing is sent to
//! a model and no session is written.

use super::models::{self, ModelChoice};
use super::process::Process;
use super::protocol::{self, ControlResponse, Inbound};
use super::usage::{self, Usage};
use super::{DEFAULT_MODEL, argv, scratch_dir};
use crate::service::llm::LlmError;
use std::path::Path;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

/// How long the CLI has to answer `initialize`.
const TIMEOUT: Duration = Duration::from_secs(30);
/// How long the usage has to come after the models did; the models are worth keeping without it.
const USAGE_TIMEOUT: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_millis(100);
const INIT_ID: &str = "dv-probe-init";
const USAGE_ID: &str = "dv-probe-usage";

#[derive(Clone, Debug, PartialEq)]
pub struct Probe {
    /// The models the CLI offers, or [models::fallback] when it listed none.
    pub models: Vec<ModelChoice>,
    /// None when the CLI could not say.
    pub usage: Option<Usage>,
}

/// Asks the CLI at `exe` for its models and the plan's usage. An error is a CLI that did not
/// start or answer `initialize` in time; a usage that did not come is only `None`.
pub fn probe(exe: &Path) -> Result<Probe, LlmError> {
    let mut args = argv(DEFAULT_MODEL, None, None);
    args.push("--no-session-persistence".to_owned());
    let mut process = Process::spawn(exe, &args, &[], &scratch_dir()?, None)?;
    process
        .send(&protocol::initialize(INIT_ID, ""))
        .map_err(|_| ended(&mut process))?;
    let init = answer(&mut process, INIT_ID, TIMEOUT)?;
    let mut models = models::parse(&init);
    if models.is_empty() {
        models = models::fallback();
    }
    let usage = process
        .send(&protocol::get_usage(USAGE_ID))
        .ok()
        .and_then(|()| answer(&mut process, USAGE_ID, USAGE_TIMEOUT).ok())
        .map(|response| usage::parse(&response));
    Ok(Probe { models, usage })
}

/// The `response` payload of the control answer to `request_id`.
fn answer(
    process: &mut Process,
    request_id: &str,
    timeout: Duration,
) -> Result<serde_json::Value, LlmError> {
    let started = Instant::now();
    loop {
        if started.elapsed() > timeout {
            return Err(LlmError::Protocol(
                "Claude Code did not answer in time.".to_owned(),
            ));
        }
        match process.recv(POLL) {
            Ok(Inbound::ControlResponse {
                response:
                    ControlResponse {
                        request_id: id,
                        error,
                        payload,
                        ..
                    },
            }) if id == request_id => {
                return match error {
                    Some(error) => Err(LlmError::Protocol(error)),
                    None => Ok(payload),
                };
            }
            Ok(Inbound::ControlRequest {
                request_id,
                request,
            }) => {
                // Nothing is offered: a question the CLI asks is refused, never left unanswered.
                let _ = process.send(&protocol::answer(&request_id, &request, &[]));
            }
            Ok(_) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err(ended(process)),
        }
    }
}

fn ended(process: &mut Process) -> LlmError {
    let tail = process.stderr_tail();
    LlmError::Protocol(if tail.is_empty() {
        "Claude Code ended before it answered.".to_owned()
    } else {
        format!("Claude Code ended before it answered: {tail}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// The installed CLI, asked for its models and usage. It sends no prompt.
    /// `cargo test --lib probe_live -- --ignored --nocapture`.
    #[test]
    #[ignore = "starts the installed Claude Code"]
    fn probe_live() {
        let exe: PathBuf = super::super::locate::locate(None).expect("Claude Code is installed");
        let probe = probe(&exe).expect("the CLI answers");
        assert!(!probe.models.is_empty());
        assert!(probe.models.iter().all(|model| model.value != "default"));
        println!(
            "models: {:?}",
            probe
                .models
                .iter()
                .map(|m| m.value.as_str())
                .collect::<Vec<_>>()
        );
        println!(
            "plan: {:?}",
            probe.usage.as_ref().and_then(|u| u.plan.clone())
        );
        println!("quota: {:?}", probe.usage.map(|u| u.quota));
    }
}
