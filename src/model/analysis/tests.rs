use serde_json::{Value, json};

use super::atr::{atr, atr_at, last_atr};
use super::divergence::{
    DivergenceKind, DivergenceOptions, SeriesRef, Side as DivSide, divergences, still_valid,
    value_at,
};
use super::drawing_checks::{Checks, DrawingInput, DrawingKind, Side, bar_at, check_drawing};
use super::elliott::{CountPoint, Pattern, validate_elliott};
use super::features::{
    ElliottCheckError, ElliottCheckInput, FeaturesInput, FeaturesMeta, FeaturesOptions,
    IndicatorInput, OutputSeries, TimedPoint, chart_features, elliott_check,
};
use super::fib::{Confluence, Source, fib_confluence, fib_levels};
use super::levels::{Role, Zone, support_resistance};
use super::pivots::{Kind, Pivot, PivotMode, zigzag_pivots};
use super::report::{TimeFormat, num, sig};
use super::structure::{Label, Trend, market_structure};
use super::{FeatureBar, drop_non_finite};

const DAY_MS: i64 = 86_400_000;
/// 2024-01-01T00:00:00Z.
const START_MS: i64 = 1_704_067_200_000;

fn day(i: usize) -> i64 {
    START_MS + i as i64 * DAY_MS
}

fn bar(i: usize, high: f64, low: f64, close: f64) -> FeatureBar {
    FeatureBar::new(day(i), high, low, close)
}

fn pivot(index: usize, kind: Kind, price: f64) -> Pivot {
    Pivot {
        index,
        time_ms: day(index),
        kind,
        price,
        confirmed_at: Some(index + 2),
        confirmed_time_ms: Some(day(index + 2)),
    }
}

fn approx(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6, "{a} != {b}");
}

// ---- atr ----

#[test]
fn atr_seeds_with_a_simple_mean_then_smooths_like_wilder() {
    let bars = [
        bar(0, 10.0, 8.0, 9.0),
        bar(1, 11.0, 9.0, 10.0),
        bar(2, 12.0, 9.5, 11.0),
        bar(3, 11.0, 10.0, 10.5),
    ];
    // True ranges: 2 (no previous close), 2, 2.5 (|9.5 - 10| = 0.5 is smaller), 1 (|10 - 11| = 1).
    let out = atr(&bars, 3);
    assert_eq!(out[0], None);
    assert_eq!(out[1], None);
    approx(out[2].unwrap(), (2.0 + 2.0 + 2.5) / 3.0);
    approx(out[3].unwrap(), (out[2].unwrap() * 2.0 + 1.0) / 3.0);
}

#[test]
fn atr_true_range_uses_the_gap_from_the_previous_close() {
    let bars = [bar(0, 10.0, 9.0, 9.5), bar(1, 16.0, 15.0, 15.5)];
    // Range 1, but the low is 5.5 above the previous close and the high 6.5.
    approx(atr(&bars, 2)[1].unwrap(), (1.0 + 6.5) / 2.0);
}

#[test]
fn atr_carries_through_a_bar_without_high_or_low() {
    let mut gap = bar(2, 0.0, 0.0, 0.0);
    gap.high = None;
    let bars = [
        bar(0, 10.0, 8.0, 9.0),
        bar(1, 11.0, 9.0, 10.0),
        gap,
        bar(3, 12.0, 10.0, 11.0),
    ];
    let out = atr(&bars, 2);
    assert_eq!(out[2], out[1]);
    // The gap bar left the previous close at 10, so bar 3 has range 2 and gaps of 2 and 0.
    approx(out[3].unwrap(), (out[1].unwrap() + 2.0) / 2.0);
    assert_eq!(last_atr(&out), out[3]);
}

#[test]
fn atr_edge_cases() {
    assert!(atr(&[], 14).is_empty());
    assert_eq!(atr(&[bar(0, 2.0, 1.0, 1.5)], 14), vec![None]);
    assert_eq!(last_atr(&[None, None]), None);
    assert_eq!(atr_at(&[Some(1.0), None], 1), 1.0);
    assert_eq!(atr_at(&[], 3), 0.0);
}

// ---- pivots ----

fn swing_bars() -> Vec<FeatureBar> {
    [
        (100.0, 98.0),
        (105.0, 101.0),
        (110.0, 106.0),
        (104.0, 100.0),
        (99.0, 95.0),
        (101.0, 97.0),
        (108.0, 104.0),
        (115.0, 111.0),
        (112.0, 108.0),
    ]
    .iter()
    .enumerate()
    .map(|(i, (h, l))| bar(i, *h, *l, (h + l) / 2.0))
    .collect()
}

#[test]
fn zigzag_percent_mode_confirms_swings_at_the_reversal_bar() {
    let zz = zigzag_pivots(&swing_bars(), &[], PivotMode::Percent { percent: 10.0 });
    let got: Vec<_> = zz
        .pivots
        .iter()
        .map(|p| (p.kind, p.index, p.price, p.confirmed_at))
        .collect();
    assert_eq!(
        got,
        vec![
            (Kind::Low, 0, 98.0, Some(2)),
            (Kind::High, 2, 110.0, Some(4)),
            (Kind::Low, 4, 95.0, Some(6)),
        ]
    );
    assert_eq!(zz.pivots[1].confirmed_time_ms, Some(day(4)));
    let provisional = zz.provisional.unwrap();
    assert_eq!(
        (provisional.kind, provisional.index, provisional.price),
        (Kind::High, 7, 115.0)
    );
    assert_eq!(provisional.confirmed_at, None);
}

#[test]
fn zigzag_atr_mode_waits_for_the_atr() {
    let bars = swing_bars();
    let mode = PivotMode::Atr {
        multiple: 1.0,
        period: 20,
    };
    let zz = zigzag_pivots(&bars, &atr(&bars, 20), mode);
    assert!(zz.pivots.is_empty());
    assert_eq!(zz.provisional, None);

    // With ATR 2 per bar and multiple 3 the reversal has to be 6 points.
    let flat_atr = vec![Some(2.0); bars.len()];
    let zz = zigzag_pivots(
        &bars,
        &flat_atr,
        PivotMode::Atr {
            multiple: 3.0,
            period: 14,
        },
    );
    // Bar 1 rises 7 over the low of bar 0; bar 3 falls 10 under the high of bar 2.
    let got: Vec<_> = zz
        .pivots
        .iter()
        .map(|p| (p.kind, p.index, p.confirmed_at))
        .collect();
    assert_eq!(
        got[..2],
        [(Kind::Low, 0, Some(1)), (Kind::High, 2, Some(3))]
    );
}

