use super::FeatureBar;
use super::range::{MAX_BARS, MAX_WAVES, RangeError, RangeSource, summarize_range};

const HOUR: i64 = 3_600_000;

fn bar(index: i64, open: f64, close: f64) -> FeatureBar {
    FeatureBar::new(
        index * HOUR,
        open.max(close) + 0.5,
        open.min(close) - 0.5,
        close,
    )
    .with_open(open)
}

/// Closes that go from 100 up to 200, down to 120 and up to 180, in steps of 2.
fn swings() -> Vec<FeatureBar> {
    let mut closes = Vec::new();
    closes.extend((0..=50).map(|step| 100.0 + f64::from(step) * 2.0));
    closes.extend((1..=40).map(|step| 200.0 - f64::from(step) * 2.0));
    closes.extend((1..=30).map(|step| 120.0 + f64::from(step) * 2.0));
    let mut previous = 100.0;
    closes
        .into_iter()
        .enumerate()
        .map(|(index, close)| {
            let made = bar(index as i64, previous, close);
            previous = close;
            made
        })
        .collect()
}

#[test]
fn a_range_with_no_valid_bar_is_an_error() {
    assert_eq!(summarize_range(&[]), Err(RangeError::NoBars));
    let broken = [FeatureBar::new(0, 10.0, 9.0, 9.5)];
    assert_eq!(summarize_range(&broken), Err(RangeError::NoBars), "no open");
}

#[test]
fn too_many_bars_are_refused_before_anything_is_read() {
    let bars = vec![bar(0, 10.0, 11.0); MAX_BARS + 1];
    assert_eq!(
        summarize_range(&bars),
        Err(RangeError::TooMany(MAX_BARS + 1))
    );
    assert!(summarize_range(&bars[..MAX_BARS]).is_ok());
}

#[test]
fn bars_with_invalid_prices_are_left_out() {
    let mut bars = vec![bar(0, 10.0, 11.0), bar(1, 11.0, 12.0), bar(2, 12.0, 13.0)];
    let mut zero = bar(3, 13.0, 14.0);
    zero.low = Some(0.0);
    let mut nan = bar(4, 13.0, 14.0);
    nan.close = Some(f64::NAN);
    let mut high_below_close = bar(5, 13.0, 14.0);
    high_below_close.high = Some(13.5);
    let mut low_above_open = bar(6, 13.0, 14.0);
    low_above_open.low = Some(13.2);
    let mut negative = bar(7, 13.0, 14.0);
    negative.open = Some(-1.0);
    bars.extend([zero, nan, high_below_close, low_above_open, negative]);
    bars.push(bar(8, 14.0, 15.0));
    let brief = summarize_range(&bars).expect("valid bars remain");
    assert_eq!(brief.bars, 4);
    assert_eq!((brief.from_ms, brief.to_ms), (0, 8 * HOUR));
    assert_eq!((brief.open, brief.close), (10.0, 15.0));
}

#[test]
fn the_brief_reports_the_move_and_the_extremes() {
    let bars = [
        bar(0, 100.0, 110.0),
        bar(1, 110.0, 90.0),
        bar(2, 90.0, 105.0),
    ];
    let brief = summarize_range(&bars).expect("brief");
    assert_eq!((brief.open, brief.close), (100.0, 105.0));
    assert_eq!((brief.high, brief.low), (110.5, 89.5));
    assert!((brief.change_pct - 5.0).abs() < 1e-9);
}

#[test]
fn waves_run_between_the_confirmed_pivots_and_cover_the_whole_range() {
    let bars = swings();
    let brief = summarize_range(&bars).expect("brief");
    assert_eq!(brief.waves.len(), 3, "{:?}", brief.waves);
    let [up, down, again] = [brief.waves[0], brief.waves[1], brief.waves[2]];
    assert_eq!((up.from_ms, up.start_price), (0, 100.0));
    assert_eq!(up.to_ms, 50 * HOUR);
    assert_eq!(up.end_price, 200.5, "a high pivot is the bar's high");
    assert_eq!(down.from_ms, up.to_ms);
    assert_eq!(down.to_ms, 90 * HOUR);
    assert_eq!(again.from_ms, down.to_ms);
    assert_eq!(again.to_ms, brief.to_ms);
    assert_eq!(again.end_price, brief.close);
    assert_eq!(up.bars, 51);
    assert!(up.change_pct > 0.0 && down.change_pct < 0.0 && again.change_pct > 0.0);
}

