//! The News note on the chart: a rounded pill near the bar it is about, favicon badges and a title
//! inside it, a thin leader to a small diamond at the anchor price, and (while its note is open) a
//! floating card with the text and the links. Colours follow the note's sentiment: green above
//! [`TONE_THRESHOLD`], red below its negative, else neutral gray.
//!
//! The shape (`project`) is built once per projection like every other drawing's; notes whose pills
//! would overlap are stacked by [`stack_levels`], which the layer works out each frame and passes in
//! as a level when it paints or hit-tests, so a level never rebuilds a shape.

use super::Projection;
use super::edit::Part;
use super::shape::{HandleSpot, Screen};
use crate::model::annotation::news_note::{NewsNote, Tone, badge_letter};
use crate::model::drawings::style::TextStyle;
use crate::service::annotation::favicon::{self, Icon};
use crate::service::notify::Notify;
use crate::ui::theme;
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Galley, Id, Painter, Pos2, Rect, Shape, Stroke,
    StrokeKind, TextureHandle, TextureOptions, epaint::text::TextWrapping, text::LayoutJob, vec2,
};
use std::collections::HashMap;
use std::sync::Arc;

/// The pill's height.
pub(super) const PILL_H: f32 = 22.0;
/// The widest a pill gets; a longer title is cut with an ellipsis.
pub(super) const PILL_MAX_W: f32 = 280.0;
/// Room kept between stacked pills.
const STACK_GAP: f32 = 4.0;
/// How far the pill sits from its anchor.
const LEAD: f32 = 22.0;
const PAD: f32 = 8.0;
const BADGE_R: f32 = 7.5;
const BADGE_STEP: f32 = 10.0;
/// Most badges a pill or a card shows.
pub(super) const MAX_BADGES: usize = 3;
const DIAMOND: f32 = 4.0;
const CARD_W: f32 = 320.0;
const CARD_PAD: f32 = 12.0;
pub(super) const CARD_CORNER: u8 = 8;

/// What the layer remembers of the open cards it painted, for the next click.
#[derive(Default)]
pub(super) struct NewsHits {
    /// Each open card's rectangle: a click inside one is kept from closing it.
    pub cards: Vec<(u64, Rect)>,
    /// Each card's close button.
    pub closes: Vec<(u64, Rect)>,
    /// Each card's header: a click on it (not on the cross) folds the card into its pill.
    pub heads: Vec<(u64, Rect)>,
    /// Each source link, with its address (always http or https).
    pub links: Vec<(Rect, String)>,
}

impl NewsHits {
    pub(super) fn clear(&mut self) {
        self.cards.clear();
        self.closes.clear();
        self.heads.clear();
        self.links.clear();
    }

    /// What is under `point`: a link to open, a card to close, or a card to leave as it is.
    pub(super) fn at(&self, point: Pos2) -> Option<Reaction> {
        if let Some((id, _)) = self
            .closes
            .iter()
            .rev()
            .find(|(_, rect)| rect.contains(point))
        {
            return Some(Reaction::Close(*id));
        }
        if let Some((_, url)) = self
            .links
            .iter()
            .rev()
            .find(|(rect, _)| rect.contains(point))
        {
            return Some(Reaction::Open(url.clone()));
        }
        if let Some((id, _)) = self
            .heads
            .iter()
            .rev()
            .find(|(_, rect)| rect.contains(point))
        {
            return Some(Reaction::Collapse(*id));
        }
        self.cards
            .iter()
            .rev()
            .any(|(_, rect)| rect.contains(point))
            .then_some(Reaction::Keep)
    }
}

/// What a click on an open card does.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Reaction {
    Close(u64),
    /// The header was clicked: the card folds back into its pill.
    Collapse(u64),
    Open(String),
    Keep,
}

/// One favicon badge of a pill, at level 0.
#[derive(Clone, Debug)]
pub(super) struct Badge {
    pub center: Pos2,
    pub host: String,
    pub letter: char,
}

