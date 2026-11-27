//! The Visibility page: the timeframes a drawing is shown on.

use super::DrawingProperties;
use crate::ui::chart::visibility_form;
use eframe::egui::Ui;

impl DrawingProperties {
    pub(super) fn visibility_page(&mut self, ui: &mut Ui) {
        let mut visibility = self.draft.visibility();
        let changed = visibility_form::show(ui, &mut visibility);
        if changed {
            self.draft.set_visibility(visibility);
        }
    }
}
