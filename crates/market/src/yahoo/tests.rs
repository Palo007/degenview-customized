use super::parse::{Hit, parse_chart, parse_chart_sessions, parse_search};
use super::window::{self, DAY_MS};
use super::*;
use crate::ports::fakes::Rig;
use degenview_market_core::VenueSymbol;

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
    assert_eq!(error.kind, ErrorKind::UnknownSymbol);
    let body =
        r#"{"chart":{"result":null,"error":{"code":"Bad Request","description":"Invalid input"}}}"#;
    let error = parse_chart(body, Timeframe::DAY_1).expect_err("refused");
    assert_eq!(
        error.kind,
        ErrorKind::Refused(Some("Invalid input".to_owned()))
    );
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
        Err(ProviderError::refused(DataSource::Yahoo, "boom"))
    })
    .expect_err("failed");
    assert_eq!(error.kind, ErrorKind::Refused(Some("boom".to_owned())));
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

fn aapl_sessions() -> SessionWindows {
    SessionWindows {
        zone: "America/New_York".to_owned(),
        regular: "0930-1600:23456".to_owned(),
        pre: Some("0400-0930:23456".to_owned()),
        post: Some("1600-2000:23456".to_owned()),
    }
}

#[test]
fn the_flag_follows_the_mode() {
    let regular = chart_url("AAPL", "5m", 1, 2, false);
    let extended = chart_url("AAPL", "5m", 1, 2, true);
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
    assert_eq!(parse::parse_sessions(&meta), None);
}

const DAILY: &str = r#"{"chart":{"result":[{"meta":{"gmtoffset":-18000},
    "timestamp":[1794700000,1794786400],
    "indicators":{"quote":[{"open":[1,2],"high":[2,3],"low":[0.5,1.5],"close":[1.5,2.5],"volume":[9,8]}]}}],
    "error":null}}"#;

fn symbol(text: &str) -> VenueSymbol {
    VenueSymbol::new(DataSource::Yahoo, text)
}

#[test]
fn the_newest_candles_are_chart_requests_sent_with_yahoos_headers() {
    let rig = Rig::new();
    rig.http.on("/v8/finance/chart/AAPL?", DAILY);
    let yahoo = Yahoo::new(&rig.context());
    let bars = yahoo
        .fetch_candles(&CandleRequest::latest(&symbol("AAPL"), Timeframe::DAY_1, 2))
        .expect("bars");
    assert_eq!(bars.len(), 2);
    let sent = rig.http.sent();
    assert!(
        sent[0].url.contains("interval=1d&includePrePost=false"),
        "{}",
        sent[0].url
    );
    assert!(sent[0].headers.iter().any(|(name, _)| name == "User-Agent"));
}

#[test]
fn a_length_yahoo_lacks_is_folded_from_a_shorter_one() {
    let rig = Rig::new();
    for _ in 0..8 {
        rig.http.on(
            "/v8/finance/chart/AAPL?",
            "{\"chart\":{\"result\":null,\"error\":null}}",
        );
    }
    let yahoo = Yahoo::new(&rig.context());
    let error = yahoo
        .fetch_candles(&CandleRequest::latest(
            &symbol("AAPL"),
            Timeframe::HOUR_4,
            2,
        ))
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::NoData);
    assert!(
        rig.http.urls()[0].contains("interval=60m"),
        "{:?}",
        rig.http.urls()
    );
}

#[test]
fn an_extended_request_asks_for_pre_and_post_and_reports_the_hours() {
    let rig = Rig::new();
    let body = chart(
        "[1794800000]",
        r#"{"open":[1],"high":[2],"low":[0.5],"close":[1.5],"volume":[1]}"#,
        AAPL_META,
    );
    rig.http.on("/v8/finance/chart/AAPL?", &body);
    let yahoo = Yahoo::new(&rig.context());
    let (bars, sessions) = yahoo
        .fetch_with_sessions(
            &CandleRequest::latest(&symbol("AAPL"), Timeframe::MINUTE_5, 1),
            true,
        )
        .expect("bars");
    assert_eq!(bars.len(), 1);
    assert_eq!(sessions, Some(aapl_sessions()));
    assert!(rig.http.urls()[0].contains("includePrePost=true"));
    // A day or longer is always the regular session.
    rig.http.on("/v8/finance/chart/AAPL?", DAILY);
    yahoo
        .fetch_with_sessions(
            &CandleRequest::latest(&symbol("AAPL"), Timeframe::DAY_1, 1),
            true,
        )
        .expect("bars");
    assert!(rig.http.urls()[1].contains("includePrePost=false"));
}

#[test]
fn a_404_is_an_unknown_symbol_and_a_400_a_window_with_nothing_in_it() {
    let rig = Rig::new();
    rig.http
        .fail("/v8/finance/chart/ZZZZ?", http::Error::Status(404));
    let yahoo = Yahoo::new(&rig.context());
    let error = yahoo
        .fetch_candles(&CandleRequest::latest(&symbol("ZZZZ"), Timeframe::DAY_1, 2))
        .unwrap_err();
    assert_eq!(error.kind, ErrorKind::UnknownSymbol);
    let (start, end) = (Rig::NOON - 30 * DAY_MS, Rig::NOON);
    rig.http
        .fail("/v8/finance/chart/AAPL?", http::Error::Status(400));
    rig.http
        .fail("/v8/finance/chart/AAPL?", http::Error::Status(400));
    let bars = yahoo
        .fetch_candles(&CandleRequest::between(
            &symbol("AAPL"),
            Timeframe::DAY_1,
            start,
            end,
            10,
        ))
        .expect("empty");
    assert!(bars.is_empty());
}

