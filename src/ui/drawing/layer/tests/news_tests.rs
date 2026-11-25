//! News notes: the pill, its stacking, the card a click opens, and what a click on the card does.

use super::*;
use crate::model::annotation::news_note::{NewsNote, NewsSource, Tone};
use crate::ui::drawing::layer::news_shapes::{self, Reaction};

fn note(title: &str, sentiment: f32, hosts: &[&str]) -> NewsNote {
    let sources = hosts
        .iter()
        .map(|host| NewsSource::new("A story", &format!("https://{host}/story"), "").unwrap())
        .collect();
    NewsNote::new(title, "Why it matters, in a sentence.", sources, sentiment).unwrap()
}

fn news_at(rig: &mut Rig, id: u64, bar: i64, note: NewsNote) {
    let anchor = Anchor {
        time_ms: bar * 60_000,
        price: 105.0,
    };
    rig.drawings
        .push(Drawing::news(id, anchor, note).expect("a valid note"));
    rig.settle();
}

fn pill(rig: &mut Rig, id: u64) -> Rect {
    let level = rig.layer.news_levels.get(&id).copied().unwrap_or(0);
    let screen = rig.screen_of(id);
    screen.news.as_ref().expect("a news shape").pill_at(level)
}

#[test]
fn a_pill_sits_on_the_plot_above_a_bullish_anchor_and_below_a_bearish_one() {
    let mut rig = Rig::new();
    news_at(&mut rig, 1, 4, note("Bullish", 0.6, &["a.example.com"]));
    news_at(&mut rig, 2, 8, note("Bearish", -0.6, &["b.example.com"]));
    for (id, below) in [(1, false), (2, true)] {
        let screen = rig.screen_of(id);
        let news = screen.news.as_ref().unwrap();
        let rect = pill(&mut rig, id);
        assert!(PLOT.contains_rect(rect), "{rect:?}");
        assert_eq!(news.below, below);
        assert_eq!(rect.top() > news.anchor.y, below, "{id}");
        assert!(
            (news.anchor.x - rect.center().x).abs() < 1.0
                || rect.left() <= 4.0
                || rect.right() >= 996.0
        );
    }
}

#[test]
fn the_outline_follows_the_sentiment_green_red_or_gray() {
    use crate::ui::theme;
    let tone = |s: f32| note("T", s, &[]).tone();
    assert_eq!(news_shapes::tone_color(tone(0.5)), theme::UP);
    assert_eq!(news_shapes::tone_color(tone(-0.5)), theme::DOWN);
    assert_eq!(news_shapes::tone_color(tone(0.1)), theme::text_tertiary());
    assert_eq!(
        news_shapes::tone_color(Tone::Neutral),
        theme::text_tertiary()
    );
    assert_ne!(theme::UP, theme::DOWN);
}

#[test]
fn pills_that_would_overlap_stack_and_far_apart_ones_do_not() {
    let mut rig = Rig::new();
    news_at(
        &mut rig,
        1,
        3,
        note(
            "First event of the day, long title",
            0.5,
            &["a.example.com"],
        ),
    );
    news_at(
        &mut rig,
        2,
        4,
        note("Second event right after", 0.5, &["b.example.com"]),
    );
    news_at(
        &mut rig,
        3,
        9,
        note("A different day", 0.5, &["c.example.com"]),
    );
    let levels: Vec<usize> = (1..=3).map(|id| rig.layer.news_levels[&id]).collect();
    assert_ne!(levels[0], levels[1], "{levels:?}");
    assert_eq!(levels[2], 0, "{levels:?}");
    let (a, b) = (pill(&mut rig, 1), pill(&mut rig, 2));
    assert!(!a.intersects(b), "{a:?} {b:?}");
}

