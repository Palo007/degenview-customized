//! Paper trading while a tab replays: an in-memory account that fills on the replayed bars, kept
//! beside (never in place of) the app's paper account.
//!
//! The account exists while the replay does. Once a frame, `feed_replay_trading` compares the
//! replay's position with the last bar played to the account: every bar the chart shows (opened
//! by the position, drawn in full) counts as played, so the bars that opened since are played in
//! order, one per step like on TradingView, a position behind it (a step back, a seek back, a restart) or a new start begins a fresh
//! account, because orders and fills from later bars cannot stand. A timeframe change keeps it.
//! Looking at the position, not at the clock's own events, covers paused steps, seeks and the
//! agent's replay commands alike.

use super::ChartWorkspace;
use crate::host::paper::PaperHost;
use crate::model::broker::venue::TradingVenue;
use crate::trading::backend::TradingBackend;
use crate::trading::paper::backend::PaperBackend;
use crate::workspace::chart::displayed_candles;
use degenview_market_core::Kline;
use degenview_market_core::lock::lock;
use eframe::egui;
use std::collections::HashSet;
use std::sync::{Arc, Mutex};

/// The tab's replay account and how far the replay has been played into it.
pub(super) struct ReplayTrading {
    host: Arc<Mutex<PaperHost>>,
    backend: Arc<dyn TradingBackend>,
    /// The open time of the last bar played (the last bar shown when the account began).
    fed_ms: i64,
    /// The start the account belongs to: another start is another account.
    start_ms: i64,
    /// The timeframe changed and the bars are being reloaded: the next position is adopted as is.
    rebased: bool,
}

impl ReplayTrading {
    fn new(prefs: crate::model::paper::prefs::PaperPrefs, start_ms: i64, at_ms: i64) -> Self {
        let host = Arc::new(Mutex::new(PaperHost::replay(prefs)));
        Self {
            backend: Arc::new(PaperBackend::new(Arc::clone(&host))),
            host,
            fed_ms: at_ms,
            start_ms,
            rebased: false,
        }
    }

    pub(super) fn host(&self) -> &Arc<Mutex<PaperHost>> {
        &self.host
    }

    pub(super) fn backend(&self) -> &Arc<dyn TradingBackend> {
        &self.backend
    }
}

/// The bars of `candles` (oldest first) that opened after `fed_ms` and by `cut`: the ones the
/// replay has revealed since the last bar played.
fn revealed_between(candles: &[Kline], fed_ms: i64, cut: i64) -> &[Kline] {
    let from = candles.partition_point(|candle| candle.open_time <= fed_ms);
    let to = candles.partition_point(|candle| candle.open_time <= cut);
    &candles[from..to.max(from)]
}

/// A bar that is only the price `bar` closed at: the last shown bar is played, and what is left
/// of it for the account is the price to trade at.
fn closing_price(bar: &Kline) -> Kline {
    Kline {
        open_time: bar.open_time,
        close_time: bar.close_time,
        open: bar.close,
        high: bar.close,
        low: bar.close,
        close: bar.close,
        volume: 0.0,
    }
}

impl ChartWorkspace {
    /// Whether the tab's paper orders go to a replay account.
    pub(in crate::workspace) fn has_replay_account(&self) -> bool {
        self.replay.trading.is_some()
    }

    /// Whether a replay (or the choosing of its start) leaves paper trading nowhere to go: the
    /// charts show history, and there is no replay account yet.
    pub(in crate::workspace) fn replay_blocks_paper(&self) -> bool {
        self.replay.is_engaged() && self.replay.trading.is_none()
    }

    /// The paper host the charts, the panel and the tickets use: the replay account while the tab
    /// replays, else the app's own (`shared`).
    pub(in crate::workspace) fn paper_handle(
        &self,
        shared: &Arc<Mutex<PaperHost>>,
    ) -> Arc<Mutex<PaperHost>> {
        self.replay
            .trading
            .as_ref()
            .map_or_else(|| Arc::clone(shared), |trading| Arc::clone(trading.host()))
    }

    /// The backend of `venue` for this tab: paper is the replay account while the tab replays.
    pub(in crate::workspace) fn trade_backend(
        &self,
        hub: &crate::host::trading::TradingHub,
        venue: TradingVenue,
    ) -> Option<Arc<dyn TradingBackend>> {
        match (&self.replay.trading, venue.broker()) {
            (Some(trading), None) => Some(Arc::clone(trading.backend())),
            _ => hub.backend(venue),
        }
    }

