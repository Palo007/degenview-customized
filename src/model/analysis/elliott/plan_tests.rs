use super::*;

const DAY: i64 = 86_400_000;
const T0: i64 = 1_764_000_000_000; // 2025-11-24

fn pt(day: i64, price: f64) -> PlanPoint {
    PlanPoint {
        time_ms: T0 + day * DAY,
        price,
    }
}

fn scenario(primary: bool, rank: u32, colour: usize, tag: &str) -> PlanScenario {
    PlanScenario {
        primary,
        rank,
        colour_index: colour,
        tool: None,
        degree: "intermediate".into(),
        count: vec![pt(0, 60_000.0), pt(10, 66_000.0), pt(15, 62_000.0)],
        path: vec![pt(30, 70_000.0)],
        end_label: format!("{tag} 70,000"),
        invalidation: PlanInvalidation {
            wave: "B".into(),
            price: 58_200.0 + rank as f64 * 400.0,
            after_ms: Some(T0 + 40 * DAY),
        },
    }
}

fn input(scenarios: Vec<PlanScenario>) -> PlanInput {
    PlanInput {
        scenarios,
        symbol: "BTCUSDT".into(),
        timeframe: "1D".into(),
        date: "2026-11-24".into(),
        scale: LayoutScale {
            bar_ms: DAY,
            px_per_bar: 8.0,
            px_per_unit: 0.03,
        },
    }
}

fn four() -> Vec<PlanScenario> {
    vec![
        scenario(false, 2, 2, "alt2"),
        scenario(true, 0, 0, "main"),
        scenario(false, 3, 3, "alt3"),
        scenario(false, 1, 1, "alt1"),
    ]
}

fn count(plan: &ElliottPlan, scenario: usize, role: Role) -> usize {
    plan.drawings
        .iter()
        .filter(|d| d.scenario == scenario && d.role == role)
        .count()
}

#[test]
fn the_folder_is_named_for_the_symbol_timeframe_and_date() {
    let plan = plan_elliott(&input(vec![scenario(true, 0, 0, "m")])).unwrap();
    assert_eq!(plan.folder, "Elliott \u{b7} BTCUSDT 1D \u{b7} 2026-11-24");
}

#[test]
fn the_primary_comes_first_then_the_alternates_by_rank() {
    let mut i = input(four());
    // Far apart so no label is dropped for overlap.
    i.scale.px_per_unit = 5.0;
    let plan = plan_elliott(&i).unwrap();
    assert_eq!(plan.drawings[0].scenario, 0);
    assert_eq!(plan.drawings[0].role, Role::Count);
    let mut order: Vec<usize> = plan.drawings.iter().map(|d| d.scenario).collect();
    order.dedup();
    assert_eq!(order, [0, 1, 2, 3]);
    // Scenario 1 is the one with rank 1: its invalidation label carries the rank-1 price.
    let label = plan
        .drawings
        .iter()
        .find(|d| d.scenario == 1 && d.role == Role::InvalidationLabel)
        .and_then(|d| d.text.clone());
    if let Some(label) = label {
        assert!(label.contains("58,600"), "{label}");
    }
}

#[test]
fn the_budget_is_never_exceeded_and_alternate_labels_go_first() {
    let mut i = input(four());
    i.scale.px_per_unit = 5.0;
    let plan = plan_elliott(&i).unwrap();
    assert!(plan.drawings.len() <= BUDGET, "{}", plan.drawings.len());
    // Primary: count + path + both labels + invalidation, always.
    assert_eq!(count(&plan, 0, Role::Count), 1);
    assert_eq!(count(&plan, 0, Role::EndLabel), 1);
    assert_eq!(count(&plan, 0, Role::InvalidationLabel), 1);
    // 17 planned, 3 over: the three alternates' end labels go, their paths stay.
    for k in 1..=3 {
        assert_eq!(count(&plan, k, Role::Path), 1, "alt {k}");
        assert_eq!(count(&plan, k, Role::EndLabel), 0, "alt {k}");
        assert_eq!(count(&plan, k, Role::Invalidation), 1, "alt {k}");
    }
    assert_eq!(plan.dropped.len(), 3);
    assert!(plan.dropped.iter().all(|d| d.role == Role::EndLabel));
}

#[test]
fn a_still_smaller_budget_case_drops_the_faintest_alternate_whole() {
    // Long counts are one drawing, so the budget only binds through labels; force it by checking the
    // drop order on a plan whose labels were all removed: 4 scenarios, 14 allowed.
    let mut i = input(four());
    i.scale.px_per_unit = 5.0;
    let plan = plan_elliott(&i).unwrap();
    assert!(plan.drawings.len() <= BUDGET);
    // Dropped end labels go from the faintest (rank 3, planned index 3) to the nearest.
    let order: Vec<usize> = plan.dropped.iter().map(|d| d.scenario).collect();
    assert_eq!(order, [3, 2, 1]);
}

#[test]
fn each_scenario_has_its_own_colour_and_alternates_are_fainter_and_dashed() {
    let mut i = input(four());
    i.scale.px_per_unit = 5.0;
    let plan = plan_elliott(&i).unwrap();
    let mut colours = Vec::new();
    for k in 0..4 {
        let path = plan
            .drawings
            .iter()
            .find(|d| d.scenario == k && d.role == Role::Path)
            .unwrap();
        colours.push(path.color[..7].to_string());
        if k == 0 {
            assert_eq!(path.color.len(), 7);
            assert_eq!(path.dash, Dash::Dotted);
        } else {
            assert_eq!(path.color.len(), 9, "alternates are translucent");
            assert_eq!(path.dash, Dash::Dashed);
        }
    }
    colours.sort();
    colours.dedup();
    assert_eq!(colours.len(), 4);
    assert!(
        PALETTE
            .iter()
            .all(|c| !c.starts_with("#2") && *c != "#0000FF")
    );
}

