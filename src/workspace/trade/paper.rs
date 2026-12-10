//! Paper trading on charts: quotes handed to the paper host, portfolio cards and chart orders.

use crate::host::paper::PaperHost;
use crate::model::paper::ticket::rounded_to_tick;
use crate::model::paper::{PaperCurrency, PaperInstrument, PaperOrderRole, PaperQuote};
use crate::model::watchlist::quote::{Freshness, WatchlistQuote, evaluate_freshness};
use crate::ui::paper::chart_trading::PaperOverlayAction;
use crate::workspace::ChartWorkspace;
use crate::workspace::chart::{Chart, REFRESH_INTERVAL};
use degenview_market_core::{DataSource, InstrumentId};
use std::time::{Duration, Instant};

const PAPER_QUOTE_FLUSH_INTERVAL: Duration = Duration::from_millis(500);

impl ChartWorkspace {
    /// Hands each market chart's latest price to the paper host. Runs whether or not the Paper
    /// Trading panel is open, so a working order keeps filling while any chart for its instrument
    /// is on screen. With the panel closed only instruments the host holds an order or a position
    /// on are sent. Nothing runs while the app is quit, asleep or showing no such chart.
    pub(in crate::workspace) fn sync_paper_quotes(&mut self, host: &mut PaperHost) {
        let now = Instant::now();
        let wall_clock = crate::clock::now_ms();
        let shared_timeframe = self.shared_timeframe;
        let mut snapshot_demand = Vec::new();
        for chart in &mut self.charts {
            if !chart.is_market() || !Self::supports_paper_trading(chart.source) {
                continue;
            }
            let timeframe = chart.timeframe_in(shared_timeframe);
            let instrument = Self::paper_instrument(chart);
            if !self.trade.panel_visible && !host.tracks(&instrument.key) {
                continue;
            }
            // Bars that may be minutes old cannot price an order: those charts are priced from
            // the market's real-time snapshot instead.
            let quote = if chart.source.bars_are_real_time(&chart.symbol, timeframe) {
                chart.candles.last().and_then(|candle| {
                    paper_quote(
                        instrument.key,
                        (&chart.symbol, chart.source),
                        candle.close,
                        chart.last_data_ms,
                        wall_clock,
                    )
                })
            } else {
                let market = InstrumentId::new(chart.source, chart.symbol.as_str());
                let snapshot = self.quote_book.get(&market);
                snapshot_demand.push(market);
                snapshot_quote(instrument.key, chart.source, snapshot.as_ref(), wall_clock)
            };
            let Some(quote) = quote else {
                continue;
            };
            let Some(last) = quote.last else {
                continue;
            };
            let should_send = chart.last_paper_quote.is_none_or(|(price, sent_at)| {
                let elapsed = sent_at.elapsed();
                (price != last && elapsed >= PAPER_QUOTE_FLUSH_INTERVAL)
                    || elapsed >= REFRESH_INTERVAL
            });
            if !should_send {
                continue;
            }
            let _ = host.process_quote(quote);
            chart.last_paper_quote = Some((last, now));
        }
        // Renewed every frame, so it lapses with the workspace (a background tab stops asking).
        self.quote_coordinator.set_sidebar_demand(
            paper_quote_owner(self.id),
            snapshot_demand,
            true,
        );
    }

