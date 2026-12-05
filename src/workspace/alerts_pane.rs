//! The docked Alerts pane: its open flag, its view state and the feed the app pushes into it.
//! The view is `ui::alert::pane`; this file docks it and turns what it asks into workspace actions.

use super::{ChartWorkspace, WorkspaceAction};
use crate::clock::now_ms;
use crate::model::alert::pane::{
    AlertPanePrefs, AlertTarget, Focus, PaneFocus, PaneRow, target_of,
};
use crate::model::alert::{AlertId, AlertState, AlertTriggerEvent, PriceAlert};
use crate::model::watchlist::WatchlistInstrument;
use crate::ui::alert::pane::{self, AlertPaneAction, AlertPaneInput, AlertPaneState, BulkIds};
use crate::ui::theme;
use crate::workspace::chart::displayed_candles;
use degenview_market_core::Timeframe;
use eframe::egui;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// A chart waiting for its candles before an alert is centred on it.
struct Centre {
    chart_id: u64,
    focus: Focus,
    started: Instant,
}

/// How long to wait for the candles of an alert's market.
const CENTRE_PATIENCE: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(super) struct AlertsPane {
    pub(super) open: bool,
    state: AlertPaneState,
    /// The snapshot revision the feed below was copied at.
    revision: Option<u64>,
    alerts: Vec<PriceAlert>,
    history: Vec<AlertTriggerEvent>,
    last_fired: HashMap<AlertId, i64>,
    /// An alert to open: the next frame switches the chart and starts the centring.
    pending_open: Option<AlertTarget>,
    centring: Option<Centre>,
}

impl ChartWorkspace {
    /// The Alerts pane is docked, so the app should feed it.
    pub fn alerts_pane_open(&self) -> bool {
        self.alerts_pane.open
    }

    /// The feed was copied at an older revision than `revision`.
    pub fn alert_feed_stale(&self, revision: u64) -> bool {
        self.alerts_pane.revision != Some(revision)
    }

    /// Replaces the pane's copy of the alerts and history; the app calls it only when
    /// `alert_feed_stale` says the snapshot moved.
    pub fn set_alert_feed(
        &mut self,
        revision: u64,
        alerts: &[PriceAlert],
        history: &[AlertTriggerEvent],
    ) {
        let pane = &mut self.alerts_pane;
        pane.revision = Some(revision);
        pane.alerts = alerts.to_vec();
        pane.history = history.to_vec();
        pane.last_fired.clear();
        for event in history {
            let at = pane.last_fired.entry(event.alert_id).or_insert(i64::MIN);
            *at = (*at).max(event.timestamp_ms);
        }
    }

    pub(super) fn toggle_alerts_pane(&mut self) {
        self.alerts_pane.open = !self.alerts_pane.open;
    }

    pub(super) fn show_alerts_pane(&mut self, ui: &mut egui::Ui) -> Vec<WorkspaceAction> {
        if !self.alerts_pane.open {
            return Vec::new();
        }
        let (prefs, scripts, muted) = match self.store.lock() {
            Ok(store) => (
                store.alert_pane_prefs_cached(),
                store.pine_subscriptions_cached(),
                store.muted_alerts_cached(),
            ),
            Err(_) => Default::default(),
        };
        let prefs: AlertPanePrefs = *prefs;
        let focus = self.resolved_focused_id().and_then(|id| {
            self.charts
                .iter()
                .find(|chart| chart.id == id)
                .map(|chart| {
                    let asset = Self::alert_asset(chart);
                    (
                        asset.instrument.clone(),
                        asset.key(),
                        self.timeframe().label(),
                    )
                })
        });
        let pane = &mut self.alerts_pane;
        let mut pane_actions = Vec::new();
        let state = &mut pane.state;
        let input = AlertPaneInput {
            alerts: &pane.alerts,
            scripts: &scripts,
            history: &pane.history,
            last_fired: &pane.last_fired,
            muted: &muted,
            prefs,
            focus: PaneFocus {
                market: focus.as_ref().map(|(market, _, _)| market),
                symbol_key: focus.as_ref().map(|(_, key, _)| key.as_str()),
                timeframe: focus.as_ref().map(|(_, _, frame)| frame.as_str()),
            },
            now_ms: now_ms(),
        };
        egui::Panel::right(egui::Id::unique(("alerts_pane", self.id)))
            .resizable(true)
            .default_size(320.0)
            .min_size(280.0)
            .max_size(520.0)
            .frame(
                egui::Frame::new()
                    .fill(theme::chrome())
                    .inner_margin(egui::Margin::ZERO),
            )
            .show(ui, |ui| {
                pane_actions = pane::show(ui, state, &input);
                if let Some(id) = pane::take_opened_event(ui.ctx()) {
                    pane_actions.push(AlertPaneAction::OpenEvent(id));
                }
            });
        pane_actions
            .into_iter()
            .flat_map(|action| self.apply_pane_action(action))
            .collect()
    }