    /// Whether the replay keeps orders at `venue` from being placed: a broker's are live, so
    /// always; paper's go to the replay account.
    pub(in crate::workspace) fn replay_blocks_venue(&self, venue: TradingVenue) -> bool {
        if venue.broker().is_none() {
            self.replay_blocks_paper()
        } else {
            self.replay.is_engaged()
        }
    }

    /// One market (instrument key and a chart that shows it) per paper-tradable market of the tab.
    fn replay_markets(&self) -> Vec<(String, usize)> {
        let mut seen = HashSet::new();
        let mut markets = Vec::new();
        for (index, chart) in self.charts.iter().enumerate() {
            if !chart.is_market() || !Self::supports_paper_trading(chart.source) {
                continue;
            }
            let key = Self::paper_instrument(chart).key;
            if seen.insert(key.clone()) {
                markets.push((key, index));
            }
        }
        markets
    }

    /// Plays the bars the replay has moved over into its account, once a frame (see the module).
    /// `paper` is the app's host, read only for the replay balance.
    pub(super) fn feed_replay_trading(
        &mut self,
        ctx: &egui::Context,
        paper: &Arc<Mutex<PaperHost>>,
    ) {
        let (Some(cut), Some(start_ms)) = (self.replay.cut_ms(), self.replay.start_ms()) else {
            if self.replay.trading.take().is_some() {
                ctx.request_repaint();
            }
            return;
        };
        if self.replay.rebase {
            // The charts hold bars of the old timeframe or none: wait for the new ones.
            if let Some(trading) = &mut self.replay.trading {
                trading.rebased = true;
            }
            return;
        }
        let markets = self.replay_markets();
        let keep = self.replay.trading.as_ref().is_some_and(|trading| {
            trading.start_ms == start_ms && (cut >= trading.fed_ms || trading.rebased)
        });
        if !keep {
            let prefs = lock(paper).prefs();
            match &mut self.replay.trading {
                Some(trading) => {
                    *lock(&trading.host) = PaperHost::replay(prefs);
                    trading.fed_ms = cut;
                    trading.start_ms = start_ms;
                    trading.rebased = false;
                }
                None => self.replay.trading = Some(ReplayTrading::new(prefs, start_ms, cut)),
            }
            if let Some(trading) = &self.replay.trading {
                let mut host = lock(&trading.host);
                for (key, index) in &markets {
                    let shown = displayed_candles(&self.charts[*index].candles, Some(cut));
                    if let Some(bar) = shown.last() {
                        host.process_replay_bar(key, &closing_price(bar));
                    }
                }
            }
            ctx.request_repaint();
            return;
        }
        if let Some(trading) = &self.replay.trading {
            lock(&trading.host).follow_prefs(lock(paper).prefs());
        }
        let Some(trading) = &mut self.replay.trading else {
            return;
        };
        if trading.rebased {
            // Bars of the new timeframe that opened before the played ones are not played again.
            trading.fed_ms = cut;
            trading.rebased = false;
            return;
        }
        if cut <= trading.fed_ms {
            return;
        }
        let mut fed = trading.fed_ms;
        {
            let mut host = lock(&trading.host);
            for (key, index) in &markets {
                for bar in revealed_between(&self.charts[*index].candles, trading.fed_ms, cut) {
                    host.process_replay_bar(key, bar);
                    fed = fed.max(bar.open_time);
                }
            }
        }
        if fed != trading.fed_ms {
            trading.fed_ms = fed;
            // The cards and the panel redraw from the account now, not at the next step.
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::test_support::candle;

    #[test]
    fn a_bar_already_played_is_not_revealed_again_after_a_timeframe_change() {
        let day = 86_400_000;
        let bars: Vec<Kline> = (0..3).map(|index| candle(index * day, 10.0)).collect();
        // The hours of the second day were played to 10:00; the daily bar opens before that.
        let played_until = day + 36_000_000;
        assert!(revealed_between(&bars, played_until, day).is_empty());
        // The next day's bar is revealed once, when the position reaches it.
        assert_eq!(revealed_between(&bars, day, 2 * day).len(), 1);
    }
}
