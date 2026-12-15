//! Keyboard shortcuts on the workspace.

use super::ChartWorkspace;
use crate::model::Tool;
use crate::model::chart::price_scale::PriceScaleMode;
use crate::model::chart::snapshot::SnapshotAction;
use crate::model::chart::type_ahead::TypeAhead;
use crate::ui::{ChartKey, shortcut};
use eframe::egui;

impl ChartWorkspace {
    pub(super) fn handle_keyboard(&mut self, ui: &egui::Ui) {
        // A sheet over the charts has the keyboard: none of these shortcuts, the snapshot ones
        // included, act on the charts under it.
        if self.sheet_over_charts() {
            return;
        }
        // Not under another picker, and not while typing: the field keeps Ctrl+K where it means
        // something else.
        if !self.symbol_picker.is_open()
            && !self.indicator_picker.is_open()
            && ui.input_mut(|input| shortcut::SYMBOL_SEARCH.consume(input))
        {
            self.open_symbol_picker();
            return;
        }
        // A text field (the properties dialog's) keeps its own undo.
        let reach = crate::ui::kit::focus::chords_reach(ui);
        // `/` opens the indicator picker, like TradingView's; Alt+O the Object tree.
        if reach
            && !self.symbol_picker.is_open()
            && !self.indicator_picker.is_open()
            && self
                .focused_market_chart()
                .is_some_and(|chart| chart.takes_indicators())
            && ui.input_mut(|input| shortcut::OPEN_INDICATORS.consume(input))
        {
            self.indicator_picker.open();
            return;
        }
        if reach && ui.input_mut(|input| shortcut::GO_TO_DATE.consume(input)) {
            self.open_go_to_date_for_focused();
        }
        if reach && ui.input_mut(|input| shortcut::OBJECT_TREE.consume(input)) {
            self.toggle_object_tree();
        }
        self.chart_only_key(ui, !reach);
        if reach && ui.input_mut(|input| shortcut::TOGGLE_COPILOT.consume(input)) {
            self.copilot.toggle();
        }
        let (undo, redo) =
            ui.input(|input| (shortcut::UNDO.peek(input), shortcut::REDO.peek(input)));
        if undo && reach {
            self.undo(ui.ctx());
        }
        if redo && reach {
            self.redo(ui.ctx());
        }
        if reach && ui.input_mut(|input| shortcut::HIDE_DRAWINGS.consume(input)) {
            self.tools.toggle_hide_all();
        }
        if reach && ui.input_mut(|input| shortcut::HIDE_POSITIONS.consume(input)) {
            self.trade.toggle_lines_hidden();
        }
        // TradingView's Alt+R and Alt+W, and the sidebar's own toggle. Option+letter types a
        // character on a Mac, so a text field keeps them.
        if reach && ui.input_mut(|input| shortcut::RESET_CHART_VIEW.consume(input)) {
            self.reset_focused_view();
        }
        if reach && ui.input_mut(|input| shortcut::MAXIMIZE_CHART.consume(input)) {
            self.toggle_maximized_focused();
        }
        if reach && ui.input_mut(|input| shortcut::WATCHLIST_ADD.consume(input)) {
            self.add_focused_to_watchlist();
        }
        if reach && ui.input_mut(|input| shortcut::WATCHLIST_TOGGLE.consume(input)) {
            self.watchlist_pane.toggle();
        }
        // Alt+A starts an alert on the focused chart's market, like the toolbar's Alert.
        if reach && ui.input_mut(|input| shortcut::CREATE_ALERT.consume(input)) {
            self.create_alert_for_focused_chart();
        }
        // Alt+Shift+S / Alt+Shift+B: sell or buy at the crosshair price, as the "+" menu's rows.
        if reach && ui.input_mut(|input| shortcut::SELL_AT_CURSOR.consume(input)) {
            self.request_order_at_cursor(crate::model::paper::PaperOrderSide::Sell);
        }
        if reach && ui.input_mut(|input| shortcut::BUY_AT_CURSOR.consume(input)) {
            self.request_order_at_cursor(crate::model::paper::PaperOrderSide::Buy);
        }
        // Alt+Shift+→ scrolls the focused chart to its most recent bar.
        if reach
            && ui.input_mut(|input| shortcut::SCROLL_TO_LATEST.consume(input))
            && let Some(chart_id) = self.resolved_focused_id()
            && let Some(chart) = self.charts.iter_mut().find(|chart| chart.id == chart_id)
        {
            chart.chart.scroll_to_latest_for_user();
        }
        self.handle_navigation_keys(ui);
        // Alt (Option) and a letter arm a line tool, like the strip's tile does. Option+letter
        // types a character on a Mac, so a text field keeps it.
        if reach {
            for tool in Tool::GROUPED {
                let pressed = shortcut::tool(tool)
                    .is_some_and(|shortcut| ui.input_mut(|input| shortcut.consume(input)));
                if pressed {
                    self.toggle_tool(tool);
                    self.sync_drawing_prefs();
                }
            }
        }
        // Alt+P and Alt+L switch the focused chart's price scale, and press again to go back to
        // Regular.
        if reach && let Some(chart_id) = self.resolved_focused_id() {
            for target in [PriceScaleMode::Percent, PriceScaleMode::Logarithmic] {
                let pressed = shortcut::scale_mode(target)
                    .is_some_and(|shortcut| ui.input_mut(|input| shortcut.consume(input)));
                if let Some(chart) = self.charts.iter().find(|chart| chart.id == chart_id)
                    && pressed
                {
                    self.set_scale_mode(chart_id, chart.scale_mode.toggled(target));
                }
            }
        }
        // Alt+I flips the focused chart's price axis. A letter on a Mac too, so a text field keeps it.
        if reach
            && let Some(chart_id) = self.resolved_focused_id()
            && ui.input_mut(|input| shortcut::SCALE_INVERT.consume(input))
        {
            self.toggle_price_inverted(chart_id);
        }
        // The snapshot shortcuts act on the focused chart, the one whose frame is lit. Option+S
        // types a letter on a Mac, so they leave a text field alone.
        if reach && let Some(chart_id) = self.resolved_focused_id() {
            for action in [
                SnapshotAction::Download,
                SnapshotAction::CopyImage,
                SnapshotAction::CopyLink,
            ] {
                let pressed = shortcut::snapshot(action)
                    .is_some_and(|shortcut| ui.input_mut(|input| shortcut.consume(input)));
                if pressed {
                    self.begin_snapshot(ui.ctx(), chart_id, action);
                }
            }
        }
        // macOS owns Save in its menu (`NativeCommand::SaveCurrentLayout`); everywhere else the
        // shortcut is handled here, in the tab that has focus.
        if !shortcut::is_mac()
            && !self.layout.is_prompting()
            && ui.input_mut(|input| shortcut::SAVE.consume(input))
        {
            self.save_layout(ui.ctx());
        }
    }

