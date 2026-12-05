//! Ctrl+Shift+F: only the charts of the tab. The toolbar, tool rail and every side panel are not
//! drawn until the key or the corner button brings them back. The window's tab strip and the replay
//! bar stay. View state of the tab: not saved, and a new tab starts with its panels.

use super::ChartWorkspace;
use crate::ui::icons::Icon;
use crate::ui::{kit, shortcut};
use eframe::egui;

/// The corner button's size, and its gap to the grid's edge.
const BUTTON: f32 = 24.0;
const INSET: f32 = 6.0;

/// Whether the tab shows only its charts, and where its grid was last drawn.
#[derive(Default)]
pub(super) struct ChartOnly {
    pub on: bool,
    pub grid: Option<egui::Rect>,
}

impl ChartWorkspace {
    pub(super) fn toggle_chart_only(&mut self) {
        self.chart_only.on = !self.chart_only.on;
    }

    /// The key, unless a text field has the keyboard.
    pub(super) fn chart_only_key(&mut self, ui: &egui::Ui, typing: bool) {
        if !typing && ui.input_mut(|input| shortcut::CHART_ONLY.consume(input)) {
            self.toggle_chart_only();
        }
    }

    /// The bare button at the grid's top-right corner that leaves chart-only.
    pub(super) fn show_chart_only_exit(&mut self, ctx: &egui::Context) {
        let (true, Some(grid)) = (self.chart_only.on, self.chart_only.grid) else {
            return;
        };
        let rect = egui::Rect::from_min_size(
            egui::pos2(grid.right() - INSET - BUTTON, grid.top() + INSET),
            egui::Vec2::splat(BUTTON),
        );
        let id = egui::Id::unique(("chart-only-exit", self.id));
        egui::Area::new(id)
            .order(egui::Order::Foreground)
            .fixed_pos(rect.min)
            .show(ctx, |ui| {
                let hint = shortcut::CHART_ONLY.hint("Show toolbars and panels");
                let exit = kit::hover_button(
                    ui,
                    rect,
                    id.with("button"),
                    Icon::Restore,
                    &hint,
                    true,
                    true,
                );
                if exit.clicked() {
                    self.chart_only.on = false;
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use crate::workspace::test_support::empty_workspace;
    use eframe::egui;

    fn grid_after(workspace: &mut crate::workspace::ChartWorkspace, frames: usize) -> egui::Rect {
        let mut screen = crate::ui::render_tests::Screen::new(egui::vec2(1200.0, 700.0));
        let paper = std::sync::Arc::new(std::sync::Mutex::new(
            crate::host::paper::PaperHost::load(workspace.store.clone()),
        ));
        for _ in 0..frames {
            screen.run(Vec::new(), |ui| {
                workspace.ui(ui, &paper);
            });
        }
        workspace.chart_only.grid.expect("the grid was drawn")
    }

    #[test]
    fn chart_only_hides_the_toolbar_and_panels() {
        let mut workspace = empty_workspace(31);
        workspace.copilot.toggle();
        let with_panels = grid_after(&mut workspace, 4);
        assert!(with_panels.left() > 0.0, "the tool rail is drawn");
        assert!(with_panels.top() > 0.0, "the toolbar is drawn");
        assert!(with_panels.right() < 1200.0, "the co-pilot is drawn");

        workspace.toggle_chart_only();
        let alone = grid_after(&mut workspace, 4);
        assert!(alone.width() > with_panels.width());
        assert!(alone.height() > with_panels.height());
        assert!(alone.right() >= 1200.0 - 1.0);

        workspace.toggle_chart_only();
        assert_eq!(grid_after(&mut workspace, 4), with_panels);
    }
}
