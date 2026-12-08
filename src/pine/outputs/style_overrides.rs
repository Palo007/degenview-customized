//! Per-instance style overrides: a typed view over a chart script's `styleOverrides` dictionary,
//! ported from `View/PineStyleOverrides.swift` + `View/PineStyleRow.swift`. Pure — no AppKit or UI.
//!
//! Keys are `"<kind>.<siteId>.<attribute>"`. `visible` is stored only as `"false"`, `color` as an
//! 8-digit RRGGBBAA hex string and `width` as an integer. A missing key means "as the script has
//! it", and a key that matches no output is ignored.

use super::plot_kind::{PlotKind, line_style_from_raw};
use super::{ColorOutput, DISPLAY_PANE, DISPLAY_STATUS_LINE, LineStyle, MarkerKind};
use crate::pine::compiler::program::VisualOutput;
use std::collections::HashMap;

/// The kinds of script output the Style section lists.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum StyleKind {
    #[default]
    Plot,
    Hline,
    Fill,
    Marker,
    Candle,
    /// The wick of a `plotcandle()`'s candles.
    CandleWick,
    /// The border of a `plotcandle()`'s candles.
    CandleBorder,
    Bgcolor,
    Barcolor,
}

impl StyleKind {
    pub fn raw_value(self) -> &'static str {
        match self {
            Self::Plot => "plot",
            Self::Hline => "hline",
            Self::Fill => "fill",
            Self::Marker => "marker",
            Self::Candle => "candle",
            Self::CandleWick => "candlewick",
            Self::CandleBorder => "candleborder",
            Self::Bgcolor => "bgcolor",
            Self::Barcolor => "barcolor",
        }
    }
}

/// What a user can change about one output.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum StyleAttribute {
    Visible,
    Color,
    Width,
    /// `solid`, `dashed` or `dotted`.
    LineStyle,
    /// A [`PlotKind`]'s raw name.
    PlotType,
    /// `true` or `false`: the dotted line across the chart at the last value.
    PriceLine,
    /// `true` or `false`: circles and crosses are joined by a line.
    Join,
}

impl StyleAttribute {
    pub fn raw_value(self) -> &'static str {
        match self {
            Self::Visible => "visible",
            Self::Color => "color",
            Self::Width => "width",
            Self::LineStyle => "linestyle",
            Self::PlotType => "plotstyle",
            Self::PriceLine => "priceline",
            Self::Join => "join",
        }
    }
}

/// A typed view over a chart script's style-override dictionary.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct StyleOverrides {
    raw: HashMap<String, String>,
}

impl StyleOverrides {
    pub fn new(raw: HashMap<String, String>) -> Self {
        Self { raw }
    }

    pub fn key(kind: StyleKind, id: usize, attribute: StyleAttribute) -> String {
        format!("{}.{}.{}", kind.raw_value(), id, attribute.raw_value())
    }

    pub fn is_hidden(&self, kind: StyleKind, id: usize) -> bool {
        self.raw
            .get(&Self::key(kind, id, StyleAttribute::Visible))
            .is_some_and(|value| value == "false")
    }

    pub fn color(&self, kind: StyleKind, id: usize) -> Option<u32> {
        self.raw
            .get(&Self::key(kind, id, StyleAttribute::Color))
            .and_then(|value| u32::from_str_radix(value, 16).ok())
    }

    pub fn width(&self, kind: StyleKind, id: usize) -> Option<usize> {
        self.raw
            .get(&Self::key(kind, id, StyleAttribute::Width))
            .and_then(|value| value.parse::<usize>().ok())
            .map(|width| width.clamp(1, 20))
    }

    pub fn line_style(&self, kind: StyleKind, id: usize) -> Option<LineStyle> {
        self.raw
            .get(&Self::key(kind, id, StyleAttribute::LineStyle))
            .and_then(|value| line_style_from_raw(value))
    }

    pub fn plot_kind(&self, id: usize) -> Option<PlotKind> {
        self.raw
            .get(&Self::key(StyleKind::Plot, id, StyleAttribute::PlotType))
            .and_then(|value| PlotKind::from_raw(value))
    }

    pub fn price_line(&self, id: usize) -> Option<bool> {
        self.raw
            .get(&Self::key(StyleKind::Plot, id, StyleAttribute::PriceLine))
            .and_then(|value| value.parse::<bool>().ok())
    }

