//! A market's recent daily closes, as a sparkline draws them: what a read found, and which
//! closes of a provider's daily candles fall inside the span shown.

use crate::model::Kline;

const DAY_MS: i64 = 86_400_000;

/// What is known about a market's recent closes. A market not heard about yet has no `Trend`
/// at all (it is still loading).
#[derive(Clone, Debug, PartialEq)]
pub enum Trend {
    /// Daily closes, oldest first.
    Ready(Vec<f32>),
    /// The market has no daily history to show.
    Unavailable,
}

/// Trading days an average volume is taken over.
pub const VOLUME_DAYS: usize = 30;

/// A market's volume in its newest daily candle, against its average per day. Both are read from
/// the same candles, so they are in one unit and from one feed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DayVolume {
    pub latest: f64,
    /// Over the newest [`VOLUME_DAYS`] candles, or all there are when fewer.
    pub average: f64,
}

/// The volume of daily `candles`, oldest first; `None` when the market reports none.
pub fn day_volume(candles: &[Kline]) -> Option<DayVolume> {
    let latest = candles.last()?.volume;
    let recent = &candles[candles.len().saturating_sub(VOLUME_DAYS)..];
    let average = recent.iter().map(|candle| candle.volume).sum::<f64>() / recent.len() as f64;
    (average > 0.0).then_some(DayVolume { latest, average })
}

/// The closes of the daily candles that opened within `days` calendar days of the newest one,
/// oldest first. A calendar span, not a candle count, so a stock's week is its five sessions and
/// a coin's is seven days.
pub fn closes_within(candles: &[Kline], days: u32) -> Vec<f32> {
    let Some(newest) = candles.last() else {
        return Vec::new();
    };
    let since = newest.open_time - i64::from(days.saturating_sub(1)) * DAY_MS;
    candles
        .iter()
        .filter(|candle| candle.open_time >= since)
        .map(|candle| candle.close as f32)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(index: i64, close: f64) -> Kline {
        Kline {
            open_time: index * DAY_MS,
            close_time: (index + 1) * DAY_MS - 1,
            open: close,
            high: close,
            low: close,
            close,
            volume: 0.0,
        }
    }

    #[test]
    fn keeps_the_days_of_the_span_ending_at_the_newest_candle() {
        let candles: Vec<Kline> = (0..10).map(|index| day(index, index as f64)).collect();
        assert_eq!(
            closes_within(&candles, 7),
            vec![3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0]
        );
        assert_eq!(closes_within(&candles[..3], 7), vec![0.0, 1.0, 2.0]);
        assert!(closes_within(&[], 7).is_empty());
    }

    #[test]
    fn a_span_counts_calendar_days_not_candles() {
        // Weekdays only, as a stock trades: Monday 0 to Friday 4, then Monday 7 to Friday 11.
        let candles: Vec<Kline> = [0, 1, 2, 3, 4, 7, 8, 9, 10, 11]
            .into_iter()
            .map(|index| day(index, index as f64))
            .collect();
        assert_eq!(closes_within(&candles, 7), vec![7.0, 8.0, 9.0, 10.0, 11.0]);
    }

    #[test]
    fn volume_is_the_newest_day_against_the_average_of_the_last_thirty() {
        let day = |volume: f64| Kline {
            open_time: 0,
            close_time: 0,
            open: 1.0,
            high: 1.0,
            low: 1.0,
            close: 1.0,
            volume,
        };
        let mut candles = vec![day(1_000.0)];
        candles.extend((0..29).map(|_| day(10.0)));
        candles.push(day(40.0));
        let volume = day_volume(&candles).expect("volume");
        assert_eq!(volume.latest, 40.0);
        assert!(
            (volume.average - 11.0).abs() < 1e-9,
            "the oldest day is outside"
        );
        assert_eq!(day_volume(&[day(0.0), day(0.0)]), None);
        assert_eq!(day_volume(&[]), None);
    }
}