#[test]
fn zigzag_edge_cases() {
    let mode = PivotMode::Percent { percent: 5.0 };
    assert_eq!(zigzag_pivots(&[], &[], mode).pivots.len(), 0);
    let one = zigzag_pivots(&[bar(0, 101.0, 100.0, 100.5)], &[], mode);
    assert!(one.pivots.is_empty() && one.provisional.is_none());
    let mut blank = bar(0, 0.0, 0.0, 0.0);
    blank.high = None;
    blank.low = None;
    assert!(zigzag_pivots(&[blank; 5], &[], mode).provisional.is_none());
}

// ---- structure ----

#[test]
fn structure_labels_against_the_previous_pivot_of_the_same_kind() {
    let pivots = [
        pivot(2, Kind::High, 100.0),
        pivot(4, Kind::Low, 90.0),
        pivot(6, Kind::High, 110.0),
        pivot(8, Kind::Low, 95.0),
    ];
    let s = market_structure(&pivots, 0.1);
    let labels: Vec<_> = s.pivots.iter().map(|l| l.label).collect();
    assert_eq!(labels, vec![None, None, Some(Label::HH), Some(Label::HL)]);
    assert_eq!((s.trend, s.invalidation), (Trend::Up, Some(95.0)));
}

#[test]
fn structure_downtrend_and_equal_levels() {
    let down = [
        pivot(2, Kind::High, 100.0),
        pivot(4, Kind::Low, 90.0),
        pivot(6, Kind::High, 95.0),
        pivot(8, Kind::Low, 85.0),
    ];
    let s = market_structure(&down, 0.1);
    assert_eq!(s.pivots[2].label, Some(Label::LH));
    assert_eq!(s.pivots[3].label, Some(Label::LL));
    assert_eq!((s.trend, s.invalidation), (Trend::Down, Some(95.0)));

    let equal = [
        pivot(2, Kind::High, 100.0),
        pivot(4, Kind::Low, 90.0),
        pivot(6, Kind::High, 100.04),
        pivot(8, Kind::Low, 90.0),
    ];
    let s = market_structure(&equal, 0.05);
    assert_eq!(s.pivots[2].label, Some(Label::EH));
    assert_eq!(s.pivots[3].label, Some(Label::EL));
    assert_eq!((s.trend, s.invalidation), (Trend::Range, None));
    assert_eq!(Label::EH.as_str(), "EH");
}

#[test]
fn structure_ignores_unconfirmed_pivots() {
    let mut open = pivot(6, Kind::High, 120.0);
    open.confirmed_at = None;
    let s = market_structure(&[pivot(2, Kind::High, 100.0), open], 0.0);
    assert_eq!(s.pivots.len(), 1);
    assert_eq!(market_structure(&[], 1.0).trend, Trend::Range);
}

// ---- levels ----

fn level_bars() -> Vec<FeatureBar> {
    let mut bars: Vec<FeatureBar> = (0..30).map(|i| bar(i, 95.0, 85.0, 90.0)).collect();
    bars[5] = bar(5, 99.8, 90.0, 95.0);
    bars[15] = bar(15, 100.0, 90.0, 95.0);
    bars[25] = bar(25, 100.4, 90.0, 95.0);
    bars[10] = bar(10, 95.0, 80.0, 90.0);
    bars[20] = bar(20, 100.1, 96.0, 98.0);
    bars[29] = bar(29, 95.0, 85.0, 90.0);
    bars
}

#[test]
fn zones_cluster_repeated_touches() {
    let bars = level_bars();
    let pivots = [
        pivot(5, Kind::High, 99.8),
        pivot(10, Kind::Low, 80.0),
        pivot(15, Kind::High, 100.0),
        pivot(25, Kind::High, 100.4),
    ];
    let zones = support_resistance(&bars, &pivots, &vec![Some(2.0); 30], 8);
    assert_eq!(zones.len(), 2);
    let (support, resistance) = (&zones[0], &zones[1]);
    assert_eq!(support.role, Role::Support);
    assert_eq!(
        (support.low, support.high, support.pivots, support.lows),
        (80.0, 80.0, 1, 1)
    );
    approx(support.distance_atr, 5.0);
    approx(support.score, 2.0 + 10.0 / 29.0);

    assert_eq!(resistance.role, Role::Resistance);
    approx(resistance.mid, 100.1);
    assert_eq!(
        (resistance.pivots, resistance.highs, resistance.lows),
        (3, 3, 0)
    );
    assert_eq!((resistance.first_index, resistance.last_index), (5, 25));
    // Only bar 20 reaches 99.8..100.4 besides the three pivot bars.
    assert_eq!(resistance.bar_touches, 1);
    approx(resistance.distance_atr, 5.05);
    approx(resistance.score, 6.0 + 0.5 + 25.0 / 29.0);
}

#[test]
fn zones_keep_the_best_and_report_by_price() {
    let bars = level_bars();
    let pivots = [
        pivot(5, Kind::High, 99.8),
        pivot(10, Kind::Low, 80.0),
        pivot(15, Kind::High, 100.0),
    ];
    let zones = support_resistance(&bars, &pivots, &vec![Some(2.0); 30], 1);
    assert_eq!(zones.len(), 1);
    assert_eq!(zones[0].role, Role::Resistance);
}

#[test]
fn zones_need_an_atr_a_close_and_confirmed_pivots() {
    let bars = level_bars();
    let pivots = [pivot(5, Kind::High, 99.8)];
    assert!(support_resistance(&bars, &pivots, &[None; 30], 8).is_empty());
    assert!(support_resistance(&bars, &pivots, &vec![Some(0.0); 30], 8).is_empty());
    assert!(support_resistance(&[], &pivots, &[], 8).is_empty());
    let mut late = pivot(5, Kind::High, 99.8);
    late.confirmed_at = Some(99);
    assert!(support_resistance(&bars, &[late], &vec![Some(2.0); 30], 8).is_empty());
}

// ---- fib ----

fn fib_pivots() -> Vec<Pivot> {
    vec![
        pivot(0, Kind::Low, 100.0),
        pivot(10, Kind::High, 120.0),
        pivot(20, Kind::Low, 108.0),
        pivot(30, Kind::High, 130.0),
    ]
}

fn zone_at(mid: f64) -> Zone {
    Zone {
        low: mid,
        high: mid,
        mid,
        role: Role::Support,
        pivots: 2,
        highs: 0,
        lows: 2,
        first_index: 0,
        last_index: 1,
        bar_touches: 0,
        distance_atr: 0.0,
        score: 1.0,
    }
}