    /// The arrows scroll the focused chart and Ctrl+Up/Down (⌘ on a Mac) zoom it, as the buttons of
    /// its navigation group do (one step of theirs, so linked charts follow the same way). A bare
    /// key, so only while `keyboard_free` holds, and not while a table's cell is selected on a chart,
    /// which takes the arrows itself.
    fn handle_navigation_keys(&mut self, ui: &egui::Ui) {
        let ctx = ui.ctx();
        if !self.keyboard_free(ctx) || crate::ui::table_cell_selected(ctx) {
            return;
        }
        let Some(id) = self.resolved_focused_id() else {
            return;
        };
        let key = ui.input_mut(|input| {
            [
                (shortcut::CHART_SCROLL_LEFT, ChartKey::ScrollBack),
                (shortcut::CHART_SCROLL_RIGHT, ChartKey::ScrollForward),
                (shortcut::CHART_ZOOM_IN, ChartKey::ZoomIn),
                (shortcut::CHART_ZOOM_OUT, ChartKey::ZoomOut),
            ]
            .into_iter()
            .find_map(|(shortcut, key)| shortcut.consume(input).then_some(key))
        });
        if let Some(key) = key
            && let Some(chart) = self.charts.iter_mut().find(|chart| chart.id == id)
        {
            chart.chart.request_navigation(key);
            ctx.request_repaint();
        }
    }

    /// Whether nothing but the charts has the keyboard: no text field, menu, sheet, picker or
    /// dialog, so a bare key (a letter, Space) is the person talking to the chart.
    pub(super) fn keyboard_free(&self, ctx: &egui::Context) -> bool {
        !self.sheet_over_charts()
            && !self.symbol_picker.is_open()
            && !self.indicator_picker.is_open()
            && !self.tools.has_dialog()
            && !self.content.sheet_open()
            && !self.context_menu_open()
            && !self.layout.is_prompting()
            && !self.go_to.is_open()
            && !ctx.egui_wants_keyboard_input()
            && !egui::Popup::is_any_open(ctx)
            && ctx.memory(|memory| memory.top_modal_layer()).is_none()
    }

    /// Typing on the chart, as on TradingView: a number opens the timeframe picker holding it
    /// ("4h"), a letter the symbol search ("btc"). Only text nothing else took this frame, with no
    /// modifier held (an Alt shortcut types a symbol on a Mac), on a tab with charts (the new-tab
    /// page has its own search).
    pub(super) fn handle_type_ahead(&mut self, ctx: &egui::Context) {
        if self.charts.is_empty() || !self.keyboard_free(ctx) {
            return;
        }
        let typed = ctx.input_mut(|input| {
            let held = input.modifiers;
            if held.command || held.ctrl || held.alt || held.mac_cmd {
                return None;
            }
            let text: String = input
                .events
                .iter()
                .filter_map(|event| match event {
                    egui::Event::Text(text) => Some(text.as_str()),
                    _ => None,
                })
                .collect();
            let launch = TypeAhead::of(&text)?;
            input
                .events
                .retain(|event| !matches!(event, egui::Event::Text(_)));
            Some(launch)
        });
        match typed {
            Some(TypeAhead::Timeframe(text)) => {
                // The toolbar is drawn before the charts, so its picker opens next frame.
                self.typed_timeframe = Some(text);
                ctx.request_repaint();
            }
            Some(TypeAhead::Symbol(text)) => self.symbol_picker.open_typed(&text),
            None => {}
        }
    }

    /// Alt+R: the focused chart back on its latest bars at the default zoom, as the context
    /// menu's Reset chart view does.
    fn reset_focused_view(&mut self) {
        if let Some(id) = self.resolved_focused_id()
            && let Some(chart) = self.charts.iter_mut().find(|chart| chart.id == id)
        {
            chart.chart.reset_view_for_user();
        }
    }
}
