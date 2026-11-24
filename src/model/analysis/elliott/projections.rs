//! Where an Elliott count that has passed [`super::validate_elliott`] may go next.
//!
//! Pure arithmetic over bar index, unix time (seconds) and price. Ratios follow Frost and Prechter,
//! *Elliott Wave Principle*: wave 3 reaches 1.618 x wave 1 (band 1.0 to 2.618), wave 5 equals wave 1
//! or 0.618 x (start of wave 1 to end of wave 3), wave 4 gives back 0.236 to 0.382 of wave 3, wave C
//! equals A or 1.618 x A, a triangle's thrust is its widest leg. Nothing here finds waves or
//! forecasts a price; it lists levels a count implies and the price or time that kills the count.
//!
//! `points` is the prefix of a count: the start and the end of each finished wave. With `n` points
//! the wave in progress is wave `n` (2 points: wave 2 or B). A complete count has no projection.

use super::{CountPoint, Pattern};

/// The count types that can be projected: the checker's patterns plus the triangle (A to E, six
/// points), which the checker does not validate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectionPattern {
    Impulse,
    Diagonal,
    Zigzag,
    Flat,
    Triangle,
}

impl From<Pattern> for ProjectionPattern {
    fn from(p: Pattern) -> Self {
        match p {
            Pattern::Impulse => Self::Impulse,
            Pattern::Diagonal => Self::Diagonal,
            Pattern::Zigzag => Self::Zigzag,
            Pattern::Flat => Self::Flat,
        }
    }
}

/// A count point with its bar index, unix time in seconds and price.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimedPoint {
    pub index: usize,
    pub time: i64,
    pub price: f64,
}

impl From<TimedPoint> for CountPoint {
    fn from(p: TimedPoint) -> Self {
        CountPoint {
            index: p.index,
            price: p.price,
        }
    }
}

/// A price band (`low == high` for a single level).
#[derive(Debug, Clone, PartialEq)]
pub struct PriceZone {
    pub label: String,
    pub low: f64,
    pub high: f64,
}

/// A Fibonacci time mark: `ratio` x the duration of `reference` counted from the last point.
#[derive(Debug, Clone, PartialEq)]
pub struct TimeMark {
    pub label: String,
    pub ratio: f64,
    pub index: usize,
    pub time: i64,
}

/// A price that, once passed, kills the count.
#[derive(Debug, Clone, PartialEq)]
pub struct PriceInvalidation {
    pub price: f64,
    pub rule: String,
}

