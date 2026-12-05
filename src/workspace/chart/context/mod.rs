//! The chart's right-click menu, from the click to the effect.
//!
//! A chart card reports a right-click (`ChartPointer::context`); this module turns it into a
//! [`ChartContext`] snapshot, builds the menu from the chart's current state
//! (`model::chart::context`), draws it (`ui::chart::context_menu`), and runs the chosen command.
//! Every effect goes through the owners that already exist: the drawing undo stack, the paper
//! panel's ticket, the alert editor, the settings sheet, the template dialogs. Opening the menu
//! and choosing an entry never place an order, save an alert or touch another chart: the
//! snapshot is checked against the live workspace first, and a stale one is refused with a
//! message.

use crate::i18n::{tr, tr_n};
use crate::model::Anchor;
use crate::model::alert::LineTarget;
use crate::model::alert::{AlertCondition, AlertState};
use crate::model::chart;
use crate::model::chart::clipboard::{DrawingClip, Origin};
use crate::model::chart::context::IndicatorFacts;
use crate::model::chart::context::{
    ChartContext, Command, Facts, Live, OrderFacts, PaneFacts, PaperAccess, TemplateRow,
};
use crate::model::chart::object_tree::{IndicatorKey, Key as TreeKey};
use crate::model::chart::price_scale::PriceScaleMode;
use crate::model::chart::template::ApplyScope;
use crate::model::drawings::pane::PaneRef;
use crate::model::drawings::{arrange, folders, layout};
use crate::model::overlay::{Move, OverlayCommand};
use crate::model::paper::{PaperOrderRole, PaperOrderSide, PaperOrderType};
use crate::model::pine::bundled;
use crate::model::pine::command::ScriptCommand;
use crate::model::session_stats;
use crate::model::{BuiltIn, IndicatorConfig, IndicatorKey};
use crate::ui::ContextRequest;
use crate::ui::PlotMap;
use crate::ui::chart::context_menu::{self, MenuState, Outcome};
use crate::ui::chart::indicator_action::Action;
use crate::ui::chart::object_tree::{self as tree_view, Rename, TreeAction, TreeState};
use crate::ui::chart::session_stats_view::{self, StatsViewState};
use crate::ui::chart::settings::templates::{self, TemplateState};
use crate::ui::chart::table_view::{self, TableAction, TableViewState};
use crate::workspace::alerts::AlertRequest;
use crate::workspace::overlay::actions::reverts_to_regular;
use crate::workspace::undo::Snapshot;
use crate::workspace::*;
use eframe::egui::{Context, Id, Pos2, Rect, Vec2};

/// How long a message stays up.
const NOTICE_LIFETIME: Duration = Duration::from_secs(4);

pub(in crate::workspace) struct OpenMenu {
    context: ChartContext,
    at: Pos2,
    state: MenuState,
    serial: u64,
    /// The templates the submenu lists, read once when the menu opened.
    templates: Vec<TemplateRow>,
}

pub(in crate::workspace) struct Notice {
    pub(in crate::workspace) text: String,
    pub(in crate::workspace) error: bool,
    at: Instant,
}

/// A paper quick order the user is asked to confirm before it is placed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::workspace) struct PendingOrder {
    chart_id: u64,
    order: chart::context::QuickOrder,
    price: f64,
}

/// Everything the chart menus keep between frames.
#[derive(Default)]
pub(in crate::workspace) struct ContextState {
    menu: Option<OpenMenu>,
    serial: u64,
    pub(in crate::workspace) notice: Option<Notice>,
    /// The chart a Table view or Object Tree shows, when open.
    pub(in crate::workspace) table_chart: Option<u64>,
    pub(in crate::workspace) tree_chart: Option<u64>,
    /// The chart the Session statistics panel reads, when open.
    pub(in crate::workspace) stats_chart: Option<u64>,
    /// The Pine logs pane: the chart it shows and what it keeps between frames.
    pub(in crate::workspace) logs: crate::workspace::pine::logs::PineLogsPane,
    /// A bulk indicator removal waiting for its confirmation.
    confirm_remove_indicators: Option<u64>,
    /// A quick order waiting for its one short confirmation (one-click trading is off).
    confirm_order: Option<PendingOrder>,
    /// Alt+Shift+S / Alt+Shift+B pressed: run the sell or buy row the crosshair price would
    /// offer, at the next frame that has the paper host.
    order_at_cursor: Option<PaperOrderSide>,
    /// The template dialogs opened from the menu, and the chart they act on.
    templates: TemplateState,
    templates_chart: Option<u64>,
    /// The price alerts the app holds, for the chart's alert lines and their menu.
    pub(in crate::workspace) alerts: Vec<PriceAlert>,
    /// The line each sloped alert was last told to follow, so an edit that is still on its way
    /// to the alerts is not sent again every frame.
    followed: std::collections::HashMap<crate::model::alert::AlertId, LineTarget>,
    /// The last time and price the pointer was over a chart's plot, where a pasted copy lands.
    hover: Option<(u64, crate::model::Anchor, Option<PaneRef>)>,
    table: TableViewState,
    tree: TreeState,
    stats: StatsViewState,
}

/// Where the copied drawings wait: shared by every tab and window of the app.
fn clip_id() -> Id {
    Id::new("degenview-drawing-clip")
}

/// How far above its place a paste lands where it is placed by the screen, in points, so it does
/// not cover what it was copied from (TradingView's offset).
const PASTE_LIFT: f32 = 40.0;

fn stored_clip(ctx: &Context) -> Option<DrawingClip> {
    ctx.data(|data| data.get_temp::<DrawingClip>(clip_id()))
}

impl ChartWorkspace {
    // MARK: Opening

    /// Opens the menu for a right-click a chart reported.
    pub(in crate::workspace) fn open_context_menu(
        &mut self,
        chart_id: u64,
        request: ContextRequest,
    ) {
        let Some(chart) = self.charts.iter().find(|chart| chart.id == chart_id) else {
            return;
        };
        if !chart.is_market() {
            return;
        }
        let current = Some(chart.chart.appearance());
        let context = ChartContext {
            chart_id,
            symbol: chart.symbol.clone(),
            source: chart.source,
            time_ms: request.time_ms,
            price: request.price,
            target: request.target,
        };
        self.focus_chart(chart_id);
        self.context.serial += 1;
        let templates = if matches!(context.target, chart::context::Target::Background) {
            self.context
                .templates
                .entries(&self.store)
                .into_iter()
                .map(|entry| TemplateRow {
                    id: entry.id,
                    name: entry.name,
                    built_in: entry.built_in,
                    // Applying it would leave the chart as it is: it is the current look.
                    current: current.as_ref().is_some_and(|look| {
                        ApplyScope::AppearanceAndCanvas.merge(look, &entry.appearance) == *look
                    }),
                })
                .collect()
        } else {
            Vec::new()
        };
        self.context.menu = Some(OpenMenu {
            context,
            at: request.at,
            state: MenuState::default(),
            serial: self.context.serial,
            templates,
        });
    }

    /// Whether a chart menu is up, so Escape closes it before it disarms a tool.
    /// Shows or hides the Object tree of the focused market chart (the toolbar button and its key).
    pub(in crate::workspace) fn toggle_focused_object_tree(&mut self) {
        if let Some(chart_id) = self.focused_market_chart().map(|chart| chart.id) {
            self.context.tree_chart = toggled(self.context.tree_chart, chart_id);
        }
    }

    /// The Object tree shows the focused chart.
    pub(in crate::workspace) fn object_tree_open(&self) -> bool {
        self.focused_market_chart()
            .is_some_and(|chart| self.context.tree_chart == Some(chart.id))
    }

    pub(in crate::workspace) fn context_menu_open(&self) -> bool {
        self.context.menu.is_some()
    }

    /// Remembers where the pointer is on a chart, for a keyboard paste.
    pub(in crate::workspace) fn note_hover(
        &mut self,
        chart_id: u64,
        anchor: Option<crate::model::Anchor>,
        pane: Option<PaneRef>,
    ) {
        if let Some(anchor) = anchor {
            self.context.hover = Some((chart_id, anchor, pane));
        }
    }

    /// Alt+Shift+S / Alt+Shift+B: the sell or buy row of the chart menu at the crosshair price.
    pub(in crate::workspace) fn request_order_at_cursor(&mut self, side: PaperOrderSide) {
        self.context.order_at_cursor = Some(side);
    }

    /// Runs what [`Self::request_order_at_cursor`] asked: the instant quick order on that side at
    /// the crosshair price (a limit or a stop, by which side of the last price it is), under the
    /// one-click rules. Nothing happens without a crosshair on the focused chart.
    fn run_order_at_cursor(&mut self, host: &mut PaperHost, side: PaperOrderSide) {
        let Some(chart_id) = self.resolved_focused_id() else {
            return;
        };
        let Some((_, anchor, None)) = self
            .context
            .hover
            .clone()
            .filter(|(hover, _, _)| *hover == chart_id)
        else {
            return;
        };
        let Some(index) = self.chart_index(chart_id) else {
            return;
        };
        if !self.charts[index].is_market() {
            return;
        }
        match self.suggested_orders(index, anchor.price) {
            Some(orders) => {
                if let Some(order) = orders.into_iter().find(|order| order.side == side) {
                    self.run_quick_order(host, index, order, anchor.price);
                }
            }
            None => self.say(
                "Move the crosshair away from the last price to order there.",
                true,
            ),
        }
    }

