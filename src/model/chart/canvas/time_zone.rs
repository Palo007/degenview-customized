//! The zone a chart writes its times in: the time axis, the crosshair's time tag, the values
//! tooltip and a marked bar's label.
//!
//! The default follows the computer's clock, as TradingView's "Time zone" does when it is left on
//! the browser's zone. A zone can also be UTC or a fixed offset from it. A fixed offset has no
//! daylight saving: it is the offset the user picked, all year.
//!
//! Pure: the system zone's offset is an instant-dependent fact the renderer asks the system for.

use serde::{Deserialize, Serialize};

/// The offsets (minutes east of UTC, UTC itself apart) the settings offer: every offset in use.
const OFFSET_MINUTES: [i16; 37] = [
    -720, -660, -600, -570, -540, -480, -420, -360, -300, -240, -210, -180, -120, -60, 60, 120,
    180, 210, 240, 270, 300, 330, 345, 360, 390, 420, 480, 525, 540, 570, 600, 630, 660, 720, 765,
    780, 840,
];

/// Real zones sit within −12h…+14h of UTC.
const LIMIT_MINUTES: i16 = 14 * 60;

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TimeZone {
    /// The computer's zone, daylight saving included.
    #[default]
    System,
    Utc,
    /// Minutes east of UTC.
    Fixed(i16),
}

impl TimeZone {
    /// Every choice the settings list, in order.
    pub fn choices() -> Vec<Self> {
        let mut all = vec![Self::System, Self::Utc];
        all.extend(OFFSET_MINUTES.iter().map(|minutes| Self::Fixed(*minutes)));
        all
    }

    /// The offset in seconds when it does not depend on the instant, `None` for the system zone.
    pub fn fixed_offset_secs(self) -> Option<i64> {
        match self {
            Self::System => None,
            Self::Utc | Self::Fixed(0) => Some(0),
            Self::Fixed(minutes) => Some(
                i64::from(minutes.clamp(-LIMIT_MINUTES, LIMIT_MINUTES)) * 60,
            ),
        }
    }

    /// The settings' name for the choice: `System`, `UTC`, `UTC+05:30`.
    pub fn label(self) -> String {
        match self {
            Self::System => "System".to_owned(),
            Self::Utc | Self::Fixed(0) => "UTC".to_owned(),
            Self::Fixed(minutes) => {
                let sign = if minutes < 0 { '-' } else { '+' };
                let minutes = minutes.unsigned_abs();
                format!("UTC{sign}{:02}:{:02}", minutes / 60, minutes % 60)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_follows_the_system_clock() {
        assert_eq!(TimeZone::default(), TimeZone::System);
        assert_eq!(TimeZone::System.fixed_offset_secs(), None);
    }

    #[test]
    fn fixed_offsets_are_seconds_east_of_utc() {
        assert_eq!(TimeZone::Utc.fixed_offset_secs(), Some(0));
        assert_eq!(TimeZone::Fixed(0).fixed_offset_secs(), Some(0));
        assert_eq!(TimeZone::Fixed(330).fixed_offset_secs(), Some(19_800));
        assert_eq!(TimeZone::Fixed(-300).fixed_offset_secs(), Some(-18_000));
        // A hand-edited row cannot push the clock past the real zones.
        assert_eq!(TimeZone::Fixed(5_000).fixed_offset_secs(), Some(14 * 3_600));
    }

    #[test]
    fn labels_name_the_offset() {
        assert_eq!(TimeZone::System.label(), "System");
        assert_eq!(TimeZone::Utc.label(), "UTC");
        assert_eq!(TimeZone::Fixed(330).label(), "UTC+05:30");
        assert_eq!(TimeZone::Fixed(-570).label(), "UTC-09:30");
    }

    #[test]
    fn the_choices_start_with_system_and_utc_and_are_ordered() {
        let choices = TimeZone::choices();
        assert_eq!(&choices[..2], &[TimeZone::System, TimeZone::Utc]);
        let minutes: Vec<i16> = choices[2..]
            .iter()
            .map(|zone| match zone {
                TimeZone::Fixed(minutes) => *minutes,
                other => panic!("{other:?}"),
            })
            .collect();
        assert!(minutes.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(!minutes.contains(&0));
    }

    #[test]
    fn a_saved_zone_reads_back() {
        for zone in [TimeZone::System, TimeZone::Utc, TimeZone::Fixed(-210)] {
            let text = serde_json::to_string(&zone).unwrap();
            assert_eq!(serde_json::from_str::<TimeZone>(&text).unwrap(), zone);
        }
    }
}
