//! The drawings a chart keeps for each market it has shown.
//!
//! `Chart::drawings` is the set of the market on screen, so everything that draws, selects,
//! edits or lists drawings sees that market's alone. The sets of the markets the chart showed
//! before wait in `parked_drawings` and come back when it shows them again.

use super::Chart;
use crate::model::Drawing;
use crate::model::drawings::market::MarketDrawings;
use crate::model::drawings::pane::{PaneRef, raw_pane_instance, raw_pane_ref};
use crate::workspace::drawing::is_ruler;
use degenview_market_core::InstrumentId;

impl Chart {
    /// What this chart's drawings are filed under: the market it shows now.
    pub(in crate::workspace) fn drawing_market(&self) -> String {
        InstrumentId::new(self.source, &self.symbol).key()
    }

    /// Everything drawn on the chart, market by market, rulers left out: what is saved, and what
    /// a layout is compared with.
    pub(in crate::workspace) fn stored_drawings(&self) -> MarketDrawings {
        let mut all = self.parked_drawings.clone();
        all.put(
            &self.drawing_market(),
            self.drawings
                .iter()
                .filter(|drawing| !is_ruler(drawing))
                .cloned()
                .collect(),
        );
        all
    }

    /// The highest script instance any drawing of the chart names as its pane, the unreadable
    /// rows of a newer build included; 0 when none does.
    #[cfg(test)]
    pub(in crate::workspace) fn highest_pane_instance(&self) -> u64 {
        highest_pane_instance(self.drawings.iter().chain(self.parked_drawings.all()))
    }

    /// Whether any drawing of the chart, shown or parked, names exactly `pane` (instance and
    /// script key), the unreadable rows of a newer build included.
    pub(in crate::workspace) fn names_pane(&self, pane: &PaneRef) -> bool {
        self.drawings
            .iter()
            .chain(self.parked_drawings.all())
            .any(|drawing| names(drawing, pane))
    }

    /// Takes every drawing that names exactly `pane` out of the chart: the shown set and every
    /// parked one. Each entry is the market it was filed under and its position in that market's
    /// set before the removal, ascending per market.
    pub(in crate::workspace) fn take_pane_drawings(
        &mut self,
        pane: &PaneRef,
    ) -> Vec<(String, usize, Drawing)> {
        self.take_panes_drawings(std::slice::from_ref(pane))
    }

    /// [`Chart::take_pane_drawings`] for several panes in one pass, so the positions are all
    /// those before any removal.
    pub(in crate::workspace) fn take_panes_drawings(
        &mut self,
        panes: &[PaneRef],
    ) -> Vec<(String, usize, Drawing)> {
        self.take_drawings_where(|drawing| panes.iter().any(|pane| names(drawing, pane)))
    }

    /// Takes the drawings with these ids out wherever they are filed, with the positions found.
    pub(in crate::workspace) fn take_drawings_by_id(
        &mut self,
        removed: &[(String, usize, Drawing)],
    ) -> Vec<(String, usize, Drawing)> {
        self.take_drawings_where(|drawing| {
            let id = drawing.stored_id();
            id != 0 && removed.iter().any(|(_, _, gone)| gone.stored_id() == id)
        })
    }

    fn take_drawings_where(
        &mut self,
        wanted: impl Fn(&Drawing) -> bool,
    ) -> Vec<(String, usize, Drawing)> {
        let mut taken = Vec::new();
        let shown = self.drawing_market();
        take_matching(&mut self.drawings, &shown, &wanted, &mut taken);
        let parked: Vec<String> = self
            .parked_drawings
            .sets()
            .filter(|(_, set)| set.iter().any(&wanted))
            .map(|(market, _)| market.to_owned())
            .collect();
        for market in parked {
            let mut set = self.parked_drawings.take(&market);
            take_matching(&mut set, &market, &wanted, &mut taken);
            self.parked_drawings.put(&market, set);
        }
        taken
    }

