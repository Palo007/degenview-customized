//! Comparison overlays on a chart card: resolving them against the bars in view, drawing them,
//! tagging their last values and answering the crosshair.
//!
//! The card is handed each overlay's configuration and candles (`set_overlays`, from the
//! workspace's hub) and never fetches. Everything here reads only the bars in view, so the work
//! follows the screen, not the history the chart holds, and one `OverlayFrame` per view feeds the
//! price range, the lines, the tags and the readout, so they cannot disagree.
//!
//! The chart's bars are the time axis: an overlay has a value on a bar or it has none (see
//! `model::overlay::align`), and a bar without one breaks the line. Replay needs nothing of its
//! own: the bars the card is given are already cut at the replay cursor, and an overlay candle
//! can only land on one of them.

use super::{ChartCard, View};
use crate::lock::lock;
use crate::model::chart;
use crate::model::chart::kind::{ChartType, PriceSource};
use crate::model::chart::price_scale::PriceScaleMode;
use crate::model::editor_theme::Rgba;
use crate::model::overlay::align::{Aligned, Ohlc, align, align_ohlc};
use crate::model::overlay::feed::{OverlayFeed, OverlayStatus};
use crate::model::overlay::scale::{Mapping, OwnFit, legend_value, mappings};
use crate::model::overlay::{
    AxisSide, ChartOverlay, OverlayId, OverlayList, OverlayScale, OverlayStyle, PANE_GROUP,
};
use crate::model::{DataSource, Kline, PriceFormat, Timeframe};
use crate::ui::chart::canvas::{self, CanvasStyle};
use crate::ui::{
    chart::{price_text, series},
    theme,
};
use eframe::egui::{
    Align2, Color32, Painter, Pos2, Rect, Shape, Stroke,
    epaint::{Mesh, WHITE_UV},
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// What the card holds of its overlays.
#[derive(Default)]
pub(super) struct OverlayState {
    config: OverlayList,
    /// One per overlay, in the same order.
    feeds: Vec<OverlayFeed>,
    /// What the feeds were last built for: the hub's version and the chart's market.
    stamp: Option<(u64, DataSource, String)>,
    /// Each overlay's values on the bars of the last view, so the several views of a frame (and
    /// an idle chart's every frame) align once.
    memo: Mutex<HashMap<OverlayId, Memo>>,
    /// The range of each own scale the user zoomed by its axis, by group: autoscale is off for
    /// those, and the range stays as the bars in view change. View state, not saved.
    own_ranges: HashMap<OverlayId, OwnFit>,
}

struct Memo {
    key: MemoKey,
    values: Arc<Aligned>,
    /// The whole candles, for the Candles style.
    ohlc: Option<Arc<Vec<Option<Ohlc>>>>,
}

#[derive(PartialEq)]
struct MemoKey {
    revision: u64,
    start: usize,
    end: usize,
    len: usize,
    first: i64,
    last: i64,
    source: PriceSource,
    bar_ms: i64,
    candles: bool,
}

/// Why an overlay is or is not on the chart right now.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum LineState {
    Drawn,
    Hidden,
    /// No candles yet.
    Waiting,
    /// Candles, but none on the bars in view.
    NoOverlap,
    /// Rebasing needs a reference price the chart does not have.
    NoBaseline,
    /// The overlay cannot be drawn on this chart, and why.
    Blocked(Arc<str>),
    /// Price-based chart types have no shared time axis.
    Unsupported,
}

pub(super) struct OverlayLine<'a> {
    pub overlay: &'a ChartOverlay,
    /// The overlay's value on each bar in view (`None` where it has no candle).
    pub values: Arc<Aligned>,
    /// The overlay's open, high, low and close on each bar in view (Candles style only).
    pub ohlc: Option<Arc<Vec<Option<Ohlc>>>>,
    pub mapping: Mapping,
    pub state: LineState,
}

/// One overlay resolved for a frame: its config, feed, aligned values and, for candles, aligned OHLC.
type Resolved<'a> = (
    &'a ChartOverlay,
    &'a OverlayFeed,
    Arc<Aligned>,
    Option<Arc<Vec<Option<Ohlc>>>>,
);

