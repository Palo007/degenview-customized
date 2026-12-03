//! The session look drawn on a chart: the tint behind extended-hours bars and the countdown on the
//! last-price label, with what switches each off.

use super::canvas_tests::{Drawn, HOUR, Harness};
use super::*;
use crate::model::chart::session_view;
use crate::model::{ChartCanvas, SessionKind, SessionMode};
use crate::pine::time::trading_session::MarketSessions;
use crate::ui::chart::canvas::{CanvasStyle, ExtendedTint};
use eframe::egui::vec2;

/// Tuesday 2024-01-02 00:00 in New York (UTC-5 in January), in milliseconds.
const NEW_YORK_MIDNIGHT: i64 = 1_704_153_600_000 + 5 * HOUR;

fn hourly_bars(first_open: i64, count: usize) -> Vec<Kline> {
    (0..count)
        .map(|index| {
            let close = 100.0 + (index as f64 * 0.7).sin() * 6.0 + index as f64 * 0.1;
            let open_time = first_open + index as i64 * HOUR;
            Kline {
                open_time,
                close_time: open_time + HOUR - 1,
                open: close - 0.5,
                high: close + 1.0,
                low: close - 1.5,
                close,
                volume: 1_000.0 + index as f64,
            }
        })
        .collect()
}

/// Hourly bars whose last one is forming now.
fn bars_ending_now(count: usize) -> Vec<Kline> {
    let now = crate::clock::now_ms();
    let last_open = now - now.rem_euclid(HOUR);
    hourly_bars(last_open - (count as i64 - 1) * HOUR, count)
}

fn countdown_texts(drawn: &Drawn) -> Vec<&str> {
    drawn
        .texts
        .iter()
        .map(|(_, text, _)| text.as_str())
        .filter(|text| {
            matches!(text.len(), 5 | 8)
                && text.chars().all(|c| c.is_ascii_digit() || c == ':')
                && text.contains(':')
        })
        .collect()
}

fn countdown_harness(on: bool) -> Harness {
    let mut harness = Harness::new(ChartCanvas {
        bar_countdown: on,
        ..ChartCanvas::default()
    });
    harness.source = DataSource::TradingView;
    harness.candles = bars_ending_now(120);
    harness.card.set_pine_session(
        Some(MarketSessions::for_kind("crypto")),
        SessionMode::Regular,
    );
    harness
}

#[test]
fn the_countdown_shows_under_the_last_price_when_asked_on_a_live_streamed_chart() {
    let mut harness = countdown_harness(true);
    // The chart hands its card the countdown (tested on the workspace's chart); the card draws it.
    harness
        .card
        .set_countdown(Some(crate::model::chart::countdown::Countdown {
            close_ms: crate::clock::now_ms() + 1_234_000,
            remaining_ms: 1_234_000,
        }));
    let drawn = harness.draw().0;
    assert_eq!(countdown_texts(&drawn).len(), 1, "{:?}", drawn.texts);

    let mut off = countdown_harness(false);
    assert!(countdown_texts(&off.draw().0).is_empty(), "off by default");
}

#[test]
fn no_countdown_in_replay_on_a_source_without_a_feed_or_for_a_stale_bar() {
    let mut replay = countdown_harness(true);
    replay.replay_active = true;
    assert!(countdown_texts(&replay.draw().0).is_empty(), "replay");

    let mut polled = countdown_harness(true);
    polled.source = DataSource::Yahoo;
    assert!(countdown_texts(&polled.draw().0).is_empty(), "no feed");

    let mut stale = countdown_harness(true);
    stale.candles = hourly_bars(NEW_YORK_MIDNIGHT, 120);
    assert!(countdown_texts(&stale.draw().0).is_empty(), "stale");
}

fn tint_harness(mode: SessionMode, tint: bool, sessions: bool) -> (Harness, Option<ExtendedTint>) {
    let canvas = ChartCanvas {
        extended_tint: tint,
        ..ChartCanvas::default()
    };
    let colour = CanvasStyle::resolve(&canvas).extended_tint;
    let mut harness = Harness::new(canvas);
    harness.candles = hourly_bars(NEW_YORK_MIDNIGHT, 72);
    harness
        .card
        .set_pine_session(sessions.then(|| MarketSessions::for_kind("stock")), mode);
    (harness, colour)
}

/// How many rects carry each wash: (pre-market, after hours).
fn tinted(drawn: &Drawn, tint: Option<ExtendedTint>) -> (usize, usize) {
    tint.map_or((0, 0), |tint| {
        let count = |colour| {
            drawn
                .rects
                .iter()
                .filter(|(_, fill)| *fill == colour)
                .count()
        };
        (count(tint.pre_market), count(tint.after_hours))
    })
}

#[test]
fn extended_hours_bars_get_a_tint_on_an_extended_chart_with_the_tint_on() {
    let (mut harness, colour) = tint_harness(SessionMode::Extended, true, true);
    let drawn = harness.draw().0;
    let (pre, post) = tinted(&drawn, colour);
    assert!(
        pre >= 1 && post >= 1,
        "pre-market and after-hours of a day: {pre} {post}"
    );
    let plot = harness.card.probe.expect("a frame was drawn").plot;
    let colours = colour.map(|tint| [tint.pre_market, tint.after_hours]);
    for (rect, fill) in &drawn.rects {
        if colours.is_some_and(|colours| colours.contains(fill)) {
            assert_eq!((rect.top(), rect.bottom()), (plot.top(), plot.bottom()));
        }
    }
}

