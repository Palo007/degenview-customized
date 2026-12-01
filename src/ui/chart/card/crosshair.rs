//! The crosshair: its lines and tags, and the readout naming the bar under it.

use super::*;
use crate::model::chart::sync::TimeAxis;
use crate::model::chart::viewport::zoom::Slots;

impl ChartCard {
    /// Where the crosshair's column lies on this chart's plot. The owner's is under its pointer.
    /// Any other chart's is at the same instant, wherever that falls on its own bars; a chart
    /// without a time scale, or one that does not reach the instant on screen, has none.
    pub(super) fn crosshair_column(
        &self,
        crosshair: &CrosshairInfo,
        chart_id: u64,
        source: DataSource,
        plot: Rect,
        slots: Slots,
        bars: &[Kline],
    ) -> Option<f32> {
        if crosshair.owner_id == chart_id {
            return Some(plot.left() + plot.width() * crosshair.x_fraction as f32);
        }
        if !self.takes_part_in_sync(source) {
            return None;
        }
        let x = slots.x(TimeAxis::new(bars).x_at(crosshair.time?)?);
        plot.x_range().contains(x).then_some(x)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_crosshair(
        &self,
        painter: &egui::Painter,
        plot: Rect,
        rect: Rect,
        pane_rects: &[Rect],
        crosshair: &CrosshairInfo,
        chart_id: u64,
        x: f32,
        scale: &PriceScale,
        candles: &[Kline],
        slot_width: f32,
        lead: f32,
        show_volume: bool,
        style: &CanvasStyle,
        main_visible: bool,
        info: &CrosshairBars,
    ) -> Option<usize> {
        let line = style.crosshair;
        let caps = self.cursor.caps();

        // Vertical line — every chart draws it at the shared column, through the price chart and
        // on through each script pane under it.
        if caps.lines && main_visible && !crosshair.frozen {
            canvas::vertical(painter, x, (plot.top(), plot.bottom()), line);
        }
        for pane in pane_rects
            .iter()
            .filter(|_| caps.lines && !crosshair.frozen)
        {
            if pane.height() > crate::model::chart::canvas::COLLAPSED_PANE_HEIGHT {
                canvas::vertical(painter, x, (pane.top(), pane.bottom()), line);
            }
        }

        // Horizontal line + price pill — only the chart the pointer is over.
        if main_visible && crosshair.owner_id == chart_id && !crosshair.frozen {
            let y = scale.y(crosshair.price);
            if plot.y_range().contains(y) {
                if caps.lines {
                    canvas::horizontal(painter, (plot.left(), plot.right()), y, line);
                }
                if caps.axis_tags {
                    let price_tag = price_tag_rect(plot, rect, y, style);
                    self.plus_candidate
                        .set(Some(super::plus_button::PlusButton::at(plot, y, crosshair)));
                    paint_price_tag(
                        painter,
                        price_tag,
                        &scale.tag_label(self.appearance.price_format(), crosshair.price),
                        style,
                        Color32::from_gray(79),
                        Color32::WHITE,
                    );
                }
            }
        }

        let raw_index = ((x - plot.left()) / slot_width - lead).floor() as isize;
        let found = usize::try_from(raw_index)
            .ok()
            .and_then(|index| candles.get(index).map(|candle| (index, candle)));
        // Past the newest bar there is no candle, only a time: the tag names it, the readouts
        // have nothing to read.
        let tag_time = match found {
            Some((_, candle)) => Some(candle.open_time),
            None => usize::try_from(raw_index)
                .ok()
                .and_then(|index| (info.slot_time)(index)),
        };
        if let Some(time) = tag_time
            && caps.axis_tags
            && !crosshair.frozen
        {
            let date = style.clock(time, self.shows_clock());
            let time_tag = time_tag_rect(plot, rect, x, style);
            paint_time_tag(
                painter,
                time_tag,
                &date,
                style,
                Color32::from_gray(79),
                Color32::WHITE,
            );
        }

        let (index, candle) = found?;

        // The header covers the plot's top, and the indicator legend hangs under it.
        let below_header = self.below_header(plot);
        let (overlay_frame, overlay_view) = info.overlays;
        self.paint_overlay_rings(painter, below_header, overlay_frame, overlay_view, index, x);
        overlay_card::remember(painter.ctx(), chart_id, index, info.legend_bottom);
        if self.shows_values_tooltip() && crosshair.owner_id == chart_id && !crosshair.frozen {
            let previous_close = match index.checked_sub(1) {
                Some(before) => Some(candles[before].close),
                None => info.previous_close,
            };
            self.draw_values_tooltip(
                painter,
                plot,
                style,
                info,
                (index, candle, previous_close),
                show_volume,
            );
        }

        // Line, area and baseline charts follow one value: ring it on the bar under the pointer.
        if info.chart_type.data_class() == DataClass::StandardLine
            && info.chart_type != ChartType::Columns
        {
            let value = if info.chart_type == ChartType::HlcArea {
                candle.close
            } else {
                self.appearance.style.value_source().value(candle)
            };
            let centre = Pos2::new(
                plot.left() + slot_width * (index as f32 + 0.5) + slot_width * lead,
                scale.y(value),
            );
            if plot.contains(centre) {
                painter.circle(
                    centre,
                    4.0,
                    theme::surface(),
                    Stroke::new(2.0, theme::text_primary()),
                );
            }
        }
        Some(index)
    }

    /// The crosshair's horizontal line and value tag on the pane under the pointer, read on that
    /// pane's own scale, as the price chart's are on its price scale; in a market pane a ring
    /// marks the market's close on the bar under the crosshair (`ring`: the bar's index among
    /// those in view and its x), as the main series has one. Only the chart the pointer is over
    /// draws them.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_pane_crosshair(
        &self,
        painter: &egui::Painter,
        layout: &super::frame::FrameLayout,
        chart_id: u64,
        crosshair: &CrosshairInfo,
        pane_hover: Option<(PaneKey, f32)>,
        (shown, tail): (usize, usize),
        overlays: &super::overlays::OverlayFrame,
        ring: Option<(usize, f32)>,
    ) {
        let Some((key, y)) = pane_hover else {
            return;
        };
        if crosshair.owner_id != chart_id || crosshair.frozen {
            return;
        }
        let Some((index, pane)) = layout
            .pane_specs
            .iter()
            .zip(&layout.pane_rects)
            .enumerate()
            .find(|(_, (spec, _))| spec.id == key && !spec.collapsed)
            .map(|(index, (_, rect))| (index, rect))
        else {
            return;
        };
        let style = &layout.style;
        let caps = self.cursor.caps();
        let half = style.tag_half_height();
        let (plot, label) = match key {
            PaneKey::Script(id) => {
                let Some((_, pine)) = layout.pane_outputs.get(index - layout.script_start) else {
                    return;
                };
                let plot = super::scripts::pane_plot(*pane, layout.plot);
                let (low, high) = self.pane_view(id, tail).range(pine, shown);
                let span = (high - low).max(f64::EPSILON);
                let value = low + f64::from((plot.bottom() - y) / plot.height().max(1.0)) * span;
                // A step a hundredth of the range: enough places to tell neighbouring rows apart.
                (plot, PriceFormat::AUTO.format_tick(value, span / 100.0))
            }
            PaneKey::Market(id) => {
                let Some(line) = overlays.pane_line(id) else {
                    return;
                };
                let crate::model::overlay::scale::Mapping::Own(fit) = line.mapping else {
                    return;
                };
                let span = super::overlays::pane_span(*pane);
                let scale = super::overlays::fit_scale(fit, span);
                let plot = Rect::from_min_max(
                    Pos2::new(layout.plot.left(), pane.top()),
                    Pos2::new(layout.plot.right(), pane.bottom()),
                );
                if caps.lines
                    && let Some((bar, x)) = ring
                    && let Some(Some(close)) = line.values.get(bar)
                    && let Some(ring_y) = line.y_pane(*close, span)
                    && plot.contains(Pos2::new(x, ring_y))
                {
                    painter.circle(
                        Pos2::new(x, ring_y),
                        4.0,
                        theme::surface(),
                        Stroke::new(2.0, line.color()),
                    );
                }
                let label = scale.tag_label(self.appearance.price_format(), scale.price(y));
                (plot, label)
            }
        };
        if plot.height() <= 1.0 || !plot.y_range().contains(y) {
            return;
        }
        if caps.lines {
            canvas::horizontal(painter, (plot.left(), plot.right()), y, style.crosshair);
        }
        if caps.axis_tags {
            let tag = Rect::from_min_max(
                Pos2::new(layout.plot.right() + 3.0, y - half),
                Pos2::new(pane.right() - 3.0, y + half),
            );
            painter.rect_filled(tag, 3.0, Color32::from_gray(79));
            price_text::paint(
                painter,
                tag.center(),
                Align2::CENTER_CENTER,
                &label,
                style.price_font(),
                Color32::WHITE,
            );
        }
    }

