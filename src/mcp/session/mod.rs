//! Credentials the app gives its own AI runs (the chart co-pilot, the Pine Studio assistant) for the
//! length of one run.
//!
//! A session is not a client of the user's: it is never in [`McpShared::clients`], never
//! persisted, never sealed (nothing is written, so there is nothing to forge) and never shown in
//! Settings. It lives in memory beside the client list, holds only the SHA-256 verifier of its
//! token, and ends when its [`SessionGrant`] is dropped. It is checked by the same
//! [`McpShared::authenticate_from`] as every other credential, accepted from this machine only,
//! and its rights are the fixed set below, whatever the user's global permissions are (those cap
//! the credentials users create for outside agents). Its calls are audited and rate limited like
//! any client's, and a change it asks for always waits for the user (`confirm::needs_approval`).

use crate::mcp::state::{ClientIdentity, McpShared};
use crate::mcp::tools::DegenViewMcp;
use crate::mcp::transport::auth::{generate_token, verifier_hex, verifiers_match};
use crate::model::mcp::{Peer, Permission, PermissionSet};
use degenview_market_core::lock::lock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// The name the co-pilot's calls carry in the activity log and in a question to the user.
pub const COPILOT_CLIENT_NAME: &str = "Chart co-pilot";

/// The name the Pine Studio assistant's calls carry in the activity log.
pub const PINE_ASSISTANT_CLIENT_NAME: &str = "Pine Studio assistant";

/// What the Pine Studio assistant may do with the user's own things: nothing. It sees only the
/// tools its run brings (`RunTools`), which work on a private draft of one script.
pub fn pine_assistant_permissions() -> PermissionSet {
    PermissionSet::none()
}

/// What the chart co-pilot may do: read the user's charts, candles, drawings and markets, draw,
/// delete drawings (a question first), add an indicator, and work on Pine scripts: read, compile
/// and write drafts freely, save a script, apply it to a chart, change its inputs and remove it
/// with a question first (`confirm::needs_approval`). Nothing that trades, alerts, creates or
/// removes a chart, or touches watchlists, portfolios or the view.
pub const COPILOT_PERMISSIONS: [Permission; 16] = [
    Permission::ChartsRead,
    Permission::ChartsCandlesRead,
    Permission::ChartsSnapshotRead,
    Permission::DrawingsRead,
    Permission::DrawingsWrite,
    Permission::DrawingsDelete,
    Permission::ChartsIndicatorsWrite,
    Permission::MarketsRead,
    Permission::PineScriptsList,
    Permission::PineScriptsRead,
    Permission::PineScriptsWrite,
    Permission::PineScriptsSave,
    Permission::PineDiagnosticsRead,
    Permission::PineInputsRead,
    Permission::PineReportsRead,
    Permission::ChartsPineInstancesWrite,
];

/// The co-pilot's rights as a set.
pub fn copilot_permissions() -> PermissionSet {
    PermissionSet::of(COPILOT_PERMISSIONS)
}

/// What the co-pilot's helper agents may do: read, nothing else (Pine scripts, inputs and reports
/// included). Their tool list is derived from this set, so a tool that draws, deletes, adds an
/// indicator or writes a script never reaches a helper.
pub const HELPER_PERMISSIONS: [Permission; 9] = [
    Permission::ChartsRead,
    Permission::ChartsCandlesRead,
    Permission::ChartsSnapshotRead,
    Permission::DrawingsRead,
    Permission::MarketsRead,
    Permission::PineScriptsList,
    Permission::PineScriptsRead,
    Permission::PineInputsRead,
    Permission::PineReportsRead,
];

/// The helpers' rights as a set.
pub fn helper_permissions() -> PermissionSet {
    PermissionSet::of(HELPER_PERMISSIONS)
}

/// What a run's credential is told about the chat it belongs to.
#[derive(Clone, Default)]
pub struct SessionOptions {
    /// The pane the run belongs to (zero for none): its questions are answered there.
    pub owner: u64,
    /// The tools the user said to stop asking about for the rest of the chat (see
    /// [`McpShared::session_allows`]).
    pub allowed: Vec<String>,
    /// Tools only this run has, besides the ones its permissions allow.
    pub run_tools: Option<Arc<dyn RunTools>>,
}