    pub fn join(&self, id: usize) -> Option<bool> {
        self.raw
            .get(&Self::key(StyleKind::Plot, id, StyleAttribute::Join))
            .and_then(|value| value.parse::<bool>().ok())
    }

    /// The plot type `row` shows: the user's, else the script's.
    pub fn row_kind(&self, row: &StyleRow) -> Option<PlotKind> {
        self.plot_kind(row.output_id)
            .filter(|_| row.kind == StyleKind::Plot)
            .or(row.default_kind)
    }

    /// The line width `row` shows: the user's, else the script's.
    pub fn row_width(&self, row: &StyleRow) -> Option<usize> {
        self.width(row.kind, row.output_id).or(row.default_width)
    }

    /// The line style `row` shows: the user's, else the script's.
    pub fn row_line_style(&self, row: &StyleRow) -> Option<LineStyle> {
        self.line_style(row.kind, row.output_id)
            .or(row.default_line_style)
    }

    /// Whether `row` shows a price line: the user's choice, else the script's.
    pub fn row_price_line(&self, row: &StyleRow) -> Option<bool> {
        self.price_line(row.output_id)
            .filter(|_| row.kind == StyleKind::Plot)
            .or(row.default_price_line)
    }

    /// Whether `row` joins its circles or crosses: the user's choice, else the script's.
    pub fn row_join(&self, row: &StyleRow) -> Option<bool> {
        self.join(row.output_id)
            .filter(|_| row.kind == StyleKind::Plot)
            .or(row.default_join)
    }

    /// `raw` with one attribute set, or removed when `value` is `None`.
    pub fn setting(
        mut raw: HashMap<String, String>,
        kind: StyleKind,
        id: usize,
        attribute: StyleAttribute,
        value: Option<String>,
    ) -> HashMap<String, String> {
        let key = Self::key(kind, id, attribute);
        match value {
            Some(value) => {
                raw.insert(key, value);
            }
            None => {
                raw.remove(&key);
            }
        }
        raw
    }

    /// Whether the user changed anything about `row`.
    pub fn has_changes(&self, row: &StyleRow) -> bool {
        let prefix = row.id() + ".";
        self.raw.keys().any(|key| key.starts_with(&prefix))
    }

    /// `raw` without any choice about `row`.
    pub fn cleared(raw: HashMap<String, String>, row: &StyleRow) -> HashMap<String, String> {
        let prefix = row.id() + ".";
        raw.into_iter()
            .filter(|(key, _)| !key.starts_with(&prefix))
            .collect()
    }

    /// An RRGGBBAA color as an 8-digit hex string.
    pub fn hex(rgba: u32) -> String {
        format!("{rgba:08X}")
    }

    /// The overrides that still belong to one of `rows`; the rest are left over from an edited
    /// script.
    pub fn pruned(raw: HashMap<String, String>, rows: &[StyleRow]) -> HashMap<String, String> {
        let prefixes: Vec<String> = rows.iter().map(|row| row.id() + ".").collect();
        raw.into_iter()
            .filter(|(key, _)| prefixes.iter().any(|prefix| key.starts_with(prefix)))
            .collect()
    }

