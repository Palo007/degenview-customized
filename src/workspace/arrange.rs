//! Arranging the grid from the toolbar's menu, and the symbol sync that follows a market change.

use super::ChartWorkspace;
use crate::model::chart::arrangement::{self, Arrangement};
use crate::model::watchlist::WatchlistInstrument;
use eframe::egui;

impl ChartWorkspace {
    /// Lays the charts out as `preset`, keeping their order (column by column, top to bottom).
    ///
    /// A preset with more slots than charts adds charts on the active chart's market (at the
    /// tab's timeframe); one with fewer closes the last charts of the grid, so it waits for the
    /// same "Remove ...?" confirmation as closing them by hand (confirm_arrangement).
    /// A tab with no market chart has nothing to copy and only rearranges.
    pub(super) fn arrange(&mut self, preset: &Arrangement, ctx: &egui::Context) {
        if self.charts_closed_by(preset).is_empty() {
            self.apply_arrangement(preset, ctx);
        } else {
            self.arranging = Some(*preset);
        }
    }

    /// The charts a preset with fewer slots than the grid has would close, last ones first.
    fn charts_closed_by(&self, preset: &Arrangement) -> Vec<u64> {
        let mut order: Vec<u64> = self
            .columns
            .iter()
            .flat_map(|column| column.chart_ids.iter().copied())
            .collect();
        order.split_off(preset.charts().min(order.len()))
    }

    /// The alert behind an arrangement that closes charts; nothing changes until it is confirmed.
    pub(super) fn confirm_arrangement(&mut self, ctx: &egui::Context, preset: Arrangement) {
        let names: Vec<String> = self
            .charts_closed_by(&preset)
            .into_iter()
            .filter_map(|id| self.charts.iter().find(|chart| chart.id == id))
            .map(|chart| chart.display_title())
            .collect();
        if names.is_empty() {
            self.arranging = None;
            return;
        }
        let title = format!("Remove {}?", names.join(", "));
        let result = crate::ui::kit::confirm(
            ctx,
            egui::Id::unique("arrange-removes-charts"),
            &crate::ui::kit::Confirm {
                icon: crate::ui::icons::Icon::Trash,
                title: &title,
                message: "These charts leave this tab. You can add them again from the symbol search.",
                destructive: "Remove",
            },
        );
        if result == Some(crate::ui::kit::ConfirmOutcome::Confirmed) {
            self.apply_arrangement(&preset, ctx);
        }
        if result.is_some() {
            self.arranging = None;
        }
    }

    pub(super) fn apply_arrangement(&mut self, preset: &Arrangement, ctx: &egui::Context) {
        let slots = preset.charts();
        self.maximized = None;
        let mut order: Vec<u64> = self
            .columns
            .iter()
            .flat_map(|column| column.chart_ids.iter().copied())
            .collect();
        for closed in order.split_off(slots.min(order.len())) {
            self.remove_chart(closed);
        }
        let template = self
            .focused_market_chart()
            .or_else(|| self.charts.iter().find(|chart| chart.is_market()))
            .map(|chart| (chart.symbol.clone(), chart.source));
        if let Some((symbol, source)) = template {
            while order.len() < slots {
                let id = self.fresh_id();
                let chart = self.new_chart(id, symbol.as_str(), source, ctx);
                self.charts.push(chart);
                order.push(id);
            }
        }
        let column_ids: Vec<u64> = self.columns.iter().map(|column| column.id).collect();
        let mut columns = arrangement::deal(preset, &order, &column_ids, || self.fresh_id());
        columns.retain(|column| !column.chart_ids.is_empty());
        self.columns = columns;
        ctx.request_repaint();
    }

