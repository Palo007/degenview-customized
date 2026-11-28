//! The controls beside a plot's or hline's colour: the plot-type button and the stroke well (the
//! colour with Thickness and Line style in its popup). Shared by the Style tab and by the Inputs
//! tab's colour inputs that colour a plot. Stateless: it reads the overrides and returns the next
//! map; a value equal to the script's own is not stored.

use super::plot_type_menu::{self, PlotTypeEdit};
use crate::model::chart::kind::LineDash;
use crate::pine::outputs::LineStyle;
use crate::pine::outputs::plot_kind::{PlotKind, line_style_raw};
use crate::pine::outputs::style_overrides::{StyleAttribute, StyleKind, StyleOverrides, StyleRow};
use crate::pine_studio::inputs::{color_from_rgba, rgba_from_color};
use crate::ui::kit::{self, StrokeEdit, StrokeLook};
use eframe::egui::color_picker::Alpha;
use eframe::egui::{Color32, Id, Ui, Vec2, vec2};
use std::collections::HashMap;

/// Where the swatch's colour lives.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ColorSource {
    /// The row's own colour override.
    Row,
    /// A colour input (RRGGBBAA) that colours the row.
    Input(u32),
}

/// The sizes of the two controls.
#[derive(Clone, Copy, Debug)]
pub struct Sizes {
    pub swatch: Vec2,
    pub button: f32,
}

/// The Style tab's rows.
pub const FULL: Sizes = Sizes {
    swatch: vec2(56.0, 28.0),
    button: plot_type_menu::BUTTON,
};
/// Inline lines of the Inputs tab.
pub const COMPACT: Sizes = Sizes {
    swatch: vec2(44.0, 24.0),
    button: 24.0,
};

/// Whether `row` has the plot-type button (plots only; an hline has no types).
pub fn has_type_button(row: &StyleRow) -> bool {
    row.kind == StyleKind::Plot
}

/// One attribute change: the value, or `None` to remove the key.
pub type Change = (StyleAttribute, Option<String>);

/// What the controls changed in a frame.
#[derive(Debug, Default, PartialEq)]
pub struct ControlsEdit {
    /// The next override map, when a style attribute changed.
    pub style: Option<HashMap<String, String>>,
    /// The new colour of a [`ColorSource::Input`].
    pub input_color: Option<Color32>,
    /// The attribute changes behind `style`, so a caller can replay them on other rows.
    pub changes: Vec<Change>,
}

fn dash_of(style: LineStyle) -> LineDash {
    match style {
        LineStyle::Dashed => LineDash::Dashed,
        LineStyle::Dotted => LineDash::Dotted,
        _ => LineDash::Solid,
    }
}

fn style_of(dash: LineDash) -> LineStyle {
    match dash {
        LineDash::Solid => LineStyle::Solid,
        LineDash::Dashed => LineStyle::Dashed,
        LineDash::Dotted => LineStyle::Dotted,
    }
}

/// The attribute changes that edits of `row`'s controls make. A value equal to the script's own
/// becomes `None` (the key goes). The colour of a [`ColorSource::Input`] is returned apart.
pub fn changes(
    row: &StyleRow,
    strokes: &[StrokeEdit],
    plot: Option<PlotTypeEdit>,
    source: ColorSource,
) -> (Vec<Change>, Option<Color32>) {
    let mut out: Vec<Change> = Vec::new();
    let mut input_color = None;
    for edit in strokes {
        match *edit {
            StrokeEdit::Color(color) => match source {
                ColorSource::Input(_) => input_color = Some(color),
                ColorSource::Row => {
                    let rgba = rgba_from_color(color);
                    out.push((
                        StyleAttribute::Color,
                        (Some(rgba) != row.default_color).then(|| StyleOverrides::hex(rgba)),
                    ));
                }
            },
            StrokeEdit::Width(width) => {
                let width = width.round().max(1.0) as usize;
                out.push((
                    StyleAttribute::Width,
                    (Some(width) != row.default_width).then(|| width.to_string()),
                ));
            }
            StrokeEdit::Dash(dash) => {
                let raw = line_style_raw(style_of(dash));
                let default = line_style_raw(row.default_line_style.unwrap_or_default());
                out.push((
                    StyleAttribute::LineStyle,
                    (raw != default).then(|| raw.to_owned()),
                ));
            }
        }
    }
    match plot {
        Some(PlotTypeEdit::Kind(kind)) => out.push((
            StyleAttribute::PlotType,
            (Some(kind) != row.default_kind).then(|| kind.raw().to_owned()),
        )),
        Some(PlotTypeEdit::PriceLine(on)) => out.push((
            StyleAttribute::PriceLine,
            (on != row.default_price_line.unwrap_or(false)).then(|| on.to_string()),
        )),
        Some(PlotTypeEdit::Join(on)) => out.push((
            StyleAttribute::Join,
            (on != row.default_join.unwrap_or(false)).then(|| on.to_string()),
        )),
        None => {}
    }
    (out, input_color)
}