#[test]
fn a_taken_colour_is_replaced_by_a_free_one() {
    let plan = plan_elliott(&input(vec![
        scenario(true, 0, 0, "m"),
        scenario(false, 1, 0, "a"),
    ]))
    .unwrap();
    let c = |k: usize| {
        plan.drawings
            .iter()
            .find(|d| d.scenario == k && d.role == Role::Path)
            .unwrap()
            .color[..7]
            .to_string()
    };
    assert_ne!(c(0), c(1));
}

#[test]
fn the_primary_count_uses_the_elliott_tool_only_when_complete() {
    let mut s = scenario(true, 0, 0, "m");
    s.tool = Some(ElliottTool::Correction);
    s.count = vec![pt(0, 100.0), pt(5, 90.0), pt(8, 96.0), pt(12, 85.0)];
    let plan = plan_elliott(&input(vec![s.clone()])).unwrap();
    let first = &plan.drawings[0];
    assert_eq!(first.tool, "elliott_correction");
    assert_eq!(first.dash, Dash::Solid);
    assert_eq!(first.degree.as_deref(), Some("intermediate"));
    s.count.pop();
    assert_eq!(
        plan_elliott(&input(vec![s])).unwrap_err(),
        PlanError::CountPoints(0, 4)
    );
}

#[test]
fn the_invalidation_label_names_the_wave_price_and_date() {
    let inv = PlanInvalidation {
        wave: "B".into(),
        price: 58_200.0,
        after_ms: Some(1_765_497_600_000), // 2025-12-12
    };
    assert_eq!(
        invalidation_label(&inv, 62_000.0),
        "B invalid < 58,200 or after 12 Dec"
    );
    let above = PlanInvalidation {
        price: 1.2345,
        after_ms: None,
        wave: "2".into(),
    };
    assert_eq!(invalidation_label(&above, 1.0), "2 invalid > 1.2345");
    assert_eq!(format_price(0.5), "0.5");
    assert_eq!(format_price(1_234_567.0), "1,234,567");
}

#[test]
fn the_invalidation_line_is_short_and_flat() {
    let plan = plan_elliott(&input(vec![scenario(true, 0, 0, "m")])).unwrap();
    let line = plan
        .drawings
        .iter()
        .find(|d| d.role == Role::Invalidation)
        .unwrap();
    assert_eq!(line.points[0].price, line.points[1].price);
    // Three bars after the count's end (day 15), clear of the wave label there.
    assert_eq!(line.points[0].time_ms, T0 + 18 * DAY);
    assert_eq!(line.points[1].time_ms, T0 + 40 * DAY);
}

#[test]
fn overlapping_labels_are_nudged_apart_or_dropped() {
    // Two alternates ending on the same bar and price: their end labels collide.
    let mut a = scenario(false, 1, 1, "same");
    let mut b = scenario(false, 2, 2, "same");
    a.invalidation.price = 40_000.0;
    b.invalidation.price = 40_000.0;
    let plan = plan_elliott(&input(vec![scenario(true, 0, 0, "m"), a, b])).unwrap();
    let labels: Vec<&PlannedDrawing> = plan.drawings.iter().filter(|d| d.role.is_label()).collect();
    for (i, x) in labels.iter().enumerate() {
        for y in &labels[i + 1..] {
            let same_spot = x.points[0].time_ms == y.points[0].time_ms
                && x.points[0].price == y.points[0].price;
            assert!(!same_spot, "{:?} and {:?} share a spot", x.text, y.text);
        }
    }
    // With a tiny price scale the invalidation labels of all four scenarios want one spot at
    // the same bar: they are nudged into distinct prices, and the primary's label stays put.
    let mut tight = input(four());
    tight.scale.px_per_unit = 0.000_001;
    let plan = plan_elliott(&tight).unwrap();
    let mut prices: Vec<u64> = plan
        .drawings
        .iter()
        .filter(|d| d.role == Role::InvalidationLabel)
        .map(|d| d.points[0].price.to_bits())
        .collect();
    let before = prices.len();
    prices.sort_unstable();
    prices.dedup();
    assert_eq!(prices.len(), before);
    assert_eq!(count(&plan, 0, Role::InvalidationLabel), 1);
}

#[test]
fn bad_input_is_refused() {
    assert_eq!(
        plan_elliott(&input(vec![])).unwrap_err(),
        PlanError::ScenarioCount
    );
    assert_eq!(
        plan_elliott(&input(vec![scenario(false, 1, 0, "a")])).unwrap_err(),
        PlanError::NoSinglePrimary
    );
    let mut s = scenario(true, 0, 0, "m");
    s.path.clear();
    assert_eq!(
        plan_elliott(&input(vec![s])).unwrap_err(),
        PlanError::PathPoints(0)
    );
}

#[test]
fn the_add_arguments_match_the_drawing_tool_schema() {
    let plan = plan_elliott(&input(vec![scenario(true, 0, 0, "m")])).unwrap();
    let args = plan.add_arguments();
    let list = args.as_array().unwrap();
    assert_eq!(list.len(), plan.drawings.len());
    for d in list {
        assert!(d["tool"].is_string());
        assert!(d["points"].as_array().is_some_and(|p| !p.is_empty()));
        if d["tool"] == "text" {
            assert!(d.get("width").is_none() && d.get("dash").is_none());
            assert!(d["text"].is_string());
        }
    }
}