    /// What the header's first row reads for the bar at `index` of the bars in view: its values,
    /// in the bar's colour.
    pub(super) fn header_readout(
        &self,
        style: &CanvasStyle,
        info: &CrosshairBars,
        bars: &[Kline],
        index: usize,
        show_volume: bool,
    ) -> Option<HeaderReadout> {
        let candle = bars.get(index)?;
        let previous_close = match index.checked_sub(1) {
            Some(before) => Some(bars[before].close),
            None => info.previous_close,
        };
        Some(HeaderReadout {
            items: self.readout_rows(style, info, index, candle, show_volume),
            color: self.bar_color(candle, previous_close),
        })
    }

    /// The `(label, value)` pairs naming the bar at `index`: what the header's first row shows, and
    /// the first rows of the values tooltip.
    pub(super) fn readout_rows(
        &self,
        style: &CanvasStyle,
        info: &CrosshairBars,
        index: usize,
        candle: &Kline,
        show_volume: bool,
    ) -> Vec<(String, String)> {
        let constructed = info.synthetic.and_then(|bars| bars.get(index));
        let price_format = self.appearance.price_format();
        let mut items = readout_items(info, constructed, candle, price_format, &|time| {
            style.clock(time, self.shows_clock())
        });
        // What the bar moved from the close before it, as TradingView reads it after the C.
        if constructed.is_none_or(|bar| matches!(bar.shape, BarShape::Ohlc))
            && let Some(text) = bar_change_text(info, candle, price_format)
        {
            items.push(("Chg".to_owned(), text));
        }
        if show_volume {
            items.push((
                "Vol".to_owned(),
                crate::model::watchlist::quote::compact_number(candle.volume),
            ));
            // The Volume MA beside it, once it has enough bars behind it.
            if info.indicators.volume_ma_in_status
                && let Some(average) = info.indicators.volume_ma.get(index).copied().flatten()
            {
                items.push((
                    "Vol MA".to_owned(),
                    crate::model::watchlist::quote::compact_number(average),
                ));
            }
        }
        // The market's own price, apart from the constructed bar's.
        if constructed.is_some()
            && let Some(last) = info.source_candles.last()
        {
            items.push(("Mkt".to_owned(), price_format.format(last.close)));
        }
        // The script's own candles and bars under the pointer, apart from the chart's.
        let hovered_from_end = info.shown_len + info.tail;
        for pine in &info.pine {
            for output in pine
                .candles
                .iter()
                .filter(|output| output.display & crate::pine::outputs::DISPLAY_PANE != 0)
            {
                let Some(bar) = crate::ui::pine::geometry::series_index(
                    output.bars.len(),
                    hovered_from_end,
                    index,
                )
                .and_then(|slot| output.bars[slot].as_ref()) else {
                    continue;
                };
                let name = output
                    .title
                    .clone()
                    .filter(|title| !title.is_empty())
                    .unwrap_or_else(|| {
                        if output.bar_style { "Bars" } else { "Candles" }.to_owned()
                    });
                items.push((
                    name,
                    format!(
                        "{} {} {} {}",
                        price_format.format(bar.open),
                        price_format.format(bar.high),
                        price_format.format(bar.low),
                        price_format.format(bar.close)
                    ),
                ));
            }
        }
        items
    }
}

