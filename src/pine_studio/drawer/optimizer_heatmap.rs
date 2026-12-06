//! The Optimizer's heatmap: for exactly two picked inputs, one square per combination, coloured by
//! the score of the run. Drawn straight with the painter; a click selects the combination (the same
//! `Action::Select` as a row of the table), the pointer shows its inputs and score.

use super::optimizer_results::score_text;
use super::tab_chrome::{self as chrome, SECTION, card};
use crate::i18n::tr;
use crate::pine::compiler::program::InputValue;
use crate::pine::strategy::optimizer::{Axis, Cell, Heatmap, Metric};
use crate::pine_studio::optimizer::Action;
use crate::ui::{kit, theme};
use eframe::egui::{
    self, Align2, Color32, Rect, Sense, Stroke, StrokeKind, Ui, epaint::TextShape, pos2, vec2,
};

/// The biggest square.
const MAX_CELL: f32 = 28.0;
/// Under this a square is too small to see; the heatmap is replaced by a caption.
const MIN_CELL: f32 = 3.0;
/// The grid is never taller than this (a 100 by 100 grid at 3 px is 300).
const MAX_GRID_HEIGHT: f32 = 360.0;
/// Room for the card's edges, the y axis title and the y value labels.
const PAD: f32 = 10.0;
const TITLE_SIDE: f32 = 14.0;
const LABEL_SIDE: f32 = 40.0;
/// The x axis title and the x value labels above the grid.
const TITLE_ROW: f32 = 18.0;
const LABEL_ROW: f32 = 16.0;
/// A label needs about this much room along its axis.
const X_LABEL_ROOM: f32 = 38.0;
const Y_LABEL_ROOM: f32 = 14.0;
/// The grid area is at least this tall, so the y title has room to read.
const MIN_GRID_HEIGHT: f32 = 60.0;
const LOW_ALPHA: f32 = 40.0;
const HIGH_ALPHA: f32 = 220.0;
const LOSS_ALPHA: u8 = 50;

const TOO_MANY: &str = "Too many values for a heatmap; narrow the ranges.";

/// The size of the squares and how often a value label is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Layout {
    pub cell: f32,
    pub stride_x: usize,
    pub stride_y: usize,
}

/// The layout for a card `width` wide and `xs` by `ys` values, or None when the squares would be
/// under 3 px.
pub(super) fn layout(width: f32, xs: usize, ys: usize) -> Option<Layout> {
    if xs == 0 || ys == 0 {
        return None;
    }
    let room = width - PAD * 2.0 - TITLE_SIDE - LABEL_SIDE;
    let cell = MAX_CELL
        .min(room / xs as f32)
        .min(MAX_GRID_HEIGHT / ys as f32);
    if cell < MIN_CELL {
        return None;
    }
    Some(Layout {
        cell,
        stride_x: (X_LABEL_ROOM / cell).ceil().max(1.0) as usize,
        stride_y: (Y_LABEL_ROOM / cell).ceil().max(1.0) as usize,
    })
}

/// The colour of a square: green, stronger the nearer the score is to `best` (from `worst`); a
/// faint red when the combination lost money; nothing for a combination without a score.
pub(super) fn cell_tone(cell: Option<&Cell>, best: f64, worst: f64) -> Color32 {
    let Some(cell) = cell else {
        return Color32::TRANSPARENT;
    };
    if cell.net_profit < 0.0 {
        let c = theme::DOWN;
        return Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), LOSS_ALPHA);
    }
    let span = best - worst;
    let t = if span > 0.0 && cell.score.is_finite() {
        ((cell.score - worst) / span).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let alpha = LOW_ALPHA + (HIGH_ALPHA - LOW_ALPHA) * t as f32;
    let c = theme::UP;
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha.round() as u8)
}

/// A value as a short label: floats keep at most four decimals.
fn label(value: &InputValue) -> String {
    match value {
        InputValue::Int(v) => v.to_string(),
        InputValue::Float(v) => {
            let text = format!("{v:.4}");
            text.trim_end_matches('0').trim_end_matches('.').to_owned()
        }
        InputValue::Bool(v) => v.to_string(),
        InputValue::String(v) | InputValue::Source(v) => v.clone(),
        InputValue::Color(v) => format!("#{v:06x}"),
    }
}

