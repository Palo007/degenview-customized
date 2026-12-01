//! One frame of the plot, drawn the same way for the live chart and for a snapshot.
//!
//! [`ChartCard::frame_layout`] fixes where everything goes (panes, axis, plot) and
//! [`ChartCard::paint_frame`] paints it, bottom to top. Neither touches input or the card's own
//! state, so a snapshot runs them on a throwaway painter. What only the live chart does (the
//! drawing tools' selection toolbar, pane buttons, interactive alert tags and paper markers, the
//! navigation pill, a replay pick) comes in through [`Overlays`] at the exact points the live
//! chart draws it, so the live layering is unchanged.

use super::events::Placed as PlacedEvent;
use super::indicator_pick::{self, Target};
use super::indicator_tags;
use super::overlays::{OverlayFrame, OwnAxis};
use super::scripts::shows_values;
use super::*;
use crate::i18n::tr;
use crate::model::{BuiltIn, IndicatorKey};
use crate::model::chart::canvas::PaneHeights;
use crate::model::chart::pane::PaneKey;
use crate::model::indicators::LatestReadings;
use crate::model::overlay::{AxisSide, OverlayId};
use crate::ui::chart::indicator_action::Kind;
use crate::ui::chart::legend as legend_ui;
use crate::ui::chart::time_tag;
use crate::ui::pine::chart_render::{PlotShapes, hover_targets_in_order, target_at};

/// A script's output, how it is ordered against the chart, and the instance it belongs to.
pub(super) type Placed = (Arc<VisualOutput>, VisualOrder, u64);

/// A script with a scale of its own (its pane, or `scale.none`) may send some of its visuals to
/// the main chart (`force_overlay`): they become an output of their own on the price scale, in the
/// script's place.
pub(super) fn split_forced_overlays(placed: Vec<Placed>, line: bool) -> Vec<Placed> {
    placed
        .into_iter()
        .flat_map(|(output, order, id)| {
            if !line && !output.on_price_scale() && output.has_forced_overlay() {
                let (pane, forced) = output.split_forced_overlay();
                vec![(Arc::new(pane), order, id), (Arc::new(forced), order, id)]
            } else {
                vec![(output, order, id)]
            }
        })
        .collect()
}

/// What one frame is drawn from.
pub(super) struct FrameData<'a> {
    pub symbol: &'a str,
    pub source: DataSource,
    pub line: bool,
    pub chart_type: ChartType,
    pub scale_mode: PriceScaleMode,
    /// The market's candles (replay-cut).
    pub candles: &'a [Kline],
    /// What the chart draws: the constructed bars of a price-based type, else the candles.
    pub bars: &'a [Kline],
    pub constructed: Option<&'a ConstructedSeries>,
    pub outputs: &'a [Placed],
    pub indicators: &'a IndicatorConfig,
    /// The scripts the legend names when not the card's own: a picture's, frozen or left out.
    /// A picture has none still being set up.
    pub scripts: Option<&'a [PineInstance]>,
    /// The time the forming bar has left, resolved once for the frame (a snapshot's is the one
    /// it was taken with). `None` when there is nothing to promise.
    pub countdown: Option<Countdown>,
    /// The pre or post market price (a snapshot's is the one it was taken with).
    pub extended: Option<ExtendedQuote>,
    /// How late the market is published, for the "D" beside its price.
    pub delay: Option<std::time::Duration>,
}

impl FrameData<'_> {
    pub(super) fn synthetic(&self) -> Option<&[SyntheticBar]> {
        self.constructed.map(|built| built.series.bars.as_slice())
    }

    /// The open time of bar `index`: a synthetic bar's own, else the candle's.
    pub(super) fn bar_open_time(&self, index: usize) -> i64 {
        self.synthetic()
            .and_then(|all| all.get(index))
            .map_or(self.bars[index].open_time, |bar| bar.open_time)
    }
}

/// Where a frame's parts go.
pub(super) struct FrameLayout<'a> {
    /// What the chart draws, all of it: a script pane's scale reads the bars in view.
    pub bars: &'a [Kline],
    pub style: CanvasStyle,
    /// The whole card.
    pub full_rect: Rect,
    /// The card above its script panes.
    pub rect: Rect,
    pub plot: Rect,
    /// What the header covers of the plot's top (see `ChartCard::set_top_inset`).
    pub top_inset: f32,
    pub heights: PaneHeights,
    pub pane_specs: Vec<PaneSpec>,
    pub pane_rects: Vec<Rect>,
    pub pane_outputs: Vec<(u64, &'a Arc<VisualOutput>)>,
    pub overlay_outputs: Vec<(&'a Arc<VisualOutput>, VisualOrder, u64)>,
    pub bar_color_outputs: Vec<&'a Arc<VisualOutput>>,
    /// The pane that fills the chart, if it still exists.
    pub maximized: Option<PaneKey>,
    /// Whether the price chart has room to be drawn; if not only its time axis stays.
    pub main_visible: bool,
    /// How many of `pane_specs` and `pane_rects` (the first ones) are market panes; the rest
    /// are script panes, in the order of `pane_outputs`.
    pub script_start: usize,
    /// The axis columns of the compared markets on a scale of their own, beside the plot.
    pub own_columns: Vec<(OwnAxis, Rect)>,
    /// The newest readings of the built-in indicators drawn on this chart, when their tags are
    /// on; empty otherwise.
    pub builtin_readings: LatestReadings,
}

/// What only some frames show.
pub(super) struct Decor<'a> {
    pub chart_id: u64,
    /// The watermark names the replay.
    pub replay_active: bool,
    pub time_lock: bool,
    /// The chart is on screen and live: a snapshot has no countdown to a close.
    pub live: bool,
    pub crosshair: Option<&'a CrosshairInfo>,
}

/// One script pane, as its overlay hook sees it.
pub(super) struct PaneSlot<'a> {
    pub index: usize,
    pub count: usize,
    pub id: PaneKey,
    pub rect: Rect,
    pub collapsed: bool,
    pub maximized: bool,
    /// A compared market's name, which it carries as a title; a script pane's legend row names it.
    pub name: &'a str,
    /// The corner the pane's legend row takes, which the pane's buttons keep clear of.
    pub legend: Rect,
    /// Where the script's tables stand in the pane.
    pub tables: &'a [Rect],
}

/// The title a market pane carries when its buttons are wanted: the buttons' own cue. A strip with
/// no room for the pane's chart always carries it, having nothing else to say what it is. A
/// snapshot shows it as the idle chart does.
pub(super) fn paint_pane_title(
    painter: &egui::Painter,
    layout: &FrameLayout,
    slot: &PaneSlot,
    hovered: bool,
) {
    if slot.name.is_empty() {
        return;
    }
    let wanted = layout.style.pane_buttons.wanted(hovered)
        || !super::scripts::shows_values(slot.rect)
        || slot.maximized;
    if wanted && crate::ui::chart::buttons::pane_fits(slot.rect, layout.plot.right()) {
        let (title, place) = pane_title(painter, layout, slot);
        painter.galley(place.min, title, layout.style.text_color);
    }
}

