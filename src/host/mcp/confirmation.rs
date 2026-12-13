//! The app's side of the MCP confirmation step: the questions waiting for the user, the
//! summaries that say what a command would do, and the decisions the user makes.
//!
//! Everything here runs on the app thread or the UI thread. The pure rules (which commands ask,
//! how long a question lives) are in [`crate::mcp::confirm`]; this module adds what needs the
//! app's data: it looks a target up to describe it, records the user's answer in the activity
//! log, and keeps the book in step with the server (revoked clients, confirmation turned off).
//!
//! A summary is built from what the app knows about the target, never from text the agent sent,
//! so an agent cannot word its own question. A target that does not exist (or could never be
//! changed) is refused with the error the command itself would give, without asking anyone.

use crate::clock::now_ms;
use crate::format::plural;
use crate::host::alert::AlertHost;
use crate::host::mcp::alert::{find_alert, require_loaded};
use crate::host::paper::PaperHost;
use crate::i18n::{tr, tr_n};
use crate::mcp::bridge::{McpCommand, McpError};
use crate::mcp::chart::data;
use crate::mcp::chart::drawings::{DrawingEdit, NewDrawing};
use crate::mcp::confirm::{
    Confirm, ConfirmationBook, OpenError, Operation, PendingInfo, PendingView, Settled, Settlement,
    Summary, Verdict, for_session, remote_summary,
};
use crate::mcp::session::{Answer, Choice, SessionQuestion};
use crate::mcp::state::McpShared;
use crate::mcp::types::AlertConditionKind;
use crate::model::Drawing;
use crate::model::DrawingCommand;
use crate::model::alert::AlertId;
use crate::model::alert::pine::{ChartKey, PineAlertSubscription};
use crate::model::drawings::ghost::Ghost;
use crate::model::mcp::{McpAuditEntry, McpAuditKind, McpAuditOutcome};
use crate::model::paper::{PaperOrderChanges, PaperOrderRequest, PaperOrderType};
use crate::model::watchlist::new_id;
use crate::store::watchlist::WatchlistStore;
use crate::workspace::ChartWorkspace;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// The questions waiting for an answer, shared between the app thread (which asks) and the UI
/// (which shows them and takes the answers).
pub struct ConfirmationHost {
    book: ConfirmationBook,
    shared: Arc<McpShared>,
    /// Questions opened since the last [`Self::take_fresh`], for a notification.
    fresh: Vec<PendingView>,
    /// The server generation the book was filled under. Stopping the server (to turn it off or to
    /// change its port) moves it on, and nothing asked or approved under an older one survives.
    generation: u64,
}

impl ConfirmationHost {
    pub fn new(shared: Arc<McpShared>) -> Self {
        Self {
            book: ConfirmationBook::new(new_id()),
            generation: shared.generation(),
            shared,
            fresh: Vec::new(),
        }
    }

    /// The open questions, oldest first, as the dialog shows them. A question of the co-pilot
    /// that its pane is showing is left to the pane, which has the same answers and one more.
    pub fn pending(&self, now: Instant) -> Vec<PendingView> {
        self.book
            .pending_detail(now)
            .into_iter()
            .filter(|detail| {
                !self
                    .shared
                    .session_owner(&detail.client_id)
                    .is_some_and(|owner| self.shared.pane_shows_questions(owner, now))
            })
            .map(|detail| detail.view)
            .collect()
    }

    /// What the open questions would draw, for each chart to show faint. Every open question
    /// counts, including those the co-pilot's pane shows itself: the picture is on the chart.
    pub fn ghosts(&self, now: Instant) -> Vec<Ghost> {
        self.book
            .pending_detail(now)
            .into_iter()
            .filter_map(|detail| detail.view.summary.ghost)
            .collect()
    }

    /// Questions opened since the last call (each is returned once).
    pub fn take_fresh(&mut self) -> Vec<PendingView> {
        std::mem::take(&mut self.fresh)
    }

    /// The user said yes.
    pub fn approve(&mut self, now: Instant, id: u64) {
        if let Some(settled) = self.book.approve(now, id) {
            self.record(&settled);
            self.shared.notify_settled();
        }
    }

    /// The user said no (or closed the question).
    pub fn deny(&mut self, now: Instant, id: u64) {
        if let Some(settled) = self.book.deny(now, id) {
            self.record(&settled);
            self.shared.notify_settled();
        }
    }

    /// Applies what the co-pilot's pane answered since the last frame.
    fn take_pane_answers(&mut self, now: Instant) {
        for answer in self.shared.take_answers() {
            match answer {
                Answer::Question { id, choice } => {
                    if choice == Choice::Deny {
                        self.deny(now, id);
                        continue;
                    }
                    let reusable = self
                        .book
                        .pending_detail(now)
                        .iter()
                        .any(|detail| detail.view.id == id && detail.reusable);
                    let Some(settled) = self.book.approve(now, id) else {
                        continue;
                    };
                    if matches!(choice, Choice::ForChat | Choice::Always) && reusable {
                        self.shared.session_allow(&settled.client_id, settled.tool);
                    }
                    self.record(&settled);
                    self.shared.notify_settled();
                }
                Answer::Owner(owner) => {
                    let mine: Vec<u64> = self
                        .book
                        .pending_detail(now)
                        .into_iter()
                        .filter(|detail| {
                            self.shared.session_owner(&detail.client_id) == Some(owner)
                        })
                        .map(|detail| detail.view.id)
                        .collect();
                    for id in mine {
                        self.deny(now, id);
                    }
                }
            }
        }
    }

    /// Puts the open questions of session credentials where their panes read them.
    fn publish_board(&self, now: Instant) {
        let board = self
            .book
            .pending_detail(now)
            .into_iter()
            .filter_map(|detail| {
                let owner = self.shared.session_owner(&detail.client_id)?;
                Some(SessionQuestion {
                    owner,
                    tool: detail.tool.to_owned(),
                    reusable: detail.reusable,
                    view: detail.view,
                    published: now,
                })
            })
            .collect();
        self.shared.publish_questions(board);
    }

