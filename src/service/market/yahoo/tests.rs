use super::parse::{Hit, parse_chart, parse_chart_sessions, parse_search};
use super::window::{self, DAY_MS};
use super::*;

const MINUTE_MS: i64 = 60_000;

fn bar(open_time: i64) -> Kline {
    Kline {
        open_time,
        close_time: open_time + MINUTE_MS - 1,
        open: 1.0,
        high: 2.0,
        low: 0.5,
        close: 1.5,
        volume: 1.0,
    }
}

fn chart(timestamps: &str, quote: &str, meta: &str) -> String {
    format!(
        r#"{{"chart":{{"result":[{{"meta":{meta},"timestamp":{timestamps},"indicators":{{"quote":[{quote}]}}}}],"error":null}}}}"#
    )
}

#[test]
fn rows_with_missing_prices_are_dropped_and_a_missing_volume_is_zero() {
    let body = chart(
        "[1700000000,1700003600,1700007200,1700010800]",
        r#"{"open":[1.0,null,3.0,4.0],"high":[2.0,null,3.5,4.5],"low":[0.5,null,2.5,3.5],
            "close":[1.5,null,null,4.2],"volume":[100,null,5,null]}"#,
        "{}",
    );
    let bars = parse_chart(&body, Timeframe::HOUR_1).expect("bars");
    assert_eq!(bars.len(), 2);
    assert_eq!(bars[0].open_time, 1_700_000_000_000);
    assert_eq!(bars[0].close_time, 1_700_000_000_000 + 3_600_000 - 1);
    assert_eq!(bars[0].volume, 100.0);
    assert_eq!(bars[1].open_time, 1_700_010_800_000);
    assert_eq!((bars[1].close, bars[1].volume), (4.2, 0.0));
}

#[test]
fn an_answer_without_a_result_is_empty() {
    let body = r#"{"chart":{"result":null,"error":null}}"#;
    assert!(
        parse_chart(body, Timeframe::DAY_1)
            .expect("empty")
            .is_empty()
    );
    let body = r#"{"chart":{"result":[{"meta":{}}],"error":null}}"#;
    assert!(
        parse_chart(body, Timeframe::DAY_1)
            .expect("empty")
            .is_empty()
    );
}

#[test]
fn an_empty_window_is_not_an_error() {
    let body = r#"{"chart":{"result":null,"error":{"code":"Bad Request",
        "description":"Data doesn't exist for startDate = 100, endDate = 200"}}}"#;
    assert!(
        parse_chart(body, Timeframe::DAY_1)
            .expect("empty")
            .is_empty()
    );
}

#[test]
fn other_errors_carry_yahoos_words() {
    let body = r#"{"chart":{"result":null,"error":{"code":"Not Found",
        "description":"No data found, symbol may be delisted"}}}"#;
    assert!(
        parse_chart(body, Timeframe::DAY_1)
            .expect("empty")
            .is_empty()
    );
    let body = r#"{"chart":{"result":null,"error":{"code":"Not Found","description":"Nope"}}}"#;
    let error = parse_chart(body, Timeframe::DAY_1).expect_err("unlisted");
    assert_eq!(
        error.to_string(),
        "Yahoo Finance does not list this symbol."
    );
    let body =
        r#"{"chart":{"result":null,"error":{"code":"Bad Request","description":"Invalid input"}}}"#;
    let error = parse_chart(body, Timeframe::DAY_1).expect_err("refused");
    assert_eq!(error.to_string(), "Yahoo Finance: Invalid input");
    assert!(parse_chart("[", Timeframe::DAY_1).is_err());
}

#[test]
fn a_daily_bar_opens_at_its_exchanges_local_midnight_in_utc() {
    // 2023-11-14 14:30 UTC is 09:30 in New York (UTC-5): that session is 2023-11-14.
    let body = chart(
        "[1699972200]",
        r#"{"open":[1],"high":[2],"low":[0.5],"close":[1.5],"volume":[9]}"#,
        r#"{"gmtoffset":-18000}"#,
    );
    let bars = parse_chart(&body, Timeframe::DAY_1).expect("bars");
    assert_eq!(bars[0].open_time, 1_699_920_000_000);
    assert_eq!(bars[0].close_time, 1_699_920_000_000 + DAY_MS - 1);
    // Sydney opens at 23:00 UTC the evening before (UTC+11).
    let body = chart(
        "[1699916400]",
        r#"{"open":[1],"high":[2],"low":[0.5],"close":[1.5],"volume":[9]}"#,
        r#"{"gmtoffset":39600}"#,
    );
    let bars = parse_chart(&body, Timeframe::DAY_1).expect("bars");
    assert_eq!(bars[0].open_time, 1_699_920_000_000);
}

