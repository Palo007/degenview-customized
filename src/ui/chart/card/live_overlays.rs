//! What the live chart adds to a frame on top of what a snapshot shows: everything the user can
//! point at.

use super::events::{self, Placed as PlacedEvent};
use super::frame::{FrameData, FrameLayout, Overlays, PaneSlot, paint_pane_title, pane_title};
use super::overlays::OverlayFrame;
use super::*;
use crate::ui::chart::legend as legend_ui;
use crate::ui::chart::scale_menu;
use crate::ui::paper::chart_trading::{MarkerMenu, PaperOverlayAction};
use crate::ui::{kit, theme};

pub(super) struct LiveOverlays<'a> {
    pub ui: &'a mut egui::Ui,
    pub response: &'a Response,
    pub card: &'a ChartCard,
    pub replay: &'a mut ReplayChartFrame,
    pub chart_id: u64,
    pub chart_hovered: bool,
    pub pane_actions: Vec<(PaneKey, PaneAction)>,
    pub alert_menu: Option<lines::LineMenu>,
    pub alert_moves: Vec<lines::AlertMove>,
    pub alert_toggled: Vec<crate::model::alert::AlertId>,
    pub alert_deleted: Vec<crate::model::alert::AlertId>,
    pub paper: (Vec<PaperOverlayAction>, Option<MarkerMenu>),
    pub live: Vec<crate::ui::broker::chart_trading::BrokerOverlayAction>,
    pub navigation: Option<buttons::NavAction>,
    pub scale_mode: Option<PriceScaleMode>,
    /// "Invert scale" was picked from the corner menu this frame.
    pub invert_scale: bool,
    /// "Indicator name labels" / "Indicator value labels" was picked from the corner menu.
    pub flip_name_labels: bool,
    pub flip_value_labels: bool,
    pub overlay_action: Option<indicator_action::Action>,
    pub on_overlay_card: bool,
    /// The indicator under the pointer this frame, when it may pick one.
    pub indicator_hit: Option<crate::ui::chart::indicator_action::Kind>,
    /// The indicator under this frame's middle click: it is removed.
    pub indicator_removal: Option<crate::ui::chart::indicator_action::Kind>,
    /// A click on the plot while an input pick is under way.
    pub input_click: Option<script_inputs::PickClick>,
    /// Cancel was clicked on the input pick's note bar.
    pub input_cancelled: bool,
    /// The selected script's drag handles to show.
    pub input_handles: Option<script_inputs::HandleSet>,
    /// A handle was dragged and released this frame.
    pub input_move: Option<script_inputs::HandleMove>,
    pub events: events::PointerOutcome,
    /// Whether a press on an event marker is the marker's this frame.
    pub markers_enabled: bool,
    /// What the indicator legend asked for.
    pub legend: legend_ui::Outcome,
}

/// The widest a script tooltip gets before it wraps (inferred: TradingView does not document it).
const PINE_TOOLTIP_WIDTH: f32 = 320.0;