    /// The two orders a price suggests on a chart, from its last price and tick.
    fn suggested_orders(
        &self,
        index: usize,
        price: f64,
    ) -> Option<[chart::context::QuickOrder; 2]> {
        let chart = &self.charts[index];
        let cut = self.replay.cut_for(chart, self.shared_timeframe);
        let last = displayed_candles(&chart.candles, cut)
            .last()
            .map(|candle| candle.close)?;
        let tick = Self::paper_instrument(&self.charts[index]).tick_size;
        chart::context::suggest_orders(price, last, tick)
    }

    /// An order at a price with the one-click rules: a live broker or a missing paper account opens
    /// the ticket, one-click trading places it at the remembered size, otherwise a short
    /// confirmation asks first.
    fn run_quick_order(
        &mut self,
        host: &mut PaperHost,
        index: usize,
        order: chart::context::QuickOrder,
        price: f64,
    ) {
        let chart_id = self.charts[index].id;
        if self.trade.is_live_venue() || host.snapshot().selected_account_id.is_none() {
            self.open_ticket(host, index, Some((order.side, order.kind)), price);
        } else if self.trade.chart_prefs().one_click {
            self.place_quick_order(host, index, order, price);
        } else {
            self.context.confirm_order = Some(PendingOrder {
                chart_id,
                order,
                price,
            });
        }
    }

    /// The "+" button: opens the order ticket on that chart's market at the clicked price, as a
    /// limit or a stop by which side of the last price it is.
    pub(in crate::workspace) fn open_order_at_price(
        &mut self,
        host: &mut PaperHost,
        chart_id: u64,
        price: f64,
    ) {
        let Some(index) = self.chart_index(chart_id) else {
            return;
        };
        let suggestion = self
            .suggested_orders(index, price)
            .map(|[first, _]| (first.side, first.kind));
        self.open_ticket(host, index, suggestion, price);
    }

    /// A header BUY / SELL pill: a market order at the remembered size under the one-click rules.
    pub(in crate::workspace) fn quick_market_order(
        &mut self,
        host: &mut PaperHost,
        chart_id: u64,
        side: PaperOrderSide,
    ) {
        let Some(index) = self.chart_index(chart_id) else {
            return;
        };
        let chart = &self.charts[index];
        let cut = self.replay.cut_for(chart, self.shared_timeframe);
        let last = displayed_candles(&chart.candles, cut)
            .last()
            .map(|candle| candle.close);
        let order = chart::context::QuickOrder {
            side,
            kind: PaperOrderType::Market,
        };
        if self.trade.is_live_venue() || host.snapshot().selected_account_id.is_none() {
            self.open_ticket(
                host,
                index,
                Some((side, PaperOrderType::Market)),
                last.unwrap_or(f64::NAN),
            );
        } else if self.trade.chart_prefs().one_click {
            self.place_quick_order(host, index, order, last.unwrap_or(f64::NAN));
        } else {
            self.context.confirm_order = Some(PendingOrder {
                chart_id,
                order,
                price: last.unwrap_or(f64::NAN),
            });
        }
    }

    /// The size between the header pills: the order ticket, as a market buy.
    pub(in crate::workspace) fn open_market_ticket(&mut self, host: &mut PaperHost, chart_id: u64) {
        if let Some(index) = self.chart_index(chart_id) {
            self.open_ticket(
                host,
                index,
                Some((PaperOrderSide::Buy, PaperOrderType::Market)),
                f64::NAN,
            );
        }
    }

    /// Hands the workspace the price alerts the app holds.
    pub fn set_price_alerts(&mut self, alerts: &[PriceAlert]) {
        if self.context.alerts != alerts {
            self.context.alerts = alerts.to_vec();
        }
    }

    // MARK: Messages

    /// Shows a short message at the foot of the tab (a live order filled, say).
    pub fn announce(&mut self, text: impl Into<String>, error: bool) {
        self.say(text, error);
    }

    pub(in crate::workspace) fn say(&mut self, text: impl Into<String>, error: bool) {
        self.context.notice = Some(Notice {
            text: text.into(),
            error,
            at: Instant::now(),
        });
    }

    fn show_notice(&mut self, ctx: &Context) {
        if let Some((text, error)) = self.context.templates.take_notice() {
            self.say(text, error);
        }
        let Some(notice) = &self.context.notice else {
            return;
        };
        if notice.at.elapsed() > NOTICE_LIFETIME {
            self.context.notice = None;
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(500));
        ui::chart::notice::show(
            ctx,
            Id::new(("chart-notice", self.id)),
            &notice.text,
            notice.error,
        );
    }

    // MARK: Facts

    pub(in crate::workspace) fn chart_index(&self, chart_id: u64) -> Option<usize> {
        self.charts.iter().position(|chart| chart.id == chart_id)
    }

    /// Whether the chart can trade on paper at all. Having no account yet does not count against
    /// it: choosing an order entry creates the default account, as opening the paper panel does.
    fn paper_access(chart: &Chart) -> PaperAccess {
        if !chart.is_market() || !Self::supports_paper_trading(chart.source) {
            PaperAccess::Unsupported
        } else {
            PaperAccess::Available
        }
    }

    fn context_facts(
        &self,
        ctx: &Context,
        context: &ChartContext,
        templates: &[TemplateRow],
    ) -> Option<Facts> {
        let index = self.chart_index(context.chart_id)?;
        let chart = &self.charts[index];
        let replay_ms = self.replay.cut_for(chart, self.shared_timeframe);
        let last_price = displayed_candles(&chart.candles, replay_ms)
            .last()
            .map(|candle| candle.close);
        let instrument = Self::paper_instrument(chart);
        let live = self.live_facts(chart);
        // On a live venue the menu offers live orders, not paper ones.
        let paper = if live.is_some() {
            PaperAccess::Unsupported
        } else {
            Self::paper_access(chart)
        };
        let lines_offered =
            chart.is_market() && (paper == PaperAccess::Available || live.is_some());
        let applied = BuiltIn::ALL
            .iter()
            .filter(|indicator| indicator.applied(&chart.indicators))
            .count();
        let appearance = chart.chart.appearance();
        let has_financials = self.fundamentals.is_some()
            && crate::host::fundamentals::security(&InstrumentId::new(chart.source, &chart.symbol))
                .is_some();
        let mut facts = Facts {
            financials: has_financials,
            price_format: chart.chart.price_format(),
            last_price,
            tick: instrument.tick_size,
            replay: self.replay.is_engaged(),
            replay_account: self.has_replay_account(),
            alerts_supported: chart.is_market() && ui::supports_alerts(chart.source),
            paper,
            live,
            drawings: chart.drawings.iter().filter(|d| is_lockable(d)).count(),
            // The compared markets count as indicators here, and go with them.
            indicators: applied + chart.chart.pine_instances().len() + chart.overlays.len(),
            clipboard: stored_clip(ctx).is_some(),
            time_locked: chart.chart.time_lock().is_some(),
            table_open: self.context.table_chart == Some(chart.id),
            tree_open: self.context.tree_chart == Some(chart.id),
            stats_open: self.context.stats_chart == Some(chart.id),
            explain_range: chart.is_market() && self.copilot.can_run(),
            scale_mode: chart.scale_mode,
            bar_countdown: appearance.canvas.bar_countdown,
            status: appearance.canvas,
            bar_countdown_eligible: chart::countdown::eligible(
                appearance.style.effective_type(chart.source),
                chart.source,
            ),
            positions_hidden: lines_offered.then(|| self.trade.lines_hidden()),
            ..Facts::default()
        };
        match &context.target {
            chart::context::Target::Pane { instance } => {
                facts.pane = chart
                    .chart
                    .pine_instances()
                    .iter()
                    .find(|candidate| candidate.id == *instance)
                    .map(|instance| PaneFacts {
                        name: instance.name.clone(),
                        has_points: self.charts[index].chart.has_point_inputs(instance.id),
                        visible: instance.visible,
                        order: instance.visual_order,
                        fit_visible: instance.pane_fit_visible,
                        scale_adjusted: chart.chart.pane_scale_adjusted(instance.id),
                    });
            }
            chart::context::Target::Indicator { key } => {
                facts.indicator = self.indicator_facts(context.chart_id, *key);
            }
            chart::context::Target::Alert { id } => {
                facts.alert = self
                    .context
                    .alerts
                    .iter()
                    .find(|alert| alert.id == *id)
                    .map(|alert| alert.state);
            }
            chart::context::Target::Position { key } => {
                facts.position = chart
                    .chart
                    .paper
                    .positions
                    .iter()
                    .find(|(position, _)| position.instrument.key == *key)
                    .map(|(position, _)| chart::context::PositionFacts {
                        side: if position.side().is_long() {
                            PaperOrderSide::Buy
                        } else {
                            PaperOrderSide::Sell
                        },
                        quantity: crate::model::paper::format::quantity(
                            position.quantity(),
                            &position.instrument,
                        ),
                        entry: crate::model::paper::format::price(
                            position.average_entry_price,
                            &position.instrument,
                        ),
                        protected: [PaperOrderRole::TakeProfit, PaperOrderRole::StopLoss]
                            .into_iter()
                            .all(|role| {
                                chart.chart.paper.orders.iter().any(|order| {
                                    order.role == role
                                        && order.account_id == position.account_id
                                        && order.instrument.key == *key
                                })
                            }),
                    });
            }
            chart::context::Target::Order { id } => {
                facts.order = chart
                    .chart
                    .paper
                    .orders
                    .iter()
                    .find(|order| order.id == *id)
                    .map(|order| OrderFacts {
                        cancelable: order.status.is_working(),
                    });
            }
            _ => {}
        }
        facts.templates = templates.to_vec();
        Some(facts)
    }