#[test]
fn fib_levels_cover_the_last_legs() {
    let levels = fib_levels(&fib_pivots(), 3);
    assert_eq!(levels.len(), 21);
    // The 0.5 retracement of the up leg ending at 130 (from 108): 130 - 22 * 0.5.
    let mid = levels
        .iter()
        .find(|l| l.leg == 30 && l.ratio == 0.5)
        .unwrap();
    approx(mid.price, 119.0);
    // A down leg (120 to 108) extends below its end: 120 + (-12) * 1.272.
    let ext = levels
        .iter()
        .find(|l| l.leg == 20 && l.ratio == 1.272)
        .unwrap();
    approx(ext.price, 104.736);
    assert_eq!(fib_levels(&fib_pivots(), 1).len(), 7);
    assert!(fib_levels(&fib_pivots()[..1], 3).is_empty());
    let flat = [pivot(0, Kind::Low, 100.0), pivot(5, Kind::High, 100.0)];
    assert!(fib_levels(&flat, 3).is_empty());
}

#[test]
fn fib_confluence_joins_legs_and_a_zone() {
    let levels = fib_levels(&fib_pivots(), 3);
    let found = fib_confluence(&levels, &[zone_at(112.5)], 1.0, 8);
    assert_eq!(found.len(), 2);
    // 0.382 of leg 10 (112.36), the zone (112.5), 0.382 of leg 20 (112.584), 0.786 of leg 30 (112.708).
    let best: &Confluence = &found[0];
    assert_eq!((best.leg_count, best.zone_hit, best.distinct), (3, true, 4));
    approx(best.price, (112.36 + 112.5 + 112.584 + 112.708) / 4.0);
    approx(best.low, 112.36);
    approx(best.high, 112.708);
    let labels: Vec<_> = best.sources.iter().map(Source::label).collect();
    assert_eq!(labels, ["0.382@10", "zone", "0.382@20", "0.786@30"]);
    // 115.28 (0.236 of leg 10) and 115.416 (0.618 of leg 20) meet without a zone.
    assert_eq!((found[1].leg_count, found[1].zone_hit), (2, false));
    assert!(found[0].price < found[1].price);
}

#[test]
fn fib_confluence_limits_and_guards() {
    let levels = fib_levels(&fib_pivots(), 3);
    assert!(fib_confluence(&levels, &[], 0.0, 8).is_empty());
    assert_eq!(fib_confluence(&levels, &[zone_at(112.5)], 1.0, 1).len(), 1);
    // A lone zone is one source: no confluence.
    assert!(fib_confluence(&[], &[zone_at(1.0)], 1.0, 8).is_empty());
}

// ---- divergence ----

fn quiet_bars(n: usize) -> Vec<FeatureBar> {
    (0..n).map(|i| bar(i, 101.0, 96.0, 99.0)).collect()
}

fn values(n: usize, set: &[(usize, f64)]) -> Vec<Option<f64>> {
    let mut v = vec![None; n];
    for (i, x) in set {
        v[*i] = Some(*x);
    }
    v
}

fn run(
    pivots: &[Pivot],
    series: &[SeriesRef],
    window: usize,
) -> super::divergence::DivergenceReport {
    divergences(
        &quiet_bars(30),
        pivots,
        series,
        DivergenceOptions {
            align_window: window,
            max_pairs: None,
        },
    )
}

#[test]
fn regular_bullish_divergence_lower_low_higher_indicator() {
    let rsi = values(30, &[(10, 30.0), (20, 35.0)]);
    let series = [SeriesRef {
        id: "RSI.rsi",
        values: &rsi,
    }];
    let report = run(
        &[pivot(10, Kind::Low, 100.0), pivot(20, Kind::Low, 95.0)],
        &series,
        0,
    );
    let [d] = report.divergences.as_slice() else {
        panic!("{:?}", report.divergences)
    };
    assert_eq!(
        (d.kind, d.side),
        (DivergenceKind::Regular, DivSide::Bullish)
    );
    assert_eq!((d.p1.index, d.p2.index, d.confirmed_at), (10, 20, 22));
    approx(d.price_delta, -5.0);
    approx(d.indicator_delta, 5.0);
    assert_eq!((d.p1.value, d.p2.value), (30.0, 35.0));
    assert!(d.still_valid);
    let pair = report.pairs[0];
    assert_eq!(
        (
            pair.kind,
            pair.checked,
            pair.skipped,
            pair.regular,
            pair.hidden,
            pair.none
        ),
        (Kind::Low, 1, 0, 1, 0, 0)
    );
}

#[test]
fn hidden_bullish_divergence_higher_low_lower_indicator() {
    let rsi = values(30, &[(10, 35.0), (20, 30.0)]);
    let series = [SeriesRef {
        id: "RSI.rsi",
        values: &rsi,
    }];
    let report = run(
        &[pivot(10, Kind::Low, 95.0), pivot(20, Kind::Low, 98.0)],
        &series,
        0,
    );
    assert_eq!(report.divergences[0].kind, DivergenceKind::Hidden);
    assert_eq!(report.divergences[0].side, DivSide::Bullish);
    assert_eq!(report.pairs[0].hidden, 1);
}

#[test]
fn regular_bearish_divergence_and_agreement_is_none() {
    let rsi = values(30, &[(10, 70.0), (20, 65.0), (25, 80.0)]);
    let series = [SeriesRef {
        id: "RSI.rsi",
        values: &rsi,
    }];
    let report = run(
        &[pivot(10, Kind::High, 110.0), pivot(20, Kind::High, 115.0)],
        &series,
        0,
    );
    let d = &report.divergences[0];
    assert_eq!(
        (d.kind, d.side),
        (DivergenceKind::Regular, DivSide::Bearish)
    );

    // The indicator agrees with a higher high: counted as none, no row.
    let agree = values(30, &[(10, 65.0), (20, 70.0)]);
    let series = [SeriesRef {
        id: "RSI.rsi",
        values: &agree,
    }];
    let report = run(
        &[pivot(10, Kind::High, 110.0), pivot(20, Kind::High, 115.0)],
        &series,
        0,
    );
    assert!(report.divergences.is_empty());
    assert_eq!((report.pairs[0].checked, report.pairs[0].none), (1, 1));
}

#[test]
fn series_without_a_value_are_skipped_and_pairs_need_two_pivots() {
    let empty = values(30, &[(10, 30.0)]);
    let series = [SeriesRef {
        id: "X",
        values: &empty,
    }];
    let report = run(
        &[pivot(10, Kind::Low, 100.0), pivot(20, Kind::Low, 95.0)],
        &series,
        0,
    );
    assert_eq!((report.pairs[0].checked, report.pairs[0].skipped), (0, 1));
    assert!(
        run(&[pivot(10, Kind::Low, 100.0)], &series, 0)
            .pairs
            .is_empty()
    );
    // Pivots of different kinds never pair.
    assert!(
        run(
            &[pivot(10, Kind::Low, 100.0), pivot(20, Kind::High, 95.0)],
            &series,
            0
        )
        .pairs
        .is_empty()
    );
}

