//! The app's alert coordinator: the alert host, the runtime this window runs when the login-item
//! agent does not, the FX rates sheets and alerts are priced with, the Alerts window and the
//! banner that shows what fired.

mod fx;
mod registration;
#[cfg(test)]
mod tests;
mod window;

pub(super) use fx::SharedFxRates;

use super::DegenViewApp;
use super::now_ms;
use super::tabs::TabContent;
use crate::host::alert::AlertHost;
use crate::host::alert::runtime::{AlertRuntimeRunner, GuiRuntimeDecision};
use crate::model::alert::pine::{ChartKey, PineAlertSubscription};
use crate::model::alert::{AlertCurrency, AlertRuntimeOwner, AlertServiceState, AlertState};
use crate::pine::runtime::state::AlertEvent;
use crate::service::alert::background_service::BackgroundAlertService;
use crate::service::alert::macos_notifications::Notifier;
use crate::service::fx::FxRateService;
use crate::service::sound::{Sound, Sounder, SystemSounder};
use crate::service::watchlist_quotes::{WatchlistQuoteBook, WatchlistQuoteCoordinator};
use crate::store::{SharedStore, Store};
use crate::ui::alert::banner::AlertBannerState;
use degenview_market_core::lock::lock;
use eframe::egui;
use fx::AlertFxFeed;
use registration::{AlertRegistration, AlertRuntimeControl};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use window::{AlertsWindow, AlertsWindowEnv};

/// Price and script alerts at the app level. The alert host and the registration are shared with
/// the windows; the rest is the app thread's own.
pub(super) struct AlertCoordinator {
    host: Arc<Mutex<AlertHost>>,
    runner: AlertRuntimeRunner,
    registration: AlertRegistration,
    fx: AlertFxFeed,
    window: AlertsWindow,
    banner: SharedBanner,
}

/// The banner state the tab windows draw; written by the alert tick on the app thread.
pub(super) type SharedBanner = Arc<Mutex<AlertBannerState>>;

impl AlertCoordinator {
    /// Registers the background service now if any price alert exists (else only asks how it
    /// stands), so the login-item agent can run alerts while the app is closed.
    pub(super) fn new(
        host: AlertHost,
        notifier: Arc<dyn Notifier>,
        fx_rates: Arc<FxRateService>,
    ) -> Self {
        let runtime_started_at = now_ms();
        let has_price_alerts = !host.snapshot().alerts.is_empty();
        let mut service = BackgroundAlertService::default();
        let service_state = if has_price_alerts {
            service.ensure_registered()
        } else {
            service.status()
        };
        let control = AlertRuntimeControl::new(service_state, runtime_started_at);
        Self {
            host: Arc::new(Mutex::new(host)),
            runner: AlertRuntimeRunner::new(AlertRuntimeOwner::App),
            registration: AlertRegistration::new(notifier, service, control),
            fx: AlertFxFeed::new(fx_rates),
            window: AlertsWindow::default(),
            banner: SharedBanner::default(),
        }
    }

    pub(super) fn host(&self) -> &Arc<Mutex<AlertHost>> {
        &self.host
    }

    pub(super) fn registration(&self) -> &AlertRegistration {
        &self.registration
    }

    /// The FX rates as the app thread last took them.
    pub(super) fn fx_rates(&self) -> &HashMap<AlertCurrency, f64> {
        self.fx.rates()
    }

    /// The FX rates for the windows' price-alert sheets.
    pub(super) fn fx_shared(&self) -> &SharedFxRates {
        self.fx.shared()
    }

    pub(super) fn open_window(&self, ctx: &egui::Context) {
        self.window.open(ctx);
    }

    /// What each open chart shows, for the Alerts window's script alerts.
    pub(super) fn set_chart_datasets(&self, datasets: HashMap<ChartKey, (String, String)>) {
        self.window.set_chart_datasets(datasets);
    }

    /// Delivers the script alerts that fired (webhooks and a notification).
    pub(super) fn dispatch_pine(
        &self,
        fired: &[(PineAlertSubscription, AlertEvent)],
        store: &Store,
        handle: &SharedStore,
        now: i64,
    ) {
        if let Ok(host) = self.host.lock() {
            host.dispatch_pine(fired, store, handle, &**self.registration.notifier(), now);
            if !fired.is_empty() {
                chime(host.settings());
            }
        }
    }

    /// The banner the tab windows draw.
    pub(super) fn banner(&self) -> &SharedBanner {
        &self.banner
    }

    /// An active alert is converted from its market's quote.
    fn alerts_need_fx_rates(&self) -> bool {
        self.host.lock().is_ok_and(|host| {
            host.snapshot()
                .alerts
                .iter()
                .any(|alert| alert.state == AlertState::Active && alert.unit.needs_rates())
        })
    }

    /// One turn of the alerts: new FX rates, a fetch when an alert or a sheet (`charts_need_fx`
    /// for the chart windows') needs them, then the runtime when this window runs it, or a reload
    /// of what the agent did. What fired shows in the banner.
    pub(super) fn tick(
        &mut self,
        store: &SharedStore,
        quote_book: &WatchlistQuoteBook,
        quote_coordinator: &WatchlistQuoteCoordinator,
        charts_need_fx: impl FnOnce() -> bool,
    ) -> bool {
        if self.fx.poll() {
            self.runner.invalidate_quotes();
        }
        if self.alerts_need_fx_rates() || charts_need_fx() || self.window.editor_needs_fx_rates() {
            self.fx.refresh_if_stale();
        }
        let now = now_ms();
        let health = self
            .host
            .lock()
            .map(|host| host.health().clone())
            .unwrap_or_default();
        let turn = self.registration.decide(&health, now);

        let events = if turn.decision == GuiRuntimeDecision::Foreground && turn.owns_lease {
            let mut host = lock(&self.host);
            let runtime_state = if turn.service_state == AlertServiceState::Enabled {
                AlertServiceState::Disabled
            } else {
                turn.service_state
            };
            self.runner.tick(
                &mut host,
                store,
                quote_book,
                quote_coordinator,
                self.registration.notifier().as_ref(),
                self.fx.rates(),
                runtime_state,
                now,
            )
        } else {
            self.runner.suspend_quotes(quote_coordinator);
            let store = lock(store);
            lock(&self.host).reload_from_store(&store, now)
        };
        if events.is_empty() {
            return false;
        }
        let Ok(host) = self.host.lock() else {
            return false;
        };
        feed_banner(&self.banner, &events, host.settings(), now);
        chime(host.settings());
        true
    }
}

