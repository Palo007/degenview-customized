use super::*;
use crate::model::alert::AlertCondition;
use crate::model::alert::pine::PineAlertSubscription;
use degenview_market_core::{DataSource, InstrumentId};

fn price(id: u64, symbol: &str, state: AlertState, created: i64, tf: Option<&str>) -> PriceAlert {
    let asset = AlertAsset::new(
        InstrumentId::new(DataSource::Binance, format!("{symbol}USDT")),
        symbol,
        symbol,
    );
    let mut alert = PriceAlert::new(asset, AlertCondition::CrossesAbove { target: 1.0 }, created);
    alert.id = id;
    alert.state = state;
    alert.timeframe = tf.map(str::to_owned);
    alert
}

fn script(
    id: u64,
    key: &str,
    tf: &str,
    state: PineAlertState,
    created: i64,
) -> PineAlertSubscription {
    serde_json::from_value(serde_json::json!({
        "id": id, "chart_id": 1, "script_name": "RSI", "symbol_key": key, "timeframe": tf,
        "source_hash": "h", "state": state, "created_at_ms": created,
    }))
    .unwrap()
}

/// 3 active, 1 paused, 2 triggered prices; 1 active and 1 paused script.
fn fixture() -> (Vec<PriceAlert>, Vec<PineAlertSubscription>) {
    let alerts = vec![
        price(1, "BTC", AlertState::Active, 10, Some("1h")),
        price(2, "ETH", AlertState::Active, 20, Some("1D")),
        price(3, "SOL", AlertState::Active, 30, None),
        price(4, "BTC", AlertState::Paused, 40, Some("1D")),
        price(5, "ETH", AlertState::Triggered, 50, Some("1h")),
        price(6, "BTC", AlertState::Triggered, 60, Some("1h")),
    ];
    let scripts = vec![
        script(100, "BINANCE:BTCUSDT", "1h", PineAlertState::Active, 15),
        script(101, "BINANCE:ETHUSDT", "1D", PineAlertState::Paused, 25),
    ];
    (alerts, scripts)
}

fn ids(rows: &[PaneRow]) -> Vec<u64> {
    rows.iter()
        .map(|row| match row {
            PaneRow::Price(id) | PaneRow::Script(id) => *id,
        })
        .collect()
}

fn list(prefs: &AlertPanePrefs, focus: &PaneFocus, search: &str) -> Vec<u64> {
    let (alerts, scripts) = fixture();
    let fired = HashMap::from([(2, 500), (5, 900), (100, 1)]);
    ids(&rows(&alerts, &scripts, &fired, prefs, focus, search))
}

#[test]
fn defaults_list_everything_newest_first() {
    assert_eq!(
        list(&AlertPanePrefs::default(), &PaneFocus::default(), ""),
        [6, 5, 4, 3, 101, 2, 100, 1]
    );
}

#[test]
fn each_filter_alone() {
    let focus = PaneFocus::default();
    let show = |show| AlertPanePrefs {
        show,
        ..Default::default()
    };
    assert_eq!(list(&show(ShowAlerts::Active), &focus, ""), [3, 2, 100, 1]);
    assert_eq!(
        list(&show(ShowAlerts::Inactive), &focus, ""),
        [6, 5, 4, 101]
    );
    let types = |price, technicals| AlertPanePrefs {
        types: PaneTypes { price, technicals },
        ..Default::default()
    };
    assert_eq!(list(&types(true, false), &focus, ""), [6, 5, 4, 3, 2, 1]);
    assert_eq!(list(&types(false, true), &focus, ""), [101, 100]);
    assert_eq!(list(&types(true, true), &focus, "").len(), 8);
    assert_eq!(list(&AlertPanePrefs::default(), &focus, "sol"), [3]);
}

