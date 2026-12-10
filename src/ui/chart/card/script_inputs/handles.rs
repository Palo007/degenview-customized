//! Drag handles of a selected script's interactive inputs: a time tag and line, a price tag and
//! line, or a point, each moved with the pointer and committed on release.

use super::super::crosshair::{paint_price_tag, paint_time_tag, price_tag_rect, time_tag_rect};
use super::super::frame::{FrameData, FrameLayout};
use super::super::{ChartCard, View, overlay};
use crate::model::PriceFormat;
use crate::pine::compiler::program::InputValue;
use crate::pine::inputs::pick::{Step, Want};
use crate::ui::chart::indicator_action::{Kind, open_script_popover};
use crate::ui::drawing::layer::Projection;
use crate::ui::theme;
use eframe::egui::{self, CursorIcon, Id, Key, Pos2, Rect, Response, Sense, Stroke, Ui};

/// A selected script's handles: its steps with the time and price each holds now.
pub(in crate::ui::chart::card) struct HandleSet {
    pub instance_id: u64,
    pub steps: Vec<(Step, Option<i64>, Option<f64>)>,
}

/// What a drag changed: input ids with their new values.
pub(in crate::ui::chart::card) struct HandleMove {
    pub instance_id: u64,
    pub changes: Vec<(String, InputValue)>,
}

/// How far from a line a press still takes it.
const LINE_GRAB: f32 = 3.0;
/// The side of a point's grab square.
const POINT_GRAB: f32 = 14.0;

impl ChartCard {
    /// The handles to show now: the selected script's steps, when nothing else holds the chart.
    /// The script is compiled once per (instance, source) and the steps kept.
    pub(in crate::ui::chart::card) fn refresh_input_handles(
        &mut self,
        ctx: &egui::Context,
        chart_id: u64,
        held: bool,
    ) -> Option<HandleSet> {
        // A drawing tool, a replay or logs pick and Select portion own the pointer.
        // The origin's "Reset points" pick holds the chart too.
        if held || self.input_pick.is_some() || self.setup.pick.is_some() {
            return None;
        }
        let Some(Kind::Script(id)) = self.selected_indicator else {
            return None;
        };
        if open_script_popover(ctx) == Some((chart_id, id)) {
            return None;
        }
        let instance = self
            .instances
            .iter()
            .find(|instance| instance.id == id && instance.shows_on(self.timeframe))?;
        let stale = !matches!(&self.input_handles_cache,
            Some((cached, source, _)) if *cached == id && *source == instance.source);
        if stale {
            let steps = super::input_plan(&instance.source).steps;
            self.input_handles_cache = Some((id, instance.source.clone(), steps));
        }
        let (_, _, steps) = self.input_handles_cache.as_ref()?;
        if steps.is_empty() {
            return None;
        }
        let values = instance.input_values();
        Some(HandleSet {
            instance_id: id,
            steps: steps
                .iter()
                .map(|step| {
                    let (time, price) = step.current(&values);
                    (step.clone(), time, price)
                })
                .collect(),
        })
    }
}

/// What the pointer did to one handle this frame.
#[derive(Default)]
struct Touch {
    dragging: bool,
    hovered: bool,
    stopped: bool,
    pos: Option<Pos2>,
}

fn touch(ui: &Ui, id: Id, areas: &[Rect]) -> Touch {
    let mut touch = Touch::default();
    for (n, area) in areas.iter().enumerate() {
        let response: Response = ui.interact(*area, id.with(n), Sense::click_and_drag());
        touch.dragging |= response.dragged();
        touch.hovered |= response.hovered();
        touch.stopped |= response.drag_stopped();
        if response.dragged() || response.drag_stopped() {
            touch.pos = touch.pos.or(response.interact_pointer_pos());
        }
    }
    touch
}

