//! Axes (the inputs to vary), their value lists, and the grid or random combinations.

use std::collections::HashSet;

use crate::pine::compiler::program::{InputControl, InputDefinition, InputValue};
use crate::pine::syntax::token::ValueType;

use super::{DEFAULT_SAMPLES, MAX_COMBINATIONS, MAX_VALUES_PER_INPUT, SEED};

#[derive(thiserror::Error, Debug, Clone, PartialEq)]
pub enum SpaceError {
    #[error("Pick at least one input to vary.")]
    NoInputs,
    #[error("{0}: there is no value to try (the range is empty or not a number).")]
    EmptyRange(String),
    #[error("{0}: the step must be above zero.")]
    BadStep(String),
    #[error("{id}: {count} values; one input may take at most {max}. Use a wider step.", max = MAX_VALUES_PER_INPUT)]
    TooManyValues { id: String, count: usize },
    #[error("{} combinations; the cap is {}. Use wider steps or random search.", group(*count), group(*cap))]
    TooMany { count: usize, cap: usize },
}

fn group(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The values one input takes.
#[derive(Clone, Debug, PartialEq)]
pub enum Range {
    Numeric {
        from: f64,
        to: f64,
        step: f64,
        int: bool,
    },
    List(Vec<InputValue>),
}

/// Digits after the decimal point in the shortest form of `x` (at most 10).
fn decimals(x: f64) -> i32 {
    let text = format!("{x}");
    match text.split_once('.') {
        Some((_, frac)) if !text.contains('e') => frac.len().min(10) as i32,
        _ => 0,
    }
}

fn round_to(x: f64, places: i32) -> f64 {
    let scale = 10f64.powi(places);
    (x * scale).round() / scale
}

impl Range {
    /// The values, in order. Errors carry an empty input id; `Axis::values` fills it in.
    pub fn values(&self) -> Result<Vec<InputValue>, SpaceError> {
        match self {
            Range::List(list) => {
                if list.is_empty() {
                    Err(SpaceError::EmptyRange(String::new()))
                } else if list.len() > MAX_VALUES_PER_INPUT {
                    Err(SpaceError::TooManyValues {
                        id: String::new(),
                        count: list.len(),
                    })
                } else {
                    Ok(list.clone())
                }
            }
            Range::Numeric {
                from,
                to,
                step,
                int,
            } => {
                if !from.is_finite() || !to.is_finite() || !step.is_finite() || from > to {
                    return Err(SpaceError::EmptyRange(String::new()));
                }
                if *step <= 0.0 {
                    return Err(SpaceError::BadStep(String::new()));
                }
                let step = if *int { step.round().max(1.0) } else { *step };
                let count_f = ((to - from) / step + 1e-6).floor() + 1.0;
                if count_f > MAX_VALUES_PER_INPUT as f64 {
                    return Err(SpaceError::TooManyValues {
                        id: String::new(),
                        count: count_f as usize,
                    });
                }
                let count = count_f as usize;
                let places = decimals(step).max(decimals(*from));
                Ok((0..count)
                    .map(|i| {
                        // From the start each time, never by repeated addition: no drift.
                        let x = from + i as f64 * step;
                        if *int {
                            InputValue::Int(x.round() as i64)
                        } else {
                            InputValue::Float(round_to(x, places))
                        }
                    })
                    .collect())
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Axis {
    pub id: String,
    pub title: String,
    pub range: Range,
}

impl Axis {
    pub fn values(&self) -> Result<Vec<InputValue>, SpaceError> {
        self.range.values().map_err(|e| match e {
            SpaceError::EmptyRange(_) => SpaceError::EmptyRange(self.id.clone()),
            SpaceError::BadStep(_) => SpaceError::BadStep(self.id.clone()),
            SpaceError::TooManyValues { count, .. } => SpaceError::TooManyValues {
                id: self.id.clone(),
                count,
            },
            other => other,
        })
    }
}

/// Whether the optimizer can vary this input.
pub fn pickable(def: &InputDefinition) -> bool {
    if let Some(options) = &def.options {
        return !options.is_empty();
    }
    match def.kind {
        ValueType::Bool => true,
        ValueType::Int | ValueType::Float => {
            matches!(def.control, InputControl::Standard | InputControl::Price)
        }
        _ => false,
    }
}

fn as_f64(value: &InputValue) -> Option<f64> {
    match value {
        InputValue::Int(v) => Some(*v as f64),
        InputValue::Float(v) => Some(*v),
        _ => None,
    }
}

/// A round step of the form 1, 2 or 5 times a power of ten that is at least `x`.
fn nice_up(x: f64) -> f64 {
    if !(x.is_finite() && x > 0.0) {
        return 1.0;
    }
    let base = 10f64.powf(x.log10().floor());
    [1.0, 2.0, 5.0, 10.0]
        .iter()
        .map(|m| round_to(m * base, 10))
        .find(|c| *c >= x * (1.0 - 1e-9))
        .unwrap_or(10.0 * base)
}

/// The range the form starts with for an input: half to double the default within its limits,
/// at most 10 values.
pub fn default_range(def: &InputDefinition) -> Option<Range> {
    if !pickable(def) {
        return None;
    }
    if let Some(options) = &def.options {
        return Some(Range::List(options.clone()));
    }
    if def.kind == ValueType::Bool {
        return Some(Range::List(vec![
            InputValue::Bool(false),
            InputValue::Bool(true),
        ]));
    }
    let int = def.kind == ValueType::Int;
    let default = as_f64(&def.default_value)?;
    let (mut from, mut to);
    if default == 0.0 {
        from = def.min_value.unwrap_or(0.0);
        let step = def.step.filter(|s| *s > 0.0).unwrap_or(1.0);
        to = def.max_value.unwrap_or(from + 10.0 * step);
    } else {
        let (a, b) = (default / 2.0, default * 2.0);
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        from = def.min_value.map_or(lo, |m| m.max(lo));
        to = def.max_value.map_or(hi, |m| m.min(hi));
    }
    if from > to {
        // Limits that exclude the doubled range: fall back to the limits themselves.
        from = def.min_value.unwrap_or(default).min(default);
        to = def.max_value.unwrap_or(default).max(default);
    }
    if int {
        from = from.ceil();
        to = to.floor().max(from);
    }
    let span = to - from;
    let mut step = match def.step.filter(|s| *s > 0.0) {
        Some(s) => s,
        None if int => 1.0,
        None => nice_up(span / 10.0),
    };
    if int {
        step = step.round().max(1.0);
    }
    // At most 10 values: widen the step.
    if span / step + 1e-6 >= 10.0 {
        let needed = span / 9.0;
        step = if int {
            needed.ceil().max(1.0)
        } else {
            nice_up(needed)
        };
    }
    if span == 0.0 {
        step = step.max(1.0);
    }
    Some(Range::Numeric {
        from,
        to,
        step,
        int,
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Search {
    Grid,
    Random { samples: usize },
}

/// Values per axis, and the grid size (None when it overflows).
fn shape(axes: &[Axis]) -> Result<(Vec<Vec<InputValue>>, Option<usize>), SpaceError> {
    if axes.is_empty() {
        return Err(SpaceError::NoInputs);
    }
    let lists = axes
        .iter()
        .map(Axis::values)
        .collect::<Result<Vec<_>, _>>()?;
    let total = lists
        .iter()
        .try_fold(1usize, |acc, l| acc.checked_mul(l.len()));
    Ok((lists, total))
}

fn samples_of(samples: usize) -> usize {
    if samples == 0 {
        DEFAULT_SAMPLES
    } else {
        samples.min(MAX_COMBINATIONS)
    }
}

/// How many combinations a run would try; the cap is checked for a grid.
pub fn combination_count(axes: &[Axis], search: Search) -> Result<usize, SpaceError> {
    let (_, total) = shape(axes)?;
    match search {
        Search::Grid => match total {
            Some(n) if n <= MAX_COMBINATIONS => Ok(n),
            Some(n) => Err(SpaceError::TooMany {
                count: n,
                cap: MAX_COMBINATIONS,
            }),
            None => Err(SpaceError::TooMany {
                count: usize::MAX,
                cap: MAX_COMBINATIONS,
            }),
        },
        Search::Random { samples } => {
            let samples = samples_of(samples);
            Ok(total.map_or(samples, |n| n.min(samples)))
        }
    }
}

/// SplitMix64 (the same generator as the Monte Carlo draws).
struct Stream(u64);

impl Stream {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, bound: usize) -> usize {
        (((self.next() >> 32) * bound as u64) >> 32) as usize
    }
}

/// Every combination to try, as one value per axis, in grid order (last axis fastest).
pub fn combinations(axes: &[Axis], search: Search) -> Result<Vec<Vec<InputValue>>, SpaceError> {
    let count = combination_count(axes, search)?;
    let (lists, total) = shape(axes)?;
    let pick = |tuple: &[usize]| -> Vec<InputValue> {
        tuple
            .iter()
            .zip(&lists)
            .map(|(i, l)| l[*i].clone())
            .collect()
    };
    let whole_grid = total.is_some_and(|n| n == count);
    let mut tuples: Vec<Vec<usize>> = Vec::with_capacity(count);
    if whole_grid {
        let mut at = vec![0usize; lists.len()];
        for _ in 0..count {
            tuples.push(at.clone());
            for k in (0..at.len()).rev() {
                at[k] += 1;
                if at[k] < lists[k].len() {
                    break;
                }
                at[k] = 0;
            }
        }
    } else {
        let mut stream = Stream(SEED);
        let mut seen: HashSet<Vec<usize>> = HashSet::with_capacity(count);
        while seen.len() < count {
            let tuple: Vec<usize> = lists.iter().map(|l| stream.below(l.len())).collect();
            if seen.insert(tuple.clone()) {
                tuples.push(tuple);
            }
        }
        tuples.sort();
    }
    Ok(tuples.iter().map(|t| pick(t)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def(kind: ValueType, default: InputValue) -> InputDefinition {
        InputDefinition {
            id: "x".into(),
            kind,
            control: InputControl::Standard,
            default_value: default,
            title: None,
            tooltip: None,
            group: None,
            inline: None,
            confirm: false,
            min_value: None,
            max_value: None,
            step: None,
            options: None,
            option_titles: None,
            display: crate::pine::outputs::DISPLAY_ALL,
            active: None,
        }
    }

    fn numeric(range: Option<Range>) -> (f64, f64, f64, Vec<InputValue>) {
        let range = range.unwrap();
        let values = range.values().unwrap();
        match range {
            Range::Numeric { from, to, step, .. } => (from, to, step, values),
            _ => panic!("not numeric"),
        }
    }

    fn floats(values: &[InputValue]) -> Vec<f64> {
        values.iter().map(|v| as_f64(v).unwrap()).collect()
    }

    fn axis(id: &str, from: f64, to: f64, step: f64) -> Axis {
        Axis {
            id: id.into(),
            title: id.into(),
            range: Range::Numeric {
                from,
                to,
                step,
                int: true,
            },
        }
    }

    #[test]
    fn int_default_with_minval_is_half_to_double_in_ten_values() {
        let mut d = def(ValueType::Int, InputValue::Int(20));
        d.min_value = Some(1.0);
        let (from, to, _, values) = numeric(default_range(&d));
        assert_eq!((from, to), (10.0, 40.0));
        assert!(values.len() <= 10 && values.len() >= 5);
        assert_eq!(values[0], InputValue::Int(10));
    }

    #[test]
    fn maxval_caps_the_range() {
        let mut d = def(ValueType::Int, InputValue::Int(20));
        d.min_value = Some(1.0);
        d.max_value = Some(25.0);
        let (from, to, _, values) = numeric(default_range(&d));
        assert_eq!((from, to), (10.0, 25.0));
        assert!(values.len() <= 10);
        assert!(floats(&values).iter().all(|v| *v <= 25.0));
    }

    #[test]
    fn float_with_step_keeps_the_step_and_clean_decimals() {
        let mut d = def(ValueType::Float, InputValue::Float(0.5));
        d.step = Some(0.1);
        let (from, to, step, values) = numeric(default_range(&d));
        assert_eq!((from, to, step), (0.25, 1.0, 0.1));
        assert_eq!(values.len(), 8);
        assert_eq!(floats(&values)[1], 0.35);
        assert_eq!(floats(&values)[7], 0.95);
    }

    #[test]
    fn default_zero_uses_the_limits_or_ten_steps() {
        let d = def(ValueType::Int, InputValue::Int(0));
        let (from, to, _, values) = numeric(default_range(&d));
        assert_eq!((from, to), (0.0, 10.0));
        assert!(values.len() <= 10);
        let mut d = def(ValueType::Float, InputValue::Float(0.0));
        d.min_value = Some(-1.0);
        d.max_value = Some(1.0);
        let (from, to, _, values) = numeric(default_range(&d));
        assert_eq!((from, to), (-1.0, 1.0));
        assert!(values.len() <= 10);
    }

    #[test]
    fn negative_default_is_ordered() {
        let d = def(ValueType::Float, InputValue::Float(-4.0));
        let (from, to, _, values) = numeric(default_range(&d));
        assert_eq!((from, to), (-8.0, -2.0));
        assert!(values.len() <= 10);
        assert!(floats(&values).windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn bool_gives_false_then_true() {
        let d = def(ValueType::Bool, InputValue::Bool(true));
        assert_eq!(
            default_range(&d).unwrap().values().unwrap(),
            vec![InputValue::Bool(false), InputValue::Bool(true)]
        );
    }

    #[test]
    fn options_keep_their_order() {
        let mut d = def(ValueType::String, InputValue::String("b".into()));
        let opts = vec![
            InputValue::String("c".into()),
            InputValue::String("a".into()),
            InputValue::String("b".into()),
        ];
        d.options = Some(opts.clone());
        assert!(pickable(&d));
        assert_eq!(default_range(&d).unwrap().values().unwrap(), opts);
    }

    #[test]
    fn free_strings_colours_and_sources_are_not_pickable() {
        assert!(!pickable(&def(
            ValueType::String,
            InputValue::String("x".into())
        )));
        assert!(!pickable(&def(ValueType::Color, InputValue::Color(0))));
        assert!(!pickable(&def(
            ValueType::String,
            InputValue::Source("close".into())
        )));
        let mut d = def(ValueType::String, InputValue::String("BTC".into()));
        d.control = InputControl::Symbol;
        assert!(!pickable(&d));
        assert!(default_range(&d).is_none());
    }

    #[test]
    fn grid_runs_last_axis_fastest() {
        let axes = [axis("a", 1.0, 2.0, 1.0), axis("b", 10.0, 30.0, 10.0)];
        assert_eq!(combination_count(&axes, Search::Grid), Ok(6));
        let all = combinations(&axes, Search::Grid).unwrap();
        let ints: Vec<Vec<i64>> = all
            .iter()
            .map(|c| c.iter().map(|v| as_f64(v).unwrap() as i64).collect())
            .collect();
        assert_eq!(
            ints,
            vec![
                vec![1, 10],
                vec![1, 20],
                vec![1, 30],
                vec![2, 10],
                vec![2, 20],
                vec![2, 30]
            ]
        );
    }

    #[test]
    fn a_grid_over_the_cap_is_refused() {
        let axes = [
            axis("a", 1.0, 30.0, 1.0),
            axis("b", 1.0, 30.0, 1.0),
            axis("c", 1.0, 30.0, 1.0),
        ];
        let err = combination_count(&axes, Search::Grid).unwrap_err();
        assert_eq!(
            err,
            SpaceError::TooMany {
                count: 27_000,
                cap: 20_000
            }
        );
        assert_eq!(
            err.to_string(),
            "27,000 combinations; the cap is 20,000. Use wider steps or random search."
        );
        assert!(combinations(&axes, Search::Grid).is_err());
    }

    #[test]
    fn random_draws_are_distinct_repeatable_and_in_grid_order() {
        let axes = [axis("a", 1.0, 50.0, 1.0), axis("b", 1.0, 50.0, 1.0)];
        let search = Search::Random { samples: 100 };
        assert_eq!(combination_count(&axes, search), Ok(100));
        let first = combinations(&axes, search).unwrap();
        assert_eq!(first.len(), 100);
        let key = |c: &Vec<InputValue>| floats(c).iter().map(|v| *v as i64).collect::<Vec<_>>();
        let distinct: HashSet<Vec<i64>> = first.iter().map(key).collect();
        assert_eq!(distinct.len(), 100);
        assert!(first.windows(2).all(|w| key(&w[0]) < key(&w[1])));
        assert_eq!(first, combinations(&axes, search).unwrap());
    }

    #[test]
    fn random_above_the_grid_gives_the_whole_grid() {
        let axes = [axis("a", 1.0, 3.0, 1.0), axis("b", 1.0, 2.0, 1.0)];
        let search = Search::Random { samples: 100 };
        assert_eq!(combination_count(&axes, search), Ok(6));
        assert_eq!(
            combinations(&axes, search).unwrap(),
            combinations(&axes, Search::Grid).unwrap()
        );
    }

    #[test]
    fn tenth_steps_do_not_drift() {
        let range = Range::Numeric {
            from: 0.1,
            to: 0.3,
            step: 0.1,
            int: false,
        };
        assert_eq!(
            range.values().unwrap(),
            vec![
                InputValue::Float(0.1),
                InputValue::Float(0.2),
                InputValue::Float(0.3)
            ]
        );
    }

    #[test]
    fn bad_ranges_are_errors_with_the_input_named() {
        let mut a = axis("len", 5.0, 1.0, 1.0);
        assert_eq!(a.values(), Err(SpaceError::EmptyRange("len".into())));
        a.range = Range::Numeric {
            from: 1.0,
            to: 5.0,
            step: 0.0,
            int: false,
        };
        assert_eq!(a.values(), Err(SpaceError::BadStep("len".into())));
        a.range = Range::Numeric {
            from: 1.0,
            to: 500.0,
            step: 1.0,
            int: true,
        };
        assert!(matches!(
            a.values(),
            Err(SpaceError::TooManyValues { count: 500, .. })
        ));
        assert_eq!(
            combination_count(&[], Search::Grid),
            Err(SpaceError::NoInputs)
        );
    }
}