    /// Housekeeping, once a frame: questions nobody answered are dropped (and logged), what was
    /// asked by a client that no longer exists is forgotten, and with confirmation switched off
    /// or the server stopped and started again nothing is left waiting or approved.
    pub fn tick(&mut self, now: Instant) {
        self.take_pane_answers(now);
        let swept = self.book.sweep(now);
        for settled in &swept {
            self.record(settled);
            self.shared.note_expired(settled.id);
        }
        if !swept.is_empty() {
            self.shared.notify_settled();
        }
        // Turning the server off is a stop signal: a yes given before it must not fire after it
        // comes back, even within the time it would have lasted.
        let generation = self.shared.generation();
        if generation != self.generation {
            self.generation = generation;
            for settled in self.book.drain() {
                self.record(&settled);
                self.shared.note_expired(settled.id);
            }
            self.shared.notify_settled();
            self.fresh.clear();
        } else if !self.shared.require_confirmation() {
            // Switching the setting off ends the questions of local credentials. A credential
            // with remote access is not covered by it (`confirm::needs_approval`), so what it
            // asked stays open.
            let remote: Vec<String> = self
                .shared
                .clients()
                .into_iter()
                .filter(|client| client.remote_allowed)
                .map(|client| client.id)
                .chain(self.shared.session_ids())
                .collect();
            for settled in self.book.drain_where(|id| !remote.iter().any(|r| r == id)) {
                self.record(&settled);
                self.shared.note_expired(settled.id);
                self.shared.notify_settled();
            }
            let alive: Vec<u64> = self.book.pending(now).iter().map(|view| view.id).collect();
            self.fresh.retain(|view| alive.contains(&view.id));
        }
        // A question and its answer are tied to the client that asked.
        self.book.retain_clients(&self.shared.client_ids());
        self.publish_board(now);
    }

    /// Writes the answer into the activity log.
    fn record(&self, settled: &Settled) {
        let outcome = match settled.how {
            Settlement::Approved => McpAuditOutcome::Approved,
            Settlement::Declined => McpAuditOutcome::Declined,
            Settlement::Expired => McpAuditOutcome::Expired,
        };
        self.shared.audit().push(McpAuditEntry {
            id: new_id(),
            at_ms: now_ms(),
            kind: McpAuditKind::Confirmation,
            client_id: settled.client_id.clone(),
            client_name: settled.client_name.clone(),
            tool: settled.tool.to_owned(),
            outcome,
            count: 1,
            ..McpAuditEntry::default()
        });
    }
}

/// Decides whether `client_id` may run `command` now: `Ok` to run it, or the error to answer with
/// (`CONFIRMATION_REQUIRED` with the new question, `CONFIRMATION_DENIED`, or the target's own
/// error). `describe` builds the summary and is only called when a new question is needed. The
/// host's lock is not held while it runs, since it takes other locks.
pub fn gate_command(
    host: &Mutex<ConfirmationHost>,
    now: Instant,
    client_id: &str,
    client_name: &str,
    remote_origin: bool,
    command: &McpCommand,
    describe: impl FnOnce() -> Result<Summary, McpError>,
) -> Result<(), McpError> {
    let unavailable = || McpError::AppUnavailable("Confirmations are unavailable".into());
    let required = {
        let host = host.lock().map_err(|_| unavailable())?;
        crate::mcp::confirm::needs_approval(&host.shared, client_id, remote_origin, command)
    };
    if !required {
        return Ok(());
    }
    let verdict = host
        .lock()
        .map_err(|_| unavailable())?
        .book
        .verdict(now, client_id, command);
    let ask = |summary: Summary| {
        let mut host = host.lock().map_err(|_| unavailable())?;
        let summary = if host.shared.is_session_client(client_id) {
            for_session(summary)
        } else {
            summary
        };
        match host
            .book
            .open(now, client_id, client_name, command.clone(), summary)
        {
            Ok(info) => {
                host.remember_fresh(now, &info);
                Err(McpError::ConfirmationRequired(info))
            }
            Err(OpenError::ClientFull) => Err(McpError::ResourceLimit(
                "Too many approvals from this client are waiting. Ask the user to answer them in DegenView first".into(),
            )),
            Err(OpenError::Full) => Err(McpError::ResourceLimit(
                "Too many approvals are waiting in DegenView. Ask the user to answer them first".into(),
            )),
        }
    };
    match verdict {
        Verdict::Run(approved) => {
            // What the user said yes to must still be what would happen: an "all" is whatever is
            // working now, not what was working when it was asked. The approval is spent either
            // way; if the target moved, the user is asked about what it is now.
            let current = describe()?;
            if current.same_effect(&approved) {
                Ok(())
            } else {
                ask(current)
            }
        }
        Verdict::Waiting(info) => Err(McpError::ConfirmationRequired(info)),
        Verdict::Declined(operation) => Err(McpError::ConfirmationDenied(operation)),
        Verdict::Ask => ask(describe()?),
    }
}

impl ConfirmationHost {
    fn remember_fresh(&mut self, now: Instant, info: &PendingInfo) {
        if let Some(view) = self
            .book
            .pending(now)
            .into_iter()
            .find(|view| view.id == info.id)
        {
            self.fresh.push(view);
        }
    }
}

// MARK: Summaries
//
// Each domain's `describe` (`host::mcp::chart::describe` and the others) picks the summary for its
// commands from these, and falls back to `plainly`.

/// A command asked about only of a credential with remote access, described from the command
/// alone. A command with no description is refused rather than run unasked.
pub fn plainly(command: &impl Confirm) -> Result<Summary, McpError> {
    remote_summary(command).ok_or_else(|| {
        McpError::AppUnavailable("This request cannot be described, so it was not run".into())
    })
}

/// "0.5" and "70000" without trailing zeros, as the MCP writes every number (`alert::decimal`):
/// a fixed number of places would show the float noise of a large level
/// (`1725565071861.83007812`) and round a small one away.
fn number(value: f64) -> String {
    super::alert::decimal(value)
}

fn kind_text(kind: PaperOrderType, limit: Option<f64>, stop: Option<f64>) -> String {
    match kind {
        PaperOrderType::Market => tr!("at market").to_owned(),
        PaperOrderType::Limit => match limit {
            Some(price) => tr!("limit {price}", price = number(price)),
            None => tr!("limit").to_owned(),
        },
        PaperOrderType::Stop => match stop {
            Some(price) => tr!("stop {price}", price = number(price)),
            None => tr!("stop").to_owned(),
        },
        PaperOrderType::StopLimit => tr!(
            "stop-limit {stop} / {limit}",
            stop = stop.map_or("?".to_owned(), number),
            limit = limit.map_or("?".to_owned(), number)
        ),
    }
}

pub fn delete_alert(host: &AlertHost, id: AlertId) -> Result<Summary, McpError> {
    require_loaded(host)?;
    let info = super::alert::alert_info(find_alert(host, id)?, None);
    let level = info
        .target_price
        .map(|price| format!("{price} {}", info.currency))
        .or_else(|| info.percent.map(|percent| format!("{percent}%")))
        .unwrap_or_default();
    let symbol = &info.symbol;
    let target = match info.condition {
        AlertConditionKind::CrossesAbove => {
            tr!(
                "{symbol} crosses above {price}",
                symbol = symbol,
                price = level
            )
        }
        AlertConditionKind::CrossesBelow => {
            tr!(
                "{symbol} crosses below {price}",
                symbol = symbol,
                price = level
            )
        }
        AlertConditionKind::CrossesLineAbove => {
            tr!("{symbol} crosses above the line", symbol = symbol)
        }
        AlertConditionKind::CrossesLineBelow => {
            tr!("{symbol} crosses below the line", symbol = symbol)
        }
        AlertConditionKind::Crosses => {
            tr!("{symbol} crosses {price}", symbol = symbol, price = level)
        }
        AlertConditionKind::RisesBy => {
            tr!("{symbol} rises by {price}", symbol = symbol, price = level)
        }
        AlertConditionKind::FallsBy => {
            tr!("{symbol} falls by {price}", symbol = symbol, price = level)
        }
        AlertConditionKind::Unsupported => {
            tr!("{symbol} alert {price}", symbol = symbol, price = level)
        }
    };
    Ok(Summary::new(Operation::DeleteAlert, target).with_note(tr!("Its trigger history is kept.")))
}