impl OverlayLine<'_> {
    fn drawn(&self) -> bool {
        self.state == LineState::Drawn
    }

    /// Drawn on the chart's plot (not in the compare pane).
    fn drawn_main(&self) -> bool {
        self.drawn() && !self.overlay.in_pane()
    }

    /// Drawn in the compare pane.
    fn drawn_pane(&self) -> bool {
        self.drawn() && self.overlay.in_pane()
    }

    /// Where `value` is drawn in the compare pane, whose plot is `span`.
    fn y_pane(&self, value: f64, span: Span) -> Option<f32> {
        let Mapping::Own(fit) = self.mapping else {
            return None;
        };
        let y = span.top + span.height * (1.0 - fit.fraction(value) as f32);
        y.is_finite().then_some(y)
    }

    /// Whether the market is meant to be on this chart, drawn or not for now (loading, nothing in
    /// view): hidden, blocked and unsupported ones are not.
    fn listed(&self) -> bool {
        !matches!(
            self.state,
            LineState::Hidden | LineState::Blocked(_) | LineState::Unsupported
        )
    }

    pub(super) fn color(&self) -> Color32 {
        color32(self.overlay.color)
    }

    /// The newest value in view, and its index among the bars in view.
    fn last(&self) -> Option<(usize, f64)> {
        self.values
            .iter()
            .enumerate()
            .rev()
            .find_map(|(index, value)| value.map(|value| (index, value)))
    }

    /// Where `value` is drawn: its height on the chart.
    fn y(&self, value: f64, scale: &super::PriceScale) -> Option<f32> {
        let y = match self.mapping {
            Mapping::Main { .. } => scale.y(self.mapping.rebased(value)?),
            Mapping::Own(_) if self.overlay.in_pane() => return None,
            Mapping::Own(fit) => scale.top + scale.height * (1.0 - fit.fraction(value) as f32),
            Mapping::Unmapped => return None,
        };
        y.is_finite().then_some(y)
    }

    /// The value as the legend, the tag and the crosshair read it: the overlay's own change in
    /// the relative scale modes (a rebased line has no price of its own there), else its price.
    pub(super) fn text(&self, value: f64, mode: PriceScaleMode, format: PriceFormat) -> String {
        match (self.mapping, mode) {
            (
                Mapping::Main { baseline, .. },
                PriceScaleMode::Percent | PriceScaleMode::IndexedTo100,
            ) => chart::price_scale::format_relative(
                mode,
                legend_value(mode, Some(baseline), value),
                None,
            ),
            _ => format.format(value),
        }
    }
}

pub(super) struct OverlayFrame<'a> {
    pub lines: Vec<OverlayLine<'a>>,
}

impl OverlayFrame<'_> {
    /// The prices the main axis has to reach for the main-scale lines to be seen.
    pub(super) fn extent(&self) -> Option<(f64, f64)> {
        let mut range: Option<(f64, f64)> = None;
        for line in self.lines.iter().filter(|line| line.drawn_main()) {
            if !matches!(line.mapping, Mapping::Main { .. }) {
                continue;
            }
            // A candle reaches its high and its low, a line only its value.
            let reach: Vec<f64> = match &line.ohlc {
                Some(ohlc) => ohlc.iter().flatten().flat_map(|c| [c[1], c[2]]).collect(),
                None => line.values.iter().flatten().copied().collect(),
            };
            for price in reach.iter().filter_map(|v| line.mapping.rebased(*v)) {
                if price.is_finite() {
                    range = Some(range.map_or((price, price), |(low, high)| {
                        (low.min(price), high.max(price))
                    }));
                }
            }
        }
        range
    }
}

/// The own-scale group `overlay` is drawn on, the compare pane's included.
fn own_group(overlay: &ChartOverlay) -> Option<OverlayId> {
    match overlay.effective_scale() {
        OverlayScale::Own(group) => Some(group),
        OverlayScale::Main => None,
    }
}

fn color32(color: Rgba) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r, color.g, color.b, color.a)
}

/// Black or white text, whichever reads on `fill`.
pub(super) fn on_color(fill: Color32) -> Color32 {
    let luminance =
        0.299 * f32::from(fill.r()) + 0.587 * f32::from(fill.g()) + 0.114 * f32::from(fill.b());
    if luminance > 170.0 {
        Color32::BLACK
    } else {
        Color32::WHITE
    }
}

