use super::*;
use crate::store::watchlist::WatchlistStore;
use crate::workspace::*;
use degenview_market_core::{DataSource, InstrumentId, Kline, Timeframe};
use eframe::egui::Context;

fn rig() -> (ChartWorkspace, u64) {
    let store: SharedStore = Arc::new(Mutex::new(
        crate::store::Store::open_in_memory().expect("in-memory store"),
    ));
    let book = WatchlistQuoteBook::default();
    let mut workspace = ChartWorkspace::empty(
        1,
        Timeframe::HOUR_1,
        Arc::new(Mutex::new(WatchlistStore::new(store.clone()))),
        book.clone(),
        WatchlistQuoteCoordinator::new(book, Arc::new(|| {})),
        store.clone(),
    );
    let chart = workspace
        .add_chart_for(
            &InstrumentId::new(DataSource::Binance, "BTCUSDT"),
            &Context::default(),
        )
        .chart_id;
    workspace.charts[0].candles = (0..400)
        .map(|index| Kline {
            open_time: (1_000 + index) * 3_600_000,
            close_time: (1_001 + index) * 3_600_000 - 1,
            open: 100.0,
            high: 101.0,
            low: 99.0,
            close: 100.5,
            volume: 1.0,
        })
        .collect();
    (workspace, chart)
}

fn go(workspace: &mut ChartWorkspace, chart_id: u64, time_ms: i64) {
    workspace.go_to.pending = Some(Pending { chart_id, time_ms });
    workspace.advance_go_to_date(&Context::default());
}

#[test]
fn a_date_in_the_bars_held_scrolls_there_and_marks_it() {
    let (mut workspace, chart) = rig();
    go(&mut workspace, chart, (1_000 + 120) * 3_600_000 + 5);
    assert!(workspace.go_to.pending.is_none());
    assert!(workspace.context.notice.is_none());
    let card = &workspace.charts[0].chart;
    assert_eq!(card.bar_marker(), Some((1_000 + 120) * 3_600_000));
}

#[test]
fn a_date_in_the_future_goes_to_the_latest_bar() {
    let (mut workspace, chart) = rig();
    go(&mut workspace, chart, i64::MAX / 4);
    assert!(workspace.go_to.pending.is_none());
    assert_eq!(
        workspace.charts[0].chart.bar_marker(),
        Some((1_000 + 399) * 3_600_000)
    );
}

#[test]
fn an_older_date_waits_for_history_and_then_goes_to_the_first_bar() {
    let (mut workspace, chart) = rig();
    go(&mut workspace, chart, 5 * 3_600_000);
    assert!(workspace.go_to.pending.is_some(), "older candles may come");
    assert!(workspace.context.notice.is_none());
    workspace.charts[0].older.arrived(0);
    workspace.advance_go_to_date(&Context::default());
    assert!(workspace.go_to.pending.is_none());
    let notice = workspace.context.notice.as_ref().expect("a note");
    assert!(notice.text.contains("first bar") && !notice.error);
}

#[test]
fn a_bad_date_is_refused_with_its_reason() {
    let (workspace, chart) = rig();
    assert_eq!(
        workspace.go_to_date_time(chart, "soon"),
        Err(GoToError::Format)
    );
    assert_eq!(
        workspace.go_to_date_time(chart, "2024-02-30"),
        Err(GoToError::Range)
    );
    assert!(workspace.go_to_date_time(chart, "1970-02-11 10:00").is_ok());
}

#[test]
fn the_open_sheet_holds_the_keyboard() {
    let (mut workspace, chart) = rig();
    let ctx = Context::default();
    assert!(workspace.keyboard_free(&ctx));
    workspace.open_go_to_date(chart);
    assert!(!workspace.keyboard_free(&ctx));
}