pub fn delete_watchlist(store: &WatchlistStore, id: u64) -> Result<Summary, McpError> {
    let list = super::watchlist::watchlist_by_id(store, id)?;
    if list.is_favorites {
        return Err(McpError::Conflict(
            "Favorites cannot be deleted; remove its markets or rename it instead".into(),
        ));
    }
    Ok(Summary::new(
        Operation::DeleteWatchlist,
        tr_n!(
            list.entries.len(),
            "“{name}” with {count} market",
            "“{name}” with {count} markets",
            name = list.name
        ),
    ))
}

fn chart_label(workspace: &ChartWorkspace, chart_id: u64) -> Result<String, McpError> {
    workspace
        .chart_summaries()
        .into_iter()
        .find(|chart| chart.id == chart_id)
        .map(|chart| chart.display_symbol)
        .ok_or_else(|| super::chart::no_chart(workspace, chart_id))
}

pub fn remove_chart(workspace: &ChartWorkspace, chart_id: u64) -> Result<Summary, McpError> {
    let label = chart_label(workspace, chart_id)?;
    let synced = workspace
        .chart_data(chart_id)
        .is_some_and(|data| data.drawings.iter().any(is_synced));
    let note = if synced {
        tr!("Its drawings go with it, except synced ones.")
    } else {
        tr!("Its drawings go with it.")
    };
    Ok(Summary::new(
        Operation::RemoveChart,
        tr!(
            "{chart} in “{workspace}”",
            chart = label,
            workspace = workspace.title()
        ),
    )
    .with_note(note))
}

/// Whether other charts show this drawing too.
fn is_synced(drawing: &Drawing) -> bool {
    drawing
        .filing()
        .is_some_and(|filing| filing.reach.is_some())
}

pub fn remove_drawings(
    workspace: &ChartWorkspace,
    chart_id: u64,
    ids: &[u64],
) -> Result<Summary, McpError> {
    let label = chart_label(workspace, chart_id)?;
    let data = workspace
        .chart_data(chart_id)
        .ok_or_else(|| super::chart::no_chart(workspace, chart_id))?;
    // The same check the removal makes: unknown or locked drawings are refused here, unasked.
    let commands = data::plan_remove(data.drawings, ids)?;
    let synced: Vec<String> = data
        .drawings
        .iter()
        .filter(|drawing| ids.contains(&drawing.id()) && is_synced(drawing))
        .map(|drawing| drawing.id().to_string())
        .collect();
    let note = if synced.is_empty() {
        String::from(tr!("The user can undo it in the app."))
    } else {
        tr_n!(
            synced.len(),
            "{count} of them is synced and goes from other charts too. The user can undo it in the app.",
            "{count} of them are synced and go from other charts too. The user can undo it in the app."
        )
    };
    Ok(Summary::new(
        Operation::DeleteDrawings(commands.len()),
        tr!("on {chart}", chart = label),
    )
    .with_note(note)
    // An approval does not carry over to a drawing that has been synced since.
    .with_scope(synced.join(",")))
}

/// What drawing planned drawings would put on the chart: the question the owner approves, and
/// the ghosts the chart shows while it is open. The plan is made here, as the call itself will
/// make it, so a drawing that cannot be placed is refused unasked.
pub fn add_drawings(
    workspace: &ChartWorkspace,
    chart_id: u64,
    specs: &[NewDrawing],
    folder: Option<&str>,
) -> Result<Summary, McpError> {
    let label = chart_label(workspace, chart_id)?;
    let data = workspace
        .chart_data(chart_id)
        .ok_or_else(|| super::chart::no_chart(workspace, chart_id))?;
    let first_id = data::next_free_id(data.drawings, data.next_drawing_id);
    let below_zero = data.instrument.source.takes_values_below_zero();
    let planned = data::plan_add_panes(
        data.drawings,
        data.candles,
        below_zero,
        first_id,
        specs,
        folder,
        &data.panes,
    )?;
    Ok(Summary::new(
        Operation::DrawOnChart,
        format!("{} on {label}", drawing_names(&planned)),
    )
    .with_ghost(Ghost::new(workspace.id(), chart_id, planned)))
}

/// What a change of one drawing would do; its ghost is the drawing as it would be.
pub fn edit_drawing(
    workspace: &ChartWorkspace,
    chart_id: u64,
    edit: &DrawingEdit,
) -> Result<Summary, McpError> {
    let label = chart_label(workspace, chart_id)?;
    let data = workspace
        .chart_data(chart_id)
        .ok_or_else(|| super::chart::no_chart(workspace, chart_id))?;
    let below_zero = data.instrument.source.takes_values_below_zero();
    let planned = match data::plan_edit(data.drawings, data.candles, below_zero, edit)? {
        Some(DrawingCommand::Replace { drawing, .. }) => vec![drawing],
        _ => Vec::new(),
    };
    Ok(Summary::new(
        Operation::ChangeDrawing,
        format!("{} on {label}", drawing_names(&planned)),
    )
    .with_ghost(Ghost::new(workspace.id(), chart_id, planned)))
}

/// "2 drawings (Ellipse, Triangle)": how many, and of what kinds, in the order drawn.
fn drawing_names(drawings: &[Drawing]) -> String {
    let mut kinds: Vec<&str> = Vec::new();
    for tool in drawings.iter().filter_map(Drawing::tool) {
        let name = tool.label();
        if !kinds.contains(&name) {
            kinds.push(name);
        }
    }
    format!(
        "{} ({})",
        plural(drawings.len(), "drawing", "drawings"),
        kinds.join(", ")
    )
}

/// The AI drawings a clear would remove, and the ones it leaves because they are locked.
pub fn clear_ai_drawings(workspace: &ChartWorkspace, chart_id: u64) -> Result<Summary, McpError> {
    let label = chart_label(workspace, chart_id)?;
    let data = workspace
        .chart_data(chart_id)
        .ok_or_else(|| super::chart::no_chart(workspace, chart_id))?;
    let commands = data::plan_clear_ai(data.drawings);
    let locked = data
        .drawings
        .iter()
        .filter(|drawing| drawing.ai() && drawing.locked())
        .count();
    let note = if locked == 0 {
        "Your own drawings stay. The user can undo it in the app.".to_owned()
    } else {
        format!(
            "Your own drawings and {} stay. The user can undo it in the app.",
            plural(locked, "locked one", "locked ones")
        )
    };
    Ok(Summary::new(
        Operation::DeleteDrawings(commands.len()),
        format!("on {label}"),
    )
    .with_note(note)
    .with_scope(scope_of(
        commands.iter().map(|command| format!("{command:?}")),
    )))
}

