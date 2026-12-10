//! Which drawings a click in the Object Tree selects: the plain, Ctrl (Cmd) and Shift clicks of a
//! file list. Pure: the tree passes the drawing rows it shows, top to bottom, and gets back the
//! new selection and the row the next Shift-click counts from.

/// The keys held during a click.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Click {
    /// Ctrl, or Cmd on a Mac: toggles the row.
    pub toggle: bool,
    /// Shift: selects the rows from the anchor to this one.
    pub range: bool,
}

/// The selection after `clicked` was clicked, and the new anchor.
///
/// - A plain click selects that row alone and makes it the anchor.
/// - A toggle click adds the row, or takes it out when it was in, and makes it the anchor.
/// - A range click selects every row between the anchor and the row, both included, and keeps
///   the anchor; with toggle held too the range is added to what was selected. A range with no
///   anchor in the list acts as a plain click.
///
/// `order` is the drawing rows as listed. A selected drawing that is not listed (folded away,
/// filtered out) stays selected through a toggle or a range-add and goes on a plain click.
#[allow(dead_code)]
pub fn click(
    selected: &[u64],
    order: &[u64],
    anchor: Option<u64>,
    clicked: u64,
    keys: Click,
) -> (Vec<u64>, Option<u64>) {
    if keys.range
        && let Some(from) = anchor.and_then(|id| order.iter().position(|row| *row == id))
        && let Some(to) = order.iter().position(|row| *row == clicked)
    {
        let (low, high) = (from.min(to), from.max(to));
        let mut next = if keys.toggle {
            selected.to_vec()
        } else {
            Vec::new()
        };
        for id in &order[low..=high] {
            if !next.contains(id) {
                next.push(*id);
            }
        }
        return (next, anchor);
    }
    if keys.toggle {
        let mut next = selected.to_vec();
        if let Some(index) = next.iter().position(|id| *id == clicked) {
            next.remove(index);
        } else {
            next.push(clicked);
        }
        return (next, Some(clicked));
    }
    (vec![clicked], Some(clicked))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORDER: [u64; 5] = [10, 20, 30, 40, 50];
    const PLAIN: Click = Click {
        toggle: false,
        range: false,
    };
    const TOGGLE: Click = Click {
        toggle: true,
        range: false,
    };
    const RANGE: Click = Click {
        toggle: false,
        range: true,
    };
    const BOTH: Click = Click {
        toggle: true,
        range: true,
    };

    #[test]
    fn a_plain_click_selects_one_row_and_anchors_there() {
        let (selected, anchor) = click(&[10, 20], &ORDER, None, 30, PLAIN);
        assert_eq!((selected, anchor), (vec![30], Some(30)));
    }

    #[test]
    fn a_toggle_click_adds_a_row_and_a_second_one_takes_it_out_again() {
        let (selected, anchor) = click(&[10], &ORDER, Some(10), 30, TOGGLE);
        assert_eq!((selected.clone(), anchor), (vec![10, 30], Some(30)));
        let (selected, anchor) = click(&selected, &ORDER, anchor, 30, TOGGLE);
        assert_eq!((selected, anchor), (vec![10], Some(30)));
    }

    #[test]
    fn a_range_click_selects_from_the_anchor_either_way_and_keeps_the_anchor() {
        let (down, anchor) = click(&[20], &ORDER, Some(20), 40, RANGE);
        assert_eq!((down.clone(), anchor), (vec![20, 30, 40], Some(20)));
        let (up, anchor) = click(&[40], &ORDER, Some(40), 20, RANGE);
        assert_eq!((up, anchor), (vec![20, 30, 40], Some(40)));
        // A second range replaces the first, counting from the same anchor.
        let (again, _) = click(&down, &ORDER, anchor, 10, RANGE);
        assert_eq!(again, vec![10, 20, 30, 40]);
    }

    #[test]
    fn a_range_with_toggle_held_adds_to_what_was_selected() {
        let (selected, anchor) = click(&[10, 20], &ORDER, Some(40), 50, BOTH);
        assert_eq!((selected, anchor), (vec![10, 20, 40, 50], Some(40)));
    }

    #[test]
    fn a_range_without_an_anchor_in_the_list_is_a_plain_click() {
        assert_eq!(click(&[], &ORDER, None, 30, RANGE), (vec![30], Some(30)));
        assert_eq!(
            click(&[], &ORDER, Some(99), 30, RANGE),
            (vec![30], Some(30))
        );
    }

    #[test]
    fn a_selected_drawing_that_is_not_listed_survives_a_toggle() {
        let (selected, _) = click(&[99], &ORDER, None, 10, TOGGLE);
        assert_eq!(selected, vec![99, 10]);
        let (selected, _) = click(&[99], &ORDER, None, 10, PLAIN);
        assert_eq!(selected, vec![10]);
    }
}