impl std::fmt::Debug for SessionOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionOptions")
            .field("owner", &self.owner)
            .field("allowed", &self.allowed)
            .field(
                "run_tools",
                &self.run_tools.as_ref().map(|tools| {
                    tools
                        .specs()
                        .into_iter()
                        .map(|spec| spec.name)
                        .collect::<Vec<_>>()
                }),
            )
            .finish()
    }
}

/// Runs at once that can hold a credential. A run holds one for its whole length.
const MAX_SESSIONS: usize = 8;

struct SessionEntry {
    id: String,
    name: String,
    verifier: String,
    permissions: PermissionSet,
    owner: u64,
    allowed: Vec<String>,
    run_tools: Option<Arc<dyn RunTools>>,
}

/// The live sessions.
#[derive(Default)]
pub(super) struct Sessions {
    entries: Mutex<Vec<SessionEntry>>,
    next: AtomicU64,
}

impl Sessions {
    fn add(
        &self,
        name: &str,
        permissions: PermissionSet,
        verifier: String,
        options: SessionOptions,
    ) -> Result<String, String> {
        let mut entries = lock(&self.entries);
        if entries.len() >= MAX_SESSIONS {
            return Err("Too many AI runs are open at once.".to_owned());
        }
        let id = format!("session:{}", self.next.fetch_add(1, Ordering::Relaxed));
        entries.push(SessionEntry {
            id: id.clone(),
            name: name.to_owned(),
            verifier,
            permissions,
            owner: options.owner,
            allowed: options.allowed,
            run_tools: options.run_tools,
        });
        Ok(id)
    }

    fn remove(&self, id: &str) {
        lock(&self.entries).retain(|entry| entry.id != id);
    }

    /// The session whose verifier is `presented`, when the request comes from this machine. Every
    /// verifier is compared, with no early exit, and a session from anywhere else is refused
    /// exactly like an unknown token.
    pub(super) fn authenticate(
        &self,
        presented: &str,
        peer: Option<Peer>,
    ) -> Option<ClientIdentity> {
        let entries = lock(&self.entries);
        let mut matched: Option<&SessionEntry> = None;
        for entry in entries.iter() {
            if verifiers_match(&entry.verifier, presented) {
                matched = Some(entry);
            }
        }
        let entry = matched?;
        let peer = peer.filter(|peer| peer.local)?;
        Some(ClientIdentity {
            id: entry.id.clone(),
            name: entry.name.clone(),
            peer,
            remote: false,
        })
    }

    pub(super) fn effective(&self, id: &str) -> Option<PermissionSet> {
        lock(&self.entries)
            .iter()
            .find(|entry| entry.id == id)
            .map(|entry| entry.permissions.clone())
    }

    pub(super) fn name(&self, id: &str) -> Option<String> {
        lock(&self.entries)
            .iter()
            .find(|entry| entry.id == id)
            .map(|entry| entry.name.clone())
    }

    pub(super) fn owner(&self, id: &str) -> Option<u64> {
        lock(&self.entries)
            .iter()
            .find(|entry| entry.id == id)
            .map(|entry| entry.owner)
    }

    pub(super) fn run_tools(&self, id: &str) -> Option<Arc<dyn RunTools>> {
        lock(&self.entries)
            .iter()
            .find(|entry| entry.id == id)
            .and_then(|entry| entry.run_tools.clone())
    }

    fn allows(&self, id: &str, tool: &str) -> bool {
        lock(&self.entries)
            .iter()
            .find(|entry| entry.id == id)
            .is_some_and(|entry| entry.allowed.iter().any(|allowed| allowed == tool))
    }

    fn allow(&self, id: &str, tool: &str) {
        if let Some(entry) = lock(&self.entries).iter_mut().find(|entry| entry.id == id)
            && !entry.allowed.iter().any(|allowed| allowed == tool)
        {
            entry.allowed.push(tool.to_owned());
        }
    }

    pub(super) fn contains(&self, id: &str) -> bool {
        lock(&self.entries).iter().any(|entry| entry.id == id)
    }

    pub(super) fn ids(&self) -> Vec<String> {
        lock(&self.entries)
            .iter()
            .map(|entry| entry.id.clone())
            .collect()
    }