/// What the crosshair needs to name the bar under it: how the chart is drawn and, for a
/// price-based type, the bars it constructed with the candles they came from.
pub(super) struct CrosshairBars<'a> {
    pub(super) chart_type: ChartType,
    pub(super) synthetic: Option<&'a [SyntheticBar]>,
    /// The close of the bar before the first one in view, for colouring by the previous close.
    pub(super) previous_close: Option<f64>,
    /// The market's own candles, whole.
    pub(super) source_candles: &'a [Kline],
    /// The scripts drawing on the chart: their `plotcandle()` and `plotbar()` values show too.
    pub(super) pine: Vec<&'a VisualOutput>,
    /// Bars in view, and how many lie after them.
    pub(super) shown_len: usize,
    /// The open time of the slot at an index into the bars in view, extended past the newest bar
    /// where the chart's slots are time.
    pub(super) slot_time: &'a dyn Fn(usize) -> Option<i64>,
    pub(super) tail: usize,
    /// The comparison lines, and the view they were resolved for.
    pub(super) overlays: (&'a overlays::OverlayFrame<'a>, &'a View),
    /// Where the indicator legend under the header ends: the compared markets' card goes under it.
    pub(super) legend_bottom: f32,
    /// The built-in indicators over the bars in view, already computed for the frame, and the
    /// settings they were computed with.
    pub(super) indicators: &'a IndicatorSeries,
    pub(super) indicator_config: &'a IndicatorConfig,
    /// The scripts with a pane of their own, whose plots the values tooltip lists too.
    pub(super) pane_pine: Vec<&'a VisualOutput>,
}