fn axis_title(axes: &[Axis], i: usize) -> String {
    axes.get(i).map_or_else(String::new, |a| a.title.clone())
}

/// The square at column `x`, row `y` (row 0 on top) of a grid whose top-left is `origin`.
fn cell_rect(origin: egui::Pos2, cell: f32, x: usize, y: usize) -> Rect {
    Rect::from_min_size(
        pos2(origin.x + x as f32 * cell, origin.y + y as f32 * cell),
        vec2(cell, cell),
    )
}

/// The column and row under `at`, if it is inside the grid.
fn cell_at(
    origin: egui::Pos2,
    cell: f32,
    xs: usize,
    ys: usize,
    at: egui::Pos2,
) -> Option<(usize, usize)> {
    let (dx, dy) = ((at.x - origin.x) / cell, (at.y - origin.y) / cell);
    if dx < 0.0 || dy < 0.0 {
        return None;
    }
    let (x, y) = (dx as usize, dy as usize);
    (x < xs && y < ys).then_some((x, y))
}

/// What the pointer shows over a square.
fn tooltip(heatmap: &Heatmap, axes: &[Axis], metric: Metric, x: usize, y: usize) -> String {
    let inputs = format!(
        "{} = {} \u{b7} {} = {}",
        axis_title(axes, 0),
        label(&heatmap.xs[x]),
        axis_title(axes, 1),
        label(&heatmap.ys[y]),
    );
    match &heatmap.cells[y * heatmap.xs.len() + x] {
        Some(cell) => format!(
            "{inputs} \u{b7} {} {}",
            metric.title(),
            score_text(metric, cell.score)
        ),
        None => format!("{inputs} \u{b7} not scored"),
    }
}

