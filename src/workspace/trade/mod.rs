//! The tab's trading side: the order sheet beside the charts, the orders panel under them, and the
//! venue they trade on. `broker`, `paper` and `sheet` act on it; the rest of the workspace opens and
//! closes it and passes it what a chart asked for.

use crate::host::paper::PaperHost;
use crate::host::trading::TradingHub;
use crate::model::broker::venue::TradingVenue;
use crate::ui;
use crate::ui::broker::panel::BrokerPanelState;
use crate::ui::paper::panel::PaperPanel;
use crate::ui::trade::order_sheet::SheetState;
use crate::workspace::{ChartWorkspace, WorkspaceAction};
use degenview_market_core::lock::lock;
use eframe::egui;
use std::sync::{Arc, Mutex};

pub(in crate::workspace) mod broker;
pub(in crate::workspace) mod paper;
pub(in crate::workspace) mod sheet;

#[derive(Default)]
pub(in crate::workspace) struct TradeSide {
    /// The venues this tab can trade on, handed in by the window.
    hub: Option<Arc<TradingHub>>,
    /// The orders panel under the charts.
    panel_visible: bool,
    /// The order sheet beside the chart. Open and closed with the orders panel, and by its own ✕.
    sheet_visible: bool,
    sheet: SheetState,
    /// Position and order lines are hidden on this tab's charts (context menu, Alt+Shift+H). Saved
    /// with the tab; Settings ▸ Trading ▸ positions and orders stays the master switch.
    lines_hidden: bool,
    /// Where this tab's trading happens: paper, or a connected broker with real money. Not
    /// saved: a tab always starts on paper.
    venue: TradingVenue,
    broker_panel: BrokerPanelState,
    paper_panel: PaperPanel,
    /// Last order sizes per market while the tab has no hub (it saves nowhere).
    sizes: std::collections::BTreeMap<String, f64>,
    /// Tests set the chart choices a hub would hold.
    #[cfg(test)]
    pub(in crate::workspace) prefs_override: Option<crate::trading::prefs::ChartTradingPrefs>,
}

impl TradeSide {
    /// Gives the tab the venues it can trade on; the first hub handed in stays.
    pub(in crate::workspace) fn set_hub(&mut self, hub: &Arc<TradingHub>) {
        if self.hub.is_none() {
            self.hub = Some(Arc::clone(hub));
        }
    }

    /// How orders and positions look and behave on charts (Settings ▸ Trading); the defaults
    /// until the tab has a hub.
    pub(in crate::workspace) fn chart_prefs(&self) -> crate::trading::prefs::ChartTradingPrefs {
        #[cfg(test)]
        if let Some(prefs) = self.prefs_override {
            return prefs;
        }
        self.hub
            .as_ref()
            .map(|hub| hub.chart_prefs())
            .unwrap_or_default()
    }

    /// The size a quick order on the market `key` uses: the last one used there, else the default
    /// from Settings ▸ Trading.
    pub(in crate::workspace) fn order_size(&self, key: &str) -> f64 {
        self.hub
            .as_ref()
            .and_then(|hub| hub.order_size(key))
            .or_else(|| self.sizes.get(key).copied())
            .unwrap_or_else(|| self.chart_prefs().default_order_size)
    }

    /// Remembers the size just ordered on the market `key`.
    pub(in crate::workspace) fn remember_order_size(&mut self, key: &str, size: f64) {
        if !crate::trading::prefs::valid_size(size) {
            return;
        }
        self.sizes.insert(key.to_owned(), size);
        if let Some(hub) = &self.hub {
            hub.remember_order_size(key, size);
        }
    }

    /// Whether this tab trades at a broker rather than on paper.
    pub(in crate::workspace) fn is_live_venue(&self) -> bool {
        self.venue.is_live()
    }

    pub(in crate::workspace) fn lines_hidden(&self) -> bool {
        self.lines_hidden
    }

    pub(in crate::workspace) fn set_lines_hidden(&mut self, hidden: bool) {
        self.lines_hidden = hidden;
    }

    pub(in crate::workspace) fn toggle_lines_hidden(&mut self) {
        self.lines_hidden = !self.lines_hidden;
    }

    pub(in crate::workspace) fn is_panel_open(&self) -> bool {
        self.panel_visible
    }

    #[cfg(test)]
    pub(in crate::workspace) fn is_sheet_open(&self) -> bool {
        self.sheet_visible
    }

    /// Opens the orders panel and the order sheet beside it.
    pub(in crate::workspace) fn open_panel(&mut self) {
        self.panel_visible = true;
        self.sheet_visible = true;
    }

    /// The tool rail's trading button: the orders and the order sheet open and close together.
    pub(in crate::workspace) fn toggle_panel(&mut self) {
        self.panel_visible = !self.panel_visible;
        self.sheet_visible = self.panel_visible;
    }

    /// Shows what paper orders placed from a chart had to say (why they failed) in the panel.
    pub(in crate::workspace) fn report_paper_messages(&mut self, messages: &[String]) {
        self.paper_panel.report_messages(messages);
    }

    #[cfg(test)]
    pub(in crate::workspace) fn sheet(&self) -> &SheetState {
        &self.sheet
    }
}

impl ChartWorkspace {
    /// The order sheet at the right and the orders panel at the bottom, while they are open. The
    /// paper host is locked only while the paper panel draws (see `ChartWorkspace::ui`).
    pub(in crate::workspace) fn show_trade_panels(
        &mut self,
        ui: &mut egui::Ui,
        paper: &Arc<Mutex<PaperHost>>,
    ) -> Vec<WorkspaceAction> {
        let mut actions = Vec::new();
        if self.trade.sheet_visible {
            let sheet_actions = egui::Panel::right(egui::Id::unique(("trade_sheet", self.id)))
                .resizable(true)
                .default_size(340.0)
                .min_size(300.0)
                .max_size(460.0)
                .frame(
                    egui::Frame::new()
                        .fill(ui::kit::window())
                        .inner_margin(egui::Margin::ZERO),
                )
                .show(ui, |ui| self.show_trade_sheet(ui))
                .inner;
            actions.extend(sheet_actions);
        }

        if self.trade.panel_visible {
            let mut panel_actions: Vec<WorkspaceAction> = Vec::new();
            let events = egui::Panel::bottom(egui::Id::unique(("paper_panel", self.id)))
                .resizable(true)
                .default_size(340.0)
                .min_size(280.0)
                .frame(egui::Frame::new().fill(ui::kit::window()))
                .show(ui, |ui| {
                    let Some((venue, bar)) = self.panel_venue(ui, &mut panel_actions) else {
                        return Vec::new();
                    };
                    let hub = self.trade.hub.clone();
                    let context = self.broker_panel_context();
                    let paper_handle = self.paper_handle(paper);
                    match (venue.broker(), hub, context) {
                        (Some(_), Some(hub), Some(context)) => {
                            let Some(backend) = hub.backend(venue) else {
                                return Vec::new();
                            };
                            let stats = backend.stats();
                            crate::ui::broker::panel::ui(
                                ui,
                                &mut self.trade.broker_panel,
                                &*backend,
                                context,
                                &bar,
                                stats.as_ref(),
                            )
                        }
                        _ => self
                            .trade
                            .paper_panel
                            .ui(ui, &mut lock(&paper_handle), &bar),
                    }
                })
                .inner;
            actions.extend(panel_actions);
            for event in events {
                self.apply_panel_event(event, &mut actions);
            }
            if let Some(open) = self.trade.paper_panel.take_open_request() {
                self.open_market_of_row(open, ui.ctx());
            }
        }
        actions
    }
}