/// A pill, its leader and its badges, at level 0 (the row nearest the anchor).
#[derive(Clone, Debug)]
pub(super) struct NewsDraw {
    pub pill: Rect,
    /// The pill is under its anchor (a note that is not bullish rests on its bar's low).
    pub below: bool,
    pub tone: Tone,
    /// The title, cut to fit the pill.
    pub label: String,
    pub label_at: Pos2,
    pub badges: Vec<Badge>,
    /// The pill was put where it is by the user (its note has a label position): it is never
    /// stacked.
    pub placed: bool,
    /// The diamond, on the anchor price.
    pub anchor: Pos2,
    pub note: NewsNote,
    pub time_ms: i64,
}

impl NewsDraw {
    /// How far a pill at `level` is moved from level 0: away from its anchor.
    pub(super) fn shift(&self, level: usize) -> f32 {
        if self.placed {
            return 0.0;
        }
        let step = (PILL_H + STACK_GAP) * level as f32;
        if self.below { step } else { -step }
    }

    /// The pill as painted at `level`.
    pub(super) fn pill_at(&self, level: usize) -> Rect {
        self.pill.translate(vec2(0.0, self.shift(level)))
    }
}

/// The point of a rounded rectangle nearest `point`, where a leader leaves it for the diamond at
/// `point`; `None` when the point is inside it (nothing to draw).
pub(super) fn leader_end(rect: Rect, corner: f32, point: Pos2) -> Option<Pos2> {
    if rect.contains(point) {
        return None;
    }
    let radius = corner
        .min(rect.width() / 2.0)
        .min(rect.height() / 2.0)
        .max(0.0);
    let core = rect.shrink2(vec2(radius, radius));
    let near = Pos2::new(
        point.x.clamp(core.left(), core.right()),
        point.y.clamp(core.top(), core.bottom()),
    );
    let away = point - near;
    if away.length() <= f32::EPSILON {
        return None;
    }
    Some(near + away.normalized() * radius)
}

/// The colour of a tone: the chart's up and down colours, or neutral gray.
pub(super) fn tone_color(tone: Tone) -> Color32 {
    match tone {
        Tone::Positive => theme::UP,
        Tone::Negative => theme::DOWN,
        Tone::Neutral => theme::text_tertiary(),
    }
}

/// The level of each span, in order, so that spans on one level never overlap (nor come within
/// [`STACK_GAP`] of each other): each takes the lowest level whose last span has ended. Spans are
/// `(left, right)` on screen.
pub(super) fn stack_levels(spans: &[(f32, f32)]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..spans.len()).collect();
    order.sort_by(|a, b| spans[*a].0.total_cmp(&spans[*b].0));
    let mut ends: Vec<f32> = Vec::new();
    let mut levels = vec![0; spans.len()];
    for index in order {
        let (left, right) = spans[index];
        let level = ends
            .iter()
            .position(|end| left >= *end + STACK_GAP)
            .unwrap_or(ends.len());
        if level == ends.len() {
            ends.push(right);
        } else {
            ends[level] = right;
        }
        levels[index] = level;
    }
    levels
}

fn pill_text() -> TextStyle {
    TextStyle {
        size: 12.0,
        ..TextStyle::default()
    }
}