#[test]
fn max_pairs_keeps_the_latest_of_each_kind() {
    let pivots = [
        pivot(2, Kind::Low, 100.0),
        pivot(6, Kind::Low, 99.0),
        pivot(10, Kind::Low, 98.0),
        pivot(14, Kind::Low, 97.0),
    ];
    let report = divergences(
        &quiet_bars(30),
        &pivots,
        &[],
        DivergenceOptions {
            align_window: 0,
            max_pairs: Some(2),
        },
    );
    let p2s: Vec<_> = report.pairs.iter().map(|p| p.p2_index).collect();
    assert_eq!(p2s, vec![10, 14]);
}

#[test]
fn value_at_aligns_without_looking_past_the_confirming_bar() {
    let p = pivot(10, Kind::Low, 90.0);
    let mut v = values(30, &[(8, 33.0), (9, 28.0), (10, 30.0), (11, 40.0)]);
    assert_eq!(value_at(&v, &p, 0), Some(30.0));
    assert_eq!(value_at(&v, &p, 2), Some(28.0));
    // Bar 13 is after the confirming bar 12: not allowed to count.
    v[13] = Some(1.0);
    assert_eq!(value_at(&v, &p, 5), Some(28.0));
    let high = pivot(10, Kind::High, 90.0);
    assert_eq!(value_at(&v, &high, 2), Some(40.0));
    v[10] = Some(f64::NAN);
    assert_eq!(value_at(&v, &p, 0), None);
}

#[test]
fn still_valid_breaks_when_a_later_bar_goes_beyond() {
    let mut bars = quiet_bars(30);
    let low = pivot(10, Kind::Low, 96.0);
    assert!(still_valid(&bars, &low));
    bars[20].low = Some(95.5);
    assert!(!still_valid(&bars, &low));
    let high = pivot(10, Kind::High, 101.0);
    assert!(still_valid(&quiet_bars(30), &high));
}

// ---- elliott ----

/// Bars along the path through the points, each point on its bar's extreme.
fn elliott_bars(n: usize, points: &[(usize, f64)]) -> Vec<FeatureBar> {
    let mut bars: Vec<FeatureBar> = (0..n)
        .map(|i| {
            let seg = points.windows(2).find(|w| i >= w[0].0 && i <= w[1].0);
            let v = seg.map_or(points[0].1, |w| {
                w[0].1 + (w[1].1 - w[0].1) * (i - w[0].0) as f64 / (w[1].0 - w[0].0) as f64
            });
            bar(i, v + 0.2, v - 0.2, v)
        })
        .collect();
    for (k, (i, price)) in points.iter().enumerate() {
        let high = points[(k + 1).min(points.len() - 1)].1 < *price
            || (k == points.len() - 1 && points[k - 1].1 < *price);
        bars[*i] = if high {
            bar(*i, *price, price - 0.4, price - 0.2)
        } else {
            bar(*i, price + 0.4, *price, price + 0.2)
        };
    }
    bars
}

fn count(points: &[(usize, f64)]) -> Vec<CountPoint> {
    points
        .iter()
        .map(|&(index, price)| CountPoint { index, price })
        .collect()
}

const IMPULSE: [(usize, f64); 6] = [
    (0, 100.0),
    (10, 120.0),
    (15, 110.0),
    (30, 150.0),
    (38, 135.0),
    (50, 160.0),
];

fn rule_failures(r: &super::elliott::ElliottResult) -> Vec<&str> {
    r.hard_rules
        .iter()
        .filter(|h| !h.pass)
        .map(|h| h.rule.as_str())
        .collect()
}

#[test]
fn a_clean_impulse_is_valid_with_a_guideline_score() {
    let bars = elliott_bars(60, &IMPULSE);
    let r = validate_elliott(&bars, 1.0, Pattern::Impulse, &count(&IMPULSE));
    assert!(r.valid, "{:?}", r.hard_rules);
    assert_eq!(r.direction, Some("up"));
    assert_eq!(r.hard_rules.len(), 9);
    let names: Vec<_> = r
        .guidelines
        .iter()
        .map(|g| (g.name.as_str(), g.pass))
        .collect();
    assert_eq!(
        names,
        [
            ("wave2Retracement", true),
            ("wave3ToWave1", true),
            ("wave4Retracement", true),
            ("alternation", true),
            ("wave5Size", false),
        ]
    );
    approx(r.guideline_score, 0.8);
    assert_eq!(
        r.verdict,
        "valid count candidate (4/5 guidelines met); a rule check, not a forecast"
    );
    assert!(r.anchor_issues.is_empty());
}

#[test]
fn a_down_impulse_mirrors_an_up_impulse() {
    let mirrored: Vec<(usize, f64)> = IMPULSE.iter().map(|&(i, p)| (i, 300.0 - p)).collect();
    let bars = elliott_bars(60, &mirrored);
    let r = validate_elliott(&bars, 1.0, Pattern::Impulse, &count(&mirrored));
    assert!(r.valid, "{:?}", r.hard_rules);
    assert_eq!(r.direction, Some("down"));
    approx(r.guideline_score, 0.8);
}

#[test]
fn an_impulse_with_a_short_wave_three_and_an_overlap_names_the_rules() {
    let pts = [
        (0, 100.0),
        (10, 120.0),
        (15, 108.0),
        (30, 125.0),
        (38, 115.0),
        (50, 140.0),
    ];
    let r = validate_elliott(&elliott_bars(60, &pts), 1.0, Pattern::Impulse, &count(&pts));
    assert!(!r.valid);
    assert_eq!(rule_failures(&r), ["wave3NotShortest", "wave4OutsideWave1"]);
    assert_eq!(
        r.verdict,
        "not a valid count: wave3NotShortest, wave4OutsideWave1"
    );

    // The same overlap is allowed in a diagonal.
    let d = validate_elliott(
        &elliott_bars(60, &pts),
        1.0,
        Pattern::Diagonal,
        &count(&pts),
    );
    assert_eq!(rule_failures(&d), ["wave3NotShortest"]);
}

#[test]
fn wave_two_beyond_the_start_fails() {
    let pts = [
        (0, 100.0),
        (10, 120.0),
        (15, 95.0),
        (30, 150.0),
        (38, 135.0),
        (50, 160.0),
    ];
    let r = validate_elliott(&elliott_bars(60, &pts), 1.0, Pattern::Impulse, &count(&pts));
    assert_eq!(rule_failures(&r), ["wave2WithinWave1"]);
}

