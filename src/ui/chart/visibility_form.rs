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
    check_row(ui, "All timeframes", &mut all, None);
    if all && !was_all {
        *visibility = Visibility::ALL;
    }
    for row in VisibilityRow::ALL {
        let mut shown = visibility.shows_row(row);
        if check_row(ui, row.label(), &mut shown, None) {
            *visibility = visibility.with_row(row, shown);
        }
    }
    *visibility != before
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