pub fn remove_pine_instance(
    workspace: &ChartWorkspace,
    chart_id: u64,
    instance_id: u64,
    subscriptions: &[PineAlertSubscription],
) -> Result<Summary, McpError> {
    let summary = workspace
        .chart_summaries()
        .into_iter()
        .find(|chart| chart.id == chart_id)
        .ok_or_else(|| super::chart::no_chart(workspace, chart_id))?;
    let name = summary
        .pine_instances
        .iter()
        .find(|(id, _)| *id == instance_id)
        .map(|(_, name)| name.clone())
        .ok_or_else(|| {
            McpError::NotFound(format!(
                "No script instance {instance_id} on chart {chart_id}"
            ))
        })?;
    super::pine::guard_armed_alerts(
        subscriptions,
        ChartKey {
            workspace_id: workspace.id(),
            chart_id,
        },
        instance_id,
        "removing it",
    )?;
    Ok(Summary::new(
        Operation::RemoveScriptFromChart,
        tr!(
            "{script} on {chart}",
            script = name,
            chart = summary.display_symbol
        ),
    ))
}

pub fn save_script(name: &str) -> Summary {
    Summary::new(Operation::SaveScript, format!("“{name}”")).with_note(tr!(
        "The saved source is overwritten and cannot be undone from here."
    ))
}

pub fn place_order(host: &PaperHost, request: &PaperOrderRequest) -> Result<Summary, McpError> {
    let account = super::paper::tradable_paper_account(host, request.account_id)?;
    // Asking about an order that can only be refused would waste the user's answer.
    if let Some(error) = host
        .snapshot()
        .accounts
        .iter()
        .find(|candidate| candidate.id == request.account_id)
        .and_then(|candidate| candidate.check_currency(&request.instrument).err())
    {
        return Err(McpError::InvalidArgument(error.message()));
    }
    Ok(Summary::new(
        Operation::PlaceOrder,
        tr!(
            "{side} {quantity} {market} {kind} on “{account}”",
            side = request.side.label(),
            quantity = number(request.quantity),
            market = request.instrument.display_name,
            kind = kind_text(request.kind, request.limit_price, request.stop_price),
            account = account
        ),
    )
    .with_note(tr!("Simulated money.")))
}

pub fn modify_order(
    host: &PaperHost,
    order_id: u64,
    changes: &PaperOrderChanges,
) -> Result<Summary, McpError> {
    let order = host
        .snapshot()
        .orders
        .iter()
        .find(|order| order.id == order_id)
        .ok_or_else(|| McpError::NotFound("No such paper order".into()))?;
    let account = super::paper::tradable_paper_account(host, order.account_id)?;
    let mut changed = Vec::new();
    if let Some(quantity) = changes.quantity {
        changed.push(tr!("quantity {value}", value = number(quantity)));
    }
    if let Some(limit) = changes.limit_price {
        changed.push(tr!("limit {price}", price = number(limit)));
    }
    if let Some(stop) = changes.stop_price {
        changed.push(tr!("stop {price}", price = number(stop)));
    }
    Ok(Summary::new(
        Operation::ChangeOrder,
        tr!(
            "{side} {quantity} {market} on “{account}”: {changes}",
            side = order.side.label(),
            quantity = number(order.original_quantity),
            market = order.instrument.display_name,
            account = account,
            changes = changed.join(", ")
        ),
    )
    .with_note(tr!("Simulated money.")))
}

pub fn cancel_orders(
    host: &PaperHost,
    account_id: u64,
    order_ids: Option<&[u64]>,
) -> Result<Summary, McpError> {
    let account = super::paper::tradable_paper_account(host, account_id)?;
    // The orders an "all" reaches, by id: the approval holds only for these.
    let mut scope = String::new();
    let target = match order_ids {
        Some(ids) => tr_n!(
            ids.len(),
            "{count} named order on “{account}”",
            "{count} named orders on “{account}”",
            account = account
        ),
        None => {
            let working: Vec<u64> = host
                .snapshot()
                .orders
                .iter()
                .filter(|order| order.account_id == account_id && order.status.is_working())
                .map(|order| order.id)
                .collect();
            scope = scope_of(working.iter().map(u64::to_string));
            tr_n!(
                working.len(),
                "all {count} working order on “{account}”",
                "all {count} working orders on “{account}”",
                account = account
            )
        }
    };
    Ok(Summary::new(Operation::CancelOrders, target)
        .with_scope(scope)
        .with_note(tr!("Simulated money.")))
}

/// The things a command reaches as one comparable string: sorted, so only the set matters.
fn scope_of(items: impl Iterator<Item = String>) -> String {
    let mut items: Vec<String> = items.collect();
    items.sort();
    items.join(",")
}