/// Draws the handles over the plot and axes and returns the change a drag released this frame.
#[allow(clippy::too_many_arguments)]
pub(in crate::ui::chart::card) fn show(
    ui: &mut Ui,
    chart_id: u64,
    layout: &FrameLayout,
    view: &View,
    projection: &Projection,
    data: &FrameData,
    set: &HandleSet,
    format: PriceFormat,
    clock: &dyn Fn(i64) -> String,
) -> Option<HandleMove> {
    let (plot, rect, style) = (layout.plot, layout.rect, &layout.style);
    let painter = ui.painter().clone();
    let clipped = painter.with_clip_rect(plot);
    let line = Stroke::new(1.0, theme::with_alpha_byte(theme::text_secondary(), 110));
    let ctx = ui.ctx().clone();
    let escape = ui.input(|input| input.key_pressed(Key::Escape));
    let (any_down, released) =
        ui.input(|input| (input.pointer.any_down(), input.pointer.any_released()));
    // No button down and none just released: a drag key left over is stale.
    let idle = !any_down && !released;
    // Past the right edge the pointer snaps to the last bar, for the tag and the saved value alike.
    let bar_at = |x: f32| {
        overlay::candle_at(
            x,
            plot.left(),
            view.slot_width,
            view.lead,
            view.start,
            view.end,
        )
        .or_else(|| {
            (x >= plot.right() - 0.5)
                .then(|| view.end.checked_sub(1))
                .flatten()
        })
        .map(|index| data.bar_open_time(index))
    };
    let price_at = |y: f32| {
        let price = view.scale.price(y);
        format.plain(price).parse::<f64>().unwrap_or(price)
    };
    let mut moved = None;
    for part in [Want::Time, Want::Price, Want::Point] {
        for (index, (step, time, price)) in set.steps.iter().enumerate() {
            if step.want != part {
                continue;
            }
            let id = Id::unique(("input-handle", chart_id, set.instance_id, index));
            let drag_key = id.with("drag");
            let cancel_key = id.with("cancelled");
            let rest_x = time.map(|time| projection.x(time));
            let rest_y = price.map(|price| view.scale.y(price));
            let needs_x = part != Want::Price;
            let needs_y = part != Want::Time;
            if (needs_x && !rest_x.is_some_and(|x| plot.x_range().contains(x)))
                || (needs_y && !rest_y.is_some_and(|y| plot.y_range().contains(y)))
            {
                // Off the plot mid-drag: nothing may stay behind for the next press.
                ctx.data_mut(|data| {
                    data.remove::<Pos2>(drag_key);
                    data.remove::<bool>(cancel_key);
                });
                continue;
            }
            if idle {
                ctx.data_mut(|data| {
                    data.remove::<Pos2>(drag_key);
                    data.remove::<bool>(cancel_key);
                });
            }
            let dragged = ctx.data(|data| data.get_temp::<Pos2>(drag_key));
            let x = match (needs_x, dragged, rest_x) {
                (true, Some(at), _) => at.x.clamp(plot.left(), plot.right()),
                (true, None, Some(x)) => x,
                _ => 0.0,
            };
            let y = match (needs_y, dragged, rest_y) {
                (true, Some(at), _) => at.y.clamp(plot.top(), plot.bottom()),
                (true, None, Some(y)) => y,
                _ => 0.0,
            };
            let time_tag = needs_x.then(|| time_tag_rect(plot, rect, x, style));
            let price_tag = needs_y.then(|| price_tag_rect(plot, rect, y, style));
            let areas: Vec<Rect> = match part {
                Want::Time => vec![
                    time_tag.unwrap_or(Rect::NOTHING),
                    Rect::from_x_y_ranges(x - LINE_GRAB..=x + LINE_GRAB, plot.y_range()),
                ],
                Want::Price => vec![
                    price_tag.unwrap_or(Rect::NOTHING),
                    Rect::from_x_y_ranges(plot.x_range(), y - LINE_GRAB..=y + LINE_GRAB),
                ],
                Want::Point => vec![Rect::from_center_size(
                    Pos2::new(x, y),
                    egui::Vec2::splat(POINT_GRAB),
                )],
            };
            let touched = touch(ui, id, &areas);
            let active = touched.hovered || touched.dragging;
            let (plate, ink) = if active {
                (theme::text_primary(), theme::surface())
            } else {
                (theme::text_secondary(), theme::surface())
            };
            if touched.dragging && escape {
                // Esc ends the drag where it was: the handle goes back, the release saves nothing,
                // and the grid never sees the key.
                ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, Key::Escape));
                ctx.data_mut(|data| {
                    data.insert_temp(cancel_key, true);
                    data.remove::<Pos2>(drag_key);
                });
            }
            let cancelled = ctx
                .data(|data| data.get_temp::<bool>(cancel_key))
                .unwrap_or(false);
            if touched.dragging {
                if let (Some(at), false) = (touched.pos, cancelled) {
                    ctx.data_mut(|data| data.insert_temp(drag_key, at));
                }
                ctx.set_cursor_icon(CursorIcon::Grabbing);
                ctx.request_repaint();
            } else if touched.hovered {
                ctx.set_cursor_icon(match part {
                    Want::Time => CursorIcon::ResizeHorizontal,
                    Want::Price => CursorIcon::ResizeVertical,
                    Want::Point => CursorIcon::Move,
                });
            }
            // What the tags say: the value the pointer would drop on while dragged.
            if let Some(tag) = time_tag {
                let shown = match dragged {
                    Some(_) => bar_at(x).or(*time),
                    None => *time,
                };
                if part != Want::Point {
                    clipped.line_segment(
                        [Pos2::new(x, plot.top()), Pos2::new(x, plot.bottom())],
                        line,
                    );
                }
                if let Some(shown) = shown {
                    paint_time_tag(&painter, tag, &clock(shown), style, plate, ink);
                }
            }
            if let Some(tag) = price_tag {
                if part != Want::Point {
                    clipped.line_segment(
                        [Pos2::new(plot.left(), y), Pos2::new(plot.right(), y)],
                        line,
                    );
                }
                let shown = match dragged {
                    Some(_) => price_at(y),
                    None => price.unwrap_or_default(),
                };
                paint_price_tag(
                    &painter,
                    tag,
                    &view.scale.tag_label(format, shown),
                    style,
                    plate,
                    ink,
                );
            }
            if part == Want::Point {
                clipped.circle(
                    Pos2::new(x, y),
                    5.0,
                    theme::surface(),
                    Stroke::new(1.5, theme::text_primary()),
                );
            }
            if !touched.dragging && touched.stopped {
                ctx.data_mut(|data| {
                    data.remove::<Pos2>(drag_key);
                    data.remove::<bool>(cancel_key);
                });
                ctx.request_repaint();
                if escape || cancelled {
                    continue;
                }
                let Some(at) = touched.pos.or(dragged) else {
                    continue;
                };
                // The value saved is the one shown: the pointer clamped to the plot.
                let at = Pos2::new(
                    at.x.clamp(plot.left(), plot.right()),
                    at.y.clamp(plot.top(), plot.bottom()),
                );
                let new_time = if needs_x { bar_at(at.x) } else { None };
                let new_price = needs_y.then(|| price_at(at.y));
                if needs_x && new_time.is_none() {
                    continue;
                }
                if new_time == *time && (!needs_y || new_price == *price) {
                    continue;
                }
                if !needs_x && new_price == *price {
                    continue;
                }
                moved = Some(HandleMove {
                    instance_id: set.instance_id,
                    changes: step.values(new_time, new_price),
                });
            }
        }
    }
    moved
}
