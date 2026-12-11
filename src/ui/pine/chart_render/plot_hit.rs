//! Where a script's plots lie on the screen, for picking one with the pointer. The shapes follow
//! what `draw_plots` paints (a line's runs, a histogram's bars, an area's line and the fill under
//! it, circles and crosses as dots), so what is hit is what is seen.

use super::*;

/// How far (px) the pointer may be from a line and still be on it.
pub const LINE_REACH: f32 = 4.0;
/// How much further (px) a dot is reached than it is drawn.
const DOT_REACH: f32 = 3.0;

/// The screen shapes of one or more plots, and the plot area the pointer has to be in to hit them.
#[derive(Clone, Debug, PartialEq)]
pub struct PlotShapes {
    /// Where the shapes can be hit: the plot area they are clipped to.
    pub region: Rect,
    /// A line plot's runs (and an area's top edge).
    pub paths: Vec<Vec<Pos2>>,
    /// Histogram and column bars, and the slots under an area.
    pub rects: Vec<Rect>,
    /// Circles and crosses.
    pub dots: Vec<Pos2>,
}

impl PlotShapes {
    pub fn new(region: Rect) -> Self {
        Self {
            region,
            paths: Vec::new(),
            rects: Vec::new(),
            dots: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.paths.is_empty() && self.rects.is_empty() && self.dots.is_empty()
    }

    /// Whether `pointer` is on a shape, within `reach` px of a line.
    pub fn hit(&self, pointer: Pos2, reach: f32) -> bool {
        if !self.region.contains(pointer) {
            return false;
        }
        self.rects.iter().any(|rect| rect.contains(pointer))
            || self
                .dots
                .iter()
                .any(|dot| dot.distance(pointer) <= reach + DOT_REACH)
            || self.paths.iter().any(|path| {
                path.windows(2)
                    .any(|pair| segment_distance(pointer, pair[0], pair[1]) <= reach)
                    || path.len() == 1 && path[0].distance(pointer) <= reach
            })
    }
}

/// The distance from `point` to the segment `a`-`b`.
pub fn segment_distance(point: Pos2, a: Pos2, b: Pos2) -> f32 {
    let along = b - a;
    let length_squared = along.length_sq();
    if length_squared <= f32::EPSILON {
        return point.distance(a);
    }
    let t = ((point - a).dot(along) / length_squared).clamp(0.0, 1.0);
    point.distance(a + along * t)
}

impl PineLayer<'_> {
    /// The shapes of the script's plots that show on this layer.
    pub fn plot_shapes(&self) -> PlotShapes {
        let mut shapes = PlotShapes::new(self.plot);
        for output in self
            .pine
            .plots
            .iter()
            .filter(|plot| plot.display & DISPLAY_PANE != 0)
        {
            self.add_plot(&mut shapes, output);
        }
        self.add_drawings(&mut shapes);
        shapes
    }

    /// The script's lines, polylines and boxes, as the painters place them: a script that only
    /// draws (a pivot marked with `line.new`, say) is picked on those like on a plot.
    fn add_drawings(&self, shapes: &mut PlotShapes) {
        for line in self.pine.lines.iter().filter(|l| l.is_complete()) {
            let start = self.point_bar(line.x1, line.y1);
            let end = self.point_bar(line.x2, line.y2);
            let (from, to) = extended_line(start, end, line.extend, self.plot);
            shapes.paths.push(vec![from, to]);
        }
        for polyline in self.pine.polylines.iter().filter(|p| p.points.len() > 1) {
            let locations: Vec<Pos2> = polyline
                .points
                .iter()
                .map(|point| self.point_bar(point.index, point.price))
                .collect();
            let mut path = polyline_points(&locations, polyline.curved, polyline.closed);
            if polyline.closed
                && let Some(first) = path.first().copied()
            {
                path.push(first);
            }
            shapes.paths.push(path);
        }
        for item in self.pine.boxes.iter().filter(|b| b.is_complete()) {
            let mut left = self.x_bar(item.left);
            let mut right = self.x_bar(item.right);
            if item.extend.extends_left() {
                left = left.min(right) - self.plot.width() * 2.0;
            }
            if item.extend.extends_right() {
                right = left.max(right) + self.plot.width() * 2.0;
            }
            let (top, bottom) = (self.y(item.top), self.y(item.bottom));
            let rect = Rect::from_min_max(
                Pos2::new(left.min(right), top.min(bottom)),
                Pos2::new(left.max(right), top.max(bottom)),
            );
            if item.background_color.is_some() {
                shapes.rects.push(rect);
            } else {
                shapes.paths.push(vec![
                    rect.left_top(),
                    rect.right_top(),
                    rect.right_bottom(),
                    rect.left_bottom(),
                    rect.left_top(),
                ]);
            }
        }
    }