    /// A script alert has no drawing: show the chart it runs on, else the first chart on its
    /// market.
    fn open_script_chart(&mut self, id: u64) {
        let Some(subscription) = self.store.lock().ok().and_then(|store| {
            store
                .pine_subscriptions_cached()
                .iter()
                .find(|sub| sub.id == id)
                .cloned()
        }) else {
            return;
        };
        let found = self
            .charts
            .iter()
            .find(|chart| chart.id == subscription.chart_id)
            .or_else(|| {
                self.charts
                    .iter()
                    .find(|chart| Self::alert_asset(chart).key() == subscription.symbol_key)
            })
            .map(|chart| chart.id);
        match found {
            Some(chart_id) => self.focus_chart(chart_id),
            None => self.say(
                format!(
                    "Open the chart of {} to see this alert.",
                    subscription.symbol_key
                ),
                false,
            ),
        }
    }

    /// Each frame: switches to the market of an alert that was opened, then, once the chart has
    /// candles, brings the alert's drawing or price into view.
    pub(super) fn advance_alert_open(&mut self, ctx: &egui::Context) {
        if let Some(target) = self.alerts_pane.pending_open.take() {
            self.start_alert_open(target, ctx);
        }
        let Some(centre) = &self.alerts_pane.centring else {
            return;
        };
        let (chart_id, focus, started) = (centre.chart_id, centre.focus, centre.started);
        let Some(index) = self.chart_index(chart_id) else {
            self.alerts_pane.centring = None;
            return;
        };
        let replay_ms = self.replay.cut_ms();
        let chart = &mut self.charts[index];
        let candles = displayed_candles(&chart.candles, replay_ms);
        if candles.is_empty() {
            if started.elapsed() > CENTRE_PATIENCE {
                self.alerts_pane.centring = None;
                self.say("The chart has no bars to show this alert.", true);
            } else {
                ctx.request_repaint_after(Duration::from_millis(100));
            }
            return;
        }
        let logarithmic = chart.scale_mode.is_logarithmic();
        match focus {
            Focus::Line(line) => {
                let (first, last) = (
                    line.a_time_ms.min(line.b_time_ms),
                    line.a_time_ms.max(line.b_time_ms),
                );
                chart.chart.scroll_to_span(first, last, candles);
                chart.chart.frame_prices(
                    line.a_price.min(line.b_price),
                    line.a_price.max(line.b_price),
                    candles,
                    logarithmic,
                );
            }
            Focus::Level(level) => {
                chart.chart.reset_view_keeping_zoom();
                chart.chart.frame_prices(level, level, candles, logarithmic);
            }
            Focus::Event { at_ms, price } => {
                chart.chart.scroll_to_time(at_ms, candles);
                chart.chart.frame_prices(price, price, candles, logarithmic);
            }
        }
        self.alerts_pane.centring = None;
    }

