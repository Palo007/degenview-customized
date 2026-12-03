//! The time-range buttons under a chart (1D, 5D, 1M, 3M, 6M, YTD, 1Y, 5Y, All): which candle length
//! each asks for, and where the span it shows starts. Pure; the workspace puts the chart there.

use degenview_market_core::calendar::days_from_civil;
use degenview_market_core::{TimeUnit, Timeframe};

const DAY_MS: i64 = 86_400_000;

/// One button of the strip. Each shows a span ending now, on a candle length that suits it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TimeRange {
    Day,
    FiveDays,
    Month,
    ThreeMonths,
    SixMonths,
    YearToDate,
    Year,
    FiveYears,
    /// Every bar the provider has.
    All,
}

impl TimeRange {
    /// The strip's buttons, shortest span first.
    pub const BUTTONS: [Self; 9] = [
        Self::Day,
        Self::FiveDays,
        Self::Month,
        Self::ThreeMonths,
        Self::SixMonths,
        Self::YearToDate,
        Self::Year,
        Self::FiveYears,
        Self::All,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Day => "1D",
            Self::FiveDays => "5D",
            Self::Month => "1M",
            Self::ThreeMonths => "3M",
            Self::SixMonths => "6M",
            Self::YearToDate => "YTD",
            Self::Year => "1Y",
            Self::FiveYears => "5Y",
            Self::All => "All",
        }
    }

    /// What the tooltip says.
    pub fn description(self) -> &'static str {
        match self {
            Self::Day => "Show the last day",
            Self::FiveDays => "Show the last 5 days",
            Self::Month => "Show the last month",
            Self::ThreeMonths => "Show the last 3 months",
            Self::SixMonths => "Show the last 6 months",
            Self::YearToDate => "Show this year so far",
            Self::Year => "Show the last year",
            Self::FiveYears => "Show the last 5 years",
            Self::All => "Show all the history",
        }
    }

    /// The candle lengths that suit the span, best first.
    fn candidates(self) -> Vec<Timeframe> {
        let minutes = |count| Timeframe::new(count, TimeUnit::Minute);
        let hours = |count| Timeframe::new(count, TimeUnit::Hour);
        let candidates = match self {
            Self::Day => [minutes(1), minutes(5), minutes(15)],
            Self::FiveDays => [minutes(5), minutes(15), minutes(30)],
            Self::Month => [minutes(30), hours(1), hours(4)],
            Self::ThreeMonths => [hours(1), hours(2), hours(4)],
            Self::SixMonths => [hours(2), hours(4), hours(12)],
            Self::YearToDate | Self::Year => [
                Ok(Timeframe::DAY_1),
                Ok(Timeframe::WEEK_1),
                Ok(Timeframe::DAY_1),
            ],
            Self::FiveYears => [
                Ok(Timeframe::WEEK_1),
                Ok(Timeframe::DAY_1),
                Ok(Timeframe::MONTH_1),
            ],
            Self::All => [
                Ok(Timeframe::MONTH_1),
                Ok(Timeframe::WEEK_1),
                Ok(Timeframe::DAY_1),
            ],
        };
        candidates.into_iter().filter_map(Result::ok).collect()
    }

    /// The candle length to chart this range on: the first that suits it and that `serves` (the
    /// chart's provider can chart it). `None` when none does; the chart then keeps its own.
    pub fn timeframe(self, serves: impl Fn(Timeframe) -> bool) -> Option<Timeframe> {
        self.candidates()
            .into_iter()
            .find(|&timeframe| serves(timeframe))
    }

    /// Where the span starts, in milliseconds since the epoch, for a span that ends at `now_ms`.
    /// `None` for All: it starts at the oldest bar. Year to date starts at midnight UTC on 1
    /// January; the others reach back a fixed number of days.
    pub fn start_ms(self, now_ms: i64) -> Option<i64> {
        let days_back = |days: i64| Some(now_ms - days * DAY_MS);
        match self {
            Self::Day => days_back(1),
            Self::FiveDays => days_back(5),
            Self::Month => days_back(30),
            Self::ThreeMonths => days_back(91),
            Self::SixMonths => days_back(182),
            Self::YearToDate => {
                let (year, _, _) =
                    degenview_market_core::calendar::civil_from_days(now_ms.div_euclid(DAY_MS));
                Some(days_from_civil(year, 1, 1) * DAY_MS)
            }
            Self::Year => days_back(365),
            Self::FiveYears => days_back(5 * 365 + 1),
            Self::All => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2024-05-17 12:00 UTC.
    const NOW: i64 = 1_715_947_200_000;

    #[test]
    fn a_range_takes_the_first_length_the_provider_serves() {
        assert_eq!(
            TimeRange::Day.timeframe(|_| true),
            Some(Timeframe::MINUTE_1)
        );
        // A provider with no one-minute candles gets five.
        assert_eq!(
            TimeRange::Day.timeframe(|timeframe| timeframe != Timeframe::MINUTE_1),
            Some(Timeframe::MINUTE_5)
        );
        assert_eq!(
            TimeRange::SixMonths.timeframe(|timeframe| timeframe == Timeframe::HOUR_4),
            Some(Timeframe::HOUR_4)
        );
        assert_eq!(TimeRange::Year.timeframe(|_| false), None);
    }

    #[test]
    fn the_long_ranges_use_days_weeks_and_months() {
        assert_eq!(
            TimeRange::YearToDate.timeframe(|_| true),
            Some(Timeframe::DAY_1)
        );
        assert_eq!(TimeRange::Year.timeframe(|_| true), Some(Timeframe::DAY_1));
        assert_eq!(
            TimeRange::FiveYears.timeframe(|_| true),
            Some(Timeframe::WEEK_1)
        );
        assert_eq!(TimeRange::All.timeframe(|_| true), Some(Timeframe::MONTH_1));
        assert_eq!(
            TimeRange::All.timeframe(|timeframe| timeframe == Timeframe::DAY_1),
            Some(Timeframe::DAY_1)
        );
    }

    #[test]
    fn a_span_reaches_back_from_now() {
        assert_eq!(TimeRange::Day.start_ms(NOW), Some(NOW - DAY_MS));
        assert_eq!(TimeRange::FiveDays.start_ms(NOW), Some(NOW - 5 * DAY_MS));
        assert_eq!(TimeRange::Month.start_ms(NOW), Some(NOW - 30 * DAY_MS));
        assert_eq!(TimeRange::Year.start_ms(NOW), Some(NOW - 365 * DAY_MS));
        assert_eq!(TimeRange::All.start_ms(NOW), None);
    }

    #[test]
    fn year_to_date_starts_on_new_year() {
        // 2024-01-01 00:00 UTC.
        assert_eq!(TimeRange::YearToDate.start_ms(NOW), Some(1_704_067_200_000));
        // The first instant of a year is its own start; the last of the one before is not.
        assert_eq!(
            TimeRange::YearToDate.start_ms(1_704_067_200_000),
            Some(1_704_067_200_000)
        );
        assert_eq!(
            TimeRange::YearToDate.start_ms(1_704_067_199_999),
            Some(1_672_531_200_000)
        );
    }

    #[test]
    fn every_button_has_a_label() {
        let labels: Vec<_> = TimeRange::BUTTONS
            .iter()
            .map(|range| range.label())
            .collect();
        assert_eq!(
            labels,
            ["1D", "5D", "1M", "3M", "6M", "YTD", "1Y", "5Y", "All"]
        );
    }
}