impl ChartCard {
    /// Whether `set_overlays` has something new: the hub changed, the overlays were edited, or the
    /// chart's own market changed (an overlay of that market can no longer be drawn).
    pub fn overlays_stale(
        &self,
        version: u64,
        source: DataSource,
        symbol: &str,
        config: &OverlayList,
    ) -> bool {
        let state = &self.overlay;
        state.config != *config
            || state
                .stamp
                .as_ref()
                .is_none_or(|(seen, s, y)| *seen != version || *s != source || y != symbol)
    }

    /// Hands the card its overlays and their candles (`feeds[n]` is `config`'s n-th overlay).
    pub fn set_overlays(
        &mut self,
        config: OverlayList,
        feeds: Vec<OverlayFeed>,
        version: u64,
        source: DataSource,
        symbol: &str,
    ) {
        debug_assert_eq!(config.len(), feeds.len());
        let state = &mut self.overlay;
        lock(&state.memo).retain(|id, _| config.get(*id).is_some());
        let groups: Vec<OverlayId> = config.iter().filter_map(own_group).collect();
        state.own_ranges.retain(|group, _| groups.contains(group));
        state.config = config;
        state.feeds = feeds;
        state.stamp = Some((version, source, symbol.to_owned()));
    }

    /// The range an own scale shows after the user zoomed it, or `None` while it autoscales.
    pub(super) fn own_range(&self, group: OverlayId) -> Option<OwnFit> {
        self.overlay.own_ranges.get(&group).copied()
    }

    /// Fixes the range of own scale `group` (autoscale off), or with `None` puts it back to
    /// autoscale.
    pub(super) fn set_own_range(&mut self, group: OverlayId, range: Option<OwnFit>) {
        match range {
            Some(range) => self.overlay.own_ranges.insert(group, range),
            None => self.overlay.own_ranges.remove(&group),
        };
    }

    /// Every own scale back to autoscale.
    pub(super) fn reset_own_ranges(&mut self) {
        self.overlay.own_ranges.clear();
    }

    /// The chart's overlays, in visual order.
    pub fn overlay_list(&self) -> &OverlayList {
        &self.overlay.config
    }

    /// The data state of one overlay.
    pub fn overlay_feed(&self, id: OverlayId) -> Option<&OverlayFeed> {
        let at = self.overlay.config.position(id)?;
        self.overlay.feeds.get(at)
    }

    /// The newest value an overlay has among all the candles it holds, for the legend: its
    /// price, and `None` until it has any.
    pub fn overlay_last_price(&self, id: OverlayId) -> Option<f64> {
        let overlay = self.overlay.config.get(id)?;
        let feed = self.overlay_feed(id)?;
        feed.candles.iter().rev().find_map(|candle| {
            let value = overlay.source.value(candle);
            (value.is_finite() && value > 0.0).then_some(value)
        })
    }

    fn bar_ms(&self) -> i64 {
        self.timeframe.unwrap_or(Timeframe::HOUR_1).nominal_ms()
    }