/// The bar and time by which the expected move should have shown; later, the count is stale.
#[derive(Debug, Clone, PartialEq)]
pub struct TimeInvalidation {
    pub index: usize,
    pub time: i64,
    pub rule: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Projection {
    /// `"up"` or `"down"`: the direction of the first wave.
    pub direction: &'static str,
    /// Name of the wave in progress: `"2"`, `"B"`, `"E"`, `"thrust"`...
    pub current_wave: &'static str,
    pub targets: Vec<PriceZone>,
    pub time_marks: Vec<TimeMark>,
    pub price_invalidation: PriceInvalidation,
    pub time_invalidation: TimeInvalidation,
}

const TIME_RATIOS: [f64; 3] = [0.618, 1.0, 1.618];
const TIME_LIMIT_RATIO: f64 = 2.618;

/// Projects the wave in progress. `None` when the count is complete, has under 2 points, a flat
/// first leg, a non-increasing bar index, or `bar_seconds` is not positive.
pub fn project_elliott(
    pattern: ProjectionPattern,
    points: &[TimedPoint],
    bar_seconds: i64,
) -> Option<Projection> {
    let n = points.len();
    let max = match pattern {
        ProjectionPattern::Impulse | ProjectionPattern::Diagonal | ProjectionPattern::Triangle => 6,
        ProjectionPattern::Zigzag | ProjectionPattern::Flat => 4,
    };
    if n < 2 || bar_seconds <= 0 || points.iter().any(|p| !p.price.is_finite()) {
        return None;
    }
    if points.windows(2).any(|w| w[1].index <= w[0].index) || points[1].price == points[0].price {
        return None;
    }
    // A finished triangle still has its thrust; every other complete count has nothing to project.
    if n > max || (n == max && pattern != ProjectionPattern::Triangle) {
        return None;
    }
    let s = if points[1].price > points[0].price {
        1.0
    } else {
        -1.0
    };
    let direction = if s > 0.0 { "up" } else { "down" };
    let p = |k: usize| points[k].price;
    let len = |k: usize| (p(k) - p(k - 1)).abs(); // wave k, 1-based
    let zone = |label: &str, a: f64, b: f64| PriceZone {
        label: label.to_string(),
        low: a.min(b),
        high: a.max(b),
    };
    let inv = |price: f64, rule: &str| PriceInvalidation {
        price,
        rule: rule.to_string(),
    };

    let (current_wave, targets, price_invalidation) = match pattern {
        ProjectionPattern::Impulse | ProjectionPattern::Diagonal => {
            let diag = pattern == ProjectionPattern::Diagonal;
            match n {
                2 => (
                    "2",
                    vec![zone(
                        "wave 2: 0.5-0.618 x wave 1",
                        p(1) - s * 0.5 * len(1),
                        p(1) - s * 0.618 * len(1),
                    )],
                    inv(p(0), "wave 2 never retraces beyond the start of wave 1"),
                ),
                3 => (
                    "3",
                    vec![
                        zone(
                            "wave 3 = 1.618 x wave 1",
                            p(2) + s * 1.618 * len(1),
                            p(2) + s * 1.618 * len(1),
                        ),
                        zone(
                            "wave 3 band: 1.0-2.618 x wave 1",
                            p(2) + s * len(1),
                            p(2) + s * 2.618 * len(1),
                        ),
                    ],
                    inv(p(0), "wave 2 never retraces beyond the start of wave 1"),
                ),
                4 => (
                    "4",
                    vec![zone(
                        "wave 4: 0.236-0.382 x wave 3",
                        p(3) - s * 0.236 * len(3),
                        p(3) - s * 0.382 * len(3),
                    )],
                    if diag {
                        inv(
                            p(2),
                            "in a diagonal wave 4 may overlap wave 1 but never passes the end of wave 2",
                        )
                    } else {
                        inv(p(1), "wave 4 never overlaps the price range of wave 1")
                    },
                ),
                _ => (
                    "5",
                    vec![
                        zone("wave 5 = wave 1", p(4) + s * len(1), p(4) + s * len(1)),
                        zone(
                            "wave 5 = 0.618 x (start of wave 1 to end of wave 3)",
                            p(4) + s * 0.618 * (p(3) - p(0)).abs(),
                            p(4) + s * 0.618 * (p(3) - p(0)).abs(),
                        ),
                    ],
                    inv(
                        p(4),
                        "a move back through the end of wave 4 means wave 4 is not over",
                    ),
                ),
            }
        }
        ProjectionPattern::Zigzag | ProjectionPattern::Flat => {
            let flat = pattern == ProjectionPattern::Flat;
            if n == 2 {
                if flat {
                    (
                        "B",
                        vec![zone(
                            "wave B: 0.9-1.0 x wave A",
                            p(1) - s * 0.9 * len(1),
                            p(1) - s * len(1),
                        )],
                        inv(
                            p(1) - s * 1.382 * len(1),
                            "wave B of a flat never retraces beyond 1.382 x wave A",
                        ),
                    )
                } else {
                    (
                        "B",
                        vec![zone(
                            "wave B: 0.382-0.618 x wave A",
                            p(1) - s * 0.382 * len(1),
                            p(1) - s * 0.618 * len(1),
                        )],
                        inv(
                            p(0),
                            "wave B of a zigzag never retraces beyond the start of wave A",
                        ),
                    )
                }
            } else {
                (
                    "C",
                    vec![
                        zone("wave C = wave A", p(2) + s * len(1), p(2) + s * len(1)),
                        zone(
                            "wave C = 1.618 x wave A",
                            p(2) + s * 1.618 * len(1),
                            p(2) + s * 1.618 * len(1),
                        ),
                    ],
                    if flat {
                        inv(
                            p(2),
                            "a move back past the end of wave B means wave B is not over",
                        )
                    } else {
                        inv(
                            p(0),
                            "wave B of a zigzag never retraces beyond the start of wave A",
                        )
                    },
                )
            }
        }
        ProjectionPattern::Triangle => {
            if n == 6 {
                let widest = (1..=5).map(len).fold(0.0, f64::max);
                (
                    "thrust",
                    vec![zone(
                        "thrust = widest leg from the end of E",
                        p(5) - s * widest,
                        p(5) - s * widest,
                    )],
                    inv(
                        p(5),
                        "a move back through the end of wave E cancels the thrust",
                    ),
                )
            } else {
                let name = ["", "", "B", "C", "D", "E"][n];
                (
                    name,
                    vec![zone(
                        "retraces 0.5-0.786 of the previous leg",
                        p(n - 1) + leg_sign(s, n) * 0.5 * len(n - 1),
                        p(n - 1) + leg_sign(s, n) * 0.786 * len(n - 1),
                    )],
                    inv(
                        p(n - 2),
                        "a contracting triangle leg stays inside the leg before the last",
                    ),
                )
            }
        }
    };

    // Reference wave for time: the earlier wave of the same direction, else the one just finished.
    let ref_wave = if n >= 3 { n - 2 } else { n - 1 };
    let ref_bars = points[ref_wave].index - points[ref_wave - 1].index;
    let last = points[n - 1];
    let at = |bars: usize| (last.index + bars, last.time + bars as i64 * bar_seconds);
    let ref_name = wave_name(pattern, ref_wave);
    let time_marks = TIME_RATIOS
        .iter()
        .map(|&r| {
            let bars = ((r * ref_bars as f64).round() as usize).max(1);
            let (index, time) = at(bars);
            TimeMark {
                label: format!("{r} x wave {ref_name}"),
                ratio: r,
                index,
                time,
            }
        })
        .collect();
    let limit = ((TIME_LIMIT_RATIO * ref_bars as f64).ceil() as usize).max(1);
    let (index, time) = at(limit);
    Some(Projection {
        direction,
        current_wave,
        targets,
        time_marks,
        price_invalidation,
        time_invalidation: TimeInvalidation {
            index,
            time,
            rule: format!("wave {current_wave} should be under way within 2.618 x wave {ref_name}"),
        },
    })
}

/// Direction (+1 / -1, times the first leg's sign `s`) of triangle leg `n` counting the first as 1.
fn leg_sign(s: f64, n: usize) -> f64 {
    // Legs alternate: leg k moves with the first leg when k is odd; the retrace of leg n-1 heads
    // back against it, which is the direction of leg n.
    if n.is_multiple_of(2) { -s } else { s }
}

fn wave_name(pattern: ProjectionPattern, k: usize) -> &'static str {
    match pattern {
        ProjectionPattern::Impulse | ProjectionPattern::Diagonal => {
            ["", "1", "2", "3", "4", "5"][k]
        }
        ProjectionPattern::Zigzag | ProjectionPattern::Flat => ["", "A", "B", "C"][k],
        ProjectionPattern::Triangle => ["", "A", "B", "C", "D", "E"][k],
    }
}

#[cfg(test)]
#[path = "projections_tests.rs"]
mod tests;