/// `text` cut with an ellipsis until it measures at most `max`; the text and its width.
fn fit(proj: &Projection, text: &str, max: f32) -> (String, f32) {
    let style = pill_text();
    let width = |text: &str| proj.measure.size(text, &style, f32::INFINITY).x.ceil();
    let full = width(text);
    if full <= max {
        return (text.to_owned(), full);
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut low, mut high) = (0, chars.len());
    while low < high {
        let middle = (low + high).div_ceil(2);
        let candidate: String = chars[..middle].iter().collect::<String>() + "…";
        if width(&candidate) <= max {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    let cut: String = chars[..low]
        .iter()
        .collect::<String>()
        .trim_end()
        .to_owned()
        + "…";
    let measured = width(&cut);
    (cut, measured)
}

/// The shape of a news note whose anchor is at `at` on screen, for the bar at `time_ms`.
pub(super) fn project(
    note: &NewsNote,
    time_ms: i64,
    at: Pos2,
    proj: &Projection,
) -> Option<Screen> {
    let hosts = note.hosts();
    let badge_count = hosts.len().min(MAX_BADGES);
    let badges_w = if badge_count == 0 {
        0.0
    } else {
        BADGE_R * 2.0 + BADGE_STEP * (badge_count - 1) as f32 + 5.0
    };
    let max_label = (PILL_MAX_W - 2.0 * PAD - badges_w).max(40.0);
    let (label, label_w) = fit(proj, &note.title, max_label);
    let width = (2.0 * PAD + badges_w + label_w).max(PILL_H);
    let below = !note.rests_on_high();
    let plot = proj.plot;
    let dragged = note
        .label
        .map(|label| proj.point(label))
        .filter(|point| point.x.is_finite() && point.y.is_finite());
    let left = if let Some(point) = dragged {
        point.x
    } else if width + 8.0 >= plot.width() {
        plot.left()
    } else {
        (at.x - width / 2.0).clamp(plot.left() + 4.0, plot.right() - 4.0 - width)
    };
    let top = if let Some(point) = dragged {
        point.y
    } else if below {
        at.y + LEAD
    } else {
        at.y - LEAD - PILL_H
    };
    let pill = Rect::from_min_size(Pos2::new(left, top), vec2(width, PILL_H));
    let mid = pill.center().y;
    let badges = hosts
        .iter()
        .take(badge_count)
        .enumerate()
        .map(|(index, host)| Badge {
            center: Pos2::new(pill.left() + PAD + BADGE_R + BADGE_STEP * index as f32, mid),
            host: host.clone(),
            letter: badge_letter(
                note.sources
                    .iter()
                    .find(|source| source.host().as_deref() == Some(host.as_str()))
                    .map_or(host.as_str(), |source| &source.site),
            ),
        })
        .collect();
    let draw = NewsDraw {
        pill,
        below,
        tone: note.tone(),
        label,
        label_at: Pos2::new(pill.left() + PAD + badges_w, mid),
        badges,
        placed: dragged.is_some(),
        anchor: at,
        note: note.clone(),
        time_ms,
    };
    let mut screen = Screen::empty();
    screen.hit.push(pill);
    screen.handles = vec![HandleSpot {
        part: Part::Anchor(0),
        pos: at,
        control: false,
    }];
    screen.news = Some(draw);
    screen.finish(DIAMOND + 4.0)
}

// MARK: Paint

fn icons_id() -> Id {
    Id::unique("news-favicons")
}

/// The texture of `host`'s icon, when it is on disk or fetched; asks for it the first time.
fn icon_texture(ctx: &egui::Context, host: &str) -> Option<egui::TextureId> {
    let wake = ctx.clone();
    match favicon::lookup(host, &Notify::new(move || wake.request_repaint())) {
        Icon::Ready(png) => {
            let cached = ctx
                .data(|data| data.get_temp::<HashMap<String, TextureHandle>>(icons_id()))
                .and_then(|map| map.get(host).cloned());
            if let Some(handle) = cached {
                return Some(handle.id());
            }
            let image = crate::service::annotation::ingest::pixels(&png)?;
            let handle = ctx.load_texture(format!("favicon:{host}"), image, TextureOptions::LINEAR);
            let id = handle.id();
            ctx.data_mut(|data| {
                data.get_temp_mut_or_default::<HashMap<String, TextureHandle>>(icons_id())
                    .insert(host.to_owned(), handle);
            });
            Some(id)
        }
        Icon::Loading | Icon::Missing => None,
    }
}

/// One badge: the site's icon in a circle, or its first letter in a gray one, ringed in the
/// colour the badge sits on so overlapping badges read as separate.
fn paint_badge(painter: &Painter, center: Pos2, badge: &Badge, ring: Color32) {
    let rect = Rect::from_center_size(center, vec2(BADGE_R * 2.0, BADGE_R * 2.0));
    painter.circle_filled(center, BADGE_R + 1.2, ring);
    match icon_texture(painter.ctx(), &badge.host) {
        Some(texture) => {
            painter.circle_filled(center, BADGE_R, Color32::WHITE);
            painter.add(
                egui::epaint::RectShape::filled(rect, BADGE_R, Color32::WHITE)
                    .with_texture(texture, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0))),
            );
        }
        None => {
            painter.circle_filled(center, BADGE_R, theme::text_tertiary());
            painter.text(
                center,
                Align2::CENTER_CENTER,
                badge.letter,
                FontId::proportional(9.5),
                theme::pick(Color32::BLACK, Color32::WHITE),
            );
        }
    }
}

