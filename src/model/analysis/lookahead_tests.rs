//! Truncate-and-compare: what the analysis reports with data ending at bar `k` must be reported,
//! the same, with all the data, and nothing may be reported before the bar that confirms it.

use serde_json::{Value, json};

use super::atr::atr;
use super::divergence::{DivergenceOptions, SeriesRef, divergences};
use super::features::{
    FeaturesInput, FeaturesMeta, FeaturesOptions, IndicatorInput, OutputSeries, chart_features,
};
use super::pivots::{PivotMode, zigzag_pivots};
use super::{FeatureBar, candles};

const BARS: usize = 420;
const SEED: u64 = 0x5eed_1234_abcd;

/// A fixed-seed series: two sines, a trend and noise, so the same bars come out on every run.
fn series() -> Vec<FeatureBar> {
    let mut state = SEED;
    let mut noise = move || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((state >> 33) as f64 / f64::from(1u32 << 31)) - 0.5
    };
    (0..BARS)
        .map(|i| {
            let x = i as f64;
            let close =
                100.0 + 9.0 * (x / 11.0).sin() + 4.0 * (x / 3.7).sin() + x * 0.03 + 1.5 * noise();
            let open = close - 0.8 * noise();
            let high = close.max(open) + 0.6 + noise().abs();
            let low = close.min(open) - 0.6 - noise().abs();
            FeatureBar::new(1_700_000_000_000 + i as i64 * 3_600_000, high, low, close)
                .with_open(open)
        })
        .collect()
}

/// A causal oscillator: the close against the close ten bars earlier.
fn momentum(bars: &[FeatureBar]) -> Vec<Option<f64>> {
    (0..bars.len())
        .map(|i| {
            i.checked_sub(10)
                .map(|j| bars[i].close.unwrap() - bars[j].close.unwrap())
        })
        .collect()
}

const MODES: [PivotMode; 2] = [
    PivotMode::Atr {
        multiple: 1.5,
        period: 14,
    },
    PivotMode::Percent { percent: 3.0 },
];

fn cuts() -> impl Iterator<Item = usize> {
    (30..BARS).step_by(7)
}

#[test]
fn the_series_is_deterministic_and_has_swings() {
    assert_eq!(series(), series());
    let bars = series();
    let zig = zigzag_pivots(&bars, &atr(&bars, 14), MODES[0]);
    assert!(zig.pivots.len() > 15, "{}", zig.pivots.len());
}

#[test]
fn confirmed_pivots_do_not_change_when_later_bars_arrive() {
    let bars = series();
    for mode in MODES {
        let full = zigzag_pivots(&bars, &atr(&bars, mode.atr_period()), mode);
        for k in cuts() {
            let cut = &bars[..=k];
            let part = zigzag_pivots(cut, &atr(cut, mode.atr_period()), mode);
            let expected: Vec<_> = full
                .pivots
                .iter()
                .filter(|p| p.confirmed_at.is_some_and(|c| c <= k))
                .copied()
                .collect();
            // Every pivot known at k is in the full run, identical, and nothing else is known.
            assert_eq!(part.pivots, expected, "{mode:?} cut at {k}");
        }
    }
}

#[test]
fn divergences_known_at_a_bar_are_the_same_with_all_the_data() {
    let bars = series();
    let values = momentum(&bars);
    for mode in MODES {
        let all = atr(&bars, mode.atr_period());
        let full_pivots = zigzag_pivots(&bars, &all, mode).pivots;
        let options = DivergenceOptions {
            align_window: 3,
            max_pairs: None,
        };
        let run = |bars: &[FeatureBar], pivots: &[_], values: &[Option<f64>]| {
            divergences(bars, pivots, &[SeriesRef { id: "M", values }], options)
        };
        let full = run(&bars, &full_pivots, &values);
        assert!(!full.divergences.is_empty(), "the series should diverge");
        for k in cuts() {
            let cut = &bars[..=k];
            let pivots = zigzag_pivots(cut, &atr(cut, mode.atr_period()), mode).pivots;
            let part = run(cut, &pivots, &values[..=k]);
            assert!(part.divergences.iter().all(|d| d.confirmed_at <= k));
            let known = |d: &&super::divergence::Divergence| d.confirmed_at <= k;
            // `still_valid` is about later bars by design; everything else must match.
            let mut got = part.divergences.clone();
            let mut want: Vec<_> = full.divergences.iter().filter(known).cloned().collect();
            for d in got.iter_mut().chain(want.iter_mut()) {
                d.still_valid = true;
            }
            assert_eq!(got, want, "{mode:?} cut at {k}");
            let pairs: Vec<_> = full.pairs.iter().filter(|p| p.confirmed_at <= k).collect();
            assert_eq!(
                part.pairs.iter().collect::<Vec<_>>(),
                pairs,
                "{mode:?} pairs at {k}"
            );
        }
    }
}

