//! The live chart's layers under the crosshair: the grid, the series, volume, the built-in
//! indicators, trend-flip markers, the last price and the time axis.

use super::overlays::{SessionTag, on_color};
use super::*;
use crate::i18n::tr_c;
use crate::model::chart::kind::LineDash;
use crate::model::indicators::VolumeSettings;
use crate::ui::chart::series::snap_column;

/// The least room left and right of a price tag's text.
const TAG_PADDING: f32 = 4.0;

impl ChartCard {
    /// The price labels and the grid lines behind the series. One tick list serves both, so a
    /// line is always on its label; the vertical lines stand on the time axis' own ticks. The
    /// grid is drawn from the scale and never feeds back into it.
    pub(super) fn draw_grid(
        &self,
        painter: &egui::Painter,
        plot: Rect,
        rect: Rect,
        scale: &PriceScale,
        style: &CanvasStyle,
        tick_xs: &[f32],
    ) {
        let AxisTicks { prices, bold, step } = scale.axis_ticks(style.price_label_gap());
        let half = style.tag_half_height();
        for (price, bold) in prices.into_iter().zip(bold) {
            let y = scale.y(price);
            if !y.is_finite() || y < plot.top() || y > plot.bottom() {
                continue;
            }
            if let Some(grid) = style.horizontal_grid {
                canvas::horizontal(painter, (plot.left(), plot.right()), y, grid);
            }
            // A label that would hang over the plot's edge waits for the scale to move.
            if y - half >= plot.top() - half && y + half <= plot.bottom() + half {
                price_text::paint_weighted(
                    painter,
                    Pos2::new(rect.right() - 7.0, y),
                    Align2::RIGHT_CENTER,
                    &scale.tick_label(self.price_format(), price, step),
                    style.price_font(),
                    style.text_color,
                    bold,
                );
            }
        }
        if let Some(grid) = style.vertical_grid {
            for x in tick_xs {
                if *x >= plot.left() && *x <= plot.right() {
                    canvas::vertical(painter, *x, (plot.top(), plot.bottom()), grid);
                }
            }
        }
    }

    pub(super) fn draw_line(
        &self,
        painter: &egui::Painter,
        candles: &[Kline],
        x_for: &dyn Fn(usize) -> f32,
        scale: &PriceScale,
        colors: BarColors,
    ) {
        if candles.len() < 2 {
            if let Some(candle) = candles.first() {
                painter.circle_filled(Pos2::new(x_for(0), scale.y(candle.close)), 2.0, colors.up);
            }
            return;
        }
        let points: Vec<Pos2> = candles
            .iter()
            .enumerate()
            .map(|(index, candle)| Pos2::new(x_for(index), scale.y(candle.close)))
            .collect();
        for pair in points.windows(2) {
            let color = colors.side(pair[1].y <= pair[0].y);
            painter.line_segment([pair[0], pair[1]], Stroke::new(1.5, color));
        }
    }

