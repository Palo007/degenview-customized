use super::*;

const BAR: i64 = 60;

fn pts(v: &[(usize, f64)]) -> Vec<TimedPoint> {
    v.iter()
        .map(|&(index, price)| TimedPoint {
            index,
            time: 1_000 + index as i64 * BAR,
            price,
        })
        .collect()
}

fn proj(p: ProjectionPattern, v: &[(usize, f64)]) -> Projection {
    project_elliott(p, &pts(v), BAR).unwrap()
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9, "{a} != {b}");
}

// Up impulse: W1 0->10, W2 to 6, W3 to 26 (len 20), W4 to 18, W5.
const UP: [(usize, f64); 6] = [
    (0, 0.0),
    (10, 10.0),
    (14, 6.0),
    (30, 26.0),
    (36, 18.0),
    (50, 30.0),
];

fn down(v: &[(usize, f64)]) -> Vec<(usize, f64)> {
    v.iter().map(|&(i, p)| (i, 100.0 - p)).collect()
}

#[test]
fn wave2_zone_and_invalidation_up() {
    let r = proj(ProjectionPattern::Impulse, &UP[..2]);
    assert_eq!((r.direction, r.current_wave), ("up", "2"));
    close(r.targets[0].low, 3.82);
    close(r.targets[0].high, 5.0);
    close(r.price_invalidation.price, 0.0);
}

#[test]
fn wave3_targets_up_and_down() {
    let r = proj(ProjectionPattern::Impulse, &UP[..3]);
    close(r.targets[0].low, 6.0 + 16.18);
    close(r.targets[1].low, 16.0);
    close(r.targets[1].high, 6.0 + 26.18);
    close(r.price_invalidation.price, 0.0);
    let d = proj(ProjectionPattern::Impulse, &down(&UP[..3]));
    assert_eq!(d.direction, "down");
    close(d.targets[0].high, 94.0 - 16.18);
    close(d.targets[1].high, 84.0);
    close(d.price_invalidation.price, 100.0);
}

#[test]
fn wave4_zone_and_overlap_rule() {
    let r = proj(ProjectionPattern::Impulse, &UP[..4]);
    assert_eq!(r.current_wave, "4");
    close(r.targets[0].low, 26.0 - 0.382 * 20.0);
    close(r.targets[0].high, 26.0 - 0.236 * 20.0);
    close(r.price_invalidation.price, 10.0);
    let dg = proj(ProjectionPattern::Diagonal, &UP[..4]);
    close(dg.price_invalidation.price, 6.0);
    let dn = proj(ProjectionPattern::Impulse, &down(&UP[..4]));
    close(dn.price_invalidation.price, 90.0);
    close(dn.targets[0].high, 100.0 - (26.0 - 0.382 * 20.0));
}

#[test]
fn wave5_targets_up_and_down() {
    let r = proj(ProjectionPattern::Impulse, &UP[..5]);
    assert_eq!(r.current_wave, "5");
    close(r.targets[0].low, 28.0);
    close(r.targets[1].low, 18.0 + 0.618 * 26.0);
    close(r.price_invalidation.price, 18.0);
    let d = proj(ProjectionPattern::Impulse, &down(&UP[..5]));
    close(d.targets[0].low, 72.0);
    close(d.price_invalidation.price, 82.0);
}

#[test]
fn complete_or_bad_counts_give_nothing() {
    assert!(project_elliott(ProjectionPattern::Impulse, &pts(&UP), BAR).is_none());
    assert!(project_elliott(ProjectionPattern::Impulse, &pts(&UP[..1]), BAR).is_none());
    assert!(project_elliott(ProjectionPattern::Impulse, &pts(&UP[..3]), 0).is_none());
    assert!(project_elliott(ProjectionPattern::Zigzag, &pts(&[(0, 5.0), (5, 5.0)]), BAR).is_none());
    assert!(project_elliott(ProjectionPattern::Zigzag, &pts(&[(0, 5.0), (0, 9.0)]), BAR).is_none());
}

