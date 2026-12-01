//! The last value of each indicator plot as a coloured tag on its value axis (TradingView's
//! "Indicators and financials value labels"), and optionally the plot's name beside it ("name
//! labels"). An overlay indicator's tags sit on the price axis, a pane indicator's on its pane's.
//!
//! Which plots are tagged and with what is decided here from the script's output alone; the
//! caller maps values to the axis it draws on, so a tag reads as that axis does.

use super::overlays::{on_color, spread};
use crate::model::indicators::LatestReadings;
use crate::pine::compiler::program::VisualOutput;
use crate::pine::outputs::{DISPLAY_PANE, DISPLAY_PRICE_SCALE};
use crate::ui::chart::canvas::CanvasStyle;
use crate::ui::chart::price_text;
use crate::ui::pine::geometry::rgba;
use crate::ui::theme;
use eframe::egui::{Align2, Color32, Painter, Pos2, Rect};

/// One plot's tag: the plot's last value, the colour it has there and the name it goes by.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct PlotTag {
    pub value: f64,
    pub color: Color32,
    pub name: String,
}

/// The texts of a tag once placed: the value, and the name (empty when there is none).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct TagText {
    pub value: String,
    pub name: String,
}

/// The tags of a script's plots. A plot is left out when the user hid it, when it is not shown on
/// the price scale (`display`), when it has no value at all, or when its colour is clear. The value
/// is the latest bar's, or the latest one the plot has when that bar's is `na`. Horizontal lines
/// and fills have no plot, so they get none. `indicator` is the name the tag shows; the plot's
/// own title follows it when the script has more than one tagged plot.
pub(super) fn plot_tags(pine: &VisualOutput, indicator: &str) -> Vec<PlotTag> {
    let tagged: Vec<_> = pine
        .plots
        .iter()
        .filter(|plot| plot.display & DISPLAY_PANE != 0 && plot.display & DISPLAY_PRICE_SCALE != 0)
        .filter_map(|plot| {
            let (index, value) = plot
                .values
                .iter()
                .enumerate()
                .rev()
                .find_map(|(index, value)| value.filter(|v| v.is_finite()).map(|v| (index, v)))?;
            let color = plot
                .colors
                .get(index)
                .copied()
                .flatten()
                .unwrap_or(plot.color);
            (color & 0xFF != 0).then_some((plot, value, rgba(color)))
        })
        .collect();
    let several = tagged.len() > 1;
    tagged
        .into_iter()
        .map(|(plot, value, color)| {
            let color = Color32::from_rgb(color.r(), color.g(), color.b());
            let title = plot.title.as_deref().filter(|title| !title.is_empty());
            let name = match (indicator.is_empty(), title) {
                (false, Some(title)) if several => format!("{indicator} · {title}"),
                (false, _) => indicator.to_owned(),
                (true, Some(title)) => title.to_owned(),
                (true, None) => String::new(),
            };
            PlotTag { value, color, name }
        })
        .collect()
}

/// The tags of the built-in indicators: the price tags (EMA, the three Bollinger bands) and the RSI
/// tag, which goes at the RSI line's height rather than on the price scale.
pub(super) fn builtin_tags(readings: &LatestReadings) -> (Vec<PlotTag>, Option<PlotTag>) {
    let tag = |value: f64, color: Color32, name: &str| PlotTag {
        value,
        color,
        name: name.to_owned(),
    };
    let mut prices = Vec::new();
    if let Some(ema) = readings.ema {
        prices.push(tag(ema, theme::EMA, "EMA"));
    }
    if let Some([upper, basis, lower]) = readings.bollinger {
        prices.push(tag(upper, theme::BOLLINGER, "BB · Upper"));
        prices.push(tag(basis, theme::BOLLINGER, "BB · Basis"));
        prices.push(tag(lower, theme::BOLLINGER, "BB · Lower"));
    }
    (prices, readings.rsi.map(|rsi| tag(rsi, theme::RSI, "RSI")))
}

/// The text of the RSI tag: the reading.
pub(super) fn rsi_text(reading: f64) -> String {
    format!("{reading:.2}")
}

/// The height of an RSI reading in the plot, where `draw_rsi` puts its line.
pub(super) fn rsi_y(plot: Rect, reading: f64) -> f32 {
    plot.bottom() - (reading as f32 / 100.0) * plot.height() * 0.28
}

/// The tags that fall in `bounds`, as `(y, fill, texts)`: `y_of` puts a value on the axis and
/// `text_of` writes it as the axis does.
pub(super) fn placed(
    tags: &[PlotTag],
    bounds: Rect,
    y_of: &dyn Fn(f64) -> f32,
    text_of: &dyn Fn(f64) -> String,
) -> Vec<(f32, Color32, TagText)> {
    tags.iter()
        .filter_map(|tag| {
            let y = y_of(tag.value);
            (y.is_finite() && bounds.y_range().contains(y)).then(|| {
                (
                    y,
                    tag.color,
                    TagText {
                        value: text_of(tag.value),
                        name: tag.name.clone(),
                    },
                )
            })
        })
        .collect()
}

/// Paints the tags: a value tag on the axis (from `plot.right()` to `axis_right`) when value
/// labels are on, and a name tag just left of it, inside the plot, when name labels are on.
pub(super) fn paint(
    painter: &Painter,
    plot: Rect,
    axis_right: f32,
    style: &CanvasStyle,
    tags: Vec<(f32, Color32, TagText)>,
) {
    let (values, names) = (style.indicator_value_labels, style.indicator_name_labels);
    if !(values || names) {
        return;
    }
    let half = style.tag_half_height();
    // A plot shorter than a tag has no room to put one in.
    if plot.height() < 2.0 * half {
        return;
    }
    for (y, fill, text) in spread(tags, half, plot, None) {
        let ink = on_color(fill);
        if values {
            let tag = Rect::from_min_max(
                Pos2::new(plot.right() + 3.0, y - half),
                Pos2::new(axis_right - 3.0, y + half),
            );
            painter.rect_filled(tag, 3.0, fill);
            price_text::paint(
                painter,
                tag.center(),
                Align2::CENTER_CENTER,
                &text.value,
                style.price_font(),
                ink,
            );
        }
        if names && !text.name.is_empty() {
            let galley = painter.layout_no_wrap(text.name.clone(), style.price_font(), ink);
            let right = if values {
                plot.right() + 3.0
            } else {
                plot.right()
            };
            let tag = Rect::from_min_max(
                Pos2::new(right - galley.size().x - 10.0, y - half),
                Pos2::new(right, y + half),
            );
            painter.rect_filled(tag, 3.0, fill);
            price_text::paint(
                painter,
                tag.center(),
                Align2::CENTER_CENTER,
                &text.name,
                style.price_font(),
                ink,
            );
        }
    }
}