    /// Resolves the overlays against `bars[start..end]`. `reference` is the main series'
    /// reference price (the close of the first bar in view).
    pub(super) fn overlay_frame<'a>(
        &'a self,
        bars: &[Kline],
        start: usize,
        end: usize,
        chart_type: ChartType,
        reference: Option<f64>,
    ) -> OverlayFrame<'a> {
        let state = &self.overlay;
        if state.config.is_empty() || end <= start || end > bars.len() {
            return OverlayFrame { lines: Vec::new() };
        }
        let bar_ms = self.bar_ms();
        let supported = !chart_type.is_synthetic();
        let (first, last) = (bars[start].open_time, bars[end - 1].open_time);
        let mut memo = lock(&state.memo);
        let mut resolved: Vec<Resolved<'_>> = Vec::new();
        for (overlay, feed) in state.config.iter().zip(&state.feeds) {
            let candles = overlay.style == OverlayStyle::Candles;
            let source = if candles {
                // Rebasing starts from the first close, as the candles' own close reads.
                PriceSource::Close
            } else {
                overlay.source
            };
            let wanted = supported
                && overlay.visible
                && !matches!(feed.status, OverlayStatus::Blocked(_))
                && !feed.candles.is_empty();
            let values = if wanted {
                let key = MemoKey {
                    revision: feed.revision,
                    start,
                    end,
                    len: bars.len(),
                    first,
                    last,
                    source,
                    bar_ms,
                    candles,
                };
                match memo.get(&overlay.id) {
                    Some(held) if held.key == key => (held.values.clone(), held.ohlc.clone()),
                    _ => {
                        let values = Arc::new(align(
                            bars,
                            start..end,
                            bar_ms,
                            &feed.candles,
                            bar_ms,
                            source,
                        ));
                        let ohlc = candles.then(|| {
                            Arc::new(align_ohlc(bars, start..end, bar_ms, &feed.candles, bar_ms))
                        });
                        memo.insert(
                            overlay.id,
                            Memo {
                                key,
                                values: values.clone(),
                                ohlc: ohlc.clone(),
                            },
                        );
                        (values, ohlc)
                    }
                }
            } else {
                (Arc::new(Vec::new()), None)
            };
            resolved.push((overlay, feed, values.0, values.1));
        }
        drop(memo);
        // A candle's scale has to hold its highs and lows, not only its closes.
        let reaches: Vec<Option<Aligned>> = resolved
            .iter()
            .map(|(overlay, _, _, ohlc)| {
                let ohlc = ohlc.as_ref()?;
                matches!(overlay.effective_scale(), OverlayScale::Own(_)).then(|| {
                    ohlc.iter()
                        .flatten()
                        .flat_map(|c| [Some(c[1]), Some(c[2])])
                        .collect()
                })
            })
            .collect();
        let items: Vec<_> = resolved
            .iter()
            .zip(&reaches)
            .map(|((overlay, _, values, _), reach)| {
                (
                    overlay.effective_scale(),
                    reach.as_deref().unwrap_or(values.as_slice()),
                )
            })
            .collect();
        let maps = mappings(&items, reference);
        let lines = resolved
            .into_iter()
            .zip(maps)
            .map(|((overlay, feed, values, ohlc), mapping)| {
                // A scale the user zoomed keeps the range they left it at.
                let mapping = match (mapping, own_group(overlay)) {
                    (Mapping::Own(_), Some(group)) => state
                        .own_ranges
                        .get(&group)
                        .map_or(mapping, |range| Mapping::Own(*range)),
                    _ => mapping,
                };
                let state = if !supported {
                    LineState::Unsupported
                } else if let OverlayStatus::Blocked(reason) = &feed.status {
                    LineState::Blocked(Arc::clone(reason))
                } else if !overlay.visible {
                    LineState::Hidden
                } else if feed.candles.is_empty() {
                    LineState::Waiting
                } else if values.iter().all(Option::is_none) {
                    LineState::NoOverlap
                } else if mapping == Mapping::Unmapped {
                    LineState::NoBaseline
                } else {
                    LineState::Drawn
                };
                OverlayLine {
                    overlay,
                    values,
                    ohlc,
                    mapping,
                    state,
                }
            })
            .collect();
        OverlayFrame { lines }
    }

    /// What the axis column has to hold for the main-scale lines' last-value tags: their texts, so
    /// the axis is as wide as the widest. Every labelled line counts, in the plot or not, so the
    /// axis does not change width as one leaves it.
    pub(super) fn overlay_tag_texts(
        &self,
        bars: &[Kline],
        view: &View,
        chart_type: ChartType,
    ) -> Vec<String> {
        let frame =
            self.overlay_frame(bars, view.start, view.end, chart_type, view.scale.reference);
        let format = self.appearance.price_format();
        frame
            .lines
            .iter()
            .filter(|line| {
                line.drawn()
                    && line.overlay.show_label
                    && matches!(line.mapping, Mapping::Main { .. })
            })
            .filter_map(|line| {
                let (_, value) = line.last()?;
                Some(line.text(value, view.scale.mode, format))
            })
            .collect()
    }

    /// The width of each own-scale axis column the plot needs beside it, from the labels its ticks
    /// carry. Empty when no overlay is on a scale of its own.
    pub(super) fn own_axis_columns(
        &self,
        painter: &Painter,
        bars: &[Kline],
        view: &View,
        chart_type: ChartType,
        style: &CanvasStyle,
    ) -> Vec<(OwnAxis, f32)> {
        if !self
            .overlay
            .config
            .iter()
            .any(|o| o.visible && !o.in_pane() && matches!(o.scale, OverlayScale::Own(_)))
        {
            return Vec::new();
        }
        let frame =
            self.overlay_frame(bars, view.start, view.end, chart_type, view.scale.reference);
        let span = Span {
            top: view.scale.top,
            height: view.scale.height,
        };
        frame
            .own_axes()
            .into_iter()
            .map(|axis| {
                let width = self.label_width(painter, &fit_scale(axis.fit, span), style);
                (axis, width + 14.0)
            })
            .collect()
    }

    /// Where the own scales' axes are this frame, each with the range its lines are drawn with:
    /// the columns beside the plot, and the compare pane's axis right of the plot.
    pub(super) fn own_axis_hits(
        &self,
        layout: &super::frame::FrameLayout,
        bars: &[Kline],
        view: &View,
        chart_type: ChartType,
    ) -> Vec<super::navigation::OwnAxisHit> {
        if layout.own_columns.is_empty() && layout.overlay_pane.is_none() {
            return Vec::new();
        }
        let frame =
            self.overlay_frame(bars, view.start, view.end, chart_type, view.scale.reference);
        let fits = frame.own_axes();
        let beside = layout.own_columns.iter().filter_map(|(axis, column)| {
            let fit = fits.iter().find(|fit| fit.group == axis.group)?.fit;
            Some(super::navigation::OwnAxisHit {
                group: axis.group,
                rect: *column,
                fit,
            })
        });
        let pane = layout.overlay_pane.zip(frame.pane_fit()).map(|(pane, fit)| {
            super::navigation::OwnAxisHit {
                group: PANE_GROUP,
                rect: Rect::from_min_max(Pos2::new(layout.plot.right(), pane.top()), pane.max),
                fit,
            }
        });
        beside.chain(pane).collect()
    }

    /// The widest tick label of `scale`.
    fn label_width(
        &self,
        painter: &Painter,
        scale: &super::PriceScale,
        style: &CanvasStyle,
    ) -> f32 {
        let budget = chart::canvas::tick_budget(scale.height, style.price_tick_spacing());
        let super::AxisTicks { prices, step } = scale.axis_ticks(budget);
        let format = self.appearance.price_format();
        prices
            .iter()
            .map(|price| {
                price_text::PriceText::new(
                    painter,
                    &scale.tick_label(format, *price, step),
                    style.price_font(),
                    style.text_color,
                )
                .size()
                .x
            })
            .fold(0.0, f32::max)
    }

    /// What the axis column of the compare pane holds, as texts, so the column is wide enough.
    pub(super) fn pane_label_texts(
        &self,
        bars: &[Kline],
        view: &View,
        chart_type: ChartType,
        pane: Rect,
    ) -> Vec<String> {
        let frame =
            self.overlay_frame(bars, view.start, view.end, chart_type, view.scale.reference);
        let Some(fit) = frame.pane_fit() else {
            return Vec::new();
        };
        let format = self.appearance.price_format();
        let scale = fit_scale(fit, pane_span(pane));
        let (low, high) = fit.axis_range();
        let mut texts = vec![scale.tag_label(format, low), scale.tag_label(format, high)];
        for line in frame.lines.iter().filter(|line| line.drawn_pane()) {
            if let Some((_, value)) = line.last() {
                texts.push(format.format(value));
            }
        }
        texts
    }

    /// Whether any overlay asks for the compare pane.
    pub(super) fn wants_overlay_pane(&self) -> bool {
        self.overlay.config.iter().any(|o| o.visible && o.in_pane())
    }

    /// The overlays' lines, areas and candles on the chart's plot. Drawn under the main series,
    /// over the grid, clipped to the plot.
    pub(super) fn paint_overlay_lines(
        &self,
        painter: &Painter,
        frame: &OverlayFrame,
        view: &View,
        x_for: &dyn Fn(usize) -> f32,
    ) {
        let bottom = view.scale.top + view.scale.height;
        for line in frame.lines.iter().filter(|line| line.drawn_main()) {
            paint_series(painter, line, x_for, view.slot_width, bottom, &|value| {
                line.y(value, &view.scale)
            });
        }
    }

    /// The compare pane: the overlays placed in a pane of their own, on one scale with its own
    /// axis. `pane` is the whole strip, `plot` the chart's plot (for its left and right edges).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint_overlay_pane(
        &self,
        painter: &Painter,
        pane: Rect,
        plot: Rect,
        frame: &OverlayFrame,
        view: &View,
        style: &CanvasStyle,
        x_for: &dyn Fn(usize) -> f32,
    ) {
        if let Some(separator) = style.separator {
            canvas::horizontal(painter, (pane.left(), pane.right()), pane.top(), separator);
        }
        let Some(fit) = frame.pane_fit() else {
            return;
        };
        let span = pane_span(pane);
        let scale = fit_scale(fit, span);
        let clip = Rect::from_min_max(
            Pos2::new(plot.left(), pane.top()),
            Pos2::new(plot.right(), pane.bottom()),
        );
        let clipped = painter.with_clip_rect(clip);
        let half = style.tag_half_height();
        self.paint_axis_ticks(painter, &scale, plot, pane.right(), style, true);
        let mut tags: Vec<(f32, Color32, String)> = Vec::new();
        let mut names: Vec<(String, Color32)> = Vec::new();
        for line in frame.lines.iter().filter(|line| line.drawn_pane()) {
            paint_series(
                &clipped,
                line,
                x_for,
                view.slot_width,
                span.top + span.height,
                &|value| line.y_pane(value, span),
            );
            names.push((line.overlay.name(), line.color()));
            if line.overlay.show_label
                && let Some((_, value)) = line.last()
                && let Some(y) = line.y_pane(value, span)
                && pane.y_range().contains(y)
            {
                tags.push((
                    y,
                    line.color(),
                    self.appearance.price_format().format(value),
                ));
            }
        }
        for (y, fill, text) in spread(tags, half, pane, None) {
            let tag = Rect::from_min_max(
                Pos2::new(plot.right() + 3.0, y - half),
                Pos2::new(pane.right() - 3.0, y + half),
            );
            painter.rect_filled(tag, 3.0, fill);
            price_text::paint(
                painter,
                tag.center(),
                Align2::CENTER_CENTER,
                &text,
                style.price_font(),
                on_color(fill),
            );
        }
        let mut x = plot.left() + 8.0;
        for (name, color) in names {
            let galley = painter.layout_no_wrap(name, style.price_font(), color);
            painter.galley(Pos2::new(x, pane.top() + 5.0), galley.clone(), color);
            x += galley.size().x + 12.0;
        }
    }

    /// Ticks and their labels of an own scale: grid lines across `plot` when `grid`, labels
    /// right-aligned at `label_right`.
    fn paint_axis_ticks(
        &self,
        painter: &Painter,
        scale: &super::PriceScale,
        plot: Rect,
        label_right: f32,
        style: &CanvasStyle,
        grid: bool,
    ) {
        let budget = chart::canvas::tick_budget(scale.height, style.price_tick_spacing());
        let super::AxisTicks { prices, step } = scale.axis_ticks(budget);
        let half = style.tag_half_height();
        let (top, bottom) = (scale.top, scale.top + scale.height);
        for price in prices {
            let y = scale.y(price);
            if !y.is_finite() || y < top || y > bottom {
                continue;
            }
            if grid && let Some(line) = style.horizontal_grid {
                canvas::horizontal(painter, (plot.left(), plot.right()), y, line);
            }
            if y - half >= top - half && y + half <= bottom + half {
                price_text::paint(
                    painter,
                    Pos2::new(label_right - 7.0, y),
                    Align2::RIGHT_CENTER,
                    &scale.tick_label(self.appearance.price_format(), price, step),
                    style.price_font(),
                    style.text_color,
                );
            }
        }
    }

    /// The axis column of one own scale beside the plot: a hairline on the plot's side, ticks, and
    /// a tag in the overlay's colour at its last value.
    pub(super) fn paint_own_axis(
        &self,
        painter: &Painter,
        column: Rect,
        plot: Rect,
        view: &View,
        axis: &OwnAxis,
        style: &CanvasStyle,
    ) {
        let span = Span {
            top: view.scale.top,
            height: view.scale.height,
        };
        let scale = fit_scale(axis.fit, span);
        let edge = match axis.side {
            AxisSide::Left => column.right(),
            AxisSide::Right => column.left(),
        };
        if let Some(line) = style.separator {
            canvas::vertical(painter, edge, (plot.top(), plot.bottom()), line);
        }
        self.paint_axis_ticks(painter, &scale, plot, column.right(), style, false);
    }
}

