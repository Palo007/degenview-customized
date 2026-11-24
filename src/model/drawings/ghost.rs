//! Drawings that are only proposed: what the co-pilot would draw once the user allows it.
//!
//! A ghost is plain data, built on the app thread when the question is asked and carried with it,
//! so nothing on an agent's thread touches a chart. The chart paints it faint, over its own
//! drawings, until the question is answered or runs out.

use crate::model::drawings::Drawing;

/// The first id a ghost takes. Far above any id a chart hands out, so a ghost never shares a
/// painter cache entry with a stored drawing (an edit's ghost would otherwise have its id).
pub const GHOST_ID_BASE: u64 = u64::MAX / 2;

/// The drawings one open question would put on one chart.
#[derive(Clone, Debug, PartialEq)]
pub struct Ghost {
    pub workspace_id: u64,
    pub chart_id: u64,
    pub drawings: Vec<Drawing>,
}

// A ghost only holds drawings the app built from finite anchors, so equality is total.
impl Eq for Ghost {}

impl Ghost {
    /// The planned `drawings` for a chart, numbered from [`GHOST_ID_BASE`] and shown whatever
    /// their visibility or lock, since they are not on the chart yet.
    pub fn new(workspace_id: u64, chart_id: u64, drawings: Vec<Drawing>) -> Self {
        let drawings = drawings
            .into_iter()
            .zip(GHOST_ID_BASE..)
            .map(|(drawing, id)| {
                let mut drawing = drawing.with_id(id);
                drawing.set_hidden(false);
                drawing.set_locked(false);
                drawing
            })
            .collect();
        Self {
            workspace_id,
            chart_id,
            drawings,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Anchor, Tool};

    #[test]
    fn a_ghost_takes_ids_no_chart_hands_out_and_is_always_visible() {
        let at = |time_ms, price| Anchor { time_ms, price };
        let mut line = Drawing::build(
            Tool::TrendLine,
            7,
            &[at(1, 10.0), at(2, 12.0)],
            Tool::TrendLine.default_style(),
        )
        .unwrap();
        line.set_hidden(true);
        let ghost = Ghost::new(1, 2, vec![line.clone(), line]);
        let ids: Vec<u64> = ghost.drawings.iter().map(Drawing::id).collect();
        assert_eq!(ids, [GHOST_ID_BASE, GHOST_ID_BASE + 1]);
        assert!(ghost.drawings.iter().all(|drawing| !drawing.hidden()));
    }
}
