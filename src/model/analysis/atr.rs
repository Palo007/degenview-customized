//! Average true range: Wilder's smoothing of the true range, seeded by a simple mean.

use super::FeatureBar;

/// The period used when the zigzag does not run on ATR.
pub const DEFAULT_PERIOD: usize = 14;

/// ATR per bar. `None` for the first `period - 1` bars; the seed (a simple mean of the first
/// `period` true ranges) is at index `period - 1`, Wilder's recursion after it. A bar without a
/// high or low repeats the previous value and leaves the previous close alone.
pub fn atr(bars: &[FeatureBar], period: usize) -> Vec<Option<f64>> {
    let period = period.max(1);
    let (mut prev_close, mut value, mut sum, mut count) = (None::<f64>, None::<f64>, 0.0, 0usize);
    let mut out = Vec::with_capacity(bars.len());
    for bar in bars {
        let (Some(high), Some(low)) = (bar.high, bar.low) else {
            out.push(value);
            continue;
        };
        let range = high - low;
        let true_range = match prev_close {
            None => range,
            Some(close) => range.max((high - close).abs()).max((low - close).abs()),
        };
        if let Some(close) = bar.close {
            prev_close = Some(close);
        }
        match value {
            None => {
                sum += true_range;
                count += 1;
                if count == period {
                    value = Some(sum / period as f64);
                }
            }
            Some(v) => value = Some((v * (period as f64 - 1.0) + true_range) / period as f64),
        }
        out.push(value);
    }
    out
}

/// The last ATR the series reached.
pub fn last_atr(atr: &[Option<f64>]) -> Option<f64> {
    atr.iter().rev().find_map(|v| *v)
}

/// The ATR at a bar, falling back to the last one, then to 0.
pub fn atr_at(atr: &[Option<f64>], index: usize) -> f64 {
    atr.get(index)
        .copied()
        .flatten()
        .or_else(|| last_atr(atr))
        .unwrap_or(0.0)
}