fn run(bars: &[FeatureBar], mode: PivotMode) -> Value {
    let values = momentum(bars);
    let output = chart_features(FeaturesInput {
        bars: bars.to_vec(),
        indicators: vec![IndicatorInput {
            name: "M".into(),
            own_pane: true,
            outputs: vec![OutputSeries {
                id: "M.m".into(),
                values,
            }],
            error: None,
        }],
        drawings: Vec::new(),
        options: FeaturesOptions {
            pivot: mode,
            align_window: 3,
            max_pivots: 100,
            include_patterns: true,
            ..FeaturesOptions::default()
        },
        meta: FeaturesMeta {
            resolution: "1h".into(),
            ..FeaturesMeta::default()
        },
    });
    serde_json::to_value(output).unwrap()
}

fn rows(output: &Value, table: &str) -> Vec<Vec<Value>> {
    serde_json::from_value(output[table]["rows"].clone()).unwrap()
}

#[test]
fn pivot_rows_with_their_labels_and_indicator_values_are_final_once_confirmed() {
    let bars = series();
    for mode in MODES {
        let full = run(&bars, mode);
        let full_rows = rows(&full, "pivots");
        // Columns: i, t, kind, price, label, confirmedI, M.m.
        assert_eq!(full["pivots"]["columns"][5], "confirmedI");
        assert!(full_rows.len() < 100, "the table must not clip the history");
        for k in cuts() {
            let part = run(&bars[..=k], mode);
            let got = rows(&part, "pivots");
            let want: Vec<_> = full_rows
                .iter()
                .filter(|r| r[5].as_u64().is_some_and(|c| c <= k as u64))
                .cloned()
                .collect();
            assert_eq!(got, want, "{mode:?} cut at {k}");
        }
    }
}

#[test]
fn the_reported_divergence_rows_are_final_once_confirmed() {
    let bars = series();
    let mode = MODES[0];
    let full = rows(&run(&bars, mode), "divergences");
    for k in cuts() {
        let part = rows(&run(&bars[..=k], mode), "divergences");
        for row in &part {
            assert!(row[7].as_u64().unwrap() <= k as u64, "{row:?} at {k}");
            // Column 8 is stillValid, which depends on later bars by design.
            let same = |r: &&Vec<Value>| r[..8] == row[..8];
            assert!(full.iter().filter(same).count() == 1, "{row:?} at {k}");
        }
    }
}

#[test]
fn candlestick_candidates_only_read_the_bars_up_to_theirs() {
    let bars = series();
    let full = candles::detect(&bars);
    for k in cuts() {
        let part = candles::detect(&bars[..=k]);
        for c in &part {
            assert!(c.index <= k);
            assert!(candles::patterns_at(&bars, c.index).contains(&c.pattern));
        }
        let expected: Vec<_> = (k.saturating_sub(candles::PATTERN_BARS - 1)..=k)
            .flat_map(|i| {
                candles::patterns_at(&bars, i)
                    .into_iter()
                    .map(move |p| (i, p))
            })
            .collect();
        let got: Vec<_> = part.iter().map(|c| (c.index, c.pattern)).collect();
        assert_eq!(got, expected, "cut at {k}");
    }
    assert!(full.len() <= candles::PATTERN_BARS * 4);
}

#[test]
fn the_same_input_gives_the_same_json_and_names_its_detector() {
    let bars = series();
    let a = run(&bars, MODES[0]);
    assert_eq!(a, run(&bars, MODES[0]));
    assert_eq!(
        a["meta"]["detector"],
        json!({
            "version": "1",
            "pivot": {"mode": "atr", "multiple": 1.5, "period": 14},
            "alignWindow": 3,
            "maxPivots": 100,
            "structureToleranceAtr": 0.05,
            "patternBars": 20,
        })
    );
    assert!(a["meta"].get("pivot").is_none());
}
