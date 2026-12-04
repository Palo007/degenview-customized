//! Painting with an indicator pane under the price plot: each surface's drawings are clipped to
//! its plot, their price tags sit on its axis in its format, and the caches keep every drawing.

use super::*;
use crate::model::ChartCanvas;
use crate::model::drawings::pane::PaneRef;
use crate::ui::chart::canvas::CanvasStyle;
use eframe::egui::epaint::{ClippedShape, Shape};

const PANE_PLOT: Rect = Rect::from_min_max(pos2(0.0, 420.0), pos2(1000.0, 520.0));
const PANE_AXIS: Rect = Rect::from_min_max(pos2(0.0, 420.0), pos2(1100.0, 520.0));
const MAIN_AXIS: Rect = Rect::from_min_max(pos2(0.0, 0.0), pos2(1100.0, 400.0));

fn rsi() -> PaneRef {
    PaneRef {
        instance: 4,
        script: "rsi".into(),
    }
}

/// A horizontal line at 70 on the pane, whose scale runs 0..100 over 520..420 px.
fn pane_line() -> Drawing {
    Drawing::build(
        Tool::HorizontalLine,
        1,
        &[anchor(60_000, 70.0)],
        Tool::HorizontalLine.default_style(),
    )
    .unwrap()
    .in_pane(Some(rsi()))
}

fn texts(shapes: &[ClippedShape]) -> Vec<String> {
    fn walk(shape: &Shape, out: &mut Vec<String>) {
        match shape {
            Shape::Text(text) => out.push(text.galley.text().to_owned()),
            Shape::Vec(shapes) => shapes.iter().for_each(|shape| walk(shape, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for clipped in shapes {
        walk(&clipped.shape, &mut out);
    }
    out
}

/// Paints one frame of `drawings` (with the pane when `with_pane`) and the tags after it.
fn frame(layer: &mut DrawingLayer, drawings: &[Drawing], with_pane: bool) -> Vec<ClippedShape> {
    let ctx = egui::Context::default();
    let data = candles();
    let (main_scale, pane_scale) = (scale(false), PriceScale::linear(0.0, 100.0, 420.0, 100.0));
    let drawing = DrawingFrame::new(drawings, Tool::Cursor, None, 10);
    let style = CanvasStyle::resolve(&ChartCanvas::default());
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1100.0, 600.0))),
        ..Default::default()
    };
    let mut output = ctx.run_ui(input, |ui| {
        let mut list = vec![surface::Surface {
            pane: None,
            proj: projection(&data, &main_scale),
            axis: MAIN_AXIS,
        }];
        if with_pane {
            let mut proj = projection(&data, &pane_scale);
            proj.plot = PANE_PLOT;
            list.push(surface::Surface {
                pane: Some(rsi()),
                proj,
                axis: PANE_AXIS,
            });
        }
        let surfaces = Surfaces::new(list);
        let painter = ui.painter().clone();
        layer.begin_paint(&drawing);
        for surface in surfaces.iter() {
            layer.paint_surface(&painter, surface, &drawing);
        }
        layer.end_paint();
        layer.paint_tags(&painter, &surfaces, &style, &|time_ms| time_ms.to_string());
    });
    output.textures_delta.clear();
    output.shapes
}

#[test]
fn a_pane_line_tags_the_pane_axis_in_its_own_format() {
    let mut layer = DrawingLayer::default();
    let shapes = frame(&mut layer, &[pane_line()], true);
    // The tag reads as the pane's own axis does: the AUTO format on the pane's scale.
    let want = PriceScale::linear(0.0, 100.0, 420.0, 100.0).tag_label(PriceFormat::AUTO, 70.0);
    assert!(
        texts(&shapes).contains(&want),
        "{want:?} in {:?}",
        texts(&shapes)
    );
    assert!(want.starts_with("70"), "{want:?}");
    let tag = shapes.iter().find_map(|clipped| match &clipped.shape {
        Shape::Rect(rect) if rect.rect.min.x >= PANE_PLOT.right() => Some(rect.rect),
        _ => None,
    });
    let tag = tag.expect("a filled tag on the axis");
    assert!(PANE_AXIS.contains_rect(tag), "{tag:?} inside {PANE_AXIS:?}");
    // 70 on 0..100 over 520..420 px.
    assert!((tag.center().y - 450.0).abs() < 1.0, "{tag:?}");
}

#[test]
fn a_pane_drawing_is_clipped_to_the_pane_plot() {
    let mut layer = DrawingLayer::default();
    let shapes = frame(&mut layer, &[pane_line()], true);
    let line: Vec<&ClippedShape> = shapes
        .iter()
        .filter(|clipped| matches!(&clipped.shape, Shape::LineSegment { .. } | Shape::Path(_)))
        .collect();
    assert!(!line.is_empty(), "the line is painted");
    for clipped in line {
        assert_eq!(clipped.clip_rect, PANE_PLOT);
    }
}

#[test]
fn the_caches_keep_drawings_on_both_surfaces_and_ones_without_a_surface() {
    let mut layer = DrawingLayer::default();
    let main = Drawing::build(
        Tool::HorizontalLine,
        2,
        &[anchor(60_000, 100.0)],
        Tool::HorizontalLine.default_style(),
    )
    .unwrap();
    let drawings = [pane_line(), main];
    frame(&mut layer, &drawings, true);
    frame(&mut layer, &drawings, true);
    assert!(layer.cache.contains_key(&1) && layer.cache.contains_key(&2));
    // The pane goes away (folded): its drawing is not painted but is still kept.
    let shapes = frame(&mut layer, &drawings, false);
    assert!(layer.cache.contains_key(&1) && layer.cache.contains_key(&2));
    assert!(
        !texts(&shapes).contains(&"70".to_owned()),
        "nothing of it is painted: {:?}",
        texts(&shapes)
    );
    // Once the drawing itself is gone its entry goes too.
    frame(&mut layer, &drawings[1..], true);
    assert!(!layer.cache.contains_key(&1) && layer.cache.contains_key(&2));
}