    pub(in crate::workspace) fn configure_paper_cards(&mut self, host: &PaperHost) {
        let account_id = host.snapshot().selected_account_id;
        let account = account_id.and_then(|id| {
            host.snapshot()
                .accounts
                .iter()
                .find(|account| account.id == id)
        });
        // Not tied to the panel: positions, orders and brackets stay on the charts with it closed.
        let enabled = !self.trade.venue.is_live()
            && self.trade.paper_panel.show_trading_on_charts()
            && account.is_some();
        let currency = account.map_or(PaperCurrency::Usd, |account| account.base_currency);
        let prefs = self.trade.chart_prefs();
        for chart in &mut self.charts {
            chart.chart.paper.prefs = prefs;
            chart.chart.live.prefs = prefs;
            let key = Self::paper_instrument(chart).key;
            let chart_enabled =
                enabled && chart.is_market() && Self::supports_paper_trading(chart.source);
            chart.chart.paper.trading_enabled = chart_enabled;
            chart.chart.paper.order_size =
                crate::trading::prefs::compact_size(self.trade.order_size(&Self::order_key(chart)));
            chart.chart.paper.show_markers = chart_enabled && !self.trade.lines_hidden;
            chart.chart.paper.currency = currency;
            chart.chart.paper.positions = host
                .snapshot()
                .positions
                .iter()
                .filter(|position| {
                    account.is_some_and(|account| account.settings.show_positions_on_chart)
                        && Some(position.account_id) == account_id
                        && position.instrument.key == key
                })
                .map(|position| (position.clone(), host.unrealized_pnl(position)))
                .collect();
            chart.chart.paper.orders = host
                .snapshot()
                .orders
                .iter()
                .filter(|order| {
                    account.is_some_and(|account| account.settings.show_orders_on_chart)
                        && Some(order.account_id) == account_id
                        && order.instrument.key == key
                        && order.status.is_working()
                })
                .cloned()
                .collect();
        }
    }

    pub(in crate::workspace) fn paper_instrument(chart: &Chart) -> PaperInstrument {
        PaperInstrument::chart(
            &chart.symbol,
            chart.source.display_symbol(&chart.symbol),
            chart.source,
        )
    }

    pub(in crate::workspace) fn supports_paper_trading(source: DataSource) -> bool {
        source.supports_paper_trading()
    }

    /// The take profit and stop loss a position (the key) lacks, 1% from its entry on the profit
    /// and the loss side. A price the market has already passed is refused by the engine and
    /// reported like any other failure.
    pub(in crate::workspace) fn default_protection(
        host: &PaperHost,
        key: &str,
    ) -> Vec<PaperOverlayAction> {
        let snapshot = host.snapshot();
        let Some(position) = snapshot
            .positions
            .iter()
            .find(|position| Some(position.account_id) == snapshot.selected_account_id)
            .filter(|position| position.instrument.key == key)
            .or_else(|| {
                snapshot
                    .positions
                    .iter()
                    .find(|position| position.instrument.key == key)
            })
        else {
            return Vec::new();
        };
        let long = position.signed_quantity > 0.0;
        [PaperOrderRole::TakeProfit, PaperOrderRole::StopLoss]
            .into_iter()
            .filter(|role| {
                !snapshot.orders.iter().any(|order| {
                    order.role == *role
                        && order.account_id == position.account_id
                        && order.instrument.key == key
                        && order.status.is_working()
                })
            })
            .map(|role| {
                let up = (role == PaperOrderRole::TakeProfit) == long;
                let factor = if up { 1.01 } else { 0.99 };
                PaperOverlayAction::Protect {
                    account_id: position.account_id,
                    instrument_key: key.to_owned(),
                    role,
                    price: rounded_to_tick(
                        position.average_entry_price * factor,
                        &position.instrument,
                    ),
                }
            })
            .collect()
    }

    /// Runs what the chart overlay asked for and returns why any of it failed, for the panel to
    /// show: the host keeps only its last error, which a following success would clear.
    pub(in crate::workspace) fn apply_paper_overlay_actions(
        host: &mut PaperHost,
        actions: Vec<PaperOverlayAction>,
    ) -> Vec<String> {
        let mut failures = Vec::new();
        for action in actions {
            let result = match action {
                PaperOverlayAction::ClosePosition {
                    account_id,
                    instrument_key,
                } => host.close_position(account_id, &instrument_key).map(drop),
                PaperOverlayAction::ReversePosition {
                    account_id,
                    instrument_key,
                } => host.reverse_position(account_id, &instrument_key).map(drop),
                PaperOverlayAction::ModifyOrder { order_id, price } => {
                    host.move_order(order_id, price)
                }
                PaperOverlayAction::CancelOrder(id) => host.cancel(id),
                PaperOverlayAction::Protect {
                    account_id,
                    instrument_key,
                    role,
                    price,
                } => host
                    .protect_position(account_id, &instrument_key, role, price)
                    .map(drop),
            };
            if let Err(error) = result {
                failures.push(error.to_string());
            }
        }
        if !failures.is_empty() {
            host.clear_error();
        }
        failures
    }
}