#[test]
fn a_range_too_quiet_for_a_pivot_is_one_leg() {
    let bars: Vec<FeatureBar> = (0..10)
        .map(|i| bar(i, 100.0 + i as f64 * 0.1, 100.1 + i as f64 * 0.1))
        .collect();
    let brief = summarize_range(&bars).expect("brief");
    assert_eq!(brief.waves.len(), 1);
    assert_eq!(brief.waves[0].bars, 10);
    let single = summarize_range(&bars[..1]).expect("brief");
    assert_eq!(single.waves.len(), 1);
    assert_eq!(single.waves[0].bars, 1);
}

#[test]
fn more_legs_than_the_cap_keep_the_biggest_in_order() {
    // A saw of 14 swings, each bigger than the last.
    let mut bars = Vec::new();
    let mut price = 1000.0;
    let mut index = 0;
    for swing in 0..14 {
        let size = 100.0 + f64::from(swing) * 20.0;
        let target = if swing % 2 == 0 {
            price + size
        } else {
            price - size
        };
        let step = (target - price) / 20.0;
        for _ in 0..20 {
            bars.push(bar(index, price, price + step));
            price += step;
            index += 1;
        }
    }
    let brief = summarize_range(&bars).expect("brief");
    assert_eq!(brief.waves.len(), MAX_WAVES);
    assert!(
        brief
            .waves
            .windows(2)
            .all(|pair| pair[0].to_ms <= pair[1].from_ms)
    );
    let smallest = brief
        .waves
        .iter()
        .map(|wave| wave.change_pct.abs())
        .fold(f64::MAX, f64::min);
    assert!(
        smallest > 8.0,
        "the two smallest legs were dropped: {smallest}"
    );
}

#[test]
fn price_digits_follow_the_smallest_price() {
    let digits = |price: f64| {
        let bars = [FeatureBar::new(0, price * 1.1, price * 0.9, price).with_open(price)];
        summarize_range(&bars).expect("brief").digits()
    };
    assert_eq!(digits(50_000.0), 2);
    assert_eq!(digits(1.5), 2);
    assert_eq!(digits(0.05), 4);
    assert_eq!(digits(0.0003), 6);
    assert_eq!(digits(1e-12), 10);
}

#[test]
fn the_lines_read_as_the_plan_lists_them() {
    let bars = [bar(0, 100.0, 110.0), bar(1, 110.0, 105.0)];
    let brief = summarize_range(&bars).expect("brief");
    let source = RangeSource {
        provider: "Binance".to_owned(),
        symbol: "BTCUSDT".to_owned(),
        currency: None,
        resolution: "1h".to_owned(),
        session: None,
        adjustment: None,
    };
    let lines = brief.lines(&source);
    assert_eq!(
        lines[0],
        r#"Listing: {"currency":null,"provider":"Binance","symbol":"BTCUSDT"}"#
    );
    assert_eq!(
        lines[1],
        r#"Series: {"adjustment":null,"resolution":"1h","session":null}"#
    );
    assert_eq!(
        lines[2],
        "Selected range: 1970-01-01T00:00:00.000Z to 1970-01-01T01:00:00.000Z UTC; 2 bars with valid OHLC."
    );
    assert_eq!(
        lines[3],
        "Observed: 100.00 open -> 105.00 close (+5.00%); high 110.50, low 99.50."
    );
    assert_eq!(lines[4], "Price waves:");
    assert_eq!(
        lines[5],
        "1. 1970-01-01T00:00:00.000Z to 1970-01-01T01:00:00.000Z: 100.00 -> 105.00 (+5.00%, 2 bars)."
    );
}