pub fn close_positions(
    host: &PaperHost,
    account_id: u64,
    instrument_key: Option<&str>,
) -> Result<Summary, McpError> {
    let account = super::paper::tradable_paper_account(host, account_id)?;
    let open: Vec<&crate::model::paper::PaperPosition> = host
        .snapshot()
        .positions
        .iter()
        .filter(|position| position.account_id == account_id && position.signed_quantity != 0.0)
        .filter(|position| instrument_key.is_none_or(|key| key == position.instrument.key))
        .collect();
    let target = match instrument_key {
        Some(_) => match open.first() {
            Some(position) => tr!(
                "{market} on “{account}”",
                market = position.instrument.display_name,
                account = account
            ),
            None => {
                return Err(McpError::NotFound(
                    "That account has no open position in that market".into(),
                ));
            }
        },
        None => tr_n!(
            open.len(),
            "all {count} open position on “{account}”",
            "all {count} open positions on “{account}”",
            account = account
        ),
    };
    // The positions an "all" reaches: the approval holds only for these.
    let scope = scope_of(open.iter().map(|position| position.instrument.key.clone()));
    Ok(Summary::new(Operation::ClosePositions, target)
        .with_scope(scope)
        .with_note(tr!("Simulated money.")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::alert::AlertCommand;
    use crate::mcp::chart::ChartCommand;
    use crate::mcp::paper::PaperCommand;
    use crate::model::mcp::McpClient;

    fn alert_command() -> McpCommand {
        McpCommand::Alert(AlertCommand::Delete { alert_id: 1 })
    }

    fn host_with(
        clients: &[&str],
        require: bool,
    ) -> (Arc<Mutex<ConfirmationHost>>, Arc<McpShared>) {
        let shared = McpShared::new();
        shared.set_require_confirmation(require);
        shared.replace(
            clients
                .iter()
                .map(|id| McpClient {
                    id: (*id).to_owned(),
                    name: format!("client {id}"),
                    verifier: String::new(),
                    permissions: crate::model::mcp::PermissionSet::everything(),
                    created_at_ms: 0,
                    last_used_ms: None,
                    remote_allowed: false,
                    allowed_cidrs: Vec::new(),
                })
                .collect(),
            crate::model::mcp::PermissionSet::everything(),
        );
        (
            Arc::new(Mutex::new(ConfirmationHost::new(shared.clone()))),
            shared,
        )
    }

    fn say() -> Result<Summary, McpError> {
        Ok(Summary::new(
            Operation::DeleteAlert,
            "BTC/USDT crosses above 70,000",
        ))
    }

    fn cancel_all() -> McpCommand {
        McpCommand::Paper(PaperCommand::CancelOrders {
            account_id: 1,
            order_ids: None,
        })
    }

    fn orders(ids: &[u64]) -> Result<Summary, McpError> {
        Ok(Summary::new(
            Operation::CancelOrders,
            format!("all {} working orders on “Paper”", ids.len()),
        )
        .with_scope(scope_of(ids.iter().map(u64::to_string))))
    }

    fn approve_the_one_open(host: &Arc<Mutex<ConfirmationHost>>, now: Instant) {
        let id = host.lock().unwrap().pending(now)[0].id;
        host.lock().unwrap().approve(now, id);
    }

    #[test]
    fn an_all_approval_holds_only_for_what_the_user_was_shown() {
        let (host, _) = host_with(&["c1"], true);
        let now = Instant::now();
        let first = gate_command(&host, now, "c1", "Claude", false, &cancel_all(), || {
            orders(&[7, 8])
        });
        assert!(matches!(first, Err(McpError::ConfirmationRequired(_))));
        approve_the_one_open(&host, now);
        // Another order appeared before the agent repeated the call: not what was approved.
        let repeat = gate_command(&host, now, "c1", "Claude", false, &cancel_all(), || {
            orders(&[7, 8, 9])
        });
        let Err(McpError::ConfirmationRequired(info)) = repeat else {
            panic!("it must ask again: {repeat:?}");
        };
        assert_eq!(info.operation, "Cancel paper orders");
        // The user is asked about what it is now, and the old yes is spent.
        let view = &host.lock().unwrap().pending(now)[0];
        assert!(view.summary.line().contains("all 3 working orders"));
        approve_the_one_open(&host, now);
        assert!(
            gate_command(&host, now, "c1", "Claude", false, &cancel_all(), || orders(
                &[7, 8, 9]
            ))
            .is_ok()
        );
    }

    #[test]
    fn swapping_one_order_for_another_is_also_a_change() {
        let (host, _) = host_with(&["c1"], true);
        let now = Instant::now();
        let _ = gate_command(&host, now, "c1", "Claude", false, &cancel_all(), || {
            orders(&[7, 8])
        });
        approve_the_one_open(&host, now);
        let repeat = gate_command(&host, now, "c1", "Claude", false, &cancel_all(), || {
            orders(&[7, 9])
        });
        assert!(
            matches!(repeat, Err(McpError::ConfirmationRequired(_))),
            "same count, different orders"
        );
    }

    #[test]
    fn an_unchanged_target_runs_on_the_approval() {
        let (host, _) = host_with(&["c1"], true);
        let now = Instant::now();
        let _ = gate_command(&host, now, "c1", "Claude", false, &cancel_all(), || {
            orders(&[8, 7])
        });
        approve_the_one_open(&host, now);
        // The order of the ids is not a change.
        assert!(
            gate_command(&host, now, "c1", "Claude", false, &cancel_all(), || orders(
                &[7, 8]
            ))
            .is_ok()
        );
    }

    #[test]
    fn a_target_that_vanished_after_approval_is_refused_not_run() {
        let (host, _) = host_with(&["c1"], true);
        let now = Instant::now();
        let _ = gate_command(&host, now, "c1", "Claude", false, &cancel_all(), || {
            orders(&[7])
        });
        approve_the_one_open(&host, now);
        let gone = gate_command(&host, now, "c1", "Claude", false, &cancel_all(), || {
            Err(McpError::NotFound("No such account".into()))
        });
        assert!(matches!(gone, Err(McpError::NotFound(_))), "{gone:?}");
    }

    #[test]
    fn stopping_and_starting_the_server_clears_every_question_and_approval() {
        let (host, shared) = host_with(&["c1"], true);
        let now = Instant::now();
        let _ = gate_command(&host, now, "c1", "Claude", false, &alert_command(), say);
        approve_the_one_open(&host, now);
        let _ = gate_command(
            &host,
            now,
            "c1",
            "Claude",
            false,
            &McpCommand::Alert(AlertCommand::Delete { alert_id: 2 }),
            say,
        );
        assert_eq!(host.lock().unwrap().pending(now).len(), 1);

        // Nothing moved: the frame changes nothing.
        host.lock().unwrap().tick(now);
        assert_eq!(host.lock().unwrap().pending(now).len(), 1);

        // The server stopped (off, or a new port) and came back.
        shared.bump_generation();
        host.lock().unwrap().tick(now);
        assert!(host.lock().unwrap().pending(now).is_empty());
        let again = gate_command(&host, now, "c1", "Claude", false, &alert_command(), say);
        assert!(
            matches!(again, Err(McpError::ConfirmationRequired(_))),
            "the approval did not survive: {again:?}"
        );
        // The question nobody answered is in the log as expired.
        let rows = shared.audit().take(now_ms(), true);
        assert!(
            rows.iter()
                .any(|row| row.outcome == McpAuditOutcome::Expired)
        );
    }

    #[test]
    fn a_gated_call_is_held_then_runs_once_after_the_user_approves() {
        let (host, shared) = host_with(&["c1"], true);
        let now = Instant::now();
        let held =
            gate_command(&host, now, "c1", "Claude", false, &alert_command(), say).unwrap_err();
        let McpError::ConfirmationRequired(info) = held else {
            panic!("{held:?}");
        };
        // The client is told the action; the user reads the target.
        assert_eq!(info.operation, "Delete a price alert");
        assert_eq!(
            host.lock().unwrap().pending(now)[0].summary.line(),
            "Delete a price alert: BTC/USDT crosses above 70,000"
        );

        // Repeating it meanwhile gets the same question and does not describe it again.
        let again = gate_command(&host, now, "c1", "Claude", false, &alert_command(), || {
            panic!("describes a question that is already open")
        })
        .unwrap_err();
        assert!(matches!(again, McpError::ConfirmationRequired(ref a) if a.id == info.id));

        host.lock().unwrap().approve(now, info.id);
        assert!(gate_command(&host, now, "c1", "Claude", false, &alert_command(), say).is_ok());
        // Used up.
        assert!(gate_command(&host, now, "c1", "Claude", false, &alert_command(), say).is_err());

        // The user's answer is in the activity log.
        let rows = shared.audit().take(0, false);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].kind, McpAuditKind::Confirmation);
        assert_eq!(rows[0].outcome, McpAuditOutcome::Approved);
        assert_eq!(rows[0].tool, "degenview_delete_price_alert");
        assert_eq!(rows[0].client_id, "c1");
    }

    #[test]
    fn a_declined_call_is_refused_with_the_reason_and_logged() {
        let (host, shared) = host_with(&["c1"], true);
        let now = Instant::now();
        let McpError::ConfirmationRequired(info) =
            gate_command(&host, now, "c1", "Claude", false, &alert_command(), say).unwrap_err()
        else {
            panic!("not held");
        };
        host.lock().unwrap().deny(now, info.id);
        match gate_command(&host, now, "c1", "Claude", false, &alert_command(), say) {
            Err(McpError::ConfirmationDenied(operation)) => {
                assert!(operation.contains("Delete a price alert"));
            }
            other => panic!("{other:?}"),
        }
        let rows = shared.audit().take(0, false);
        assert_eq!(rows[0].outcome, McpAuditOutcome::Declined);
    }

    #[test]
    fn free_commands_and_a_switched_off_setting_never_ask() {
        let (host, _) = host_with(&["c1"], true);
        let now = Instant::now();
        let free = McpCommand::Chart(ChartCommand::ListWorkspaces);
        assert!(
            gate_command(&host, now, "c1", "Claude", false, &free, || panic!(
                "described"
            ))
            .is_ok()
        );

        let (off, _) = host_with(&["c1"], false);
        assert!(
            gate_command(
                &off,
                now,
                "c1",
                "Claude",
                false,
                &alert_command(),
                || panic!("described")
            )
            .is_ok()
        );
    }

    #[test]
    fn a_target_that_cannot_be_described_is_refused_without_asking() {
        let (host, _) = host_with(&["c1"], true);
        let now = Instant::now();
        let missing = || Err(McpError::NotFound("No such alert".into()));
        let error =
            gate_command(&host, now, "c1", "Claude", false, &alert_command(), missing).unwrap_err();
        assert!(matches!(error, McpError::NotFound(_)));
        assert!(
            host.lock().unwrap().pending(now).is_empty(),
            "nobody was asked"
        );
    }

    #[test]
    fn too_many_open_questions_are_refused_not_queued_forever() {
        let (host, _) = host_with(&["c1"], true);
        let now = Instant::now();
        for n in 0..crate::mcp::confirm::MAX_PENDING_PER_CLIENT as u64 {
            let command = McpCommand::Alert(AlertCommand::Delete { alert_id: n });
            assert!(gate_command(&host, now, "c1", "Claude", false, &command, say).is_err());
        }
        let command = McpCommand::Alert(AlertCommand::Delete { alert_id: 999 });
        let error = gate_command(&host, now, "c1", "Claude", false, &command, say).unwrap_err();
        assert!(matches!(error, McpError::ResourceLimit(_)), "{error:?}");
    }

    #[test]
    fn unanswered_questions_expire_into_the_log_and_new_ones_are_announced_once() {
        let (host, shared) = host_with(&["c1"], true);
        let now = Instant::now();
        let _ = gate_command(&host, now, "c1", "Claude", false, &alert_command(), say);
        assert_eq!(host.lock().unwrap().take_fresh().len(), 1);
        assert!(
            host.lock().unwrap().take_fresh().is_empty(),
            "announced once"
        );

        let late = now + crate::mcp::confirm::PENDING_TTL + std::time::Duration::from_secs(1);
        host.lock().unwrap().tick(late);
        assert!(host.lock().unwrap().pending(late).is_empty());
        let rows = shared.audit().take(0, false);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].outcome, McpAuditOutcome::Expired);
    }

    #[test]
    fn a_revoked_client_loses_its_questions_and_turning_the_setting_off_clears_them() {
        let (host, shared) = host_with(&["c1", "c2"], true);
        let now = Instant::now();
        let _ = gate_command(&host, now, "c1", "Claude", false, &alert_command(), say);
        let _ = gate_command(&host, now, "c2", "Other", false, &alert_command(), say);
        assert_eq!(host.lock().unwrap().pending(now).len(), 2);

        // c1 is revoked.
        shared.replace(
            shared
                .clients()
                .into_iter()
                .filter(|c| c.id != "c1")
                .collect(),
            shared.global(),
        );
        host.lock().unwrap().tick(now);
        let left = host.lock().unwrap().pending(now);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].client_name, "Other");

        shared.set_require_confirmation(false);
        host.lock().unwrap().tick(now);
        assert!(host.lock().unwrap().pending(now).is_empty());
    }

    #[test]
    fn a_remote_credential_keeps_asking_when_the_setting_is_off_and_its_questions_stay_open() {
        let (host, shared) = host_with(&["local", "remote"], true);
        shared.replace(
            shared
                .clients()
                .into_iter()
                .map(|mut c| {
                    c.remote_allowed = c.id == "remote";
                    c
                })
                .collect(),
            shared.global(),
        );
        let now = Instant::now();
        let change = || {
            McpCommand::Chart(ChartCommand::SetTimeframe {
                workspace_id: 1,
                timeframe: degenview_market_core::Timeframe::DAY_1,
            })
        };
        let described = || Ok(Summary::new(Operation::ChangeTimeframe, "Day"));

        // A change that is easy to undo: free for the local credential, asked of the remote one.
        assert!(gate_command(&host, now, "local", "Local", false, &change(), described).is_ok());
        assert!(matches!(
            gate_command(&host, now, "remote", "Remote", false, &change(), described),
            Err(McpError::ConfirmationRequired(_))
        ));
        let _ = gate_command(&host, now, "local", "Local", false, &alert_command(), say);
        assert_eq!(host.lock().unwrap().pending(now).len(), 2);

        // The setting off ends the local question and not the remote one, and the notification
        // for it is still to be sent.
        shared.set_require_confirmation(false);
        host.lock().unwrap().tick(now);
        let left = host.lock().unwrap().pending(now);
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].client_name, "Remote");
        assert_eq!(host.lock().unwrap().take_fresh().len(), 1);

        // And with the setting off, a destructive call from the remote credential still asks,
        // while the local one runs.
        assert!(gate_command(&host, now, "local", "Local", false, &alert_command(), say).is_ok());
        assert!(matches!(
            gate_command(&host, now, "remote", "Remote", false, &alert_command(), say),
            Err(McpError::ConfirmationRequired(_))
        ));
    }

    #[test]
    fn a_change_that_arrived_as_remote_is_still_asked_about_after_remote_access_is_switched_off() {
        // The credential is local now (host_with makes it so), but the request was authenticated
        // as remote and has been waiting in the queue.
        let (host, _shared) = host_with(&["c1"], true);
        let now = Instant::now();
        let change = McpCommand::Chart(ChartCommand::SetTimeframe {
            workspace_id: 1,
            timeframe: degenview_market_core::Timeframe::DAY_1,
        });
        let described = || Ok(Summary::new(Operation::ChangeTimeframe, "Day"));
        assert!(matches!(
            gate_command(&host, now, "c1", "Claude", true, &change, described),
            Err(McpError::ConfirmationRequired(_))
        ));
        // As a local request from a local credential it would have run.
        assert!(gate_command(&host, now, "c1", "Claude", false, &change, described).is_ok());
    }

    #[test]
    fn an_order_kind_is_written_in_the_language_in_use() {
        use crate::i18n::{Locale, with_locale};
        assert_eq!(kind_text(PaperOrderType::Market, None, None), "at market");
        assert_eq!(
            kind_text(PaperOrderType::StopLimit, Some(1.5), Some(2.0)),
            "stop-limit 2 / 1.5"
        );
        let pseudo = with_locale(Locale::PSEUDO, || {
            kind_text(PaperOrderType::Limit, Some(48.5), None)
        });
        assert!(
            pseudo.starts_with('[') && pseudo.contains("48.5"),
            "{pseudo}"
        );
    }

    #[test]
    fn numbers_read_like_prices() {
        assert_eq!(number(0.5), "0.5");
        assert_eq!(number(70000.0), "70000");
        assert_eq!(number(0.00000001), "0.00000001");
        assert_eq!(number(0.0), "0");
        // A market cap's level is written with every digit it has, and no float noise.
        assert_eq!(number(1_725_565_071_861.83), "1725565071861.83");
        assert_eq!(number(0.1 + 0.2), "0.3");
    }

    // MARK: A session credential waits for its answer

    mod session_waits {
        use super::*;
        use crate::mcp::bridge::{BridgeClient, McpReply, channel};
        use crate::mcp::session::{Choice, SessionGrant, SessionOptions};
        use crate::mcp::state::ClientIdentity;
        use crate::model::mcp::{Peer, Permission};
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::thread::JoinHandle;
        use std::time::Duration;

        type Reply = Result<McpReply, McpError>;

        fn timeframe(workspace_id: u64) -> McpCommand {
            McpCommand::Chart(ChartCommand::SetTimeframe {
                workspace_id,
                timeframe: degenview_market_core::Timeframe::DAY_1,
            })
        }

        fn describe(command: &McpCommand) -> Result<Summary, McpError> {
            match command {
                McpCommand::Chart(chart) => plainly(chart),
                _ => say(),
            }
        }

        /// The app's side: runs what the bridge queues through [`gate_command`], once a frame, and
        /// counts what actually ran.
        struct Frames {
            stop: Arc<AtomicBool>,
            ran: Arc<AtomicUsize>,
            thread: Option<JoinHandle<()>>,
        }

        impl Drop for Frames {
            fn drop(&mut self) {
                self.stop.store(true, Ordering::Relaxed);
                if let Some(thread) = self.thread.take() {
                    let _ = thread.join();
                }
            }
        }

        struct Rig {
            host: Arc<Mutex<ConfirmationHost>>,
            shared: Arc<McpShared>,
            client: BridgeClient,
            session: ClientIdentity,
            grant: Option<SessionGrant>,
            frames: Frames,
        }

        const OWNER: u64 = 77;

        fn rig(allowed: &[&str]) -> Rig {
            let (host, shared) = host_with(&["c1"], true);
            let mut grant = shared
                .grant_session_for(
                    "Chart co-pilot",
                    crate::mcp::session::copilot_permissions(),
                    SessionOptions {
                        owner: OWNER,
                        allowed: allowed.iter().map(|tool| (*tool).to_owned()).collect(),
                        ..SessionOptions::default()
                    },
                )
                .unwrap();
            let _ = grant.take_token();
            let peer = Peer {
                ip: "127.0.0.1".parse().unwrap(),
                local: true,
            };
            let session = ClientIdentity {
                id: grant.id().to_owned(),
                name: "Chart co-pilot".into(),
                peer,
                remote: false,
            };
            let (client, inbox) = channel(shared.clone(), Arc::new(|| {}));
            let stop = Arc::new(AtomicBool::new(false));
            let ran = Arc::new(AtomicUsize::new(0));
            let thread = {
                let (stop, ran, host, shared) =
                    (stop.clone(), ran.clone(), host.clone(), shared.clone());
                std::thread::spawn(move || {
                    while !stop.load(Ordering::Relaxed) {
                        for request in inbox.take(8) {
                            let id = request.client_id.clone();
                            let name = shared.client_name(&id).unwrap_or_default();
                            request.run(&shared, |command, origin| {
                                gate_command(
                                    &host,
                                    Instant::now(),
                                    &id,
                                    &name,
                                    origin.remote,
                                    &command,
                                    || describe(&command),
                                )?;
                                ran.fetch_add(1, Ordering::Relaxed);
                                Ok(McpReply::Workspaces(Vec::new()))
                            });
                        }
                        if let Ok(mut host) = host.lock() {
                            host.tick(Instant::now());
                        }
                        std::thread::sleep(Duration::from_millis(5));
                    }
                })
            };
            Rig {
                host,
                shared,
                client,
                session,
                grant: Some(grant),
                frames: Frames {
                    stop,
                    ran,
                    thread: Some(thread),
                },
            }
        }

        impl Rig {
            fn call(&self, command: McpCommand) -> JoinHandle<Reply> {
                let (client, identity) = (self.client.clone(), self.session.clone());
                std::thread::spawn(move || {
                    tokio::runtime::Builder::new_current_thread()
                        .enable_time()
                        .build()
                        .unwrap()
                        .block_on(client.call(
                            &identity,
                            Permission::ChartsIndicatorsWrite,
                            command,
                            Duration::from_secs(10),
                        ))
                })
            }

            /// The open question, once the app has raised it.
            fn question(&self) -> PendingView {
                for _ in 0..400 {
                    if let Some(view) = self.host.lock().unwrap().pending(Instant::now()).pop() {
                        return view;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                panic!("no question was raised");
            }

            fn ran(&self) -> usize {
                self.frames.ran.load(Ordering::Relaxed)
            }
        }

        fn finished(call: JoinHandle<Reply>) -> Reply {
            for _ in 0..600 {
                if call.is_finished() {
                    return call.join().unwrap();
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            panic!("the call did not end");
        }

        #[test]
        fn a_call_waits_for_the_answer_then_runs_once() {
            let rig = rig(&[]);
            let call = rig.call(timeframe(1));
            let view = rig.question();
            assert_eq!(view.client_name, "Chart co-pilot");
            assert_eq!(
                view.summary.note.as_deref(),
                Some(crate::mcp::confirm::SESSION_NOTE),
                "the co-pilot's question does not say the credential can be used from elsewhere"
            );
            std::thread::sleep(Duration::from_millis(150));
            assert!(
                !call.is_finished(),
                "it holds the call, it does not answer at once"
            );
            assert_eq!(rig.ran(), 0);
            rig.host.lock().unwrap().approve(Instant::now(), view.id);
            assert!(matches!(finished(call), Ok(McpReply::Workspaces(_))));
            assert_eq!(rig.ran(), 1, "it ran exactly once");
            assert!(rig.host.lock().unwrap().pending(Instant::now()).is_empty());
        }

        #[test]
        fn a_no_is_the_declined_error_and_nothing_runs() {
            let rig = rig(&[]);
            let call = rig.call(timeframe(1));
            let view = rig.question();
            rig.host.lock().unwrap().deny(Instant::now(), view.id);
            assert!(matches!(
                finished(call),
                Err(McpError::ConfirmationDenied(_))
            ));
            assert_eq!(rig.ran(), 0);
        }

        #[test]
        fn no_answer_in_time_ends_the_call_with_an_error_that_says_so() {
            let rig = rig(&[]);
            let call = rig.call(timeframe(1));
            rig.question();
            // The question's time is up (the app's clock moves, not the test's).
            let late = Instant::now() + crate::mcp::confirm::PENDING_TTL + Duration::from_secs(1);
            rig.host.lock().unwrap().tick(late);
            let Err(McpError::AppUnavailable(text)) = finished(call) else {
                panic!("expected the unanswered error");
            };
            assert!(text.contains("did not answer in time"), "{text}");
            assert_eq!(rig.ran(), 0);
            assert!(
                rig.host.lock().unwrap().pending(Instant::now()).is_empty(),
                "it did not ask a second time"
            );
        }

        #[test]
        fn stop_declines_the_open_question_and_ends_the_call() {
            let rig = rig(&[]);
            let call = rig.call(timeframe(1));
            rig.question();
            rig.shared.deny_owner(OWNER);
            assert!(matches!(
                finished(call),
                Err(McpError::ConfirmationDenied(_))
            ));
            assert_eq!(rig.ran(), 0);
        }

        #[test]
        fn a_run_that_ends_while_a_call_waits_ends_the_call() {
            let mut rig = rig(&[]);
            let call = rig.call(timeframe(1));
            rig.question();
            rig.grant = None;
            assert!(finished(call).is_err());
            assert_eq!(rig.ran(), 0);
        }

        #[test]
        fn the_pane_sees_the_question_and_its_answer_settles_the_dialog_too() {
            let rig = rig(&[]);
            let call = rig.call(timeframe(1));
            rig.question();
            let board = rig.shared.session_questions(OWNER, Instant::now());
            assert_eq!(board.len(), 1);
            assert!(board[0].reusable);
            assert_eq!(board[0].tool, "degenview_set_timeframe");
            assert!(
                rig.shared
                    .session_questions(OWNER + 1, Instant::now())
                    .is_empty(),
                "another pane's questions are not shown here"
            );
            // The pane has drawn it, so the global dialog leaves it to the pane.
            assert!(rig.host.lock().unwrap().pending(Instant::now()).is_empty());
            rig.shared.answer_question(board[0].view.id, Choice::Once);
            assert!(matches!(finished(call), Ok(McpReply::Workspaces(_))));
            assert_eq!(rig.ran(), 1);
        }

        #[test]
        fn allow_for_this_chat_stops_the_questions_about_that_tool_only() {
            let rig = rig(&[]);
            let first = rig.call(timeframe(1));
            let id = rig.question().id;
            rig.shared.answer_question(id, Choice::ForChat);
            assert!(finished(first).is_ok());
            // Another call of the same tool, with other arguments, runs unasked.
            assert!(finished(rig.call(timeframe(2))).is_ok());
            assert_eq!(rig.ran(), 2);
            assert!(rig.host.lock().unwrap().pending(Instant::now()).is_empty());

            // A delete is never covered: it asks every time, whatever was chosen.
            let delete = rig.call(alert_command());
            let id = rig.question().id;
            rig.shared.answer_question(id, Choice::ForChat);
            assert!(finished(delete).is_ok());
            let again = rig.call(alert_command());
            rig.question();
            rig.shared.deny_owner(OWNER);
            assert!(matches!(
                finished(again),
                Err(McpError::ConfirmationDenied(_))
            ));
        }

        #[test]
        fn always_allow_runs_the_call_and_covers_the_tool_but_never_a_delete() {
            let rig = rig(&[]);
            let first = rig.call(timeframe(1));
            let id = rig.question().id;
            rig.shared.answer_question(id, Choice::Always);
            assert!(finished(first).is_ok());
            assert!(finished(rig.call(timeframe(2))).is_ok());
            assert_eq!(rig.ran(), 2);

            // A delete is not covered by it, and the same answer does not stop its next question.
            let delete = rig.call(alert_command());
            let id = rig.question().id;
            rig.shared.answer_question(id, Choice::Always);
            assert!(finished(delete).is_ok());
            let again = rig.call(alert_command());
            rig.question();
            rig.shared.deny_owner(OWNER);
            assert!(matches!(
                finished(again),
                Err(McpError::ConfirmationDenied(_))
            ));
        }

        #[test]
        fn an_allowance_handed_to_the_run_skips_the_question() {
            let rig = rig(&["degenview_set_timeframe"]);
            assert!(finished(rig.call(timeframe(1))).is_ok());
            assert_eq!(rig.ran(), 1);
            assert!(rig.host.lock().unwrap().pending(Instant::now()).is_empty());
        }

        #[test]
        fn an_outside_client_still_gets_the_question_back_to_repeat() {
            let (host, shared) = host_with(&["c1"], true);
            let now = Instant::now();
            // The same call by a client of the user's: answered at once, no waiting.
            let first = gate_command(&host, now, "c1", "Claude", false, &alert_command(), say);
            assert!(matches!(first, Err(McpError::ConfirmationRequired(_))));
            let (client, _inbox) = channel(shared.clone(), Arc::new(|| {}));
            assert!(!shared.is_session_client("c1"));
            drop(client);
            // Its note is the one about another machine, not the co-pilot's.
            let remote = gate_command(&host, now, "c1", "Claude", true, &timeframe(1), || {
                describe(&timeframe(1))
            });
            assert!(remote.is_err());
            let notes: Vec<_> = host
                .lock()
                .unwrap()
                .pending(now)
                .into_iter()
                .filter_map(|view| view.summary.note)
                .collect();
            assert!(
                notes.iter().any(|note| note.contains("another machine")),
                "{notes:?}"
            );
        }
    }
}