#[test]
fn a_weekly_bar_opens_on_the_monday_and_a_monthly_on_the_first() {
    // A Wednesday 2023-11-15 14:30 UTC and a Friday 2023-09-01.
    let quote = r#"{"open":[1],"high":[2],"low":[0.5],"close":[1.5],"volume":[9]}"#;
    let week = parse_chart(&chart("[1700058600]", quote, "{}"), Timeframe::WEEK_1).expect("bars");
    assert_eq!(week[0].open_time, 1_699_833_600_000); // Monday 2023-11-13.
    assert_eq!(week[0].close_time, week[0].open_time + 7 * DAY_MS - 1);
    let month = parse_chart(&chart("[1693575000]", quote, "{}"), Timeframe::MONTH_1).expect("bars");
    assert_eq!(month[0].open_time, 1_693_526_400_000); // 2023-09-01.
    assert_eq!(month[0].close_time, 1_696_118_400_000 - 1); // Before 2023-10-01.
}

#[test]
fn weekly_requests_start_on_a_monday() {
    // Friday 2021-01-01 00:00 UTC.
    let friday = 1_609_459_200_000;
    let (start, end) = window::period_secs(Timeframe::WEEK_1, friday, friday + 30 * DAY_MS);
    assert_eq!(start, 1_609_113_600); // Monday 2020-12-28 00:00 UTC.
    assert_eq!((start / 86_400 + 3) % 7, 0);
    assert_eq!(end, (friday + 30 * DAY_MS) / 1_000);
}

#[test]
fn daily_requests_read_past_both_edges() {
    let (start, end) = window::period_secs(Timeframe::DAY_1, 10 * DAY_MS, 20 * DAY_MS);
    assert_eq!(start, 9 * 86_400);
    assert_eq!(end, 22 * 86_400);
    let (start, end) = window::period_secs(Timeframe::MINUTE_5, 10 * DAY_MS, 20 * DAY_MS);
    assert_eq!((start, end), (10 * 86_400, 20 * 86_400));
}

#[test]
fn only_the_native_lengths_have_a_token() {
    let tokens: Vec<_> = ["1m", "5m", "15m", "30m", "1h", "1D", "1W", "1M"]
        .iter()
        .map(|label| window::token(Timeframe::parse(label).expect("timeframe")))
        .collect();
    assert_eq!(
        tokens,
        [
            Some("1m"),
            Some("5m"),
            Some("15m"),
            Some("30m"),
            Some("60m"),
            Some("1d"),
            Some("1wk"),
            Some("1mo")
        ]
    );
    for label in ["2m", "4h", "2D", "3M", "1Y"] {
        assert_eq!(
            window::token(Timeframe::parse(label).expect("timeframe")),
            None
        );
    }
}

#[test]
fn a_timeframe_yahoo_lacks_is_an_unsupported_interval() {
    let error = YAHOO
        .fetch_klines("AAPL", Timeframe::parse("4h").expect("4h"), 10)
        .expect_err("not native");
    assert!(error.is_unsupported_interval());
    let error = YAHOO
        .fetch_klines_range("AAPL", Timeframe::parse("3M").expect("3M"), 0, 1, 10)
        .expect_err("not native");
    assert!(error.is_unsupported_interval());
}

#[test]
fn retention_and_windows_follow_yahoos_limits() {
    assert_eq!(window::retention_ms(Timeframe::MINUTE_1), Some(30 * DAY_MS));
    assert_eq!(window::retention_ms(Timeframe::MINUTE_5), Some(59 * DAY_MS));
    assert_eq!(window::retention_ms(Timeframe::HOUR_1), Some(729 * DAY_MS));
    assert_eq!(window::retention_ms(Timeframe::DAY_1), None);
    // 1m is asked a week at a time, however many bars.
    assert_eq!(window::window_ms(Timeframe::MINUTE_1, 100_000), 7 * DAY_MS);
    // A tail refresh still reaches back over a weekend.
    assert!(window::window_ms(Timeframe::HOUR_1, 4) >= 7 * DAY_MS);
    assert!(window::window_ms(Timeframe::DAY_1, 500) > 500 * DAY_MS);
}