impl Overlays for LiveOverlays<'_> {
    fn after_drawings(
        &mut self,
        layer: &mut DrawingLayer,
        surfaces: &Surfaces,
        drawing: &mut DrawingFrame,
        layout: &FrameLayout,
    ) {
        let held = self
            .card
            .pointer_is_held(layout.main_visible, self.replay.selecting);
        let taken = self.replay.selecting || held;
        if layout.main_visible && !taken && !self.card.picking_point(drawing.tool, taken) {
            layer.overlay(self.ui, surfaces, drawing);
        }
    }

    fn after_tables(
        &mut self,
        main_painter: &egui::Painter,
        data: &FrameData,
        layout: &FrameLayout,
        view: &View,
    ) {
        if self.card.input_pick.is_some() {
            if let Some(position) = self
                .response
                .hover_pos()
                .filter(|at| layout.plot.contains(*at))
            {
                self.ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
                if self.response.clicked() {
                    self.input_click = script_inputs::click_at(
                        position,
                        layout.plot,
                        view,
                        self.card.appearance.price_format(),
                        &|index| data.bar_open_time(index),
                    );
                }
                if let Some(pick) = &self.card.input_pick {
                    let slots = view.slots(layout.plot);
                    let bar = overlay::candle_at(position.x, &slots, view.start, view.end);
                    let x = bar.map(|index| slots.centre(index as f64));
                    let time_text = bar.map(|index| self.card.time_text(data.bar_open_time(index)));
                    let price = view.scale.price(position.y);
                    script_inputs::paint_marker(
                        main_painter,
                        layout.plot,
                        layout.rect,
                        &layout.style,
                        pick.step().want,
                        x,
                        position.y,
                        time_text.as_deref(),
                        &view
                            .scale
                            .tag_label(self.card.appearance.price_format(), price),
                    );
                }
            }
        } else if self.replay.selecting {
            let pick_time = |index: usize| data.bar_open_time(index);
            self.card.handle_start_pick(
                self.ui,
                self.response,
                main_painter,
                layout.plot,
                &pick_time,
                view,
                self.replay,
            );
        }
        if self.replay.active {
            overlay::paint_active(main_painter, self.card.below_header(layout.plot));
        }
        self.card.paint_zoom(self.ui, main_painter, layout.plot);
        self.card.paint_explain(
            self.ui,
            main_painter,
            layout.plot,
            view,
            data.bars,
            self.card
                .bar_calendar(data.chart_type, (data.symbol, data.source)),
        );
    }

    fn pointer(&self) -> Option<Pos2> {
        self.response.hover_pos()
    }

    fn indicator_picking(&self, drawing: &DrawingFrame, layout: &FrameLayout) -> bool {
        layout.main_visible
            && drawing.tool == crate::model::Tool::Cursor
            && drawing.cursor != crate::model::CursorMode::Eraser
            && !drawing.keys_blocked
            && !self.replay.selecting
            && !self
                .card
                .pointer_is_held(layout.main_visible, self.replay.selecting)
    }

    fn indicator_selected(&self) -> Option<crate::ui::chart::indicator_action::Kind> {
        self.card.selected_indicator
    }

    fn indicator_hit(&mut self, hit: Option<crate::ui::chart::indicator_action::Kind>) {
        self.indicator_hit = hit;
    }

    fn indicator_removal(&mut self, hit: Option<crate::ui::chart::indicator_action::Kind>) {
        self.indicator_removal = hit;
    }

    fn pine_tooltip(&mut self, target: &HoverTarget) {
        // The canvas is one response; the tooltip is asked of a copy that covers the label or
        // cell, so egui places it there and keeps its own delay and "only when still" rules.
        let mut over = self.response.clone();
        over.rect = target.rect;
        over.interact_rect = target.rect;
        over.on_hover_ui(|ui| {
            ui.set_max_width(PINE_TOOLTIP_WIDTH);
            ui.label(kit::text(
                target.text.clone(),
                12.0,
                kit::REGULAR,
                theme::text_primary(),
            ));
        });
    }

    fn legend(&mut self, painter: &egui::Painter, plan: &legend_ui::Plan, look: legend_ui::Look) {
        // A click that means something else, or a drag begun on the plot, passes the rows by.
        let interactive = !self.replay.selecting
            && !self.card.snapshot_select
            && self.card.setup.pick.is_none()
            && !self.response.dragged();
        let live = legend_ui::Live {
            selected: self.card.selected_indicator().and_then(|kind| kind.key()),
            open: self.card.configuring,
            interactive,
        };
        self.legend = legend_ui::show(self.ui, painter, self.chart_id, plan, look, live);
    }

    fn pane(&mut self, painter: &egui::Painter, layout: &FrameLayout, slot: &PaneSlot) {
        // A script waiting for its inputs has nothing to act on yet.
        if slot
            .id
            .script()
            .is_some_and(|id| self.card.pending_script(id).is_some())
        {
            return;
        }
        let hovered = self.ui.rect_contains_pointer(slot.rect);
        paint_pane_title(painter, layout, slot, hovered);
        // The panes of waiting scripts come last and there is nothing in them to trade places with.
        let waiting = self
            .card
            .setup
            .pending
            .iter()
            .filter(|p| !p.overlay)
            .count();
        if let Some(action) = buttons::pane(
            self.ui,
            egui::Id::unique(("pane-buttons", self.chart_id, slot.id)),
            slot.rect,
            layout.plot.right(),
            if slot.name.is_empty() {
                slot.legend
            } else {
                pane_title(painter, layout, slot).1
            },
            slot.tables,
            &layout.style,
            buttons::PaneState {
                can_move_up: slot.index > 0,
                can_move_down: slot.index + 1 + waiting < slot.count,
                collapsed: slot.collapsed,
                maximized: slot.maximized,
            },
            hovered,
        ) {
            self.pane_actions.push((slot.id, action));
        }
    }

    fn finish(
        &mut self,
        data: &FrameData,
        layout: &FrameLayout,
        view: &View,
        overlays: &OverlayFrame,
        markers: &[PlacedEvent],
        tables: &[Rect],
    ) {
        let (plot, scale) = (layout.plot, &view.scale);
        if !self.card.sloped_alerts.is_empty() {
            let projection = view.projection(
                plot,
                data.candles,
                data.candles,
                self.card.appearance.price_format(),
                self.card
                    .bar_calendar(data.chart_type, (data.symbol, data.source)),
                self.ui.ctx(),
            );
            lines::show_sloped(self.ui, plot, scale, &self.card.sloped_alerts, |time_ms| {
                projection.x(time_ms)
            });
        }
        if let Some(set) = &self.input_handles {
            let format = self.card.appearance.price_format();
            let projection = view.projection(
                plot,
                data.candles,
                data.candles,
                format,
                self.card
                    .bar_calendar(data.chart_type, (data.symbol, data.source)),
                self.ui.ctx(),
            );
            let card = self.card;
            self.input_move = script_inputs::show_handles(
                self.ui,
                self.chart_id,
                layout,
                view,
                &projection,
                data,
                set,
                format,
                &|time| card.time_text(time),
            );
        }
        let alerts = lines::show(
            self.ui,
            plot,
            scale,
            &self.card.alert_lines,
            self.card.price_format(),
            self.card.alert_market,
            &self.card.alert_open,
        );
        if alerts.menu.is_some() {
            self.alert_menu = alerts.menu;
        }
        self.alert_moves.extend(alerts.moves);
        self.alert_toggled.extend(alerts.toggled);
        self.alert_deleted.extend(alerts.deleted);
        self.paper = self
            .card
            .paper
            .show_markers(self.ui, self.card.below_header(plot), scale);
        self.live = self
            .card
            .live
            .show_markers(self.ui, self.card.below_header(plot), scale);
        if !self.replay.selecting
            && let Some(action) = buttons::navigation(
                self.ui,
                egui::Id::unique(("nav-buttons", self.chart_id)),
                // Above the event markers, so neither covers the other.
                plot.with_max_y(plot.bottom() - events::strip_height(markers)),
                tables,
                &layout.style,
                self.chart_hovered,
            )
        {
            self.navigation = Some(action);
        }
        if !self.replay.selecting
            && let Some(action) = buttons::latest(
                self.ui,
                egui::Id::unique(("latest-button", self.chart_id)),
                plot.with_max_y(plot.bottom() - events::strip_height(markers)),
                tables,
                &layout.style,
                self.card.latest_is_away(),
            )
        {
            self.navigation = Some(action);
        }
        // After the other plot widgets: a marker is the smallest target, so it wins the pointer.
        if !markers.is_empty() {
            let releases = self.card.releases(data);
            self.events = events::pointer(
                self.ui,
                self.chart_id,
                plot,
                markers,
                &self.card.known_events(data.symbol, &releases),
                self.card.today(data),
                self.card.event_pin,
                self.markers_enabled,
            );
        }
        if let Some(pick) = &self.card.input_pick
            && script_inputs::show_note(self.ui.ctx(), self.chart_id, plot, pick)
        {
            self.input_cancelled = true;
        }
        let card = self.card.overlay_card(
            self.ui,
            self.chart_id,
            self.card.below_header(plot),
            view,
            overlays,
        );
        self.overlay_action = card.action;
        self.on_overlay_card = card.on_card;
        // The scale menu sits where the axes meet, which a chart with no plot to draw has not got.
        if layout.main_visible
            && self.card.scale_menu
            && let Some(cell) = scale_menu::corner(plot, layout.rect)
        {
            let state = scale_menu::ScaleButton {
                mode: scale.mode,
                logarithmic_drawn: scale.logarithmic,
                inverted: scale.inverted,
                indicator_values: self.card.appearance.canvas.indicator_value_labels,
                indicator_names: self.card.appearance.canvas.indicator_name_labels,
            };
            match scale_menu::show(self.ui, scale_menu::id(self.chart_id), cell, &state) {
                Some(scale_menu::Pick::Mode(mode)) => self.scale_mode = Some(mode),
                Some(scale_menu::Pick::Invert) => self.invert_scale = true,
                Some(scale_menu::Pick::NameLabels) => self.flip_name_labels = true,
                Some(scale_menu::Pick::ValueLabels) => self.flip_value_labels = true,
                None => {}
            }
        }
    }
}