/// The heatmap card with its title, or a caption when there are too many values. Returns the
/// `Select` of a clicked square.
pub(super) fn show(
    ui: &mut Ui,
    heatmap: &Heatmap,
    axes: &[Axis],
    metric: Metric,
    selected: Option<usize>,
) -> Option<Action> {
    let (nx, ny) = (heatmap.xs.len(), heatmap.ys.len());
    ui.add_space(SECTION);
    chrome::caption(ui, tr!("Heatmap"));
    let Some(layout) = layout(ui.available_width(), nx, ny) else {
        chrome::footnote(ui, TOO_MANY);
        return None;
    };
    let scores = heatmap
        .cells
        .iter()
        .flatten()
        .map(|c| c.score)
        .filter(|s| s.is_finite());
    let best = scores.clone().fold(f64::NEG_INFINITY, f64::max);
    let worst = scores.fold(f64::INFINITY, f64::min);
    let action = card(ui, |ui| {
        let grid_height = (layout.cell * ny as f32).max(MIN_GRID_HEIGHT);
        let height = TITLE_ROW + LABEL_ROW + grid_height + PAD;
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
        let origin = pos2(
            rect.left() + PAD + TITLE_SIDE + LABEL_SIDE,
            rect.top() + TITLE_ROW + LABEL_ROW,
        );
        let painter = ui.painter().with_clip_rect(rect);
        let grid_width = layout.cell * nx as f32;
        let text = |ui: &Ui, text: &str, size: f32, color: Color32, width: f32| {
            kit::digits(ui, text, size, kit::MEDIUM, color, width)
        };
        // The x title over the grid, the y title turned on its side at the left.
        let x_title = text(
            ui,
            &axis_title(axes, 0),
            kit::size::CAPTION,
            theme::text_secondary(),
            grid_width.max(60.0),
        );
        painter.galley(
            pos2(origin.x, rect.top() + 2.0),
            x_title,
            Color32::PLACEHOLDER,
        );
        let y_title = text(
            ui,
            &axis_title(axes, 1),
            kit::size::CAPTION,
            theme::text_secondary(),
            grid_height,
        );
        let (w, h) = (y_title.size().x, y_title.size().y);
        let _ = h;
        painter.add(
            TextShape::new(
                pos2(rect.left() + PAD, origin.y + grid_height / 2.0 + w / 2.0),
                y_title,
                theme::text_secondary(),
            )
            .with_angle(-std::f32::consts::FRAC_PI_2),
        );
        // Value labels on both edges, every k-th so they fit.
        for (i, value) in heatmap.xs.iter().enumerate().step_by(layout.stride_x) {
            let at = pos2(origin.x + (i as f32 + 0.5) * layout.cell, origin.y - 2.0);
            painter.text(
                at,
                Align2::CENTER_BOTTOM,
                label(value),
                egui::FontId::proportional(kit::size::CAPTION),
                theme::text_tertiary(),
            );
        }
        for (i, value) in heatmap.ys.iter().enumerate().step_by(layout.stride_y) {
            let at = pos2(origin.x - 4.0, origin.y + (i as f32 + 0.5) * layout.cell);
            painter.text(
                at,
                Align2::RIGHT_CENTER,
                label(value),
                egui::FontId::proportional(kit::size::CAPTION),
                theme::text_tertiary(),
            );
        }
        // The squares.
        let mut chosen = None;
        for y in 0..ny {
            for x in 0..nx {
                let cell = heatmap.cells[y * nx + x].as_ref();
                let square = cell_rect(origin, layout.cell, x, y);
                match cell {
                    Some(_) => {
                        painter.rect_filled(square, 0.0, cell_tone(cell, best, worst));
                    }
                    None => {
                        painter.rect_stroke(
                            square,
                            0.0,
                            Stroke::new(1.0, theme::border()),
                            StrokeKind::Inside,
                        );
                    }
                }
                if cell.is_some_and(|c| Some(c.row) == selected) {
                    chosen = Some(square);
                }
            }
        }
        if let Some(square) = chosen {
            painter.rect_stroke(
                square,
                0.0,
                Stroke::new(1.0, theme::text_primary()),
                StrokeKind::Outside,
            );
        }
        let over = response
            .hover_pos()
            .and_then(|at| cell_at(origin, layout.cell, nx, ny, at));
        let clicked = response.clicked();
        if let Some((x, y)) = over {
            response.on_hover_text(tooltip(heatmap, axes, metric, x, y));
        }
        over.filter(|_| clicked)
            .and_then(|(x, y)| heatmap.cells[y * nx + x].as_ref())
            .map(|cell| Action::Select(cell.row))
    });
    chrome::footnote(
        ui,
        tr!("Stronger colour is better. Red squares lost money."),
    );
    action
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(score: f64, net: f64) -> Cell {
        Cell {
            score,
            row: 0,
            net_profit: net,
        }
    }

    #[test]
    fn tone_grows_with_the_score_and_is_clear_without_one() {
        let alpha = |s: f64| cell_tone(Some(&cell(s, 10.0)), 100.0, 0.0).a();
        assert!(alpha(0.0) < alpha(50.0) && alpha(50.0) < alpha(100.0));
        assert_eq!(alpha(0.0), LOW_ALPHA as u8);
        assert_eq!(alpha(100.0), HIGH_ALPHA as u8);
        assert_eq!(cell_tone(None, 100.0, 0.0), Color32::TRANSPARENT);
        // One score only: every square is the strongest.
        assert_eq!(
            cell_tone(Some(&cell(5.0, 1.0)), 5.0, 5.0).a(),
            HIGH_ALPHA as u8
        );
    }

    #[test]
    fn a_losing_combination_is_a_faint_red_whatever_its_score() {
        let tone = cell_tone(Some(&cell(100.0, -1.0)), 100.0, 0.0);
        // Red, not green, at the faint alpha.
        assert_eq!(tone.a(), LOSS_ALPHA);
        assert!(tone.r() > tone.g());
    }

    #[test]
    fn squares_and_labels_fit_narrow_and_wide_cards() {
        for width in [380.0_f32, 1000.0] {
            for (nx, ny) in [(1, 1), (5, 9), (30, 30), (100, 100)] {
                let l = layout(width, nx, ny).expect("fits");
                let used = PAD * 2.0 + TITLE_SIDE + LABEL_SIDE + l.cell * nx as f32;
                assert!(used <= width + 0.01, "{width} {nx}x{ny}: {used}");
                assert!(l.cell * ny as f32 <= MAX_GRID_HEIGHT + 0.01);
                assert!(l.cell >= MIN_CELL && l.cell <= MAX_CELL);
                // Labels at the stride do not overlap.
                assert!(l.stride_x as f32 * l.cell >= X_LABEL_ROOM - 0.01);
                assert!(l.stride_y as f32 * l.cell >= Y_LABEL_ROOM - 0.01);
            }
        }
        assert_eq!(layout(1000.0, 3, 3).unwrap().cell, MAX_CELL);
        assert_eq!(layout(1000.0, 3, 3).unwrap().stride_x, 2);
    }

    #[test]
    fn too_many_values_give_no_layout() {
        assert_eq!(layout(380.0, 150, 10), None);
        assert_eq!(layout(380.0, 10, 200), None);
        assert_eq!(layout(380.0, 0, 5), None);
    }

    #[test]
    fn the_square_under_the_pointer_is_found() {
        let origin = pos2(100.0, 50.0);
        assert_eq!(cell_at(origin, 10.0, 3, 2, pos2(100.5, 50.5)), Some((0, 0)));
        assert_eq!(cell_at(origin, 10.0, 3, 2, pos2(129.0, 69.0)), Some((2, 1)));
        assert_eq!(cell_at(origin, 10.0, 3, 2, pos2(130.0, 55.0)), None);
        assert_eq!(cell_at(origin, 10.0, 3, 2, pos2(99.0, 55.0)), None);
        assert_eq!(cell_at(origin, 10.0, 3, 2, pos2(105.0, 70.0)), None);
    }

    #[test]
    fn labels_trim_float_noise() {
        assert_eq!(label(&InputValue::Float(0.5)), "0.5");
        assert_eq!(label(&InputValue::Float(2.0)), "2");
        assert_eq!(label(&InputValue::Float(0.30000000000000004)), "0.3");
        assert_eq!(label(&InputValue::Int(9)), "9");
    }

    fn grid() -> (Heatmap, Vec<Axis>) {
        use crate::pine::strategy::optimizer::Range;
        let axis = |id: &str| Axis {
            id: id.into(),
            title: id.into(),
            range: Range::List(vec![InputValue::Int(1), InputValue::Int(2)]),
        };
        let cells = (0..4)
            .map(|i| {
                Some(Cell {
                    score: i as f64,
                    row: 10 + i,
                    net_profit: 5.0,
                })
            })
            .collect();
        let heatmap = Heatmap {
            xs: vec![InputValue::Int(1), InputValue::Int(2)],
            ys: vec![InputValue::Int(1), InputValue::Int(2)],
            cells,
        };
        (heatmap, vec![axis("fast"), axis("slow")])
    }

    #[test]
    fn the_tooltip_names_both_inputs_and_the_score() {
        let (heatmap, axes) = grid();
        let text = tooltip(&heatmap, &axes, Metric::NetProfit, 1, 0);
        assert!(
            text.starts_with("fast = 2 \u{b7} slow = 1 \u{b7} "),
            "{text}"
        );
        assert!(text.contains("Net profit"), "{text}");
    }

    #[test]
    fn clicking_a_square_selects_its_row() {
        use crate::ui::render_tests::Screen;
        use eframe::egui::{Event, Modifiers, PointerButton};
        let (heatmap, axes) = grid();
        let mut screen = Screen::new(vec2(380.0, 300.0));
        let frame = |screen: &mut Screen, events: Vec<Event>| {
            let mut action = None;
            screen.run(events, |ui| {
                action = show(ui, &heatmap, &axes, Metric::NetProfit, Some(11));
            });
            action
        };
        frame(&mut screen, Vec::new());
        let mut seen = Vec::new();
        for y in (20..200).step_by(4) {
            for x in (60..200).step_by(4) {
                let at = pos2(x as f32, y as f32);
                frame(&mut screen, vec![Event::PointerMoved(at)]);
                for pressed in [true, false] {
                    seen.extend(frame(
                        &mut screen,
                        vec![Event::PointerButton {
                            pos: at,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: Modifiers::NONE,
                        }],
                    ));
                }
            }
        }
        for row in 10..14 {
            assert!(
                seen.contains(&Action::Select(row)),
                "no row {row} in {seen:?}"
            );
        }
    }
}
