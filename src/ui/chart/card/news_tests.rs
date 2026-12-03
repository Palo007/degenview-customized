//! News notes on a candle chart, the way a snapshot paints them: pills with badges and a leader,
//! stacked where they meet, and one open card. Pictures for a person to look at:
//! `DEGENVIEW_GALLERY_DIR=<dir> cargo test --lib gallery_of_news_notes -- --ignored`.

use super::*;
use crate::model::annotation::news_note::{NewsNote, NewsSource};
use crate::model::{Anchor, Drawing};
use crate::service::annotation::favicon::{self, Icon};
use crate::ui::theme::AppTheme;
use eframe::egui::vec2;
use std::sync::Arc;

const DAY: i64 = 86_400_000;

fn daily_bars(count: usize) -> Vec<Kline> {
    let first = 1_760_000_000_000 - 1_760_000_000_000 % DAY;
    (0..count)
        .map(|index| {
            let wave = (index as f64 * 0.35).sin() * 9.0 + index as f64 * 0.25;
            let close = 100.0 + wave;
            let open_time = first + index as i64 * DAY;
            Kline {
                open_time,
                close_time: open_time + DAY - 1,
                open: close - 0.8 + (index as f64 * 1.7).cos(),
                high: close + 2.2,
                low: close - 2.4,
                close,
                volume: 1_000.0,
            }
        })
        .collect()
}

fn icon(color: [u8; 4]) -> Icon {
    let image = image::RgbaImage::from_pixel(32, 32, image::Rgba(color));
    let mut out = std::io::Cursor::new(Vec::new());
    image.write_to(&mut out, image::ImageFormat::Png).unwrap();
    Icon::Ready(Arc::new(out.into_inner()))
}

fn source(host: &str, title: &str, site: &str) -> NewsSource {
    NewsSource::new(title, &format!("https://{host}/markets/story"), site).unwrap()
}

fn drawings(bars: &[Kline]) -> Vec<Drawing> {
    let at = |index: usize, high: bool| Anchor {
        time_ms: bars[index].open_time,
        price: if high {
            bars[index].high
        } else {
            bars[index].low
        },
    };
    let notes = [
        (
            50,
            true,
            NewsNote::new(
                "Oct 20: tariff pause lifts risk, +3.1%",
                "Washington said it would pause the new tariffs for ninety days. Equities and crypto rallied together as traders priced out the worst case.",
                vec![
                    source(
                        "www.reuters.com",
                        "US pauses tariffs for 90 days",
                        "Reuters",
                    ),
                    source(
                        "www.bloomberg.com",
                        "Markets rip on tariff pause",
                        "Bloomberg",
                    ),
                    source(
                        "www.ft.com",
                        "Trade truce calms investors",
                        "Financial Times",
                    ),
                ],
                0.7,
            ),
        ),
        (
            52,
            true,
            NewsNote::new(
                "Oct 22: CPI in line, flat day",
                "Consumer prices matched forecasts, so the move faded by the close.",
                vec![source("www.cnbc.com", "CPI meets estimates", "CNBC")],
                0.0,
            ),
        ),
        (
            66,
            false,
            NewsNote::new(
                "Nov 05: exchange outage, -4.2%",
                "A major venue halted trading for two hours; the dip was bought back within the session.",
                vec![
                    source("www.coindesk.com", "Exchange halts trading", "CoinDesk"),
                    source("www.theblock.co", "Outage rattles traders", "The Block"),
                ],
                -0.6,
            ),
        ),
        (
            68,
            false,
            NewsNote::new(
                "Nov 07: regulator opens a probe, -1.8%",
                "",
                vec![source("www.wsj.com", "Regulator opens probe", "WSJ")],
                -0.4,
            ),
        ),
    ];
    notes
        .into_iter()
        .enumerate()
        .map(|(n, (index, high, note))| {
            Drawing::news(n as u64 + 1, at(index, high), note.unwrap()).unwrap()
        })
        .collect()
}

#[test]
#[ignore = "writes pictures; run by hand"]
fn gallery_of_news_notes() {
    use crate::ui::render_tests::{Screen, gallery_dir};
    if gallery_dir().is_none() {
        return;
    }
    for (host, color) in [
        ("www.reuters.com", [255, 128, 0, 255]),
        ("www.bloomberg.com", [60, 60, 70, 255]),
        ("www.ft.com", [250, 225, 205, 255]),
        ("www.coindesk.com", [40, 150, 90, 255]),
    ] {
        favicon::seed(host, icon(color));
    }
    let bars = daily_bars(100);
    let size = vec2(900.0, 440.0);
    // Collapsed pills, pills the user dragged away (their leaders stretch), and cards that
    // replaced their pill in place.
    for (name, theme, open, dragged) in [
        ("news-light", AppTheme::Light, vec![], false),
        ("news-dark", AppTheme::Dark, vec![], false),
        ("news-dragged-light", AppTheme::Light, vec![], true),
        ("news-dragged-dark", AppTheme::Dark, vec![], true),
        ("news-expanded-light", AppTheme::Light, vec![1_u64], false),
        ("news-expanded-dark", AppTheme::Dark, vec![1], false),
        ("news-expanded-dragged-dark", AppTheme::Dark, vec![2], true),
        ("news-dark-bearish-card", AppTheme::Dark, vec![3], false),
    ] {
        let mut screen = Screen::new(size);
        crate::ui::theme::apply(&screen.ctx, theme);
        let mut card = ChartCard::default();
        card.set_timeframe(Timeframe::DAY_1);
        let mut drawings = drawings(&bars);
        if dragged {
            for (id, index, price) in [(2_u64, 40_usize, 128.0), (4, 70, 96.0)] {
                let drawing = drawings.iter_mut().find(|d| d.id() == id).unwrap();
                if let Some(crate::model::Geometry::News { note, .. }) = drawing.geometry_mut() {
                    note.label = Some(Anchor {
                        time_ms: bars[index].open_time,
                        price,
                    });
                }
            }
        }
        let indicators = IndicatorConfig::default();
        let mut last = None;
        for _ in 0..5 {
            last = Some(screen.run(Vec::new(), |ui| {
                let rect = ui.max_rect();
                let input = SnapshotInput {
                    symbol: "BTCUSDT",
                    source: DataSource::Binance,
                    candles: &bars,
                    scale_mode: PriceScaleMode::Regular,
                    indicators: &indicators,
                    drawings: &drawings,
                    open_notes: &open,
                    images: None,
                    hide_all_drawings: false,
                    replay_active: false,
                    include_trading: false,
                    frame: SnapshotFrame::default(),
                    countdown: None,
                    extended: None,
                };
                card.paint_snapshot(&ui.painter_at(rect), rect, &input)
                    .expect("a chart to paint");
            }));
        }
        screen.save(name, last.expect("a frame was drawn"));
    }
}