/// A market pane's title as it is set, and where it stands. Known whether or not it is painted:
/// the pane's buttons keep clear of it, and must not move as it comes and goes.
pub(super) fn pane_title(
    painter: &egui::Painter,
    layout: &FrameLayout,
    slot: &PaneSlot,
) -> (std::sync::Arc<egui::Galley>, Rect) {
    let title = painter.layout_no_wrap(
        super::truncated(slot.name, 36),
        egui::FontId::proportional(11.0),
        layout.style.text_color,
    );
    let place = Rect::from_min_size(slot.rect.min + egui::vec2(8.0, 6.0), title.size());
    (title, place)
}

/// What the live chart adds to a frame, in the places it adds it.
pub(super) trait Overlays {
    /// After the drawings: the selection toolbar and the drawing menu.
    fn after_drawings(
        &mut self,
        _layer: &mut DrawingLayer,
        _surfaces: &Surfaces,
        _drawing: &mut DrawingFrame,
        _layout: &FrameLayout,
    ) {
    }

    /// After the script tables: a replay pick and the replay badge.
    fn after_tables(
        &mut self,
        _main_painter: &egui::Painter,
        _data: &FrameData,
        _layout: &FrameLayout,
        _view: &View,
    ) {
    }

    /// The indicator legend, over the plot and the panes. A picture has it at rest.
    fn legend(&mut self, painter: &egui::Painter, plan: &legend_ui::Plan, look: legend_ui::Look) {
        legend_ui::paint(painter, plan, look);
    }

    /// For each script pane, once its contents and axis edge are painted.
    fn pane(&mut self, _painter: &egui::Painter, _layout: &FrameLayout, _slot: &PaneSlot) {}

    /// Where the pointer is, when script tooltips should be looked for under it; a snapshot has
    /// no pointer, so it measures nothing.
    fn pointer(&self) -> Option<Pos2> {
        None
    }

    /// The tooltip a script gave the label or table cell under the pointer.
    fn pine_tooltip(&mut self, _target: &HoverTarget) {}

    /// Whether the pointer may pick an indicator's plot this frame: not under a drawing tool, a
    /// pick of a range, a held press or the eraser. Snapshots never do.
    fn indicator_picking(&self, _drawing: &DrawingFrame, _layout: &FrameLayout) -> bool {
        false
    }

    /// The indicator selected on the plot, drawn with its handles.
    fn indicator_selected(&self) -> Option<Kind> {
        None
    }

    /// The indicator the pointer is on, once the frame knows (for the click that follows).
    fn indicator_hit(&mut self, _hit: Option<Kind>) {}

    /// Last, over the whole plot: alert lines, trading markers, the navigation pill. `tables` are
    /// where the scripts' tables stand on the plot.
    fn finish(
        &mut self,
        _data: &FrameData,
        _layout: &FrameLayout,
        _view: &View,
        _overlays: &OverlayFrame,
        _events: &[PlacedEvent],
        _tables: &[Rect],
    ) {
    }
}