    /// Each choice as a plain line, labelled at its right end.
    pub(super) fn draw_series(
        &self,
        painter: &egui::Painter,
        plot: Rect,
        shown: &[Kline],
        x_for: &dyn Fn(usize) -> f32,
        scale: &PriceScale,
    ) {
        let (Some(first), Some(last)) = (shown.first(), shown.last()) else {
            return;
        };
        let mut ends: Vec<(f32, &SeriesLine)> = Vec::new();
        for line in &self.series {
            let mut previous: Option<Pos2> = None;
            for candle in self
                .series_points(line)
                .filter(|candle| (first.open_time..=last.open_time).contains(&candle.open_time))
            {
                let index = shown
                    .partition_point(|shown| shown.open_time < candle.open_time)
                    .min(shown.len() - 1);
                let point = Pos2::new(x_for(index), scale.y(candle.close));
                if let Some(previous) = previous {
                    painter.line_segment([previous, point], Stroke::new(1.5, line.color));
                }
                previous = Some(point);
            }
            if let Some(end) = previous {
                ends.push((end.y, line));
            }
        }
        // Top to bottom, pushed apart so neighbouring labels do not stack, and kept in the plot.
        ends.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut top = f32::MIN;
        for (y, line) in ends {
            let y = crate::ui::kit::fit::keep_within(
                y.max(top + SERIES_LABEL_GAP),
                plot.top() + 6.0,
                plot.bottom() - 6.0,
            );
            top = y;
            let label = painter.layout_no_wrap(
                truncated(&line.label, SERIES_LABEL_CHARS),
                FontId::proportional(9.0),
                theme::text_primary(),
            );
            let text = Rect::from_min_size(
                Pos2::new(
                    plot.right() - 4.0 - label.size().x,
                    y - label.size().y / 2.0,
                ),
                label.size(),
            );
            painter.rect_filled(
                text.expand2(Vec2::new(11.0, 2.0))
                    .translate(Vec2::new(-4.0, 0.0)),
                4.0,
                theme::with_alpha(theme::surface(), 0.85),
            );
            painter.circle_filled(Pos2::new(text.left() - 6.0, y), 3.0, line.color);
            painter.galley(text.min, label, theme::text_primary());
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_volume(
        &self,
        painter: &egui::Painter,
        plot: Rect,
        x_for: &dyn Fn(usize) -> f32,
        width_for: &dyn Fn(usize) -> f32,
        candles: &[Kline],
        series: &IndicatorSeries,
        settings: &VolumeSettings,
        colors: BarColors,
    ) {
        let peak = candles
            .iter()
            .map(|candle| candle.volume)
            .fold(0.0, f64::max);
        if peak <= 0.0 {
            return;
        }
        let pane_height = plot.height() * 0.22;
        let pane_bottom = plot.bottom();
        let ppp = painter.ctx().pixels_per_point();
        // Zoomed out far enough, several bars share a pixel column. Translucent bars painted over
        // each other would darken it, so a column shows its tallest bar once.
        let mut column: Option<(Rect, Color32)> = None;
        let paint = |(bar, color): (Rect, Color32)| {
            painter.rect_filled(bar, 0.0, color);
        };
        for (index, candle) in candles.iter().enumerate().filter(|_| settings.show_bars) {
            if candle.volume <= 0.0 {
                continue;
            }
            let height = (pane_height * (candle.volume / peak) as f32).max(1.0);
            let (left, right) = snap_column(x_for(index), width_for(index), ppp);
            let growing = series
                .volume_growing
                .get(index)
                .copied()
                .unwrap_or_else(|| candle.is_up());
            let color = volume_bar_color(growing, settings, colors.side(true), colors.side(false));
            let bar = Rect::from_min_max(
                Pos2::new(left, pane_bottom - height),
                Pos2::new(right, pane_bottom),
            );
            match column.as_mut() {
                Some(shared) if shared.0.left() == left => {
                    if bar.height() > shared.0.height() {
                        *shared = (bar, color);
                    }
                }
                _ => {
                    if let Some(done) = column.replace((bar, color)) {
                        paint(done);
                    }
                }
            }
        }
        if let Some(last) = column {
            paint(last);
        }
        if settings.show_ma {
            let [r, g, b, a] = settings.ma_color;
            let stroke = Stroke::new(
                f32::from(settings.ma_width.max(1)),
                Color32::from_rgba_unmultiplied(r, g, b, a),
            );
            for run in volume_ma_runs(&series.volume_ma, x_for, plot, peak) {
                match settings.ma_dash {
                    LineDash::Solid => {
                        painter.add(egui::Shape::line(run, stroke));
                    }
                    LineDash::Dashed => {
                        painter.extend(egui::Shape::dashed_line(&run, stroke, 6.0, 4.0));
                    }
                    LineDash::Dotted => {
                        painter.extend(egui::Shape::dashed_line(&run, stroke, 1.5, 3.0));
                    }
                }
            }
        }
    }

    pub(super) fn draw_ema(
        &self,
        painter: &egui::Painter,
        x_for: &dyn Fn(usize) -> f32,
        scale: &PriceScale,
        values: &[Option<f64>],
    ) {
        let stroke = Stroke::new(1.5, theme::EMA);
        let mut previous: Option<Pos2> = None;
        for (index, value) in values.iter().enumerate() {
            let Some(value) = value else { continue };
            let point = Pos2::new(x_for(index), scale.y(*value));
            if let Some(previous) = previous {
                painter.line_segment([previous, point], stroke);
            }
            previous = Some(point);
        }
    }

    pub(super) fn draw_bollinger(
        &self,
        painter: &egui::Painter,
        x_for: &dyn Fn(usize) -> f32,
        scale: &PriceScale,
        bands: &BollingerSeries,
    ) {
        let mut upper_points = Vec::new();
        let mut lower_points = Vec::new();
        for index in 0..bands.upper.len() {
            if let (Some(upper), Some(lower)) = (bands.upper[index], bands.lower[index]) {
                let x = x_for(index);
                upper_points.push(Pos2::new(x, scale.y(upper)));
                lower_points.push(Pos2::new(x, scale.y(lower)));
            }
        }
        if upper_points.len() < 2 {
            return;
        }

        // Tint the channel as a strip of quads. One `PathShape` around the whole band is a
        // concave polygon, which egui fills as a fan from its first vertex, so it paints
        // spokes from the far-left point to every other vertex.
        let tint = theme::with_alpha_byte(theme::BOLLINGER, 26);
        let mut channel = egui::epaint::Mesh::default();
        for (upper, lower) in upper_points.iter().zip(&lower_points) {
            channel.colored_vertex(*upper, tint);
            channel.colored_vertex(*lower, tint);
        }
        for column in 0..(upper_points.len() as u32 - 1) {
            let top = column * 2;
            channel.add_triangle(top, top + 1, top + 2);
            channel.add_triangle(top + 1, top + 3, top + 2);
        }
        painter.add(egui::Shape::mesh(channel));

        let rail = Stroke::new(1.0, theme::with_alpha_byte(theme::BOLLINGER, 180));
        for pair in upper_points.windows(2) {
            painter.line_segment([pair[0], pair[1]], rail);
        }
        for pair in lower_points.windows(2) {
            painter.line_segment([pair[0], pair[1]], rail);
        }

        let mut previous: Option<Pos2> = None;
        for (index, value) in bands.middle.iter().enumerate() {
            let Some(value) = value else { continue };
            let point = Pos2::new(x_for(index), scale.y(*value));
            if let Some(previous) = previous {
                painter.add(egui::Shape::dashed_line(
                    &[previous, point],
                    Stroke::new(1.0, theme::with_alpha_byte(theme::BOLLINGER, 115)),
                    4.0,
                    3.0,
                ));
            }
            previous = Some(point);
        }
    }

    pub(super) fn draw_rsi(
        &self,
        painter: &egui::Painter,
        plot: Rect,
        x_for: &dyn Fn(usize) -> f32,
        values: &[Option<f64>],
    ) {
        if !values.iter().any(|value| value.is_some()) {
            return;
        }
        let pane = Rect::from_min_max(
            Pos2::new(plot.left(), plot.bottom() - plot.height() * 0.28),
            plot.right_bottom(),
        );
        let y_for = |reading: f64| pane.bottom() - (reading as f32 / 100.0) * pane.height();

        for level in [crate::model::RSI_OVERBOUGHT, crate::model::RSI_OVERSOLD] {
            let y = y_for(level);
            painter.add(egui::Shape::dashed_line(
                &[Pos2::new(pane.left(), y), Pos2::new(pane.right(), y)],
                Stroke::new(1.0, theme::grid()),
                4.0,
                3.0,
            ));
        }

        let stroke = Stroke::new(1.0, theme::RSI);
        let mut previous: Option<Pos2> = None;
        for (index, value) in values.iter().enumerate() {
            let Some(value) = value else { continue };
            let point = Pos2::new(x_for(index), y_for(*value));
            if let Some(previous) = previous {
                painter.line_segment([previous, point], stroke);
            }
            previous = Some(point);
        }
    }

    /// Labelled up/down triangles at confirmed Supertrend regime changes. Each marker (triangle
    /// plus "Bullish"/"Bearish" pill) is clamped inside the plot so a flip at a price extreme
    /// stays readable.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_trend_flips(
        &self,
        painter: &egui::Painter,
        plot: Rect,
        x_for: &dyn Fn(usize) -> f32,
        scale: &PriceScale,
        candles: &[Kline],
        flips: &[Option<bool>],
        colors: BarColors,
    ) {
        let half = TREND_FLIP_MARKER_SIZE / 2.0;
        for (index, flip) in flips.iter().enumerate() {
            let Some(bullish) = *flip else { continue };
            let Some(candle) = candles.get(index) else {
                continue;
            };
            let x = x_for(index);
            let color = colors.side(bullish);
            let galley = painter.layout_no_wrap(
                if bullish {
                    tr!("Bullish")
                } else {
                    tr!("Bearish")
                }
                .to_owned(),
                FontId::proportional(TREND_FLIP_LABEL_FONT_SIZE),
                Color32::WHITE,
            );
            let label_size = galley.size() + TREND_FLIP_LABEL_PAD * 2.0;
            let group_height = TREND_FLIP_MARKER_SIZE + TREND_FLIP_LABEL_GAP + label_size.y;
            let price_y = scale.y(if bullish { candle.low } else { candle.high });
            let raw_center = if bullish {
                price_y + TREND_FLIP_MARKER_GAP + group_height / 2.0
            } else {
                price_y - TREND_FLIP_MARKER_GAP - group_height / 2.0
            };
            let (Some(group_center), Some(label_center_x)) = (
                contained_center(raw_center, plot.top(), plot.bottom(), group_height),
                contained_center(x, plot.left(), plot.right(), label_size.x),
            ) else {
                continue;
            };
            // The triangle sits on the candle's side of the group, the label beyond it.
            let side = if bullish { 1.0 } else { -1.0 };
            let triangle_y = group_center - side * (group_height - TREND_FLIP_MARKER_SIZE) / 2.0;
            let label_y = group_center + side * (group_height - label_size.y) / 2.0;
            let points = if bullish {
                vec![
                    Pos2::new(x, triangle_y - half),
                    Pos2::new(x - half, triangle_y + half),
                    Pos2::new(x + half, triangle_y + half),
                ]
            } else {
                vec![
                    Pos2::new(x, triangle_y + half),
                    Pos2::new(x - half, triangle_y - half),
                    Pos2::new(x + half, triangle_y - half),
                ]
            };
            painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));

            let pill = Rect::from_center_size(Pos2::new(label_center_x, label_y), label_size);
            painter.rect_filled(pill, label_size.y / 2.0, color);
            painter.galley(pill.min + TREND_FLIP_LABEL_PAD, galley, Color32::WHITE);
        }
    }

    /// The last price: a dotted line across the plot and a tag on the axis, which carries the
    /// time the forming bar has left on a second row when there is a `countdown`. Returns where
    /// the tag stands, so what else sits on the axis keeps clear of it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_last_price(
        &self,
        painter: &egui::Painter,
        plot: Rect,
        rect: Rect,
        scale: &PriceScale,
        candles: &[Kline],
        constructed_last: Option<&Kline>,
        countdown: Option<Countdown>,
        style: &CanvasStyle,
        colors: BarColors,
    ) -> Option<TagBand> {
        let half = style.tag_half_height();
        // A price-based chart's own last close is not what the market last traded at: it gets its
        // own dashed line and an outlined tag, and the solid tag stays the market's.
        if let Some(bar) = constructed_last {
            let y = scale.y(bar.close);
            if plot.y_range().contains(y) {
                let tint = theme::text_secondary();
                painter.extend(Shape::dashed_line(
                    &[Pos2::new(plot.left(), y), Pos2::new(plot.right(), y)],
                    Stroke::new(1.0, tint.gamma_multiply(0.7)),
                    3.0,
                    3.0,
                ));
                let tag = Rect::from_min_max(
                    Pos2::new(plot.right() + 3.0, y - half),
                    Pos2::new(rect.right() - 3.0, y + half),
                );
                painter.rect_stroke(tag, 3.0, Stroke::new(1.0, tint), StrokeKind::Inside);
                price_text::paint(
                    painter,
                    tag.center(),
                    Align2::CENTER_CENTER,
                    &scale.tag_label(self.price_format(), bar.close),
                    style.price_font(),
                    tint,
                );
            }
        }
        let last = candles.last()?;
        let y = scale.y(last.close);
        if !plot.y_range().contains(y) {
            return None;
        }
        let previous_close = candles
            .len()
            .checked_sub(2)
            .map(|before| candles[before].close);
        let color = colors.of(last, previous_close);
        // Dotted, so the line that follows the price reads apart from the grid and the drawings.
        canvas::horizontal(
            painter,
            (plot.left(), plot.right()),
            y,
            canvas::LineStyle {
                stroke: Stroke::new(1.0, color.gamma_multiply(0.65)),
                dash: crate::model::chart::kind::LineDash::Dotted,
            },
        );
        // The price stays on the line it is the price of; the countdown hangs under it, or over
        // it where the plot ends too soon for a second row. Both rows start at the same left edge,
        // the widest of the two centred in the tag.
        let pitch = countdown.map_or(0.0, |_| style.countdown_pitch());
        let below = y + half + pitch <= plot.bottom();
        let (top, bottom) = if below {
            (y - half, y + half + pitch)
        } else {
            (y - half - pitch, y + half)
        };
        let ink = on_color(color);
        let rows = [
            Some((scale.tag_label(self.price_format(), last.close), y)),
            countdown
                .map(|countdown| (countdown.text(), if below { y + pitch } else { y - pitch })),
        ];
        let laid_out: Vec<_> = rows
            .into_iter()
            .flatten()
            .map(|(text, row_y)| {
                (
                    price_text::PriceText::new(painter, &text, style.price_font(), ink),
                    row_y,
                    text,
                )
            })
            .collect();
        let font = style.price_font();
        // Measured by the rows' shapes, so the tag's edge holds still as the digits change.
        let width = laid_out.iter().fold(0.0f32, |widest, (_, _, row)| {
            let shape = price_text::widest_digits(painter, row, &font);
            let measured = price_text::PriceText::new(painter, &shape, font.clone(), ink);
            widest.max(measured.size().x)
        });
        // The axis is only as wide as its prices: a longer row (a countdown of hours) takes the
        // tag left over the plot instead of widening it.
        let left = (plot.right() + 3.0).min(rect.right() - 3.0 - width - 2.0 * TAG_PADDING);
        let tag = Rect::from_min_max(Pos2::new(left, top), Pos2::new(rect.right() - 3.0, bottom));
        painter.rect_filled(tag, 3.0, color);
        let shown = laid_out
            .iter()
            .fold(0.0f32, |widest, (text, _, _)| widest.max(text.size().x));
        let left = tag.center().x - shown / 2.0;
        for (text, row_y, _) in &laid_out {
            text.paint(painter, Align2::LEFT_CENTER, Pos2::new(left, *row_y));
        }
        if self.session_tag(last.open_time) == Some("Overnight") {
            // A data tag, so snapshots carry it too. It sits against the axis, left of the price.
            let galley =
                painter.layout_no_wrap("Overnight".to_owned(), style.price_font(), Color32::WHITE);
            let size = galley.size() + Vec2::new(8.0, 0.0);
            let pill = Rect::from_min_size(
                Pos2::new(plot.right().min(tag.left() - 3.0) - size.x - 3.0, tag.center().y - half),
                Vec2::new(size.x, 2.0 * half),
            );
            painter.rect_filled(pill, 3.0, canvas::ExtendedTint::overnight_tag());
            painter.galley(
                Pos2::new(pill.left() + 4.0, pill.center().y - galley.size().y / 2.0),
                galley,
                Color32::WHITE,
            );
        }
        Some(TagBand {
            top,
            bottom,
            left: tag.left(),
        })
    }

    /// The "D" beside the last price's `tag`, on the line at `y`: the price is published late.
    pub(super) fn paint_delay_chip(
        painter: &egui::Painter,
        tag: TagBand,
        y: f32,
        style: &CanvasStyle,
    ) {
        let half = style.tag_half_height();
        let ink = on_color(theme::ORANGE);
        let letter = painter.layout_no_wrap(
            crate::model::labels::delay_badge().to_owned(),
            style.price_font(),
            ink,
        );
        let chip = Rect::from_min_max(
            Pos2::new(tag.left - letter.size().x - 10.0, y - half),
            Pos2::new(tag.left - 2.0, y + half),
        );
        painter.rect_filled(chip, 3.0, theme::ORANGE);
        painter.galley(chip.center() - letter.size() / 2.0, letter, ink);
    }

    /// The dotted line of a pre or post market price, in the session's colour. Returns the tag
    /// it wants on the axis, which is placed with the others ([`Self::paint_overlay_tags`]).
    pub(super) fn draw_extended_line(
        &self,
        painter: &egui::Painter,
        plot: Rect,
        scale: &PriceScale,
        extended: Option<ExtendedQuote>,
    ) -> Option<SessionTag> {
        let extended = extended?;
        let y = scale.y(extended.price);
        if !plot.y_range().contains(y) {
            return None;
        }
        let color = theme::extended_session(extended.session);
        canvas::horizontal(
            painter,
            (plot.left(), plot.right()),
            y,
            canvas::LineStyle {
                stroke: Stroke::new(1.0, color.gamma_multiply(0.65)),
                dash: crate::model::chart::kind::LineDash::Dotted,
            },
        );
        Some(SessionTag {
            y,
            color,
            price: scale.tag_label(self.price_format(), extended.price),
            name: match extended.session {
                ExtendedSession::Pre => tr_c!("pre-market price tag", "Pre"),
                ExtendedSession::Post => tr_c!("post-market price tag", "Post"),
            },
        })
    }

    /// A bar's time as the chart writes it: to the second on a candle shorter than a minute.
    pub(super) fn time_text(&self, epoch_ms: i64) -> String {
        let is_calendar = self.timeframe.is_some_and(|tf| !tf.is_intraday());
        if is_calendar {
            format::timestamp(epoch_ms)
        } else {
            let offset_secs = crate::model::timezone::effective_offset_secs(epoch_ms);
            if self.shows_seconds() {
                format::timestamp_seconds_with_offset(epoch_ms, offset_secs)
            } else {
                format::timestamp_with_offset(epoch_ms, offset_secs)
            }
        }
    }

    /// Whether the candles are shorter than a minute, so times carry their seconds.
    pub(super) fn shows_seconds(&self) -> bool {
        self.timeframe.is_some_and(Timeframe::is_subminute)
    }

    /// The time labels, on the bars the vertical grid stands on: the heaviest on screen bold.
    pub(super) fn draw_time_axis(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        labels: &[TimeLabel],
        x_for: &dyn Fn(usize) -> f32,
        plot_right: f32,
        style: &CanvasStyle,
    ) {
        let y = rect.bottom() - style.time_axis_height() / 2.0;
        for label in labels {
            let x = x_for(label.index);
            // A label that would hang over the plot's right edge waits for the chart to move, as a
            // price label does at the plot's top and bottom: it would run into the price axis and
            // the scale button in the corner. So does one cut by the left edge.
            let text = price_text::PriceText::weighted(
                painter,
                &label.text,
                style.time_font(),
                style.text_color,
                label.bold,
            );
            let half = text.size().x / 2.0;
            if x + half > plot_right || x - half < rect.left() {
                continue;
            }
            text.paint(painter, Align2::CENTER_CENTER, Pos2::new(x, y));
        }
    }
}

