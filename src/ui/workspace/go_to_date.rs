//! The "Go to date" sheet over the focused chart: one field for a date (and a time on an
//! intraday chart), Go and Cancel. A pure view: the workspace owns the text and acts on what it
//! reports.

use crate::ui::icons::{self, Icon};
use crate::ui::kit::sheet;
use crate::ui::kit::{self, REGULAR, size};
use crate::ui::theme;
use eframe::egui::{self, Id};

const WIDTH: f32 = 380.0;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Outcome {
    /// Go: the text as typed.
    Go,
    Cancel,
}

/// What the field shows while empty: an intraday chart takes a time too.
pub fn placeholder(intraday: bool) -> &'static str {
    if intraday {
        "YYYY-MM-DD HH:MM"
    } else {
        "YYYY-MM-DD"
    }
}

/// The sheet. `text` is edited in place; `focus` is true on the first frame so the field takes
/// the cursor; `error` is shown under the field; `zone` says whose clock the time is on.
pub fn show(
    ctx: &egui::Context,
    text: &mut String,
    intraday: bool,
    error: Option<&str>,
    zone: &str,
    focus: &mut bool,
) -> Option<Outcome> {
    let mut outcome = None;
    let field_id = Id::unique("go-to-date-field");
    sheet::show(ctx, Id::unique("go-to-date"), WIDTH, |ui| {
        ui.add_space(24.0);
        sheet::inset(ui, |ui| {
            sheet::header(
                ui,
                Icon::Calendar,
                "Go to date",
                zone,
                theme::text_secondary(),
            );
            ui.add_space(20.0);
            let focused = ui.memory(|memory| memory.has_focus(field_id));
            kit::field_frame(focused).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    icons::inline(ui, Icon::Calendar, 13.0, theme::text_secondary());
                    let width = ui.available_width();
                    let response = kit::plain_field(
                        ui,
                        field_id,
                        text,
                        placeholder(intraday),
                        size::BODY,
                        REGULAR,
                        width,
                    );
                    if std::mem::take(focus) {
                        response.request_focus();
                    }
                });
            });
            ui.add_space(8.0);
            let (message, colour) = match error {
                Some(error) => (error, kit::RED),
                None => (
                    if intraday {
                        "A time is optional; without one the day's first bar."
                    } else {
                        "The bar holding that day."
                    },
                    theme::text_secondary(),
                ),
            };
            ui.label(kit::text(message, size::CAPTION, REGULAR, colour));
            ui.add_space(18.0);
        });
        sheet::footer(ui, |ui| {
            if kit::sheet_button(ui, "Go", true, true).clicked() {
                outcome = Some(Outcome::Go);
            }
            if kit::sheet_button(ui, "Cancel", false, true).clicked() {
                outcome = Some(Outcome::Cancel);
            }
        });
    });
    if ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
        outcome = Some(Outcome::Cancel);
    } else if outcome.is_none() && ctx.input(|input| input.key_pressed(egui::Key::Enter)) {
        outcome = Some(Outcome::Go);
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::chart::go_to_date::GoToError;

    #[test]
    fn enter_goes_and_escape_cancels() {
        for (key, expected) in [
            (egui::Key::Enter, Outcome::Go),
            (egui::Key::Escape, Outcome::Cancel),
        ] {
            let ctx = egui::Context::default();
            let mut text = String::from("2024-03-15");
            let mut focus = false;
            let mut outcome = None;
            let mut input = egui::RawInput::default();
            input.events.push(egui::Event::Key {
                key,
                physical_key: Some(key),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            });
            let mut output = ctx.run_ui(input, |ui| {
                outcome = show(ui.ctx(), &mut text, false, None, "UTC", &mut focus);
            });
            output.textures_delta.clear();
            assert_eq!(outcome, Some(expected));
        }
    }

    /// The sheet as pictures, in both themes. Run by hand:
    /// `DEGENVIEW_GALLERY_DIR=<dir> cargo test --lib go_to_date::tests::gallery -- --ignored`.
    #[test]
    #[ignore = "writes images for a person to look at"]
    fn gallery_of_the_go_to_date_sheet() {
        use crate::ui::render_tests::{Screen, gallery_dir};
        use crate::ui::theme::AppTheme;
        if gallery_dir().is_none() {
            return;
        }
        for (theme_name, app_theme) in [("dark", AppTheme::Dark), ("light", AppTheme::Light)] {
            for (name, text, intraday, error) in [
                ("empty", "", true, None),
                ("daily", "2024-03-15", false, None),
                (
                    "error",
                    "2024-02-30",
                    true,
                    Some(GoToError::Range.message()),
                ),
            ] {
                let mut text = text.to_owned();
                let mut screen = Screen::new(egui::vec2(560.0, 360.0));
                crate::ui::theme::apply(&screen.ctx, app_theme);
                let mut last = None;
                for _ in 0..4 {
                    crate::ui::theme::sync(&screen.ctx);
                    last = Some(screen.run(Vec::new(), |ui| {
                        let mut focus = false;
                        show(
                            ui.ctx(),
                            &mut text,
                            intraday,
                            error,
                            "Times follow the chart's time zone.",
                            &mut focus,
                        );
                    }));
                }
                screen.save(
                    &format!("go-to-date-{name}-{theme_name}"),
                    last.expect("a frame"),
                );
            }
        }
    }

    #[test]
    fn an_intraday_chart_asks_for_a_time_too() {
        assert_eq!(placeholder(true), "YYYY-MM-DD HH:MM");
        assert_eq!(placeholder(false), "YYYY-MM-DD");
    }
}