    pub(super) fn count(&self) -> usize {
        lock(&self.entries).len()
    }
}

/// A session credential. Dropping it revokes the credential at once.
pub struct SessionGrant {
    shared: Arc<McpShared>,
    id: String,
    token: Option<String>,
}

impl SessionGrant {
    /// The bearer token, once: it is not kept anywhere after this.
    pub fn take_token(&mut self) -> Option<String> {
        self.token.take()
    }

    #[cfg(test)]
    pub fn id(&self) -> &str {
        &self.id
    }
}

impl Drop for SessionGrant {
    fn drop(&mut self) {
        self.shared.sessions.remove(&self.id);
        self.shared.forget_buckets();
        // A call of this run that waits for an answer must not wait for one that cannot come.
        self.shared.notify_settled();
    }
}

impl std::fmt::Debug for SessionGrant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionGrant")
            .field("id", &self.id)
            .finish()
    }
}

impl McpShared {
    /// Mints a credential for one run of `name` with exactly `permissions`. Only its verifier is
    /// stored, in memory; the token comes out once, from [`SessionGrant::take_token`].
    #[cfg(test)]
    pub fn grant_session(
        self: &Arc<Self>,
        name: &str,
        permissions: PermissionSet,
    ) -> Result<SessionGrant, String> {
        self.grant_session_for(name, permissions, SessionOptions::default())
    }

    /// [`Self::grant_session`] for a run that belongs to a chat pane (`options`).
    pub fn grant_session_for(
        self: &Arc<Self>,
        name: &str,
        permissions: PermissionSet,
        options: SessionOptions,
    ) -> Result<SessionGrant, String> {
        if let Some(tools) = &options.run_tools {
            let routed = DegenViewMcp::routed_tool_names();
            if let Some(clash) = tools
                .specs()
                .into_iter()
                .find(|spec| routed.contains(&spec.name))
            {
                return Err(format!(
                    "A run's own tool cannot be named {}: the server already has one by that name.",
                    clash.name
                ));
            }
        }
        let token = generate_token()?;
        let id = self
            .sessions
            .add(name, permissions, verifier_hex(&token), options)?;
        Ok(SessionGrant {
            shared: Arc::clone(self),
            id,
            token: Some(token),
        })
    }

    /// Whether `client_id` is a session credential rather than one of the user's clients.
    pub fn is_session_client(&self, client_id: &str) -> bool {
        self.sessions.contains(client_id)
    }

    /// The tools only this session has, if it brought any.
    pub fn run_tools(&self, client_id: &str) -> Option<Arc<dyn RunTools>> {
        self.sessions.run_tools(client_id)
    }

    /// The pane a session belongs to.
    pub fn session_owner(&self, client_id: &str) -> Option<u64> {
        self.sessions.owner(client_id)
    }

    /// Whether the user said to stop asking about `tool` for the rest of this session's chat.
    pub fn session_allows(&self, client_id: &str, tool: &str) -> bool {
        self.sessions.allows(client_id, tool)
    }

    /// Stops asking about `tool` for the rest of this session's chat.
    pub fn session_allow(&self, client_id: &str, tool: &str) {
        self.sessions.allow(client_id, tool);
    }

    /// How many session credentials are alive.
    pub fn session_count(&self) -> usize {
        self.sessions.count()
    }

    /// The ids of the sessions alive now.
    pub fn session_ids(&self) -> Vec<String> {
        self.sessions.ids()
    }

    /// The ids of the clients and the sessions that exist now.
    pub fn client_ids(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.clients().into_iter().map(|client| client.id).collect();
        ids.extend(self.sessions.ids());
        ids
    }

    /// The name a client or a session goes by.
    pub fn client_name(&self, client_id: &str) -> Option<String> {
        self.sessions.name(client_id).or_else(|| {
            self.clients()
                .into_iter()
                .find(|client| client.id == client_id)
                .map(|client| client.name)
        })
    }
}

mod approvals;
mod run_tools;
pub(super) use approvals::Approvals;
pub use approvals::{Answer, Choice, SessionQuestion};
pub use run_tools::{RunToolAnswer, RunTools};
#[cfg(test)]
mod tests;
