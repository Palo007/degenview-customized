//! The plot-type button of a Style row and its menu: TradingView's list of plot types with a
//! "Price line" switch on top. The button is a bare glyph with a hover tint, no tile.

use crate::pine::outputs::plot_kind::PlotKind;
use crate::ui::kit::{self, MenuRow};
use crate::ui::theme;
use eframe::egui::{self, Color32, Id, Painter, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};

/// The button's side.
pub const BUTTON: f32 = 28.0;
const GLYPH: f32 = 16.0;
const ROW_HEIGHT: f32 = 24.0;
/// Text standing in for the switch when the menu is measured, so the row is as wide as the switch.
const SWITCH_SLOT: &str = "0000";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlotTypeEdit {
    Kind(PlotKind),
    PriceLine(bool),
    /// Circles and crosses joined by a line.
    Join(bool),
}

/// The button (a square of `side`) for the plot `name`, showing `kind`. Returns what the menu
/// changed this frame.
pub fn button(
    ui: &mut Ui,
    id: Id,
    name: &str,
    kind: PlotKind,
    price_line: bool,
    join: bool,
    side: f32,
) -> Option<PlotTypeEdit> {
    button_seen(ui, id, name, kind, price_line, join, side, &mut Vec::new())
}

#[allow(clippy::too_many_arguments)]
/// [`button`], also reporting where each menu row was drawn (the tests click there).
fn button_seen(
    ui: &mut Ui,
    id: Id,
    name: &str,
    kind: PlotKind,
    price_line: bool,
    join: bool,
    side: f32,
    seen: &mut Vec<(Option<PlotKind>, Rect)>,
) -> Option<PlotTypeEdit> {
    let (rect, response) = ui.allocate_exact_size(vec2(side, side), Sense::click());
    let response =
        crate::ui::accessibility::label(response, format!("{name}: plot type, {}", kind.label()))
            .on_hover_text("Plot type");
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, 5.0, theme::selected_tint(true));
    }
    glyph(
        ui.painter(),
        Rect::from_center_size(rect.center(), vec2(GLYPH, GLYPH)),
        kind,
        theme::text_primary(),
    );
    let response = response.interact(Sense::click());
    let _ = id;
    let labels = menu_labels(kind);
    kit::fitted_menu_rows_closing(
        ui,
        &response,
        egui::RectAlign::BOTTOM_START,
        &labels,
        egui::PopupCloseBehavior::CloseOnClickOutside,
        |ui| menu_body(ui, kind, price_line, join, seen),
    )
    .flatten()
}

fn menu_body(
    ui: &mut Ui,
    kind: PlotKind,
    price_line: bool,
    join: bool,
    seen: &mut Vec<(Option<PlotKind>, Rect)>,
) -> Option<PlotTypeEdit> {
    let mut edit = None;
    if let Some(on) = switch_row(ui, "Price line", price_line, seen) {
        edit = Some(PlotTypeEdit::PriceLine(on));
    }
    if joinable(kind)
        && let Some(on) = switch_row(ui, "Connect points", join, seen)
    {
        edit = Some(PlotTypeEdit::Join(on));
    }
    kit::menu_separator(ui);
    for k in PlotKind::ALL {
        let paint = move |painter: &Painter, rect: Rect, ink: Color32| glyph(painter, rect, k, ink);
        let mut menu_row = MenuRow::new(k.label());
        menu_row.glyph = Some(&paint);
        menu_row.current = k == kind;
        let response = kit::menu_row(ui, menu_row);
        seen.push((Some(k), response.rect));
        if response.clicked() {
            edit = Some(PlotTypeEdit::Kind(k));
            ui.close();
        }
    }
    edit
}

/// Whether `kind` draws separate points that a line can join.
pub fn joinable(kind: PlotKind) -> bool {
    matches!(kind, PlotKind::Circles | PlotKind::Cross)
}

/// The rows the menu is measured by: the switches, then the plot types.
fn menu_labels(kind: PlotKind) -> Vec<(&'static str, Option<&'static str>)> {
    let mut labels = vec![("Price line", Some(SWITCH_SLOT))];
    if joinable(kind) {
        labels.push(("Connect points", Some(SWITCH_SLOT)));
    }
    labels.extend(PlotKind::ALL.iter().map(|kind| (kind.label(), None)));
    labels
}

/// A menu row with `label` and a switch at its right; the new value when it was clicked.
fn switch_row(
    ui: &mut Ui,
    label: &str,
    value: bool,
    seen: &mut Vec<(Option<PlotKind>, Rect)>,
) -> Option<bool> {
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_HEIGHT), Sense::hover());
    seen.push((None, row));
    ui.painter().text(
        pos2(row.left() + 14.0, row.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(kit::size::BODY),
        theme::text_primary(),
    );
    let mut on = value;
    let switch = Rect::from_center_size(
        pos2(row.right() - 14.0 - 16.0, row.center().y),
        vec2(32.0, 18.0),
    );
    kit::switch(
        &mut ui.new_child(egui::UiBuilder::new().max_rect(switch)),
        &mut on,
        label,
    )
    .clicked()
    .then_some(on)
}

