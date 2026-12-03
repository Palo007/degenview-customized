//! The alerts pane's pure rules: which rows show for a filter, the counts beside the filters, the
//! sort, the bulk-action lists and the saved preferences. The view, the counts and the bulk
//! actions all read these, so they never disagree.

// Consumed by the alerts pane view (slice B2); until then only the tests and the store use it.

use crate::model::alert::pine::{PineAlertState, PineAlertSubscription};
use crate::model::alert::{
    AlertAsset, AlertId, AlertState, AlertTriggerEvent, LineTarget, PriceAlert,
};
use degenview_market_core::InstrumentId;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// The local-only setting that holds [`AlertPanePrefs`].
pub const KEY: &str = "alerts.pane";

/// Which alerts the pane lists by state. Inactive is Paused or Triggered; an unsupported alert
/// shows under All only.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum ShowAlerts {
    #[default]
    All,
    Active,
    Inactive,
}

/// The kinds of alert to list. Both off means no filter, as an unchecked list in TradingView
/// shows everything.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct PaneTypes {
    pub price: bool,
    pub technicals: bool,
}

impl PaneTypes {
    fn allows_price(self) -> bool {
        self.price || !self.technicals
    }

    fn allows_technicals(self) -> bool {
        self.technicals || !self.price
    }
}

/// The columns a row shows.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct PaneColumns {
    pub name: bool,
    pub message: bool,
    pub source_icon: bool,
    pub logo: bool,
    pub last_triggered: bool,
}