#[test]
fn current_symbol_and_interval_need_a_focus() {
    let btc = InstrumentId::new(DataSource::Binance, "BTCUSDT");
    let symbol = AlertPanePrefs {
        current_symbol: true,
        ..Default::default()
    };
    let interval = AlertPanePrefs {
        current_interval: true,
        ..Default::default()
    };
    assert!(list(&symbol, &PaneFocus::default(), "").is_empty());
    assert!(list(&interval, &PaneFocus::default(), "").is_empty());
    let focus = PaneFocus {
        market: Some(&btc),
        symbol_key: Some("BINANCE:BTCUSDT"),
        timeframe: Some("1h"),
    };
    assert_eq!(list(&symbol, &focus, ""), [6, 4, 100, 1]);
    // An alert with no timeframe never matches the interval filter.
    assert_eq!(list(&interval, &focus, ""), [6, 5, 100, 1]);
    let both = AlertPanePrefs {
        current_symbol: true,
        current_interval: true,
        ..Default::default()
    };
    assert_eq!(list(&both, &focus, ""), [6, 100, 1]);
}

#[test]
fn counts_ignore_show_but_shown_numbers_apply_everything() {
    let (alerts, scripts) = fixture();
    let focus = PaneFocus::default();
    let prefs = AlertPanePrefs {
        show: ShowAlerts::Active,
        ..Default::default()
    };
    let c = counts(&alerts, &scripts, &prefs, &focus, "");
    assert_eq!((c.all, c.active, c.inactive), (8, 4, 4));
    assert_eq!((c.price_shown, c.price_total), (3, 6));
    assert_eq!((c.technicals_shown, c.technicals_total), (1, 2));
    let only_scripts = AlertPanePrefs {
        types: PaneTypes {
            price: false,
            technicals: true,
        },
        ..Default::default()
    };
    let c = counts(&alerts, &scripts, &only_scripts, &focus, "");
    assert_eq!((c.all, c.price_shown, c.price_total), (2, 0, 6));
    assert_eq!(c.technicals_shown, 2);
}

#[test]
fn the_three_sorts() {
    let focus = PaneFocus::default();
    let sort = |sort| AlertPanePrefs {
        sort,
        ..Default::default()
    };
    // BTC alerts 1, 4, 6, then the BTC script; ties keep the input order.
    let by_symbol = list(&sort(PaneSort::Symbol), &focus, "");
    assert_eq!(by_symbol, [1, 4, 6, 100, 2, 5, 101, 3]);
    // 5 fired last, then 2, then the never-triggered ones newest first.
    assert_eq!(
        list(&sort(PaneSort::LastTriggered), &focus, ""),
        [5, 2, 6, 4, 3, 101, 100, 1]
    );
}

#[test]
fn log_rows_are_newest_first_and_filtered() {
    let (alerts, _) = fixture();
    let event = |id: u64, alert: &PriceAlert, at: i64| {
        let mut json = serde_json::to_value(&alerts[0]).unwrap();
        json = serde_json::json!({
            "id": id, "alert_id": alert.id, "asset": json["asset"], "observed_value": 1.0,
            "target": 1.0, "currency": json["currency"], "timestamp_ms": at,
            "quote_fingerprint": "f",
        });
        let mut event: AlertTriggerEvent = serde_json::from_value(json).unwrap();
        event.asset = alert.asset.clone();
        event
    };
    let history = vec![
        event(1, &alerts[0], 100),
        event(2, &alerts[1], 300),
        event(3, &alerts[4], 200),
    ];
    let none = PaneFocus::default();
    assert_eq!(
        log_rows(&history, &alerts, &AlertPanePrefs::default(), &none, ""),
        [2, 3, 1]
    );
    let btc = InstrumentId::new(DataSource::Binance, "BTCUSDT");
    let focus = PaneFocus {
        market: Some(&btc),
        timeframe: Some("1h"),
        ..Default::default()
    };
    let symbol = AlertPanePrefs {
        current_symbol: true,
        ..Default::default()
    };
    assert_eq!(log_rows(&history, &alerts, &symbol, &focus, ""), [1]);
    let interval = AlertPanePrefs {
        current_interval: true,
        ..Default::default()
    };
    assert_eq!(log_rows(&history, &alerts, &interval, &focus, ""), [3, 1]);
}

