use super::FeatureBar;
use super::candles::{Pattern, Side, detect, patterns_at};

fn bar(open: f64, high: f64, low: f64, close: f64) -> FeatureBar {
    FeatureBar::new(0, high, low, close).with_open(open)
}

/// Four falling bars and four rising bars, to give the hammer and the star their prior move.
fn after_fall(last: FeatureBar) -> Vec<FeatureBar> {
    let mut bars: Vec<FeatureBar> = (0..4)
        .map(|i| {
            let top = 120.0 - f64::from(i) * 5.0;
            bar(top, top + 1.0, top - 6.0, top - 5.0)
        })
        .collect();
    bars.push(last);
    bars
}

fn after_rise(last: FeatureBar) -> Vec<FeatureBar> {
    let mut bars: Vec<FeatureBar> = (0..4)
        .map(|i| {
            let base = 100.0 + f64::from(i) * 5.0;
            bar(base, base + 6.0, base - 1.0, base + 5.0)
        })
        .collect();
    bars.push(last);
    bars
}

fn last(bars: &[FeatureBar]) -> Vec<Pattern> {
    patterns_at(bars, bars.len() - 1)
}

#[test]
fn bullish_engulfing_hits_and_misses() {
    let hit = [bar(10.0, 10.5, 8.5, 9.0), bar(8.8, 11.5, 8.6, 11.0)];
    assert!(last(&hit).contains(&Pattern::BullishEngulfing));
    // The body does not reach the previous open.
    let short = [bar(10.0, 10.5, 8.5, 9.0), bar(8.8, 10.2, 8.6, 9.9)];
    assert!(!last(&short).contains(&Pattern::BullishEngulfing));
    // The previous bar is bullish.
    let same = [bar(9.0, 10.5, 8.5, 10.0), bar(9.9, 12.0, 9.5, 11.5)];
    assert!(!last(&same).contains(&Pattern::BullishEngulfing));
}

#[test]
fn bearish_engulfing_hits_and_misses() {
    let hit = [bar(9.0, 10.5, 8.5, 10.0), bar(10.2, 10.6, 8.0, 8.8)];
    assert!(last(&hit).contains(&Pattern::BearishEngulfing));
    let miss = [bar(9.0, 10.5, 8.5, 10.0), bar(10.2, 10.6, 8.0, 9.4)];
    assert!(!last(&miss).contains(&Pattern::BearishEngulfing));
}

#[test]
fn hammer_needs_a_long_lower_shadow_and_a_prior_fall() {
    let shape = bar(100.0, 102.0, 90.0, 101.5);
    assert!(last(&after_fall(shape)).contains(&Pattern::Hammer));
    // The same shape after a rise is not a hammer.
    assert!(!last(&after_rise(shape)).contains(&Pattern::Hammer));
    // A short lower shadow.
    assert!(!last(&after_fall(bar(100.0, 101.6, 98.0, 101.5))).contains(&Pattern::Hammer));
    // A long upper shadow too.
    assert!(!last(&after_fall(bar(100.0, 106.0, 90.0, 101.5))).contains(&Pattern::Hammer));
    // Too few bars for the prior move.
    assert!(!last(&[shape]).contains(&Pattern::Hammer));
}

#[test]
fn shooting_star_needs_a_long_upper_shadow_and_a_prior_rise() {
    let shape = bar(125.0, 135.0, 123.3, 123.5);
    assert!(last(&after_rise(shape)).contains(&Pattern::ShootingStar));
    assert!(!last(&after_fall(shape)).contains(&Pattern::ShootingStar));
    assert!(!last(&after_rise(bar(125.0, 127.0, 123.3, 123.5))).contains(&Pattern::ShootingStar));
}

#[test]
fn doji_is_a_tiny_body_against_the_range() {
    assert!(last(&[bar(10.0, 12.0, 8.0, 10.1)]).contains(&Pattern::Doji));
    assert!(!last(&[bar(10.0, 12.0, 8.0, 10.6)]).contains(&Pattern::Doji));
    // No range: nothing matches.
    assert!(last(&[bar(10.0, 10.0, 10.0, 10.0)]).is_empty());
}

#[test]
fn morning_star_hits_and_misses() {
    let hit = [
        bar(20.0, 20.2, 14.8, 15.0),
        bar(14.0, 14.8, 13.2, 14.1),
        bar(14.5, 19.0, 14.3, 18.5),
    ];
    assert!(last(&hit).contains(&Pattern::MorningStar));
    // The last close stays under the first body's midpoint (17.5).
    let weak = [hit[0], hit[1], bar(14.5, 17.0, 14.3, 16.5)];
    assert!(!last(&weak).contains(&Pattern::MorningStar));
    // The middle body is not small.
    let big_middle = [hit[0], bar(14.0, 15.0, 13.2, 14.8), hit[2]];
    assert!(!last(&big_middle).contains(&Pattern::MorningStar));
}

#[test]
fn evening_star_hits_and_misses() {
    let hit = [
        bar(15.0, 20.2, 14.8, 20.0),
        bar(21.0, 21.8, 20.2, 20.9),
        bar(20.5, 20.7, 16.0, 16.5),
    ];
    assert!(last(&hit).contains(&Pattern::EveningStar));
    let weak = [hit[0], hit[1], bar(20.5, 20.7, 18.0, 18.5)];
    assert!(!last(&weak).contains(&Pattern::EveningStar));
}

#[test]
fn inside_and_outside_bars_are_strict() {
    let base = bar(10.0, 12.0, 8.0, 11.0);
    assert!(last(&[base, bar(10.0, 11.5, 8.5, 11.0)]).contains(&Pattern::InsideBar));
    assert!(!last(&[base, bar(10.0, 12.0, 8.5, 11.0)]).contains(&Pattern::InsideBar));
    assert!(last(&[base, bar(10.0, 12.5, 7.5, 11.0)]).contains(&Pattern::OutsideBar));
    assert!(!last(&[base, bar(10.0, 12.5, 8.0, 11.0)]).contains(&Pattern::OutsideBar));
}

#[test]
fn bars_without_an_open_match_nothing() {
    let bars = [
        FeatureBar::new(0, 12.0, 8.0, 9.0),
        FeatureBar::new(1, 12.0, 8.0, 11.0),
    ];
    assert!(detect(&bars).is_empty());
}

#[test]
fn only_the_newest_twenty_bars_are_scanned_and_sides_are_named() {
    let mut bars = vec![bar(10.0, 12.0, 8.0, 10.1)];
    bars.extend((0..20).map(|_| bar(10.0, 12.0, 8.0, 10.8)));
    assert!(detect(&bars).is_empty());
    bars.push(bar(10.0, 12.0, 8.0, 10.1));
    let found = detect(&bars);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].index, 21);
    assert_eq!(found[0].pattern.side(), Side::Neutral);
    assert_eq!(Pattern::Hammer.side().as_str(), "bullish");
    assert_eq!(Pattern::EveningStar.side().as_str(), "bearish");
}