impl ChartCard {
    /// Splits `rect` into the price chart, the script panes under it and the axes.
    pub(super) fn frame_layout<'a>(
        &self,
        data: &FrameData<'a>,
        framing: Framing,
        rect: Rect,
        top_inset: f32,
        painter: &egui::Painter,
        style: &CanvasStyle,
    ) -> FrameLayout<'a> {
        let (line, bars, candles, scale_mode, chart_type) = (
            data.line,
            data.bars,
            data.candles,
            data.scale_mode,
            data.chart_type,
        );
        let full_rect = rect;
        let pane_outputs: Vec<(u64, &Arc<VisualOutput>)> = data
            .outputs
            .iter()
            .filter(|(output, _, _)| !output.overlay && !line)
            .map(|(output, _, id)| (*id, output))
            .collect();
        let overlay_outputs: Vec<(&Arc<VisualOutput>, VisualOrder, u64)> = data
            .outputs
            .iter()
            .filter(|(output, _, _)| output.overlay || line)
            .map(|(output, order, id)| (output, *order, *id))
            .collect();
        // `barcolor()` colours the main chart's bars from wherever the script runs, in its own
        // pane too; the first script (in the order they were applied) that colours a bar wins.
        let bar_color_outputs: Vec<&Arc<VisualOutput>> = if line {
            Vec::new()
        } else {
            data.outputs.iter().map(|(output, _, _)| output).collect()
        };
        // A compared market that asked for a pane of its own has one, above the script panes.
        let market_ids = self.market_panes(chart_type);
        let market_specs = market_ids
            .iter()
            .filter_map(|id| self.overlay.config.get(*id))
            .map(|overlay| {
                let mut pane = self.market_layout(overlay);
                if self.maximized_main {
                    pane.collapsed = true;
                }
                PaneSpec::of(PaneKey::Market(overlay.id), pane)
            });
        let script_start = market_ids.len();
        let pane_specs: Vec<PaneSpec> = market_specs
            .chain(pane_outputs.iter().map(|(id, _)| {
                let mut pane = self
                    .instances
                    .iter()
                    .find(|instance| instance.id == *id)
                    .map_or_else(Default::default, |instance| instance.pane);
                // The price chart maximized folds every pane to its strip, whatever it was set to.
                if self.maximized_main {
                    pane.collapsed = true;
                }
                PaneSpec::of(PaneKey::Script(*id), pane)
            }))
            .collect();
        let maximized = self
            .maximized_pane
            .filter(|key| pane_specs.iter().any(|pane| pane.id == *key));
        let time_axis_height = style.time_axis_height();
        // What stays above a maximized pane: the header, drawn over the card's top, and the time
        // axis under it.
        let heights = chart::canvas::split_panes(
            rect.height(),
            &pane_specs,
            maximized,
            top_inset + time_axis_height,
        );
        let pane_total: f32 = heights.panes.iter().sum();
        let pane_area_top = rect.max.y - pane_total;
        let rect = Rect::from_min_max(rect.min, Pos2::new(rect.max.x, pane_area_top));
        // A compared market on a scale of its own has an axis column of its own, taken from the
        // card's width on the side it chose, so the plot and the panes keep clear of it.
        // The bars the plot shows depend on its width, which the columns take from: a second
        // pass measures them over the plot the first pass left (two cheap passes, no more).
        let mut columns: Vec<(OwnAxis, f32)> = Vec::new();
        for _ in 0..2 {
            let taken = |side| -> f32 {
                columns
                    .iter()
                    .filter(|(axis, _)| axis.side == side)
                    .map(|(_, width)| *width)
                    .sum()
            };
            let provisional = Rect::from_min_max(
                Pos2::new(rect.min.x + taken(AxisSide::Left), rect.min.y),
                Pos2::new(
                    rect.max.x - taken(AxisSide::Right),
                    (rect.max.y - style.time_axis_height()).max(rect.min.y),
                ),
            );
            columns = self
                .view(
                    framing,
                    bars,
                    (provisional, top_inset),
                    scale_mode,
                    chart_type,
                )
                .map(|view| self.own_axis_columns(painter, bars, &view, chart_type, style))
                .unwrap_or_default();
            if columns.is_empty() {
                break;
            }
        }
        let side_width = |side| -> f32 {
            columns
                .iter()
                .filter(|(axis, _)| axis.side == side)
                .map(|(_, width)| *width)
                .sum()
        };
        let (left_width, right_width) = (side_width(AxisSide::Left), side_width(AxisSide::Right));
        let (outer_left, outer_right) = (rect.min.x, rect.max.x);
        let rect = Rect::from_min_max(
            Pos2::new(rect.min.x + left_width, rect.min.y),
            Pos2::new(rect.max.x - right_width, rect.max.y),
        );
        let mut pane_top = pane_area_top;
        let pane_rects: Vec<Rect> = heights
            .panes
            .iter()
            .map(|height| {
                let pane = Rect::from_min_max(
                    Pos2::new(rect.min.x, pane_top),
                    Pos2::new(rect.max.x, pane_top + height),
                );
                pane_top += height;
                pane
            })
            .collect();
        // The built-in indicators' newest values, for the axis width and the tags: one pass over the
        // bars a frame, and none when no tag is shown.
        let builtin_readings = if style.indicator_value_labels || style.indicator_name_labels {
            IndicatorSeries::latest(bars, &data.indicators.drawn_on(self.timeframe))
        } else {
            LatestReadings::default()
        };
        let plot_bottom = (rect.max.y - time_axis_height).max(rect.min.y);
        // Under a maximized pane the price chart has no height: what is above its time axis is
        // the header's, and takes none of the price chart's input.
        let plot_top = if heights.main_collapsed {
            plot_bottom
        } else {
            rect.min.y
        };
        // The axis is as wide as the widest label it holds. The scale does not depend on the
        // plot's width, so a plot of the final height and any width gives the labels' range.
        let axis_width = {
            let provisional = Rect::from_min_max(
                Pos2::new(rect.min.x, plot_top),
                Pos2::new(rect.max.x, plot_bottom),
            );
            let font = style.price_font();
            // By the shape of the label, not its digits, so a price that ticks does not move
            // the plot.
            let measure_as = |text: &str, bold: bool| {
                let text = price_text::widest_digits(painter, text, &font);
                price_text::PriceText::weighted(
                    painter,
                    &text,
                    font.clone(),
                    style.text_color,
                    bold,
                )
                .size()
                .x
            };
            let measure = |text: &str| measure_as(text, false);
            let mut widest = 0.0f32;
            // The countdown's width comes from what the chart could show, not from what it shows
            // now, so the axis keeps its width as the digits change and as the countdown comes
            // and goes with the connection.
            if let Some(timeframe) = self
                .timeframe
                .filter(|_| style.bar_countdown && countdown::eligible(chart_type, data.source, data.symbol))
            {
                for text in countdown::widest_texts(timeframe) {
                    widest = widest.max(
                        price_text::PriceText::new(
                            painter,
                            &text,
                            style.price_font(),
                            style.text_color,
                        )
                        .size()
                        .x,
                    );
                }
            }
            if let Some(view) = self.view(
                framing,
                bars,
                (provisional, top_inset),
                scale_mode,
                chart_type,
            ) {
                let scale = &view.scale;
                let AxisTicks { prices, bold, step } = scale.axis_ticks(style.price_label_gap());
                let format = self.price_format();
                for (price, bold) in prices.iter().zip(&bold) {
                    widest = widest.max(measure_as(&scale.tick_label(format, *price, step), *bold));
                }
                // The tags: the range's ends bound the crosshair's price, and the last closes
                // sit in the range or off it, but are written in full wherever they are.
                let tagged = [scale.minimum, scale.maximum]
                    .into_iter()
                    .chain(bars.last().map(|bar| bar.close))
                    .chain(candles.last().map(|bar| bar.close));
                for price in tagged {
                    widest = widest.max(measure(&scale.tag_label(format, price)));
                }
                // And the last values of the lines compared on this scale, which read as a price
                // of their own (Regular, Logarithmic) or as their own change (Percent, Indexed).
                for text in self.overlay_tag_texts(bars, &view, chart_type) {
                    widest = widest.max(measure(&text));
                }
                let market_rects: Vec<(OverlayId, Rect)> = pane_specs
                    .iter()
                    .zip(&pane_rects)
                    .filter_map(|(spec, rect)| match spec.id {
                        PaneKey::Market(id) if !spec.collapsed => Some((id, *rect)),
                        _ => None,
                    })
                    .collect();
                for text in self.pane_label_texts(bars, &view, chart_type, &market_rects) {
                    widest = widest.max(measure(&text));
                }
                if style.indicator_value_labels {
                    for (output, _, id) in &overlay_outputs {
                        for tag in indicator_tags::plot_tags(output, self.indicator_name(*id)) {
                            widest = widest.max(measure(&scale.tag_label(format, tag.value)));
                        }
                    }
                    for (id, pine) in &pane_outputs {
                        for tag in indicator_tags::plot_tags(pine, self.indicator_name(*id)) {
                            widest = widest.max(measure(&super::scripts::pane_format(pine).text(Some(tag.value))));
                        }
                    }
                    let (prices, rsi) = indicator_tags::builtin_tags(&builtin_readings);
                    for tag in &prices {
                        widest = widest.max(measure(&scale.tag_label(format, tag.value)));
                    }
                    if let Some(rsi) = rsi {
                        widest = widest.max(measure(&indicator_tags::rsi_text(rsi.value)));
                    }
                }
                for (pane_rect, (id, pine)) in pane_rects[script_start..].iter().zip(&pane_outputs)
                {
                    let height = (pane_rect.height() - 16.0).max(0.0);
                    let pane_view = self.pane_view(*id, bars.len() - view.end);
                    for (_, label, bold) in pane_labels(
                        pine,
                        view.visible,
                        &bars[view.start..view.end],
                        height,
                        view.slot_width,
                        style,
                        pane_view,
                    ) {
                        widest = widest.max(measure_as(&label, bold));
                    }
                    // The crosshair's tag has more places than a tick, and is longest at an end of
                    // the range. Only widths matter, so the provisional plot serves.
                    if let Some(scale) = readable_pane_scale(
                        pine,
                        view.visible,
                        &bars[view.start..view.end],
                        provisional,
                        *pane_rect,
                        view.slot_width,
                    ) {
                        for value in [scale.minimum, scale.maximum] {
                            widest = widest.max(measure(&pane_tag_label(pine, &scale, value)));
                        }
                    }
                }
            }
            chart::canvas::axis_width(
                widest,
                style.min_axis_width(PRICE_AXIS_WIDTH),
                148.0 * (style.price_size / 10.0).max(1.0),
            )
        };
        let plot = Rect::from_min_max(
            Pos2::new(rect.min.x, plot_top),
            Pos2::new(rect.max.x - axis_width, plot_bottom),
        );
        // A pane maximized over the chart, a card too short to plot in, or one narrower than
        // its price axis (the plot is then inside out, and clamping into it panics) leaves the
        // price chart nothing to draw or to take input: only its time axis (under the header,
        // for a maximized pane) stays.
        let main_visible = plot.height() >= MIN_PLOT_HEIGHT && plot.width() > 0.0;
        let (mut left_edge, mut right_edge) = (outer_left + left_width, outer_right - right_width);
        let own_columns: Vec<(OwnAxis, Rect)> = columns
            .into_iter()
            .map(|(axis, width)| {
                let (x0, x1) = match axis.side {
                    AxisSide::Left => {
                        left_edge -= width;
                        (left_edge, left_edge + width)
                    }
                    AxisSide::Right => {
                        right_edge += width;
                        (right_edge - width, right_edge)
                    }
                };
                (
                    axis,
                    Rect::from_min_max(Pos2::new(x0, plot.min.y), Pos2::new(x1, plot.max.y)),
                )
            })
            .collect();
        FrameLayout {
            bars,
            style: *style,
            full_rect,
            rect,
            plot,
            top_inset,
            heights,
            pane_specs,
            pane_rects,
            pane_outputs,
            overlay_outputs,
            bar_color_outputs,
            maximized,
            main_visible,
            script_start,
            own_columns,
            builtin_readings,
        }
    }

    /// The name an indicator's tags carry: its script's name; none for a preview.
    pub(super) fn indicator_name(&self, id: u64) -> &str {
        self.instances
            .iter()
            .find(|instance| instance.id == id)
            .map_or("", |instance| instance.name.as_str())
    }

    /// The overlay indicators' tags, on the price axis.
    fn paint_indicator_tags(
        &self,
        painter: &egui::Painter,
        layout: &FrameLayout,
        view: &View,
        style: &CanvasStyle,
    ) {
        let (plot, scale) = (layout.plot, &view.scale);
        let format = self.price_format();
        let (builtin, rsi) = indicator_tags::builtin_tags(&layout.builtin_readings);
        // The RSI tag first, so a price tag that lands on it covers it.
        if let Some(rsi) = rsi {
            let tags = indicator_tags::placed(
                &[rsi],
                plot,
                &|reading| indicator_tags::rsi_y(plot, reading),
                &indicator_tags::rsi_text,
            );
            indicator_tags::paint(painter, plot, layout.rect.right(), style, tags);
        }
        let tags: Vec<_> = layout
            .overlay_outputs
            .iter()
            .flat_map(|(output, _, id)| indicator_tags::plot_tags(output, self.indicator_name(*id)))
            .chain(builtin)
            .collect();
        let tags = indicator_tags::placed(&tags, plot, &|value| scale.y(value), &|value| {
            scale.tag_label(format, value)
        });
        indicator_tags::paint(painter, plot, layout.rect.right(), style, tags);
    }

    /// Paints the frame: grid, series, indicators, scripts, drawings, axes and panes.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint_frame(
        &self,
        painter: &egui::Painter,
        data: &FrameData,
        layout: &FrameLayout,
        view: &View,
        layer: &mut DrawingLayer,
        drawing: &mut DrawingFrame,
        decor: &Decor,
        overlays: &mut dyn Overlays,
        pane_data: &[surfaces::PaneSurfaceData],
    ) {
        let (line, bars, candles, chart_type) =
            (data.line, data.bars, data.candles, data.chart_type);
        let (style, plot, rect, full_rect) =
            (&layout.style, layout.plot, layout.rect, layout.full_rect);
        let main_visible = layout.main_visible;
        let colors = self.bar_colors(chart_type);
        let main_painter = if main_visible {
            painter.clone()
        } else {
            painter.with_clip_rect(Rect::NOTHING)
        };
        let synthetic_bars = data.synthetic();
        let previous_close = view.start.checked_sub(1).map(|index| bars[index].close);
        let shown = &bars[view.start..view.end];
        let shown_synthetic = synthetic_bars.map(|all| &all[view.start..view.end]);
        let (scale, slot_width) = (&view.scale, view.slot_width);
        let slots = view.slots(plot);
        // Both count from the first bar shown.
        let at = |index: i64| view.start as f64 + index as f64;
        let x_for = |index: usize| slots.centre(at(index as i64));
        let x_for_index = |index: i64| slots.centre(at(index));
        let width_for = |index: usize| slots.width_of(at(index as i64));
        let width_for_index = |index: i64| slots.width_of(at(index));
        // Bars lying after the last one shown: the scripts' series are indexed from the end.
        let tail = bars.len() - view.end;
        // An overlay on `scale.none` maps its values on a hidden scale of its own; every other
        // overlay reads the price scale.
        let own_scales: Vec<Option<PriceScale>> = layout
            .overlay_outputs
            .iter()
            .map(|(pine, _, _)| {
                pine.scale_none.then(|| {
                    own_scale(
                        pine,
                        view.visible,
                        self.appearance.canvas.margins,
                        scale,
                        view.slot_width,
                    )
                })
            })
            .collect();
        let y_fors: Vec<_> = own_scales
            .iter()
            .map(|own| {
                let scale = own.as_ref().unwrap_or(scale);
                move |price: f64| scale.y(price)
            })
            .collect();
        let price_y = |price: f64| scale.y(price);
        let margins = self.appearance.canvas.margins.sanitized();
        let of_scale = |percent: u8| scale.height * f32::from(percent) / 100.0;
        let margin_lines = egui::Rangef::new(
            scale.top + of_scale(margins.top),
            scale.top + scale.height - of_scale(margins.bottom),
        );
        let pine_layers: Vec<(PineLayer, bool)> = layout
            .overlay_outputs
            .iter()
            .zip(&y_fors)
            .map(|((pine, order, _), y_for)| {
                (
                    PineLayer {
                        pine,
                        candles: shown,
                        tail,
                        in_pane: false,
                        plot,
                        margins: margin_lines,
                        slot_width,
                        x_for_index: &x_for_index,
                        width_for: &width_for_index,
                        y_for,
                        price_y: &price_y,
                    },
                    order.behind(pine.behind_chart),
                )
            })
            .collect();

        // The time labels, and the vertical grid that stands on them.
        let calendar = self.bar_calendar(data.chart_type, (data.symbol, data.source));
        let linear = calendar.is_none() && self.takes_part_in_sync(data.source);
        let time_labels = self.time_labels(painter, style, bars, view, plot, calendar, linear);
        let tick_xs: Vec<f32> = time_labels.iter().map(|label| x_for(label.index)).collect();
        if data.constructed.is_none() {
            self.paint_extended_tint(&main_painter, plot, shown, &x_for, slot_width, style);
        }
        self.draw_grid(&main_painter, plot, rect, scale, style, &tick_xs);
        canvas::paint_scale_lines(
            painter,
            plot,
            rect.right(),
            full_rect.bottom(),
            style.scale_line,
        );
        if self
            .appearance
            .canvas
            .watermark
            .mode
            .shows(decor.replay_active)
        {
            let title = self.display_title(data.symbol, data.source);
            let mut subtitle = match self.timeframe {
                Some(timeframe) => tr!(
                    "{timeframe} · {source}",
                    timeframe = timeframe.label(),
                    source = data.source.chart_feed_label(timeframe)
                ),
                None => data.source.display_name().to_owned(),
            };
            if decor.replay_active {
                subtitle = tr!("{subtitle} · Replay", subtitle = subtitle);
            }
            canvas::paint_watermark(&main_painter, plot, &title, &subtitle, style.watermark);
        }
        // A bar the pan cuts at the plot's edge, or a price panned off the plot, stops there: it
        // must not run over the axes.
        let clipped = main_painter.with_clip_rect(plot);
        for (pine_layer, _) in &pine_layers {
            pine_layer.draw_background(&clipped);
        }
        // Visuals the script (or the user) put behind the chart come first, so the main series
        // draws over them.
        for (pine_layer, behind) in &pine_layers {
            if *behind {
                pine_layer.draw_behind(&clipped);
            }
        }
        // Comparison lines: over the grid and the script visuals behind the chart, under the main
        // series, so the chart being looked at stays on top.
        let overlay_frame = self.overlay_frame(
            bars,
            view.start,
            view.end,
            chart_type,
            chart::price_scale::reference_from(shown[0].close),
        );
        layer.begin_paint(drawing);
        self.paint_overlay_lines(&clipped, &overlay_frame, view, &x_for);
        if line && self.series.is_empty() {
            self.draw_line(&clipped, shown, &x_for, scale, colors);
        } else if line {
            self.draw_series(&clipped, plot, shown, &x_for, scale);
        } else {
            // The first script that recolours a bar wins it, in the order the scripts were
            // applied.
            let recolour = |index: usize| {
                layout
                    .bar_color_outputs
                    .iter()
                    .find_map(|pine| chart_render::bar_color_at(pine, shown.len(), tail, index))
            };
            let bar_color: Option<&dyn Fn(usize) -> Option<Color32>> =
                (!layout.bar_color_outputs.is_empty()).then_some(&recolour);
            series::paint(&SeriesFrame {
                painter: &clipped,
                plot,
                bars: shown,
                synthetic: shown_synthetic,
                box_size: data.constructed.and_then(|built| built.series.size),
                previous_close,
                slot_width,
                width_for: &width_for,
                x_for: &x_for,
                scale,
                palette: Palette::new(self.appearance.bullish, self.appearance.bearish),
                style: &self.appearance.style,
                chart_type,
                recolor: bar_color,
                price_format: self.price_format(),
            });
        }

        let drawn_indicators = data.indicators.drawn_on(self.timeframe);
        // Over every bar: the legend reads one that may be panned out of view.
        let all_series = self
            .indicator_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .series(bars, &drawn_indicators);
        let series = all_series.window(view.start, view.start + shown.len());
        if !line && drawn_indicators.show_volume {
            self.draw_volume(
                &clipped,
                plot,
                &x_for,
                &width_for,
                shown,
                &series,
                &drawn_indicators.volume,
                colors,
            );
        }
        if drawn_indicators.show_ema {
            self.draw_ema(&clipped, &x_for, scale, &series.ema);
        }
        if let Some(bands) = &series.bollinger {
            self.draw_bollinger(&clipped, &x_for, scale, bands);
        }
        if !series.rsi.is_empty() {
            self.draw_rsi(&clipped, plot, &x_for, &series.rsi);
        }
        if !series.trend_flips.is_empty() {
            self.draw_trend_flips(
                &clipped,
                plot,
                &x_for,
                scale,
                shown,
                &series.trend_flips,
                colors,
            );
        }
        for (pine_layer, behind) in &pine_layers {
            if *behind {
                pine_layer.draw_trades_in_front(&clipped);
            } else {
                pine_layer.draw_foreground(&clipped);
            }
        }

        let format = self.price_format();
        let mut projection =
            view.projection(plot, bars, data.candles, format, calendar, painter.ctx());
        let mut surface_projection =
            view.projection(plot, bars, data.candles, format, calendar, painter.ctx());
        // The header covers the plot's top and the values line stands under it, both painted
        // over the drawings.
        if style.ohlc_readout && main_visible && !bars.is_empty() {
            projection.header_bottom += values_line::LINE_HEIGHT;
            surface_projection.header_bottom += values_line::LINE_HEIGHT;
        }
        let surfaces = surfaces::surfaces(surface_projection, main_visible, layout.rect, pane_data);
        // A plot with no room can be inside out, which the drawings' geometry is not made for.
        let event_markers = if main_visible {
            if let Some(main) = surfaces.main() {
                layer.paint_surface(&clipped, main, drawing);
            }
            let event_markers = self.event_markers(data, view, plot);
            Self::paint_event_markers(&clipped, &event_markers, style.fill.foot());
            event_markers
        } else {
            Vec::new()
        };
        overlays.after_drawings(layer, &surfaces, drawing, layout);
        let tables: Vec<Rect> = pine_layers
            .iter()
            .flat_map(|(pine_layer, _)| pine_layer.draw_tables(&clipped))
            .collect();
        overlays.after_tables(&main_painter, data, layout, view);
        // Script tooltips: only looked for while the pointer is over the plot.
        let pointer = overlays.pointer();
        let mut tooltip = pointer
            .filter(|pointer| plot.contains(*pointer))
            .and_then(|pointer| {
                let targets = hover_targets_in_order(&pine_layers, &main_painter);
                target_at(&targets, pointer).cloned()
            });

        // Under the last price's tag, which the chart draws next.
        if main_visible {
            self.paint_indicator_tags(&main_painter, layout, view, style);
        }
        let last_price_tag = self.draw_last_price(
            &main_painter,
            plot,
            rect,
            scale,
            candles,
            shown_synthetic.and_then(|_| bars.last()),
            data.countdown.filter(|_| style.bar_countdown),
            style,
            colors,
        );
        let session_tag = self.draw_extended_line(&main_painter, plot, scale, data.extended);
        // The band of a late market's price, which its "D" stands beside.
        let delayed_tag = last_price_tag.filter(|_| data.delay.is_some());
        if let (Some(_), Some(last)) = (delayed_tag, candles.last()) {
            Self::paint_delay_chip(&main_painter, plot, scale.y(last.close), style);
        }
        self.paint_overlay_tags(
            &main_painter,
            &clipped,
            plot,
            rect,
            &overlay_frame,
            view,
            style,
            last_price_tag,
            session_tag,
            delayed_tag,
        );
        // The ticks follow the fit the lines were drawn with this frame (a zoomed range, or the
        // bars in view), not the one the layout measured the column with.
        let fits = overlay_frame.own_axes();
        for (axis, column) in &layout.own_columns {
            let axis = fits
                .iter()
                .find(|fit| fit.group == axis.group)
                .unwrap_or(axis);
            self.paint_own_axis(painter, *column, plot, view, axis, style);
        }
        let market_panes = &layout.pane_specs[..layout.script_start];
        for (index, (spec, pane_rect)) in market_panes.iter().zip(&layout.pane_rects).enumerate() {
            let PaneKey::Market(overlay_id) = spec.id else {
                continue;
            };
            if (index > 0 || !layout.heights.main_collapsed || pane_rect.top() > rect.bottom())
                && let Some(separator) = style.separator
            {
                canvas::horizontal(
                    painter,
                    (pane_rect.left(), pane_rect.right()),
                    pane_rect.top(),
                    separator,
                );
            }
            if !spec.collapsed
                && let Some(line) = overlay_frame.pane_line(overlay_id)
            {
                self.paint_market_pane(painter, *pane_rect, plot, line, view, style, &x_for);
            }
            canvas::vertical(
                painter,
                plot.right(),
                (pane_rect.top(), pane_rect.bottom()),
                canvas::solid(style.scale_line),
            );
            let name = self
                .overlay
                .config
                .get(overlay_id)
                .map(|overlay| overlay.name())
                .unwrap_or_default();
            overlays.pane(
                painter,
                layout,
                &PaneSlot {
                    index,
                    count: layout.script_start,
                    id: spec.id,
                    rect: *pane_rect,
                    collapsed: spec.collapsed,
                    maximized: layout.maximized == Some(spec.id),
                    name: &name,
                    legend: Rect::NOTHING,
                    tables: &[],
                },
            );
        }
        self.draw_time_axis(painter, rect, &time_labels, &x_for, plot.right(), style);
        // The bar under the crosshair, or else the last one: what the values line and the legend
        // name.
        let named_bar = decor
            .crosshair
            .filter(|_| self.cursor.caps().readout)
            .and_then(|crosshair| {
                let slots = view.geometry(plot, bars.len()).slots();
                let x = self.crosshair_column(
                    crosshair,
                    decor.chart_id,
                    data.source,
                    plot,
                    slots,
                    bars,
                )?;
                let index = usize::try_from(view.slots(plot).at(x).floor() as isize).ok()?;
                (index >= view.start && index < view.end).then_some(index)
            })
            .or_else(|| bars.len().checked_sub(1));
        // The header covers the plot's top, so the status line and the legend start under it.
        let below_header = Rect::from_min_max(
            Pos2::new(
                plot.left(),
                (plot.top() + layout.top_inset).min(plot.bottom()),
            ),
            plot.max,
        );
        let values_line = style.ohlc_readout && main_visible && named_bar.is_some();
        let legend_top = below_header.top()
            + if values_line {
                values_line::LINE_HEIGHT
            } else {
                0.0
            };
        let mut legend = self.legend_plan(data, layout, named_bar, &all_series, legend_top);
        let legend_look = self.legend_look(data, style);
        for (position, (pane_rect, (id, pine))) in layout.pane_rects[layout.script_start..]
            .iter()
            .zip(&layout.pane_outputs)
            .enumerate()
        {
            let index = layout.script_start + position;
            let collapsed = layout.pane_specs[index].collapsed;
            let maximized = layout.maximized == Some(PaneKey::Script(*id));
            if index > 0 || !layout.heights.main_collapsed || pane_rect.top() > rect.bottom() {
                // The line between this pane and what lies above it.
                if let Some(separator) = style.separator {
                    canvas::horizontal(
                        painter,
                        (pane_rect.left(), pane_rect.right()),
                        pane_rect.top(),
                        separator,
                    );
                }
            }
            // A strip (folded, or squeezed beside a maximized pane) has no room for a chart. A
            // script that still waits for its inputs has drawn nothing: not even a scale.
            let mut pane_tables = Vec::new();
            // Asked of the frame's own scripts: a picture's are frozen, whatever the live
            // ones have done since, and it has none waiting.
            let hidden = data
                .scripts
                .unwrap_or(&self.instances)
                .iter()
                .any(|script| script.id == *id && !script.visible);
            let waiting = data.scripts.is_none() && self.pending_script(*id).is_some();
            if shows_values(*pane_rect) && !hidden && !waiting {
                let drawn = draw_script_pane(
                    painter,
                    *pane_rect,
                    plot,
                    pine,
                    shown,
                    view.visible,
                    slot_width,
                    &x_for_index,
                    &width_for_index,
                    style,
                    &tick_xs,
                    pointer,
                    self.pane_view(*id, tail),
                );
                tooltip = tooltip.or(drawn.tooltip);
                pane_tables = drawn.tables;
                let pane_view = self.pane_view(*id, tail);
                let pane_plot = super::scripts::pane_plot(plot, *pane_rect);
                let (low, high) = pane_view.range(pine, shown.len());
                let span = (high - low).max(f64::EPSILON);
                let tags = indicator_tags::placed(
                    &indicator_tags::plot_tags(pine, self.indicator_name(*id)),
                    pane_plot,
                    &|value| {
                        pane_plot.bottom() - ((value - low) / span) as f32 * pane_plot.height()
                    },
                    &|value| super::scripts::pane_format(pine).text(Some(value)),
                );
                indicator_tags::paint(painter, pane_plot, pane_rect.right(), style, tags);
                // The pane's drawings go over its plots and under its title buttons.
                if let Some(surface) = surfaces.iter().find(|surface| {
                    surface
                        .pane
                        .as_ref()
                        .is_some_and(|pane| pane.instance == *id)
                }) {
                    layer.paint_surface(painter, surface, drawing);
                }
            }
            // The price axis' edge runs on through the pane.
            canvas::vertical(
                painter,
                plot.right(),
                (pane_rect.top(), pane_rect.bottom()),
                canvas::solid(style.scale_line),
            );
            if *id != PREVIEW_INSTANCE {
                let reach = legend
                    .stacks
                    .iter()
                    .find(|stack| stack.pane == Some(*id))
                    .map_or(Rect::NOTHING, |stack| {
                        legend_ui::row_reach(painter, stack, legend_look)
                    });
                overlays.pane(
                    painter,
                    layout,
                    &PaneSlot {
                        index: position,
                        count: layout.pane_outputs.len(),
                        id: PaneKey::Script(*id),
                        rect: *pane_rect,
                        collapsed,
                        maximized,
                        name: "",
                        legend: reach,
                        tables: &pane_tables,
                    },
                );
            }
        }

        layer.end_paint();
        let time_text = |time_ms| time_tag::text(time_ms, self.timeframe);
        layer.paint_tags(&main_painter, &surfaces, style, &time_text);

        let hit = self.paint_indicator_picks(
            &main_painter,
            &IndicatorPicks {
                picking: overlays.indicator_picking(drawing, layout) && !layer.is_over_drawing(),
                selected: overlays.indicator_selected(),
                pointer,
                plot,
                x_for: &x_for,
                x_for_index: &x_for_index,
                width_for: &width_for_index,
                scale,
                slot_width,
                tail,
                shown,
                series: &series,
                config: &drawn_indicators,
                line,
                pine_layers: &pine_layers,
                overlay_frame: &overlay_frame,
            },
            layout,
        );
        overlays.indicator_hit(hit);

        if let Some(target) = &tooltip {
            overlays.pine_tooltip(target);
        }

        if decor.time_lock {
            self.draw_time_lock(
                painter,
                &projection,
                plot,
                rect,
                &layout.pane_rects,
                style,
                main_visible,
            );
        }
        if decor.time_lock {
            self.draw_logs_range(
                painter,
                &projection,
                plot,
                &layout.pane_rects,
                style,
                main_visible,
            );
        }
        if decor.time_lock {
            self.draw_bar_marker(
                painter,
                &projection,
                plot,
                rect,
                &layout.pane_rects,
                style,
                main_visible,
            );
        }
        // The chart under the pointer draws its crosshair where the pointer is now, not where the
        // workspace heard it was at the last frame (that report comes after painting): the lines
        // then never trail the pointer, and the last move of a pointer that stops is drawn. Other
        // charts, the frozen crosshair of the overlay card and snapshots keep the reported one.
        let live_pane = pointer.filter(|_| decor.live).and_then(|at| {
            layout
                .pane_rects
                .iter()
                .zip(&layout.pane_specs)
                .find(|(rect, spec)| !spec.collapsed && rect.contains(at))
                .filter(|_| plot.x_range().contains(at.x))
                .map(|(_, spec)| (spec.id, at.y))
        });
        let frozen_here = decor
            .crosshair
            .is_some_and(|crosshair| crosshair.frozen && crosshair.owner_id == decor.chart_id);
        // With a drawing tool armed and the magnet on, the crosshair sits where a click would
        // place the point.
        let magnet_modifiers = painter.ctx().input(|input| input.modifiers);
        let magnet_at = pointer
            .filter(|_| decor.live)
            .and_then(|at| DrawingLayer::hover_snap(at, magnet_modifiers, drawing, &surfaces));
        // In a pane the crosshair's line sits at the snapped value too.
        let live_pane = live_pane.map(|(id, y)| (id, magnet_at.map_or(y, |at| at.y)));
        // Over a script pane the level is read on that pane's scale; a market pane draws its own
        // line and tag (`draw_pane_crosshair`), so it names no level here.
        let pane_level = live_pane.and_then(|(key, y)| {
            let id = key.script()?;
            let index = layout
                .pane_outputs
                .iter()
                .position(|(pane, _)| *pane == id)?;
            let pane = *layout.pane_rects.get(layout.script_start + index)?;
            let scale = super::scripts::readable_pane_scale(
                layout.pane_outputs[index].1,
                view.visible,
                shown,
                plot,
                pane,
                slot_width,
            )?;
            Some(HoverLevel::Pane {
                id,
                value: scale.price(y),
            })
        });
        let live_crosshair = pointer
            .filter(|at| decor.live && !frozen_here && (plot.contains(*at) || live_pane.is_some()))
            // Another chart's crosshair shares only the column until the pointer is here.
            .filter(|_| {
                decor
                    .crosshair
                    .is_none_or(|crosshair| crosshair.owner_id == decor.chart_id)
            })
            .map(|at| magnet_at.unwrap_or(at))
            .map(|at| CrosshairInfo {
                frozen: false,
                owner_id: decor.chart_id,
                x_fraction: f64::from((at.x - plot.left()) / plot.width()),
                time: decor.crosshair.and_then(|crosshair| crosshair.time),
                level: match live_pane {
                    Some(_) => pane_level,
                    None => Some(HoverLevel::Price(scale.price(at.y))),
                },
            });
        let pane_hover = if decor.live {
            live_pane
        } else {
            self.pane_hover
        };
        let show_volume = self.timeframe.map_or_else(
            || data.source.reports_volume(),
            |timeframe| data.source.provides_volume(data.symbol, timeframe),
        );
        let info = CrosshairBars {
            calendar,
            linear,
            chart_type,
            synthetic: shown_synthetic,
            previous_close,
            source_candles: candles,
            pine: pine_layers
                .iter()
                .map(|(pine_layer, _)| pine_layer.pine)
                .collect(),
            shown_len: shown.len(),
            tail,
            overlays: (&overlay_frame, view),
            legend_bottom: below_header.top() - 4.0,
            indicators: &series,
            indicator_config: &drawn_indicators,
            pane_pine: layout
                .pane_outputs
                .iter()
                .map(|(_, output)| &***output)
                .collect(),
        };
        let mut hovered_slot = None;
        if let Some((crosshair, x)) =
            live_crosshair
                .as_ref()
                .or(decor.crosshair)
                .and_then(|crosshair| {
                    let slots = view.geometry(plot, bars.len()).slots();
                    self.crosshair_column(crosshair, decor.chart_id, data.source, plot, slots, bars)
                        .map(|x| (crosshair, x))
                })
        {
            let drawn_bar = self.draw_crosshair(
                painter,
                plot,
                rect,
                &layout.pane_rects[layout.script_start..],
                &layout.pane_outputs,
                view.visible,
                crosshair,
                decor.chart_id,
                x,
                scale,
                shown,
                slot_width,
                &slots,
                view.start,
                style,
                main_visible,
                &info,
            );
            self.draw_pane_crosshair(
                painter,
                layout,
                decor.chart_id,
                crosshair,
                pane_hover,
                (shown.len(), tail),
                &overlay_frame,
                drawn_bar.map(|index| (index, x_for_index(index as i64))),
            );
            hovered_slot = drawn_bar.map(|index| (crosshair, index));
        }

        // The line says the volume only while no legend row does.
        let volume_listed = !legend.collapsed
            && legend.stacks.iter().any(|stack| {
                stack.rows.iter().any(|row| {
                    row.key == IndicatorKey::BuiltIn(BuiltIn::Volume) && !row.values.is_empty()
                })
            });
        let mut status_bottom = below_header.top() - 4.0;
        if let Some(index) = named_bar.filter(|_| values_line) {
            // All the bars, so the last one can be named while it is panned out of view.
            let whole = CrosshairBars {
                synthetic: synthetic_bars,
                previous_close: None,
                shown_len: bars.len(),
                tail: 0,
                ..info.clone()
            };
            let previous = index.checked_sub(1).map(|before| bars[before].close);
            let bottom = self.paint_values_line(
                &main_painter,
                below_header,
                style,
                &whole,
                (index, &bars[index], previous),
                show_volume && !volume_listed,
                self.line_extras(
                    &whole,
                    index,
                    show_volume && volume_listed,
                    self.chance_item(data.source, &bars[index]),
                ),
            );
            status_bottom = status_bottom.max(bottom);
        }
        legend.stacks.retain(|stack| !stack.rows.is_empty());
        overlays.legend(painter, &legend, legend_look);
        status_bottom = status_bottom.max(legend_ui::bottom(&legend));
        if let Some((crosshair, index)) = hovered_slot {
            overlay_card::remember(
                painter.ctx(),
                decor.chart_id,
                index,
                info.legend_bottom.max(status_bottom),
            );
            if self.shows_values_tooltip()
                && crosshair.owner_id == decor.chart_id
                && !crosshair.frozen
            {
                let previous = match index.checked_sub(1) {
                    Some(before) => Some(shown[before].close),
                    None => info.previous_close,
                };
                self.draw_values_tooltip(
                    painter,
                    plot,
                    style,
                    &info,
                    (index, &shown[index], previous),
                    show_volume,
                );
            }
        }
        if let Some(crosshair) = live_crosshair.as_ref().or(decor.crosshair) {
            let plot_area = main_visible.then_some(plot);
            let areas = plot_area.into_iter().chain(
                layout
                    .pane_rects
                    .iter()
                    .map(|pane| Rect::from_x_y_ranges(plot.x_range(), pane.y_range())),
            );
            self.paint_dot(painter, areas, decor.chart_id, crosshair);
        }

        if main_visible {
            overlays.finish(data, layout, view, &overlay_frame, &event_markers, &tables);
        }
    }
}