    /// With Symbol synced, `item`, just put on `origin`, goes on every other market chart too.
    /// Those changes are no undo steps of their own (the chart that was changed by hand has the
    /// one), and nothing is announced again: Tab Linking heard of the change once.
    pub(super) fn spread_market(
        &mut self,
        origin: u64,
        item: &WatchlistInstrument,
        ctx: &egui::Context,
    ) {
        if !self.sync.symbol || self.replay.is_bar_visible() {
            return;
        }
        let followers: Vec<u64> = self
            .charts
            .iter()
            .filter(|chart| chart.id != origin && chart.is_market())
            .map(|chart| chart.id)
            .collect();
        for chart_id in followers {
            self.switch_chart_outside_undo(chart_id, item, ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::model::ChartSyncSettings;
    use crate::model::chart::arrangement::{ARRANGEMENTS, shape};
    use crate::model::watchlist::WatchlistInstrument;
    use crate::workspace::ChartWorkspace;
    use crate::workspace::test_support::empty_workspace;
    use degenview_market_core::{DataSource, InstrumentId};
    use eframe::egui;

    fn preset(columns: &[usize]) -> crate::model::chart::arrangement::Arrangement {
        *ARRANGEMENTS
            .iter()
            .find(|preset| preset.columns == columns)
            .expect("a preset")
    }

    fn one_chart(ctx: &egui::Context) -> ChartWorkspace {
        let mut workspace = empty_workspace(9);
        workspace.add_chart_for(&InstrumentId::new(DataSource::Binance, "BTCUSDT"), ctx);
        workspace
    }

    fn symbols(workspace: &ChartWorkspace) -> Vec<&str> {
        workspace
            .charts
            .iter()
            .map(|chart| chart.symbol.as_str())
            .collect()
    }

    #[test]
    fn more_slots_add_charts_on_the_active_market_and_fewer_close_the_last() {
        let ctx = egui::Context::default();
        let mut workspace = one_chart(&ctx);
        workspace.arrange(&preset(&[2, 2]), &ctx);
        assert_eq!(shape(&workspace.columns), vec![2, 2]);
        assert_eq!(symbols(&workspace), vec!["BTCUSDT"; 4]);
        let first = workspace.charts[0].id;

        workspace.arrange(&preset(&[1, 1]), &ctx);
        assert_eq!(workspace.charts.len(), 4, "closing charts waits for a yes");
        assert_eq!(workspace.arranging, Some(preset(&[1, 1])));
        workspace.apply_arrangement(&preset(&[1, 1]), &ctx);
        assert_eq!(shape(&workspace.columns), vec![1, 1]);
        assert_eq!(workspace.charts.len(), 2);
        assert_eq!(workspace.charts[0].id, first, "the first charts stay");
        let in_grid: usize = workspace.columns.iter().map(|c| c.chart_ids.len()).sum();
        assert_eq!(
            in_grid,
            workspace.charts.len(),
            "no chart is lost to the grid"
        );
    }

    #[test]
    fn a_preset_keeps_the_ids_of_the_columns_that_stay() {
        let ctx = egui::Context::default();
        let mut workspace = one_chart(&ctx);
        workspace.arrange(&preset(&[1, 1]), &ctx);
        let ids: Vec<u64> = workspace.columns.iter().map(|c| c.id).collect();
        workspace.arrange(&preset(&[2]), &ctx);
        assert_eq!(workspace.columns.len(), 1);
        assert_eq!(workspace.columns[0].id, ids[0]);
    }

    #[test]
    fn an_empty_tab_has_nothing_to_arrange() {
        let ctx = egui::Context::default();
        let mut workspace = empty_workspace(3);
        workspace.arrange(&preset(&[2, 2]), &ctx);
        assert!(workspace.charts.is_empty() && workspace.columns.is_empty());
    }

    fn item(symbol: &str) -> WatchlistInstrument {
        WatchlistInstrument::from_market(DataSource::Binance, symbol, symbol)
    }

    #[test]
    fn undoing_a_market_change_brings_the_synced_charts_back_too() {
        let ctx = egui::Context::default();
        let mut workspace = one_chart(&ctx);
        workspace.arrange(&preset(&[1, 1]), &ctx);
        workspace.set_sync(
            ChartSyncSettings {
                symbol: true,
                ..ChartSyncSettings::DEFAULT
            },
            &ctx,
        );
        let first = workspace.charts[0].id;
        assert!(workspace.replace_chart_market(first, &item("ETHUSDT"), &ctx));
        assert_eq!(symbols(&workspace), vec!["ETHUSDT", "ETHUSDT"]);
        workspace.undo(&ctx);
        assert_eq!(symbols(&workspace), vec!["BTCUSDT", "BTCUSDT"]);
    }

    #[test]
    fn a_market_change_spreads_only_while_symbol_is_synced() {
        let ctx = egui::Context::default();
        for synced in [false, true] {
            let mut workspace = one_chart(&ctx);
            workspace.arrange(&preset(&[1, 1]), &ctx);
            workspace.set_sync(
                ChartSyncSettings {
                    symbol: synced,
                    ..ChartSyncSettings::DEFAULT
                },
                &ctx,
            );
            let first = workspace.charts[0].id;
            assert!(workspace.replace_chart_market(first, &item("ETHUSDT"), &ctx));
            let expected = if synced { "ETHUSDT" } else { "BTCUSDT" };
            assert_eq!(
                symbols(&workspace),
                vec!["ETHUSDT", expected],
                "synced: {synced}"
            );
        }
    }
}
