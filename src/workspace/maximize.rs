//! Alt+Enter: the focused chart alone in the grid, and the grid back. Transient: it is not saved
//! with the layout, and closing or moving the chart, or arranging the grid, ends it. The other
//! charts keep their data and keep refreshing; the grid just does not draw them.

use super::ChartWorkspace;

impl ChartWorkspace {
    /// Maximizes the focused chart, or restores the grid when one is maximized. A tab with a
    /// single chart has nothing to maximize.
    pub(super) fn toggle_maximized_focused(&mut self) {
        if self.maximized.take().is_some() || self.charts.len() < 2 {
            return;
        }
        self.maximized = self.resolved_focused_id();
    }

    /// The chart the grid shows alone, if it is still there and still the focused one. Focus
    /// moving elsewhere (a watchlist click, Tab Linking, MCP) or a chart being added ends it, so
    /// the grid never keeps showing a chart the user has left.
    pub(super) fn maximized_chart(&mut self) -> Option<u64> {
        if self.maximized.is_some() && self.maximized != self.resolved_focused_id() {
            self.maximized = None;
        }
        self.maximized
            .filter(|id| self.charts.iter().any(|chart| chart.id == *id))
    }
}

#[cfg(test)]
mod tests {
    use crate::model::chart::arrangement::ARRANGEMENTS;
    use crate::workspace::ChartWorkspace;
    use crate::workspace::test_support::empty_workspace;
    use degenview_market_core::{DataSource, InstrumentId};
    use eframe::egui;

    fn two_charts(ctx: &egui::Context) -> ChartWorkspace {
        let mut workspace = empty_workspace(9);
        workspace.add_chart_for(&InstrumentId::new(DataSource::Binance, "BTCUSDT"), ctx);
        workspace.add_chart_for(&InstrumentId::new(DataSource::Binance, "ETHUSDT"), ctx);
        workspace
    }

    #[test]
    fn the_key_maximizes_the_focused_chart_and_puts_it_back() {
        let ctx = egui::Context::default();
        let mut workspace = two_charts(&ctx);
        let second = workspace.charts[1].id;
        workspace.focus_chart(second);

        workspace.toggle_maximized_focused();
        assert_eq!(workspace.maximized_chart(), Some(second));
        workspace.toggle_maximized_focused();
        assert_eq!(workspace.maximized_chart(), None);
    }

    #[test]
    fn focus_moving_to_another_chart_or_a_new_chart_restores_the_grid() {
        let ctx = egui::Context::default();
        let mut workspace = two_charts(&ctx);
        workspace.toggle_maximized_focused();
        let first = workspace.charts[0].id;
        workspace.focus_chart(first);
        assert_eq!(workspace.maximized_chart(), None);

        workspace.toggle_maximized_focused();
        assert!(workspace.maximized_chart().is_some());
        workspace.add_chart_for(&InstrumentId::new(DataSource::Binance, "SOLUSDT"), &ctx);
        assert_eq!(workspace.maximized_chart(), None);
    }

    #[test]
    fn a_lone_chart_has_nothing_to_maximize() {
        let ctx = egui::Context::default();
        let mut workspace = empty_workspace(9);
        workspace.add_chart_for(&InstrumentId::new(DataSource::Binance, "BTCUSDT"), &ctx);
        workspace.toggle_maximized_focused();
        assert_eq!(workspace.maximized_chart(), None);
    }

    #[test]
    fn closing_the_chart_arranging_or_moving_it_restores_the_grid() {
        let ctx = egui::Context::default();

        let mut workspace = two_charts(&ctx);
        workspace.toggle_maximized_focused();
        let shown = workspace.maximized_chart().expect("maximized");
        workspace.remove_chart(shown);
        assert_eq!(workspace.maximized_chart(), None);

        let mut workspace = two_charts(&ctx);
        workspace.toggle_maximized_focused();
        workspace.apply_arrangement(&ARRANGEMENTS[0], &ctx);
        assert_eq!(workspace.maximized_chart(), None);

        let mut workspace = two_charts(&ctx);
        workspace.toggle_maximized_focused();
        let shown = workspace.maximized_chart().expect("maximized");
        workspace.move_to_new_trailing_column(shown);
        assert_eq!(workspace.maximized_chart(), None);
    }
}
