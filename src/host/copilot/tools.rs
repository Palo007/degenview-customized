//! The chart tools of a run: a credential for the app's own MCP server, held for the run and
//! revoked when it ends, and the address the CLI reaches the server at.

use crate::mcp::session::{
    COPILOT_CLIENT_NAME, SessionGrant, SessionOptions, copilot_permissions, helper_permissions,
};
use crate::mcp::state::{McpShared, McpStatus};
use crate::mcp::tools::tools_allowed_by;
use crate::service::llm::LlmError;
use crate::service::llm::backend::McpLink;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// How long the server has to be listening once the run asks for it.
const SERVER_WAIT: Duration = Duration::from_secs(5);
/// How often the server's status is looked at while waiting.
const POLL: Duration = Duration::from_millis(50);

const SERVER_ON_NETWORK: &str = "Chart tools need the MCP server on this computer: switch Remote \
connections off in Settings \u{25B8} MCP.";

/// A run's access to the chart tools. Dropping it revokes the credential.
pub struct ChartTools {
    pub link: McpLink,
    _grant: SessionGrant,
}

/// Mints the run's credential and waits for the server to listen on this machine. `wake` asks the
/// app for a frame, which is when it starts the server if the user has it off.
pub fn connect(
    shared: &Arc<McpShared>,
    options: SessionOptions,
    cancel: &AtomicBool,
    wake: &dyn Fn(),
) -> Result<ChartTools, LlmError> {
    let mut grant = shared
        .grant_session_for(COPILOT_CLIENT_NAME, copilot_permissions(), options)
        .map_err(LlmError::Config)?;
    let token = grant
        .take_token()
        .ok_or_else(|| LlmError::Config("The chart tools have no credential.".to_owned()))?;
    let give_up = Instant::now() + SERVER_WAIT;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(LlmError::Cancelled);
        }
        match shared.status() {
            McpStatus::Running { .. } if !shared.bind_loopback() => {
                return Err(LlmError::Config(SERVER_ON_NETWORK.to_owned()));
            }
            McpStatus::Running { port } => {
                let link = McpLink {
                    url: format!("http://127.0.0.1:{port}/mcp"),
                    token,
                    allowed_tools: tools_allowed_by(&copilot_permissions()),
                    read_tools: tools_allowed_by(&helper_permissions()),
                };
                return Ok(ChartTools {
                    link,
                    _grant: grant,
                });
            }
            McpStatus::Failed(reason) => {
                return Err(LlmError::Config(format!(
                    "The MCP server could not start, so the chart tools are not available: {reason}"
                )));
            }
            _ => {}
        }
        if Instant::now() > give_up {
            return Err(LlmError::Config(
                "The chart tools did not start in time.".to_owned(),
            ));
        }
        wake();
        std::thread::sleep(POLL);
    }
}
