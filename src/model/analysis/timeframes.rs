//! Which timeframes to read together for a top-down look at a chart: a higher one for the
//! backdrop, a middle one, and the lower one to time it. Pure; `degenview_chart_features` reads
//! each with its `timeframe` argument.

use degenview_market_core::Timeframe;

/// The rungs the picker climbs, shortest first. 30m is left out: it sits between two rungs that
/// already span it, and the chart's own timeframe is always kept as it is.
const LADDER: [Timeframe; 8] = [
    Timeframe::MINUTE_1,
    Timeframe::MINUTE_5,
    Timeframe::MINUTE_15,
    Timeframe::HOUR_1,
    Timeframe::HOUR_4,
    Timeframe::DAY_1,
    Timeframe::WEEK_1,
    Timeframe::MONTH_1,
];

/// Three timeframes to read for a chart on `chart`, longest first, with no repeats.
///
/// Intraday charts (shorter than a day) read two rungs up, one rung up and the chart itself:
/// 15m gives 4h, 1h, 15m and 1h gives 1D, 4h, 1h. From a day up the chart sits in the middle:
/// 1D gives 1W, 1D, 4h and 1W gives 1M, 1W, 1D. The top rung (1M and longer) has nothing above
/// it, so it reads itself and the two below: 1M, 1W, 1D. A length between rungs (2h, 22m) is
/// placed on the longest rung not above it and kept as the chart's own entry.
pub fn analysis_timeframes(chart: Timeframe) -> Vec<Timeframe> {
    let position = LADDER
        .iter()
        .rposition(|rung| rung.nominal_ms() <= chart.nominal_ms())
        .unwrap_or(0);
    let rung = |index: usize| LADDER.get(index).copied();
    let plan = if chart.nominal_ms() < Timeframe::DAY_1.nominal_ms() {
        vec![rung(position + 2), rung(position + 1), Some(chart)]
    } else if let Some(up) = rung(position + 1) {
        vec![
            Some(up),
            Some(chart),
            position.checked_sub(1).and_then(rung),
        ]
    } else {
        vec![
            Some(chart),
            position.checked_sub(1).and_then(rung),
            position.checked_sub(2).and_then(rung),
        ]
    };
    // A missing rung (near the top) or a repeat is left out.
    let mut plan: Vec<Timeframe> = plan.into_iter().flatten().collect();
    let mut seen = Vec::new();
    plan.retain(|timeframe| {
        let fresh = !seen.contains(timeframe);
        seen.push(*timeframe);
        fresh
    });
    plan
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(text: &str) -> Vec<String> {
        analysis_timeframes(Timeframe::parse(text).unwrap())
            .iter()
            .map(|timeframe| timeframe.label())
            .collect()
    }

    #[test]
    fn intraday_charts_read_two_rungs_up() {
        assert_eq!(plan("15m"), ["4h", "1h", "15m"]);
        assert_eq!(plan("1h"), ["1D", "4h", "1h"]);
        assert_eq!(plan("4h"), ["1W", "1D", "4h"]);
        assert_eq!(plan("5m"), ["1h", "15m", "5m"]);
    }

    #[test]
    fn a_day_and_up_sits_in_the_middle() {
        assert_eq!(plan("1D"), ["1W", "1D", "4h"]);
        assert_eq!(plan("1W"), ["1M", "1W", "1D"]);
    }

    #[test]
    fn the_top_rung_reads_itself_and_two_below() {
        assert_eq!(plan("1M"), ["1M", "1W", "1D"]);
        assert_eq!(plan("1Y"), ["1Y", "1W", "1D"]);
    }

    #[test]
    fn a_length_between_rungs_keeps_itself() {
        assert_eq!(plan("2h"), ["1D", "4h", "2h"]);
        assert_eq!(plan("22m"), ["4h", "1h", "22m"]);
    }

    #[test]
    fn no_timeframe_repeats() {
        for text in ["1m", "30m", "3h", "12h", "2D", "3M"] {
            let plan = plan(text);
            let mut sorted = plan.clone();
            sorted.sort();
            sorted.dedup();
            assert_eq!(sorted.len(), plan.len(), "{text}: {plan:?}");
            assert!(!plan.is_empty());
        }
    }
}
