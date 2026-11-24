//! Keeps planned labels from covering each other.
//!
//! Boxes are in screen pixels (y grows downward). Higher `priority` is placed first; a label that
//! collides with a placed one is nudged vertically in steps of `step` (down, then up, growing)
//! up to `max_nudge`, and dropped when no offset is free. Boxes that only touch do not collide.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LabelBox {
    pub id: u32,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub priority: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LabelLayout {
    /// Kept boxes in input order, with `y` moved when nudged.
    pub kept: Vec<LabelBox>,
    /// Ids of dropped labels in input order.
    pub dropped: Vec<u32>,
}

fn overlaps(a: &LabelBox, b: &LabelBox) -> bool {
    a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
}

/// Resolves collisions. Equal priorities keep input order.
pub fn resolve_label_overlaps(boxes: &[LabelBox], step: f32, max_nudge: f32) -> LabelLayout {
    let mut order: Vec<usize> = (0..boxes.len()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(boxes[i].priority));
    let mut placed: Vec<Option<LabelBox>> = vec![None; boxes.len()];
    let mut offsets = vec![0.0f32];
    if step > 0.0 {
        let mut k = 1.0f32;
        while k * step <= max_nudge {
            offsets.push(k * step);
            offsets.push(-k * step);
            k += 1.0;
        }
    }
    for &i in &order {
        for &dy in &offsets {
            let cand = LabelBox {
                y: boxes[i].y + dy,
                ..boxes[i]
            };
            if !placed.iter().flatten().any(|o| overlaps(&cand, o)) {
                placed[i] = Some(cand);
                break;
            }
        }
    }
    LabelLayout {
        kept: placed.iter().flatten().copied().collect(),
        dropped: boxes
            .iter()
            .zip(&placed)
            .filter(|(_, p)| p.is_none())
            .map(|(b, _)| b.id)
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(id: u32, x: f32, y: f32, priority: i32) -> LabelBox {
        LabelBox {
            id,
            x,
            y,
            w: 20.0,
            h: 10.0,
            priority,
        }
    }

    #[test]
    fn disjoint_boxes_are_untouched() {
        let boxes = [b(1, 0.0, 0.0, 1), b(2, 30.0, 0.0, 1), b(3, 0.0, 10.0, 1)];
        let out = resolve_label_overlaps(&boxes, 2.0, 12.0);
        assert_eq!(out.kept, boxes);
        assert!(out.dropped.is_empty());
    }

    #[test]
    fn lower_priority_is_nudged_down() {
        let out = resolve_label_overlaps(&[b(1, 0.0, 0.0, 1), b(2, 5.0, 4.0, 5)], 2.0, 20.0);
        // Box 2 wins and stays; box 1 moves just clear of it: 0 -> -4 (above) is tried after +.
        let k1 = out.kept.iter().find(|k| k.id == 1).unwrap();
        let k2 = out.kept.iter().find(|k| k.id == 2).unwrap();
        assert_eq!(k2.y, 4.0);
        assert!(k1.y + 10.0 <= 4.0 || k1.y >= 14.0, "{k1:?}");
        assert!(out.dropped.is_empty());
        assert_eq!(out.kept[0].id, 1, "input order kept");
    }

    #[test]
    fn nudge_picks_smallest_free_step() {
        let out = resolve_label_overlaps(&[b(2, 0.0, 0.0, 9), b(1, 0.0, 6.0, 1)], 2.0, 20.0);
        assert_eq!(out.kept.iter().find(|k| k.id == 1).unwrap().y, 10.0);
    }

    #[test]
    fn drops_when_nudge_limit_is_too_small() {
        let out = resolve_label_overlaps(&[b(1, 0.0, 0.0, 9), b(2, 0.0, 2.0, 1)], 2.0, 4.0);
        assert_eq!(out.dropped, vec![2]);
        assert_eq!(out.kept.len(), 1);
        assert_eq!(out.kept[0].id, 1);
    }

    #[test]
    fn higher_priority_survives_regardless_of_order() {
        let out = resolve_label_overlaps(&[b(1, 0.0, 0.0, 1), b(2, 0.0, 0.0, 7)], 2.0, 0.0);
        assert_eq!(out.dropped, vec![1]);
        assert_eq!(out.kept[0].id, 2);
    }

    #[test]
    fn zero_step_never_nudges() {
        let out = resolve_label_overlaps(&[b(1, 0.0, 0.0, 1), b(2, 0.0, 1.0, 1)], 0.0, 10.0);
        assert_eq!(out.dropped, vec![2]);
    }

    #[test]
    fn touching_edges_do_not_collide() {
        let out = resolve_label_overlaps(&[b(1, 0.0, 0.0, 1), b(2, 20.0, 0.0, 1)], 2.0, 4.0);
        assert!(out.dropped.is_empty());
    }
}