#[test]
fn nothing_is_tinted_in_regular_hours_with_the_tint_off_or_without_session_windows() {
    for (mode, tint, sessions) in [
        (SessionMode::Regular, true, true),
        (SessionMode::Extended, false, true),
        (SessionMode::Extended, true, false),
    ] {
        let (mut harness, colour) = tint_harness(mode, tint, sessions);
        let drawn = harness.draw().0;
        let neutral = CanvasStyle::resolve(&ChartCanvas::default()).extended_tint;
        assert_eq!(tinted(&drawn, colour), (0, 0), "{mode:?} {tint} {sessions}");
        assert_eq!(
            tinted(&drawn, neutral),
            (0, 0),
            "{mode:?} {tint} {sessions}"
        );
    }
}

fn overnight_sessions() -> MarketSessions {
    MarketSessions::for_kind("stock")
        .with_overnight("2000-0400")
        .unwrap()
}

#[test]
fn overnight_bars_get_the_overnight_wash_only_on_a_chart_that_knows_the_night() {
    let canvas = ChartCanvas::default();
    let tint = CanvasStyle::resolve(&canvas).extended_tint.unwrap();
    let overnight_rects = |sessions: MarketSessions| {
        let mut harness = Harness::new(canvas);
        harness.candles = hourly_bars(NEW_YORK_MIDNIGHT, 72);
        harness
            .card
            .set_pine_session(Some(sessions), SessionMode::Extended);
        let drawn = harness.draw().0;
        drawn
            .rects
            .iter()
            .filter(|(_, fill)| *fill == tint.overnight)
            .count()
    };
    assert!(overnight_rects(overnight_sessions()) >= 1);
    assert_eq!(overnight_rects(MarketSessions::for_kind("stock")), 0);
    assert_ne!(tint.overnight, tint.pre_market);
    assert_ne!(tint.overnight, tint.after_hours);
}

#[test]
fn the_last_price_label_carries_an_overnight_tag_while_the_last_bar_is_overnight() {
    let overnight_tags = |last_hour: i64, mode: SessionMode| {
        let mut harness = Harness::new(ChartCanvas::default());
        // Hourly bars ending at the given New York hour of the day after the first.
        harness.candles = hourly_bars(NEW_YORK_MIDNIGHT + (last_hour - 59) * HOUR, 60);
        harness
            .card
            .set_pine_session(Some(overnight_sessions()), mode);
        let drawn = harness.draw().0;
        drawn
            .texts
            .iter()
            .filter(|(_, text, _)| text == "Overnight")
            .count()
    };
    assert_eq!(overnight_tags(24 + 22, SessionMode::Extended), 1, "22:00");
    assert_eq!(overnight_tags(24 + 11, SessionMode::Extended), 0, "11:00");
    assert_eq!(overnight_tags(24 + 22, SessionMode::Regular), 0, "regular");
}

#[test]
fn the_tint_follows_the_bars_the_session_view_names() {
    let sessions = MarketSessions::for_kind("stock");
    let bars = hourly_bars(NEW_YORK_MIDNIGHT, 24);
    let bands: Vec<_> =
        session_view::extended_bands(&sessions, bars.iter().map(|bar| bar.open_time))
            .into_iter()
            .map(|band| (band.kind, band.bars))
            .collect();
    assert_eq!(
        bands,
        vec![(SessionKind::Pre, 4..10), (SessionKind::Post, 16..20)]
    );
}

/// A live Extended chart with the tint and the countdown on, to look at by hand:
/// `DEGENVIEW_GALLERY_DIR=<dir> cargo test --lib gallery_of_the_session_look -- --ignored`.
#[test]
#[ignore = "writes pictures; run by hand"]
fn gallery_of_the_session_look() {
    use crate::ui::drawing::layer::DrawingFrame;
    use crate::ui::render_tests::{Screen, gallery_dir};
    if gallery_dir().is_none() {
        return;
    }
    let candles = bars_ending_now(160);
    let size = vec2(760.0, 400.0);
    for (name, canvas) in [
        (
            "session-extended",
            ChartCanvas {
                bar_countdown: true,
                ..ChartCanvas::default()
            },
        ),
        ("session-extended-no-tint", {
            ChartCanvas {
                extended_tint: false,
                bar_countdown: true,
                ..ChartCanvas::default()
            }
        }),
    ] {
        let mut screen = Screen::new(size);
        let mut card = ChartCard::default();
        card.appearance_mut().canvas = canvas;
        card.set_timeframe(Timeframe::HOUR_1);
        card.set_pine_session(
            Some(
                MarketSessions::for_kind("stock")
                    .with_overnight("2000-0400")
                    .expect("a night window"),
            ),
            SessionMode::Extended,
        );
        let mut last = None;
        for _ in 0..6 {
            last = Some(screen.run(Vec::new(), |ui| {
                let mut drawing = DrawingFrame::new(&[], crate::model::Tool::Cursor, None, 1)
                    .with_view(Timeframe::HOUR_1, false);
                let mut replay = ReplayChartFrame {
                    selecting: false,
                    active: false,
                    picked_ms: None,
                    picked_range: None,
                };
                card.body(
                    ui,
                    "AAPL",
                    &candles,
                    false,
                    None,
                    PriceScaleMode::Regular,
                    DataSource::TradingView,
                    &IndicatorConfig::default(),
                    None,
                    1,
                    &mut drawing,
                    &mut replay,
                );
            }));
        }
        screen.save(name, last.expect("a frame was drawn"));
    }
}