#[test]
fn paging_goes_back_until_the_count_is_met() {
    let mut asked = Vec::new();
    let bars = window::page_back(0, 100 * MINUTE_MS, 10 * MINUTE_MS, 25, |from, to| {
        asked.push((from, to));
        Ok((from / MINUTE_MS..to / MINUTE_MS)
            .map(|minute| bar(minute * MINUTE_MS))
            .collect())
    })
    .expect("bars");
    assert_eq!(bars.len(), 25);
    assert_eq!(bars.last().map(|b| b.open_time), Some(99 * MINUTE_MS));
    assert_eq!(bars.first().map(|b| b.open_time), Some(75 * MINUTE_MS));
    assert_eq!(asked.len(), 3);
    assert_eq!(asked[0], (90 * MINUTE_MS, 100 * MINUTE_MS));
}

#[test]
fn paging_stops_after_two_empty_windows_and_at_the_start() {
    let mut calls = 0;
    let bars = window::page_back(0, 1_000 * MINUTE_MS, 10 * MINUTE_MS, 50, |_, _| {
        calls += 1;
        Ok(Vec::new())
    })
    .expect("empty");
    assert!(bars.is_empty());
    assert_eq!(calls, 2);

    let mut calls = 0;
    let bars = window::page_back(
        95 * MINUTE_MS,
        100 * MINUTE_MS,
        10 * MINUTE_MS,
        50,
        |from, to| {
            calls += 1;
            Ok((from / MINUTE_MS..to / MINUTE_MS)
                .map(|minute| bar(minute * MINUTE_MS))
                .collect())
        },
    )
    .expect("bars");
    assert_eq!((bars.len(), calls), (5, 1));
}

#[test]
fn paging_keeps_only_bars_inside_each_window_and_surfaces_errors() {
    // A source that answers more than was asked for (read past the edges) adds no duplicates.
    let bars = window::page_back(0, 20 * MINUTE_MS, 10 * MINUTE_MS, 100, |_, _| {
        Ok((0..30).map(|minute| bar(minute * MINUTE_MS)).collect())
    })
    .expect("bars");
    assert_eq!(bars.len(), 20);
    assert!(
        bars.windows(2)
            .all(|pair| pair[0].open_time < pair[1].open_time)
    );

    let error = window::page_back(0, 20 * MINUTE_MS, 10 * MINUTE_MS, 100, |_, _| {
        Err(ProviderError::other("boom"))
    })
    .expect_err("failed");
    assert_eq!(error.to_string(), "boom");
}

#[test]
fn search_hits_keep_yahoos_order_and_prefer_the_long_name() {
    let body = r#"{"quotes":[
        {"symbol":"AAPL","shortname":"Apple Inc.","longname":"Apple Inc.","exchange":"NMS","quoteType":"EQUITY","exchDisp":"NASDAQ"},
        {"symbol":"APC.F","shortname":"APPLE INC"},
        {"shortname":"No symbol"},
        {"symbol":"^GSPC","quoteType":"INDEX"}
    ],"news":[]}"#;
    let hits = parse_search(body).expect("hits");
    assert_eq!(
        hits,
        vec![
            Hit {
                symbol: "AAPL".into(),
                name: "Apple Inc.".into()
            },
            Hit {
                symbol: "APC.F".into(),
                name: "APPLE INC".into()
            },
            Hit {
                symbol: "^GSPC".into(),
                name: String::new()
            },
        ]
    );
    assert!(parse_search(r#"{"quotes":[]}"#).expect("none").is_empty());
    assert!(parse_search("{").is_err());
}

const AAPL_META: &str = r#"{"gmtoffset":-18000,"exchangeTimezoneName":"America/New_York",
    "currentTradingPeriod":{
      "pre":{"timezone":"EST","start":1700211600,"end":1700231400,"gmtoffset":-18000},
      "regular":{"timezone":"EST","start":1700231400,"end":1700254800,"gmtoffset":-18000},
      "post":{"timezone":"EST","start":1700254800,"end":1700269200,"gmtoffset":-18000}},
    "tradingPeriods":{
      "pre":[[{"timezone":"EST","start":1700211600,"end":1700231400,"gmtoffset":-18000}]],
      "regular":[[{"timezone":"EST","start":1700231400,"end":1700254800,"gmtoffset":-18000}]],
      "post":[[{"timezone":"EST","start":1700254800,"end":1700269200,"gmtoffset":-18000}]]}}"#;