/// The crosshair's values for one bar. A candle chart reads open, high, low and close; a
/// constructed bar says what it is first, then what is meaningful for its shape (a Kagi segment
/// has a start and an end, not a body), then which candles made it and whether it can still
/// change.
fn readout_items(
    info: &CrosshairBars,
    constructed: Option<&SyntheticBar>,
    bar: &Kline,
    price_format: PriceFormat,
    clock: &dyn Fn(i64) -> String,
) -> Vec<(String, String)> {
    let ohlc = || {
        vec![
            ("O".to_owned(), price_format.format(bar.open)),
            ("H".to_owned(), price_format.format(bar.high)),
            ("L".to_owned(), price_format.format(bar.low)),
            ("C".to_owned(), price_format.format(bar.close)),
        ]
    };
    let Some(made) = constructed else {
        return ohlc();
    };
    let mut items = vec![(
        match info.chart_type {
            ChartType::HeikinAshi => "Heikin Ashi",
            ChartType::Renko => "Brick",
            ChartType::LineBreak => "Line",
            ChartType::Range => "Range bar",
            ChartType::Kagi => "Kagi",
            _ => "Point & Figure",
        }
        .to_owned(),
        String::new(),
    )];
    match made.shape {
        BarShape::Ohlc => items.extend(ohlc()),
        BarShape::Kagi { thick, .. } => {
            items.push(("From".to_owned(), price_format.format(made.open)));
            items.push(("To".to_owned(), price_format.format(made.close)));
            items.push((
                "Line".to_owned(),
                if thick { "thick" } else { "thin" }.to_owned(),
            ));
        }
        BarShape::Column { rising, boxes } => {
            items.push(("From".to_owned(), price_format.format(made.open)));
            items.push(("To".to_owned(), price_format.format(made.close)));
            items.push((if rising { "X" } else { "O" }.to_owned(), boxes.to_string()));
        }
    }
    if let (Some(first), Some(last)) = (
        info.source_candles.get(made.first_source),
        info.source_candles.get(made.last_source),
    ) {
        let (first, last) = (clock(first.open_time), clock(last.open_time));
        items.push(("From candle".to_owned(), first[5..].to_owned()));
        if made.last_source != made.first_source {
            items.push(("to".to_owned(), last[5..].to_owned()));
        }
    }
    if !made.confirmed {
        items.push(("Live".to_owned(), String::new()));
    }
    items
}

/// `+1.23 (+0.45%)`: the bar's close against the close of the bar before it in the market's own
/// candles (the first bar in view uses `previous_close`; with neither, its own open). `None` when
/// the base is zero, so no percentage can be taken.
fn bar_change_text(info: &CrosshairBars, bar: &Kline, format: PriceFormat) -> Option<String> {
    let candles = info.source_candles;
    let at = candles.partition_point(|candle| candle.open_time < bar.open_time);
    let found = candles
        .get(at)
        .is_some_and(|candle| candle.open_time == bar.open_time);
    let base = match (found, at.checked_sub(1)) {
        (true, Some(before)) => candles[before].close,
        _ => info.previous_close.unwrap_or(bar.open),
    };
    move_text(base, bar.close, format)
}