    fn live_state(&self, context: &ChartContext) -> Live {
        let chart = self
            .charts
            .iter()
            .find(|chart| chart.id == context.chart_id);
        Live {
            chart: chart.map(|chart| (chart.symbol.clone(), chart.source)),
            instances: chart
                .map(|chart| chart.chart.pine_instances().iter().map(|i| i.id).collect())
                .unwrap_or_default(),
            built_ins: chart
                .map(|chart| {
                    BuiltIn::ALL
                        .into_iter()
                        .filter(|kind| kind.applied(&chart.indicators))
                        .collect()
                })
                .unwrap_or_default(),
            alerts: self.context.alerts.iter().map(|alert| alert.id).collect(),
            orders: chart
                .map(|chart| chart.chart.paper.orders.iter().map(|o| o.id).collect())
                .unwrap_or_default(),
            positions: chart
                .map(|chart| {
                    chart
                        .chart
                        .paper
                        .positions
                        .iter()
                        .map(|(position, _)| position.instrument.key.clone())
                        .collect()
                })
                .unwrap_or_default(),
        }
    }

    // MARK: Drawing the menu

    /// Draws the open menu and the dialogs it leads to, and runs what was chosen.
    pub(in crate::workspace) fn show_context_ui(
        &mut self,
        ctx: &Context,
        host: &mut PaperHost,
    ) -> Vec<WorkspaceAction> {
        let mut actions = self.apply_alert_moves();
        self.apply_scale_requests();
        if let Some(side) = self.context.order_at_cursor.take() {
            self.run_order_at_cursor(host, side);
        }
        if let Some(mut open) = self.context.menu.take() {
            match self.context_facts(ctx, &open.context, &open.templates) {
                // The chart closed while the menu was up: it goes with it.
                None => {}
                Some(facts) => {
                    let entries = chart::context::menu(&open.context, &facts);
                    let id = Id::new(("chart-context-menu", self.id, open.serial));
                    let outcome = context_menu::show(
                        ctx,
                        id,
                        open.at,
                        &entries,
                        &mut open.state,
                        ctx.content_rect(),
                    );
                    match outcome {
                        Outcome::Open => self.context.menu = Some(open),
                        Outcome::Close => {}
                        Outcome::Run(command) => {
                            actions.extend(self.run_context_command(
                                ctx,
                                host,
                                open.context,
                                command,
                            ));
                        }
                    }
                }
            }
        }
        self.confirm_indicators_removal(ctx);
        self.confirm_quick_order(ctx, host);
        self.show_template_dialogs(ctx);
        self.poll_snapshot(ctx);
        self.show_snapshot_sheets(ctx);
        self.show_notice(ctx);
        actions
    }

    /// What the menu of the legend row `key` on `chart_id` offers.
    fn indicator_facts(&self, chart_id: u64, key: IndicatorKey) -> Option<IndicatorFacts> {
        let chart = self.charts.iter().find(|chart| chart.id == chart_id)?;
        match key {
            IndicatorKey::BuiltIn(kind) => Some(IndicatorFacts {
                visible: !kind.hidden(&chart.indicators),
                pending: false,
                has_settings: kind == BuiltIn::Ema,
                ema_period: (kind == BuiltIn::Ema).then_some(chart.indicators.ema_period),
                order: None,
                has_points: false,
                has_source: false,
            }),
            IndicatorKey::Script(id) => {
                let Some(instance) = chart
                    .chart
                    .pine_instances()
                    .iter()
                    .find(|instance| instance.id == id)
                else {
                    return Some(IndicatorFacts {
                        visible: true,
                        pending: true,
                        has_settings: false,
                        ema_period: None,
                        order: None,
                        has_points: false,
                        has_source: false,
                    });
                };
                let overlay = chart.chart.declaration(&instance.source).overlay;
                Some(IndicatorFacts {
                    visible: instance.visible,
                    pending: false,
                    has_settings: true,
                    ema_period: None,
                    order: overlay.then_some(instance.visual_order),
                    has_points: chart.chart.has_point_inputs(id),
                    has_source: instance.saved_script_id().is_some(),
                })
            }
        }
    }

    fn show_template_dialogs(&mut self, ctx: &Context) {
        if !self.context.templates.has_dialog() {
            return;
        }
        let Some(chart_id) = self.context.templates_chart else {
            return;
        };
        let store = self.store.clone();
        let Some(chart) = self.charts.iter_mut().find(|chart| chart.id == chart_id) else {
            self.context.templates_chart = None;
            return;
        };
        let _ = templates::dialogs(ctx, &mut self.context.templates, &store, &mut chart.chart);
    }

    // MARK: Running a command

    fn run_context_command(
        &mut self,
        ctx: &Context,
        host: &mut PaperHost,
        context: ChartContext,
        command: Command,
    ) -> Vec<WorkspaceAction> {
        let mut actions = Vec::new();
        // The menu may have been open while the chart or its target changed.
        if let Err(stale) = chart::context::check(&context, &self.live_state(&context)) {
            self.say(stale.message(), true);
            return actions;
        }
        let chart_id = context.chart_id;
        let Some(index) = self.chart_index(chart_id) else {
            return actions;
        };
        match command {
            Command::CopyPrice => {
                let format = self.charts[index].chart.price_format();
                match context.price() {
                    Some(price) => {
                        let text = format.plain(price);
                        ctx.copy_text(text.clone());
                        self.say(tr!("Copied {text}", text = text), false);
                    }
                    None => self.say(tr!("There is no price at that point."), true),
                }
            }
            Command::Paste => self.paste(ctx, &context),
            Command::AddAlert => self.start_alert(&context, host),
            Command::DrawHorizontalLine => self.draw_horizontal_line(&context, index),
            Command::QuickOrder(order) => {
                // A menu row opens the ticket with the side, price and type filled in.
                if let Some(price) = context.price() {
                    self.open_ticket(host, index, Some((order.side, order.kind)), price);
                }
            }
            Command::AddOrder => {
                if let Some(price) = context.price() {
                    self.open_order_at_price(host, chart_id, price);
                }
            }
            Command::ToggleTimeLock => {
                let card = &mut self.charts[index].chart;
                if card.time_lock().is_some() {
                    card.set_time_lock(None);
                } else {
                    card.set_time_lock(context.time_ms);
                }
            }
            Command::ToggleTable => {
                self.context.table_chart = toggled(self.context.table_chart, chart_id);
            }
            Command::ToggleObjectTree => {
                self.context.tree_chart = toggled(self.context.tree_chart, chart_id);
            }
            Command::ToggleSessionStats => {
                self.context.stats_chart = toggled(self.context.stats_chart, chart_id);
            }
            Command::TogglePositionLines => self.trade.toggle_lines_hidden(),
            Command::ExplainRange => {
                for other in &mut self.charts {
                    other.chart.set_explain_armed(false);
                }
                self.tools.disarm_zoom();
                self.charts[index].chart.set_explain_armed(true);
            }
            Command::ApplyTemplate(id) => {
                let store = self.store.clone();
                let card = &mut self.charts[index].chart;
                match self.context.templates.apply(&store, id, card) {
                    Ok(name) => self.say(tr!("Applied the template “{name}”.", name = name), false),
                    Err(message) => self.say(message, true),
                }
            }
            Command::SaveTemplate => {
                self.context.templates_chart = Some(chart_id);
                self.context.templates.open_save();
            }
            Command::ManageTemplates => {
                self.context.templates_chart = Some(chart_id);
                self.context.templates.open_manage();
            }
            Command::ResetTemplate => {
                self.context.templates_chart = Some(chart_id);
                self.context.templates.open_reset();
            }
            Command::RemoveDrawings => self.tools.ask_to_remove_all(chart_id),
            Command::RemoveIndicators => self.context.confirm_remove_indicators = Some(chart_id),
            Command::OpenSettings => {
                self.settings_state = ChartSettingsState::default();
                self.settings_state.tab = chart_settings::Tab::Appearance;
                self.settings_chart = Some(chart_id);
            }
            Command::ResetPriceScale => self.charts[index].chart.reset_price_scale(),
            Command::SetScaleMode(mode) => self.set_scale_mode(chart_id, mode),
            Command::ToggleBarCountdown => {
                let canvas = &mut self.charts[index].chart.appearance_mut().canvas;
                canvas.bar_countdown = !canvas.bar_countdown;
            }
            Command::OpenFinancials => {
                let chart = &self.charts[index];
                let instrument = InstrumentId::new(chart.source, &chart.symbol);
                return vec![WorkspaceAction::OpenFinancials(instrument, None)];
            }
            Command::ResetChartView => self.charts[index].chart.reset_view(),
            Command::GoToDate => self.open_go_to_date(chart_id),
            Command::PaneSettings(_) => {
                self.settings_state = ChartSettingsState::default();
                self.settings_state.tab = chart_settings::Tab::Scripts;
                self.settings_chart = Some(chart_id);
            }
            Command::PaneToggle(instance) => self.toggle_script(chart_id, instance),
            Command::PaneResetPoints(instance) => self.reset_points(chart_id, instance),
            Command::PaneRemove(instance) => {
                self.remove_pine_instance_from(chart_id, instance);
            }
            Command::PaneOrder(instance, order) => {
                self.edit_script(chart_id, &ScriptCommand::order(instance, order));
            }
            Command::PaneFitVisible(instance) => {
                let card = &mut self.charts[index].chart;
                let fit_visible = card
                    .pine_instances()
                    .iter()
                    .find(|candidate| candidate.id == instance)
                    .is_some_and(|candidate| candidate.pane_fit_visible);
                card.set_pane_fit_visible(instance, !fit_visible);
            }
            Command::PaneResetScale(instance) => {
                self.charts[index].chart.reset_pane_scale(instance)
            }
            Command::ToggleStatus(item) => {
                let mut appearance = self.charts[index].chart.appearance();
                appearance.canvas.toggle(item);
                self.charts[index].chart.set_appearance(appearance);
            }
            Command::OpenStatusSettings => {
                self.settings_state = ChartSettingsState::default();
                self.settings_state.tab = chart_settings::Tab::StatusLine;
                self.settings_chart = Some(chart_id);
            }
            Command::ToggleIndicator(key) => {
                self.apply_indicator_action(chart_id, &Action::ToggleVisible(key));
            }
            Command::RemoveIndicator(key) => {
                let action = match key {
                    IndicatorKey::BuiltIn(kind) => Action::Remove(kind),
                    IndicatorKey::Script(instance) => Action::RemoveScript(instance),
                };
                self.apply_indicator_action(chart_id, &action);
            }
            Command::IndicatorSettings(IndicatorKey::Script(instance)) => {
                // The popover stands beside the menu row that asked for it.
                let at = ctx.pointer_latest_pos().unwrap_or_default();
                let anchor = Rect::from_min_size(at, Vec2::ZERO);
                self.apply_indicator_action(chart_id, &Action::ConfigureScript(instance, anchor));
            }
            Command::IndicatorSettings(IndicatorKey::BuiltIn(_)) => {
                self.apply_indicator_action(chart_id, &Action::OpenIndicatorSettings);
            }
            Command::IndicatorSource(instance) => {
                self.apply_indicator_action(chart_id, &Action::OpenSource(instance));
            }
            Command::EmaPeriod(period) => {
                self.apply_indicator_action(chart_id, &Action::EmaPeriod(period));
            }
            Command::OpenPineStudio => actions.push(WorkspaceAction::OpenPineScripts),
            Command::PineLogs(instance) => self.open_pine_logs(chart_id, Some(instance)),
            Command::EditAlert(id) => {
                if let Some(alert) = self.context.alerts.iter().find(|alert| alert.id == id) {
                    self.alerts.edit(alert);
                }
            }
            Command::ToggleAlert(id) => {
                let next =
                    self.context.alerts.iter().find(|alert| alert.id == id).map(
                        |alert| match alert.state {
                            crate::model::alert::AlertState::Active => {
                                crate::model::alert::AlertState::Paused
                            }
                            _ => crate::model::alert::AlertState::Active,
                        },
                    );
                if let Some(state) = next {
                    actions.push(WorkspaceAction::SetAlertState { id, state });
                }
            }
            Command::DeleteAlert(id) => actions.push(WorkspaceAction::DeleteAlert(id)),
            Command::LiveOrder(request) => self.open_live_ticket(index, request),
            Command::CancelOrder(id) => {
                let failures = Self::apply_paper_overlay_actions(
                    host,
                    vec![PaperOverlayAction::CancelOrder(id)],
                );
                self.trade.report_paper_messages(&failures);
            }
            Command::ClosePosition(key) => {
                let account = self.charts[index]
                    .chart
                    .paper
                    .positions
                    .iter()
                    .find(|(position, _)| position.instrument.key == key)
                    .map(|(position, _)| position.account_id);
                if let Some(account_id) = account {
                    let failures = Self::apply_paper_overlay_actions(
                        host,
                        vec![PaperOverlayAction::ClosePosition {
                            account_id,
                            instrument_key: key,
                        }],
                    );
                    self.trade.report_paper_messages(&failures);
                }
            }
            Command::ReversePosition(key) => {
                let account = self.charts[index]
                    .chart
                    .paper
                    .positions
                    .iter()
                    .find(|(position, _)| position.instrument.key == key)
                    .map(|(position, _)| position.account_id);
                if let Some(account_id) = account {
                    let failures = Self::apply_paper_overlay_actions(
                        host,
                        vec![PaperOverlayAction::ReversePosition {
                            account_id,
                            instrument_key: key,
                        }],
                    );
                    self.trade.report_paper_messages(&failures);
                }
            }
            Command::ProtectPosition(key) => {
                let actions = Self::default_protection(host, &key);
                if !actions.is_empty() {
                    let failures = Self::apply_paper_overlay_actions(host, actions);
                    self.trade.report_paper_messages(&failures);
                }
            }
            Command::ShowPaperPanel => self.trade.open_panel(),
            Command::OpenTradingSettings => actions.push(WorkspaceAction::OpenTradingSettings),
            Command::NoOverlap => {}
        }
        actions
    }