#[test]
fn the_gates_stop_the_check_in_order() {
    let bars = elliott_bars(60, &IMPULSE);
    let r = validate_elliott(&bars, 1.0, Pattern::Impulse, &count(&IMPULSE[..4]));
    assert_eq!(r.verdict, "not a valid count: pointCount");
    assert_eq!(r.hard_rules.len(), 1);
    assert_eq!(r.direction, None);

    let mut pts = IMPULSE;
    pts[5].0 = 99;
    let r = validate_elliott(&bars, 1.0, Pattern::Impulse, &count(&pts));
    assert_eq!(r.verdict, "not a valid count: indicesInRange");

    let mut pts = IMPULSE;
    pts[3].0 = 15;
    let r = validate_elliott(&bars, 1.0, Pattern::Impulse, &count(&pts));
    assert_eq!(r.verdict, "not a valid count: indicesIncreasing");

    let mut pts = IMPULSE;
    pts[2].1 = 125.0;
    let r = validate_elliott(&bars, 1.0, Pattern::Impulse, &count(&pts));
    assert_eq!(r.verdict, "not a valid count: alternation");
    assert_eq!(r.hard_rules.len(), 4);
}

#[test]
fn a_point_that_is_not_the_extreme_of_its_segment_fails() {
    let mut bars = elliott_bars(60, &IMPULSE);
    bars[20].high = Some(170.0);
    let r = validate_elliott(&bars, 1.0, Pattern::Impulse, &count(&IMPULSE));
    assert_eq!(rule_failures(&r), ["extremeOfSegment"]);
}

#[test]
fn points_off_their_bar_are_reported_in_atr() {
    let mut pts = IMPULSE;
    pts[5].1 = 162.0;
    let r = validate_elliott(
        &elliott_bars(60, &IMPULSE),
        1.0,
        Pattern::Impulse,
        &count(&pts),
    );
    let [issue] = r.anchor_issues.as_slice() else {
        panic!("{:?}", r.anchor_issues)
    };
    assert_eq!((issue.point, issue.index), (5, 50));
    approx(issue.bar_price, 160.0);
    approx(issue.off_atr.unwrap(), 2.0);
    // Without an ATR any miss counts.
    let r = validate_elliott(
        &elliott_bars(60, &IMPULSE),
        0.0,
        Pattern::Impulse,
        &count(&pts),
    );
    assert_eq!(r.anchor_issues[0].off_atr, None);
}

#[test]
fn zigzag_and_flat_rules() {
    let zig = [(0, 100.0), (10, 120.0), (20, 110.0), (35, 135.0)];
    let r = validate_elliott(&elliott_bars(40, &zig), 1.0, Pattern::Zigzag, &count(&zig));
    assert!(r.valid, "{:?}", r.hard_rules);
    approx(r.guideline_score, 1.0);
    assert_eq!(r.guidelines[0].name, "cToA");

    // B above the start of A fully retraced it; C short of A's end.
    let bad = [(0, 100.0), (10, 120.0), (20, 98.0), (35, 115.0)];
    let r = validate_elliott(&elliott_bars(40, &bad), 1.0, Pattern::Zigzag, &count(&bad));
    assert_eq!(rule_failures(&r), ["bUnderFullRetracement", "cPassesAEnd"]);

    let flat = [(0, 100.0), (10, 120.0), (20, 101.0), (35, 121.0)];
    let r = validate_elliott(&elliott_bars(40, &flat), 1.0, Pattern::Flat, &count(&flat));
    assert!(r.valid, "{:?}", r.hard_rules);
    let shallow = [(0, 100.0), (10, 120.0), (20, 110.0), (35, 119.0)];
    let r = validate_elliott(
        &elliott_bars(40, &shallow),
        1.0,
        Pattern::Flat,
        &count(&shallow),
    );
    assert_eq!(rule_failures(&r), ["bRetracesMostOfA"]);
}

#[test]
fn pattern_serializes_lowercase() {
    assert_eq!(
        serde_json::to_value(Pattern::Zigzag).unwrap(),
        json!("zigzag")
    );
    assert_eq!(
        serde_json::from_value::<Pattern>(json!("flat")).unwrap(),
        Pattern::Flat
    );
}

// ---- drawing checks ----

fn rising_bars() -> Vec<FeatureBar> {
    (0..20)
        .map(|i| bar(i, 102.0 + i as f64, 100.0 + i as f64, 101.0 + i as f64))
        .collect()
}

fn drawing(kind: DrawingKind, anchors: &[(usize, f64)]) -> DrawingInput {
    DrawingInput {
        id: "d1".into(),
        type_name: "trend_line".into(),
        kind,
        label: None,
        anchors: anchors.iter().map(|&(i, p)| (day(i), p)).collect(),
    }
}

#[test]
fn a_support_line_through_the_lows_touches_every_bar() {
    let bars = rising_bars();
    let atr = vec![Some(1.0); 20];
    let line = drawing(DrawingKind::TrendLine, &[(0, 100.0), (10, 110.0)]);
    let check = check_drawing(&line, &bars, &atr, &[]);
    assert_eq!(
        check.checks,
        Some(Checks::Line {
            side: Side::Support,
            touches: 18,
            close_violations: 0,
            last_violation_i: None
        })
    );
    assert!(check.issues.is_empty(), "{:?}", check.issues);
    assert_eq!(check.anchors[0].bar_index, Some(0));
    assert_eq!(check.anchors[1].on_extreme, Some(true));
}

#[test]
fn closes_beyond_the_line_and_off_extreme_anchors_are_issues() {
    let bars = rising_bars();
    let atr = vec![Some(1.0); 20];
    let pivots = [pivot(9, Kind::Low, 109.0)];
    // Bar 10 spans 110 to 112; 110.8 is 0.8 above its low. The line is steeper than the closes,
    // which stay 0.52 or more under it from bar 19 on.
    let line = drawing(DrawingKind::TrendLine, &[(0, 100.0), (10, 110.8)]);
    let check = check_drawing(&line, &bars, &atr, &pivots);
    assert_eq!(check.issues[0], "anchor 2 is 0.80 ATR from the bar's low");
    assert!(
        check.issues[1].contains("closes beyond the line after anchor 2"),
        "{:?}",
        check.issues
    );
    assert_eq!(check.anchors[1].nearest_pivot.unwrap().index, 9);
    assert_eq!(check.anchors[1].bars_off, Some(-1));
}