    /// `output` with the user's style choices applied. A hidden plot, hline, marker or candle stays
    /// in the output with its pane display cleared, because a `fill()` may still span a hidden plot
    /// or hline; the other kinds are dropped.
    pub fn apply(&self, output: &VisualOutput) -> VisualOutput {
        if self.raw.is_empty() {
            return output.clone();
        }
        let mut result = output.clone();

        for plot in &mut result.plots {
            if self.is_hidden(StyleKind::Plot, plot.id) {
                // A plot switched off is gone from the legend too.
                plot.display &= !(DISPLAY_PANE | DISPLAY_STATUS_LINE);
            }
            if let Some(override_color) = self.color(StyleKind::Plot, plot.id) {
                plot.color = recolored(plot.color, override_color);
                plot.colors = plot
                    .colors
                    .iter()
                    .map(|color| recolored_optional(*color, override_color))
                    .collect();
            }
            if let Some(width) = self.width(StyleKind::Plot, plot.id) {
                plot.line_width = width;
            }
            if let Some(kind) = self.plot_kind(plot.id) {
                (plot.style, plot.breaks) = kind.parts();
            }
            if let Some(line_style) = self.line_style(StyleKind::Plot, plot.id) {
                plot.line_style = line_style;
            }
            if let Some(track) = self.price_line(plot.id) {
                plot.track_price = track;
            }
            if let Some(join) = self.join(plot.id) {
                plot.join = join;
            }
        }

        for line in &mut result.hlines {
            if self.is_hidden(StyleKind::Hline, line.id) {
                line.display &= !DISPLAY_PANE;
            }
            if let Some(color) = self.color(StyleKind::Hline, line.id) {
                line.color = color;
            }
            if let Some(width) = self.width(StyleKind::Hline, line.id) {
                line.width = width;
            }
            if let Some(line_style) = self.line_style(StyleKind::Hline, line.id) {
                line.style = line_style;
            }
        }

        result
            .fills
            .retain(|fill| !self.is_hidden(StyleKind::Fill, fill.id));
        for fill in &mut result.fills {
            if let Some(override_color) = self.color(StyleKind::Fill, fill.id) {
                fill.colors = fill
                    .colors
                    .iter()
                    .map(|color| recolored_optional(*color, override_color))
                    .collect();
            }
        }

        for marker in &mut result.markers {
            if self.is_hidden(StyleKind::Marker, marker.id) {
                marker.display &= !DISPLAY_PANE;
            }
            if let Some(override_color) = self.color(StyleKind::Marker, marker.id) {
                marker.color = recolored(marker.color, override_color);
                marker.colors = marker
                    .colors
                    .iter()
                    .map(|color| recolored_optional(*color, override_color))
                    .collect();
            }
        }

        for candle in &mut result.candles {
            if self.is_hidden(StyleKind::Candle, candle.id) {
                candle.display &= !(DISPLAY_PANE | DISPLAY_STATUS_LINE);
            }
            let body = self.color(StyleKind::Candle, candle.id);
            let wick = self.color(StyleKind::CandleWick, candle.id);
            let border = self.color(StyleKind::CandleBorder, candle.id);
            let hide_wick = self.is_hidden(StyleKind::CandleWick, candle.id);
            let hide_border = self.is_hidden(StyleKind::CandleBorder, candle.id);
            for bar in candle.bars.iter_mut().flatten() {
                if let Some(color) = body {
                    bar.color = recolored_optional(bar.color, color);
                }
                // A conventional bar is one colour: recolouring it recolours all of it.
                let wick = if candle.bar_style { body } else { wick };
                let border = if candle.bar_style { body } else { border };
                if let Some(color) = wick {
                    bar.wick_color = recolored_optional(bar.wick_color, color);
                }
                if let Some(color) = border {
                    bar.border_color = recolored_optional(bar.border_color, color);
                }
                if hide_wick && !candle.bar_style {
                    bar.wick_color = None;
                }
                if hide_border && !candle.bar_style {
                    bar.border_color = None;
                }
            }
        }

        result.backgrounds = styled(result.backgrounds, StyleKind::Bgcolor, self);
        result.bar_colors = styled(result.bar_colors, StyleKind::Barcolor, self);
        result
    }
}

/// One line of the Style section: a script output the user can hide, recolor or thicken.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct StyleRow {
    pub kind: StyleKind,
    pub output_id: usize,
    pub title: String,
    /// The script's color when it is one fixed color; `None` when the script varies it per bar.
    pub default_color: Option<u32>,
    /// The script's line width: every plot and hline has one; the UI shows it when the effective
    /// type draws a line (`PlotKind::has_width`).
    pub default_width: Option<usize>,
    /// The plot's type (plots only).
    pub default_kind: Option<PlotKind>,
    /// The plot's or hline's line style (plots and hlines).
    pub default_line_style: Option<LineStyle>,
    /// Whether the plot draws a price line (plots only).
    pub default_price_line: Option<bool>,
    /// Whether the plot joins its circles or crosses with a line (plots only).
    pub default_join: Option<bool>,
}

impl StyleRow {
    /// The key prefix shared by this row's overrides.
    pub fn id(&self) -> String {
        format!("{}.{}", self.kind.raw_value(), self.output_id)
    }
}

