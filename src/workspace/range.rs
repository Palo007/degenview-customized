//! The range buttons under a chart (1D to All): put the tab on a candle length that suits the
//! range, then scroll the chart to that span ending now. The candle length and the span come from
//! `model::chart::range`; the scroll is `ChartCard::scroll_to_span`, so linked charts follow as
//! for any other scroll. The candles of a new length arrive after the click, and the span may need
//! older pages: the scroll waits for both, as "Go to date" does.

use super::ChartWorkspace;
use super::chart::displayed_candles;
use crate::model::chart::range::TimeRange;
use crate::ui::Scrolled;
use eframe::egui;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How long a scroll waits for candles and pages before it gives up.
const PATIENCE: Duration = Duration::from_secs(90);

#[derive(Default)]
pub(super) struct RangeJump {
    pending: Option<Pending>,
}

struct Pending {
    chart_id: u64,
    range: TimeRange,
    /// The moment the span ends, read when the button was pressed.
    now_ms: i64,
    since: Instant,
    /// The oldest bar when the chart was last scrolled: a page of history arriving changes it,
    /// and only then is the scroll tried again.
    scrolled_at: Option<i64>,
    /// The chart's view just after that scroll: a different one means the user panned or zoomed,
    /// and the range lets go of the chart.
    placed: Option<(f64, usize)>,
}

impl ChartWorkspace {
    /// A range button: the tab goes to the range's candle length when the chart's provider has
    /// one (else it keeps its own), and the chart scrolls to the span once its bars are there.
    pub(super) fn show_range(&mut self, chart_id: u64, range: TimeRange, ctx: &egui::Context) {
        let Some(index) = self.chart_index(chart_id) else {
            return;
        };
        self.focus_chart(chart_id);
        let source = self.charts[index].source;
        if let Some(timeframe) = range.timeframe(|timeframe| source.serves(timeframe))
            && timeframe != self.timeframe()
        {
            self.set_timeframe(timeframe, ctx);
        }
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_millis() as i64);
        self.range_jump.pending = Some(Pending {
            chart_id,
            range,
            now_ms,
            since: Instant::now(),
            scrolled_at: None,
            placed: None,
        });
        ctx.request_repaint();
    }

    /// Each frame: scrolls to a range once the chart has the bars for it.
    pub(super) fn advance_range(&mut self, ctx: &egui::Context) {
        let Some(pending) = &self.range_jump.pending else {
            return;
        };
        let (chart_id, range, now_ms, since, scrolled_at, placed) = (
            pending.chart_id,
            pending.range,
            pending.now_ms,
            pending.since,
            pending.scrolled_at,
            pending.placed,
        );
        let Some(index) = self.chart_index(chart_id) else {
            self.range_jump.pending = None;
            return;
        };
        if since.elapsed() > PATIENCE || self.replay.is_active() {
            self.range_jump.pending = None;
            return;
        }
        let (timeframe, replay_ms) = (self.timeframe(), self.replay.cut_ms());
        let chart = &mut self.charts[index];
        let candles = displayed_candles(&chart.candles, replay_ms);
        let Some(first) = candles.first().map(|candle| candle.open_time) else {
            // The new candle length is still loading.
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        };
        if placed.is_some_and(|placed| moved_away(placed, chart.chart.time_view())) {
            self.range_jump.pending = None;
            return;
        }
        let older_wanted = chart.can_page_older(timeframe);
        if scrolled_at == Some(first) {
            // No new page since the last scroll, which left the span uncovered.
            if older_wanted {
                ctx.request_repaint_after(Duration::from_millis(100));
            } else {
                chart.chart.scroll_to_span(first, 0, candles);
                self.range_jump.pending = None;
            }
            return;
        }
        // Asking for a start before the oldest bar scrolls to it, which is what makes the chart
        // request the page before it.
        let start = range.start_ms(now_ms).unwrap_or(i64::MIN);
        let scrolled = chart.chart.scroll_to_span(start, 0, candles);
        match scrolled {
            Scrolled::Done => self.range_jump.pending = None,
            Scrolled::BeforeHistory if older_wanted => {
                if let Some(pending) = &mut self.range_jump.pending {
                    pending.scrolled_at = Some(first);
                    pending.placed = Some(chart.chart.time_view());
                }
                ctx.request_repaint_after(Duration::from_millis(100));
            }
            Scrolled::BeforeHistory | Scrolled::NoBars => {
                // The history is shorter than the range: show all of it.
                chart.chart.scroll_to_span(first, 0, candles);
                self.range_jump.pending = None;
            }
        }
    }
}

/// Whether the chart's view (bars scrolled back, bars shown) is no longer the one the range put
/// there: the user panned or zoomed.
fn moved_away(placed: (f64, usize), now: (f64, usize)) -> bool {
    (placed.0 - now.0).abs() > 1.0 || placed.1 != now.1
}

#[cfg(test)]
mod tests {
    use super::moved_away;

    use crate::model::chart::range::TimeRange;
    use crate::workspace::test_support::empty_workspace;
    use degenview_market_core::{DataSource, InstrumentId, Timeframe};
    use eframe::egui;

    #[test]
    fn a_pan_or_a_zoom_lets_go_of_the_range() {
        assert!(!moved_away((0.0, 100), (0.4, 100)));
        assert!(moved_away((0.0, 100), (12.0, 100)), "panned");
        assert!(moved_away((0.0, 100), (0.0, 80)), "zoomed");
    }

    #[test]
    fn a_range_button_puts_the_tab_on_a_suited_candle_length() {
        let ctx = egui::Context::default();
        let mut workspace = empty_workspace(9);
        workspace.add_chart_for(&InstrumentId::new(DataSource::Binance, "BTCUSDT"), &ctx);
        let chart = workspace.charts[0].id;

        workspace.show_range(chart, TimeRange::Month, &ctx);
        assert_eq!(workspace.timeframe(), Timeframe::MINUTE_30);
        assert!(workspace.range_jump.pending.is_some());

        workspace.show_range(chart, TimeRange::Year, &ctx);
        assert_eq!(workspace.timeframe(), Timeframe::DAY_1);
    }

    #[test]
    fn a_scroll_waits_while_the_new_candles_load_and_drops_a_closed_chart() {
        let ctx = egui::Context::default();
        let mut workspace = empty_workspace(9);
        workspace.add_chart_for(&InstrumentId::new(DataSource::Binance, "BTCUSDT"), &ctx);
        let chart = workspace.charts[0].id;
        workspace.show_range(chart, TimeRange::Day, &ctx);

        workspace.advance_range(&ctx);
        assert!(workspace.range_jump.pending.is_some(), "no bars yet");

        workspace.remove_chart(chart);
        workspace.advance_range(&ctx);
        assert!(workspace.range_jump.pending.is_none());
    }
}