#[test]
fn a_click_on_the_pill_opens_its_card_and_the_cross_closes_it() {
    let mut rig = Rig::new();
    news_at(
        &mut rig,
        1,
        4,
        note(
            "Oct 20: tariff pause, +3.1%",
            0.6,
            &["a.example.com", "b.example.com"],
        ),
    );
    let rect = pill(&mut rig, 1);
    rig.click(rect.center());
    assert!(rig.layer.open_notes.contains(&1), "opened");
    rig.settle();
    let (_, card) = rig.layer.news_hits.cards[0];
    assert!(PLOT.contains_rect(card), "{card:?}");
    // A click inside the card, away from its links and cross, leaves it open.
    rig.click(card.center());
    assert!(rig.layer.open_notes.contains(&1));
    let (_, cross) = rig.layer.news_hits.closes[0];
    rig.click(cross.center());
    assert!(!rig.layer.open_notes.contains(&1), "closed by the cross");
}

#[test]
fn a_link_on_the_card_asks_to_open_its_address_and_nothing_else_does() {
    let mut rig = Rig::new();
    news_at(&mut rig, 1, 4, note("Event", 0.0, &["a.example.com"]));
    let at = pill(&mut rig, 1).center();
    rig.click(at);
    rig.settle();
    assert_eq!(rig.layer.news_hits.links.len(), 1);
    let (rect, url) = rig.layer.news_hits.links[0].clone();
    assert_eq!(url, "https://a.example.com/story");
    assert_eq!(
        rig.layer.news_hits.at(rect.center()),
        Some(Reaction::Open(url))
    );
    let (id, cross) = rig.layer.news_hits.closes[0];
    assert_eq!(
        rig.layer.news_hits.at(cross.center()),
        Some(Reaction::Close(id))
    );
    assert_eq!(rig.layer.news_hits.at(pos2(1.0, 1.0)), None);
}

#[test]
fn escape_and_a_click_elsewhere_close_the_card() {
    let mut rig = Rig::new();
    news_at(&mut rig, 1, 4, note("Event", 0.0, &["a.example.com"]));
    let at = pill(&mut rig, 1).center();
    rig.click(at);
    assert!(rig.layer.open_notes.contains(&1));
    rig.key(Key::Escape);
    assert!(rig.layer.open_notes.is_empty());
    let at = pill(&mut rig, 1).center();
    rig.click(at);
    rig.settle();
    rig.click(pos2(900.0, 380.0));
    assert!(rig.layer.open_notes.is_empty());
}

#[test]
fn a_long_title_is_cut_to_the_pill_and_a_pill_is_never_wider_than_its_limit() {
    let mut rig = Rig::new();
    let long = "x".repeat(80);
    news_at(
        &mut rig,
        1,
        4,
        note(
            &long,
            0.0,
            &[
                "a.example.com",
                "b.example.com",
                "c.example.com",
                "d.example.com",
            ],
        ),
    );
    let screen = rig.screen_of(1);
    let news = screen.news.as_ref().unwrap();
    assert!(news.pill.width() <= news_shapes::PILL_MAX_W + 0.5);
    assert!(news.label.ends_with('…'));
    assert_eq!(news.badges.len(), news_shapes::MAX_BADGES);
}

fn label_of(rig: &Rig, id: u64) -> Option<Anchor> {
    match rig.drawings.iter().find(|d| d.id() == id)?.geometry() {
        Some(Geometry::News { note, .. }) => note.label,
        _ => None,
    }
}

fn anchor_of(rig: &Rig, id: u64) -> Anchor {
    rig.drawings
        .iter()
        .find(|d| d.id() == id)
        .unwrap()
        .anchors()[0]
}

#[test]
fn dragging_the_pill_saves_its_place_in_one_undo_step_and_the_leader_stretches() {
    let mut rig = Rig::new();
    news_at(&mut rig, 1, 4, note("Event", 0.6, &["a.example.com"]));
    let before = anchor_of(&rig, 1);
    let start = pill(&mut rig, 1);
    let diamond = rig.screen_of(1).news.as_ref().unwrap().anchor;
    let near = leader_len(&mut rig, 1);
    rig.drag(start.center(), start.center() + vec2(200.0, 150.0));
    rig.settle();
    assert_eq!(rig.undo_steps, 1, "one drag, one undo step");
    assert_eq!(anchor_of(&rig, 1), before, "the anchor stays on its bar");
    assert!(label_of(&rig, 1).is_some(), "the pill's place is saved");
    let moved = pill(&mut rig, 1);
    assert!(
        (moved.min - (start.min + vec2(200.0, 150.0))).length() < 2.0,
        "{moved:?}"
    );
    assert_eq!(rig.screen_of(1).news.as_ref().unwrap().anchor, diamond);
    assert!(leader_len(&mut rig, 1) > near + 100.0);
}