const TREND_FLIP_MARKER_SIZE: f32 = 7.0;
const TREND_FLIP_MARKER_GAP: f32 = 4.0;
const TREND_FLIP_LABEL_FONT_SIZE: f32 = 10.5;
const TREND_FLIP_LABEL_PAD: Vec2 = Vec2::new(5.0, 2.0);
const TREND_FLIP_LABEL_GAP: f32 = 2.0;

/// `center` moved so an item `length` long stays within `lower..=upper`, or `None` when it does
/// not fit at all.
pub(super) fn contained_center(center: f32, lower: f32, upper: f32, length: f32) -> Option<f32> {
    let (low, high) = (lower + length / 2.0, upper - length / 2.0);
    (length >= 0.0 && low <= high).then(|| center.clamp(low, high))
}

/// The fill of a Volume bar: the chosen colour as given, else the chart's up or down colour at
/// the default translucency.
pub(super) fn volume_bar_color(
    growing: bool,
    settings: &VolumeSettings,
    bullish: Color32,
    bearish: Color32,
) -> Color32 {
    let custom = if growing {
        settings.growing
    } else {
        settings.falling
    };
    match custom {
        Some([r, g, b, a]) => Color32::from_rgba_unmultiplied(r, g, b, a),
        None => theme::with_alpha_byte(if growing { bullish } else { bearish }, 89),
    }
}