impl Default for PaneColumns {
    fn default() -> Self {
        Self {
            name: true,
            message: true,
            source_icon: true,
            logo: true,
            last_triggered: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum PaneSort {
    #[default]
    Newest,
    Symbol,
    LastTriggered,
}

/// What the pane remembers between runs.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct AlertPanePrefs {
    pub show: ShowAlerts,
    pub current_symbol: bool,
    pub current_interval: bool,
    pub types: PaneTypes,
    pub columns: PaneColumns,
    pub sort: PaneSort,
}

/// The focused chart, for the "current symbol" and "current interval" filters.
#[derive(Clone, Copy, Debug, Default)]
pub struct PaneFocus<'a> {
    pub market: Option<&'a InstrumentId>,
    /// The script alerts' symbol key, `<source>:<ticker>`.
    pub symbol_key: Option<&'a str>,
    /// The chart's timeframe as its stable string.
    pub timeframe: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum PaneRow {
    Price(AlertId),
    Script(u64),
}

/// The search matches the symbol, the name and the provider's own id, ignoring case.
pub fn matches_search(asset: &AlertAsset, search: &str) -> bool {
    let needle = search.trim().to_lowercase();
    if needle.is_empty() {
        return true;
    }
    [
        asset.symbol.as_str(),
        asset.name.as_str(),
        asset.instrument.symbol.as_str(),
        asset.source().display_name(),
    ]
    .iter()
    .any(|field| field.to_lowercase().contains(&needle))
}

fn script_matches_search(script: &PineAlertSubscription, search: &str) -> bool {
    let needle = search.trim().to_lowercase();
    needle.is_empty()
        || [
            script.script_name.as_str(),
            script.symbol_key.as_str(),
            script.note.as_str(),
        ]
        .iter()
        .any(|field| field.to_lowercase().contains(&needle))
}

fn price_in_focus(alert: &PriceAlert, prefs: &AlertPanePrefs, focus: &PaneFocus) -> bool {
    (!prefs.current_symbol || focus.market == Some(&alert.asset.instrument))
        && (!prefs.current_interval
            || matches!(
                (alert.timeframe.as_deref(), focus.timeframe),
                (Some(own), Some(chart)) if own == chart
            ))
}

fn script_in_focus(
    script: &PineAlertSubscription,
    prefs: &AlertPanePrefs,
    focus: &PaneFocus,
) -> bool {
    (!prefs.current_symbol || focus.symbol_key == Some(script.symbol_key.as_str()))
        && (!prefs.current_interval || focus.timeframe == Some(script.timeframe.as_str()))
}

fn price_inactive(alert: &PriceAlert) -> bool {
    matches!(alert.state, AlertState::Paused | AlertState::Triggered)
}

fn script_inactive(script: &PineAlertSubscription) -> bool {
    script.state != PineAlertState::Active
}

fn show_price(show: ShowAlerts, alert: &PriceAlert) -> bool {
    match show {
        ShowAlerts::All => true,
        ShowAlerts::Active => alert.state == AlertState::Active,
        ShowAlerts::Inactive => price_inactive(alert),
    }
}

fn show_script(show: ShowAlerts, script: &PineAlertSubscription) -> bool {
    match show {
        ShowAlerts::All => true,
        ShowAlerts::Active => script.is_active(),
        ShowAlerts::Inactive => script_inactive(script),
    }
}

/// The rows to list, in the chosen order. A script row has no last-trigger time, so it sorts as
/// never triggered.
pub fn rows(
    alerts: &[PriceAlert],
    scripts: &[PineAlertSubscription],
    last_fired: &HashMap<AlertId, i64>,
    prefs: &AlertPanePrefs,
    focus: &PaneFocus,
    search: &str,
) -> Vec<PaneRow> {
    struct Keyed {
        row: PaneRow,
        created: i64,
        symbol: String,
        fired: Option<i64>,
    }
    let mut keyed: Vec<Keyed> = Vec::new();
    if prefs.types.allows_price() {
        keyed.extend(
            alerts
                .iter()
                .filter(|alert| {
                    show_price(prefs.show, alert)
                        && price_in_focus(alert, prefs, focus)
                        && matches_search(&alert.asset, search)
                })
                .map(|alert| Keyed {
                    row: PaneRow::Price(alert.id),
                    created: alert.created_at_ms,
                    symbol: alert.asset.symbol.to_lowercase(),
                    fired: last_fired.get(&alert.id).copied(),
                }),
        );
    }
    if prefs.types.allows_technicals() {
        keyed.extend(
            scripts
                .iter()
                .filter(|script| {
                    show_script(prefs.show, script)
                        && script_in_focus(script, prefs, focus)
                        && script_matches_search(script, search)
                })
                .map(|script| Keyed {
                    row: PaneRow::Script(script.id),
                    created: script.created_at_ms,
                    symbol: script
                        .symbol_key
                        .rsplit(':')
                        .next()
                        .unwrap_or_default()
                        .to_lowercase(),
                    fired: None,
                }),
        );
    }
    match prefs.sort {
        PaneSort::Newest => keyed.sort_by_key(|k| std::cmp::Reverse(k.created)),
        PaneSort::Symbol => keyed.sort_by(|a, b| a.symbol.cmp(&b.symbol)),
        // Never-triggered rows go last, newest first among themselves.
        PaneSort::LastTriggered => {
            keyed.sort_by_key(|k| (std::cmp::Reverse(k.fired), std::cmp::Reverse(k.created)))
        }
    }
    keyed.into_iter().map(|k| k.row).collect()
}

/// The numbers beside the filters. `all`, `active` and `inactive` ignore the Show choice itself;
/// `price_total` and `technicals_total` ignore Show and the type choice; the `_shown` numbers
/// apply every filter. Symbol, interval and search apply to all of them.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PaneCounts {
    pub all: usize,
    pub active: usize,
    pub inactive: usize,
    pub price_shown: usize,
    pub price_total: usize,
    pub technicals_shown: usize,
    pub technicals_total: usize,
}

pub fn counts(
    alerts: &[PriceAlert],
    scripts: &[PineAlertSubscription],
    prefs: &AlertPanePrefs,
    focus: &PaneFocus,
    search: &str,
) -> PaneCounts {
    let mut out = PaneCounts::default();
    for alert in alerts
        .iter()
        .filter(|a| price_in_focus(a, prefs, focus) && matches_search(&a.asset, search))
    {
        out.price_total += 1;
        if !prefs.types.allows_price() {
            continue;
        }
        out.all += 1;
        out.active += usize::from(alert.state == AlertState::Active);
        out.inactive += usize::from(price_inactive(alert));
        out.price_shown += usize::from(show_price(prefs.show, alert));
    }
    for script in scripts
        .iter()
        .filter(|s| script_in_focus(s, prefs, focus) && script_matches_search(s, search))
    {
        out.technicals_total += 1;
        if !prefs.types.allows_technicals() {
            continue;
        }
        out.all += 1;
        out.active += usize::from(script.is_active());
        out.inactive += usize::from(script_inactive(script));
        out.technicals_shown += usize::from(show_script(prefs.show, script));
    }
    out
}

/// The ids of the history events the log lists, newest first. An event follows its alert's
/// timeframe; one whose alert is gone has none and fails the interval filter.
pub fn log_rows(
    history: &[AlertTriggerEvent],
    alerts: &[PriceAlert],
    prefs: &AlertPanePrefs,
    focus: &PaneFocus,
    search: &str,
) -> Vec<u64> {
    if !prefs.types.allows_price() {
        return Vec::new();
    }
    let timeframes: HashMap<AlertId, Option<&str>> = alerts
        .iter()
        .map(|alert| (alert.id, alert.timeframe.as_deref()))
        .collect();
    let mut events: Vec<&AlertTriggerEvent> = history
        .iter()
        .filter(|event| {
            (!prefs.current_symbol || focus.market == Some(&event.asset.instrument))
                && (!prefs.current_interval
                    || matches!(
                        (timeframes.get(&event.alert_id).copied().flatten(), focus.timeframe),
                        (Some(own), Some(chart)) if own == chart
                    ))
                && matches_search(&event.asset, search)
        })
        .collect();
    events.sort_by_key(|event| std::cmp::Reverse((event.timestamp_ms, event.id)));
    events.into_iter().map(|event| event.id).collect()
}

/// Paused and Triggered alerts that can be switched on again; one not watched on this Mac
/// (`muted`) is left alone.
pub fn restartable(
    alerts: &[PriceAlert],
    muted: &std::collections::HashSet<AlertId>,
) -> Vec<AlertId> {
    alerts
        .iter()
        .filter(|a| price_inactive(a) && !muted.contains(&a.id))
        .map(|a| a.id)
        .collect()
}

pub fn pausable(alerts: &[PriceAlert]) -> Vec<AlertId> {
    alerts
        .iter()
        .filter(|a| a.state == AlertState::Active)
        .map(|a| a.id)
        .collect()
}

pub fn deletable_inactive(alerts: &[PriceAlert]) -> Vec<AlertId> {
    alerts
        .iter()
        .filter(|a| price_inactive(a))
        .map(|a| a.id)
        .collect()
}

/// Script alerts the user switched off; one whose script changed or vanished needs a re-arm
/// from its chart instead.
pub fn restartable_scripts(scripts: &[PineAlertSubscription]) -> Vec<u64> {
    scripts
        .iter()
        .filter(|s| s.state == PineAlertState::Paused)
        .map(|s| s.id)
        .collect()
}

pub fn pausable_scripts(scripts: &[PineAlertSubscription]) -> Vec<u64> {
    scripts
        .iter()
        .filter(|s| s.is_active())
        .map(|s| s.id)
        .collect()
}

pub fn deletable_inactive_scripts(scripts: &[PineAlertSubscription]) -> Vec<u64> {
    scripts
        .iter()
        .filter(|s| script_inactive(s))
        .map(|s| s.id)
        .collect()
}

#[cfg(test)]
mod tests;

/// What opening an alert shows: its market, its chart interval and what to bring into view.
#[derive(Clone, Debug, PartialEq)]
pub struct AlertTarget {
    pub market: InstrumentId,
    pub timeframe: Option<String>,
    pub focus: Focus,
}

/// What the chart centres after it shows the market.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Focus {
    /// A sloped line: its time span and the prices it covers.
    Line(LineTarget),
    /// A horizontal level; not finite when the condition has none, which frames no prices.
    Level(f64),
    /// A trigger: the moment and the price it fired at.
    Event { at_ms: i64, price: f64 },
}