    /// A clicked position or order row: the chart of its market (the alert-open path: focus a
    /// chart that shows it, else switch the focused one), with the row's price in view.
    pub(super) fn open_market_of_row(
        &mut self,
        open: crate::ui::paper::panel::MarketOpen,
        ctx: &egui::Context,
    ) {
        let target = AlertTarget {
            market: open.market,
            timeframe: None,
            focus: Focus::Level(open.price.unwrap_or(f64::NAN)),
        };
        self.start_alert_open(target, ctx);
    }

    /// Opens an alert's chart from outside the pane (a clicked banner or notification).
    pub(crate) fn open_alert_target(&mut self, target: AlertTarget, ctx: &egui::Context) {
        self.start_alert_open(target, ctx);
    }

    /// Focuses the chart that shows the alert's market, or switches the focused chart to it (a
    /// new chart when none is focused), and to the alert's interval when it has one.
    fn start_alert_open(&mut self, target: AlertTarget, ctx: &egui::Context) {
        let market = &target.market;
        let showing = self
            .charts
            .iter()
            .find(|chart| {
                chart.is_market() && chart.symbol == market.symbol && chart.source == market.source
            })
            .map(|chart| chart.id);
        let chart_id = if let Some(id) = showing {
            self.focus_chart(id);
            id
        } else if let Some(id) = self.focused_market_chart().map(|chart| chart.id) {
            let item =
                WatchlistInstrument::from_market(market.source, &market.symbol, &market.symbol);
            self.replace_chart_market(id, &item, ctx);
            id
        } else {
            self.add_chart_for(market, ctx).chart_id
        };
        if let Some(timeframe) = target
            .timeframe
            .as_deref()
            .and_then(|label| Timeframe::parse(label).ok())
            && timeframe != self.timeframe()
        {
            self.set_timeframe(timeframe, ctx);
        }
        self.alerts_pane.centring = Some(Centre {
            chart_id,
            focus: target.focus,
            started: Instant::now(),
        });
    }

    fn apply_pane_action(&mut self, action: AlertPaneAction) -> Vec<WorkspaceAction> {
        match action {
            AlertPaneAction::Create => {
                if let Some(chart) = self
                    .resolved_focused_id()
                    .and_then(|id| self.charts.iter().find(|chart| chart.id == id))
                {
                    let mut request = super::alerts::AlertRequest::market(Self::alert_asset(chart))
                        .on_timeframe(&self.timeframe().label());
                    request.last = chart.candles.last().map(|kline| kline.close);
                    self.alerts.request(request);
                }
                Vec::new()
            }
            AlertPaneAction::SetPrefs(prefs) => vec![WorkspaceAction::SetAlertPanePrefs(prefs)],
            AlertPaneAction::Open(row) => {
                self.alerts_pane.state.selected = Some(row);
                match row {
                    PaneRow::Price(id) => {
                        let target = self
                            .alerts_pane
                            .alerts
                            .iter()
                            .find(|alert| alert.id == id)
                            .map(|alert| target_of(alert, None, now_ms()));
                        self.alerts_pane.pending_open = target;
                    }
                    PaneRow::Script(id) => self.open_script_chart(id),
                }
                Vec::new()
            }
            AlertPaneAction::OpenEvent(id) => {
                let pane = &self.alerts_pane;
                let target = pane
                    .history
                    .iter()
                    .find(|event| event.id == id)
                    .and_then(|event| {
                        let alert = pane
                            .alerts
                            .iter()
                            .find(|alert| alert.id == event.alert_id)?;
                        Some(target_of(alert, Some(event), now_ms()))
                    });
                self.alerts_pane.pending_open = target;
                Vec::new()
            }
            AlertPaneAction::Edit(id) => {
                if let Some(alert) = self.alerts_pane.alerts.iter().find(|alert| alert.id == id) {
                    self.alerts.edit(alert);
                }
                Vec::new()
            }
            AlertPaneAction::SetState(id, state) => {
                vec![WorkspaceAction::SetAlertState { id, state }]
            }
            AlertPaneAction::Delete(id) => vec![WorkspaceAction::DeleteAlert(id)],
            AlertPaneAction::PauseScript(id) => vec![WorkspaceAction::PauseScript(id)],
            AlertPaneAction::RearmScript(id) => vec![WorkspaceAction::RearmScript(id)],
            AlertPaneAction::DeleteScript(id) => vec![WorkspaceAction::DeleteScript(id)],
            AlertPaneAction::RestartAll(ids) => bulk(ids, Some(AlertState::Active)),
            AlertPaneAction::PauseAll(ids) => bulk(ids, Some(AlertState::Paused)),
            AlertPaneAction::DeleteInactive(ids) => bulk(ids, None),
            AlertPaneAction::OpenAlertsWindow => vec![WorkspaceAction::OpenAlerts],
            AlertPaneAction::OpenNotificationSettings => {
                vec![WorkspaceAction::OpenNotificationSettings]
            }
        }
    }
}