/// A vertical extent on the card: where an own scale or the compare pane maps its values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Span {
    pub top: f32,
    pub height: f32,
}

/// The part of the compare pane values are drawn in: a little clear of its title and edges.
pub(super) fn pane_span(pane: Rect) -> Span {
    Span {
        top: pane.top() + 18.0,
        height: (pane.height() - 24.0).max(1.0),
    }
}

/// The axis map of an own fit over `span`: prices at the plot's edges include the margin, so a
/// tick lies exactly where the lines are drawn.
pub(super) fn fit_scale(fit: OwnFit, span: Span) -> super::PriceScale {
    let (low, high) = fit.axis_range();
    super::PriceScale::linear(low, high, span.top, span.height)
}

/// One own-scale axis column to draw beside the plot.
#[derive(Clone, Copy, Debug)]
pub(super) struct OwnAxis {
    pub side: AxisSide,
    pub group: OverlayId,
    pub fit: OwnFit,
}

impl OverlayFrame<'_> {
    /// One axis per own scale that is drawn on the chart's plot (a scale of the compare pane has
    /// its axis in the pane), on the side its first overlay asks for.
    pub(super) fn own_axes(&self) -> Vec<OwnAxis> {
        let mut axes: Vec<OwnAxis> = Vec::new();
        for line in self.lines.iter().filter(|line| line.drawn_main()) {
            if let (Mapping::Own(fit), OverlayScale::Own(group)) =
                (line.mapping, line.overlay.scale)
                && axes.iter().all(|axis| axis.group != group)
            {
                axes.push(OwnAxis {
                    side: line.overlay.axis_side,
                    group,
                    fit,
                });
            }
        }
        axes
    }

    /// The fit of the compare pane's one scale, if something is drawn in it.
    pub(super) fn pane_fit(&self) -> Option<OwnFit> {
        self.lines
            .iter()
            .filter(|line| line.drawn_pane())
            .find_map(|line| match line.mapping {
                Mapping::Own(fit) => Some(fit),
                _ => None,
            })
    }
}

