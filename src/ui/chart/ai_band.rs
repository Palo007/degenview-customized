//! The band a chart shows over the range an "Explain range" chat is working on: a translucent
//! stretch of the plot, a small header with the chat's name and what it is doing, and, when the run
//! failed, a "Failed · Retry" link. Neutral and flat: ink tones only, no accent colour, no shadow.
//!
//! The layout is a pure function of the plot, the band's two x positions and a text measure, so the
//! painter and the pointer read the same rectangles, and a test can check them without a window.

use crate::ui::theme;
use eframe::egui::{self, Align2, Color32, CursorIcon, FontId, Painter, Pos2, Rect, Stroke, Vec2};

/// The progress lines the header shows.
pub const MAX_LINES: usize = 3;
/// What the link of a failed run says.
pub const FAILED_LINK: &str = "Failed \u{b7} Retry";

const HEADER_WIDTH: f32 = 260.0;
const MARGIN: f32 = 6.0;
const PADDING: f32 = 8.0;
const ROW: f32 = 16.0;
const TEXT_SIZE: f32 = 11.0;

/// What a chart is told to show for a run: the range, the chat's name and its latest progress.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AiRunBand {
    pub from_ms: i64,
    pub to_ms: i64,
    pub title: String,
    /// The last few things the run did, oldest first (at most [MAX_LINES] are shown).
    pub lines: Vec<String>,
    /// The run failed: the header offers a retry instead of the progress.
    pub failed: bool,
}

/// Where the parts of a band lie on the plot.
#[derive(Clone, Debug, PartialEq)]
pub struct BandLayout {
    /// The shaded stretch: the band's columns, over the whole height of the plot.
    pub band: Rect,
    pub header: Rect,
    pub title: Rect,
    /// The progress rows under the title; none for a failed run.
    pub rows: Vec<Rect>,
    /// The link of a failed run.
    pub retry: Option<Rect>,
}

/// Lays the band out between screen columns `from_x` and `to_x` of `plot`. None when no part of
/// it is on the plot. `measure` is the width of a text, for the link's hit box.
pub fn layout(
    plot: Rect,
    top_inset: f32,
    (from_x, to_x): (f32, f32),
    band: &AiRunBand,
    measure: &dyn Fn(&str) -> f32,
) -> Option<BandLayout> {
    let (left, right) = (
        from_x.min(to_x).max(plot.left()),
        from_x.max(to_x).min(plot.right()),
    );
    if right <= left {
        return None;
    }
    let shaded = Rect::from_min_max(Pos2::new(left, plot.top()), Pos2::new(right, plot.bottom()));
    let width = HEADER_WIDTH.min((plot.width() - 2.0 * MARGIN).max(0.0));
    let x = (left + MARGIN)
        .min(plot.right() - MARGIN - width)
        .max(plot.left() + MARGIN);
    let top = plot.top() + top_inset + MARGIN;
    let shown = if band.failed {
        1
    } else {
        band.lines.len().min(MAX_LINES)
    };
    let height = 2.0 * PADDING + ROW * (1 + shown) as f32;
    let header = Rect::from_min_size(Pos2::new(x, top), Vec2::new(width, height));
    let row = |index: usize| {
        Rect::from_min_size(
            Pos2::new(
                header.left() + PADDING,
                header.top() + PADDING + ROW * index as f32,
            ),
            Vec2::new((width - 2.0 * PADDING).max(0.0), ROW),
        )
    };
    let retry = band.failed.then(|| {
        let mut link = row(1);
        link.set_width(measure(FAILED_LINK).min(link.width()));
        link
    });
    Some(BandLayout {
        band: shaded,
        header,
        title: row(0),
        rows: if band.failed {
            Vec::new()
        } else {
            (1..=shown).map(row).collect()
        },
        retry,
    })
}

