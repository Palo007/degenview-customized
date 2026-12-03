//! The look of a chart's trading hours: which bars the extended-hours tint covers, the label of a
//! bar outside the regular session and the countdown to the forming bar's close. Pure rules; the
//! chart card paints them. Plan: `docs/plans/session-regular-extended.md`.

use crate::model::{SessionKind, SessionMode};

use crate::pine::time::trading_session::MarketSessions;
use std::ops::Range;

#[cfg(test)]
const MINUTE_MS: i64 = 60_000;
#[cfg(test)]
const HOUR_MS: i64 = 3_600_000;
#[cfg(test)]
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Tuesday 2024-01-02 00:00 UTC; New York is five hours behind in January.
    const DAY: i64 = 1_704_153_600_000;
    const fn new_york(hour: i64, minute: i64) -> i64 {
        DAY + (hour + 5) * HOUR_MS + minute * MINUTE_MS
    }

    fn stock() -> MarketSessions {
        MarketSessions::for_kind("stock")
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
}