// Down zigzag: A 100 -> 80, B up to 90, C.
const ZZ: [(usize, f64); 4] = [(0, 100.0), (10, 80.0), (16, 90.0), (30, 70.0)];

#[test]
fn zigzag_b_and_c() {
    let b = proj(ProjectionPattern::Zigzag, &ZZ[..2]);
    assert_eq!((b.direction, b.current_wave), ("down", "B"));
    close(b.targets[0].low, 80.0 + 0.382 * 20.0);
    close(b.targets[0].high, 80.0 + 0.618 * 20.0);
    close(b.price_invalidation.price, 100.0);
    let c = proj(ProjectionPattern::Zigzag, &ZZ[..3]);
    assert_eq!(c.current_wave, "C");
    close(c.targets[0].low, 70.0);
    close(c.targets[1].low, 90.0 - 32.36);
    close(c.price_invalidation.price, 100.0);
    assert!(project_elliott(ProjectionPattern::Zigzag, &pts(&ZZ), BAR).is_none());
}

#[test]
fn flat_b_and_c_up() {
    let f = [(0, 50.0), (8, 60.0), (16, 51.0), (24, 62.0)];
    let b = proj(ProjectionPattern::Flat, &f[..2]);
    close(b.targets[0].low, 50.0);
    close(b.targets[0].high, 51.0);
    close(b.price_invalidation.price, 60.0 - 13.82);
    let c = proj(ProjectionPattern::Flat, &f[..3]);
    close(c.targets[0].low, 61.0);
    close(c.price_invalidation.price, 51.0);
}

#[test]
fn triangle_legs_and_thrust() {
    // Contracting triangle in an uptrend: A down, B up, C down, D up, E down, thrust up.
    let t = [
        (0, 100.0),
        (10, 80.0),
        (18, 96.0),
        (24, 85.0),
        (30, 93.0),
        (34, 88.0),
    ];
    let c = proj(ProjectionPattern::Triangle, &t[..3]);
    assert_eq!((c.direction, c.current_wave), ("down", "C"));
    close(c.targets[0].high, 96.0 - 0.5 * 16.0);
    close(c.targets[0].low, 96.0 - 0.786 * 16.0);
    close(c.price_invalidation.price, 80.0);
    let b = proj(ProjectionPattern::Triangle, &t[..2]);
    close(b.targets[0].low, 80.0 + 10.0);
    close(b.price_invalidation.price, 100.0);
    let e = proj(ProjectionPattern::Triangle, &t[..5]);
    assert_eq!(e.current_wave, "E");
    close(e.price_invalidation.price, 85.0);
    let th = proj(ProjectionPattern::Triangle, &t);
    assert_eq!(th.current_wave, "thrust");
    close(th.targets[0].low, 88.0 + 20.0); // widest leg A = 20, thrust up from E
    close(th.price_invalidation.price, 88.0);
}

#[test]
fn time_marks_and_limit() {
    // Wave 3 in progress after W2 ends at bar 14: reference is wave 1 (10 bars).
    let r = proj(ProjectionPattern::Impulse, &UP[..3]);
    let idx: Vec<usize> = r.time_marks.iter().map(|m| m.index).collect();
    assert_eq!(idx, vec![14 + 6, 14 + 10, 14 + 16]);
    assert_eq!(r.time_marks[1].time, 1_000 + 24 * BAR);
    assert_eq!(r.time_marks[0].label, "0.618 x wave 1");
    assert_eq!(r.time_invalidation.index, 14 + 27);
    assert_eq!(r.time_invalidation.time, 1_000 + 41 * BAR);
    // Wave 2 has no wave before wave 1 to compare: it uses wave 1.
    let w2 = proj(ProjectionPattern::Impulse, &UP[..2]);
    assert_eq!(w2.time_marks[1].index, 20);
    // Wave 5 compares to wave 3 (16 bars).
    let w5 = proj(ProjectionPattern::Impulse, &UP[..5]);
    assert_eq!(w5.time_marks[1].index, 36 + 16);
}
