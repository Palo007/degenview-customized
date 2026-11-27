//! The tools of a run: a credential for the app's own MCP server, held for the run and revoked
//! when it ends, and the address the CLI reaches the server at.

use crate::mcp::session::{
    COPILOT_CLIENT_NAME, SessionGrant, SessionOptions, copilot_permissions, helper_permissions,
};
use crate::mcp::state::{McpShared, McpStatus};
use crate::mcp::tools::tools_allowed_by;
use crate::model::mcp::PermissionSet;
use crate::service::llm::LlmError;
use crate::service::llm::backend::McpLink;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// How long the server has to be listening once the run asks for it.
const SERVER_WAIT: Duration = Duration::from_secs(5);
/// How often the server's status is looked at while waiting.
const POLL: Duration = Duration::from_millis(50);

const SERVER_ON_NETWORK: &str = "The app's tools need the MCP server on this computer: switch Remote \
connections off in Settings \u{25B8} MCP.";

/// What a run's credential is called and may do.
pub struct Rights<'a> {
    /// The name its calls carry in the activity log.
    pub name: &'a str,
    pub permissions: PermissionSet,
    /// The part of `permissions` that only reads, which the helper that reads chart data gets.
    pub reads: PermissionSet,
}

impl Rights<'static> {
    /// The chart co-pilot's.
    pub fn copilot() -> Self {
        Self {
            name: COPILOT_CLIENT_NAME,
            permissions: copilot_permissions(),
            reads: helper_permissions(),
        }
    }
}

/// A run's access to the tools. Dropping it revokes the credential.
pub struct ChartTools {
    pub link: McpLink,
    _grant: SessionGrant,
}

/// [`connect_as`] the chart co-pilot.
pub fn connect(
    shared: &Arc<McpShared>,
    options: SessionOptions,
    cancel: &AtomicBool,
    wake: &dyn Fn(),
) -> Result<ChartTools, LlmError> {
    connect_as(shared, Rights::copilot(), options, cancel, wake)
}

/// Mints the run's credential and waits for the server to listen on this machine. The run may call
/// what `rights` allows and the tools it brings itself (`options.run_tools`). `wake` asks the app
/// for a frame, which is when it starts the server if the user has it off.
pub fn connect_as(
    shared: &Arc<McpShared>,
    rights: Rights<'_>,
    options: SessionOptions,
    cancel: &AtomicBool,
    wake: &dyn Fn(),
) -> Result<ChartTools, LlmError> {
    let mut allowed_tools = tools_allowed_by(&rights.permissions);
    allowed_tools.extend(
        options
            .run_tools
            .iter()
            .flat_map(|tools| tools.specs())
            .map(|spec| spec.name),
    );
    let read_tools = tools_allowed_by(&rights.reads);
    let mut grant = shared
        .grant_session_for(rights.name, rights.permissions, options)
        .map_err(LlmError::Config)?;
    let token = grant
        .take_token()
        .ok_or_else(|| LlmError::Config("The app's tools have no credential.".to_owned()))?;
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
                    allowed_tools,
                    read_tools,
                };
                return Ok(ChartTools {
                    link,
                    _grant: grant,
                });
            }
            McpStatus::Failed(reason) => {
                return Err(LlmError::Config(format!(
                    "The MCP server could not start, so the app's tools are not available: {reason}"
                )));
            }
            _ => {}
        }
        if Instant::now() > give_up {
            return Err(LlmError::Config(
                "The app's tools did not start in time.".to_owned(),
            ));
        }
        wake();
        std::thread::sleep(POLL);
    }
}