/// The Volume moving average as runs of points in the volume band (the bars' own scale: the
/// band is the bottom 22% of `plot`, `peak` its full height).
pub(super) fn volume_ma_runs(
    values: &[Option<f64>],
    x_for: &dyn Fn(usize) -> f32,
    plot: Rect,
    peak: f64,
) -> Vec<Vec<Pos2>> {
    let mut runs: Vec<Vec<Pos2>> = vec![Vec::new()];
    for (index, value) in values.iter().enumerate() {
        match value {
            Some(value) if peak > 0.0 => {
                let height = plot.height() * 0.22 * (value / peak) as f32;
                runs.last_mut()
                    .expect("a run")
                    .push(Pos2::new(x_for(index), plot.bottom() - height));
            }
            _ => runs.push(Vec::new()),
        }
    }
    runs.retain(|run| run.len() > 1);
    runs
}

#[cfg(test)]
mod volume_tests {
    use super::*;

    #[test]
    fn default_colours_stay_translucent_and_custom_ones_are_as_given() {
        let (up, down) = (Color32::GREEN, Color32::RED);
        let mut settings = VolumeSettings::default();
        assert_eq!(volume_bar_color(true, &settings, up, down).a(), 89);
        assert_ne!(
            volume_bar_color(false, &settings, up, down),
            volume_bar_color(true, &settings, up, down)
        );
        settings.growing = Some([1, 2, 3, 250]);
        let custom = volume_bar_color(true, &settings, up, down);
        assert_eq!(
            (custom.r(), custom.g(), custom.b(), custom.a()),
            (1, 2, 3, 250)
        );
        assert_eq!(volume_bar_color(false, &settings, up, down).a(), 89);
    }

    #[test]
    fn the_average_shares_the_bars_scale() {
        let plot = Rect::from_min_size(Pos2::ZERO, Vec2::new(100.0, 100.0));
        let x_for = |index: usize| index as f32 * 10.0;
        let runs = volume_ma_runs(&[None, Some(50.0), Some(100.0)], &x_for, plot, 100.0);
        assert_eq!(runs.len(), 1);
        // A value at the peak reaches the top of the band (22% of the plot).
        assert!((runs[0][1].y - 78.0).abs() < 1e-3);
        assert!((runs[0][0].y - 89.0).abs() < 1e-3);
    }
}
