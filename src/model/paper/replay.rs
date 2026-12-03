//! Paper trading inside a replay: each played bar is fed to the engine as four prices, in the
//! order TradingView assumes when it has no finer data (open, then the extreme the close is
//! further from, then the other, then close). The account lives only in memory.

use std::collections::HashSet;

use crate::model::paper::engine::PaperTradingEngine;
use crate::model::paper::{
    PaperAccount, PaperAccountSettings, PaperCurrency, PaperQuote, PaperTradingSnapshot,
};
use degenview_market_core::Kline;

/// The id of the one account a replay has.
pub const REPLAY_ACCOUNT_ID: u64 = 1;

/// The four prices a bar visits and when: open at its start, the low and the high a third and two
/// thirds in (the low first on an up bar, the high first on a down bar), close at its end.
pub fn bar_path(bar: &Kline) -> [(i64, f64); 4] {
    let span = (bar.close_time - bar.open_time).max(0);
    let third = span / 3;
    let (first, second) = if bar.close >= bar.open {
        (bar.low, bar.high)
    } else {
        (bar.high, bar.low)
    };
    [
        (bar.open_time, bar.open),
        (bar.open_time + third, first),
        (bar.open_time + 2 * third, second),
        (bar.close_time, bar.close),
    ]
}

/// A ledger with one selected account, "Replay", holding `balance` in cash.
pub fn replay_snapshot(balance: f64) -> PaperTradingSnapshot {
    let account = PaperAccount {
        id: REPLAY_ACCOUNT_ID,
        name: "Replay".to_owned(),
        base_currency: PaperCurrency::Usd,
        initial_balance: balance,
        cash_balance: balance,
        realized_pnl: 0.0,
        settings: PaperAccountSettings::default(),
        created_at: 0,
    };
    PaperTradingSnapshot {
        accounts: vec![account],
        selected_account_id: Some(REPLAY_ACCOUNT_ID),
        ..PaperTradingSnapshot::default()
    }
}

impl PaperTradingEngine {
    /// Plays one bar: the clock moves along the bar's path and each price arrives as a quote
    /// (`bid = ask = last`), so working orders fill the way the bar traded. A limit or stop the
    /// path crosses between two prices gets a quote at its own price, so it fills there; one the
    /// bar gapped over fills at the open, the first price seen. The clock stays on the bar's close.
    pub fn process_bar(&mut self, instrument_key: &str, bar: &Kline) {
        let path = bar_path(bar);
        self.feed(instrument_key, path[0].0, path[0].1);
        for leg in path.windows(2) {
            let ((from_time, from), (to_time, to)) = (leg[0], leg[1]);
            let mut stops: Vec<f64> = self
                .working_trigger_prices(instrument_key)
                .into_iter()
                .filter(|price| (from < *price && *price < to) || (to < *price && *price < from))
                .collect();
            stops.sort_by(|a, b| a.total_cmp(b));
            if to < from {
                stops.reverse();
            }
            stops.dedup();
            for price in stops {
                let share = (price - from) / (to - from);
                let time = from_time + ((to_time - from_time) as f64 * share) as i64;
                self.feed(instrument_key, time, price);
            }
            self.feed(instrument_key, to_time, to);
        }
    }

