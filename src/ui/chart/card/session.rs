//! The session look of a chart card: the wash behind pre-market and after-hours bars, the time
//! left in the forming bar on the last-price label and the tag the values tooltip gives an
//! extended-hours bar. The rules live in `model::chart::session_view`; this paints them.

use super::ChartCard;
use crate::model::chart::session_view;
use crate::model::{DataSource, Kline, SessionMode};
use crate::ui::chart::canvas::CanvasStyle;
use eframe::egui::{Painter, Pos2, Rect};
use std::ops::Range;
use std::time::Duration;

/// How often the countdown is redrawn.
const COUNTDOWN_REFRESH: Duration = Duration::from_secs(1);

/// The horizontal span a run of bars takes on the plot (left, right), cut at the plot's edges;
/// `None` when none of it is on the plot. `x_for` is a bar's centre.
fn band_span(
    band: &Range<usize>,
    x_for: &dyn Fn(usize) -> f32,
    slot_width: f32,
    plot: Rect,
) -> Option<(f32, f32)> {
    let left = (x_for(band.start) - slot_width / 2.0).max(plot.left());
    let right = (x_for(band.end - 1) + slot_width / 2.0).min(plot.right());
    (right > left).then_some((left, right))
}

impl ChartCard {
    /// The wash behind the bars that open before or after the regular session, when the chart
    /// shows the extended hours and the tint is on.
    pub(super) fn paint_extended_tint(
        &self,
        painter: &Painter,
        plot: Rect,
        shown: &[Kline],
        x_for: &dyn Fn(usize) -> f32,
        slot_width: f32,
        style: &CanvasStyle,
    ) {
        let (Some(tint), Some(sessions)) = (style.extended_tint, self.pine_sessions.as_ref())
        else {
            return;
        };
        if self.pine_session_mode != SessionMode::Extended {
            return;
        }
        let bands = session_view::extended_bands(sessions, shown.iter().map(|bar| bar.open_time));
        for band in bands {
            let Some(fill) = tint.for_kind(band.kind) else {
                continue;
            };
            if let Some((left, right)) = band_span(&band.bars, x_for, slot_width, plot) {
                painter.rect_filled(
                    Rect::from_min_max(
                        Pos2::new(left, plot.top()),
                        Pos2::new(right, plot.bottom()),
                    ),
                    0.0,
                    fill,
                );
            }
        }
    }

    /// The time left in the forming bar, when the label carries it: the setting is on, the chart
    /// is live (not a replay or a snapshot) on a source that streams, and the bar has not closed.
    /// Schedules the next redraw.
    pub(super) fn bar_countdown(
        &self,
        painter: &Painter,
        source: DataSource,
        last: Option<&Kline>,
        live: bool,
        style: &CanvasStyle,
    ) -> Option<String> {
        if !(style.bar_countdown && live && DataSource::CANDLE_STREAMS.contains(&source)) {
            return None;
        }
        let (last, timeframe) = (last?, self.timeframe?);
        // Only a chart of the regular hours ends its last bar at the bell.
        let regular_hours = self
            .pine_sessions
            .as_ref()
            .filter(|_| self.pine_session_mode == SessionMode::Regular);
        let text = session_view::countdown_text(
            last.open_time,
            timeframe,
            regular_hours,
            crate::model::watchlist::now_ms(),
        )?;
        painter.ctx().request_repaint_after(COUNTDOWN_REFRESH);
        Some(text)
    }

    /// "Pre-market" or "After hours" for the bar that opens at `open_ms`, on a chart that shows
    /// the extended hours; `None` for a regular bar.
    pub(super) fn session_tag(&self, open_ms: i64) -> Option<&'static str> {
        session_view::bar_session_tag(self.pine_sessions.as_ref(), self.pine_session_mode, open_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plot() -> Rect {
        Rect::from_min_max(Pos2::new(100.0, 0.0), Pos2::new(300.0, 200.0))
    }

    fn centre(index: usize) -> f32 {
        100.0 + 10.0 * (index as f32 + 0.5)
    }

    #[test]
    fn a_band_spans_from_the_left_edge_of_its_first_bar_to_the_right_edge_of_its_last() {
        assert_eq!(
            band_span(&(2..5), &centre, 10.0, plot()),
            Some((120.0, 150.0))
        );
    }

    #[test]
    fn a_band_is_cut_at_the_plot_and_dropped_when_it_lies_outside() {
        assert_eq!(
            band_span(&(18..30), &centre, 10.0, plot()),
            Some((280.0, 300.0))
        );
        assert_eq!(band_span(&(25..30), &centre, 10.0, plot()), None);
        let panned = |index: usize| 40.0 + 10.0 * index as f32;
        assert_eq!(band_span(&(0..3), &panned, 10.0, plot()), None);
        assert_eq!(
            band_span(&(0..8), &panned, 10.0, plot()),
            Some((100.0, 115.0))
        );
    }
}