#[test]
fn a_violated_support_line_counts_the_close_below_it() {
    let mut bars = rising_bars();
    bars[15].close = Some(110.0);
    let line = drawing(DrawingKind::TrendLine, &[(0, 100.0), (10, 110.0)]);
    let check = check_drawing(&line, &bars, &vec![Some(1.0); 20], &[]);
    let Some(Checks::Line {
        close_violations,
        last_violation_i,
        ..
    }) = check.checks
    else {
        panic!()
    };
    assert_eq!((close_violations, last_violation_i), (1, Some(15)));
    assert_eq!(
        check.issues,
        ["1 closes beyond the line after anchor 2, last at bar 15"]
    );
}

#[test]
fn a_line_nothing_touches_is_flagged_and_a_ray_with_two_anchors_is_a_line() {
    let line = drawing(DrawingKind::Ray, &[(0, 90.0), (10, 90.0)]);
    let check = check_drawing(&line, &rising_bars(), &vec![Some(1.0); 20], &[]);
    assert!(matches!(
        check.checks,
        Some(Checks::Line { touches: 0, .. })
    ));
    assert!(
        check
            .issues
            .contains(&"no touches after the anchors".to_string())
    );
}

#[test]
fn a_horizontal_line_counts_touches_and_closes_each_side() {
    let h = drawing(DrawingKind::HorizontalLine, &[(0, 105.0)]);
    let check = check_drawing(&h, &rising_bars(), &vec![Some(1.0); 20], &[]);
    // Touches: bar 3 by its high (105) and bar 5 by its low (105). Closes 101..=120: bar 4 closes on it.
    assert_eq!(
        check.checks,
        Some(Checks::Level {
            level: 105.0,
            touches: 2,
            closes_above: 15,
            closes_below: 4
        })
    );
    let ray = drawing(DrawingKind::Ray, &[(5, 105.0)]);
    let check = check_drawing(&ray, &rising_bars(), &vec![Some(1.0); 20], &[]);
    // From bar 5 on, without bar 5: no touches, 14 closes above.
    assert_eq!(
        check.checks,
        Some(Checks::Level {
            level: 105.0,
            touches: 0,
            closes_above: 14,
            closes_below: 0
        })
    );
}

#[test]
fn drawings_outside_the_window_and_other_types() {
    let before = DrawingInput {
        anchors: vec![(START_MS - 10 * DAY_MS, 100.0)],
        ..drawing(DrawingKind::HorizontalLine, &[])
    };
    let check = check_drawing(&before, &rising_bars(), &[], &[]);
    assert_eq!(check.issues, ["outside window"]);
    assert_eq!(check.checks, None);

    let other = drawing(DrawingKind::Other, &[(3, 103.0), (7, 107.0)]);
    let check = check_drawing(&other, &rising_bars(), &vec![Some(1.0); 20], &[]);
    assert_eq!((check.checks, check.anchors.len()), (None, 2));

    let bars = rising_bars();
    assert_eq!(bar_at(&bars, day(3) + 1, DAY_MS), Some(3));
    assert_eq!(bar_at(&bars, day(19) + DAY_MS - 1, DAY_MS), Some(19));
    assert_eq!(bar_at(&bars, day(19) + DAY_MS, DAY_MS), None);
    assert_eq!(bar_at(&bars, day(0) - 1, DAY_MS), None);
    assert_eq!(bar_at(&[], 0, DAY_MS), None);
}

// ---- report helpers ----

#[test]
fn numbers_round_to_significant_digits_and_drop_non_finite() {
    assert_eq!(sig(187.54321, 6), Some(187.543));
    assert_eq!(sig(0.000123456789, 4), Some(0.0001235));
    assert_eq!(sig(-1234.5678, 4), Some(-1235.0));
    assert_eq!(sig(0.0, 4), Some(0.0));
    assert_eq!(sig(f64::NAN, 4), None);
    assert_eq!(num(Some(f64::INFINITY), 4), Value::Null);
    assert_eq!(num(None, 4), Value::Null);
    assert_eq!(num(Some(71.23456), 4), json!(71.23));
}

#[test]
fn times_print_as_dates_for_daily_and_coarser_else_to_the_minute() {
    let t = START_MS + 3 * DAY_MS + 13 * 3_600_000 + 5 * 60_000;
    for r in ["1d", "1D", "D", "1W", "1M"] {
        assert_eq!(TimeFormat::for_resolution(r).format(t), "2024-01-04", "{r}");
    }
    for r in ["1m", "15m", "1h", "4h", "1s"] {
        assert_eq!(
            TimeFormat::for_resolution(r).format(t),
            "2024-01-04T13:05",
            "{r}"
        );
    }
    assert_eq!(
        TimeFormat::for_resolution("1h").format(0),
        "1970-01-01T00:00"
    );
}

#[test]
fn bars_with_a_non_finite_price_are_dropped() {
    let mut bad = bar(1, 2.0, 1.0, 1.5);
    bad.close = Some(f64::NAN);
    let mut missing = bar(2, 2.0, 1.0, 1.5);
    missing.close = None;
    let (kept, keep) = drop_non_finite(&[bar(0, 2.0, 1.0, 1.5), bad, missing]);
    assert_eq!(keep, [true, false, true]);
    assert_eq!(kept.len(), 2);
}

// ---- chart_features ----

fn synthetic_bars(n: usize) -> Vec<FeatureBar> {
    (0..n)
        .map(|i| {
            let x = i as f64;
            let close = 100.0 + 20.0 * (x / 25.0).sin() + 9.0 * (x / 4.0).sin();
            let wiggle = 0.8 + 0.5 * (x * 1.3).sin().abs();
            bar(i, close + wiggle, close - wiggle, close)
        })
        .collect()
}

fn oscillator(bars: &[FeatureBar]) -> Vec<Option<f64>> {
    (0..bars.len())
        .map(|i| {
            (i >= 5).then(|| 50.0 + 2.0 * (bars[i].close.unwrap() - bars[i - 5].close.unwrap()))
        })
        .collect()
}