#[test]
fn bulk_lists() {
    let (alerts, scripts) = fixture();
    let muted = std::collections::HashSet::from([5]);
    assert_eq!(restartable(&alerts, &muted), [4, 6]);
    assert_eq!(pausable(&alerts), [1, 2, 3]);
    assert_eq!(deletable_inactive(&alerts), [4, 5, 6]);
    assert_eq!(restartable_scripts(&scripts), [101]);
    assert_eq!(pausable_scripts(&scripts), [100]);
    assert_eq!(deletable_inactive_scripts(&scripts), [101]);
}

#[test]
fn prefs_and_old_alerts_decode() {
    let prefs: AlertPanePrefs = serde_json::from_str("{}").unwrap();
    assert_eq!(prefs, AlertPanePrefs::default());
    assert!(prefs.columns.last_triggered && prefs.columns.logo);
    let round: AlertPanePrefs = serde_json::from_str(
        &serde_json::to_string(&AlertPanePrefs {
            sort: PaneSort::Symbol,
            ..prefs
        })
        .unwrap(),
    )
    .unwrap();
    assert_eq!(round.sort, PaneSort::Symbol);
    let (alerts, _) = fixture();
    let mut json = serde_json::to_value(&alerts[0]).unwrap();
    json.as_object_mut().unwrap().remove("timeframe");
    let old: PriceAlert = serde_json::from_value(json).unwrap();
    assert_eq!(old.timeframe, None);
}

#[test]
fn target_of_a_level_a_line_and_an_event() {
    use crate::model::alert::LineTarget;
    let level = price(1, "ETH", AlertState::Active, 1, Some("1h"));
    let target = target_of(&level, None, 10);
    assert_eq!(target.market.symbol, "ETHUSDT");
    assert_eq!(target.timeframe.as_deref(), Some("1h"));
    assert_eq!(target.focus, Focus::Level(1.0));

    let mut sloped = price(2, "BTC", AlertState::Active, 1, None);
    let mut line = LineTarget {
        a_time_ms: 1_000,
        a_price: 10.0,
        b_time_ms: 2_000,
        b_price: 20.0,
        extend_left: false,
        extend_right: false,
        follow_past_end: false,
        drawing_id: None,
    };
    sloped.condition = AlertCondition::CrossesLineAbove { line };
    // Not extended: the drawing's own span.
    assert_eq!(target_of(&sloped, None, 9_000).focus, Focus::Line(line));
    // Judged past its end: shown up to now, on the line.
    line.follow_past_end = true;
    sloped.condition = AlertCondition::CrossesLineAbove { line };
    let Focus::Line(shown) = target_of(&sloped, None, 3_000).focus else {
        panic!("a line");
    };
    assert_eq!((shown.b_time_ms, shown.b_price), (3_000, 30.0));
    assert_eq!((shown.a_time_ms, shown.a_price), (1_000, 10.0));
    // Before its end it is left alone.
    assert_eq!(target_of(&sloped, None, 1_500).focus, Focus::Line(line));

    let mut event = crate::model::alert::AlertTriggerEvent {
        id: 3,
        alert_id: 1,
        asset: level.asset.clone(),
        observed_value: 1.1,
        target: 1.0,
        unit: Default::default(),
        timestamp_ms: 777,
        quote_fingerprint: String::new(),
        origin: Default::default(),
        delivery: Default::default(),
        candle: None,
    };
    event.target = 5.0;
    assert_eq!(
        target_of(&level, Some(&event), 10).focus,
        Focus::Event {
            at_ms: 777,
            price: 5.0
        }
    );
}
