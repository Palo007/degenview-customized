//! The grid arrangements a chart tab offers: how many charts each column stacks.
//!
//! The grid is a row of columns, each a stack of charts ([`ChartColumn`]), so an arrangement is
//! described by the height of every column. Rows do not exist as such: "two rows" is one column
//! of two. Charts are dragged between columns by hand; these presets are the shortcuts.

use super::layout::ChartColumn;

/// One arrangement: the number of charts in each column, left to right.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Arrangement {
    pub columns: &'static [usize],
    /// What the menu says when pointing at it.
    pub name: &'static str,
}

impl Arrangement {
    /// How many charts it holds.
    pub fn charts(&self) -> usize {
        self.columns.iter().sum()
    }
}

const fn arrangement(columns: &'static [usize], name: &'static str) -> Arrangement {
    Arrangement { columns, name }
}

/// Every arrangement the menu offers, grouped by chart count (ascending).
pub const ARRANGEMENTS: &[Arrangement] = &[
    arrangement(&[1], "Single chart"),
    arrangement(&[1, 1], "2 columns"),
    arrangement(&[2], "2 rows"),
    arrangement(&[1, 1, 1], "3 columns"),
    arrangement(&[3], "3 rows"),
    arrangement(&[1, 2], "1 left, 2 stacked right"),
    arrangement(&[2, 1], "2 stacked left, 1 right"),
    arrangement(&[2, 2], "2 by 2"),
    arrangement(&[1, 1, 1, 1], "4 columns"),
    arrangement(&[2, 2, 2], "3 columns by 2 rows"),
    arrangement(&[2, 2, 2, 2], "4 columns by 2 rows"),
];

/// The height of every column of `columns`.
pub fn shape(columns: &[ChartColumn]) -> Vec<usize> {
    columns
        .iter()
        .map(|column| column.chart_ids.len())
        .collect()
}

/// The preset with this shape (the height of every column), if any.
pub fn matching(shape: &[usize]) -> Option<Arrangement> {
    ARRANGEMENTS
        .iter()
        .find(|arrangement| arrangement.columns == shape)
        .copied()
}

/// `chart_ids` (in grid order) dealt into the columns of `arrangement`, top to bottom within a
/// column, left to right across them. `column_ids` supplies the id of each column by position and
/// `fresh` mints one when it runs out, so a column that stays keeps its identity.
pub fn deal(
    arrangement: &Arrangement,
    chart_ids: &[u64],
    column_ids: &[u64],
    mut fresh: impl FnMut() -> u64,
) -> Vec<ChartColumn> {
    let mut rest = chart_ids.iter().copied();
    arrangement
        .columns
        .iter()
        .enumerate()
        .map(|(index, height)| {
            let id = column_ids.get(index).copied().unwrap_or_else(&mut fresh);
            ChartColumn::new(id, rest.by_ref().take(*height).collect())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn columns(shape: &[usize]) -> Vec<ChartColumn> {
        let mut next = 1;
        shape
            .iter()
            .enumerate()
            .map(|(index, height)| {
                let ids = (0..*height)
                    .map(|_| {
                        next += 1;
                        next
                    })
                    .collect();
                ChartColumn::new(100 + index as u64, ids)
            })
            .collect()
    }

    #[test]
    fn every_preset_is_found_by_its_own_shape_and_none_repeats() {
        for preset in ARRANGEMENTS {
            assert_eq!(matching(&shape(&columns(preset.columns))), Some(*preset));
        }
        for (index, preset) in ARRANGEMENTS.iter().enumerate() {
            assert!(
                ARRANGEMENTS[index + 1..]
                    .iter()
                    .all(|other| other.columns != preset.columns),
                "{} repeats",
                preset.name
            );
        }
    }

    #[test]
    fn a_free_form_grid_matches_no_preset() {
        assert_eq!(matching(&shape(&columns(&[3, 1]))), None);
        assert_eq!(matching(&[]), None);
    }

    #[test]
    fn dealing_keeps_order_and_the_ids_of_columns_that_stay() {
        let preset = Arrangement {
            columns: &[1, 2],
            name: "",
        };
        let dealt = deal(&preset, &[7, 8, 9], &[40], || 41);
        assert_eq!(
            dealt,
            vec![
                ChartColumn::new(40, vec![7]),
                ChartColumn::new(41, vec![8, 9])
            ]
        );
    }
}