fn aapl_sessions() -> MarketSessions {
    MarketSessions::from_windows(
        "America/New_York",
        "0930-1600:23456",
        Some("0400-0930:23456"),
        Some("1600-2000:23456"),
    )
    .unwrap()
}

#[test]
fn the_flag_follows_the_mode() {
    let regular = chart_url("AAPL", "5m", 1, 2, SessionMode::Regular);
    let extended = chart_url("AAPL", "5m", 1, 2, SessionMode::Extended);
    assert!(regular.contains("includePrePost=false"), "{regular}");
    assert!(extended.contains("includePrePost=true"), "{extended}");
}

#[test]
fn windows_come_from_the_trading_periods_of_the_meta() {
    let body = chart(
        "[1700000000]",
        r#"{"open":[1],"high":[2],"low":[0.5],"close":[1.5],"volume":[1]}"#,
        AAPL_META,
    );
    let (bars, sessions) = parse_chart_sessions(&body, Timeframe::MINUTE_5).unwrap();
    assert_eq!(bars.len(), 1);
    assert_eq!(sessions, Some(aapl_sessions()));
}

#[test]
fn the_current_period_serves_when_the_trading_periods_are_missing() {
    let value: serde_json::Value = serde_json::from_str(AAPL_META).unwrap();
    let mut meta = value.clone();
    meta.as_object_mut().unwrap().remove("tradingPeriods");
    assert_eq!(parse::parse_sessions(&meta), Some(aapl_sessions()));
}

#[test]
fn no_extended_period_or_zone_means_no_windows() {
    let mut meta: serde_json::Value = serde_json::from_str(AAPL_META).unwrap();
    for name in ["pre", "post"] {
        meta["tradingPeriods"].as_object_mut().unwrap().remove(name);
        meta["currentTradingPeriod"]
            .as_object_mut()
            .unwrap()
            .remove(name);
    }
    assert_eq!(parse::parse_sessions(&meta), None);
    let mut no_zone: serde_json::Value = serde_json::from_str(AAPL_META).unwrap();
    no_zone
        .as_object_mut()
        .unwrap()
        .remove("exchangeTimezoneName");
    assert_eq!(parse::parse_sessions(&no_zone), None);
}

#[test]
fn a_reply_with_no_extended_hours_leaves_an_extended_request_without_windows() {
    let mut meta: serde_json::Value = serde_json::from_str(AAPL_META).unwrap();
    meta["tradingPeriods"]
        .as_object_mut()
        .unwrap()
        .remove("pre");
    meta["tradingPeriods"]
        .as_object_mut()
        .unwrap()
        .remove("post");
    meta["currentTradingPeriod"]
        .as_object_mut()
        .unwrap()
        .remove("pre");
    meta["currentTradingPeriod"]
        .as_object_mut()
        .unwrap()
        .remove("post");
    let sessions = parse::parse_sessions(&meta);
    assert_eq!(
        crate::service::reported_sessions(SessionMode::Extended, sessions),
        None
    );
}

#[test]
#[ignore = "needs the network"]
fn live_aapl_hourly_newest_300() {
    let bars = YAHOO
        .fetch_klines("AAPL", Timeframe::HOUR_1, 300)
        .expect("AAPL 1h");
    assert_eq!(bars.len(), 300);
    assert!(
        bars.windows(2)
            .all(|pair| pair[0].open_time < pair[1].open_time)
    );
}

#[test]
#[ignore = "needs the network"]
fn live_gspc_daily_range() {
    let end = crate::service::now_ms();
    let bars = YAHOO
        .fetch_klines_range("^GSPC", Timeframe::DAY_1, end - 90 * DAY_MS, end, 500)
        .expect("^GSPC 1D");
    assert!(bars.len() > 40, "{} bars", bars.len());
    assert!(
        bars.iter()
            .all(|bar| bar.open_time >= end - 90 * DAY_MS && bar.open_time < end)
    );
}

#[test]
#[ignore = "needs the network"]
fn live_eurusd_five_minutes() {
    let bars = YAHOO
        .fetch_klines("EURUSD=X", Timeframe::MINUTE_5, 200)
        .expect("EURUSD=X 5m");
    assert!(!bars.is_empty());
}

#[test]
#[ignore = "needs the network"]
fn live_search_finds_apple() {
    let hits = YAHOO.search_tickers("apple").expect("search");
    assert!(hits.iter().any(|hit| hit.full_symbol == "AAPL"));
}