/// Every output of `output` a user can style, in the order the script made them. Outputs the script
/// itself keeps off the pane (`display.none`) are left out.
pub fn style_rows(output: &VisualOutput) -> Vec<StyleRow> {
    let mut rows = Vec::new();
    let mut counts: HashMap<StyleKind, usize> = HashMap::new();

    for plot in &output.plots {
        if plot.display & DISPLAY_PANE != 0 {
            push_row(
                &mut rows,
                &mut counts,
                StyleKind::Plot,
                plot.id,
                plot.title.as_deref(),
                "Plot",
                fixed_color(&plot.colors),
                Some(plot.line_width),
            );
            if let Some(row) = rows.last_mut() {
                row.default_kind = Some(PlotKind::of(plot.style, plot.breaks));
                row.default_line_style = Some(plot.line_style);
                row.default_price_line = Some(plot.track_price);
                row.default_join = Some(plot.join);
            }
        }
    }
    for line in output
        .hlines
        .iter()
        .filter(|l| l.display & DISPLAY_PANE != 0)
    {
        push_row(
            &mut rows,
            &mut counts,
            StyleKind::Hline,
            line.id,
            line.title.as_deref(),
            "Level",
            Some(line.color),
            Some(line.width),
        );
        if let Some(row) = rows.last_mut() {
            row.default_line_style = Some(line.style);
        }
    }
    for fill in &output.fills {
        let color = if fill.gradients.iter().any(Option::is_some) {
            None
        } else {
            fixed_color(&fill.colors)
        };
        push_row(
            &mut rows,
            &mut counts,
            StyleKind::Fill,
            fill.id,
            fill.title.as_deref(),
            "Fill",
            color,
            None,
        );
    }
    for marker in &output.markers {
        if marker.display & DISPLAY_PANE != 0 {
            let fallback = if marker.kind == MarkerKind::Shape {
                "Shape"
            } else {
                "Character"
            };
            push_row(
                &mut rows,
                &mut counts,
                StyleKind::Marker,
                marker.id,
                marker.title.as_deref(),
                fallback,
                fixed_color(&marker.colors),
                None,
            );
        }
    }
    for candle in &output.candles {
        if candle.display & DISPLAY_PANE != 0 && candle.editable {
            let fixed = |pick: fn(&super::CandleBar) -> Option<u32>| {
                let colors: Vec<Option<u32>> = candle.bars.iter().flatten().map(pick).collect();
                fixed_color(&colors)
            };
            push_row(
                &mut rows,
                &mut counts,
                StyleKind::Candle,
                candle.id,
                candle.title.as_deref(),
                if candle.bar_style { "Bars" } else { "Candles" },
                fixed(|bar| bar.color),
                None,
            );
            // A candle has a wick and a border of its own to restyle; a bar does not.
            if !candle.bar_style {
                for (kind, suffix, pick) in [
                    (
                        StyleKind::CandleWick,
                        "wick",
                        (|bar: &super::CandleBar| bar.wick_color)
                            as fn(&super::CandleBar) -> Option<u32>,
                    ),
                    (
                        StyleKind::CandleBorder,
                        "border",
                        |bar: &super::CandleBar| bar.border_color,
                    ),
                ] {
                    let title = candle
                        .title
                        .as_deref()
                        .filter(|title| !title.is_empty())
                        .map(|title| format!("{title} {suffix}"));
                    push_row(
                        &mut rows,
                        &mut counts,
                        kind,
                        candle.id,
                        title.as_deref(),
                        if suffix == "wick" {
                            "Candle Wick"
                        } else {
                            "Candle Border"
                        },
                        fixed(pick),
                        None,
                    );
                }
            }
        }
    }
    for background in &output.backgrounds {
        push_row(
            &mut rows,
            &mut counts,
            StyleKind::Bgcolor,
            background.id,
            background.title.as_deref(),
            "Background",
            fixed_color(&background.colors),
            None,
        );
    }
    for bar_color in &output.bar_colors {
        push_row(
            &mut rows,
            &mut counts,
            StyleKind::Barcolor,
            bar_color.id,
            bar_color.title.as_deref(),
            "Bar Color",
            fixed_color(&bar_color.colors),
            None,
        );
    }

    rows.sort_by_key(|row| (row.output_id, row.kind.raw_value()));
    rows
}

#[allow(clippy::too_many_arguments)]
fn push_row(
    rows: &mut Vec<StyleRow>,
    counts: &mut HashMap<StyleKind, usize>,
    kind: StyleKind,
    id: usize,
    title: Option<&str>,
    fallback: &str,
    color: Option<u32>,
    width: Option<usize>,
) {
    let count = counts.entry(kind).or_insert(0);
    *count += 1;
    let title = match title.filter(|title| !title.is_empty()) {
        Some(title) => title.to_owned(),
        None => format!("{fallback} {}", *count),
    };
    rows.push(StyleRow {
        kind,
        output_id: id,
        title,
        default_color: color,
        default_width: width,
        ..StyleRow::default()
    });
}