/// Paints the leader and the diamond: the leader runs from the nearest point of `target` (the
/// pill, or the card that replaced it) to the diamond, so it stretches as the pill is dragged.
/// The layer paints every one before any pill.
pub(super) fn paint_leader(painter: &Painter, news: &NewsDraw, target: Rect, corner: f32) {
    let tone = tone_color(news.tone);
    if let Some(start) = leader_end(target, corner, news.anchor) {
        painter.line_segment(
            [start, news.anchor],
            Stroke::new(1.0, tone.gamma_multiply(0.8)),
        );
    }
    let c = news.anchor;
    painter.add(Shape::convex_polygon(
        vec![
            Pos2::new(c.x, c.y - DIAMOND),
            Pos2::new(c.x + DIAMOND, c.y),
            Pos2::new(c.x, c.y + DIAMOND),
            Pos2::new(c.x - DIAMOND, c.y),
        ],
        tone,
        Stroke::new(1.0, theme::surface()),
    ));
}

/// Paints the pill, its badges and its title at `level`.
pub(super) fn paint_pill(painter: &Painter, news: &NewsDraw, level: usize, open: bool) {
    let tone = tone_color(news.tone);
    let pill = news.pill_at(level);
    painter.rect_filled(pill, PILL_H / 2.0, theme::surface());
    painter.rect_stroke(
        pill,
        PILL_H / 2.0,
        Stroke::new(if open { 1.25 } else { 0.75 }, tone),
        StrokeKind::Inside,
    );
    for badge in news.badges.iter().rev() {
        let center = badge.center + vec2(0.0, news.shift(level));
        paint_badge(painter, center, badge, theme::surface());
    }
    painter.text(
        news.label_at + vec2(0.0, news.shift(level)),
        Align2::LEFT_CENTER,
        &news.label,
        FontId::proportional(12.0),
        theme::text_primary(),
    );
}

fn job(text: &str, size: f32, bold: bool, color: Color32, width: f32, rows: usize) -> LayoutJob {
    let mut job = LayoutJob::simple(text.to_owned(), FontId::proportional(size), color, width);
    if bold {
        for section in &mut job.sections {
            section.format.coords = egui::epaint::text::VariationCoords::new([("wght", 700.0)]);
        }
    }
    job.wrap = TextWrapping {
        max_width: width,
        max_rows: rows,
        break_anywhere: false,
        overflow_character: Some('…'),
    };
    job
}

/// An open card, measured: its rectangle and the text laid out in it.
pub(super) struct CardLayout {
    pub rect: Rect,
    title: Arc<Galley>,
    meta: Arc<Galley>,
    body: Option<Arc<Galley>>,
    links: Vec<(Arc<Galley>, String)>,
    badges_w: f32,
}