/// The quote a chart's last price is worth to the paper engine, or `None` when it must not be
/// traded on. The timestamp is when the price arrived, not when it is read; a price older than
/// its source's window is withheld, and a stock outside US hours is sent as closed so no order
/// fills at yesterday's close.
/// The quote-demand owner of workspace `workspace_id`'s paper pricing: clear of the sidebar's (the
/// tab id), the alert sheet's (`1 << 62`) and the symbol picker's (`1 << 61`).
pub(in crate::workspace) fn paper_quote_owner(workspace_id: u64) -> u64 {
    (1 << 60) + workspace_id
}

/// A paper quote from a real-time snapshot of the market (the watchlist quote book), for charts
/// whose own bars may be late. Withheld unless the snapshot is current; the book ages an
/// unrefreshed one into `Stale` itself. Where a price is only as new as its tick
/// ([`DataSource::prices_age_from_their_tick`]) it is stamped with the tick's time, so the engine's
/// age limit sees how old it is.
fn snapshot_quote(
    instrument_key: String,
    source: DataSource,
    snapshot: Option<&WatchlistQuote>,
    now_ms: i64,
) -> Option<PaperQuote> {
    let snapshot = snapshot?;
    let last = snapshot
        .last
        .filter(|price| price.is_finite() && *price > 0.0)?;
    let is_market_open = match snapshot.freshness {
        Freshness::Live => true,
        Freshness::MarketClosed => false,
        _ => return None,
    };
    let timestamp = snapshot
        .timestamp_ms
        .filter(|_| source.prices_age_from_their_tick())
        .map_or(now_ms, |tick_ms| tick_ms.min(now_ms));
    Some(PaperQuote {
        instrument_key,
        bid: None,
        ask: None,
        last: Some(last),
        timestamp,
        is_market_open,
    })
}