    /// Starts a price alert at the clicked price. The editor opens for the user to review; it
    /// saves nothing by itself.
    fn start_alert(&mut self, context: &ChartContext, _host: &PaperHost) {
        self.start_alert_at(context.chart_id, context.price());
    }

    /// Starts a price alert on `chart_id` at `price`: the click's price, or a horizontal line's.
    /// The editor opens for the user to review; it saves nothing by itself.
    pub(crate) fn start_alert_at(&mut self, chart_id: u64, price: Option<f64>) {
        let Some(price) = price.filter(|price| price.is_finite()) else {
            self.say("There is no price at that point.", true);
            return;
        };
        self.request_alert(chart_id, Some(price), None);
    }

    /// Starts a price alert on `chart_id` that follows a sloped drawing line.
    pub(crate) fn start_alert_on_line(&mut self, chart_id: u64, line: LineTarget) {
        self.request_alert(chart_id, None, Some(line));
    }

    fn request_alert(&mut self, chart_id: u64, price: Option<f64>, line: Option<LineTarget>) {
        let Some(index) = self.chart_index(chart_id) else {
            return;
        };
        let chart = &self.charts[index];
        if !chart.is_market() || !ui::supports_alerts(chart.source) {
            self.say(tr!("Alerts are not available for this chart."), true);
            return;
        }
        if self.replay.is_active() {
            self.say(tr!("Alerts are not available during replay."), true);
            return;
        }
        let last = chart.candles.last().map(|candle| candle.close);
        self.alerts.request(AlertRequest {
            asset: Self::alert_asset(chart),
            price,
            last,
            line,
            timeframe: Some(self.timeframe().label()),
        });
    }

    /// Starts an order in the sheet at a price on the chart, for the user to review. `pending` is the
    /// side and type the price suggests; without it the order starts as a market order.
    /// One-click trading: places the pending order the menu row names at the clicked price with
    /// the ticket's default quantity, without opening the ticket.
    fn place_quick_order(
        &mut self,
        host: &mut PaperHost,
        index: usize,
        order: chart::context::QuickOrder,
        price: f64,
    ) {
        if self.replay_blocks_paper() {
            self.say("Paper orders wait until the replay has started.", true);
            return;
        }
        let chart = &self.charts[index];
        if Self::paper_access(chart) == PaperAccess::Unsupported {
            self.say("Paper trading is not available for this chart.", true);
            return;
        }
        let instrument = Self::paper_instrument(chart);
        let key = Self::order_key(chart);
        let quantity = Some(self.trade.order_size(&key))
            .filter(|size| crate::trading::prefs::valid_size(*size));
        let (Some(quantity), Some(account_id)) = (quantity, host.snapshot().selected_account_id)
        else {
            self.say("Set a default order size in Settings ▸ Trading.", true);
            return;
        };
        let price = crate::model::paper::ticket::rounded_to_tick(price, &instrument);
        let request = crate::model::paper::PaperOrderRequest {
            account_id,
            instrument,
            side: order.side,
            kind: order.kind,
            quantity,
            limit_price: (order.kind == PaperOrderType::Limit).then_some(price),
            stop_price: (order.kind == PaperOrderType::Stop).then_some(price),
            time_in_force: Default::default(),
            take_profit: None,
            stop_loss: None,
        };
        match host.submit(request) {
            Ok(_) => self.trade.remember_order_size(&key, quantity),
            Err(error) => {
                host.clear_error();
                self.trade.report_paper_messages(&[error.to_string()]);
            }
        }
    }

    /// The key a market's last order size is remembered under: its source and symbol.
    pub(in crate::workspace) fn order_key(chart: &Chart) -> String {
        format!(
            "{}:{}",
            chart.source.watchlist_slug().to_lowercase(),
            chart.symbol
        )
    }

    /// The one short confirmation of a quick order while one-click trading is off.
    fn confirm_quick_order(&mut self, ctx: &Context, host: &mut PaperHost) {
        let Some(pending) = self.context.confirm_order else {
            return;
        };
        let Some(index) = self.chart_index(pending.chart_id) else {
            self.context.confirm_order = None;
            return;
        };
        let chart = &self.charts[index];
        let format = chart.chart.appearance().price_format();
        let size = self.trade.order_size(&Self::order_key(chart));
        let side = match pending.order.side {
            PaperOrderSide::Buy => "Buy",
            PaperOrderSide::Sell => "Sell",
        };
        let message = if pending.order.kind == PaperOrderType::Market {
            format!(
                "{side} {} {} at market on paper.",
                crate::trading::prefs::compact_size(size),
                chart.symbol,
            )
        } else {
            format!(
                "{side} {} {} @ {} {} on paper.",
                crate::trading::prefs::compact_size(size),
                chart.symbol,
                format.format(pending.price),
                chart::context::kind_word(pending.order.kind),
            )
        };
        let result = ui::kit::confirm(
            ctx,
            Id::new(("quick-order", self.id)),
            &ui::kit::Confirm {
                icon: ui::icons::Icon::Bolt,
                title: "Place this order?",
                message: &message,
                destructive: side,
            },
        );
        match result {
            Some(ui::kit::ConfirmOutcome::Confirmed) => {
                self.context.confirm_order = None;
                self.place_quick_order(host, index, pending.order, pending.price);
            }
            Some(ui::kit::ConfirmOutcome::Cancelled) => self.context.confirm_order = None,
            None => {}
        }
    }

