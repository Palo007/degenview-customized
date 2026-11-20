//! The look of a chart's trading hours: which bars the extended-hours tint covers, the label of a
//! bar outside the regular session and the countdown to the forming bar's close. Pure rules; the
//! chart card paints them. Plan: `docs/plans/session-regular-extended.md`.

use crate::model::{SessionKind, SessionMode, Timeframe};
use crate::pine::time::trading_session::MarketSessions;
use std::ops::Range;

const MINUTE_MS: i64 = 60_000;
const HOUR_MS: i64 = 3_600_000;
const DAY_MS: i64 = 86_400_000;

/// A run of bars of one extended session: `bars` indexes into the bars given, end exclusive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionBand {
    pub kind: SessionKind,
    pub bars: Range<usize>,
}

/// The runs of bars that open in the pre-market, the after-hours or overnight, adjacent bars of the same
/// session merged into one run. A bar outside every session is not tinted.
pub fn extended_bands(
    sessions: &MarketSessions,
    opens: impl IntoIterator<Item = i64>,
) -> Vec<SessionBand> {
    let mut bands: Vec<SessionBand> = Vec::new();
    for (index, open) in opens.into_iter().enumerate() {
        let Some(kind) = sessions
            .classify(open)
            .filter(|kind| *kind != SessionKind::Regular)
        else {
            continue;
        };
        match bands.last_mut() {
            Some(band) if band.kind == kind && band.bars.end == index => band.bars.end = index + 1,
            _ => bands.push(SessionBand {
                kind,
                bars: index..index + 1,
            }),
        }
    }
    bands
}

/// What the values tooltip calls a bar outside the regular session; `None` for a regular one.
pub fn session_tag(kind: SessionKind) -> Option<&'static str> {
    match kind {
        SessionKind::Pre => Some("Pre-market"),
        SessionKind::Post => Some("After hours"),
        SessionKind::Overnight => Some("Overnight"),
        SessionKind::Regular => None,
    }
}

/// The tag of the bar opening at `open_ms`, only on a chart that shows the extended hours.
pub fn bar_session_tag(
    sessions: Option<&MarketSessions>,
    mode: SessionMode,
    open_ms: i64,
) -> Option<&'static str> {
    let sessions = sessions.filter(|_| mode == SessionMode::Extended)?;
    sessions.classify(open_ms).and_then(session_tag)
}

/// When the forming bar that opened at `open_ms` closes: its open plus the timeframe, cut short
/// at the end of the regular session when `regular_hours` holds the hours of a chart that shows
/// only those (the last bar of a session ends with it).
pub fn close_time_ms(
    open_ms: i64,
    timeframe: Timeframe,
    regular_hours: Option<&MarketSessions>,
) -> i64 {
    let close = open_ms + timeframe.nominal_ms();
    let Some(hours) = regular_hours.filter(|_| timeframe.is_intraday()) else {
        return close;
    };
    // Sessions start and end on whole minutes.
    let mut minute = open_ms - open_ms.rem_euclid(MINUTE_MS) + MINUTE_MS;
    while minute < close {
        if !hours.is_regular(minute) {
            return minute;
        }
        minute += MINUTE_MS;
    }
    close
}