#[test]
fn search_keeps_yahoos_order_names_each_hit_and_falls_back_to_an_exact_ticker() {
    let rig = Rig::new();
    rig.http.on(
        "/v1/finance/search?q=apple",
        r#"{"quotes":[{"symbol":"AAPL","longname":"Apple Inc."},{"symbol":"APC.F"}]}"#,
    );
    let yahoo = Yahoo::new(&rig.context());
    let found = yahoo.search_tickers("apple").expect("hits");
    let symbols: Vec<_> = found
        .hits
        .iter()
        .map(|hit| hit.full_symbol.as_str())
        .collect();
    assert_eq!(symbols, ["AAPL", "APC.F"]);
    assert_eq!(
        found.hits[0].symbol,
        format!("AAPL{NAME_SEPARATOR}Apple Inc.")
    );
    assert_eq!(found.hits[1].symbol, "APC.F");

    rig.http
        .on("/v1/finance/search?q=%5Egspc", r#"{"quotes":[]}"#);
    rig.http.on("/v8/finance/chart/%5EGSPC?", DAILY);
    let found = yahoo.search_tickers("^gspc").expect("exact");
    assert_eq!(found.hits.len(), 1);
    assert_eq!(found.hits[0].full_symbol, "^GSPC");
    assert!(yahoo.search_tickers("  ").expect("blank").hits.is_empty());
}

// MARK: Watchlist quotes

const QUOTE_CHART: &str = r#"{"chart":{"result":[{"meta":{"regularMarketPrice":190.5,
  "chartPreviousClose":180.0,"regularMarketTime":1700000000,"regularMarketVolume":1234567},
  "timestamp":[1699300000,1699386400,1699900000,1699986400],
  "indicators":{"quote":[{"close":[181.0,182.0,null,188.0]}]}}],"error":null}}"#;

#[test]
fn a_quote_is_the_price_and_the_close_before_the_current_session() {
    use super::quotes::parse_chart_quote;
    // The last bar starts 13 600 s before the quote: the same session.
    let quote = parse_chart_quote(QUOTE_CHART).unwrap();
    assert_eq!(quote.price, 190.5);
    assert_eq!(quote.previous_day_price, Some(182.0));
    assert_eq!(quote.volume_24h, Some(1_234_567.0));
    assert_eq!(quote.timestamp_ms, Some(1_700_000_000_000));
}

#[test]
fn a_quote_of_a_later_day_takes_the_last_close_as_the_previous_one() {
    use super::quotes::parse_chart_quote;
    let body = QUOTE_CHART.replace("1700000000", "1700200000");
    assert_eq!(
        parse_chart_quote(&body).unwrap().previous_day_price,
        Some(188.0)
    );
}

#[test]
fn a_quote_without_bars_falls_back_to_the_chart_previous_close() {
    use super::quotes::parse_chart_quote;
    let body = r#"{"chart":{"result":[{"meta":{"regularMarketPrice":5.0,
      "chartPreviousClose":4.0},"indicators":{"quote":[{}]}}]}}"#;
    let quote = parse_chart_quote(body).unwrap();
    assert_eq!(quote.previous_day_price, Some(4.0));
    assert_eq!(quote.timestamp_ms, None);
}

#[test]
fn refusals_and_junk_give_no_quote() {
    use super::quotes::parse_chart_quote;
    assert!(
        parse_chart_quote(
            r#"{"chart":{"result":null,"error":{"code":"Not Found","description":"x"}}}"#
        )
        .is_none()
    );
    assert!(parse_chart_quote("not json").is_none());
    assert!(
        parse_chart_quote(r#"{"chart":{"result":[{"meta":{"regularMarketPrice":0}}]}}"#).is_none()
    );
}

#[test]
fn a_round_of_quotes_asks_one_chart_per_market_and_sorts_the_answers() {
    use crate::venue::quotes::{QuoteRequest, QuoteSource};
    use degenview_market_core::exchange::Market;
    let rig = Rig::new();
    rig.http.on("/v8/finance/chart/AAPL?", QUOTE_CHART);
    rig.http
        .fail("/v8/finance/chart/ZZZZ?", http::Error::Status(404));
    let yahoo = Yahoo::new(&rig.context());
    let requests = [
        QuoteRequest::plain(DataSource::Yahoo, "AAPL"),
        QuoteRequest::plain(DataSource::Yahoo, "ZZZZ"),
    ];
    let outcome = yahoo
        .fetch_quotes(Market::Spot, &requests)
        .expect("a round")
        .outcome;
    assert_eq!(outcome.quotes["AAPL"].price, 190.5);
    assert!(outcome.rejected.contains("ZZZZ"));
    assert!(outcome.failed.is_empty());
}
