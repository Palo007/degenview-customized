//! Compaction of a Pine chat: where the marker goes and putting it in. Pure. The whole chat stays
//! visible; a `Turn::Summary` holds the gist, and the model is sent that summary in place of every
//! turn before it (`prompt::build_messages`). The rule for where the marker goes is the chart
//! co-pilot's, shared through `model::copilot::compaction_point`.

use super::prompt::Turn;
use crate::model::copilot::{TurnKind, compaction_point};

/// Where a marker would go in `turns`: the turns before it are summarised and those after it are
/// replayed as they are. `None` when nothing new is left to summarise.
pub fn point(turns: &[Turn]) -> Option<usize> {
    let kinds: Vec<TurnKind> = turns
        .iter()
        .map(|turn| match turn {
            Turn::User(_) | Turn::UserWith { .. } => TurnKind::User,
            Turn::Assistant { .. } | Turn::Interrupted { .. } => TurnKind::Reply,
            Turn::Summary(_) => TurnKind::Marker,
        })
        .collect();
    compaction_point(&kinds)
}

/// Puts a marker holding `summary` at `point`. False, and nothing changed, when the point is past
/// the end or the summary is empty.
pub fn insert(turns: &mut Vec<Turn>, point: usize, summary: &str) -> bool {
    let summary = summary.trim();
    if point > turns.len() || summary.is_empty() {
        return false;
    }
    turns.insert(point, Turn::Summary(summary.to_owned()));
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pine_studio::ai::prompt::Mode;

    fn exchanges(count: usize) -> Vec<Turn> {
        (0..count)
            .flat_map(|n| {
                [
                    Turn::User(format!("question {n}")),
                    Turn::Assistant {
                        text: format!("answer {n}"),
                        mode: Mode::Ask,
                    },
                ]
            })
            .collect()
    }

    #[test]
    fn the_point_keeps_the_last_two_exchanges_out() {
        let turns = exchanges(6);
        assert_eq!(point(&turns), Some(8));
        // Few turns: everything is summarised.
        assert_eq!(point(&exchanges(2)), Some(4));
        assert_eq!(point(&[]), None);
    }

    #[test]
    fn nothing_to_compact_after_a_fresh_marker() {
        let mut turns = exchanges(2);
        turns.push(Turn::Summary("Gist.".to_owned()));
        assert_eq!(point(&turns), None);
        turns.extend(exchanges(1));
        assert_eq!(point(&turns), Some(turns.len()));
    }

    #[test]
    fn insert_refuses_an_empty_summary_or_a_bad_point() {
        let mut turns = exchanges(2);
        assert!(!insert(&mut turns, 2, "  \n"));
        assert!(!insert(&mut turns, 5, "Gist."));
        assert_eq!(turns.len(), 4);
        assert!(insert(&mut turns, 2, " Gist.\n"));
        assert_eq!(turns[2], Turn::Summary("Gist.".to_owned()));
        assert_eq!(turns.len(), 5);
    }
}