fn leader_len(rig: &mut Rig, id: u64) -> f32 {
    let rect = pill(rig, id);
    let anchor = rig.screen_of(id).news.as_ref().unwrap().anchor;
    news_shapes::leader_end(rect, news_shapes::PILL_H / 2.0, anchor)
        .map_or(0.0, |end| (anchor - end).length())
}

#[test]
fn a_small_wobble_is_a_click_not_a_drag() {
    let mut rig = Rig::new();
    news_at(&mut rig, 1, 4, note("Event", 0.6, &["a.example.com"]));
    let at = pill(&mut rig, 1).center();
    rig.click(at);
    assert_eq!(rig.undo_steps, 0);
    assert!(label_of(&rig, 1).is_none());
    assert!(rig.layer.open_notes.contains(&1));
}

#[test]
fn a_placed_pill_is_not_stacked_and_leaves_the_others_alone() {
    let mut rig = Rig::new();
    news_at(
        &mut rig,
        1,
        3,
        note("First event of the day, long", 0.5, &["a.example.com"]),
    );
    news_at(
        &mut rig,
        2,
        4,
        note("Second event right after", 0.5, &["b.example.com"]),
    );
    assert_eq!(rig.layer.news_levels.len(), 2);
    let second = pill(&mut rig, 2);
    rig.drag(second.center(), second.center() + vec2(0.0, 150.0));
    rig.settle();
    assert!(label_of(&rig, 2).is_some());
    assert!(!rig.layer.news_levels.contains_key(&2), "not stacked");
    assert_eq!(
        rig.layer.news_levels.get(&1),
        Some(&0),
        "the other is alone now"
    );
}

#[test]
fn the_diamond_moves_the_anchor_and_a_placed_pill_stays() {
    let mut rig = Rig::new();
    news_at(&mut rig, 1, 4, note("Event", 0.6, &["a.example.com"]));
    let first = pill(&mut rig, 1);
    rig.drag(first.center(), first.center() + vec2(0.0, 100.0));
    rig.settle();
    let placed = pill(&mut rig, 1);
    let diamond = rig.screen_of(1).news.as_ref().unwrap().anchor;
    let before = anchor_of(&rig, 1);
    rig.drag(diamond, diamond + vec2(200.0, 0.0));
    rig.settle();
    assert_ne!(anchor_of(&rig, 1).time_ms, before.time_ms);
    assert_eq!(pill(&mut rig, 1), placed);
}

#[test]
fn the_card_opens_where_the_pill_was_and_a_header_click_folds_it_back() {
    let mut rig = Rig::new();
    news_at(&mut rig, 1, 4, note("Event", 0.6, &["a.example.com"]));
    let first = pill(&mut rig, 1);
    // Put it low, so the card fits below its corner.
    rig.drag(first.center(), first.center() + vec2(0.0, 120.0));
    rig.settle();
    let corner = pill(&mut rig, 1).min;
    let at = pill(&mut rig, 1).center();
    rig.click(at);
    rig.settle();
    let (_, card) = rig.layer.news_hits.cards[0];
    assert!(
        (card.min - corner).length() < 0.5,
        "{card:?} grows from {corner:?}"
    );
    let (_, head) = rig.layer.news_hits.heads[0];
    rig.click(pos2(head.left() + 20.0, head.top() + 8.0));
    assert!(!rig.layer.open_notes.contains(&1), "folded back");
    rig.settle();
    assert_eq!(pill(&mut rig, 1).min, corner);
}