    fn open_ticket(
        &mut self,
        _host: &mut PaperHost,
        index: usize,
        pending: Option<(PaperOrderSide, PaperOrderType)>,
        price: f64,
    ) {
        if self.trade.is_live_venue() {
            // A broker keeps its own review and confirmation in the ticket.
            use degenview_brokers::model::ticket::TicketKind as Kind;
            let (side, kind) = pending.unwrap_or((PaperOrderSide::Buy, PaperOrderType::Market));
            let request = chart::context::LiveOrderRequest {
                side: match side {
                    PaperOrderSide::Buy => degenview_brokers::Side::Buy,
                    PaperOrderSide::Sell => degenview_brokers::Side::Sell,
                },
                kind: match kind {
                    PaperOrderType::Market => Kind::Market,
                    PaperOrderType::Limit => Kind::Limit,
                    PaperOrderType::Stop | PaperOrderType::StopLimit => Kind::StopLimit,
                },
                price: (kind != PaperOrderType::Market && price.is_finite())
                    .then(|| price.to_string().parse::<degenview_brokers::Decimal>().ok())
                    .flatten(),
            };
            self.open_live_ticket(index, request);
            return;
        }
        if self.replay_blocks_paper() {
            self.say("Paper orders wait until the replay has started.", true);
            return;
        }
        let chart = &self.charts[index];
        if Self::paper_access(chart) == PaperAccess::Unsupported {
            self.say(tr!("Paper trading is not available for this chart."), true);
            return;
        }
        let price = price
            .is_finite()
            .then(|| price.to_string().parse::<degenview_brokers::Decimal>().ok())
            .flatten();
        let side = |side: PaperOrderSide| match side {
            PaperOrderSide::Buy => degenview_brokers::Side::Buy,
            PaperOrderSide::Sell => degenview_brokers::Side::Sell,
        };
        match pending {
            Some((order_side, kind)) => {
                let class = match kind {
                    PaperOrderType::Market => crate::trading::model::OrderClass::Market,
                    PaperOrderType::Limit => crate::trading::model::OrderClass::Limit,
                    PaperOrderType::Stop => crate::trading::model::OrderClass::Stop,
                    PaperOrderType::StopLimit => crate::trading::model::OrderClass::StopLimit,
                };
                self.start_order(side(order_side), Some(class), price);
            }
            None => self.start_order(
                degenview_brokers::Side::Buy,
                Some(crate::trading::model::OrderClass::Market),
                None,
            ),
        }
    }

    // MARK: Clipboard

    /// Copy and Paste from the keyboard: the platform reports them as events, not keys.
    pub(in crate::workspace) fn handle_clipboard(&mut self, ui: &egui::Ui) {
        let ctx = ui.ctx();
        // A selected table cell takes the clipboard keys for itself; the chart's draw this frame
        // handles them.
        let cell_selected = crate::ui::take_table_cell_selected(ctx);
        if self.indicator_picker.is_open()
            || self.sheet_over_charts()
            || !crate::ui::kit::focus::chords_reach(ui)
            || cell_selected
        {
            return;
        }
        let (copy, paste) = ui.input(|input| {
            let mut copy = false;
            let mut paste = None;
            for event in &input.events {
                match event {
                    egui::Event::Copy => copy = true,
                    egui::Event::Paste(text) => paste = Some(text.clone()),
                    _ => {}
                }
            }
            (copy, paste)
        });
        if copy {
            self.copy_selection(ctx);
        }
        if let Some(text) = paste {
            self.paste_text(ctx, &text);
        }
    }

    pub(in crate::workspace) fn copy_selection(&mut self, ctx: &Context) {
        let Some((chart_id, ids)) = self.tools.selection().cloned() else {
            return;
        };
        let Some(chart) = self.charts.iter().find(|chart| chart.id == chart_id) else {
            return;
        };
        let selected = chart
            .drawings
            .iter()
            .filter(|drawing| ids.contains(&drawing.id()));
        let Some(clip) = DrawingClip::copy(&chart.symbol, selected) else {
            return;
        };
        let from = Origin {
            market: chart.drawing_market(),
            tab: self.id,
            chart: chart_id,
        };
        let screen = self.plot_map(chart).map_or_else(Vec::new, |map| {
            clip.anchors().map(|anchor| map.fraction(anchor)).collect()
        });
        let clip = clip.taken_from(from, screen);
        let count = clip.count();
        ctx.copy_text(clip.encode());
        ctx.data_mut(|data| data.insert_temp(clip_id(), clip));
        self.say(
            tr_n!(count, "Copied {count} drawing.", "Copied {count} drawings."),
            false,
        );
    }

    /// A paste from the keyboard: DegenView's own copy goes to the chart the pointer was last
    /// over; anything else on the clipboard is not ours and is ignored.
    fn paste_text(&mut self, ctx: &Context, text: &str) {
        use crate::model::chart::clipboard::ClipError;
        let clip = match DrawingClip::decode(text) {
            Ok(clip) => clip,
            // Not DegenView's own copy: a link to an X post becomes a card;
            // anything else on the clipboard is not ours.
            Err(ClipError::NotDrawings) => {
                if let Ok(link) = crate::model::annotation::link_card::Link::parse(text) {
                    self.place_pasted_link(link);
                }
                return;
            }
            Err(error) => {
                self.say(error.to_string(), true);
                return;
            }
        };
        ctx.data_mut(|data| data.insert_temp(clip_id(), clip.clone()));
        let Some(chart_id) = self
            .context
            .hover
            .as_ref()
            .map(|(chart, _, _)| *chart)
            .filter(|id| self.chart_index(*id).is_some())
            .or_else(|| self.resolved_focused_id())
        else {
            return;
        };
        self.place_clip(&clip, chart_id);
    }

    /// The "+" menu's horizontal line: one line at the captured price, one undo step.
    fn draw_horizontal_line(&mut self, context: &ChartContext, index: usize) {
        let chart = &self.charts[index];
        let (Some(price), true) = (context.price(), chart.is_market()) else {
            return;
        };
        // The line's time is only where its handle sits: the click's, else the last candle's.
        let time_ms = context.time_ms.or_else(|| {
            let cut = self.replay.cut_for(chart, self.shared_timeframe);
            displayed_candles(&chart.candles, cut)
                .last()
                .map(|candle| candle.open_time)
        });
        let Some(time_ms) = time_ms else {
            return;
        };
        let id = chart.next_drawing_id;
        let chart_id = chart.id;
        let Some(drawing) = Drawing::build(
            crate::model::Tool::HorizontalLine,
            id,
            &[crate::model::Anchor { time_ms, price }],
            crate::model::Tool::HorizontalLine.default_style(),
        ) else {
            return;
        };
        self.charts[index].next_drawing_id += 1;
        self.apply_drawing_commands(chart_id, vec![DrawingCommand::Add(drawing)]);
        self.tools.reveal_all();
        self.tools.select(chart_id, vec![id]);
    }

    /// Paste from the menu: the copy waiting in the app clipboard, on the clicked chart.
    fn paste(&mut self, ctx: &Context, context: &ChartContext) {
        let Some(clip) = stored_clip(ctx) else {
            self.say(tr!("There are no copied drawings to paste."), true);
            return;
        };
        self.place_clip(&clip, context.chart_id);
    }

    /// What a chart's plot showed when it was last drawn.
    fn plot_map(&self, chart: &Chart) -> Option<PlotMap> {
        let cut = self.replay.cut_for(chart, self.shared_timeframe);
        chart.chart.plot_map(
            displayed_candles(&chart.candles, cut),
            (&chart.symbol, chart.source),
        )
    }

    /// Adds a copy of `clip` to a chart as one undoable step, placed as TradingView places a
    /// paste, wherever the pointer is: on another chart of the same market at the same times and
    /// prices; on the chart it was copied from, at the same spot on screen and a little higher;
    /// on another market, at the same spot on screen of that chart.
    fn place_clip(&mut self, clip: &DrawingClip, chart_id: u64) {
        let Some(index) = self.chart_index(chart_id) else {
            return;
        };
        let chart = &self.charts[index];
        if !chart.is_market() {
            return;
        }
        let market = chart.drawing_market();
        // A copy that does not say where it is from (an older build's) keeps its anchors.
        let same_market = clip.origin().is_none_or(|from| from.market == market);
        let same_chart = clip
            .origin()
            .is_some_and(|from| (from.tab, from.chart) == (self.id, chart_id));
        let map = (!same_market || same_chart)
            .then(|| self.plot_map(chart))
            .flatten();
        let position = |index: usize, anchor: Anchor| {
            let Some((map, [x, y])) = map.as_ref().zip(clip.screen(index)) else {
                return anchor;
            };
            Anchor {
                time_ms: map.time_at(x),
                price: if same_market {
                    map.lifted(anchor.price, PASTE_LIFT)
                } else {
                    map.price_at(y, PASTE_LIFT)
                },
            }
        };
        let log = chart.scale_mode.is_logarithmic();
        // A pane drawing goes to the instance with the same script key: the one it was drawn in
        // when that is still here, else the first in list order.
        let instances = chart.chart.pine_instances();
        let pane_map = |pane: &PaneRef| {
            instances
                .iter()
                .find(|instance| instance.id == pane.instance && instance.pane_key() == pane.script)
                .or_else(|| {
                    instances
                        .iter()
                        .find(|instance| instance.pane_key() == pane.script)
                })
                .map(|instance| instance.pane_ref())
        };
        let (drawings, skipped) = match clip.placed(log, chart.next_drawing_id, pane_map, position) {
            Ok(placed) => (placed.drawings, placed.skipped),
            Err(error) => {
                self.say(error.to_string(), true);
                return;
            }
        };
        let ids: Vec<u64> = drawings.iter().map(Drawing::id).collect();
        let count = ids.len();
        if count == 0 {
            self.say(
                format!(
                    "Pasted 0 drawings; {skipped} skipped: their indicator is not on this chart."
                ),
                true,
            );
            return;
        }
        let chart = &mut self.charts[index];
        chart.next_drawing_id += count as u64;
        let commands = drawings.into_iter().map(DrawingCommand::Add).collect();
        self.apply_drawing_commands(chart_id, commands);
        // A paste while drawings are hidden would vanish; show them again.
        self.tools.reveal_all();
        self.select_drawings(chart_id, ids);
        let left_out = if skipped > 0 {
            format!("; {skipped} skipped: their indicator is not on this chart")
        } else {
            String::new()
        };
        self.say(
            format!(
                "Pasted {count} drawing{}{left_out}.",
                if count == 1 { "" } else { "s" }
            ),
            false,
        );
    }