/// `mm:ss` under an hour, `hh:mm:ss` from an hour up, `Nd hh:mm` from a day up.
pub fn remaining_text(remaining_ms: i64) -> String {
    let remaining = remaining_ms.max(0);
    let (days, hours) = (remaining / DAY_MS, remaining % DAY_MS / HOUR_MS);
    let minutes = remaining % HOUR_MS / MINUTE_MS;
    let seconds = remaining % MINUTE_MS / 1000;
    if days > 0 {
        format!("{days}d {hours:02}:{minutes:02}")
    } else if hours > 0 {
        format!("{hours:02}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

/// The countdown to the forming bar's close; `None` once that time has passed (the bar is stale:
/// the market is closed or the data is old).
pub fn countdown_text(
    open_ms: i64,
    timeframe: Timeframe,
    regular_hours: Option<&MarketSessions>,
    now_ms: i64,
) -> Option<String> {
    let remaining = close_time_ms(open_ms, timeframe, regular_hours) - now_ms;
    (remaining > 0).then(|| remaining_text(remaining))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::TimeUnit;

    /// Tuesday 2024-01-02 00:00 UTC; New York is five hours behind in January.
    const DAY: i64 = 1_704_153_600_000;
    const fn new_york(hour: i64, minute: i64) -> i64 {
        DAY + (hour + 5) * HOUR_MS + minute * MINUTE_MS
    }

    fn stock() -> MarketSessions {
        MarketSessions::for_kind("stock")
    }

    fn timeframe(count: u16, unit: TimeUnit) -> Timeframe {
        Timeframe::new(count, unit).unwrap()
    }

    #[test]
    fn adjacent_extended_bars_merge_into_one_band_and_regular_bars_split_them() {
        let opens = [
            new_york(4, 0),
            new_york(4, 30),
            new_york(9, 0),
            new_york(9, 30),
            new_york(15, 30),
            new_york(16, 0),
            new_york(16, 30),
        ];
        let band = |kind, bars| SessionBand { kind, bars };
        assert_eq!(
            extended_bands(&stock(), opens),
            vec![band(SessionKind::Pre, 0..3), band(SessionKind::Post, 5..7)]
        );
    }

    #[test]
    fn an_after_hours_run_and_the_next_pre_market_are_two_bands() {
        let next_day = |hour| new_york(hour, 0) + DAY_MS;
        let opens = [new_york(19, 0), next_day(4), next_day(5)];
        let kinds: Vec<_> = extended_bands(&stock(), opens)
            .into_iter()
            .map(|band| (band.kind, band.bars))
            .collect();
        assert_eq!(
            kinds,
            vec![(SessionKind::Post, 0..1), (SessionKind::Pre, 1..3)]
        );
    }

    #[test]
    fn overnight_bars_form_their_own_band_between_after_hours_and_pre_market() {
        let night = stock().with_overnight("2000-0400").unwrap();
        let next_day = |hour| new_york(hour, 0) + DAY_MS;
        let opens = [
            new_york(19, 0),
            new_york(20, 0),
            new_york(23, 0),
            next_day(1),
            next_day(4),
        ];
        let kinds: Vec<_> = extended_bands(&night, opens)
            .into_iter()
            .map(|band| (band.kind, band.bars))
            .collect();
        assert_eq!(
            kinds,
            vec![
                (SessionKind::Post, 0..1),
                (SessionKind::Overnight, 1..4),
                (SessionKind::Pre, 4..5),
            ]
        );
        assert_eq!(
            bar_session_tag(Some(&night), SessionMode::Extended, new_york(22, 0)),
            Some("Overnight")
        );
        assert_eq!(
            bar_session_tag(Some(&night), SessionMode::Regular, new_york(22, 0)),
            None
        );
    }

    #[test]
    fn bars_outside_every_session_and_a_chart_without_extended_hours_are_not_tinted() {
        let overnight = [new_york(21, 0), new_york(22, 0)];
        assert!(extended_bands(&stock(), overnight).is_empty());
        let crypto = MarketSessions::for_kind("crypto");
        assert!(extended_bands(&crypto, [new_york(5, 0), new_york(17, 0)]).is_empty());
        assert!(extended_bands(&stock(), []).is_empty());
    }

    #[test]
    fn the_tag_names_extended_bars_only_and_only_in_extended_mode() {
        let hours = stock();
        let tag = |mode, open| bar_session_tag(Some(&hours), mode, open);
        assert_eq!(
            tag(SessionMode::Extended, new_york(5, 0)),
            Some("Pre-market")
        );
        assert_eq!(
            tag(SessionMode::Extended, new_york(17, 0)),
            Some("After hours")
        );
        assert_eq!(tag(SessionMode::Extended, new_york(11, 0)), None);
        assert_eq!(tag(SessionMode::Regular, new_york(5, 0)), None);
        assert_eq!(
            bar_session_tag(None, SessionMode::Extended, new_york(5, 0)),
            None
        );
    }

    #[test]
    fn the_remaining_time_reads_by_how_much_is_left() {
        assert_eq!(remaining_text(0), "00:00");
        assert_eq!(remaining_text(59_999), "00:59");
        assert_eq!(remaining_text(61_000), "01:01");
        assert_eq!(remaining_text(HOUR_MS), "01:00:00");
        assert_eq!(
            remaining_text(23 * HOUR_MS + 59 * MINUTE_MS + 59_000),
            "23:59:59"
        );
        assert_eq!(remaining_text(DAY_MS), "1d 00:00");
        assert_eq!(
            remaining_text(3 * DAY_MS + 5 * HOUR_MS + 7 * MINUTE_MS),
            "3d 05:07"
        );
        assert_eq!(remaining_text(-5), "00:00");
    }

    #[test]
    fn a_bar_closes_a_timeframe_after_it_opens() {
        let open = new_york(11, 0);
        assert_eq!(
            close_time_ms(open, timeframe(15, TimeUnit::Minute), None),
            open + 15 * MINUTE_MS
        );
        assert_eq!(
            close_time_ms(open, timeframe(1, TimeUnit::Day), None),
            open + DAY_MS
        );
    }

    #[test]
    fn the_last_bar_of_a_regular_session_closes_with_the_session() {
        let hours = stock();
        let hourly = timeframe(1, TimeUnit::Hour);
        // 15:30 + 1h would reach 16:30; the session ends at 16:00.
        assert_eq!(
            close_time_ms(new_york(15, 30), hourly, Some(&hours)),
            new_york(16, 0)
        );
        assert_eq!(
            close_time_ms(new_york(10, 30), hourly, Some(&hours)),
            new_york(11, 30)
        );
        // A daily bar is not cut, nor is a chart that shows the extended hours (no hours given).
        assert_eq!(
            close_time_ms(new_york(9, 30), timeframe(1, TimeUnit::Day), Some(&hours)),
            new_york(9, 30) + DAY_MS
        );
        assert_eq!(
            close_time_ms(new_york(15, 30), hourly, None),
            new_york(16, 30)
        );
        // Round the clock markets have no end to cut at.
        let crypto = MarketSessions::for_kind("crypto");
        assert_eq!(
            close_time_ms(new_york(15, 30), hourly, Some(&crypto)),
            new_york(16, 30)
        );
    }

    #[test]
    fn the_countdown_is_hidden_once_the_bar_should_have_closed() {
        let five = timeframe(5, TimeUnit::Minute);
        let open = new_york(11, 0);
        assert_eq!(
            countdown_text(open, five, None, open + MINUTE_MS + 500).as_deref(),
            Some("03:59")
        );
        assert_eq!(countdown_text(open, five, None, open + 5 * MINUTE_MS), None);
        assert_eq!(countdown_text(open, five, None, open + DAY_MS), None);
    }

    #[test]
    fn the_countdown_of_the_last_regular_bar_ends_at_the_bell() {
        let hours = stock();
        let hourly = timeframe(1, TimeUnit::Hour);
        let now = new_york(15, 45);
        assert_eq!(
            countdown_text(new_york(15, 30), hourly, Some(&hours), now).as_deref(),
            Some("15:00")
        );
        assert_eq!(
            countdown_text(new_york(15, 30), hourly, Some(&hours), new_york(16, 5)),
            None
        );
    }
}