    /// The script's labels, measured with `painter` the way `draw_labels` places them.
    pub fn add_labels(&self, shapes: &mut PlotShapes, painter: &Painter) {
        for label in self.pine.labels.iter().filter(|l| l.is_complete()) {
            if let Some(layout) = self.label_geometry(painter, label) {
                shapes.rects.push(layout.body);
            }
        }
    }

    fn add_plot(&self, shapes: &mut PlotShapes, output: &PlotOutput) {
        let point = |i: usize| {
            self.visible_opt(&output.values, i)
                .map(|value| Pos2::new(self.x_at(i), self.y(value)))
                .filter(|point| point.x.is_finite() && point.y.is_finite())
        };
        match output.style {
            PlotStyle::Line
            | PlotStyle::Stepline
            | PlotStyle::SteplineDiamond
            | PlotStyle::Area => {
                let stepped = matches!(
                    output.style,
                    PlotStyle::Stepline | PlotStyle::SteplineDiamond
                );
                let mut path: Vec<Pos2> = Vec::new();
                let mut previous: Option<Pos2> = None;
                for i in 0..self.count() {
                    match point(i) {
                        Some(next) => {
                            if stepped && let Some(before) = previous {
                                path.push(Pos2::new(next.x, before.y));
                            }
                            path.push(next);
                            previous = Some(next);
                            if output.style == PlotStyle::Area {
                                shapes.rects.push(self.under_area(next, output.hist_base));
                            }
                        }
                        // A plain style joins across the gap, so the segment is there to hit.
                        None if output.breaks => {
                            previous = None;
                            if !path.is_empty() {
                                shapes.paths.push(std::mem::take(&mut path));
                            }
                        }
                        None => {}
                    }
                }
                if !path.is_empty() {
                    shapes.paths.push(path);
                }
            }
            PlotStyle::Histogram | PlotStyle::Columns => {
                let width = if output.style == PlotStyle::Columns {
                    (self.slot_width * 0.8).max(1.0)
                } else {
                    (self.slot_width * 0.35).max(1.0)
                };
                let base = self.y(output.hist_base);
                for i in 0..self.count() {
                    let Some(p) = point(i) else { continue };
                    shapes.rects.push(Rect::from_min_size(
                        Pos2::new(p.x - width / 2.0, p.y.min(base)),
                        Vec2::new(width, (base - p.y).abs().max(1.0)),
                    ));
                }
            }
            _ => shapes.dots.extend((0..self.count()).filter_map(point)),
        }
    }