fn paper_quote(
    instrument_key: String,
    (symbol, source): (&str, DataSource),
    last: f64,
    data_ms: Option<i64>,
    now_ms: i64,
) -> Option<PaperQuote> {
    if !last.is_finite() || last <= 0.0 {
        return None;
    }
    let received_at = data_ms?;
    let is_market_open = match evaluate_freshness((symbol, source), received_at, now_ms) {
        Freshness::Live => true,
        Freshness::MarketClosed => false,
        _ => return None,
    };
    Some(PaperQuote {
        instrument_key,
        bid: None,
        ask: None,
        last: Some(last),
        timestamp: received_at,
        is_market_open,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::chart::displayed_candles;
    use crate::workspace::test_support::{candle, empty_workspace};
    use degenview_market_core::Timeframe;
    use degenview_market_core::lock::lock;
    use eframe::egui;
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    #[test]
    fn coinmarketcap_index_cards_and_crypto_market_caps_are_not_paper_markets() {
        assert!(!ChartWorkspace::supports_paper_trading(
            DataSource::CoinMarketCap
        ));
        assert!(!ChartWorkspace::supports_paper_trading(
            DataSource::BinanceUsdm
        ));
        assert!(!ChartWorkspace::supports_paper_trading(
            DataSource::CryptoCap
        ));
        assert!(!ChartWorkspace::supports_paper_trading(DataSource::Formula));
        assert!(ChartWorkspace::supports_paper_trading(DataSource::Binance));
        assert!(ChartWorkspace::supports_paper_trading(DataSource::Alpaca));
        assert!(ChartWorkspace::supports_paper_trading(
            DataSource::Polymarket
        ));
    }

    #[test]
    fn quote_carries_the_arrival_time_not_the_read_time() {
        let quote = paper_quote(
            "binance:BTCUSDT".into(),
            ("BTCUSDT", DataSource::Binance),
            10.0,
            Some(9_000),
            10_000,
        )
        .expect("fresh price");
        assert_eq!(quote.timestamp, 9_000);
        assert!(quote.is_market_open);
    }

    #[test]
    fn a_price_older_than_its_window_is_withheld() {
        // Binance allows 45 s.
        assert!(
            paper_quote(
                "binance:BTCUSDT".into(),
                ("BTCUSDT", DataSource::Binance),
                10.0,
                Some(0),
                46_000
            )
            .is_none()
        );
        assert!(
            paper_quote(
                "binance:BTCUSDT".into(),
                ("BTCUSDT", DataSource::Binance),
                10.0,
                None,
                1_000
            )
            .is_none()
        );
    }

    #[test]
    fn a_stock_outside_us_hours_is_sent_as_closed() {
        // 2026-11-01 is a Sunday.
        let sunday = 1_793_491_200_000_i64;
        let quote = paper_quote(
            "alpaca:AAPL".into(),
            ("AAPL", DataSource::Alpaca),
            200.0,
            Some(sunday),
            sunday + 1_000,
        )
        .expect("quote");
        assert!(!quote.is_market_open);
        // The same instant on a 24/7 venue is open.
        let crypto = paper_quote(
            "binance:BTCUSDT".into(),
            ("BTCUSDT", DataSource::Binance),
            1.0,
            Some(sunday),
            sunday + 1_000,
        )
        .expect("quote");
        assert!(crypto.is_market_open);
    }

    #[test]
    fn a_snapshot_of_an_old_tick_is_stamped_with_the_ticks_time() {
        let tick = WatchlistQuote {
            timestamp_ms: Some(1_000),
            ..snapshot(Some(50.95), Freshness::Live)
        };
        let stamp = |source| {
            snapshot_quote("x".into(), source, Some(&tick), 100_000)
                .expect("quote")
                .timestamp
        };
        assert_eq!(stamp(DataSource::Biquote), 1_000);
        assert_eq!(stamp(DataSource::Tiingo), 1_000);
        // Alpaca's time is its last trade's, which says nothing against the price still standing.
        assert_eq!(stamp(DataSource::Alpaca), 100_000);
    }

    fn snapshot(last: Option<f64>, freshness: Freshness) -> WatchlistQuote {
        WatchlistQuote {
            last,
            freshness,
            ..WatchlistQuote::default()
        }
    }

    #[test]
    fn a_current_snapshot_prices_a_late_chart_stamped_with_the_read_time() {
        let live = snapshot(Some(200.0), Freshness::Live);
        let quote = snapshot_quote("alpaca:AAPL".into(), DataSource::Alpaca, Some(&live), 5_000)
            .expect("quote");
        assert_eq!(quote.last, Some(200.0));
        assert_eq!(quote.timestamp, 5_000);
        assert!(quote.is_market_open);
        let closed = snapshot(Some(200.0), Freshness::MarketClosed);
        let quote = snapshot_quote(
            "alpaca:AAPL".into(),
            DataSource::Alpaca,
            Some(&closed),
            5_000,
        )
        .expect("quote");
        assert!(!quote.is_market_open);
    }

    #[test]
    fn a_snapshot_that_is_stale_missing_or_unpriced_is_withheld() {
        for quote in [
            Some(snapshot(Some(200.0), Freshness::Stale)),
            Some(snapshot(Some(200.0), Freshness::Unavailable)),
            Some(snapshot(None, Freshness::Live)),
            Some(snapshot(Some(0.0), Freshness::Live)),
            Some(snapshot(Some(f64::NAN), Freshness::Live)),
            None,
        ] {
            assert!(
                snapshot_quote(
                    "alpaca:AAPL".into(),
                    DataSource::Alpaca,
                    quote.as_ref(),
                    5_000
                )
                .is_none()
            );
        }
    }

    /// What the paper host holds for the instrument after the workspace synced its charts.
    fn synced_last(workspace: &mut ChartWorkspace, symbol: &str) -> Option<f64> {
        let mut host = PaperHost::load(workspace.store.clone());
        workspace.trade.panel_visible = true;
        workspace.sync_paper_quotes(&mut host);
        let key = PaperInstrument::chart(symbol, symbol, DataSource::Alpaca).key;
        host.snapshot()
            .quotes
            .get(&key)
            .and_then(|quote| quote.last)
    }

    fn workspace_with_alpaca_chart(timeframe: Timeframe, close: f64) -> ChartWorkspace {
        let mut workspace = empty_workspace(7);
        workspace.shared_timeframe = timeframe;
        let ctx = egui::Context::default();
        workspace.add_chart_for(&InstrumentId::new(DataSource::Alpaca, "AAPL"), &ctx);
        let chart = workspace.charts.last_mut().expect("chart");
        chart.candles = vec![candle(1_000, close)];
        chart.last_data_ms = Some(crate::clock::now_ms());
        workspace
    }

    #[test]
    fn chart_cards_draw_positions_with_the_panel_closed_unless_hidden() {
        let mut workspace = workspace_with_alpaca_chart(Timeframe::HOUR_1, 10.0);
        let host = PaperHost::load(workspace.store.clone());
        assert!(!workspace.trade.panel_visible);
        workspace.configure_paper_cards(&host);
        let has_account = host.snapshot().selected_account_id.is_some();
        let card = &workspace.charts[0].chart.paper;
        assert_eq!(card.show_markers, has_account);
        assert_eq!(card.trading_enabled, has_account);
        workspace.trade.toggle_lines_hidden();
        workspace.configure_paper_cards(&host);
        let card = &workspace.charts[0].chart.paper;
        assert!(!card.show_markers);
        assert_eq!(card.trading_enabled, has_account);
        workspace.trade.toggle_lines_hidden();
        workspace.configure_paper_cards(&host);
        assert_eq!(workspace.charts[0].chart.paper.show_markers, has_account);
    }

    #[test]
    fn an_untracked_market_is_not_priced_with_the_panel_closed() {
        let mut workspace = workspace_with_alpaca_chart(Timeframe::HOUR_1, 10.0);
        let mut host = PaperHost::load(workspace.store.clone());
        workspace.sync_paper_quotes(&mut host);
        let key = PaperInstrument::chart("AAPL", "AAPL", DataSource::Alpaca).key;
        assert!(!host.snapshot().quotes.contains_key(&key));
    }

    fn book_quote(workspace: &ChartWorkspace, quote: WatchlistQuote) {
        let key = InstrumentId::new(DataSource::Alpaca, "AAPL").key();
        workspace.quote_book.apply(HashMap::from([(key, quote)]));
    }

    #[test]
    fn a_daily_alpaca_chart_never_prices_paper_with_its_late_close() {
        let mut workspace = workspace_with_alpaca_chart(Timeframe::DAY_1, 150.0);
        assert_eq!(synced_last(&mut workspace, "AAPL"), None);
    }

    #[test]
    fn a_daily_alpaca_chart_is_priced_from_the_real_time_snapshot() {
        let mut workspace = workspace_with_alpaca_chart(Timeframe::DAY_1, 150.0);
        book_quote(&workspace, snapshot(Some(151.5), Freshness::Live));
        assert_eq!(synced_last(&mut workspace, "AAPL"), Some(151.5));
    }

    #[test]
    fn a_stale_snapshot_does_not_price_a_daily_alpaca_chart() {
        let mut workspace = workspace_with_alpaca_chart(Timeframe::DAY_1, 150.0);
        book_quote(&workspace, snapshot(Some(151.5), Freshness::Stale));
        assert_eq!(synced_last(&mut workspace, "AAPL"), None);
    }

    #[test]
    fn an_intraday_alpaca_chart_still_prices_paper_with_its_own_close() {
        let mut workspace = workspace_with_alpaca_chart(Timeframe::HOUR_1, 150.0);
        book_quote(&workspace, snapshot(Some(151.5), Freshness::Live));
        // Weekends and nights read as closed but current: the close still prices the order.
        assert_eq!(synced_last(&mut workspace, "AAPL"), Some(150.0));
    }

    /// A workspace with an Alpaca chart of one-minute bars (closing 10, 11, 12, ...) replaying from
    /// the second bar, and the app's paper host.
    fn replaying_workspace() -> (ChartWorkspace, Arc<Mutex<PaperHost>>) {
        let mut workspace = workspace_with_alpaca_chart(Timeframe::MINUTE_1, 10.0);
        workspace.charts[0].candles = (0..6)
            .map(|index| {
                let mut bar = candle(60_000 * index, 10.0 + index as f64);
                bar.open = bar.close;
                bar
            })
            .collect();
        let shared = Arc::new(Mutex::new(PaperHost::load(workspace.store.clone())));
        workspace.replay.start(
            60_000,
            "AAPL",
            vec![0, 60_000, 120_000, 180_000, 240_000, 300_000],
            None,
        );
        (workspace, shared)
    }

    fn feed(workspace: &mut ChartWorkspace, shared: &Arc<Mutex<PaperHost>>) {
        workspace.feed_replay_trading(&egui::Context::default(), shared);
    }

    fn market_buy(host: &mut PaperHost) -> Result<u64, crate::host::paper::PaperHostError> {
        let account_id = host.snapshot().selected_account_id.expect("account");
        host.submit(crate::model::paper::PaperOrderRequest {
            account_id,
            instrument: PaperInstrument::chart("AAPL", "AAPL", DataSource::Alpaca),
            side: crate::model::paper::PaperOrderSide::Buy,
            kind: crate::model::paper::PaperOrderType::Market,
            quantity: 1.0,
            limit_price: None,
            stop_price: None,
            time_in_force: Default::default(),
            take_profit: None,
            stop_loss: None,
        })
    }

    fn limit_buy(host: &mut PaperHost, price: f64) -> u64 {
        let account_id = host.snapshot().selected_account_id.expect("account");
        host.submit(crate::model::paper::PaperOrderRequest {
            account_id,
            instrument: PaperInstrument::chart("AAPL", "AAPL", DataSource::Alpaca),
            side: crate::model::paper::PaperOrderSide::Buy,
            kind: crate::model::paper::PaperOrderType::Limit,
            quantity: 1.0,
            limit_price: Some(price),
            stop_price: None,
            time_in_force: Default::default(),
            take_profit: None,
            stop_loss: None,
        })
        .expect("limit order")
    }

    #[test]
    fn a_replay_order_fills_on_the_next_replayed_bar() {
        let (mut workspace, shared) = replaying_workspace();
        feed(&mut workspace, &shared);
        let handle = workspace.paper_handle(&shared);
        assert!(!Arc::ptr_eq(&handle, &shared));
        // The replay sits on the bar opening at 60_000, which opened at 11.
        let id = limit_buy(&mut lock(&handle), 10.5);
        assert!(lock(&handle).snapshot().fills.is_empty());
        // One step: the bar at 120_000 is revealed (12), the order at 10.5 stays.
        workspace.replay.engine_mut().step_forward();
        feed(&mut workspace, &shared);
        assert!(lock(&handle).snapshot().fills.is_empty());
        let order = lock(&handle)
            .snapshot()
            .orders
            .iter()
            .find(|order| order.id == id)
            .cloned()
            .expect("order");
        assert!(order.status.is_working());
        // The market buy fills at the replayed price.
        market_buy(&mut lock(&handle)).expect("market order");
        assert_eq!(lock(&handle).snapshot().fills.len(), 1);
    }

    #[test]
    fn the_bar_on_screen_is_already_played_when_the_account_starts() {
        let (mut workspace, shared) = replaying_workspace();
        // The bar opening at 60_000 is drawn in full and dipped to 9 before it closed at 11.
        workspace.charts[0].candles[1].low = 9.0;
        feed(&mut workspace, &shared);
        let handle = workspace.paper_handle(&shared);
        // A limit placed after seeing that low must not fill on it.
        let id = limit_buy(&mut lock(&handle), 9.5);
        feed(&mut workspace, &shared);
        workspace.replay.engine_mut().step_forward();
        feed(&mut workspace, &shared);
        let working = lock(&handle)
            .snapshot()
            .orders
            .iter()
            .any(|order| order.id == id && order.status.is_working());
        assert!(working, "the shown bar was not played again");
        assert!(lock(&handle).snapshot().fills.is_empty());
    }

    #[test]
    fn a_replay_host_has_its_own_id_and_follows_the_prefs() {
        let (mut workspace, shared) = replaying_workspace();
        feed(&mut workspace, &shared);
        let handle = workspace.paper_handle(&shared);
        assert_ne!(lock(&handle).id(), lock(&shared).id());
        let first = lock(&handle).id();
        workspace.replay.engine_mut().step_forward();
        workspace.replay.engine_mut().step_forward();
        feed(&mut workspace, &shared);
        workspace.replay.engine_mut().step_backward();
        feed(&mut workspace, &shared);
        assert_ne!(lock(&workspace.paper_handle(&shared)).id(), first);
        let prefs = crate::model::paper::prefs::PaperPrefs {
            replay_balance: 2_500.0,
            ..Default::default()
        };
        lock(&workspace.paper_handle(&shared)).follow_prefs(prefs);
        assert_eq!(
            lock(&workspace.paper_handle(&shared))
                .prefs()
                .replay_balance(),
            2_500.0
        );
    }

    #[test]
    fn the_live_paper_account_is_untouched_by_replay() {
        let (mut workspace, shared) = replaying_workspace();
        let before = lock(&shared).snapshot().clone();
        feed(&mut workspace, &shared);
        let handle = workspace.paper_handle(&shared);
        lock(&handle).ensure_default_account().ok();
        market_buy(&mut lock(&handle)).expect("market order");
        workspace.replay.engine_mut().step_forward();
        feed(&mut workspace, &shared);
        let after = lock(&shared).snapshot().clone();
        assert_eq!(before.orders.len(), after.orders.len());
        assert_eq!(before.fills.len(), after.fills.len());
        assert_eq!(before.positions.len(), after.positions.len());
        assert!(lock(&handle).is_replay());
        assert!(!lock(&shared).is_replay());
    }

    #[test]
    fn stepping_back_resets_the_replay_account() {
        let (mut workspace, shared) = replaying_workspace();
        feed(&mut workspace, &shared);
        workspace.replay.engine_mut().step_forward();
        workspace.replay.engine_mut().step_forward();
        feed(&mut workspace, &shared);
        let handle = workspace.paper_handle(&shared);
        market_buy(&mut lock(&handle)).expect("market order");
        assert_eq!(lock(&handle).snapshot().fills.len(), 1);
        workspace.replay.engine_mut().step_backward();
        feed(&mut workspace, &shared);
        let handle = workspace.paper_handle(&shared);
        assert!(lock(&handle).snapshot().fills.is_empty());
        assert!(lock(&handle).snapshot().positions.is_empty());
    }

    #[test]
    fn ending_the_replay_drops_the_replay_account() {
        let (mut workspace, shared) = replaying_workspace();
        feed(&mut workspace, &shared);
        assert!(workspace.has_replay_account());
        workspace.replay.engine_mut().stop();
        feed(&mut workspace, &shared);
        assert!(!workspace.has_replay_account());
        assert!(Arc::ptr_eq(&workspace.paper_handle(&shared), &shared));
    }

    #[test]
    fn a_paused_step_feeds_the_replay_account() {
        let (mut workspace, shared) = replaying_workspace();
        feed(&mut workspace, &shared);
        let handle = workspace.paper_handle(&shared);
        let id = limit_buy(&mut lock(&handle), 11.5);
        assert!(workspace.replay.status() != crate::model::ReplayStatus::Playing);
        // Bars close at 11 (bar 1), 12 (bar 2): a buy limit at 11.5 fills when bar 2 trades
        // down through it... the bars here are flat, so it fills at the first price at or under it.
        workspace.replay.engine_mut().step_forward();
        workspace.replay.engine_mut().step_forward();
        feed(&mut workspace, &shared);
        let filled = lock(&handle)
            .snapshot()
            .orders
            .iter()
            .any(|order| order.id == id && !order.status.is_working());
        assert!(filled, "the bar played while paused filled the order");
    }

    #[test]
    fn a_sheet_order_during_replay_leaves_the_shared_host_unchanged() {
        let (mut workspace, shared) = replaying_workspace();
        feed(&mut workspace, &shared);
        let hub_store = workspace.store.clone();
        let brokers = crate::host::broker::BrokerHost::new(
            Arc::new(degenview_brokers::MemorySecretStore::new()),
            Arc::new(crate::host::broker::store_journal(workspace.store.clone())),
            Some(workspace.store.clone()),
            degenview_brokers::Env::default(),
            |config| config.fast(),
        );
        let hub = crate::host::trading::TradingHub::new(brokers, shared.clone(), Some(hub_store));
        let backend = workspace
            .trade_backend(&hub, crate::model::broker::venue::TradingVenue::Paper)
            .expect("backend");
        let hub_backend = hub
            .backend(crate::model::broker::venue::TradingVenue::Paper)
            .expect("hub backend");
        assert!(
            !Arc::ptr_eq(&backend, &hub_backend),
            "the sheet gets the replay backend"
        );
        assert!(!workspace.replay_blocks_venue(crate::model::broker::venue::TradingVenue::Paper));
        let shared_orders = lock(&shared).snapshot().orders.len();
        let handle = workspace.paper_handle(&shared);
        limit_buy(&mut lock(&handle), 9.0);
        assert_eq!(lock(&shared).snapshot().orders.len(), shared_orders);
        assert_eq!(lock(&handle).snapshot().orders.len(), 1);
    }

    #[test]
    fn a_biquote_order_fills_from_the_quote_only_while_the_market_is_open() {
        use crate::model::paper::{
            PaperAccountSettings, PaperOrderRequest, PaperOrderSide, PaperOrderStatus,
            PaperOrderType, PaperTimeInForce,
        };

        for (freshness, filled) in [(Freshness::Live, true), (Freshness::MarketClosed, false)] {
            let mut workspace = empty_workspace(7);
            workspace.shared_timeframe = Timeframe::MINUTE_1;
            let market = InstrumentId::new(DataSource::Biquote, "BTCUSD");
            workspace.add_chart_for(&market, &egui::Context::default());
            let chart = workspace.charts.last_mut().expect("chart");
            // The chart's own close is not the price an order takes.
            chart.candles = vec![candle(1_000, 100.0)];
            chart.last_data_ms = Some(crate::clock::now_ms());
            let instrument = ChartWorkspace::paper_instrument(chart);

            let mut host = PaperHost::load(workspace.store.clone());
            workspace.trade.panel_visible = true;
            let account_id = host
                .create_account(
                    "Main",
                    PaperCurrency::Usd,
                    100_000.0,
                    PaperAccountSettings::default(),
                )
                .expect("account");
            let quote = WatchlistQuote {
                timestamp_ms: Some(crate::clock::now_ms()),
                ..snapshot(Some(120.0), freshness)
            };
            workspace
                .quote_book
                .apply(HashMap::from([(market.key(), quote)]));
            workspace.sync_paper_quotes(&mut host);
            host.submit(PaperOrderRequest {
                account_id,
                instrument,
                side: PaperOrderSide::Buy,
                kind: PaperOrderType::Market,
                quantity: 0.5,
                limit_price: None,
                stop_price: None,
                time_in_force: PaperTimeInForce::GoodTilCanceled,
                take_profit: None,
                stop_loss: None,
            })
            .expect("order taken");

            let book = host.snapshot();
            assert_eq!(book.positions.len(), usize::from(filled), "{freshness:?}");
            assert_eq!(
                book.fills.first().map(|fill| fill.price.round()),
                filled.then_some(120.0),
                "{freshness:?}"
            );
            assert_eq!(
                book.orders[0].status == PaperOrderStatus::Filled,
                filled,
                "{freshness:?}"
            );
        }
    }

    #[test]
    fn paper_ticket_reference_follows_the_replay_slice() {
        let candles = vec![
            candle(1_000, 10.0),
            candle(2_000, 20.0),
            candle(3_000, 30.0),
        ];
        assert_eq!(
            displayed_candles(&candles, None).last().unwrap().close,
            30.0
        );
        assert_eq!(
            displayed_candles(&candles, Some(2_500))
                .last()
                .unwrap()
                .close,
            20.0
        );
        assert!(displayed_candles(&candles, Some(500)).is_empty());
    }
}