/// A miniature of what the type draws, in `ink`, inside `rect`.
pub fn glyph(painter: &Painter, rect: Rect, kind: PlotKind, ink: Color32) {
    let at = |x: f32, y: f32| {
        pos2(
            rect.left() + rect.width() * x,
            rect.top() + rect.height() * y,
        )
    };
    let stroke = Stroke::new(1.2, ink);
    let polyline = |points: &[(f32, f32)]| {
        painter.add(Shape::line(
            points.iter().map(|(x, y)| at(*x, *y)).collect(),
            stroke,
        ));
    };
    match kind {
        PlotKind::Line => polyline(&WAVE),
        PlotKind::LineBr => {
            polyline(&WAVE[..3]);
            polyline(&WAVE[4..]);
        }
        PlotKind::Stepline => polyline(&STEPS),
        PlotKind::SteplineBr => {
            polyline(&STEPS[..3]);
            polyline(&STEPS[4..]);
        }
        PlotKind::SteplineDiamond => {
            polyline(&STEPS);
            for (x, y) in [STEPS[1], STEPS[3]] {
                let r = 0.14;
                painter.add(Shape::closed_line(
                    vec![at(x - r, y), at(x, y - r), at(x + r, y), at(x, y + r)],
                    stroke,
                ));
            }
        }
        PlotKind::Histogram => {
            for (i, top) in [0.5, 0.25, 0.65, 0.4, 0.15, 0.55].into_iter().enumerate() {
                let x = 0.08 + i as f32 * 0.168;
                painter.line_segment([at(x, 0.9), at(x, top)], stroke);
            }
        }
        PlotKind::Cross => {
            for (x, y) in [(0.18, 0.62), (0.5, 0.3), (0.82, 0.55)] {
                let r = 0.12;
                painter.line_segment([at(x - r, y), at(x + r, y)], stroke);
                painter.line_segment([at(x, y - r), at(x, y + r)], stroke);
            }
        }
        PlotKind::Area => {
            polyline(&WAVE);
            painter.line_segment(
                [at(0.0, 0.9), at(1.0, 0.9)],
                Stroke::new(1.0, ink.gamma_multiply(0.4)),
            );
        }
        PlotKind::AreaBr => {
            polyline(&WAVE[..3]);
            polyline(&WAVE[4..]);
            painter.line_segment(
                [at(0.0, 0.9), at(1.0, 0.9)],
                Stroke::new(1.0, ink.gamma_multiply(0.4)),
            );
        }
        PlotKind::Columns => {
            for (x, top) in [(0.1, 0.5), (0.4, 0.25), (0.7, 0.6)] {
                painter.rect_filled(Rect::from_min_max(at(x, top), at(x + 0.2, 0.9)), 0.0, ink);
            }
        }
        PlotKind::Circles => {
            for (x, y) in [(0.17, 0.62), (0.5, 0.32), (0.83, 0.56)] {
                painter.circle_stroke(at(x, y), rect.width() * 0.11, stroke);
            }
        }
    }
}

/// A wave in five points, the fourth leg is what the "with breaks" glyphs leave out.
const WAVE: [(f32, f32); 6] = [
    (0.0, 0.7),
    (0.2, 0.3),
    (0.4, 0.6),
    (0.5, 0.5),
    (0.6, 0.45),
    (1.0, 0.2),
];