/// Lays out the open card of a note, growing from its pill's top-left corner (the pill is
/// replaced by it, in place). A card that would sit on its own diamond grows upward from the
/// pill's bottom edge instead, and one that does not fit is moved back inside the plot.
pub(super) fn layout_card(
    painter: &Painter,
    plot: Rect,
    news: &NewsDraw,
    level: usize,
) -> CardLayout {
    let note = &news.note;
    let width = CARD_W.min(plot.width() - 16.0).max(180.0);
    let inner = width - 2.0 * CARD_PAD;
    let title = painter.layout_job(job(
        &note.title,
        13.0,
        true,
        theme::text_primary(),
        inner - 22.0,
        3,
    ));
    let byline = note.byline(news.time_ms);
    let badge_count = news.badges.len();
    let badges_w = if badge_count == 0 {
        0.0
    } else {
        BADGE_R * 2.0 + BADGE_STEP * (badge_count - 1) as f32 + 6.0
    };
    let meta = painter.layout_job(job(
        &byline,
        11.0,
        false,
        theme::text_secondary(),
        inner - badges_w,
        1,
    ));
    let body = (!note.body.is_empty()).then(|| {
        painter.layout_job(job(
            &note.body,
            12.0,
            false,
            theme::text_primary(),
            inner,
            40,
        ))
    });
    let links: Vec<_> = note
        .sources
        .iter()
        .map(|source| {
            let words = if source.title == source.site || source.title.is_empty() {
                source.site.clone()
            } else {
                format!("{} · {}", source.site, source.title)
            };
            let mut line = job(&words, 11.0, false, theme::text_secondary(), inner, 1);
            for section in &mut line.sections {
                section.format.underline = Stroke::new(1.0, theme::text_secondary());
            }
            (painter.layout_job(line), source.url.clone())
        })
        .collect();
    let mut height = 3.0 + CARD_PAD + title.size().y + 6.0 + 16.0;
    if let Some(body) = &body {
        height += 8.0 + body.size().y;
    }
    if !links.is_empty() {
        height += 8.0 + links.iter().map(|(g, _)| g.size().y + 3.0).sum::<f32>();
    }
    height += CARD_PAD;
    let pill = news.pill_at(level);
    let mut rect = Rect::from_min_size(pill.min, vec2(width, height));
    if rect.expand(DIAMOND + 2.0).contains(news.anchor) {
        rect = rect.translate(vec2(0.0, pill.bottom() - rect.bottom()));
    }
    let left = rect
        .left()
        .min(plot.right() - 4.0 - width)
        .max(plot.left() + 4.0);
    let top = rect
        .top()
        .min(plot.bottom() - height - 2.0)
        .max(plot.top() + 2.0);
    CardLayout {
        rect: Rect::from_min_size(Pos2::new(left, top), vec2(width, height)),
        title,
        meta,
        body,
        links,
        badges_w,
    }
}

