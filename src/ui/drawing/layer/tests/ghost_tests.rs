//! Proposed drawings (what the co-pilot asks leave to draw) are painted faint over the chart's own
//! and are never part of what the pointer can reach.

use super::*;
use crate::model::drawings::ghost::Ghost;
use crate::ui::render_tests::{Screen, gallery_dir};
use eframe::egui::epaint::{ColorMode, Shape};

fn line(id: u64, from: Anchor, to: Anchor) -> Drawing {
    Drawing::build(
        Tool::TrendLine,
        id,
        &[from, to],
        Tool::TrendLine.default_style(),
    )
    .unwrap()
}

/// The opacity of every line the frame painted, from fully clear (0) to fully solid (255).
fn stroke_alphas(shapes: &[egui::epaint::ClippedShape]) -> Vec<u8> {
    fn walk(shape: &Shape, out: &mut Vec<u8>) {
        match shape {
            Shape::LineSegment { stroke, .. } => out.push(stroke.color.a()),
            Shape::Path(path) => out.push(solid(&path.stroke.color)),
            Shape::Vec(shapes) => shapes.iter().for_each(|shape| walk(shape, out)),
            _ => {}
        }
    }
    fn solid(color: &ColorMode) -> u8 {
        match color {
            ColorMode::Solid(color) => color.a(),
            ColorMode::UV(_) => 255,
        }
    }
    let mut out = Vec::new();
    for clipped in shapes {
        walk(&clipped.shape, &mut out);
    }
    out
}

fn painted(drawings: &[Drawing], ghost: &[Drawing]) -> Vec<egui::epaint::ClippedShape> {
    let ctx = egui::Context::default();
    let (data, scale) = (candles(), scale(false));
    let mut layer = DrawingLayer::default();
    let frame = DrawingFrame::new(drawings, Tool::Cursor, None, 1).with_ghost(ghost);
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 400.0))),
        ..Default::default()
    };
    let mut output = ctx.run_ui(input, |ui| {
        ui.allocate_rect(PLOT, Sense::hover());
        layer.paint(
            &ui.painter().clone(),
            &Surfaces::main_only(projection(&data, &scale), PLOT),
            &frame,
        );
    });
    output.textures_delta.clear();
    output.shapes
}

#[test]
fn a_proposed_drawing_is_painted_faint_and_a_placed_one_is_solid() {
    let a = anchor(60_000, 95.0);
    let b = anchor(400_000, 112.0);
    let placed = line(1, a, b);
    let solid = stroke_alphas(&painted(std::slice::from_ref(&placed), &[]));
    assert!(
        !solid.is_empty() && solid.iter().all(|alpha| *alpha == 255),
        "{solid:?}"
    );

    let ghost = Ghost::new(1, 2, vec![placed]).drawings;
    let faint = stroke_alphas(&painted(&[], &ghost));
    assert!(!faint.is_empty(), "the ghost is drawn");
    assert!(
        faint.iter().all(|alpha| (90..=115).contains(alpha)),
        "about 40% opaque: {faint:?}"
    );
}

#[test]
fn nothing_is_painted_for_a_question_with_no_drawing_and_the_chart_keeps_its_own() {
    let placed = line(1, anchor(60_000, 95.0), anchor(400_000, 112.0));
    let none = stroke_alphas(&painted(&[], &[]));
    assert!(none.is_empty());
    let ghost = Ghost::new(
        1,
        2,
        vec![line(9, anchor(100_000, 100.0), anchor(300_000, 90.0))],
    );
    let both = stroke_alphas(&painted(std::slice::from_ref(&placed), &ghost.drawings));
    assert!(both.contains(&255), "the placed drawing is still solid");
    assert!(
        both.iter().any(|alpha| *alpha < 255),
        "and the ghost is faint"
    );
}

/// A picture of what the owner sees while a question to draw is open: the chart with its own
/// drawings, and the proposed ones faint over it. Run by hand with `--ignored` and
/// `DEGENVIEW_GALLERY_DIR`.
#[test]
#[ignore = "writes a picture when DEGENVIEW_GALLERY_DIR is set"]
fn gallery_the_ghost_of_a_question_to_draw() {
    if gallery_dir().is_none() {
        return;
    }
    let data = candles();
    let scale = scale(false);
    let t = |index: i64| index * 60_000;
    let own = [line(1, anchor(t(1), 94.0), anchor(t(8), 108.0))];
    let style = |tool: Tool| tool.default_style();
    let ghost = Ghost::new(
        1,
        2,
        [
            (
                Tool::Ellipse,
                vec![anchor(t(2), 112.0), anchor(t(5), 100.0)],
            ),
            (
                Tool::Triangle,
                vec![anchor(t(5), 92.0), anchor(t(7), 118.0), anchor(t(9), 96.0)],
            ),
            (
                Tool::Polyline,
                vec![
                    anchor(t(0), 86.0),
                    anchor(t(2), 98.0),
                    anchor(t(3), 90.0),
                    anchor(t(5), 104.0),
                ],
            ),
        ]
        .into_iter()
        .map(|(tool, points)| Drawing::build(tool, 1, &points, style(tool)).unwrap())
        .collect(),
    );
    let mut layer = DrawingLayer::default();
    let frame = DrawingFrame::new(&own, Tool::Cursor, None, 10).with_ghost(&ghost.drawings);
    let mut screen = Screen::new(vec2(1000.0, 400.0));
    let mut output = None;
    for _ in 0..3 {
        output = Some(screen.run(Vec::new(), |ui| {
            ui.allocate_rect(PLOT, Sense::hover());
            let painter = ui.painter().clone();
            let proj = projection(&data, &scale);
            for (index, bar) in data.iter().enumerate() {
                let x = proj.x(bar.open_time);
                let top = proj.point(anchor(bar.open_time, bar.high)).y;
                let bottom = proj.point(anchor(bar.open_time, bar.low)).y;
                painter.line_segment(
                    [pos2(x, top), pos2(x, bottom)],
                    egui::Stroke::new(1.0, crate::ui::theme::text_tertiary()),
                );
                let wiggle = (index as f32 % 3.0 - 1.0) * 14.0;
                painter.rect_filled(
                    Rect::from_center_size(
                        pos2(x, (top + bottom) / 2.0 + wiggle),
                        vec2(36.0, 70.0),
                    ),
                    1.0,
                    crate::ui::theme::text_tertiary(),
                );
            }
            layer.paint(&painter, &Surfaces::main_only(proj, PLOT), &frame);
        }));
    }
    screen.save("ghost-preview", output.expect("a frame was run"));
}