/// A step line: a run, a rise, a run, a fall, a run (the gap sits between the third and fourth).
const STEPS: [(f32, f32); 6] = [
    (0.0, 0.7),
    (0.3, 0.7),
    (0.3, 0.3),
    (0.55, 0.3),
    (0.55, 0.55),
    (1.0, 0.55),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::render_tests::{Screen, gallery_dir};
    use crate::ui::theme::AppTheme;

    /// A harness: a button drawn every frame; the picks it reports, where its rows were drawn.
    struct Harness {
        screen: Screen,
        picked: Vec<PlotTypeEdit>,
        seen: Vec<(Option<PlotKind>, Rect)>,
        price_line: bool,
        kind: PlotKind,
    }

    impl Harness {
        fn new() -> Self {
            Self {
                screen: Screen::new(vec2(400.0, 500.0)),
                picked: Vec::new(),
                seen: Vec::new(),
                price_line: false,
                kind: PlotKind::Line,
            }
        }

        fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
            let (picked, seen, price_line, kind) =
                (&mut self.picked, &mut self.seen, self.price_line, self.kind);
            self.screen.run(events, |ui| {
                seen.clear();
                if let Some(edit) = button_seen(
                    ui,
                    Id::unique("plot"),
                    "Plot 1",
                    kind,
                    price_line,
                    false,
                    BUTTON,
                    seen,
                ) {
                    picked.push(edit);
                }
            })
        }

        fn click(&mut self, at: egui::Pos2) {
            let button = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            self.frame(vec![egui::Event::PointerMoved(at)]);
            self.frame(vec![button(true)]);
            self.frame(vec![button(false)]);
            for _ in 0..3 {
                self.frame(Vec::new());
            }
        }

        fn open(&mut self) {
            for _ in 0..2 {
                self.frame(Vec::new());
            }
            self.click(pos2(14.0, 14.0));
        }

        fn row(&self, kind: Option<PlotKind>) -> Rect {
            self.seen
                .iter()
                .find(|(k, _)| *k == kind)
                .expect("the menu is open")
                .1
        }

        fn menu_open(&self) -> bool {
            egui::Popup::is_any_open(&self.screen.ctx)
        }
    }

    #[test]
    fn a_click_opens_the_menu_without_an_edit() {
        let mut harness = Harness::new();
        harness.open();
        assert!(harness.menu_open());
        assert!(harness.picked.is_empty());
        assert_eq!(harness.seen.len(), 12);
    }

    #[test]
    fn picking_a_type_reports_it_and_closes_the_menu() {
        let mut harness = Harness::new();
        harness.open();
        let at = harness.row(Some(PlotKind::Stepline)).center();
        harness.click(at);
        assert_eq!(harness.picked, vec![PlotTypeEdit::Kind(PlotKind::Stepline)]);
        assert!(!harness.menu_open());
    }

    #[test]
    fn the_price_line_switch_reports_and_keeps_the_menu_open() {
        let mut harness = Harness::new();
        harness.open();
        let row = harness.row(None);
        harness.click(pos2(row.right() - 30.0, row.center().y));
        assert_eq!(harness.picked.first(), Some(&PlotTypeEdit::PriceLine(true)));
        assert!(harness.menu_open());
    }

    #[test]
    fn connect_points_is_offered_for_circles_and_crosses_only() {
        let mut harness = Harness::new();
        harness.open();
        assert_eq!(harness.seen.iter().filter(|(k, _)| k.is_none()).count(), 1);
        for kind in [PlotKind::Circles, PlotKind::Cross] {
            let mut harness = Harness::new();
            harness.kind = kind;
            harness.open();
            let rows: Vec<Rect> = harness
                .seen
                .iter()
                .filter(|(k, _)| k.is_none())
                .map(|(_, r)| *r)
                .collect();
            assert_eq!(rows.len(), 2, "{kind:?}");
            let row = rows[1];
            harness.click(pos2(row.right() - 30.0, row.center().y));
            assert_eq!(harness.picked.first(), Some(&PlotTypeEdit::Join(true)));
            assert!(harness.menu_open());
        }
    }

    #[test]
    fn the_menu_is_as_wide_as_its_rows_need() {
        let mut harness = Harness::new();
        harness.open();
        let row = harness.row(Some(PlotKind::SteplineDiamond));
        let labels = menu_labels(PlotKind::Line);
        let mut measured = 0.0;
        let _ = harness.screen.run(Vec::new(), |ui| {
            measured = kit::menu_width_for_rows(ui, &labels, 0.0);
        });
        // The row is the menu's width less its frame; no row may be cut or padded far past it.
        assert!(row.width() <= measured, "{} vs {measured}", row.width());
        assert!(
            row.width() >= measured - 24.0,
            "{} vs {measured}",
            row.width()
        );
    }

    #[test]
    fn every_kind_has_a_glyph_that_paints() {
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            for kind in PlotKind::ALL {
                glyph(
                    ui.painter(),
                    Rect::from_min_size(pos2(0.0, 0.0), vec2(16.0, 16.0)),
                    kind,
                    Color32::WHITE,
                );
            }
        });
        output.textures_delta.clear();
    }

    /// The open menu as pictures. Run by hand with `DEGENVIEW_GALLERY_DIR` set.
    #[test]
    #[ignore = "writes images for a person to look at"]
    fn gallery_of_the_plot_type_menu() {
        let Some(_) = gallery_dir() else { return };
        for (name, app_theme) in [
            ("plot-type-menu-dark", AppTheme::Dark),
            ("plot-type-menu-light", AppTheme::Light),
        ] {
            let _restore = theme::RestoreDefaultTheme;
            let mut harness = Harness::new();
            crate::ui::theme::apply(&harness.screen.ctx, app_theme);
            harness.open();
            let last = harness.frame(Vec::new());
            harness.screen.save(name, last);
        }
        let _restore = theme::RestoreDefaultTheme;
        let mut harness = Harness::new();
        harness.kind = PlotKind::Circles;
        crate::ui::theme::apply(&harness.screen.ctx, AppTheme::Dark);
        harness.open();
        let last = harness.frame(Vec::new());
        harness.screen.save("plot-type-menu-circles-dark", last);
    }
}