    /// Puts drawings taken by [`Chart::take_pane_drawings`] back into the set filed under their
    /// market, in ascending index order with the index clamped; a drawing whose id is already in
    /// that set is skipped. Nothing else in any set moves.
    pub(in crate::workspace) fn put_back_pane_drawings(
        &mut self,
        removed: &[(String, usize, Drawing)],
    ) {
        let shown = self.drawing_market();
        for (market, index, drawing) in removed {
            if *market == shown {
                insert_at(&mut self.drawings, *index, drawing);
            } else {
                let mut set = self.parked_drawings.take(market);
                insert_at(&mut set, *index, drawing);
                self.parked_drawings.put(market, set);
            }
        }
    }

    /// Puts `stored` on the chart: the set of the market it shows becomes the drawings, the rest
    /// wait. A ruler on screen stays, and ids already used stay taken.
    pub(in crate::workspace) fn set_stored_drawings(&mut self, mut stored: MarketDrawings) {
        if let Some(highest) = stored.highest_id() {
            self.next_drawing_id = self.next_drawing_id.max(highest + 1);
        }
        // The canvas paints this order: it has to be the one the Object tree shows.
        stored.normalize();
        self.chart
            .raise_instance_floor(highest_pane_instance(stored.all()));
        let rulers: Vec<_> = self
            .drawings
            .iter()
            .filter(|drawing| is_ruler(drawing))
            .cloned()
            .collect();
        self.drawings = stored.take(&self.drawing_market());
        self.drawings.extend(rulers);
        self.parked_drawings = stored;
    }

    /// The chart shows another market than `from`, the key it showed: keeps what is drawn under
    /// that key and brings back what was drawn on the market it shows now. A ruler measures the
    /// market it was drawn on, so it goes.
    pub(super) fn file_drawings(&mut self, from: &str) {
        let now = self.drawing_market();
        if now == from {
            return;
        }
        self.drawings.retain(|drawing| !is_ruler(drawing));
        let shown = std::mem::replace(&mut self.drawings, self.parked_drawings.take(&now));
        self.parked_drawings.put(from, shown);
    }
}

/// Whether `drawing` names exactly `pane`; a row this build cannot read is judged by its raw body.
fn names(drawing: &Drawing, pane: &PaneRef) -> bool {
    match drawing {
        Drawing::Unreadable(raw) => raw_pane_ref(raw).as_ref() == Some(pane),
        other => other.pane() == Some(pane),
    }
}

fn take_matching(
    set: &mut Vec<Drawing>,
    market: &str,
    wanted: &impl Fn(&Drawing) -> bool,
    taken: &mut Vec<(String, usize, Drawing)>,
) {
    let before = std::mem::take(set);
    for (index, drawing) in before.into_iter().enumerate() {
        if wanted(&drawing) {
            taken.push((market.to_owned(), index, drawing));
        } else {
            set.push(drawing);
        }
    }
}

fn insert_at(set: &mut Vec<Drawing>, index: usize, drawing: &Drawing) {
    let id = drawing.stored_id();
    if id != 0 && set.iter().any(|present| present.stored_id() == id) {
        return;
    }
    set.insert(index.min(set.len()), drawing.clone());
}

