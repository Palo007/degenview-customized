//! Rows for property dialogs: a checkbox that toggles from its box and its label, a label column
//! with the control beside it, section captions, (i) tips and lines that wrap their controls.

#![allow(dead_code)] // the Pine inputs form (S8) uses the rest of these

use super::outline;
use crate::ui::icons::{self, Icon};
use crate::ui::kit::{self, MEDIUM, REGULAR};
use crate::ui::theme;
use eframe::egui::{
    self, Color32, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, WidgetType,
    vec2,
};

/// The width of the label column; controls start at this x.
pub const LABEL_WIDTH: f32 = 160.0;
/// The side of a checkbox.
pub const BOX: f32 = 18.0;
/// The gap between rows.
const ROW_GAP: f32 = 12.0;

/// How many of a group's choices are ticked.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tick {
    None,
    Some,
    All,
}

/// A checkbox: an outline, a grey square with a tick, or one with a dash for some.
pub fn paint_checkbox(painter: &egui::Painter, rect: Rect, tick: Tick) {
    if tick == Tick::None {
        painter.rect_stroke(
            rect,
            3.0,
            Stroke::new(1.2, theme::with_alpha(theme::text_secondary(), 0.7)),
            StrokeKind::Inside,
        );
        return;
    }
    painter.rect_filled(rect, 3.0, checkbox_fill());
    let at = |x: f32, y: f32| rect.min + vec2(rect.width() * x, rect.height() * y);
    let stroke = Stroke::new(1.6, Color32::WHITE);
    if tick == Tick::All {
        painter.line_segment([at(0.24, 0.52), at(0.43, 0.72)], stroke);
        painter.line_segment([at(0.43, 0.72), at(0.78, 0.30)], stroke);
    } else {
        painter.line_segment([at(0.25, 0.5), at(0.75, 0.5)], stroke);
    }
}

/// The grey of a ticked checkbox, dark enough to keep its white tick legible in both appearances.
fn checkbox_fill() -> Color32 {
    if theme::is_light() {
        Color32::from_gray(118)
    } else {
        Color32::from_rgb(88, 98, 104)
    }
}

/// A bare checkbox. Toggles on a click or on Space while focused; dimmed and inert when disabled.
pub fn checkbox(ui: &mut Ui, value: &mut bool) -> Response {
    let (rect, mut response) = ui.allocate_exact_size(Vec2::splat(BOX), Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    let checked = *value;
    response
        .widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), checked, ""));
    if ui.is_rect_visible(rect) {
        let tick = if checked { Tick::All } else { Tick::None };
        if ui.is_enabled() {
            paint_checkbox(ui.painter(), rect, tick);
        } else {
            let mut painter = ui.painter().clone();
            painter.set_opacity(0.4);
            paint_checkbox(&painter, rect, tick);
        }
    }
    response
}

/// A checkbox with its label; the label toggles it too. Returns whether the value changed.
pub fn check_row(ui: &mut Ui, label: &str, value: &mut bool, tip: Option<&str>) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        changed |= checkbox(ui, value).changed();
        let color = if ui.is_enabled() {
            theme::text_primary()
        } else {
            theme::with_alpha(theme::text_primary(), 0.4)
        };
        let text = kit::galley(ui, label, 13.0, REGULAR, color, 600.0);
        let (rect, response) = ui.allocate_exact_size(text.size(), Sense::click());
        ui.painter().galley(rect.min, text, color);
        if response.clicked() {
            *value = !*value;
            changed = true;
        }
        if let Some(tip) = tip {
            info_tip(ui, tip);
        }
    });
    changed
}

/// A label in the label column and a control starting at `LABEL_WIDTH`.
pub fn prop_row<R>(
    ui: &mut Ui,
    label: &str,
    tip: Option<&str>,
    control: impl FnOnce(&mut Ui) -> R,
) -> R {
    prop_row_in(ui, LABEL_WIDTH, label, tip, control)
}

/// [`prop_row`] with a label column `label_width` wide, for a page whose controls need the room.
pub fn prop_row_in<R>(
    ui: &mut Ui,
    label_width: f32,
    label: &str,
    tip: Option<&str>,
    control: impl FnOnce(&mut Ui) -> R,
) -> R {
    ui.add_space(ROW_GAP / 2.0);
    let out = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.set_min_height(outline::HEIGHT);
            let (rect, _) =
                ui.allocate_exact_size(vec2(label_width, outline::HEIGHT), Sense::hover());
            let text = kit::galley(
                ui,
                label,
                13.0,
                MEDIUM,
                theme::text_primary(),
                label_width - 24.0,
            );
            let width = text.size().x;
            ui.painter().galley(
                egui::pos2(rect.left(), rect.center().y - text.size().y / 2.0),
                text,
                theme::text_primary(),
            );
            if let Some(tip) = tip {
                let at = Rect::from_min_size(
                    egui::pos2(rect.left() + width + 4.0, rect.center().y - 8.0),
                    Vec2::splat(16.0),
                );
                icons::paint(ui.painter(), at, Icon::InfoCircle, theme::text_secondary());
                ui.interact(at, ui.id().with(("tip", label)), Sense::hover())
                    .on_hover_text(tip);
            }
            control(ui)
        })
        .inner;
    ui.add_space(ROW_GAP / 2.0);
    out
}

