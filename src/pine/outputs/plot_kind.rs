//! The plot types TradingView's Style tab offers (its plot-type menu), pure data.
//!
//! A kind is a [`PlotStyle`] plus whether the line breaks at an `na` value; the `*br` styles of
//! Pine (`plot.style_linebr`, `steplinebr`, `areabr`) are the "with breaks" kinds.

use super::{LineStyle, PlotStyle};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlotKind {
    Line,
    LineBr,
    Stepline,
    SteplineBr,
    SteplineDiamond,
    Histogram,
    Cross,
    Area,
    AreaBr,
    Columns,
    Circles,
}

impl PlotKind {
    /// The menu's order.
    pub const ALL: [PlotKind; 11] = [
        Self::Line,
        Self::LineBr,
        Self::Stepline,
        Self::SteplineBr,
        Self::SteplineDiamond,
        Self::Histogram,
        Self::Cross,
        Self::Area,
        Self::AreaBr,
        Self::Columns,
        Self::Circles,
    ];

    #[allow(dead_code, reason = "read by the plot-type menu")]
    pub fn label(self) -> &'static str {
        match self {
            Self::Line => "Line",
            Self::LineBr => "Line with breaks",
            Self::Stepline => "Step line",
            Self::SteplineBr => "Step line with breaks",
            Self::SteplineDiamond => "Step line with diamonds",
            Self::Histogram => "Histogram",
            Self::Cross => "Cross",
            Self::Area => "Area",
            Self::AreaBr => "Area with breaks",
            Self::Columns => "Columns",
            Self::Circles => "Circles",
        }
    }

    /// The stored form: the suffix of Pine's `plot.style_*` constant.
    #[allow(dead_code, reason = "stored by the plot-type menu")]
    pub fn raw(self) -> &'static str {
        match self {
            Self::Line => "line",
            Self::LineBr => "linebr",
            Self::Stepline => "stepline",
            Self::SteplineBr => "steplinebr",
            Self::SteplineDiamond => "stepline_diamond",
            Self::Histogram => "histogram",
            Self::Cross => "cross",
            Self::Area => "area",
            Self::AreaBr => "areabr",
            Self::Columns => "columns",
            Self::Circles => "circles",
        }
    }

    pub fn from_raw(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.raw() == raw)
    }

    /// The kind of a drawn style; `breaks` only matters for the line, step line and area.
    pub fn of(style: PlotStyle, breaks: bool) -> Self {
        match (style, breaks) {
            (PlotStyle::Line, false) => Self::Line,
            (PlotStyle::Line, true) => Self::LineBr,
            (PlotStyle::Stepline, false) => Self::Stepline,
            (PlotStyle::Stepline, true) => Self::SteplineBr,
            (PlotStyle::SteplineDiamond, _) => Self::SteplineDiamond,
            (PlotStyle::Histogram, _) => Self::Histogram,
            (PlotStyle::Cross, _) => Self::Cross,
            (PlotStyle::Area, false) => Self::Area,
            (PlotStyle::Area, true) => Self::AreaBr,
            (PlotStyle::Columns, _) => Self::Columns,
            (PlotStyle::Circles, _) => Self::Circles,
        }
    }

    /// The drawn style and whether the line breaks at `na`.
    pub fn parts(self) -> (PlotStyle, bool) {
        match self {
            Self::Line => (PlotStyle::Line, false),
            Self::LineBr => (PlotStyle::Line, true),
            Self::Stepline => (PlotStyle::Stepline, false),
            Self::SteplineBr => (PlotStyle::Stepline, true),
            Self::SteplineDiamond => (PlotStyle::SteplineDiamond, false),
            Self::Histogram => (PlotStyle::Histogram, false),
            Self::Cross => (PlotStyle::Cross, false),
            Self::Area => (PlotStyle::Area, false),
            Self::AreaBr => (PlotStyle::Area, true),
            Self::Columns => (PlotStyle::Columns, false),
            Self::Circles => (PlotStyle::Circles, false),
        }
    }

    /// Whether the type has a thickness (the histogram and columns do not).
    pub fn has_width(self) -> bool {
        !matches!(self, Self::Histogram | Self::Columns)
    }

    /// Whether the type draws a line that can be dashed or dotted (also the top line of an area).
    #[allow(dead_code, reason = "read by the Style tab")]
    pub fn has_line_style(self) -> bool {
        !matches!(
            self,
            Self::Histogram | Self::Columns | Self::Cross | Self::Circles
        )
    }
}

/// The stored form of a line style: `solid`, `dashed` or `dotted` (the arrow styles are solid).
#[allow(dead_code, reason = "stored by the line-style chips")]
pub fn line_style_raw(style: LineStyle) -> &'static str {
    match style {
        LineStyle::Dashed => "dashed",
        LineStyle::Dotted => "dotted",
        _ => "solid",
    }
}

pub fn line_style_from_raw(raw: &str) -> Option<LineStyle> {
    match raw {
        "solid" => Some(LineStyle::Solid),
        "dashed" => Some(LineStyle::Dashed),
        "dotted" => Some(LineStyle::Dotted),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_round_trips_for_every_kind() {
        for kind in PlotKind::ALL {
            assert_eq!(PlotKind::from_raw(kind.raw()), Some(kind));
        }
        assert_eq!(PlotKind::from_raw("nonsense"), None);
    }

    #[test]
    fn of_inverts_parts() {
        for kind in PlotKind::ALL {
            let (style, breaks) = kind.parts();
            assert_eq!(PlotKind::of(style, breaks), kind);
        }
    }

    #[test]
    fn breaks_only_change_the_line_step_line_and_area() {
        assert_eq!(PlotKind::of(PlotStyle::Columns, true), PlotKind::Columns);
        assert_eq!(PlotKind::of(PlotStyle::Line, true), PlotKind::LineBr);
        assert_eq!(PlotKind::of(PlotStyle::Area, true), PlotKind::AreaBr);
    }

    #[test]
    fn the_controls_follow_the_type() {
        let controls = |kind: PlotKind| (kind.has_width(), kind.has_line_style());
        for kind in [
            PlotKind::Line,
            PlotKind::LineBr,
            PlotKind::Stepline,
            PlotKind::SteplineBr,
            PlotKind::SteplineDiamond,
            PlotKind::Area,
            PlotKind::AreaBr,
        ] {
            assert_eq!(controls(kind), (true, true), "{kind:?}");
        }
        for kind in [PlotKind::Cross, PlotKind::Circles] {
            assert_eq!(controls(kind), (true, false), "{kind:?}");
        }
        for kind in [PlotKind::Histogram, PlotKind::Columns] {
            assert_eq!(controls(kind), (false, false), "{kind:?}");
        }
    }

    #[test]
    fn labels_are_distinct() {
        let mut labels: Vec<_> = PlotKind::ALL.iter().map(|k| k.label()).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), 11);
    }
}