fn highest_pane_instance<'a>(drawings: impl Iterator<Item = &'a Drawing>) -> u64 {
    drawings
        .filter_map(|drawing| match drawing {
            Drawing::Unreadable(raw) => raw_pane_instance(raw),
            other => other.pane().map(|pane| pane.instance),
        })
        .max()
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use crate::model::Drawing;
    use crate::model::drawings::market::MarketDrawings;
    use crate::model::drawings::pane::PaneRef;
    use crate::model::watchlist::WatchlistInstrument;
    use crate::workspace::test_support::{
        chart_with_drawings, drawing_ids, empty_workspace, rectangle,
    };
    use crate::workspace::{Chart, ChartWorkspace};
    use degenview_market_core::DataSource;
    use eframe::egui;

    fn show(workspace: &mut ChartWorkspace, chart: u64, source: DataSource, symbol: &str) {
        let item = WatchlistInstrument::from_market(source, symbol, symbol);
        workspace.switch_chart(chart, &item, &egui::Context::default());
    }

    fn draw(workspace: &mut ChartWorkspace, chart: u64, id: u64) {
        let chart = workspace.charts.iter_mut().find(|c| c.id == chart).unwrap();
        chart.drawings.push(rectangle(id, id as i64 * 100));
        chart.next_drawing_id = chart.next_drawing_id.max(id + 1);
    }

    fn mint(workspace: &mut ChartWorkspace) -> u64 {
        workspace.charts[0]
            .chart
            .add_pine_instance(None, "Next", "plot(close)")
    }

    #[test]
    fn an_unreadable_row_naming_a_pane_keeps_its_instance_id_taken() {
        let mut workspace = empty_workspace(4);
        chart_with_drawings(&mut workspace, "BTCUSDT", &[]);
        let mut stored = MarketDrawings::default();
        stored.put(
            "binance:BTCUSDT",
            vec![Drawing::Unreadable(
                serde_json::json!({"Shape": {"id": 1, "pane": {"instance": 9, "script": "x"}}}),
            )],
        );
        workspace.charts[0].set_stored_drawings(stored);
        assert_eq!(workspace.charts[0].highest_pane_instance(), 9);
        assert_eq!(mint(&mut workspace), 10);
    }

    #[test]
    fn a_parked_drawing_naming_a_pane_keeps_its_instance_id_taken() {
        let mut workspace = empty_workspace(5);
        chart_with_drawings(&mut workspace, "BTCUSDT", &[]);
        let mut stored = MarketDrawings::default();
        stored.put(
            "binance:ETHUSDT",
            vec![rectangle(1, 100).in_pane(Some(PaneRef::new(5, "rsi")))],
        );
        workspace.charts[0].set_stored_drawings(stored);
        assert_eq!(mint(&mut workspace), 6);
    }

    #[test]
    fn a_chart_without_instances_or_drawings_starts_at_one() {
        let mut workspace = empty_workspace(6);
        chart_with_drawings(&mut workspace, "BTCUSDT", &[]);
        assert_eq!(workspace.charts[0].highest_pane_instance(), 0);
        assert_eq!(mint(&mut workspace), 1);
    }

    #[test]
    fn a_chart_keeps_a_set_of_drawings_for_each_market_it_shows() {
        let mut workspace = empty_workspace(1);
        let chart = chart_with_drawings(&mut workspace, "BTCUSDT", &[1, 2]);

        show(&mut workspace, chart, DataSource::Binance, "ETHUSDT");
        assert!(
            drawing_ids(&workspace, chart).is_empty(),
            "nothing drawn here yet"
        );
        draw(&mut workspace, chart, 3);

        show(&mut workspace, chart, DataSource::Binance, "BTCUSDT");
        assert_eq!(drawing_ids(&workspace, chart), [1, 2]);
        show(&mut workspace, chart, DataSource::Binance, "ETHUSDT");
        assert_eq!(drawing_ids(&workspace, chart), [3]);
    }

    #[test]
    fn the_same_symbol_on_another_source_is_another_market() {
        let mut workspace = empty_workspace(2);
        let chart = chart_with_drawings(&mut workspace, "BTCUSDT", &[1]);
        show(&mut workspace, chart, DataSource::Okx, "BTC-USDT");
        assert!(drawing_ids(&workspace, chart).is_empty());
        show(&mut workspace, chart, DataSource::Binance, "btcusdt");
        assert_eq!(
            drawing_ids(&workspace, chart),
            [1],
            "the same market, spelled otherwise"
        );
    }

    #[test]
    fn a_drawing_never_takes_an_id_a_parked_set_holds() {
        let mut workspace = empty_workspace(3);
        let chart = chart_with_drawings(&mut workspace, "BTCUSDT", &[1, 7]);
        workspace.charts[0].next_drawing_id = 8;
        show(&mut workspace, chart, DataSource::Binance, "ETHUSDT");
        assert!(workspace.charts[0].next_drawing_id >= 8);
        let stored = workspace.charts[0].stored_drawings();
        assert_eq!(stored.highest_id(), Some(7));
    }

    #[test]
    fn showing_the_market_it_already_shows_changes_no_drawing() {
        let mut workspace = empty_workspace(4);
        let chart = chart_with_drawings(&mut workspace, "BTCUSDT", &[1, 2]);
        show(&mut workspace, chart, DataSource::Binance, "BTCUSDT");
        assert_eq!(drawing_ids(&workspace, chart), [1, 2]);
        assert_eq!(workspace.charts[0].parked_drawings.count(), 0);
    }

    #[test]
    fn a_ruler_stays_on_the_market_it_measured() {
        let mut workspace = empty_workspace(5);
        let chart = chart_with_drawings(&mut workspace, "BTCUSDT", &[1]);
        workspace.charts[0].drawings.push(Drawing::Ruler {
            id: 9,
            a: crate::model::Anchor {
                time_ms: 0,
                price: 1.0,
            },
            b: crate::model::Anchor {
                time_ms: 10,
                price: 2.0,
            },
            pane: None,
        });
        show(&mut workspace, chart, DataSource::Binance, "ETHUSDT");
        show(&mut workspace, chart, DataSource::Binance, "BTCUSDT");
        assert_eq!(drawing_ids(&workspace, chart), [1]);
    }

    #[test]
    fn the_drawings_of_every_market_are_saved_and_come_back_with_the_chart() {
        let ctx = egui::Context::default();
        let mut workspace = empty_workspace(6);
        let chart = chart_with_drawings(&mut workspace, "BTCUSDT", &[1, 2]);
        show(&mut workspace, chart, DataSource::Binance, "ETHUSDT");
        draw(&mut workspace, chart, 3);

        let saved = workspace.persisted().charts.remove(0);
        assert_eq!(saved.drawings.count(), 3);
        let reopened = Chart::restored(saved, workspace.shared_timeframe, &ctx);
        assert_eq!(
            reopened
                .drawings
                .iter()
                .map(Drawing::id)
                .collect::<Vec<_>>(),
            [3]
        );
        assert!(reopened.next_drawing_id >= 4);

        let mut workspace = empty_workspace(7);
        workspace.charts.push(reopened);
        let chart = workspace.charts[0].id;
        show(&mut workspace, chart, DataSource::Binance, "BTCUSDT");
        assert_eq!(drawing_ids(&workspace, chart), [1, 2]);
    }

    #[test]
    fn what_refers_to_the_old_market_s_drawings_is_let_go_when_the_market_changes() {
        let mut workspace = empty_workspace(9);
        let first = chart_with_drawings(&mut workspace, "BTCUSDT", &[1, 2]);
        let second = chart_with_drawings(&mut workspace, "SOLUSDT", &[1]);
        workspace.tools.select(first, vec![1, 2]);
        workspace.tools.ask_to_remove_all(first);

        show(&mut workspace, second, DataSource::Binance, "ADAUSDT");
        assert_eq!(
            workspace.tools.selected_on(first),
            [1, 2],
            "another chart's is kept"
        );
        assert_eq!(workspace.tools.removal_asked(), Some(first));

        show(&mut workspace, first, DataSource::Binance, "ETHUSDT");
        assert!(workspace.tools.selected_on(first).is_empty());
        assert_eq!(workspace.tools.removal_asked(), None);
    }

    #[test]
    fn two_charts_of_one_market_keep_their_own_drawings() {
        let mut workspace = empty_workspace(8);
        let first = chart_with_drawings(&mut workspace, "BTCUSDT", &[1]);
        let second = chart_with_drawings(&mut workspace, "ETHUSDT", &[1, 2]);
        show(&mut workspace, second, DataSource::Binance, "BTCUSDT");
        assert!(drawing_ids(&workspace, second).is_empty());
        assert_eq!(drawing_ids(&workspace, first), [1]);
    }
}
