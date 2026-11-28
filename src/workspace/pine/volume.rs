//! Volume's settings dialog: the preview while it is open, Cancel putting the settings back, and OK
//! as one undo step.

use super::super::ChartWorkspace;
use super::super::undo::Snapshot;
use crate::model::indicators::VolumeSettings;
use crate::ui::chart::volume_dialog::{DefaultsRequest, Outcome, VolumeSettingsDialog};
use eframe::egui;

impl ChartWorkspace {
    /// Opens Volume's dialog on `chart_id`, or puts it away when it is already up there.
    pub(in crate::workspace) fn toggle_volume_dialog(&mut self, chart_id: u64) {
        if self
            .volume_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.chart_id() == chart_id)
        {
            self.cancel_script_dialog();
            return;
        }
        self.cancel_script_dialog();
        let saved = self.saved_volume_default();
        self.volume_dialog = self
            .charts
            .iter()
            .find(|chart| chart.id == chart_id)
            .map(|chart| {
                let mut dialog = VolumeSettingsDialog::open(
                    chart_id,
                    chart.indicators.volume,
                    chart.chart.up_down_colors(),
                );
                dialog.set_saved_default(saved);
                dialog
            });
    }

    /// The Volume settings the user saved as their default, if any.
    pub(in crate::workspace) fn saved_volume_default(&self) -> Option<VolumeSettings> {
        self.store.lock().ok()?.volume_default()
    }

    /// Draws Volume's dialog, if one is up, and applies what it returns.
    pub(in crate::workspace) fn show_volume_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.volume_dialog.take() else {
            return;
        };
        let chart_id = dialog.chart_id();
        let Some(chart) = self.charts.iter_mut().find(|chart| chart.id == chart_id) else {
            return;
        };
        if !chart.indicators.show_volume {
            // Volume was taken off the chart behind the dialog.
            return;
        }
        match dialog.show(ctx) {
            Outcome::Open(preview) => {
                if let Some(settings) = preview {
                    chart.indicators.volume = settings;
                }
                self.volume_dialog = Some(dialog);
            }
            Outcome::Defaults(request) => {
                if let Ok(store) = self.store.lock() {
                    // A failed write leaves the menu showing what is really saved.
                    let _ = match request {
                        DefaultsRequest::Save(settings) => store.save_volume_default(&settings),
                        DefaultsRequest::Remove => store.remove_volume_default(),
                    };
                    dialog.set_saved_default(store.volume_default());
                }
                self.volume_dialog = Some(dialog);
            }
            Outcome::Cancel => chart.indicators.volume = dialog.original(),
            Outcome::Ok(settings) => {
                let original = dialog.original();
                // The step goes back to the chart as it is now, but with Volume's settings as they
                // were when the dialog opened.
                let mut before = Snapshot::indicators_of(chart);
                if let Snapshot::Indicators { config, .. } = &mut before {
                    config.volume = original;
                }
                chart.indicators.volume = settings;
                if settings != original {
                    self.history.record(chart_id, before);
                }
            }
        }
    }

    /// Puts back the settings the dialog previewed and closes it.
    pub(in crate::workspace) fn cancel_volume_dialog(&mut self) {
        let Some(dialog) = self.volume_dialog.take() else {
            return;
        };
        if let Some(chart) = self
            .charts
            .iter_mut()
            .find(|chart| chart.id == dialog.chart_id())
        {
            chart.indicators.volume = dialog.original();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::indicators::VolumeSettings;
    use crate::model::{DataSource, InstrumentId};
    use crate::workspace::test_support::empty_workspace;

    fn rig() -> (ChartWorkspace, egui::Context, u64) {
        let ctx = egui::Context::default();
        let mut workspace = empty_workspace(7);
        let btc = InstrumentId::new(DataSource::Binance, "BTCUSDT");
        let chart_id = workspace.add_chart_for(&btc, &ctx).chart_id;
        workspace.charts[0].indicators.show_volume = true;
        workspace.toggle_volume_dialog(chart_id);
        (workspace, ctx, chart_id)
    }

    fn volume(workspace: &ChartWorkspace) -> VolumeSettings {
        workspace.charts[0].indicators.volume
    }

    fn frame(workspace: &mut ChartWorkspace, ctx: &egui::Context) {
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            workspace.show_volume_dialog(ui.ctx());
        });
        output.textures_delta.clear();
    }

    #[test]
    fn saved_default_is_written_applied_to_a_new_volume_and_removed() {
        let (mut workspace, ctx, chart_id) = rig();
        let saved = VolumeSettings {
            ma_length: 7,
            show_ma: true,
            ..VolumeSettings::default()
        };
        workspace
            .store
            .lock()
            .unwrap()
            .save_volume_default(&saved)
            .unwrap();
        // A Volume added now starts from it; one already on the chart is left alone.
        workspace.charts[0].indicators.show_volume = false;
        workspace
            .apply_indicator(chart_id, crate::model::BuiltIn::Volume, None)
            .unwrap();
        assert_eq!(volume(&workspace), saved);
        workspace.charts[0].indicators.volume.ma_length = 3;
        workspace
            .apply_indicator(chart_id, crate::model::BuiltIn::Volume, None)
            .unwrap();
        assert_eq!(volume(&workspace).ma_length, 3);
        // The picker's Add does the same.
        workspace.charts[0].indicators.show_volume = false;
        workspace.charts[0].indicators.volume = VolumeSettings::default();
        workspace.apply_indicator_action(
            chart_id,
            &crate::ui::chart::indicator_strip::Action::Add(crate::model::BuiltIn::Volume),
        );
        assert_eq!(volume(&workspace), saved);

        // The dialog saves its draft and forgets it again.
        workspace.cancel_volume_dialog();
        workspace.toggle_volume_dialog(chart_id);
        let dialog = workspace.volume_dialog.as_mut().expect("open");
        dialog.set_draft_for_test(|settings| settings.ma_length = 11);
        dialog.request_for_test(DefaultsRequest::Save(VolumeSettings {
            ma_length: 11,
            ..saved
        }));
        frame(&mut workspace, &ctx);
        assert_eq!(
            workspace
                .store
                .lock()
                .unwrap()
                .volume_default()
                .unwrap()
                .ma_length,
            11
        );
        workspace
            .volume_dialog
            .as_mut()
            .expect("still open")
            .request_for_test(DefaultsRequest::Remove);
        frame(&mut workspace, &ctx);
        assert!(workspace.store.lock().unwrap().volume_default().is_none());
    }

    #[test]
    fn cancel_puts_the_original_back() {
        let (mut workspace, ctx, _) = rig();
        workspace
            .volume_dialog
            .as_mut()
            .expect("open")
            .set_draft_for_test(|settings| settings.ma_length = 5);
        frame(&mut workspace, &ctx);
        assert_eq!(volume(&workspace).ma_length, 5);
        workspace.cancel_volume_dialog();
        assert!(workspace.volume_dialog.is_none());
        assert_eq!(volume(&workspace).ma_length, 20);
    }
}