/// `text` cut with an ellipsis until it is no wider than `max`.
pub fn elided(text: &str, max: f32, measure: &dyn Fn(&str) -> f32) -> String {
    if measure(text) <= max {
        return text.to_owned();
    }
    let mut chars: Vec<char> = text.chars().collect();
    while !chars.is_empty() {
        chars.pop();
        let cut = format!("{}\u{2026}", chars.iter().collect::<String>().trim_end());
        if measure(&cut) <= max {
            return cut;
        }
    }
    String::new()
}

/// The shaded stretch, without a header: also what the draft of a drag looks like.
pub fn paint_stretch(painter: &Painter, stretch: Rect) {
    painter.rect_filled(
        stretch,
        0.0,
        theme::with_alpha(theme::text_secondary(), 0.10),
    );
    let edge = Stroke::new(1.0, theme::with_alpha(theme::text_secondary(), 0.35));
    painter.vline(stretch.left(), stretch.y_range(), edge);
    painter.vline(stretch.right(), stretch.y_range(), edge);
}

/// Paints `band` over `plot`; `pointer` is where the pointer is, for the link's hover.
pub fn paint(
    painter: &Painter,
    plot: Rect,
    top_inset: f32,
    columns: (f32, f32),
    band: &AiRunBand,
    pointer: Option<Pos2>,
) {
    let font = FontId::proportional(TEXT_SIZE);
    let measure = |text: &str| text_width(painter, text, &font);
    let Some(placed) = layout(plot, top_inset, columns, band, &measure) else {
        return;
    };
    let painter = painter.with_clip_rect(plot);
    paint_stretch(&painter, placed.band);
    painter.rect_filled(placed.header, 4.0, theme::chrome());
    painter.rect_filled(placed.header, 4.0, theme::card_fill(false));
    painter.rect_stroke(
        placed.header,
        4.0,
        Stroke::new(1.0, theme::card_border(false)),
        egui::StrokeKind::Inside,
    );
    let line = |rect: Rect, text: &str, color: Color32| {
        let fitted = elided(text, rect.width(), &measure);
        painter.text(
            rect.left_center(),
            Align2::LEFT_CENTER,
            fitted,
            font.clone(),
            color,
        );
    };
    line(placed.title, &band.title, theme::text_primary());
    for (rect, text) in placed.rows.iter().zip(shown_lines(band)) {
        line(*rect, text, theme::text_secondary());
    }
    if let Some(link) = placed.retry {
        let hovered = pointer.is_some_and(|point| link.contains(point));
        let color = if hovered {
            theme::text_primary()
        } else {
            theme::text_secondary()
        };
        painter.text(
            link.left_center(),
            Align2::LEFT_CENTER,
            FAILED_LINK,
            font,
            color,
        );
        let y = link.center().y + TEXT_SIZE * 0.5 + 1.0;
        painter.hline(link.x_range(), y, Stroke::new(1.0, color));
        if hovered {
            painter.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
    }
}

/// The newest [MAX_LINES] progress lines, oldest first.
pub fn shown_lines(band: &AiRunBand) -> impl Iterator<Item = &str> {
    let skip = band.lines.len().saturating_sub(MAX_LINES);
    band.lines.iter().skip(skip).map(String::as_str)
}

/// The width of `text` in `font`.
pub fn text_width(painter: &Painter, text: &str, font: &FontId) -> f32 {
    painter
        .layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE)
        .size()
        .x
}

