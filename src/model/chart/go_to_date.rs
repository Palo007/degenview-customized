//! The date typed into "Go to date": parsed in pure code, then turned into a time for a chart.

use degenview_market_core::calendar::{civil_from_days, days_from_civil};

/// A calendar date and an optional time of day, as typed. Where it lands in time depends on the
/// chart's zone, which only the caller knows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GoToDate {
    days: i64,
    /// Minutes after midnight, when a time was typed.
    minutes: Option<u32>,
}

/// Why a text is not a date.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GoToError {
    Empty,
    /// Not `YYYY-MM-DD` or `YYYY-MM-DD HH:MM`.
    Format,
    /// The date or the time does not exist (month 13, 31 February, 25:00).
    Range,
}

impl GoToError {
    /// What the sheet says under the field.
    pub fn message(self) -> &'static str {
        match self {
            Self::Empty => "Type a date, such as 2024-03-15.",
            Self::Format => "Use YYYY-MM-DD, or YYYY-MM-DD HH:MM for a time.",
            Self::Range => "That date or time does not exist.",
        }
    }
}

impl GoToDate {
    /// `YYYY-MM-DD`, or `YYYY-MM-DD HH:MM` (a `T` may stand for the space). Surrounding blanks are
    /// ignored.
    pub fn parse(text: &str) -> Result<Self, GoToError> {
        let text = text.trim();
        if text.is_empty() {
            return Err(GoToError::Empty);
        }
        let (date, time) = match text.split_once([' ', 'T']) {
            Some((date, time)) => (date, Some(time.trim())),
            None => (text, None),
        };
        let mut parts = date.split('-');
        let (Some(year), Some(month), Some(day), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(GoToError::Format);
        };
        let number = |part: &str, width: usize| -> Result<i64, GoToError> {
            if part.len() != width || !part.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(GoToError::Format);
            }
            part.parse().map_err(|_| GoToError::Format)
        };
        let (year, month, day) = (number(year, 4)?, number(month, 2)?, number(day, 2)?);
        let minutes = match time {
            None => None,
            Some(time) => {
                let Some((hour, minute)) = time.split_once(':') else {
                    return Err(GoToError::Format);
                };
                let (hour, minute) = (number(hour, 2)?, number(minute, 2)?);
                if hour > 23 || minute > 59 {
                    return Err(GoToError::Range);
                }
                Some((hour * 60 + minute) as u32)
            }
        };
        if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
            return Err(GoToError::Range);
        }
        let days = days_from_civil(year, month, day);
        // 31 February rolls over into March: a date that does not survive the round trip is not one.
        if civil_from_days(days) != (year, month, day) {
            return Err(GoToError::Range);
        }
        Ok(Self { days, minutes })
    }

    /// The instant, in milliseconds since the epoch, for a zone `utc_offset_secs` east of UTC. A
    /// date without a time means its start.
    pub fn to_ms(self, utc_offset_secs: i64) -> i64 {
        let minutes = i64::from(self.minutes.unwrap_or(0));
        ((self.days * 86_400 + minutes * 60) - utc_offset_secs) * 1_000
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_date_is_its_midnight() {
        let date = GoToDate::parse("2023-11-14").unwrap();
        assert_eq!(date.to_ms(0), 1_699_920_000_000);
        assert_eq!(date.to_ms(3_600), 1_699_920_000_000 - 3_600_000);
    }

    #[test]
    fn a_time_is_added_in_the_zone_given() {
        let date = GoToDate::parse("2023-11-14 22:13").unwrap();
        assert_eq!(date.to_ms(0), 1_699_999_980_000);
        assert_eq!(GoToDate::parse("2023-11-14T22:13"), Ok(date));
        assert_eq!(date.to_ms(-5 * 3_600), 1_699_999_980_000 + 5 * 3_600_000);
    }

    #[test]
    fn blanks_around_are_ignored() {
        assert!(GoToDate::parse("  2024-02-29  ").is_ok());
        assert!(GoToDate::parse("2024-02-29   09:30 ").is_ok());
    }

    #[test]
    fn what_is_not_a_date_says_why() {
        assert_eq!(GoToDate::parse("  "), Err(GoToError::Empty));
        for text in [
            "tomorrow",
            "2024/03/15",
            "24-03-15",
            "2024-3-5",
            "2024-03",
            "2024-03-15 9",
        ] {
            assert_eq!(GoToDate::parse(text), Err(GoToError::Format), "{text}");
        }
        for text in [
            "2024-13-01",
            "2024-00-10",
            "2023-02-29",
            "2024-04-31",
            "2024-03-15 24:00",
            "2024-03-15 10:60",
        ] {
            assert_eq!(GoToDate::parse(text), Err(GoToError::Range), "{text}");
        }
    }

    #[test]
    fn dates_before_1970_work() {
        let date = GoToDate::parse("1969-12-31 23:00").unwrap();
        assert_eq!(date.to_ms(0), -3_600_000);
    }
}