/// An uppercase caption over a group of rows, 18 above it except at the top of the page.
pub fn prop_section(ui: &mut Ui, title: &str) {
    if ui.cursor().min.y > ui.min_rect().min.y + 0.5 {
        ui.add_space(18.0);
    }
    ui.label(
        egui::RichText::new(title.to_uppercase())
            .size(11.0)
            .color(theme::text_secondary()),
    );
    ui.add_space(4.0);
}

/// A 16 px (i) that shows its text on hover.
pub fn info_tip(ui: &mut Ui, text: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
    icons::paint(
        ui.painter(),
        rect,
        Icon::InfoCircle,
        theme::text_secondary(),
    );
    response.on_hover_text(text)
}

/// Controls on one line that wrap when too wide; wrapped lines are indented past a checkbox.
pub fn inline_line<R>(ui: &mut Ui, body: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(12.0, 8.0);
        body(ui)
    })
    .inner
}

/// The indent of a wrapped line under a checkbox and its gap.
pub const WRAP_INDENT: f32 = BOX + 6.0;

/// Runs `body` dimmed and inert when `enabled` is false.
pub fn dimmed<R>(ui: &mut Ui, enabled: bool, body: impl FnOnce(&mut Ui) -> R) -> R {
    ui.add_enabled_ui(enabled, body).inner
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Context, Event, Key, Modifiers, PointerButton, RawInput, pos2};

    /// A warm-up frame without input (egui hit-tests against the last frame's widgets), then one
    /// with `events`.
    fn frame(ctx: &Context, events: Vec<Event>, mut body: impl FnMut(&mut Ui)) {
        for events in [Vec::new(), events] {
            let input = RawInput {
                events,
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 200.0))),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| body(ui));
            output.textures_delta.clear();
        }
    }

    fn click(at: egui::Pos2) -> Vec<Event> {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        vec![Event::PointerMoved(at), button(true), button(false)]
    }

    #[test]
    fn clicking_the_box_or_the_label_toggles() {
        let ctx = Context::default();
        let mut value = false;
        frame(&ctx, Vec::new(), |ui| {
            check_row(ui, "Label", &mut value, None);
        });
        for at in [pos2(9.0, 12.0), pos2(40.0, 12.0)] {
            let before = value;
            frame(&ctx, click(at), |ui| {
                check_row(ui, "Label", &mut value, None);
            });
            assert_ne!(before, value, "click at {at:?}");
        }
    }

    #[test]
    fn space_toggles_a_focused_box_and_a_disabled_box_ignores_clicks() {
        let ctx = Context::default();
        let mut value = false;
        let mut id = None;
        frame(&ctx, Vec::new(), |ui| {
            id = Some(checkbox(ui, &mut value).id);
        });
        ctx.memory_mut(|m| m.request_focus(id.expect("id")));
        let space = Event::Key {
            key: Key::Space,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let release = Event::Key {
            key: Key::Space,
            physical_key: None,
            pressed: false,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        frame(&ctx, vec![space, release], |ui| {
            checkbox(ui, &mut value);
        });
        assert!(value, "Space ticks the focused box");
        let mut off = false;
        frame(&ctx, click(pos2(9.0, 9.0)), |ui| {
            ui.add_enabled_ui(false, |ui| checkbox(ui, &mut off));
        });
        assert!(!off);
    }

    #[test]
    fn an_info_tip_is_a_sixteen_pixel_target() {
        let ctx = Context::default();
        let mut size = Vec2::ZERO;
        frame(&ctx, Vec::new(), |ui| {
            size = info_tip(ui, "Tip text").rect.size();
        });
        assert_eq!(size, Vec2::splat(16.0));
    }

    /// Pictures of every primitive in both themes. Run by hand with `DEGENVIEW_GALLERY_DIR` set.
    #[test]
    #[ignore = "writes images for a person to look at"]
    fn gallery_of_the_props() {
        use crate::ui::render_tests::{Screen, gallery_dir};
        if gallery_dir().is_none() {
            return;
        }
        let _restore = theme::RestoreDefaultTheme;
        for light in [false, true] {
            let mut screen = Screen::new(vec2(520.0, 360.0));
            screen.ctx.set_theme(if light {
                egui::ThemePreference::Light
            } else {
                egui::ThemePreference::Dark
            });
            let (mut a, mut b) = (true, false);
            let mut last = None;
            for _ in 0..4 {
                last = Some(screen.run(Vec::new(), |ui| {
                    theme::sync(ui.ctx());
                    egui::CentralPanel::default().show(ui, |ui| {
                        prop_section(ui, "Style");
                        check_row(ui, "Checked row", &mut a, Some("A tip"));
                        check_row(ui, "Unchecked row", &mut b, None);
                        dimmed(ui, false, |ui| check_row(ui, "Disabled row", &mut a, None));
                        prop_row(ui, "Line", Some("Tip"), |ui| {
                            let mut c = a;
                            checkbox(ui, &mut c);
                        });
                        prop_section(ui, "Text");
                        inline_line(ui, |ui| {
                            let mut c = b;
                            checkbox(ui, &mut c);
                            ui.label("Inline control");
                            info_tip(ui, "Tip");
                        });
                    });
                }));
            }
            screen.save(
                if light { "props-light" } else { "props-dark" },
                last.expect("ran"),
            );
        }
    }
}