/// Puts what fired into the shared banner (a newer event replaces an older one).
fn feed_banner(
    banner: &SharedBanner,
    events: &[crate::model::alert::AlertTriggerEvent],
    settings: &crate::model::alert::AlertNotificationSettings,
    now: i64,
) {
    let mut banner = lock(banner);
    for event in events {
        banner.show_price(event, settings, now);
    }
}

/// The alert ids a notifier reported as clicked (ids that are not numbers are dropped).
fn clicked_alert_ids(clicked: &[String]) -> Vec<crate::model::alert::AlertId> {
    clicked.iter().filter_map(|id| id.parse().ok()).collect()
}

/// Plays the alert sound when the system's own notification does not carry one.
fn chime(settings: &crate::model::alert::AlertNotificationSettings) {
    if crate::model::alert::notification::in_app_sound_due(
        settings,
        crate::platform::has_system_notifications(),
    ) {
        SystemSounder.play(Sound::AlertTriggered);
    }
}

impl DegenViewApp {
    pub(super) fn tick_alerts(&mut self, ctx: &egui::Context) {
        let tabs = &self.tabs;
        let fired = self.alerts.tick(
            &self.store,
            &self.quote_book,
            &self.quote_coordinator,
            || {
                tabs.slots().iter().any(|tab| {
                    tab.content.lock().is_ok_and(|content| {
                        matches!(&*content, TabContent::Chart(workspace) if workspace.alert_editor_needs_fx_rates())
                    })
                })
            },
        );
        if fired {
            self.tabs.repaint_windows(ctx);
        }
        let clicked = clicked_alert_ids(&self.notifier.take_clicked());
        if !clicked.is_empty()
            && let Ok(mut actions) = self.actions.lock()
        {
            actions.extend(clicked.into_iter().map(super::AppAction::OpenAlert));
            ctx.request_repaint();
        }
    }

    /// Opens the chart of a price alert whose banner or notification was clicked: the focused
    /// chart tab, else the newest one, else a new tab for its market. Nothing for a deleted alert.
    pub(super) fn open_alert_chart(
        &mut self,
        ctx: &egui::Context,
        alert_id: crate::model::alert::AlertId,
    ) {
        let Some(target) = self.alerts.host().lock().ok().and_then(|host| {
            host.snapshot()
                .alerts
                .iter()
                .find(|alert| alert.id == alert_id)
                .map(|alert| crate::model::alert::pane::target_of(alert, None, now_ms()))
        }) else {
            return;
        };
        let is_chart = |content: &TabContent| matches!(content, TabContent::Chart(_));
        let focused = self.tabs.focused_tab();
        let tab = self
            .tabs
            .shared()
            .content(focused)
            .filter(|content| content.lock().is_ok_and(|content| is_chart(&content)))
            .map(|_| focused)
            .or_else(|| {
                self.tabs.slots().iter().rev().find_map(|slot| {
                    slot.content
                        .lock()
                        .ok()
                        .filter(|content| is_chart(content))
                        .map(|content| content.id())
                })
            });
        let tab = match tab {
            Some(tab) => tab,
            None => {
                let market = &target.market;
                let item = crate::model::watchlist::WatchlistInstrument::from_market(
                    market.source,
                    &market.symbol,
                    &market.symbol,
                );
                self.add_watchlist_tab(item, ctx);
                match self.tabs.find(is_chart) {
                    Some(tab) => tab,
                    None => return,
                }
            }
        };
        if let Some(content) = self.tabs.shared().content(tab)
            && let Ok(mut content) = content.lock()
            && let TabContent::Chart(workspace) = &mut *content
        {
            workspace.open_alert_target(target, ctx);
        }
        self.tabs.show(ctx, tab);
    }

    /// Shows the Alerts window while it is open.
    pub(super) fn sync_alerts_viewport(&self, ctx: &egui::Context) {
        let alerts = &self.alerts;
        if !alerts.window.is_open() {
            return;
        }
        window::sync_viewport(
            ctx,
            AlertsWindowEnv {
                window: alerts.window.clone(),
                alert_host: Arc::clone(&alerts.host),
                registration: alerts.registration.clone(),
                fx: alerts.fx.shared().clone(),
                store: Arc::clone(&self.store),
                quote_book: self.quote_book.clone(),
                quote_coordinator: self.quote_coordinator.clone(),
                settings_host: Arc::clone(&self.settings_host),
                pine_host: Arc::clone(&self.pine_host),
                app_actions: Arc::clone(&self.actions),
            },
        );
    }
}

#[cfg(test)]
mod clicked_tests {
    use super::clicked_alert_ids;

    #[test]
    fn clicked_ids_become_alert_ids() {
        let clicked = ["7".to_owned(), "x".to_owned(), "12".to_owned()];
        assert_eq!(clicked_alert_ids(&clicked), vec![7, 12]);
    }
}