    /// The slot under an area's point, down to the plot's base.
    fn under_area(&self, point: Pos2, hist_base: f64) -> Rect {
        let base = self.y(hist_base);
        Rect::from_min_max(
            Pos2::new(point.x - self.slot_width / 2.0, point.y.min(base)),
            Pos2::new(point.x + self.slot_width / 2.0, point.y.max(base)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region() -> Rect {
        Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(200.0, 100.0))
    }

    #[test]
    fn a_line_is_hit_within_its_reach_and_not_beyond() {
        let mut shapes = PlotShapes::new(region());
        shapes
            .paths
            .push(vec![Pos2::new(10.0, 50.0), Pos2::new(110.0, 50.0)]);
        assert!(shapes.hit(Pos2::new(60.0, 52.0), LINE_REACH));
        assert!(!shapes.hit(Pos2::new(60.0, 60.0), LINE_REACH));
        // Past the end of the segment the distance is to its end point.
        assert!(!shapes.hit(Pos2::new(130.0, 50.0), LINE_REACH));
    }

    #[test]
    fn a_histogram_bar_is_hit_inside_and_not_beside_it() {
        let mut shapes = PlotShapes::new(region());
        shapes.rects.push(Rect::from_min_max(
            Pos2::new(20.0, 30.0),
            Pos2::new(26.0, 80.0),
        ));
        assert!(shapes.hit(Pos2::new(23.0, 70.0), LINE_REACH));
        assert!(!shapes.hit(Pos2::new(40.0, 70.0), LINE_REACH));
    }

    #[test]
    fn nothing_outside_the_plot_area_is_hit() {
        let mut shapes = PlotShapes::new(Rect::from_min_max(
            Pos2::new(0.0, 0.0),
            Pos2::new(50.0, 100.0),
        ));
        shapes
            .paths
            .push(vec![Pos2::new(0.0, 50.0), Pos2::new(150.0, 50.0)]);
        assert!(shapes.hit(Pos2::new(20.0, 50.0), LINE_REACH));
        assert!(!shapes.hit(Pos2::new(100.0, 50.0), LINE_REACH));
    }

    #[test]
    fn a_gap_in_a_plot_with_breaks_is_not_bridged() {
        let output = PlotOutput {
            breaks: true,
            values: vec![Some(10.0), Some(10.0), None, Some(10.0), Some(10.0)],
            color: 0xff00_00ff,
            display: DISPLAY_PANE,
            ..PlotOutput::default()
        };
        let pine = VisualOutput {
            plots: vec![output],
            ..VisualOutput::default()
        };
        let candles: Vec<Kline> = (0..5)
            .map(|_| Kline {
                open_time: 0,
                close_time: 0,
                open: 1.0,
                high: 1.0,
                low: 1.0,
                close: 1.0,
                volume: 0.0,
            })
            .collect();
        let x = |i: i64| 10.0 + 20.0 * i as f32;
        let y = |value: f64| 100.0 - value as f32;
        let layer = PineLayer {
            pine: &pine,
            candles: &candles,
            tail: 0,
            in_pane: false,
            plot: region(),
            slot_width: 20.0,
            x_for_index: &x,
            width_for: &|_| 20.0,
            y_for: &y,
            margins: region().y_range(),
            price_y: &y,
            inverted: false,
        };
        let shapes = layer.plot_shapes();
        assert_eq!(shapes.paths.len(), 2);
        // Between the runs (x = 50) there is nothing.
        assert!(!shapes.hit(Pos2::new(50.0, 90.0), LINE_REACH));
        assert!(shapes.hit(Pos2::new(20.0, 90.0), LINE_REACH));
    }

    #[test]
    fn a_script_that_only_draws_a_line_is_hit_on_it() {
        use crate::pine::outputs::{LineExtend, LineOutput, LineStyle};
        let pine = VisualOutput {
            bar_count: 5,
            lines: vec![LineOutput {
                id: 1,
                x1: 0,
                y1: 10.0,
                x2: 4,
                y2: 10.0,
                color: 0xff00_00ff,
                width: 1,
                style: LineStyle::default(),
                extend: LineExtend::default(),
                time_anchored: false,
                force_overlay: false,
            }],
            ..VisualOutput::default()
        };
        let candles: Vec<Kline> = (0..5)
            .map(|_| Kline {
                open_time: 0,
                close_time: 0,
                open: 1.0,
                high: 1.0,
                low: 1.0,
                close: 1.0,
                volume: 0.0,
            })
            .collect();
        let x = |i: i64| 10.0 + 20.0 * i as f32;
        let y = |value: f64| 100.0 - value as f32;
        let layer = PineLayer {
            pine: &pine,
            candles: &candles,
            tail: 0,
            in_pane: false,
            plot: region(),
            slot_width: 20.0,
            x_for_index: &x,
            width_for: &|_| 20.0,
            y_for: &y,
            margins: region().y_range(),
            price_y: &y,
            inverted: false,
        };
        let shapes = layer.plot_shapes();
        assert!(shapes.hit(Pos2::new(50.0, 91.0), LINE_REACH));
        assert!(!shapes.hit(Pos2::new(50.0, 60.0), LINE_REACH));
    }

    #[test]
    fn a_click_on_a_bridged_segment_hits_the_plot() {
        let pine = VisualOutput {
            plots: vec![PlotOutput {
                values: vec![Some(10.0), Some(10.0), None, Some(10.0), Some(10.0)],
                display: DISPLAY_PANE,
                ..PlotOutput::default()
            }],
            ..VisualOutput::default()
        };
        let candles: Vec<Kline> = (0..5)
            .map(|_| Kline {
                open_time: 0,
                close_time: 0,
                open: 1.0,
                high: 1.0,
                low: 1.0,
                close: 1.0,
                volume: 0.0,
            })
            .collect();
        let x = |i: i64| 10.0 + 20.0 * i as f32;
        let y = |value: f64| 100.0 - value as f32;
        let layer = PineLayer {
            pine: &pine,
            candles: &candles,
            tail: 0,
            in_pane: false,
            plot: region(),
            slot_width: 20.0,
            x_for_index: &x,
            width_for: &|_| 20.0,
            y_for: &y,
            margins: region().y_range(),
            price_y: &y,
            inverted: false,
        };
        let shapes = layer.plot_shapes();
        assert_eq!(shapes.paths.len(), 1);
        assert!(shapes.hit(Pos2::new(50.0, 90.0), LINE_REACH));
    }
}