/// `raw` with `changes` applied to `row`.
pub fn apply_changes(
    mut raw: HashMap<String, String>,
    row: &StyleRow,
    changes: &[Change],
) -> HashMap<String, String> {
    for (attribute, value) in changes {
        raw = StyleOverrides::setting(raw, row.kind, row.output_id, *attribute, value.clone());
    }
    raw
}

/// The stroke well's look for `row`: only the parts the row's type draws.
fn look(row: &StyleRow, style: &StyleOverrides, source: ColorSource) -> StrokeLook {
    let kind = if row.kind == StyleKind::Plot {
        Some(style.row_kind(row).unwrap_or(PlotKind::Line))
    } else {
        None
    };
    let color = match source {
        ColorSource::Input(rgba) => Some(rgba),
        ColorSource::Row => row
            .default_color
            .map(|default| style.color(row.kind, row.output_id).unwrap_or(default)),
    };
    StrokeLook {
        color: color.map(color_from_rgba),
        width: kind
            .is_none_or(PlotKind::has_width)
            .then(|| style.row_width(row).unwrap_or(1) as f32),
        dash: kind
            .is_none_or(PlotKind::has_line_style)
            .then(|| dash_of(style.row_line_style(row).unwrap_or_default())),
    }
}

/// Paints, right to left in the caller's layout, the plot-type button (plot rows) and the stroke
/// well of `row`.
pub fn controls(
    ui: &mut Ui,
    row: &StyleRow,
    style: &StyleOverrides,
    raw: &HashMap<String, String>,
    source: ColorSource,
    id: Id,
    sizes: Sizes,
) -> ControlsEdit {
    let mut plot_edit = None;
    if has_type_button(row) {
        let kind = style.row_kind(row).unwrap_or(PlotKind::Line);
        let price_line = style.row_price_line(row).unwrap_or(false);
        let join = style.row_join(row).unwrap_or(false);
        plot_edit = plot_type_menu::button(
            ui,
            id.with("type"),
            &row.title,
            kind,
            price_line,
            join,
            sizes.button,
        );
    }
    let stroke = look(row, style, source);
    let strokes = kit::stroke_well(
        ui,
        sizes.swatch,
        &format!("{} line", row.title),
        &stroke,
        Alpha::OnlyBlend,
    );
    let (changes, input_color) = changes(row, &strokes, plot_edit, source);
    ControlsEdit {
        style: (!changes.is_empty()).then(|| apply_changes(raw.clone(), row, &changes)),
        input_color,
        changes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plot() -> StyleRow {
        StyleRow {
            kind: StyleKind::Plot,
            output_id: 3,
            title: "Plot 1".into(),
            default_color: Some(0xFF00_00FF),
            default_width: Some(2),
            default_kind: Some(PlotKind::Line),
            default_line_style: Some(LineStyle::Solid),
            default_price_line: Some(false),
            default_join: Some(false),
        }
    }

    fn next(
        row: &StyleRow,
        strokes: &[StrokeEdit],
        plot_edit: Option<PlotTypeEdit>,
    ) -> HashMap<String, String> {
        let (changes, _) = changes(row, strokes, plot_edit, ColorSource::Row);
        apply_changes(HashMap::new(), row, &changes)
    }

    #[test]
    fn picking_step_line_stores_plotstyle() {
        let map = next(&plot(), &[], Some(PlotTypeEdit::Kind(PlotKind::Stepline)));
        assert_eq!(map["plot.3.plotstyle"], "stepline");
    }

    #[test]
    fn picking_the_default_kind_removes_the_key() {
        let row = plot();
        let (changes, _) = changes(
            &row,
            &[],
            Some(PlotTypeEdit::Kind(PlotKind::Line)),
            ColorSource::Row,
        );
        let mut raw = HashMap::from([("plot.3.plotstyle".to_owned(), "stepline".to_owned())]);
        raw = apply_changes(raw, &row, &changes);
        assert!(raw.is_empty());
        let (changes, _) = changes_for_width(&row, 2.0);
        assert_eq!(changes, vec![(StyleAttribute::Width, None)]);
    }

    fn changes_for_width(row: &StyleRow, width: f32) -> (Vec<Change>, Option<Color32>) {
        changes(row, &[StrokeEdit::Width(width)], None, ColorSource::Row)
    }

    #[test]
    fn width_dash_price_line_and_colour_are_stored_when_not_the_default() {
        let map = next(
            &plot(),
            &[
                StrokeEdit::Width(3.0),
                StrokeEdit::Dash(LineDash::Dashed),
                StrokeEdit::Color(Color32::from_rgb(1, 2, 3)),
            ],
            Some(PlotTypeEdit::PriceLine(true)),
        );
        assert_eq!(map["plot.3.width"], "3");
        assert_eq!(map["plot.3.linestyle"], "dashed");
        assert_eq!(map["plot.3.priceline"], "true");
        assert_eq!(map["plot.3.color"], "010203FF");
    }

    #[test]
    fn connect_points_is_stored_when_not_the_default_and_dropped_when_it_is() {
        let map = next(&plot(), &[], Some(PlotTypeEdit::Join(true)));
        assert_eq!(map["plot.3.join"], "true");
        let (changes, _) = changes(
            &plot(),
            &[],
            Some(PlotTypeEdit::Join(false)),
            ColorSource::Row,
        );
        assert_eq!(changes, vec![(StyleAttribute::Join, None)]);
    }

    #[test]
    fn an_input_colour_goes_back_as_the_input_not_as_an_override() {
        let (changes, input) = changes(
            &plot(),
            &[StrokeEdit::Color(Color32::from_rgb(1, 2, 3))],
            None,
            ColorSource::Input(0xFF00_00FF),
        );
        assert!(changes.is_empty());
        assert_eq!(input, Some(Color32::from_rgb(1, 2, 3)));
    }

    #[test]
    fn a_per_bar_plot_offers_thickness_without_colours() {
        let mut row = plot();
        row.default_color = None;
        let stroke = look(&row, &StyleOverrides::default(), ColorSource::Row);
        assert_eq!(stroke.color, None);
        assert_eq!(stroke.width, Some(2.0));
        assert_eq!(stroke.dash, Some(LineDash::Solid));
    }

    #[test]
    fn the_look_follows_the_effective_type() {
        let row = plot();
        let columns = StyleOverrides::new(HashMap::from([(
            "plot.3.plotstyle".to_owned(),
            "columns".to_owned(),
        )]));
        let stroke = look(&row, &columns, ColorSource::Row);
        assert_eq!((stroke.width, stroke.dash), (None, None));
        let hline = StyleRow {
            kind: StyleKind::Hline,
            default_kind: None,
            ..plot()
        };
        let stroke = look(&hline, &StyleOverrides::default(), ColorSource::Row);
        assert!(stroke.width.is_some() && stroke.dash.is_some());
    }
}