/// One host command per id: `Some(state)` sets it (scripts restart or pause), `None` deletes.
fn bulk(ids: BulkIds, state: Option<AlertState>) -> Vec<WorkspaceAction> {
    let mut actions = Vec::new();
    for id in ids.alerts {
        actions.push(match state {
            Some(state) => WorkspaceAction::SetAlertState { id, state },
            None => WorkspaceAction::DeleteAlert(id),
        });
    }
    for id in ids.scripts {
        actions.push(match state {
            Some(AlertState::Active) => WorkspaceAction::RearmScript(id),
            Some(_) => WorkspaceAction::PauseScript(id),
            None => WorkspaceAction::DeleteScript(id),
        });
    }
    actions
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::alert::pane::AlertPanePrefs;
    use crate::model::alert::{AlertAsset, AlertCondition};
    use crate::workspace::test_support::empty_workspace;
    use degenview_market_core::{DataSource, InstrumentId};

    fn alert(id: u64, state: AlertState) -> PriceAlert {
        let asset = AlertAsset::new(
            InstrumentId::new(DataSource::Binance, "BTCUSDT"),
            "BTC",
            "BTC",
        );
        let mut alert = PriceAlert::new(asset, AlertCondition::CrossesAbove { target: 1.0 }, 1);
        alert.id = id;
        alert.state = state;
        alert
    }

    #[test]
    fn the_rail_button_opens_and_closes_the_pane_and_the_flag_is_saved() {
        let mut workspace = empty_workspace(1);
        assert!(!workspace.alerts_pane_open());
        assert!(!workspace.persisted().alerts_pane);
        workspace.toggle_alerts_pane();
        assert!(workspace.alerts_pane_open());
        let saved = workspace.persisted();
        assert!(saved.alerts_pane);
        let json = serde_json::to_string(&saved).unwrap();
        assert!(json.contains("alerts_pane"));
        let back: crate::workspace::PersistedWorkspace = serde_json::from_str(&json).unwrap();
        assert!(back.alerts_pane);
        workspace.toggle_alerts_pane();
        assert!(
            !serde_json::to_string(&workspace.persisted())
                .unwrap()
                .contains("alerts_pane")
        );
    }

    #[test]
    fn pause_all_asks_for_one_state_change_per_active_alert() {
        let mut workspace = empty_workspace(1);
        let ids = BulkIds {
            alerts: vec![1, 2],
            scripts: vec![9],
        };
        let actions = workspace.apply_pane_action(AlertPaneAction::PauseAll(ids));
        assert_eq!(actions.len(), 3);
        assert!(matches!(
            actions[0],
            WorkspaceAction::SetAlertState {
                id: 1,
                state: AlertState::Paused
            }
        ));
        assert!(matches!(actions[2], WorkspaceAction::PauseScript(9)));
        let deleted = workspace.apply_pane_action(AlertPaneAction::DeleteInactive(BulkIds {
            alerts: vec![3],
            scripts: vec![],
        }));
        assert!(matches!(deleted[0], WorkspaceAction::DeleteAlert(3)));
    }

    #[test]
    fn the_feed_is_replaced_only_when_the_revision_moves() {
        let mut workspace = empty_workspace(1);
        assert!(workspace.alert_feed_stale(0));
        workspace.set_alert_feed(4, &[alert(1, AlertState::Active)], &[]);
        assert!(!workspace.alert_feed_stale(4));
        assert!(workspace.alert_feed_stale(5));
        assert_eq!(workspace.alerts_pane.alerts.len(), 1);
    }

    fn bars(count: i64) -> Vec<degenview_market_core::Kline> {
        (0..count)
            .map(|index| degenview_market_core::Kline {
                open_time: (1_000 + index) * 3_600_000,
                close_time: (1_001 + index) * 3_600_000 - 1,
                open: 100.0,
                high: 101.0,
                low: 99.0,
                close: 100.5,
                volume: 1.0,
            })
            .collect()
    }

    fn line_alert(symbol: &str, from: i64, to: i64) -> PriceAlert {
        use crate::model::alert::LineTarget;
        let mut alert = alert(5, AlertState::Active);
        alert.asset = AlertAsset::new(
            InstrumentId::new(DataSource::Binance, symbol),
            symbol,
            symbol,
        );
        alert.condition = AlertCondition::CrossesLineAbove {
            line: LineTarget {
                a_time_ms: from,
                a_price: 150.0,
                b_time_ms: to,
                b_price: 160.0,
                extend_left: false,
                extend_right: false,
                follow_past_end: false,
                drawing_id: None,
            },
        };
        alert
    }

    #[test]
    fn opening_an_alert_on_another_market_switches_the_chart_and_centres_the_line_once_bars_arrive()
    {
        let ctx = egui::Context::default();
        let mut workspace = empty_workspace(1);
        let btc = workspace
            .add_chart_for(&InstrumentId::new(DataSource::Binance, "BTCUSDT"), &ctx)
            .chart_id;
        workspace.focus_chart(btc);
        let (from, to) = ((1_000 + 200) * 3_600_000, (1_000 + 220) * 3_600_000);
        let alert = line_alert("ETHUSDT", from, to);
        workspace.set_alert_feed(1, &[alert], &[]);
        workspace.apply_pane_action(AlertPaneAction::Open(PaneRow::Price(5)));
        workspace.advance_alert_open(&ctx);
        let chart = workspace.charts.iter().find(|c| c.id == btc).unwrap();
        assert_eq!(chart.symbol, "ETHUSDT", "the focused chart switched");
        assert!(workspace.alerts_pane.centring.is_some(), "waits for bars");
        let index = workspace.chart_index(btc).unwrap();
        workspace.charts[index].candles = bars(400);
        workspace.advance_alert_open(&ctx);
        assert!(workspace.alerts_pane.centring.is_none());
        let card = &workspace.charts[index].chart;
        // Bars 200..220 of 400 lie inside the window (the default shows about 120 bars).
        assert!(
            (79.0..=179.0).contains(&card.scrolled_back()),
            "scrolled back {}",
            card.scrolled_back()
        );
        assert!(
            !card.prices_are_autoscaled(),
            "150..160 is outside the bars"
        );
    }

    #[test]
    fn an_alert_whose_market_is_on_another_chart_focuses_that_chart() {
        let ctx = egui::Context::default();
        let mut workspace = empty_workspace(1);
        let btc = workspace
            .add_chart_for(&InstrumentId::new(DataSource::Binance, "BTCUSDT"), &ctx)
            .chart_id;
        let eth = workspace
            .add_chart_for(&InstrumentId::new(DataSource::Binance, "ETHUSDT"), &ctx)
            .chart_id;
        workspace.focus_chart(btc);
        workspace.set_alert_feed(1, &[line_alert("ETHUSDT", 1, 2)], &[]);
        workspace.apply_pane_action(AlertPaneAction::Open(PaneRow::Price(5)));
        workspace.advance_alert_open(&ctx);
        assert_eq!(workspace.resolved_focused_id(), Some(eth));
        let first = workspace.charts.iter().find(|c| c.id == btc).unwrap();
        assert_eq!(first.symbol, "BTCUSDT");
    }

    fn row_click(symbol: &str, price: Option<f64>) -> crate::ui::paper::panel::MarketOpen {
        crate::ui::paper::panel::MarketOpen {
            market: InstrumentId::new(DataSource::Binance, symbol),
            price,
        }
    }

    #[test]
    fn a_clicked_row_focuses_the_chart_that_shows_its_market() {
        let ctx = egui::Context::default();
        let mut workspace = empty_workspace(1);
        let btc = workspace
            .add_chart_for(&InstrumentId::new(DataSource::Binance, "BTCUSDT"), &ctx)
            .chart_id;
        let eth = workspace
            .add_chart_for(&InstrumentId::new(DataSource::Binance, "ETHUSDT"), &ctx)
            .chart_id;
        workspace.focus_chart(btc);
        workspace.open_market_of_row(row_click("ETHUSDT", Some(100.0)), &ctx);
        assert_eq!(workspace.resolved_focused_id(), Some(eth));
        let first = workspace.charts.iter().find(|c| c.id == btc).unwrap();
        assert_eq!(first.symbol, "BTCUSDT", "no chart was switched");
    }

    #[test]
    fn a_clicked_row_switches_the_focused_chart_and_brings_its_price_into_view() {
        let ctx = egui::Context::default();
        let mut workspace = empty_workspace(1);
        let btc = workspace
            .add_chart_for(&InstrumentId::new(DataSource::Binance, "BTCUSDT"), &ctx)
            .chart_id;
        workspace.focus_chart(btc);
        workspace.open_market_of_row(row_click("ETHUSDT", Some(500.0)), &ctx);
        let index = workspace.chart_index(btc).unwrap();
        assert_eq!(workspace.charts[index].symbol, "ETHUSDT");
        assert!(workspace.alerts_pane.centring.is_some(), "waits for bars");
        workspace.charts[index].candles = bars(400);
        workspace.advance_alert_open(&ctx);
        assert!(workspace.alerts_pane.centring.is_none());
        assert!(
            !workspace.charts[index].chart.prices_are_autoscaled(),
            "a price outside the bars is framed by hand"
        );
    }

    #[test]
    fn a_clicked_row_without_a_price_only_opens_the_market() {
        let ctx = egui::Context::default();
        let mut workspace = empty_workspace(1);
        let btc = workspace
            .add_chart_for(&InstrumentId::new(DataSource::Binance, "BTCUSDT"), &ctx)
            .chart_id;
        workspace.focus_chart(btc);
        workspace.open_market_of_row(row_click("ETHUSDT", None), &ctx);
        let index = workspace.chart_index(btc).unwrap();
        assert_eq!(workspace.charts[index].symbol, "ETHUSDT");
        workspace.charts[index].candles = bars(400);
        workspace.advance_alert_open(&ctx);
        assert!(workspace.charts[index].chart.prices_are_autoscaled());
    }

    #[test]
    fn preferences_and_open_are_forwarded() {
        let mut workspace = empty_workspace(1);
        let prefs = AlertPanePrefs::default();
        assert!(matches!(
            workspace.apply_pane_action(AlertPaneAction::SetPrefs(prefs))[0],
            WorkspaceAction::SetAlertPanePrefs(_)
        ));
        // An event the feed does not hold opens nothing.
        workspace.apply_pane_action(AlertPaneAction::OpenEvent(7));
        assert_eq!(workspace.alerts_pane.pending_open, None);
    }
}