fn full_input(n: usize) -> FeaturesInput {
    let bars = synthetic_bars(n);
    let rsi = oscillator(&bars);
    let ema: Vec<Option<f64>> = bars.iter().map(|b| b.close).collect();
    let indicator =
        |name: &str, own_pane: bool, id: &str, values: Vec<Option<f64>>| IndicatorInput {
            name: name.into(),
            own_pane,
            outputs: vec![OutputSeries {
                id: id.into(),
                values,
            }],
            error: None,
        };
    let at = |i: usize| bars[i.min(n.saturating_sub(1))];
    let drawings = if n == 0 {
        Vec::new()
    } else {
        vec![
            DrawingInput {
                id: "t1".into(),
                type_name: "trend_line".into(),
                kind: DrawingKind::TrendLine,
                label: Some("rising".into()),
                anchors: vec![
                    (at(20).time_ms, at(20).low.unwrap()),
                    (at(60).time_ms, at(60).low.unwrap()),
                ],
            },
            DrawingInput {
                id: "h1".into(),
                type_name: "horizontal_line".into(),
                kind: DrawingKind::HorizontalLine,
                label: None,
                anchors: vec![(at(100).time_ms, 110.0)],
            },
            DrawingInput {
                id: "x1".into(),
                type_name: "rectangle".into(),
                kind: DrawingKind::Other,
                label: None,
                anchors: vec![(at(10).time_ms, 100.0)],
            },
        ]
    };
    FeaturesInput {
        indicators: vec![
            indicator("RSI", true, "RSI.rsi", rsi.clone()),
            indicator("EMA", false, "EMA.ema", ema),
            indicator(
                "RSI",
                true,
                "RSI.rsi",
                rsi.iter().map(|v| v.map(|v| v * 0.5)).collect(),
            ),
            indicator("Flat", true, "Flat.x", vec![Some(7.0); n]),
            IndicatorInput {
                name: "Broken".into(),
                own_pane: true,
                outputs: vec![],
                error: Some("boom".into()),
            },
        ],
        drawings,
        options: FeaturesOptions::default(),
        meta: FeaturesMeta {
            workspace_id: "3".into(),
            chart_id: "12".into(),
            provider: "yfinance".into(),
            symbol: "AAPL".into(),
            resolution: "1d".into(),
            has_more_before: true,
        },
        bars,
    }
}

fn to_json(input: FeaturesInput) -> Value {
    serde_json::to_value(chart_features(input)).unwrap()
}

