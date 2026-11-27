//! The optimizer's pure model: which inputs to vary, over which values, in which combinations.
//! The runner that executes them lives in `host::pine::optimize`.

pub mod score;
pub mod space;

pub use score::{Cell, Figures, Heatmap, Metric, Row, heatmap, in_sample_cut, is_eligible, rank};
pub use space::{
    Axis, Range, Search, SpaceError, combination_count, combinations, default_range, pickable,
};

/// The most combinations one run may try.
pub const MAX_COMBINATIONS: usize = 20_000;
/// The most values one input may take.
pub const MAX_VALUES_PER_INPUT: usize = 100;
/// Random search: draws when the user gives none.
pub const DEFAULT_SAMPLES: usize = 100;
/// Rows with fewer closed trades are not ranked as results.
pub const DEFAULT_MIN_TRADES: usize = 10;
/// Percent of the bars the in-sample run uses.
pub const DEFAULT_IN_SAMPLE: u8 = 70;
/// Seed of the random draws, so the same settings give the same combinations.
pub const SEED: u64 = 0x5DEE_CE66_D1CE_B00C;