/// What a frame knows when it looks for the indicator under the pointer.
struct IndicatorPicks<'a> {
    picking: bool,
    selected: Option<Kind>,
    pointer: Option<Pos2>,
    plot: Rect,
    x_for: &'a dyn Fn(usize) -> f32,
    x_for_index: &'a dyn Fn(i64) -> f32,
    width_for: &'a dyn Fn(i64) -> f32,
    scale: &'a PriceScale,
    slot_width: f32,
    tail: usize,
    shown: &'a [Kline],
    series: &'a IndicatorSeries,
    config: &'a IndicatorConfig,
    line: bool,
    pine_layers: &'a [(PineLayer<'a>, bool)],
    overlay_frame: &'a OverlayFrame<'a>,
}

impl ChartCard {
    /// Finds the indicator under the pointer and draws the hovered and the selected one. Only
    /// what the pointer is over, and what is selected, has its shapes measured. Returns the one
    /// under the pointer, if the pointer may pick one.
    fn paint_indicator_picks(
        &self,
        painter: &egui::Painter,
        picks: &IndicatorPicks,
        layout: &FrameLayout,
    ) -> Option<Kind> {
        if !picks.picking && picks.selected.is_none() {
            return None;
        }
        let pointer = picks.pointer.filter(|_| picks.picking);
        let wanted = |kind: Kind, region: Rect| {
            picks.selected == Some(kind) || pointer.is_some_and(|point| region.contains(point))
        };
        let mut targets: Vec<Target> = Vec::new();
        let plot = picks.plot;
        // The compared markets are drawn under the main series, so everything else wins a pick.
        let panes: Vec<(PaneKey, Rect, bool)> = layout.pane_specs[..layout.script_start]
            .iter()
            .zip(&layout.pane_rects)
            .map(|(spec, rect)| (spec.id, *rect, spec.collapsed))
            .collect();
        if layout.main_visible {
            for (kind, shapes) in self.overlay_targets(
                picks.overlay_frame,
                plot,
                picks.scale,
                picks.x_for,
                picks.slot_width,
                &panes,
                &wanted,
            ) {
                push_target(&mut targets, kind, shapes);
            }
            self.builtin_targets(picks, &wanted, &mut targets);
            for ((layer, _), (_, _, id)) in picks.pine_layers.iter().zip(&layout.overlay_outputs) {
                if wanted(Kind::Script(*id), plot) {
                    let mut shapes = layer.plot_shapes();
                    layer.add_labels(&mut shapes, painter);
                    push_target(&mut targets, Kind::Script(*id), shapes);
                }
            }
        }
        for ((pane_rect, (id, pine)), spec) in layout.pane_rects[layout.script_start..]
            .iter()
            .zip(&layout.pane_outputs)
            .zip(&layout.pane_specs[layout.script_start..])
        {
            if spec.collapsed || !wanted(Kind::Script(*id), *pane_rect) {
                continue;
            }
            let shapes = super::scripts::pane_shapes(
                *pane_rect,
                plot,
                pine,
                picks.shown,
                picks.tail,
                picks.slot_width,
                picks.x_for_index,
                picks.width_for,
                self.pane_view(*id, picks.tail),
            );
            push_target(&mut targets, Kind::Script(*id), shapes);
        }
        let hit = pointer.and_then(|point| indicator_pick::pick(&targets, point));
        if let Some(hit) = hit.filter(|hit| Some(*hit) != picks.selected)
            && let Some(target) = targets.iter().find(|target| target.kind == hit)
        {
            indicator_pick::paint_hover(painter, &target.shapes);
        }
        if let Some(selected) = picks.selected {
            for target in targets.iter().filter(|target| target.kind == selected) {
                indicator_pick::paint_selected(painter, &target.shapes);
            }
        }
        hit
    }

