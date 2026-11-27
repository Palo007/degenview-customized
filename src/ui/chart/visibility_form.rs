//! The timeframes a chart item shows on, as check rows: "All timeframes" and one row per
//! timeframe group. Shared by the indicator dialog's Visibility tab; the model is the drawings'
//! [`Visibility`] (at least one row always stays on).

use crate::model::{Visibility, VisibilityRow};
use crate::ui::kit::check_row;
use eframe::egui::Ui;

/// Draws the rows and applies a click to `visibility`; whether it changed.
pub fn show(ui: &mut Ui, visibility: &mut Visibility) -> bool {
    let before = *visibility;
    let mut all = visibility.is_all();
    let was_all = all;
    row(
        ui,
        "All timeframes",
        Some("It is kept when you switch to a timeframe it is not shown on."),
        &mut all,
    );
    if all && !was_all {
        *visibility = Visibility::ALL;
    }
    for timeframe in VisibilityRow::ALL {
        let mut shown = visibility.shows_row(timeframe);
        if self::row(ui, timeframe.label(), None, &mut shown) {
            *visibility = visibility.with_row(timeframe, shown);
        }
    }
    *visibility != before
}

fn row(ui: &mut Ui, title: &str, hint: Option<&str>, value: &mut bool) -> bool {
    ui.add_space(5.0);
    let changed = check_row(ui, title, value, hint);
    ui.add_space(5.0);
    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui;

    #[test]
    fn the_form_draws_untouched_and_changes_nothing() {
        let ctx = egui::Context::default();
        let mut visibility = Visibility::ALL;
        for _ in 0..2 {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                assert!(!show(ui, &mut visibility));
            });
            output.textures_delta.clear();
        }
        assert!(visibility.is_all());
    }
}