/// Where opening `alert` (or one of its trigger `event`s) goes. A line that is judged past its
/// right end is shown up to `now_ms`, where it is judged now.
pub fn target_of(
    alert: &PriceAlert,
    event: Option<&AlertTriggerEvent>,
    now_ms: i64,
) -> AlertTarget {
    let focus = if let Some(event) = event {
        Focus::Event {
            at_ms: event.timestamp_ms,
            price: event.target,
        }
    } else if let Some(line) = alert.condition.line() {
        let mut line = *line;
        if line.follow_past_end || line.extend_right {
            let end = line.a_time_ms.max(line.b_time_ms);
            if now_ms > end {
                // Keep the later anchor's slot: move whichever anchor is the later one.
                if line.b_time_ms >= line.a_time_ms {
                    line.b_price = line.price_at(now_ms).unwrap_or(line.b_price);
                    line.b_time_ms = now_ms;
                } else {
                    line.a_price = line.price_at(now_ms).unwrap_or(line.a_price);
                    line.a_time_ms = now_ms;
                }
            }
        }
        Focus::Line(line)
    } else {
        Focus::Level(alert.condition.target().unwrap_or(f64::NAN))
    };
    AlertTarget {
        market: alert.asset.instrument.clone(),
        timeframe: alert.timeframe.clone(),
        focus,
    }
}