/// Draws one overlay's series with `y` mapping a value to a height; `bottom` is where an area
/// is filled down to.
fn paint_series(
    painter: &Painter,
    line: &OverlayLine,
    x_for: &dyn Fn(usize) -> f32,
    slot_width: f32,
    bottom: f32,
    y: &dyn Fn(f64) -> Option<f32>,
) {
    let color = line.color();
    if line.overlay.style == OverlayStyle::Candles
        && let Some(ohlc) = &line.ohlc
    {
        let half = series::candle_half_width(slot_width).max(0.5);
        let down = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 110);
        for (index, candle) in ohlc.iter().enumerate() {
            let Some([open, high, low, close]) = *candle else {
                continue;
            };
            let (Some(yo), Some(yh), Some(yl), Some(yc)) = (y(open), y(high), y(low), y(close))
            else {
                continue;
            };
            let x = x_for(index);
            let stroke = Stroke::new(1.0, color);
            painter.line_segment([Pos2::new(x, yh), Pos2::new(x, yl)], stroke);
            let (top, base) = (yo.min(yc), yo.max(yc));
            let body = Rect::from_min_max(
                Pos2::new(x - half, top),
                Pos2::new(x + half, base.max(top + 1.0)),
            );
            if close >= open {
                painter.rect_filled(body, 0.0, color);
            } else {
                painter.rect_filled(body, 0.0, down);
                painter.rect_stroke(body, 0.0, stroke, eframe::egui::StrokeKind::Inside);
            }
        }
        return;
    }
    let points: Vec<Option<Pos2>> = line
        .values
        .iter()
        .enumerate()
        .map(|(index, value)| Some(Pos2::new(x_for(index), y((*value)?)?)))
        .collect();
    let stroke = Stroke::new(line.overlay.width, color);
    for run in series::runs(&points) {
        if line.overlay.style == OverlayStyle::Area && run.len() > 1 {
            painter.add(Shape::mesh(area_mesh(&run, bottom, color)));
        }
        match run.as_slice() {
            [only] => {
                painter.circle_filled(*only, line.overlay.width.max(1.0) * 1.2, stroke.color);
            }
            _ => series::stroke_line(painter, &run, stroke, line.overlay.dash),
        }
    }
}