/// The one color every visible bar uses, or `None` when the script varies it (or never shows one).
fn fixed_color(colors: &[Option<u32>]) -> Option<u32> {
    let mut visible: Vec<u32> = colors
        .iter()
        .flatten()
        .copied()
        .filter(|color| color & 0xFF != 0)
        .collect();
    visible.sort_unstable();
    visible.dedup();
    (visible.len() == 1).then(|| visible[0])
}

/// A color the user picked replaces a visible one; `na` (nil) and fully transparent stay as they are.
fn recolored_optional(color: Option<u32>, to: u32) -> Option<u32> {
    match color {
        Some(color) if color & 0xFF != 0 => Some(to),
        other => other,
    }
}

fn recolored(color: u32, to: u32) -> u32 {
    if color & 0xFF != 0 { to } else { color }
}

fn styled(outputs: Vec<ColorOutput>, kind: StyleKind, style: &StyleOverrides) -> Vec<ColorOutput> {
    outputs
        .into_iter()
        .filter(|output| !style.is_hidden(kind, output.id))
        .map(|mut output| {
            if let Some(override_color) = style.color(kind, output.id) {
                output.colors = output
                    .colors
                    .iter()
                    .map(|color| recolored_optional(*color, override_color))
                    .collect();
            }
            output
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pine::outputs::{DISPLAY_ALL, HorizontalLine, LineStyle, PlotOutput};
    use std::collections::HashMap;

    fn plot(id: usize, color: u32) -> PlotOutput {
        PlotOutput {
            id,
            title: Some(format!("Plot {id}")),
            values: vec![Some(1.0)],
            color,
            line_width: 2,
            colors: vec![Some(color)],
            ..PlotOutput::default()
        }
    }

    #[test]
    fn apply_hides_recolors_and_thickens() {
        let mut output = VisualOutput::default();
        output.plots.push(plot(0, 0xFF0000FF));
        output.plots.push(plot(1, 0x00FF00FF));

        let raw = HashMap::from([
            (
                StyleOverrides::key(StyleKind::Plot, 0, StyleAttribute::Visible),
                "false".to_owned(),
            ),
            (
                StyleOverrides::key(StyleKind::Plot, 1, StyleAttribute::Color),
                "0000FFFF".to_owned(),
            ),
            (
                StyleOverrides::key(StyleKind::Plot, 1, StyleAttribute::Width),
                "6".to_owned(),
            ),
        ]);
        let applied = StyleOverrides::new(raw).apply(&output);

        assert_eq!(applied.plots[0].display & DISPLAY_PANE, 0);
        assert_eq!(applied.plots[1].color, 0x0000FFFF);
        assert_eq!(applied.plots[1].line_width, 6);
    }

    #[test]
    fn a_hidden_hline_stays_for_the_fill_that_spans_it() {
        let mut output = VisualOutput::default();
        output.hlines.push(HorizontalLine {
            id: 4,
            value: 80.0,
            color: 0xFF0000FF,
            title: None,
            style: LineStyle::Dashed,
            display: DISPLAY_ALL,
            width: 1,
        });
        let raw = HashMap::from([(
            StyleOverrides::key(StyleKind::Hline, 4, StyleAttribute::Visible),
            "false".to_owned(),
        )]);
        let applied = StyleOverrides::new(raw).apply(&output);

        assert_eq!(applied.hlines.len(), 1);
        assert_eq!(applied.hlines[0].display & DISPLAY_PANE, 0);
    }

    #[test]
    fn width_is_clamped() {
        let raw = HashMap::from([(
            StyleOverrides::key(StyleKind::Plot, 0, StyleAttribute::Width),
            "99".to_owned(),
        )]);
        let style = StyleOverrides::new(raw);
        assert_eq!(style.width(StyleKind::Plot, 0), Some(20));
    }

    #[test]
    fn style_rows_skip_hidden_plots() {
        let mut output = VisualOutput::default();
        output.plots.push(plot(0, 0xFF0000FF));
        output.plots[0].display = 0; // display.none
        output.plots.push(plot(1, 0x00FF00FF));

        let rows = style_rows(&output);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].output_id, 1);
        assert_eq!(rows[0].default_color, Some(0x00FF00FF));
    }

    fn set(
        raw: &mut HashMap<String, String>,
        kind: StyleKind,
        id: usize,
        a: StyleAttribute,
        v: &str,
    ) {
        raw.insert(StyleOverrides::key(kind, id, a), v.to_owned());
    }

    #[test]
    fn apply_sets_kind_breaks_line_style_and_price_line() {
        let mut output = VisualOutput::default();
        output.plots.push(plot(0, 0xFF0000FF));
        let mut raw = HashMap::new();
        set(
            &mut raw,
            StyleKind::Plot,
            0,
            StyleAttribute::PlotType,
            "areabr",
        );
        set(
            &mut raw,
            StyleKind::Plot,
            0,
            StyleAttribute::LineStyle,
            "dotted",
        );
        set(
            &mut raw,
            StyleKind::Plot,
            0,
            StyleAttribute::PriceLine,
            "true",
        );
        let applied = StyleOverrides::new(raw).apply(&output);
        let plot = &applied.plots[0];
        assert_eq!(
            (plot.style, plot.breaks),
            (crate::pine::outputs::PlotStyle::Area, true)
        );
        assert_eq!(plot.line_style, LineStyle::Dotted);
        assert!(plot.track_price);
    }

    #[test]
    fn an_hline_takes_width_and_line_style() {
        let mut output = VisualOutput::default();
        output
            .hlines
            .push(crate::pine::outputs::HorizontalLine::default());
        let mut raw = HashMap::new();
        set(&mut raw, StyleKind::Hline, 0, StyleAttribute::Width, "3");
        set(
            &mut raw,
            StyleKind::Hline,
            0,
            StyleAttribute::LineStyle,
            "solid",
        );
        let applied = StyleOverrides::new(raw).apply(&output);
        assert_eq!(applied.hlines[0].width, 3);
        assert_eq!(applied.hlines[0].style, LineStyle::Solid);
    }

    #[test]
    fn unknown_values_are_ignored() {
        let mut output = VisualOutput::default();
        output.plots.push(plot(0, 0xFF0000FF));
        let mut raw = HashMap::new();
        set(
            &mut raw,
            StyleKind::Plot,
            0,
            StyleAttribute::PlotType,
            "zigzag",
        );
        set(
            &mut raw,
            StyleKind::Plot,
            0,
            StyleAttribute::LineStyle,
            "wavy",
        );
        set(
            &mut raw,
            StyleKind::Plot,
            0,
            StyleAttribute::PriceLine,
            "maybe",
        );
        let applied = StyleOverrides::new(raw).apply(&output);
        assert_eq!(applied.plots, output.plots);
    }

    #[test]
    fn join_round_trips_through_the_overrides_and_apply() {
        let mut output = VisualOutput::default();
        output.plots.push(plot(0, 0xFF0000FF));
        assert!(!output.plots[0].join);
        let mut raw = HashMap::new();
        set(&mut raw, StyleKind::Plot, 0, StyleAttribute::Join, "true");
        let overrides = StyleOverrides::new(raw);
        assert_eq!(overrides.join(0), Some(true));
        assert!(overrides.apply(&output).plots[0].join);
        let row = style_rows(&output).remove(0);
        assert_eq!(row.default_join, Some(false));
        assert_eq!(overrides.row_join(&row), Some(true));
        assert_eq!(StyleOverrides::default().row_join(&row), Some(false));
    }

    #[test]
    fn older_maps_without_new_keys_apply_as_before() {
        let mut output = VisualOutput::default();
        output.plots.push(plot(0, 0xFF0000FF));
        let mut raw = HashMap::new();
        set(
            &mut raw,
            StyleKind::Plot,
            0,
            StyleAttribute::Color,
            "0000FFFF",
        );
        let applied = StyleOverrides::new(raw).apply(&output);
        let plot = &applied.plots[0];
        assert_eq!(plot.color, 0x0000FFFF);
        assert_eq!(plot.style, output.plots[0].style);
        assert_eq!(plot.line_style, LineStyle::Solid);
        assert!(!plot.breaks && !plot.track_price);
    }

    #[test]
    fn style_rows_give_every_plot_its_width_and_kind() {
        let mut output = VisualOutput::default();
        let mut area = plot(0, 0xFF0000FF);
        area.style = crate::pine::outputs::PlotStyle::Area;
        area.breaks = true;
        area.track_price = true;
        output.plots.push(area);
        output.hlines.push(crate::pine::outputs::HorizontalLine {
            id: 1,
            width: 2,
            ..Default::default()
        });
        let rows = style_rows(&output);
        let plot_row = rows.iter().find(|r| r.kind == StyleKind::Plot).unwrap();
        assert_eq!(plot_row.default_width, Some(2));
        assert_eq!(plot_row.default_kind, Some(PlotKind::AreaBr));
        assert_eq!(plot_row.default_price_line, Some(true));
        assert_eq!(plot_row.default_line_style, Some(LineStyle::Solid));
        let line_row = rows.iter().find(|r| r.kind == StyleKind::Hline).unwrap();
        assert_eq!(line_row.default_width, Some(2));
        assert_eq!(line_row.default_line_style, Some(LineStyle::Dashed));
        assert_eq!(line_row.default_kind, None);
        let style = StyleOverrides::default();
        assert_eq!(style.row_kind(plot_row), Some(PlotKind::AreaBr));
        assert_eq!(style.row_width(line_row), Some(2));
    }

    fn candle_output(bar_style: bool, editable: bool) -> crate::pine::outputs::CandleOutput {
        use crate::pine::outputs::{CandleBar, CandleOutput};
        CandleOutput {
            id: 3,
            title: Some("Smoothed".into()),
            bars: vec![Some(CandleBar {
                open: 1.0,
                high: 2.0,
                low: 0.5,
                close: 1.5,
                color: Some(0x0000_FFFF),
                wick_color: Some(0x00FF_00FF),
                border_color: Some(0xFF00_00FF),
            })],
            display: DISPLAY_ALL,
            bar_style,
            editable,
            show_last: None,
            force_overlay: false,
        }
    }

    #[test]
    fn a_candle_offers_its_body_wick_and_border_a_bar_only_its_colour() {
        let mut output = VisualOutput::default();
        output.candles.push(candle_output(false, true));
        let rows = style_rows(&output);
        assert_eq!(
            rows.iter().map(|row| row.kind).collect::<Vec<_>>(),
            vec![
                StyleKind::Candle,
                StyleKind::CandleBorder,
                StyleKind::CandleWick
            ]
        );
        let body = rows
            .iter()
            .find(|row| row.kind == StyleKind::Candle)
            .unwrap();
        assert_eq!(body.default_color, Some(0x0000_FFFF));
        assert!(rows.iter().any(|row| row.title == "Smoothed wick"));
        let mut bars = VisualOutput::default();
        bars.candles.push(candle_output(true, true));
        let rows = style_rows(&bars);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].kind, StyleKind::Candle);
    }

    #[test]
    fn editable_false_keeps_a_candle_out_of_the_style_settings() {
        let mut output = VisualOutput::default();
        output.candles.push(candle_output(false, false));
        assert!(style_rows(&output).is_empty());
    }

    #[test]
    fn candle_parts_are_restyled_apart_and_a_bar_as_one_colour() {
        let mut output = VisualOutput::default();
        output.candles.push(candle_output(false, true));
        let mut raw = HashMap::new();
        raw.insert(
            StyleOverrides::key(StyleKind::CandleWick, 3, StyleAttribute::Color),
            "11223344".to_owned(),
        );
        raw.insert(
            StyleOverrides::key(StyleKind::CandleBorder, 3, StyleAttribute::Visible),
            "false".to_owned(),
        );
        let styled = StyleOverrides::new(raw).apply(&output);
        let bar = styled.candles[0].bars[0].as_ref().unwrap();
        assert_eq!(bar.color, Some(0x0000_FFFF), "the body is untouched");
        assert_eq!(bar.wick_color, Some(0x1122_3344));
        assert_eq!(bar.border_color, None);

        let mut bars = VisualOutput::default();
        bars.candles.push(candle_output(true, true));
        let mut raw = HashMap::new();
        raw.insert(
            StyleOverrides::key(StyleKind::Candle, 3, StyleAttribute::Color),
            "AABBCCDD".to_owned(),
        );
        let styled = StyleOverrides::new(raw).apply(&bars);
        let bar = styled.candles[0].bars[0].as_ref().unwrap();
        assert_eq!(bar.color, Some(0xAABB_CCDD));
        assert_eq!(bar.wick_color, Some(0xAABB_CCDD));
    }
}