/// The move from `base` to `close`; `None` when there is no base to take a percentage of.
fn move_text(base: f64, close: f64, format: PriceFormat) -> Option<String> {
    if base == 0.0 || !base.is_finite() {
        return None;
    }
    let amount = close - base;
    let percent = amount / base * 100.0;
    let sign = if amount >= 0.0 { "+" } else { "-" };
    Some(format!(
        "{sign}{} ({sign}{:.2}%)",
        format.format(amount.abs()),
        percent.abs()
    ))
}

#[cfg(test)]
mod change_tests {
    use super::*;

    #[test]
    fn the_readout_change_has_a_sign_an_amount_and_a_percentage() {
        let format = PriceFormat::default();
        assert_eq!(move_text(100.0, 101.5, format).unwrap(), "+1.50 (+1.50%)");
        assert_eq!(move_text(200.0, 190.0, format).unwrap(), "-10.00 (-5.00%)");
        assert_eq!(move_text(0.0, 1.0, format), None);
    }
}

pub(super) const READOUT_MARGIN: f32 = 8.0;
pub(super) const READOUT_PAD: Vec2 = Vec2::new(8.0, 5.0);
pub(super) const READOUT_ROW_GAP: f32 = 2.0;

/// The values the header's first row shows, as TradingView writes them after the market's name:
/// `(label, value)` pairs, the values in the bar's colour.
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::ui) struct HeaderReadout {
    pub items: Vec<(String, String)>,
    pub color: Color32,
}

fn readout_id(chart_id: u64) -> egui::Id {
    egui::Id::new(("header-readout", chart_id))
}

/// Leaves the chart's readout for its header, which is drawn after the body in the same frame;
/// `None` when the readout is off.
pub(super) fn remember_readout(ctx: &egui::Context, chart_id: u64, readout: Option<HeaderReadout>) {
    ctx.data_mut(|data| data.insert_temp(readout_id(chart_id), readout));
}

/// The readout the chart's body left for its header this frame.
pub(super) fn readout_for_header(ctx: &egui::Context, chart_id: u64) -> Option<HeaderReadout> {
    ctx.data(|data| data.get_temp::<Option<HeaderReadout>>(readout_id(chart_id)))
        .flatten()
}

/// The price axis tag at height `y`: from the plot's right edge to the chart's right edge.
pub(super) fn price_tag_rect(plot: Rect, rect: Rect, y: f32, style: &CanvasStyle) -> Rect {
    let half = style.tag_half_height();
    Rect::from_min_max(
        Pos2::new(plot.right() + 3.0, y - half),
        Pos2::new(rect.right() - 3.0, y + half),
    )
}

/// The time axis tag centred on `x`, kept inside the time axis under the plot.
pub(super) fn time_tag_rect(plot: Rect, rect: Rect, x: f32, style: &CanvasStyle) -> Rect {
    let width = 116.0 * style.time_size / 9.0;
    Rect::from_center_size(
        Pos2::new(x, rect.bottom() - style.time_axis_height() / 2.0),
        Vec2::new(width, style.time_axis_height() - 6.0),
    )
    .intersect(Rect::from_min_max(
        Pos2::new(plot.left(), plot.bottom()),
        Pos2::new(plot.right(), rect.bottom()),
    ))
}

pub(super) fn paint_price_tag(
    painter: &egui::Painter,
    tag: Rect,
    text: &str,
    style: &CanvasStyle,
    fill: Color32,
    ink: Color32,
) {
    painter.rect_filled(tag, 3.0, fill);
    price_text::paint(
        painter,
        tag.center(),
        Align2::CENTER_CENTER,
        text,
        style.price_font(),
        ink,
    );
}

pub(super) fn paint_time_tag(
    painter: &egui::Painter,
    tag: Rect,
    text: &str,
    style: &CanvasStyle,
    fill: Color32,
    ink: Color32,
) {
    painter.rect_filled(tag, 3.0, fill);
    painter.text(
        tag.center(),
        Align2::CENTER_CENTER,
        text,
        style.time_font(),
        ink,
    );
}