/// The fill under a run of points: a strip of quads from the line down to `bottom`, faint at the
/// line and fainter still at the bottom.
fn area_mesh(run: &[Pos2], bottom: f32, color: Color32) -> Mesh {
    let at = |alpha: u8| Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha);
    let mut mesh = Mesh::default();
    for point in run {
        let base = mesh.vertices.len() as u32;
        mesh.vertices.push(eframe::egui::epaint::Vertex {
            pos: *point,
            uv: WHITE_UV,
            color: at(70),
        });
        mesh.vertices.push(eframe::egui::epaint::Vertex {
            pos: Pos2::new(point.x, bottom.max(point.y)),
            uv: WHITE_UV,
            color: at(8),
        });
        if base >= 2 {
            mesh.indices
                .extend([base - 2, base - 1, base, base - 1, base, base + 1]);
        }
    }
    mesh
}

impl ChartCard {
    /// The last value of each line as a tag: on the axis for a main-scale line (it reads as the
    /// axis does), in the plot's right edge for one on a scale of its own (it has no axis).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint_overlay_tags(
        &self,
        axis_painter: &Painter,
        plot_painter: &Painter,
        plot: Rect,
        rect: Rect,
        frame: &OverlayFrame,
        view: &View,
        style: &CanvasStyle,
        main_tag_y: Option<f32>,
    ) {
        let half = style.tag_half_height();
        let format = self.appearance.price_format();
        let mode = view.scale.mode;
        let mut axis: Vec<(f32, Color32, String)> = Vec::new();
        let mut inside: Vec<(f32, Color32, String)> = Vec::new();
        for line in frame
            .lines
            .iter()
            .filter(|line| line.drawn_main() && line.overlay.show_label)
        {
            let Some((_, value)) = line.last() else {
                continue;
            };
            let Some(y) = line.y(value, &view.scale) else {
                continue;
            };
            if !plot.y_range().contains(y) {
                continue;
            }
            let tag = (y, line.color(), line.text(value, mode, format));
            match line.mapping {
                Mapping::Main { .. } => axis.push(tag),
                _ => inside.push(tag),
            }
        }
        for (y, fill, text) in spread(axis, half, plot, main_tag_y) {
            let tag = Rect::from_min_max(
                Pos2::new(plot.right() + 3.0, y - half),
                Pos2::new(rect.right() - 3.0, y + half),
            );
            axis_painter.rect_filled(tag, 3.0, fill);
            price_text::paint(
                axis_painter,
                tag.center(),
                Align2::CENTER_CENTER,
                &text,
                style.price_font(),
                on_color(fill),
            );
        }
        for (y, fill, text) in spread(inside, half, plot, None) {
            let galley =
                plot_painter.layout_no_wrap(text.clone(), style.price_font(), Color32::WHITE);
            let width = galley.size().x + 10.0;
            let tag = Rect::from_min_max(
                Pos2::new(plot.right() - 4.0 - width, y - half),
                Pos2::new(plot.right() - 4.0, y + half),
            );
            plot_painter.rect_filled(tag, 3.0, fill);
            price_text::paint(
                plot_painter,
                tag.center(),
                Align2::CENTER_CENTER,
                &text,
                style.price_font(),
                on_color(fill),
            );
        }
    }

    /// A ring on each listed line at the bar under the crosshair. The card of values is the
    /// overlay card's (`overlay_card.rs`).
    pub(super) fn paint_overlay_rings(
        &self,
        painter: &Painter,
        plot: Rect,
        frame: &OverlayFrame,
        view: &View,
        index: usize,
        x: f32,
    ) {
        for line in frame.lines.iter().filter(|line| line.listed()) {
            if let Some(value) = line.values.get(index).copied().flatten()
                && let Some(y) = line.y(value, &view.scale)
                && plot.contains(Pos2::new(x, y))
            {
                painter.circle(
                    Pos2::new(x, y),
                    3.5,
                    theme::surface(),
                    Stroke::new(2.0, line.color()),
                );
            }
        }
    }
}

/// Pushes tags apart so neighbours do not stack, keeping them in the plot; top to bottom.
pub(super) fn spread<T>(
    mut tags: Vec<(f32, Color32, T)>,
    half: f32,
    plot: Rect,
    fixed: Option<f32>,
) -> Vec<(f32, Color32, T)> {
    // A tag that sits on one the chart itself draws (its last price) steps off it, to the side it
    // was already on, instead of hiding it.
    if let Some(fixed) = fixed {
        let gap = 2.0 * half + 1.0;
        for tag in &mut tags {
            if (tag.0 - fixed).abs() < gap {
                tag.0 = if tag.0 >= fixed {
                    fixed + gap
                } else {
                    fixed - gap
                };
            }
        }
    }
    tags.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut floor = f32::MIN;
    for tag in &mut tags {
        tag.0 = tag
            .0
            .max(floor)
            .clamp(plot.top() + half, plot.bottom() - half);
        floor = tag.0 + 2.0 * half + 1.0;
    }
    tags
}