    // MARK: Panels

    /// Keeps the open panels honest: each follows its chart, and only that chart builds a feed.
    pub(in crate::workspace) fn sync_context_panels(&mut self) {
        for panel in [
            &mut self.context.table_chart,
            &mut self.context.tree_chart,
            &mut self.context.stats_chart,
        ] {
            if panel.is_some_and(|id| !self.charts.iter().any(|chart| chart.id == id)) {
                *panel = None;
            }
        }
        if self
            .context
            .logs
            .chart
            .is_some_and(|id| !self.charts.iter().any(|chart| chart.id == id))
        {
            self.context.logs.chart = None;
        }
        let table = self.context.table_chart;
        let replaying = self.replay.is_engaged();
        for chart in &mut self.charts {
            chart.chart.set_table_wanted(table == Some(chart.id));
            let mut lines = if chart.is_market() {
                crate::model::alert::line::lines_for(
                    &self.context.alerts,
                    &InstrumentId::new(chart.source, &chart.symbol),
                    self.alerts.fx_rates(),
                )
            } else {
                Vec::new()
            };
            if !lines.is_empty() {
                // A level moved while the replay rewinds the market would be judged against a
                // price that is not the market's.
                for line in &mut lines {
                    line.editable &= !replaying;
                }
                let cut = self.replay.cut_for(chart, self.shared_timeframe);
                let last = displayed_candles(&chart.candles, cut)
                    .last()
                    .map(|candle| candle.close);
                chart
                    .chart
                    .set_alert_market(last, Self::paper_instrument(chart).tick_size);
            }
            let sloped = if chart.is_market() {
                crate::model::alert::line::sloped_lines_for(
                    &self.context.alerts,
                    &InstrumentId::new(chart.source, &chart.symbol),
                    self.alerts.fx_rates(),
                )
            } else {
                Vec::new()
            };
            chart.chart.set_sloped_alerts(sloped);
            chart.chart.set_alert_lines(lines);
        }
    }

    /// Applies the modes picked from the charts' corner menus since the last frame. The chart
    /// picked from is the focused one from then on, as after any click on it.
    fn apply_scale_requests(&mut self) {
        let picks: Vec<(u64, PriceScaleMode)> = self
            .charts
            .iter_mut()
            .filter_map(|chart| Some((chart.id, chart.chart.take_scale_request()?)))
            .collect();
        for (chart_id, mode) in picks {
            self.set_scale_mode(chart_id, mode);
            self.focused = Some(chart_id);
        }
    }

    /// Turns the alert tags dropped on a new level since the last frame into saves, and the bins
    /// clicked into deletes.
    fn apply_alert_moves(&mut self) -> Vec<WorkspaceAction> {
        let mut actions = Vec::new();
        for index in 0..self.charts.len() {
            // A market pane's zoom or share the user settled, and its buttons.
            let chart_id = self.charts[index].id;
            for command in self.charts[index].chart.take_overlay_commands() {
                self.apply_overlay_command(chart_id, command);
            }
            actions.extend(
                self.charts[index]
                    .chart
                    .take_alert_deletes()
                    .into_iter()
                    .map(WorkspaceAction::DeleteAlert),
            );
            for moved in self.charts[index].chart.take_alert_moves() {
                actions.extend(self.move_alert(index, moved));
            }
            actions.extend(self.follow_moved_lines(index));
            let chart_id = self.charts[index].id;
            for command in self.charts[index].chart.take_script_commands() {
                self.edit_script(chart_id, &command);
            }
        }
        actions
    }

    /// The saves that carry a moved or restyled drawing line over to the alerts that follow it
    /// (an alert keeps a copy of the line, so the alert agent can judge it on its own). A drawing
    /// that is gone or no longer a usable line leaves its alert on the last line it had. Only
    /// active and paused alerts follow, and only once the drag has ended: a drag is one save,
    /// not one per frame. Line alerts stay in the market's quote unit, like the drawing, so no
    /// rate is involved.
    fn follow_moved_lines(&mut self, index: usize) -> Vec<WorkspaceAction> {
        if self.replay.is_engaged() || self.charts[index].chart.drawing_gesture_active() {
            return Vec::new();
        }
        let chart = &self.charts[index];
        let market = InstrumentId::new(chart.source, &chart.symbol);
        let last = chart.candles.last().map(|candle| candle.close);
        let mut actions = Vec::new();
        for alert in &self.context.alerts {
            let Some(line) = alert.condition.line().copied() else {
                continue;
            };
            if !matches!(alert.state, AlertState::Active | AlertState::Paused)
                || alert.unit != crate::model::alert::PriceUnit::Quote
            {
                continue;
            }
            let Some(drawing) = line
                .drawing_id
                .filter(|_| alert.asset.instrument == market)
                .and_then(|id| chart.drawings.iter().find(|drawing| drawing.id() == id))
            else {
                continue;
            };
            let Some(current) = drawing.alert_line() else {
                continue;
            };
            if current.same_line(&line)
                || self
                    .context
                    .followed
                    .get(&alert.id)
                    .is_some_and(|followed| followed.same_line(&current))
            {
                continue;
            }
            // Only the geometry follows the drawing; the alert's own choice stays.
            let kept = LineTarget {
                follow_past_end: line.follow_past_end,
                ..current
            };
            let condition = if alert.condition.crosses_above() {
                AlertCondition::CrossesLineAbove { line: kept }
            } else {
                AlertCondition::CrossesLineBelow { line: kept }
            };
            let mut moved = alert.clone();
            moved.condition = condition;
            self.context.followed.insert(alert.id, current);
            actions.push(WorkspaceAction::MoveAlert {
                alert: Box::new(moved),
                baseline: last,
            });
        }
        actions
    }

    /// The save for alert `moved.id` dragged to `moved.price` on chart `index`. The level is the
    /// drop's, in the alert's unit; the side is the one the level is on from the market's
    /// last price, as for "Add alert at this price". State, frequency, note and webhooks stay.
    fn move_alert(&mut self, index: usize, moved: ui::AlertMove) -> Option<WorkspaceAction> {
        if self.replay.is_engaged() {
            self.say(tr!("Alerts are not available during replay."), true);
            return None;
        }
        let chart = &self.charts[index];
        let market = InstrumentId::new(chart.source, &chart.symbol);
        let cut = self.replay.cut_for(chart, self.shared_timeframe);
        let last = displayed_candles(&chart.candles, cut)
            .last()
            .map(|candle| candle.close);
        let alert = self
            .context
            .alerts
            .iter()
            .find(|alert| alert.id == moved.id && alert.asset.instrument == market)?;
        let Some(rate) = alert.unit.rate(&alert.asset, self.alerts.fx_rates()) else {
            self.say(
                tr!("The exchange rate for this alert is not available yet."),
                true,
            );
            return None;
        };
        let above = crate::model::alert::line::above_after_drag(
            alert.condition.crosses_above(),
            moved.price,
            last,
        );
        // The rate leaves float noise (`90.00000000000001`) the alert would show.
        let target: f64 = format!("{:.9e}", moved.price * rate)
            .parse()
            .unwrap_or(moved.price * rate);
        let condition = match alert.condition {
            AlertCondition::CrossesAbove { .. } | AlertCondition::CrossesBelow { .. } => {
                if above {
                    AlertCondition::CrossesAbove { target }
                } else {
                    AlertCondition::CrossesBelow { target }
                }
            }
            // A percentage alert has no level of its own to move.
            _ => return None,
        };
        if condition == alert.condition {
            return None;
        }
        let mut alert = alert.clone();
        alert.condition = condition;
        Some(WorkspaceAction::MoveAlert {
            alert: Box::new(alert),
            baseline: last.map(|last| last * rate),
        })
    }

    pub(in crate::workspace) fn show_table_panel(&mut self, ui: &mut egui::Ui) {
        let Some(chart_id) = self.context.table_chart else {
            return;
        };
        let Some(index) = self.chart_index(chart_id) else {
            return;
        };
        let chart = &self.charts[index];
        let timeframe = chart.timeframe_in(self.shared_timeframe);
        let title = format!("{} {}", chart.symbol, timeframe.label());
        let price = chart.chart.price_format();
        let feed = chart.chart.table_feed();
        let action = table_view::show(ui, &mut self.context.table, &title, feed.as_deref(), price);
        if action == Some(TableAction::Close) {
            self.context.table_chart = None;
        }
    }