    fn feed(&mut self, instrument_key: &str, time: i64, price: f64) {
        self.set_clock(Some(time));
        // A refused fill is recorded by the engine; the bar goes on either way.
        let _ = self.process_except(
            PaperQuote {
                instrument_key: instrument_key.to_owned(),
                bid: Some(price),
                ask: Some(price),
                last: Some(price),
                timestamp: time,
                is_market_open: true,
            },
            &HashSet::new(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::paper::{
        PaperInstrument, PaperOrderRequest, PaperOrderSide, PaperOrderStatus, PaperOrderType,
        PaperTimeInForce,
    };
    use degenview_market_core::DataSource;

    fn bar(open: f64, high: f64, low: f64, close: f64) -> Kline {
        bar_at(3_000, open, high, low, close)
    }

    fn bar_at(open_time: i64, open: f64, high: f64, low: f64, close: f64) -> Kline {
        Kline {
            open_time,
            close_time: open_time + 3_000,
            open,
            high,
            low,
            close,
            volume: 1.0,
        }
    }

    fn key() -> String {
        instrument().key
    }

    pub fn instrument() -> PaperInstrument {
        PaperInstrument::chart("BTCUSDT", "Bitcoin", DataSource::Binance)
    }

    pub fn order(side: PaperOrderSide, kind: PaperOrderType) -> PaperOrderRequest {
        PaperOrderRequest {
            account_id: REPLAY_ACCOUNT_ID,
            instrument: instrument(),
            side,
            kind,
            quantity: 1.0,
            limit_price: None,
            stop_price: None,
            time_in_force: PaperTimeInForce::GoodTilCanceled,
            take_profit: None,
            stop_loss: None,
        }
    }

    #[test]
    fn bar_path_visits_the_low_first_on_an_up_bar() {
        let up = bar_path(&bar(10.0, 14.0, 8.0, 12.0));
        assert_eq!(up.map(|(_, price)| price), [10.0, 8.0, 14.0, 12.0]);
        assert_eq!(up.map(|(time, _)| time), [3_000, 4_000, 5_000, 6_000]);
        let down = bar_path(&bar(12.0, 14.0, 8.0, 10.0));
        assert_eq!(down.map(|(_, price)| price), [12.0, 14.0, 8.0, 10.0]);
    }

    #[test]
    fn a_buy_limit_fills_when_the_bar_trades_through_it() {
        let mut engine = PaperTradingEngine::new(replay_snapshot(100_000.0));
        let mut request = order(PaperOrderSide::Buy, PaperOrderType::Limit);
        request.limit_price = Some(9.0);
        // The engine needs a quote to validate a ticket.
        engine.process_bar(&key(), &bar(10.0, 11.0, 9.5, 10.5));
        let id = engine.submit(request).expect("accepted");
        let status = |engine: &PaperTradingEngine| {
            engine
                .snapshot()
                .orders
                .iter()
                .find(|order| order.id == id)
                .unwrap()
                .status
        };
        engine.process_bar(&key(), &bar_at(6_000, 10.5, 11.0, 9.5, 10.0));
        assert_ne!(
            status(&engine),
            PaperOrderStatus::Filled,
            "the bar stayed above"
        );
        engine.process_bar(&key(), &bar_at(12_000, 10.0, 10.5, 8.5, 9.8));
        assert_eq!(status(&engine), PaperOrderStatus::Filled);
        assert_eq!(engine.snapshot().fills[0].price, 9.0);
    }

    #[test]
    fn a_stop_gapped_over_fills_at_the_open() {
        let mut engine = PaperTradingEngine::new(replay_snapshot(100_000.0));
        engine.process_bar(&key(), &bar(10.0, 10.5, 9.5, 10.0));
        let mut request = order(PaperOrderSide::Buy, PaperOrderType::Stop);
        request.stop_price = Some(11.0);
        engine.submit(request).expect("accepted");
        engine.process_bar(&key(), &bar_at(6_000, 13.0, 14.0, 12.5, 13.5));
        assert_eq!(engine.snapshot().fills.len(), 1);
        assert_eq!(engine.snapshot().fills[0].price, 13.0);
    }

    #[test]
    fn replay_fills_carry_the_bar_time() {
        let mut engine = PaperTradingEngine::new(replay_snapshot(100_000.0));
        engine.process_bar(&key(), &bar(10.0, 10.5, 9.5, 10.0));
        let mut request = order(PaperOrderSide::Buy, PaperOrderType::Limit);
        request.limit_price = Some(9.0);
        engine.submit(request).expect("accepted");
        let later = Kline {
            open_time: 60_000,
            close_time: 119_999,
            ..bar(10.0, 10.5, 8.0, 9.5)
        };
        engine.process_bar(&key(), &later);
        let fill = &engine.snapshot().fills[0];
        assert!(
            (60_000..=119_999).contains(&fill.timestamp),
            "stamped {} not inside the bar",
            fill.timestamp
        );
    }
}