#[test]
fn features_on_300_bars_have_the_documented_shape_and_stay_small() {
    let out = chart_features(full_input(300));
    let text = serde_json::to_string(&out).unwrap();
    println!("chart_features output on 300 bars: {} bytes", text.len());
    assert!(text.len() < 24_000, "{} bytes", text.len());
    let v: Value = serde_json::from_str(&text).unwrap();

    let meta = &v["meta"];
    assert_eq!(meta["workspace_id"], "3");
    assert_eq!(meta["chart_id"], "12");
    assert_eq!(meta["barCount"], 300);
    assert_eq!(meta["first"], "2024-01-01");
    assert_eq!(meta["last"], "2024-10-26");
    assert_eq!(
        meta["detector"]["pivot"],
        json!({"mode": "atr", "multiple": 3.0, "period": 14})
    );
    assert_eq!(meta["detector"]["version"], "1");
    assert_eq!(meta["detector"]["alignWindow"], 2);
    assert_eq!(meta["priceStep"], Value::Null);
    assert!(meta["atrLast"].as_f64().unwrap() > 0.0);

    let cols: Vec<&str> = v["pivots"]["columns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c.as_str().unwrap())
        .collect();
    // The constant series is gone and the duplicate is numbered.
    assert_eq!(
        cols,
        [
            "i",
            "t",
            "kind",
            "price",
            "label",
            "confirmedI",
            "RSI.rsi",
            "EMA.ema",
            "RSI.rsi #2"
        ]
    );
    let rows = v["pivots"]["rows"].as_array().unwrap();
    assert!(rows.len() >= 20 && rows.len() <= 40, "{}", rows.len());
    for row in rows {
        assert_eq!(row.as_array().unwrap().len(), cols.len());
        assert!(matches!(row[2].as_str(), Some("H" | "L")));
        assert!(row[1].as_str().unwrap().len() == 10);
        assert!(row[5].as_u64().unwrap() >= row[0].as_u64().unwrap());
    }
    // Pivots alternate between highs and lows.
    for w in rows.windows(2) {
        assert_ne!(w[0][2], w[1][2]);
    }

    assert_eq!(v["levels"]["columns"].as_array().unwrap().len(), 10);
    assert!(v["levels"]["rows"].as_array().unwrap().len() <= 8);
    assert_eq!(
        v["fibConfluence"]["columns"],
        json!(["price", "low", "high", "legs", "zone", "sources"])
    );
    assert!(v["fibConfluence"]["rows"].as_array().unwrap().len() <= 8);
    assert_eq!(v["divergences"]["columns"].as_array().unwrap().len(), 9);
    assert!(v["divergences"]["rows"].as_array().unwrap().len() <= 30);
    assert_eq!(v["pairs"]["columns"].as_array().unwrap().len(), 9);
    assert!(!v["pairs"]["rows"].as_array().unwrap().is_empty());
    assert_eq!(
        v["divergenceSkipped"],
        json!([{"series": "EMA.ema", "reason": "overlay"}])
    );

    assert!(v["structure"]["lastLabels"].as_array().unwrap().len() <= 6);
    assert!(["up", "down", "range"].contains(&v["structure"]["trend"].as_str().unwrap()));
    assert!(v["provisional"]["i"].as_u64().is_some());

    let indicators = v["indicators"].as_array().unwrap();
    assert_eq!(indicators.len(), 5);
    assert_eq!(indicators[0]["pane"], "own");
    assert!(indicators[0]["outputs"]["RSI.rsi"].is_number());
    assert_eq!(indicators[1]["pane"], "overlay");
    assert_eq!(indicators[3]["outputs"], json!({}));
    assert_eq!(indicators[4]["error"], "boom");

    let drawings = v["drawings"].as_array().unwrap();
    assert_eq!(drawings.len(), 3);
    assert_eq!(drawings[0]["type"], "trend_line");
    assert_eq!(drawings[0]["label"], "rising");
    assert!(drawings[0]["checks"]["touches"].is_number());
    assert!(drawings[1]["checks"]["level"].is_number());
    assert!(drawings[2].get("checks").is_none());
    assert_eq!(v["drawingsOmitted"], 0);
}

#[test]
fn features_prices_carry_six_digits_and_indicators_four() {
    let digits = |v: &Value| {
        v.to_string()
            .replace(['.', '-'], "")
            .trim_start_matches('0')
            .len()
    };
    let v = to_json(full_input(300));
    for row in v["pivots"]["rows"].as_array().unwrap() {
        assert!(digits(&row[3]) <= 6, "{}", row[3]);
        for column in 6..9 {
            assert!(digits(&row[column]) <= 4, "{}", row[column]);
        }
    }
}

#[test]
fn features_options_choose_the_sections_and_the_pivot_mode() {
    let mut input = full_input(300);
    input.options.include_levels = false;
    input.options.pivot = PivotMode::Percent { percent: 4.0 };
    input.options.max_pivots = 5;
    let v = to_json(input);
    assert!(v.get("levels").is_none());
    assert!(v.get("fibConfluence").is_some());
    assert_eq!(
        v["meta"]["detector"]["pivot"],
        json!({"mode": "percent", "percent": 4.0})
    );
    assert_eq!(v["pivots"]["rows"].as_array().unwrap().len(), 5);

    let mut input = full_input(300);
    input.options.include_fib = false;
    let v = to_json(input);
    assert!(v.get("fibConfluence").is_none());
    assert!(v.get("levels").is_some());

    let mut input = full_input(300);
    (input.options.include_fib, input.options.include_levels) = (false, false);
    let v = to_json(input);
    assert!(v.get("fibConfluence").is_none() && v.get("levels").is_none());
}

#[test]
fn features_cap_the_drawings_and_report_the_rest() {
    let mut input = full_input(120);
    let template = input.drawings[2].clone();
    input.drawings = (0..35)
        .map(|i| DrawingInput {
            id: format!("d{i}"),
            ..template.clone()
        })
        .collect();
    let v = to_json(input);
    assert_eq!(v["drawings"].as_array().unwrap().len(), 30);
    assert_eq!(v["drawingsOmitted"], 5);
}

#[test]
fn features_intraday_times_carry_the_minute() {
    let mut input = full_input(200);
    input.meta.resolution = "1h".into();
    let v = to_json(input);
    assert_eq!(v["meta"]["first"], "2024-01-01T00:00");
    assert_eq!(v["meta"]["last"], "2024-07-18T00:00");
}

#[test]
fn features_drop_non_finite_bars_and_keep_indicators_aligned() {
    let mut input = full_input(300);
    input.bars[40].high = Some(f64::NAN);
    input.indicators[0].outputs[0].values[41] = Some(f64::NAN);
    let v = to_json(input);
    assert_eq!(v["meta"]["barCount"], 299);
    let rows = v["pivots"]["rows"].as_array().unwrap();
    assert!(rows.iter().all(|r| r[6].is_number() || r[6].is_null()));
}

#[test]
fn features_edge_cases_do_not_panic() {
    let v = to_json(full_input(0));
    assert_eq!(v["meta"]["barCount"], 0);
    assert_eq!(v["meta"]["first"], Value::Null);
    assert_eq!(v["meta"]["atrLast"], Value::Null);
    assert!(v["pivots"]["rows"].as_array().unwrap().is_empty());
    assert_eq!(v["provisional"], Value::Null);
    assert_eq!(v["structure"]["trend"], "range");
    assert_eq!(v["structure"]["invalidation"], Value::Null);

    let one = to_json(full_input(1));
    assert_eq!(one["meta"]["barCount"], 1);
    assert!(one["pivots"]["rows"].as_array().unwrap().is_empty());
    assert_eq!(one["drawings"].as_array().unwrap().len(), 3);

    let mut no_highs = full_input(50);
    for b in &mut no_highs.bars {
        b.high = None;
    }
    let v = to_json(no_highs);
    assert!(v["pivots"]["rows"].as_array().unwrap().is_empty());
    assert_eq!(v["meta"]["atrLast"], Value::Null);
}

#[test]
fn features_drop_constant_and_all_null_series_and_blank_non_finite_values() {
    let mut input = full_input(100);
    input.indicators = vec![IndicatorInput {
        name: "C".into(),
        own_pane: true,
        outputs: vec![
            OutputSeries {
                id: "C.flat".into(),
                values: vec![Some(5.0); 100],
            },
            OutputSeries {
                id: "C.none".into(),
                values: vec![None; 100],
            },
            OutputSeries {
                id: "C.nan".into(),
                values: vec![Some(f64::NAN); 100],
            },
        ],
        error: None,
    }];
    let v = to_json(input);
    assert_eq!(v["pivots"]["columns"].as_array().unwrap().len(), 6);
    assert_eq!(v["indicators"][0]["outputs"], json!({}));
    assert_eq!(v["divergences"]["rows"], json!([]));
    assert_eq!(v["pairs"]["rows"], json!([]));
}

// ---- elliott_check ----

fn check_input(points: &[(i64, f64)], pattern: Pattern) -> ElliottCheckInput {
    ElliottCheckInput {
        bars: elliott_bars(60, &IMPULSE),
        symbol: "AAPL".into(),
        resolution: "1d".into(),
        pattern,
        points: points
            .iter()
            .map(|&(time_ms, price)| TimedPoint { time_ms, price })
            .collect(),
    }
}

#[test]
fn elliott_check_maps_times_to_the_bar_at_or_before() {
    let pts: Vec<(i64, f64)> = IMPULSE
        .iter()
        .map(|&(i, p)| (day(i) + 3_600_000, p))
        .collect();
    let out = elliott_check(check_input(&pts, Pattern::Impulse)).unwrap();
    assert!(out.result.valid);
    assert_eq!(out.mapped.len(), 6);
    assert_eq!((out.mapped[3].point, out.mapped[3].i), (3, 30));
    assert_eq!(out.mapped[1].t, "2024-01-11");
    assert_eq!(out.meta.bar_count, 60);
    let v = serde_json::to_value(&out).unwrap();
    assert_eq!(v["result"]["pattern"], "impulse");
    assert_eq!(v["result"]["direction"], "up");
    assert_eq!(v["result"]["valid"], true);
    assert_eq!(v["result"]["guidelineScore"], 0.8);
    assert_eq!(v["result"]["hardRules"][0]["rule"], "pointCount");
    assert!(v["result"]["anchorIssues"].as_array().unwrap().is_empty());
    assert!(v["meta"]["atrLast"].is_number());
}

#[test]
fn elliott_check_reports_a_point_outside_the_bars() {
    let mut pts: Vec<(i64, f64)> = IMPULSE.iter().map(|&(i, p)| (day(i), p)).collect();
    pts[5].0 = day(500);
    let err = elliott_check(check_input(&pts, Pattern::Impulse)).unwrap_err();
    assert!(matches!(&err, ElliottCheckError::PointOutsideBars(o) if o.point == 5));
    assert_eq!(
        err.to_string(),
        "Point 5 time 2025-05-15 is outside the loaded bars of AAPL 1d (2024-01-01 to 2024-02-29); widen from/to or countBack."
    );
    let before = [(day(0) - 1, 100.0)];
    assert!(elliott_check(check_input(&before, Pattern::Zigzag)).is_err());
}

#[test]
fn elliott_check_with_no_bars_or_a_wrong_point_count() {
    let mut empty = check_input(&[], Pattern::Impulse);
    empty.bars.clear();
    assert_eq!(elliott_check(empty).unwrap_err(), ElliottCheckError::NoBars);
    let out = elliott_check(check_input(&[(day(0), 100.0)], Pattern::Impulse)).unwrap();
    assert_eq!(out.result.verdict, "not a valid count: pointCount");
}