    /// The Session statistics panel: the bars the chart draws (its market's own candles, cut at the
    /// replay position, never a constructed type's bars) put to the panel's question.
    pub(in crate::workspace) fn show_stats_panel(&mut self, ui: &mut egui::Ui) {
        let Some(chart_id) = self.context.stats_chart else {
            return;
        };
        let Some(index) = self.chart_index(chart_id) else {
            return;
        };
        let timeframe = self.charts[index].timeframe_in(self.shared_timeframe);
        let title = format!("{} {}", self.charts[index].symbol, timeframe.label());
        let hours = session_stats::MarketHours::for_source(self.charts[index].source);
        let bar_ms = timeframe.nominal_ms();
        // The chart data borrows the workspace, so the panel's state is lent out for the frame.
        let mut state = std::mem::take(&mut self.context.stats);
        let action = {
            let data = self.chart_data(chart_id);
            let input = data.as_ref().map(|data| session_stats_view::Input {
                chart_id,
                bars: data.candles,
                bar_ms,
                hours,
                replay: data.replay_ms.is_some(),
            });
            session_stats_view::show(ui, &mut state, &title, input)
        };
        self.context.stats = state;
        if action == Some(session_stats_view::Action::Close) {
            self.context.stats_chart = None;
        }
    }

    pub(in crate::workspace) fn show_tree_panel(&mut self, ui: &mut egui::Ui) {
        let Some(chart_id) = self.context.tree_chart else {
            return;
        };
        let Some(index) = self.chart_index(chart_id) else {
            return;
        };
        if self.context.tree.managing {
            self.context.tree.layout = self.layout_symbols();
            self.context.tree.now = crate::model::drawings::unix_now();
        }
        let chart = &self.charts[index];
        let title = format!("{} · {}", chart.symbol, chart.source.display_name());
        let rows = chart::object_tree::rows(
            &chart::object_tree::Inputs {
                title: &chart.symbol,
                source: chart.source.display_name(),
                indicators: &chart.indicators,
                scripts: chart.chart.pine_instances(),
                overlays: &chart.overlays,
                drawings: &chart.drawings,
            },
            &self.context.tree.filter,
        );
        let folders = folders::folders(&chart.drawings);
        let selected = self.tools.selected_on(chart_id);
        let actions = tree_view::show(
            ui,
            &mut self.context.tree,
            &title,
            &rows,
            &folders,
            &selected,
        );
        for action in actions {
            self.apply_tree_action(chart_id, action);
        }
    }

    /// The drawings of every chart of the layout, symbol by symbol.
    fn layout_symbols(&self) -> Vec<layout::Symbol> {
        let markets: Vec<String> = self.charts.iter().map(Chart::drawing_market).collect();
        let sources: Vec<_> = self
            .charts
            .iter()
            .zip(&markets)
            .map(|(chart, market)| layout::ChartDrawings {
                chart: chart.id,
                market,
                label: &chart.symbol,
                detail: chart.source.display_name(),
                shown: &chart.drawings,
                parked: &chart.parked_drawings,
            })
            .collect();
        layout::list(&sources)
    }

    /// "Manage layout drawings" removed these: drawings on screen go as one undoable step per
    /// chart, those of symbols no chart shows are dropped for good.
    fn remove_layout_drawings(&mut self, removal: &layout::Removal) {
        for cut in layout::plan(&self.layout_symbols(), removal) {
            if cut.on_screen {
                let commands = cut
                    .ids
                    .iter()
                    .map(|id| DrawingCommand::Remove(*id))
                    .collect();
                self.apply_drawing_commands(cut.chart, commands);
                for id in cut.ids {
                    self.tools.deselect(id);
                }
            } else if let Some(chart) = self.charts.iter_mut().find(|chart| chart.id == cut.chart) {
                layout::remove_parked(&mut chart.parked_drawings, &cut.market, &cut.ids);
                self.layout.drawings_edited();
            }
        }
    }

    /// What the user did in the Object Tree, through the paths the chart's own controls use.
    fn apply_tree_action(&mut self, chart_id: u64, action: TreeAction) {
        let Some(index) = self.chart_index(chart_id) else {
            return;
        };
        let drawing = |workspace: &Self, id: u64| {
            workspace.charts[index]
                .drawings
                .iter()
                .find(|candidate| candidate.stored_id() == id)
                .cloned()
        };
        match action {
            TreeAction::Close => self.context.tree_chart = None,
            TreeAction::Select(TreeKey::Drawing(id)) => {
                self.select_drawings(chart_id, vec![id]);
                self.focus_chart(chart_id);
            }
            TreeAction::Select(_) => self.focus_chart(chart_id),
            TreeAction::Settings(TreeKey::Drawing(id)) => {
                self.open_drawing_properties(chart_id, id);
            }
            TreeAction::Settings(TreeKey::Indicator(key)) => {
                self.settings_state = ChartSettingsState::default();
                self.settings_state.tab = match key {
                    IndicatorKey::BuiltIn(_) => chart_settings::Tab::Indicators,
                    IndicatorKey::Script(_) => chart_settings::Tab::Scripts,
                };
                self.settings_chart = Some(chart_id);
            }
            TreeAction::Settings(TreeKey::Overlay(_)) => {
                // The Compare page, as from the legend's pill.
                self.settings_state = ChartSettingsState::default();
                self.settings_state.tab = chart_settings::Tab::Overlays;
                self.settings_chart = Some(chart_id);
            }
            TreeAction::Settings(_) => {}
            TreeAction::ToggleShown(TreeKey::Drawing(id)) => {
                // A row in the selection acts for every selected drawing: all go to the state
                // this one is not in.
                if let Some(hide) = drawing(self, id).map(|d| !d.hidden()) {
                    let targets = self.tree_targets(chart_id, id);
                    let commands = self.charts[index]
                        .drawings
                        .iter()
                        .filter(|d| targets.contains(&d.stored_id()) && d.hidden() != hide)
                        .map(|d| {
                            let mut changed = d.clone();
                            changed.set_hidden(hide);
                            DrawingCommand::Replace {
                                id: d.id(),
                                drawing: changed,
                            }
                        })
                        .collect();
                    self.apply_drawing_commands(chart_id, commands);
                }
            }
            TreeAction::ToggleShown(TreeKey::Indicator(IndicatorKey::BuiltIn(indicator))) => {
                indicator.toggle_visible(&mut self.charts[index].indicators);
            }
            TreeAction::ToggleShown(TreeKey::Indicator(IndicatorKey::Script(id))) => {
                self.toggle_script(chart_id, id);
            }
            TreeAction::ToggleShown(TreeKey::Overlay(id)) => {
                // One undo step, from `apply_overlay_command` itself.
                if let Some(visible) = self.charts[index].overlays.get(id).map(|o| o.visible) {
                    self.apply_overlay_command(chart_id, OverlayCommand::SetVisible(id, !visible));
                }
            }
            TreeAction::ToggleShown(TreeKey::Folder(folder)) => {
                // Anything showing is hidden; a folder with nothing showing is shown.
                let drawings = &self.charts[index].drawings;
                let showing = drawings.iter().any(|d| {
                    !d.hidden() && d.label().folder.as_ref().is_some_and(|f| f.id == folder)
                });
                let commands = folders::set_hidden(drawings, folder, showing);
                self.apply_drawing_commands(chart_id, commands);
            }
            TreeAction::ToggleShown(_) => {}
            TreeAction::ToggleLocked(id) => {
                if let Some(lock) = drawing(self, id).map(|d| !d.locked()) {
                    let targets = self.tree_targets(chart_id, id);
                    let commands = self.charts[index]
                        .drawings
                        .iter()
                        .filter(|d| targets.contains(&d.stored_id()) && d.locked() != lock)
                        .map(|d| {
                            let mut changed = d.clone();
                            changed.set_locked(lock);
                            DrawingCommand::Replace {
                                id: d.id(),
                                drawing: changed,
                            }
                        })
                        .collect();
                    self.apply_drawing_commands(chart_id, commands);
                }
            }
            TreeAction::Delete(TreeKey::Drawing(id)) => {
                // Every selected drawing goes in one step; a locked one stays.
                let targets = self.tree_targets(chart_id, id);
                let gone: Vec<u64> = self.charts[index]
                    .drawings
                    .iter()
                    .filter(|d| targets.contains(&d.stored_id()) && !d.locked())
                    .map(Drawing::stored_id)
                    .collect();
                let commands = gone.iter().map(|id| DrawingCommand::Remove(*id)).collect();
                self.apply_drawing_commands(chart_id, commands);
                for id in gone {
                    self.tools.deselect(id);
                }
            }
            TreeAction::Delete(TreeKey::Indicator(IndicatorKey::BuiltIn(indicator))) => {
                self.remember_built_ins(chart_id);
                indicator.set_applied(&mut self.charts[index].indicators, false);
            }
            TreeAction::Delete(TreeKey::Indicator(IndicatorKey::Script(id))) => {
                self.remove_pine_instance_from(chart_id, id);
            }
            TreeAction::Delete(TreeKey::Overlay(id)) => {
                self.apply_overlay_command(chart_id, OverlayCommand::Remove(id));
            }
            TreeAction::Delete(TreeKey::Folder(folder)) => {
                let commands = folders::delete(&self.charts[index].drawings, folder);
                let gone: Vec<u64> = commands
                    .iter()
                    .filter_map(|command| match command {
                        DrawingCommand::Remove(id) => Some(*id),
                        _ => None,
                    })
                    .collect();
                self.apply_drawing_commands(chart_id, commands);
                for id in gone {
                    self.tools.deselect(id);
                }
            }
            TreeAction::Delete(_) => {}
            TreeAction::ToggleFolderLocked(folder) => {
                // A folder that is not entirely locked is locked whole; a locked one is unlocked.
                let drawings = &self.charts[index].drawings;
                let locked = folders::members(drawings, folder)
                    .into_iter()
                    .all(|id| drawings.iter().any(|d| d.id() == id && d.locked()));
                let commands = folders::set_locked(drawings, folder, !locked);
                self.apply_drawing_commands(chart_id, commands);
            }
            TreeAction::Rename(key, text) => {
                let drawings = &self.charts[index].drawings;
                let commands = match key {
                    TreeKey::Drawing(id) => folders::rename_drawing(drawings, id, &text),
                    TreeKey::Folder(folder) => folders::rename_folder(drawings, folder, &text),
                    _ => Vec::new(),
                };
                self.apply_drawing_commands(chart_id, commands);
            }
            TreeAction::MoveToFolder(id, to) => {
                let commands = folders::move_to_folder(&self.charts[index].drawings, id, to);
                self.apply_drawing_commands(chart_id, commands);
            }
            TreeAction::NewFolder(id) => {
                // The folder starts with a default name, ready to be typed over.
                if let Some((folder, commands)) =
                    folders::new_folder(&self.charts[index].drawings, id)
                {
                    self.apply_drawing_commands(chart_id, commands);
                    self.context.tree.renaming =
                        Some(Rename::new(TreeKey::Folder(folder.id), &folder.name));
                }
            }
            TreeAction::Ungroup(folder) => {
                let commands = folders::ungroup(&self.charts[index].drawings, folder);
                self.apply_drawing_commands(chart_id, commands);
            }
            TreeAction::SelectMany(ids) => {
                if ids.is_empty() {
                    self.tools.clear_selection();
                } else {
                    self.tools.select(chart_id, ids);
                }
                self.focus_chart(chart_id);
            }
            TreeAction::Move(moving, place) => {
                let commands = arrange::commands(&self.charts[index].drawings, &moving, &place);
                self.apply_drawing_commands(chart_id, commands);
            }
            TreeAction::Remove(removal) => self.remove_layout_drawings(&removal),
            TreeAction::Group(ids) => {
                // One new folder, ready to be named, with every listed drawing in it.
                if let Some((folder, commands)) = folders::group(&self.charts[index].drawings, &ids)
                {
                    self.apply_drawing_commands(chart_id, commands);
                    self.context.tree.renaming =
                        Some(Rename::new(TreeKey::Folder(folder.id), &folder.name));
                }
            }
            TreeAction::Reorder(id, step) => {
                self.apply_drawing_commands(chart_id, vec![DrawingCommand::Reorder { id, step }]);
            }
            TreeAction::Drop {
                key: TreeKey::Drawing(id),
                over: TreeKey::Drawing(over),
            } => {
                // By the neighbour's place in the stored list, not a count of rows: what the tree
                // does not list (a ruler) may sit between them.
                let place = |id: u64| {
                    self.charts[index]
                        .drawings
                        .iter()
                        .position(|candidate| candidate.stored_id() == id)
                };
                if let Some((from, to)) = place(id).zip(place(over)) {
                    let step = i32::try_from(to as i64 - from as i64).unwrap_or(0);
                    self.apply_drawing_commands(
                        chart_id,
                        vec![DrawingCommand::Reorder { id, step }],
                    );
                }
            }
            TreeAction::Drop {
                key: TreeKey::Overlay(id),
                over: TreeKey::Overlay(over),
            } => {
                if let Some(to) = self.charts[index].overlays.position(over) {
                    self.apply_overlay_command(chart_id, OverlayCommand::Move(id, Move::To(to)));
                }
            }
            TreeAction::Drop {
                key: TreeKey::Indicator(IndicatorKey::Script(id)),
                over: TreeKey::Indicator(IndicatorKey::Script(over)),
            } => {
                let scripts = self.charts[index].chart.pine_instances();
                let place = |id: u64| scripts.iter().position(|script| script.id == id);
                if let Some(to) = place(over) {
                    self.edit_script(chart_id, &ScriptCommand::MoveTo(id, to));
                }
            }
            TreeAction::Drop { .. } => {}
        }
    }