/// Paints an open card, records where its parts are for the next click and returns its rectangle.
pub(super) fn paint_card(
    painter: &Painter,
    id: u64,
    news: &NewsDraw,
    card: CardLayout,
    hits: &mut NewsHits,
) -> Rect {
    let tone = tone_color(news.tone);
    let CardLayout {
        rect,
        title,
        meta,
        body,
        links,
        badges_w,
    } = card;
    let width = rect.width();
    // The one floating thing of the note, so the only place it has a shadow.
    painter.add(
        egui::Shadow {
            offset: [0, 6],
            blur: 18,
            spread: 0,
            color: Color32::from_black_alpha(90),
        }
        .as_shape(rect, CornerRadius::same(CARD_CORNER)),
    );
    painter.rect_filled(rect, CornerRadius::same(CARD_CORNER), theme::surface());
    painter.rect_stroke(
        rect,
        CornerRadius::same(CARD_CORNER),
        Stroke::new(1.0, theme::border()),
        StrokeKind::Inside,
    );
    painter.rect_filled(
        Rect::from_min_size(rect.min, vec2(width, 3.0)),
        CornerRadius {
            nw: CARD_CORNER,
            ne: CARD_CORNER,
            sw: 0,
            se: 0,
        },
        tone,
    );
    let mut y = rect.top() + 3.0 + CARD_PAD;
    let x = rect.left() + CARD_PAD;
    let title_h = title.size().y;
    painter.galley(Pos2::new(x, y), title, theme::text_primary());
    // The close button.
    let close = Rect::from_center_size(
        Pos2::new(rect.right() - CARD_PAD - 6.0, y + 7.0),
        vec2(18.0, 18.0),
    );
    let mark = Stroke::new(1.3, theme::text_secondary());
    let c = close.center();
    painter.line_segment([c + vec2(-4.0, -4.0), c + vec2(4.0, 4.0)], mark);
    painter.line_segment([c + vec2(-4.0, 4.0), c + vec2(4.0, -4.0)], mark);
    hits.closes.push((id, close));
    // The header (title and byline): a click on it folds the card back into its pill.
    hits.heads.push((
        id,
        Rect::from_min_max(rect.min, Pos2::new(rect.right(), y + title_h + 6.0 + 16.0)),
    ));
    y += title_h + 6.0;
    for (index, badge) in news.badges.iter().enumerate().rev() {
        let center = Pos2::new(x + BADGE_R + BADGE_STEP * index as f32, y + 8.0);
        paint_badge(painter, center, badge, theme::surface());
    }
    painter.galley(
        Pos2::new(x + badges_w, y + 2.0),
        meta,
        theme::text_secondary(),
    );
    y += 16.0;
    if let Some(body) = body {
        y += 8.0;
        let body_h = body.size().y;
        painter.galley(Pos2::new(x, y), body, theme::text_primary());
        y += body_h;
    }
    if !links.is_empty() {
        y += 8.0;
        for (galley, url) in links {
            let size = galley.size();
            let link = Rect::from_min_size(Pos2::new(x, y), vec2(size.x.max(20.0), size.y + 2.0));
            painter.galley(Pos2::new(x, y), galley, theme::text_secondary());
            hits.links.push((link, url));
            y += size.y + 3.0;
        }
    }
    hits.cards.push((id, rect));
    rect
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_that_overlap_take_other_levels_and_clear_ones_share_a_level() {
        // Two overlapping, one far away, one that fits after the first on level 0.
        let spans = [(0.0, 100.0), (50.0, 150.0), (400.0, 500.0), (110.0, 200.0)];
        let levels = stack_levels(&spans);
        assert_eq!(levels, [0, 1, 0, 0]);
        assert_eq!(stack_levels(&[]), Vec::<usize>::new());
        // A third pill over both takes a third level; order of input does not matter.
        let three = stack_levels(&[(60.0, 160.0), (0.0, 100.0), (30.0, 130.0)]);
        assert_eq!(three, [2, 0, 1]);
    }

    #[test]
    fn a_pill_is_moved_away_from_its_anchor_by_its_level() {
        let draw = |below| NewsDraw {
            pill: Rect::from_min_size(Pos2::new(0.0, 100.0), vec2(100.0, PILL_H)),
            below,
            tone: Tone::Neutral,
            label: String::new(),
            label_at: Pos2::ZERO,
            badges: Vec::new(),
            placed: false,
            anchor: Pos2::new(50.0, 140.0),
            note: NewsNote::default(),
            time_ms: 0,
        };
        assert_eq!(draw(false).shift(0), 0.0);
        assert!(draw(false).shift(2) < 0.0);
        assert!(draw(true).shift(2) > 0.0);
        assert_eq!(draw(false).shift(1), -(PILL_H + STACK_GAP));
        let mut put = draw(false);
        put.placed = true;
        assert_eq!(put.shift(3), 0.0);
    }

    #[test]
    fn the_leader_leaves_the_nearest_point_of_the_edge() {
        let rect = Rect::from_min_size(Pos2::new(0.0, 0.0), vec2(100.0, 22.0));
        // Straight below and above: the edge point right under or over the diamond.
        assert_eq!(
            leader_end(rect, 0.0, Pos2::new(50.0, 100.0)),
            Some(Pos2::new(50.0, 22.0))
        );
        assert_eq!(
            leader_end(rect, 0.0, Pos2::new(30.0, -50.0)),
            Some(Pos2::new(30.0, 0.0))
        );
        // Beside it: the middle of that side.
        assert_eq!(
            leader_end(rect, 0.0, Pos2::new(-40.0, 11.0)),
            Some(Pos2::new(0.0, 11.0))
        );
        // Diagonal on a rounded pill: on the arc, never farther than the diamond.
        let end = leader_end(rect, 11.0, Pos2::new(-60.0, 80.0)).unwrap();
        assert!(end.x >= 0.0 && end.y <= 22.0);
        assert!((end - Pos2::new(11.0, 11.0)).length() - 11.0 < 0.01);
        // Longer when the pill is dragged away, and none when the diamond is under it.
        let far = leader_end(
            rect.translate(vec2(0.0, 200.0)),
            0.0,
            Pos2::new(50.0, 100.0),
        )
        .unwrap();
        assert_eq!(far, Pos2::new(50.0, 200.0));
        assert_eq!(leader_end(rect, 0.0, Pos2::new(50.0, 10.0)), None);
    }
}
