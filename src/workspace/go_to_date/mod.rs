//! "Go to date": the sheet over the focused chart and the scroll it asks for. The date is parsed in
//! `model::chart::go_to_date`; the scroll is `ChartCard::scroll_to_time`, so linked charts follow
//! as for any other scroll. A date older than the candles held pages older history in first.

use super::ChartWorkspace;
use super::chart::displayed_candles;
use crate::model::chart::go_to_date::{GoToDate, GoToError};
use crate::ui::Scrolled;
use crate::ui::workspace::go_to_date::{self, Outcome};
use eframe::egui;
use std::time::Duration;

#[derive(Default)]
pub(super) struct GoToState {
    sheet: Option<Sheet>,
    /// A scroll waiting for older candles to arrive.
    pending: Option<Pending>,
}

struct Sheet {
    chart_id: u64,
    text: String,
    error: Option<GoToError>,
    focus: bool,
}

struct Pending {
    chart_id: u64,
    time_ms: i64,
}

impl GoToState {
    pub(super) fn is_open(&self) -> bool {
        self.sheet.is_some()
    }
}

impl ChartWorkspace {
    /// Alt+G and the time axis menu: asks for a date for the focused chart.
    pub(super) fn open_go_to_date_for_focused(&mut self) {
        if let Some(chart_id) = self.resolved_focused_id() {
            self.open_go_to_date(chart_id);
        }
    }

    pub(super) fn open_go_to_date(&mut self, chart_id: u64) {
        if self.chart_index(chart_id).is_none() {
            return;
        }
        self.focus_chart(chart_id);
        self.go_to = GoToState {
            sheet: Some(Sheet {
                chart_id,
                text: String::new(),
                error: None,
                focus: true,
            }),
            pending: None,
        };
    }

    /// Draws the sheet while it is open and acts on its answer.
    pub(super) fn show_go_to_date(&mut self, ctx: &egui::Context) {
        let Some(mut sheet) = self.go_to.sheet.take() else {
            return;
        };
        let intraday = self.timeframe().is_intraday();
        let subtitle = if intraday {
            "Times follow the chart's time zone."
        } else {
            "Scrolls the chart to the bar of that day."
        };
        let outcome = go_to_date::show(
            ctx,
            &mut sheet.text,
            intraday,
            sheet.error.map(GoToError::message),
            subtitle,
            &mut sheet.focus,
        );
        match outcome {
            Some(Outcome::Cancel) => {}
            Some(Outcome::Go) => match self.go_to_date_time(sheet.chart_id, &sheet.text) {
                Ok(time_ms) => {
                    self.go_to.pending = Some(Pending {
                        chart_id: sheet.chart_id,
                        time_ms,
                    });
                }
                Err(error) => {
                    sheet.error = Some(error);
                    self.go_to.sheet = Some(sheet);
                }
            },
            None => {
                if sheet.error.is_some() && ctx.input(|input| !input.events.is_empty()) {
                    sheet.error = None;
                }
                self.go_to.sheet = Some(sheet);
            }
        }
    }

    /// The time the text names on this chart's clock.
    fn go_to_date_time(&self, chart_id: u64, text: &str) -> Result<i64, GoToError> {
        let date = GoToDate::parse(text)?;
        let index = self.chart_index(chart_id).ok_or(GoToError::Empty)?;
        let card = &self.charts[index].chart;
        let intraday = self.timeframe().is_intraday();
        // The zone's offset depends on the moment (daylight saving): ask at the date read as UTC.
        let offset = card.utc_offset_secs(date.to_ms(0), intraday);
        Ok(date.to_ms(offset))
    }

    /// Each frame: finishes a scroll that was waiting for older candles.
    pub(super) fn advance_go_to_date(&mut self, ctx: &egui::Context) {
        let Some(pending) = &self.go_to.pending else {
            return;
        };
        let (chart_id, time_ms) = (pending.chart_id, pending.time_ms);
        let Some(index) = self.chart_index(chart_id) else {
            self.go_to.pending = None;
            return;
        };
        let (timeframe, replay_ms) = (self.timeframe(), self.replay.cut_ms());
        let chart = &mut self.charts[index];
        let candles = displayed_candles(&chart.candles, replay_ms);
        let older_wanted = replay_ms.is_none()
            && candles
                .first()
                .is_some_and(|first| time_ms < first.open_time)
            && chart.can_page_older(timeframe);
        match chart.chart.scroll_to_time(time_ms, candles) {
            Scrolled::Done => self.go_to.pending = None,
            Scrolled::BeforeHistory if older_wanted => {
                // At the oldest bar the chart asks for the page before it; look again after.
                ctx.request_repaint_after(Duration::from_millis(100));
            }
            Scrolled::BeforeHistory => {
                self.go_to.pending = None;
                self.say(
                    "That date is before the first bar, so the chart went there.",
                    false,
                );
            }
            Scrolled::NoBars => {
                self.go_to.pending = None;
                self.say("The chart has no bars to scroll to.", true);
            }
        }
    }
}

#[cfg(test)]
mod tests;