    /// The drawings a row's button or menu acts on: the whole selection when the row is part of
    /// it, else the row alone.
    fn tree_targets(&self, chart_id: u64, id: u64) -> Vec<u64> {
        let selected = self.tools.selected_on(chart_id);
        if selected.contains(&id) {
            selected
        } else {
            vec![id]
        }
    }

    // MARK: Removing indicators

    /// Puts the chart's built-in indicators on the undo stack before they change.
    pub(in crate::workspace) fn remember_built_ins(&mut self, chart_id: u64) {
        let Some(chart) = self.charts.iter().find(|chart| chart.id == chart_id) else {
            return;
        };
        self.history.record(chart_id, Snapshot::built_ins_of(chart));
    }

    /// Removes the chart's built-in indicators, scripts and compared markets as one undo step.
    fn remove_all_indicators(&mut self, chart_id: u64) {
        self.script_setups.forget_chart(chart_id);
        self.forget_pending_pick(chart_id);
        let Some(chart) = self.charts.iter_mut().find(|chart| chart.id == chart_id) else {
            return;
        };
        let mut parts = vec![Snapshot::built_ins_of(chart), Snapshot::scripts_of(chart)];
        // The drawings in the scripts' panes go with them, in the same step.
        let panes: Vec<_> = chart
            .chart
            .pine_instances()
            .iter()
            .map(|instance| instance.pane_ref())
            .collect();
        let removed = chart.take_panes_drawings(&panes);
        let gone: Vec<u64> = removed
            .iter()
            .map(|(_, _, drawing)| drawing.stored_id())
            .collect();
        if !removed.is_empty() {
            parts.push(Snapshot::PaneDrawings {
                removed,
                put_back: true,
            });
        }
        // With no compared markets left the axis goes back to Regular, and undo puts it back.
        let reverts = reverts_to_regular(chart.scale_mode);
        if !chart.overlays.is_empty() {
            parts.push(Snapshot::Overlays {
                list: chart.overlays.clone(),
                scale_mode: reverts.then_some(chart.scale_mode),
            });
        }
        let before = Snapshot::All(parts);
        self.history.record(chart_id, before);
        if !gone.is_empty() {
            for id in gone {
                self.tools.deselect(id);
            }
            self.layout.drawings_edited();
        }
        if let Some(chart) = self.charts.iter_mut().find(|chart| chart.id == chart_id) {
            for indicator in BuiltIn::ALL {
                indicator.set_applied(&mut chart.indicators, false);
            }
            chart.chart.set_pine_instances(Vec::new());
            if !chart.overlays.is_empty() && reverts {
                chart.scale_mode = PriceScaleMode::Regular;
            }
            chart.overlays = crate::model::overlay::OverlayList::new();
        }
    }

    /// The confirmation behind "Remove N indicators". The scripts' saved source and their alert
    /// subscriptions are left alone: only the chart's instances go, and Undo brings them back.
    fn confirm_indicators_removal(&mut self, ctx: &Context) {
        let Some(chart_id) = self.context.confirm_remove_indicators else {
            return;
        };
        let Some(chart) = self.charts.iter().find(|chart| chart.id == chart_id) else {
            self.context.confirm_remove_indicators = None;
            return;
        };
        let applied = BuiltIn::ALL
            .iter()
            .filter(|indicator| indicator.applied(&chart.indicators))
            .count();
        let scripts = chart.chart.pine_instances().len();
        let compared = chart.overlays.len();
        let count = applied + scripts + compared;
        if count == 0 {
            self.context.confirm_remove_indicators = None;
            return;
        }
        let message = match compared {
            0 => tr_n!(
                count,
                "{count} indicator will be removed from this chart. Saved scripts are kept, and you can undo it.",
                "{count} indicators will be removed from this chart. Saved scripts are kept, and you can undo it."
            ),
            1 => tr_n!(
                count,
                "{count} indicator, the compared symbol included, will be removed from this chart. Saved scripts are kept, and you can undo it.",
                "{count} indicators, the compared symbol included, will be removed from this chart. Saved scripts are kept, and you can undo it."
            ),
            n => tr_n!(
                count,
                "{count} indicator, the {compared} compared symbols included, will be removed from this chart. Saved scripts are kept, and you can undo it.",
                "{count} indicators, the {compared} compared symbols included, will be removed from this chart. Saved scripts are kept, and you can undo it.",
                compared = n
            ),
        };
        let result = ui::kit::confirm(
            ctx,
            Id::new(("remove-indicators", self.id)),
            &ui::kit::Confirm {
                icon: ui::icons::Icon::Trash,
                title: tr!("Remove all indicators?"),
                message: &message,
                destructive: tr!("Remove All"),
            },
        );
        match result {
            Some(ui::kit::ConfirmOutcome::Confirmed) => {
                self.context.confirm_remove_indicators = None;
                self.remove_all_indicators(chart_id);
            }
            Some(ui::kit::ConfirmOutcome::Cancelled) => {
                self.context.confirm_remove_indicators = None;
            }
            None => {}
        }
    }
}

/// `current` with `id` toggled in or out.
fn toggled(current: Option<u64>, id: u64) -> Option<u64> {
    if current == Some(id) { None } else { Some(id) }
}

#[cfg(test)]
mod tests;