/// Measures a text the way [paint] does, for the pointer.
pub fn measure_in(painter: &Painter) -> impl Fn(&str) -> f32 + '_ {
    let font = FontId::proportional(TEXT_SIZE);
    move |text| text_width(painter, text, &font)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plot() -> Rect {
        Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(800.0, 400.0))
    }

    fn running() -> AiRunBand {
        AiRunBand {
            from_ms: 0,
            to_ms: 1,
            title: "Explain BTCUSDT 2024-05-01\u{2013}2024-05-09".to_owned(),
            lines: vec![
                "a".to_owned(),
                "b".to_owned(),
                "c".to_owned(),
                "d".to_owned(),
            ],
            failed: false,
        }
    }

    fn fixed(text: &str) -> f32 {
        text.chars().count() as f32 * 6.0
    }

    #[test]
    fn the_band_covers_its_columns_over_the_whole_plot_and_stays_on_it() {
        let placed = layout(plot(), 30.0, (300.0, 500.0), &running(), &fixed).expect("on the plot");
        assert_eq!(placed.band.left(), 300.0);
        assert_eq!(placed.band.right(), 500.0);
        assert_eq!((placed.band.top(), placed.band.bottom()), (0.0, 400.0));
        let spill = layout(plot(), 0.0, (-200.0, 100.0), &running(), &fixed).expect("partly");
        assert_eq!((spill.band.left(), spill.band.right()), (0.0, 100.0));
        let flipped = layout(plot(), 0.0, (500.0, 300.0), &running(), &fixed).expect("either way");
        assert_eq!((flipped.band.left(), flipped.band.right()), (300.0, 500.0));
        assert!(layout(plot(), 0.0, (-50.0, -10.0), &running(), &fixed).is_none());
        assert!(layout(plot(), 0.0, (900.0, 950.0), &running(), &fixed).is_none());
    }

    #[test]
    fn the_header_sits_under_the_top_inset_and_inside_the_plot() {
        let placed = layout(plot(), 30.0, (300.0, 500.0), &running(), &fixed).expect("layout");
        assert!(placed.header.top() >= 30.0);
        assert!(plot().contains_rect(placed.header));
        let at_edge = layout(plot(), 0.0, (790.0, 800.0), &running(), &fixed).expect("layout");
        assert!(plot().contains_rect(at_edge.header), "{:?}", at_edge.header);
        let tiny = Rect::from_min_max(Pos2::ZERO, Pos2::new(120.0, 200.0));
        let narrow = layout(tiny, 0.0, (10.0, 100.0), &running(), &fixed).expect("layout");
        assert!(tiny.contains_rect(narrow.header));
    }

    #[test]
    fn a_running_band_shows_the_last_three_lines_in_rows_inside_the_header() {
        let band = running();
        let placed = layout(plot(), 0.0, (100.0, 300.0), &band, &fixed).expect("layout");
        assert_eq!(placed.rows.len(), MAX_LINES);
        assert!(placed.retry.is_none());
        assert!(
            placed
                .rows
                .iter()
                .all(|row| placed.header.contains_rect(*row))
        );
        assert!(placed.header.contains_rect(placed.title));
        assert_eq!(shown_lines(&band).collect::<Vec<_>>(), ["b", "c", "d"]);
    }

    #[test]
    fn a_band_with_no_lines_has_a_header_with_the_title_alone() {
        let band = AiRunBand {
            lines: Vec::new(),
            ..running()
        };
        let placed = layout(plot(), 0.0, (100.0, 300.0), &band, &fixed).expect("layout");
        assert!(placed.rows.is_empty());
        assert!(placed.header.height() < 40.0);
    }

    #[test]
    fn a_failed_band_offers_a_link_as_wide_as_its_text() {
        let band = AiRunBand {
            failed: true,
            ..running()
        };
        let placed = layout(plot(), 0.0, (100.0, 300.0), &band, &fixed).expect("layout");
        let link = placed.retry.expect("a link");
        assert!(placed.rows.is_empty());
        assert!(placed.header.contains_rect(link));
        assert_eq!(link.width(), fixed(FAILED_LINK));
        assert!(link.top() >= placed.title.bottom());
    }

    #[test]
    fn long_text_is_cut_to_fit_with_an_ellipsis() {
        assert_eq!(elided("short", 100.0, &fixed), "short");
        let cut = elided("a very long progress line", 60.0, &fixed);
        assert!(cut.ends_with('\u{2026}'));
        assert!(fixed(&cut) <= 60.0);
        assert_eq!(elided("anything", 2.0, &fixed), "");
    }
}
