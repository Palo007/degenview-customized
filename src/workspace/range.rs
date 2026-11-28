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
            && timeframe != self.timeframe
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
        });
        ctx.request_repaint();
    }

    /// Each frame: scrolls to a range once the chart has the bars for it.
    pub(super) fn advance_range(&mut self, ctx: &egui::Context) {
        let Some(pending) = &self.range_jump.pending else {
            return;
        };
        let (chart_id, range, now_ms, since) = (
            pending.chart_id,
            pending.range,
            pending.now_ms,
            pending.since,
        );
        let Some(index) = self.chart_index(chart_id) else {
            self.range_jump.pending = None;
            return;
        };
        if since.elapsed() > PATIENCE || self.replay.is_active() {
            self.range_jump.pending = None;
            return;
        }
        let (timeframe, replay_ms) = (self.timeframe, self.replay.cut_ms());
        let chart = &mut self.charts[index];
        let candles = displayed_candles(&chart.candles, replay_ms);
        let Some(first) = candles.first().map(|candle| candle.open_time) else {
            // The new candle length is still loading.
            ctx.request_repaint_after(Duration::from_millis(100));
            return;
        };
        let older_wanted = chart.can_page_older(timeframe);
        // Asking for a start before the oldest bar scrolls to it, which is what makes the chart
        // request the page before it.
        let start = range.start_ms(now_ms).unwrap_or(i64::MIN);
        let scrolled = chart.chart.scroll_to_span(start, 0, candles);
        match scrolled {
            Scrolled::Done => self.range_jump.pending = None,
            Scrolled::BeforeHistory if older_wanted => {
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

#[cfg(test)]
mod tests {
    use crate::model::chart::range::TimeRange;
    use crate::model::{DataSource, InstrumentId, Timeframe};
    use crate::workspace::test_support::empty_workspace;
    use eframe::egui;

    #[test]
    fn a_range_button_puts_the_tab_on_a_suited_candle_length() {
        let ctx = egui::Context::default();
        let mut workspace = empty_workspace(9);
        workspace.add_chart_for(&InstrumentId::new(DataSource::Binance, "BTCUSDT"), &ctx);
        let chart = workspace.charts[0].id;

        workspace.show_range(chart, TimeRange::Month, &ctx);
        assert_eq!(workspace.timeframe, Timeframe::MINUTE_30);
        assert!(workspace.range_jump.pending.is_some());

        workspace.show_range(chart, TimeRange::Year, &ctx);
        assert_eq!(workspace.timeframe, Timeframe::DAY_1);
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