    /// The built-in indicators' plots on the price chart.
    fn builtin_targets(
        &self,
        picks: &IndicatorPicks,
        wanted: &dyn Fn(Kind, Rect) -> bool,
        targets: &mut Vec<Target>,
    ) {
        let (plot, scale, x_for) = (picks.plot, picks.scale, picks.x_for);
        let line_of = |values: &[Option<f64>], y: &dyn Fn(f64) -> f32| -> Vec<Vec<Pos2>> {
            let mut runs: Vec<Vec<Pos2>> = vec![Vec::new()];
            for (index, value) in values.iter().enumerate() {
                match value {
                    Some(value) => runs
                        .last_mut()
                        .expect("a run")
                        .push(Pos2::new(x_for(index), y(*value))),
                    None => runs.push(Vec::new()),
                }
            }
            runs.retain(|run| !run.is_empty());
            runs
        };
        let on_price = |value: f64| scale.y(value);
        if !picks.line && picks.config.show_volume && wanted(Kind::BuiltIn(BuiltIn::Volume), plot) {
            let peak = picks.shown.iter().map(|bar| bar.volume).fold(0.0, f64::max);
            if peak > 0.0 {
                let mut shapes = PlotShapes::new(plot);
                let bar_width = (picks.slot_width * 0.6).clamp(1.0, 8.0);
                for (index, bar) in picks
                    .shown
                    .iter()
                    .enumerate()
                    .filter(|(_, bar)| bar.volume > 0.0)
                {
                    let height = (plot.height() * 0.22 * (bar.volume / peak) as f32).max(1.0);
                    let x = x_for(index);
                    shapes.rects.push(Rect::from_min_max(
                        Pos2::new(x - bar_width / 2.0, plot.bottom() - height),
                        Pos2::new(x + bar_width / 2.0, plot.bottom()),
                    ));
                }
                if picks.config.volume.show_ma {
                    shapes.paths.extend(super::paint::volume_ma_runs(
                        &picks.series.volume_ma,
                        x_for,
                        plot,
                        peak,
                    ));
                }
                if !picks.config.volume.show_bars {
                    shapes.rects.clear();
                }
                push_target(targets, Kind::BuiltIn(BuiltIn::Volume), shapes);
            }
        }
        if !picks.series.rsi.is_empty() && wanted(Kind::BuiltIn(BuiltIn::Rsi), plot) {
            let top = plot.bottom() - plot.height() * 0.28;
            let height = plot.bottom() - top;
            let on_rsi = |reading: f64| plot.bottom() - (reading as f32 / 100.0) * height;
            let mut shapes = PlotShapes::new(plot);
            shapes.paths = line_of(&picks.series.rsi, &on_rsi);
            push_target(targets, Kind::BuiltIn(BuiltIn::Rsi), shapes);
        }
        if picks.config.show_ema && wanted(Kind::BuiltIn(BuiltIn::Ema), plot) {
            let mut shapes = PlotShapes::new(plot);
            shapes.paths = line_of(&picks.series.ema, &on_price);
            push_target(targets, Kind::BuiltIn(BuiltIn::Ema), shapes);
        }
        if let Some(bands) = &picks.series.bollinger
            && wanted(Kind::BuiltIn(BuiltIn::Bollinger), plot)
        {
            let mut shapes = PlotShapes::new(plot);
            for band in [&bands.upper, &bands.middle, &bands.lower] {
                shapes.paths.extend(line_of(band, &on_price));
            }
            push_target(targets, Kind::BuiltIn(BuiltIn::Bollinger), shapes);
        }
    }
}

fn push_target(targets: &mut Vec<Target>, kind: Kind, shapes: PlotShapes) {
    if !shapes.is_empty() {
        targets.push(Target { kind, shapes });
    }
}
