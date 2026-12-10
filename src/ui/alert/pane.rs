//! The docked Alerts pane: an Alerts list and a Log, with a toolbar (create, search, sort, more).
//! Pure choices live in `model::alert::pane`; this file draws them and reports what was asked.

use crate::model::alert::pane::{
    self, AlertPanePrefs, PaneColumns, PaneFocus, PaneRow, PaneSort, ShowAlerts,
};
use crate::model::alert::pine::{PineAlertState, PineAlertSubscription};
use crate::model::alert::{AlertCondition, AlertId, AlertState, AlertTriggerEvent, PriceAlert};
use crate::ui::icons::Icon;
use crate::ui::kit::time_text::relative_time;
use crate::ui::{kit, theme};
use eframe::egui::{self, Id, Pos2, Rect, Sense, Vec2};
use std::collections::{HashMap, HashSet};

const ROW_HEIGHT: f32 = 44.0;
const TOOLBAR_HEIGHT: f32 = 28.0;
const MARGIN: f32 = 8.0;
/// A column's label, whether it shows, and how to reach its switch in the prefs.
type ColumnToggle<'a> = (&'a str, bool, fn(&mut PaneColumns) -> &mut bool);

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PaneTab {
    #[default]
    Alerts,
    Log,
}

/// The ids a bulk action covers, price alerts and script alerts.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BulkIds {
    pub alerts: Vec<AlertId>,
    pub scripts: Vec<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AlertPaneAction {
    Create,
    SetPrefs(AlertPanePrefs),
    /// A row was clicked (slice B3 opens its chart).
    Open(PaneRow),
    /// A log row was clicked (slice B3 opens its chart).
    OpenEvent(u64),
    Edit(AlertId),
    SetState(AlertId, AlertState),
    Delete(AlertId),
    PauseScript(u64),
    RearmScript(u64),
    DeleteScript(u64),
    RestartAll(BulkIds),
    PauseAll(BulkIds),
    DeleteInactive(BulkIds),
    OpenAlertsWindow,
    OpenNotificationSettings,
}

#[derive(Default)]
pub struct AlertPaneState {
    pub tab: PaneTab,
    pub search: String,
    pub searching: bool,
    /// The row last opened, drawn with the selection tint.
    pub selected: Option<PaneRow>,
    confirm_delete: Option<BulkIds>,
}

pub struct AlertPaneInput<'a> {
    pub alerts: &'a [PriceAlert],
    pub scripts: &'a [PineAlertSubscription],
    pub history: &'a [AlertTriggerEvent],
    pub last_fired: &'a HashMap<AlertId, i64>,
    pub muted: &'a HashSet<AlertId>,
    pub prefs: AlertPanePrefs,
    pub focus: PaneFocus<'a>,
    pub now_ms: i64,
}

// MARK: Pure helpers

pub fn sort_label(sort: PaneSort) -> &'static str {
    match sort {
        PaneSort::Newest => "Newest first",
        PaneSort::Symbol => "Symbol",
        PaneSort::LastTriggered => "Last triggered",
    }
}

/// "Crossing line" for a line alert, else the center's condition label.
pub fn condition_text(condition: &AlertCondition) -> String {
    match condition {
        AlertCondition::CrossesLineAbove { .. } | AlertCondition::CrossesLineBelow { .. } => {
            "Crossing line".to_owned()
        }
        other => crate::ui::alert::center::condition_chip(other).1,
    }
}

/// The log's wording: "BTC crossed 101".
pub fn log_text(event: &AlertTriggerEvent) -> String {
    format!(
        "{} crossed {}",
        event.asset.symbol,
        event.format_price(event.target)
    )
}

const MORE_LABELS: [&str; 8] = [
    "Restart all inactive",
    "Pause all",
    "Delete all inactive",
    "Current symbol",
    "Current time interval",
    "Last triggered",
    "Open Alerts window\u{2026}",
    "Alerts settings\u{2026}",
];

// MARK: View

pub fn show(
    ui: &mut egui::Ui,
    state: &mut AlertPaneState,
    input: &AlertPaneInput,
) -> Vec<AlertPaneAction> {
    let mut actions = Vec::new();
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    ui.add_space(MARGIN);
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(MARGIN as i8, 0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let width = ui.available_width();
            kit::segmented_filling(
                ui,
                Id::unique("alert-pane-tab"),
                &[(PaneTab::Alerts, "Alerts"), (PaneTab::Log, "Log")],
                &mut state.tab,
                width,
            );
        });
    ui.add_space(MARGIN);
    toolbar(ui, state, input, &mut actions);
    if state.searching {
        egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(MARGIN as i8, 4))
            .show(ui, |ui| {
                let id = Id::unique("alert-pane-search");
                let width = ui.available_width();
                kit::search_field(ui, id, &mut state.search, "Search", width);
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    state.searching = false;
                    state.search.clear();
                }
            });
    }
    ui.painter().hline(
        ui.max_rect().x_range(),
        ui.cursor().top(),
        egui::Stroke::new(1.0, theme::separator()),
    );
    let height = ui.available_height().max(60.0);
    match state.tab {
        PaneTab::Alerts => alerts_list(ui, state, input, height, &mut actions),
        PaneTab::Log => log_list(ui, state, input, height),
    }
    delete_dialog(ui.ctx(), state, &mut actions);
    actions
}

fn toolbar(
    ui: &mut egui::Ui,
    state: &mut AlertPaneState,
    input: &AlertPaneInput,
    actions: &mut Vec<AlertPaneAction>,
) {
    let (row, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), TOOLBAR_HEIGHT),
        Sense::hover(),
    );
    let button =
        |x: f32| Rect::from_min_size(Pos2::new(x, row.center().y - 13.0), Vec2::splat(26.0));
    let tip = format!(
        "Create alert ({})",
        crate::ui::shortcut::CREATE_ALERT.label()
    );
    let create = button(row.left() + MARGIN);
    if kit::hover_button(
        ui,
        create,
        Id::unique("alert-pane-create"),
        Icon::Plus,
        &tip,
        true,
        true,
    )
    .clicked()
    {
        actions.push(AlertPaneAction::Create);
    }
    let more = button(row.right() - MARGIN - 26.0);
    let sort = more.translate(Vec2::new(-28.0, 0.0));
    let search = sort.translate(Vec2::new(-28.0, 0.0));
    if kit::hover_button(
        ui,
        search,
        Id::unique("alert-pane-search-toggle"),
        Icon::Magnifier,
        "Search",
        true,
        true,
    )
    .clicked()
    {
        state.searching = !state.searching;
        if !state.searching {
            state.search.clear();
        }
    }
    let response = kit::hover_button(
        ui,
        sort,
        Id::unique("alert-pane-sort"),
        Icon::ChevronUpDown,
        "Sort",
        true,
        true,
    );
    let labels = ["Newest first", "Symbol", "Last triggered"];
    kit::fitted_menu(ui, &response, egui::RectAlign::BOTTOM_END, &labels, |ui| {
        for choice in [PaneSort::Newest, PaneSort::Symbol, PaneSort::LastTriggered] {
            let mut row = kit::MenuRow::new(sort_label(choice));
            row.current = input.prefs.sort == choice;
            if kit::menu_row(ui, row).clicked() {
                actions.push(AlertPaneAction::SetPrefs(AlertPanePrefs {
                    sort: choice,
                    ..input.prefs
                }));
                ui.close();
            }
        }
    });
    let response = kit::hover_button(
        ui,
        more,
        Id::unique("alert-pane-more"),
        Icon::Ellipsis,
        "More",
        true,
        true,
    );
    more_menu(ui, &response, state, input, actions);
}

fn more_menu(
    ui: &mut egui::Ui,
    response: &egui::Response,
    state: &mut AlertPaneState,
    input: &AlertPaneInput,
    actions: &mut Vec<AlertPaneAction>,
) {
    let counts = pane::counts(
        input.alerts,
        input.scripts,
        &input.prefs,
        &input.focus,
        &state.search,
    );
    // The counts sit at the right of their rows, so the fitted width measures them too.
    let shown = [
        counts.all.to_string(),
        counts.active.to_string(),
        counts.inactive.to_string(),
        format!("{}/{}", counts.price_shown, counts.price_total),
        format!("{}/{}", counts.technicals_shown, counts.technicals_total),
    ];
    let mut rows: Vec<(&str, Option<&str>)> = MORE_LABELS.iter().map(|l| (*l, None)).collect();
    for (label, text) in ["All", "Active only", "Inactive only", "Price", "Technicals"]
        .into_iter()
        .zip(&shown)
    {
        rows.push((label, Some(text.as_str())));
    }
    kit::fitted_menu_rows_closing(
        ui,
        response,
        egui::RectAlign::BOTTOM_END,
        &rows,
        egui::PopupCloseBehavior::CloseOnClickOutside,
        |ui| {
            let prefs = input.prefs;
            let restart = BulkIds {
                alerts: pane::restartable(input.alerts, input.muted),
                scripts: pane::restartable_scripts(input.scripts),
            };
            let pause = BulkIds {
                alerts: pane::pausable(input.alerts),
                scripts: pane::pausable_scripts(input.scripts),
            };
            let delete = BulkIds {
                alerts: pane::deletable_inactive(input.alerts),
                scripts: pane::deletable_inactive_scripts(input.scripts),
            };
            let empty = |ids: &BulkIds| ids.alerts.is_empty() && ids.scripts.is_empty();
            let action_row = |ui: &mut egui::Ui, icon, label, ids: BulkIds, destructive| {
                let mut row = kit::MenuRow::new(label);
                row.icon = Some(icon);
                row.enabled = !empty(&ids);
                row.destructive = destructive;
                kit::menu_row(ui, row).clicked().then_some(ids)
            };
            if let Some(ids) =
                action_row(ui, Icon::PlayFill, "Restart all inactive", restart, false)
            {
                actions.push(AlertPaneAction::RestartAll(ids));
                ui.close();
            }
            if let Some(ids) = action_row(ui, Icon::PauseFill, "Pause all", pause, false) {
                actions.push(AlertPaneAction::PauseAll(ids));
                ui.close();
            }
            if let Some(ids) = action_row(ui, Icon::Trash, "Delete all inactive", delete, true) {
                state.confirm_delete = Some(ids);
                ui.close();
            }
            kit::menu_separator(ui);
            kit::menu_heading(ui, "SHOW ALERTS");
            for (choice, label, count) in [
                (ShowAlerts::All, "All", &shown[0]),
                (ShowAlerts::Active, "Active only", &shown[1]),
                (ShowAlerts::Inactive, "Inactive only", &shown[2]),
            ] {
                let mut row = kit::MenuRow::new(label);
                row.current = prefs.show == choice;
                row.shortcut = Some(count.as_str());
                if kit::menu_row(ui, row).clicked() {
                    actions.push(AlertPaneAction::SetPrefs(AlertPanePrefs {
                        show: choice,
                        ..prefs
                    }));
                }
            }
            kit::menu_heading(ui, "FILTER ALERTS");
            let toggle = |ui: &mut egui::Ui, label: &str, on: bool, count: Option<&str>| {
                let mut row = kit::MenuRow::new(label);
                row.checked = on;
                row.shortcut = count;
                kit::menu_row(ui, row).clicked()
            };
            if toggle(ui, "Current symbol", prefs.current_symbol, None) {
                actions.push(AlertPaneAction::SetPrefs(AlertPanePrefs {
                    current_symbol: !prefs.current_symbol,
                    ..prefs
                }));
            }
            if toggle(ui, "Current time interval", prefs.current_interval, None) {
                actions.push(AlertPaneAction::SetPrefs(AlertPanePrefs {
                    current_interval: !prefs.current_interval,
                    ..prefs
                }));
            }
            kit::menu_heading(ui, "SHOW ALERTS BY TYPE");
            if toggle(ui, "Price", prefs.types.price, Some(&shown[3])) {
                let mut next = prefs;
                next.types.price = !prefs.types.price;
                actions.push(AlertPaneAction::SetPrefs(next));
            }
            if toggle(ui, "Technicals", prefs.types.technicals, Some(&shown[4])) {
                let mut next = prefs;
                next.types.technicals = !prefs.types.technicals;
                actions.push(AlertPaneAction::SetPrefs(next));
            }
            kit::menu_heading(ui, "CUSTOMIZE LIST");
            let columns: [ColumnToggle; 5] = [
                ("Name", prefs.columns.name, |c| &mut c.name),
                ("Message", prefs.columns.message, |c| &mut c.message),
                ("Source icon", prefs.columns.source_icon, |c| {
                    &mut c.source_icon
                }),
                ("Instrument logo", prefs.columns.logo, |c| &mut c.logo),
                ("Last triggered", prefs.columns.last_triggered, |c| {
                    &mut c.last_triggered
                }),
            ];
            for (label, on, field) in columns {
                if toggle(ui, label, on, None) {
                    let mut next = prefs;
                    let slot = field(&mut next.columns);
                    *slot = !on;
                    actions.push(AlertPaneAction::SetPrefs(next));
                }
            }
            kit::menu_separator(ui);
            if kit::menu_item(ui, Icon::Bell, "Open Alerts window\u{2026}", true, false) {
                actions.push(AlertPaneAction::OpenAlertsWindow);
                ui.close();
            }
            if kit::menu_item(ui, Icon::Gear, "Alerts settings\u{2026}", true, false) {
                actions.push(AlertPaneAction::OpenNotificationSettings);
                ui.close();
            }
        },
    );
}

fn delete_dialog(
    ctx: &egui::Context,
    state: &mut AlertPaneState,
    actions: &mut Vec<AlertPaneAction>,
) {
    let Some(ids) = state.confirm_delete.clone() else {
        return;
    };
    let count = ids.alerts.len() + ids.scripts.len();
    let title = format!(
        "Delete {count} inactive alert{}?",
        if count == 1 { "" } else { "s" }
    );
    match kit::confirm(
        ctx,
        Id::unique("alert-pane-delete-inactive"),
        &kit::Confirm {
            icon: Icon::Trash,
            title: &title,
            message: "Their trigger history is kept.",
            destructive: "Delete",
        },
    ) {
        Some(kit::ConfirmOutcome::Confirmed) => {
            actions.push(AlertPaneAction::DeleteInactive(ids));
            state.confirm_delete = None;
        }
        Some(kit::ConfirmOutcome::Cancelled) => state.confirm_delete = None,
        None => {}
    }
}

fn alerts_list(
    ui: &mut egui::Ui,
    state: &mut AlertPaneState,
    input: &AlertPaneInput,
    height: f32,
    actions: &mut Vec<AlertPaneAction>,
) {
    let rows = pane::rows(
        input.alerts,
        input.scripts,
        input.last_fired,
        &input.prefs,
        &input.focus,
        &state.search,
    );
    if rows.is_empty() {
        let (rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
        let empty = input.alerts.is_empty() && input.scripts.is_empty();
        if empty {
            kit::empty_state(
                ui,
                rect,
                Icon::Bell,
                "No alerts yet",
                "Add one with + or Alt+A on a chart.",
            );
        } else {
            kit::empty_state(ui, rect, Icon::Bell, "No alerts match these filters.", "");
            let link = Rect::from_center_size(
                Pos2::new(rect.center().x, rect.center().y + 48.0),
                Vec2::new(120.0, 20.0),
            );
            let response = ui.interact(link, Id::unique("alert-pane-clear"), Sense::click());
            ui.painter().text(
                link.center(),
                egui::Align2::CENTER_CENTER,
                "Clear filters",
                egui::FontId::proportional(kit::size::SUBHEADLINE),
                theme::text_secondary(),
            );
            if response.clicked() {
                state.search.clear();
                actions.push(AlertPaneAction::SetPrefs(AlertPanePrefs {
                    show: ShowAlerts::All,
                    current_symbol: false,
                    current_interval: false,
                    types: Default::default(),
                    ..input.prefs
                }));
            }
        }
        return;
    }
    let by_id: HashMap<AlertId, &PriceAlert> = input.alerts.iter().map(|a| (a.id, a)).collect();
    let scripts: HashMap<u64, &PineAlertSubscription> =
        input.scripts.iter().map(|s| (s.id, s)).collect();
    egui::ScrollArea::vertical()
        .id_salt("alert-pane-list")
        .max_height(height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            kit::scroll::keep_bars_visible(ui);
            for row in rows {
                match row {
                    PaneRow::Price(id) => {
                        if let Some(alert) = by_id.get(&id) {
                            price_row(ui, state, input, alert, actions);
                        }
                    }
                    PaneRow::Script(id) => {
                        if let Some(script) = scripts.get(&id) {
                            script_row(ui, state, script, actions);
                        }
                    }
                }
            }
        });
}

fn row_frame(ui: &mut egui::Ui, id: Id, selected: bool) -> (Rect, egui::Response, bool) {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), ROW_HEIGHT), Sense::click());
    let hovered = response.hovered() || ui.rect_contains_pointer(rect);
    if selected {
        ui.painter()
            .rect_filled(rect, 0.0, theme::selected_tint(true));
    } else if hovered {
        ui.painter().rect_filled(rect, 0.0, theme::quaternary(0.3));
    }
    let _ = id;
    (rect, response, hovered)
}

fn text_line(ui: &egui::Ui, at: Pos2, width: f32, text: &str, size: f32, color: egui::Color32) {
    let galley = kit::galley(ui, text, size, kit::REGULAR, color, width.max(20.0));
    ui.painter().galley(at, galley, color);
}

fn price_row(
    ui: &mut egui::Ui,
    state: &mut AlertPaneState,
    input: &AlertPaneInput,
    alert: &PriceAlert,
    actions: &mut Vec<AlertPaneAction>,
) {
    let selected = state.selected == Some(PaneRow::Price(alert.id));
    let (rect, response, hovered) = row_frame(ui, Id::unique(("alert-pane-row", alert.id)), selected);
    let columns = input.prefs.columns;
    let mut left = rect.left() + MARGIN + 4.0;
    if columns.logo {
        let logo = Rect::from_min_size(Pos2::new(left, rect.center().y - 10.0), Vec2::splat(20.0));
        let (source, market) = (alert.asset.source(), &alert.asset.instrument.symbol);
        if !kit::cached_logo(
            ui,
            logo,
            source,
            market,
            Some(&alert.asset.symbol),
            egui::Color32::WHITE,
        ) {
            kit::ticker_icon(ui, logo, market, &alert.asset.symbol, source);
        }
        left += 28.0;
    }
    let mut right = rect.right() - MARGIN;
    if hovered {
        let toggle_icon = if alert.state == AlertState::Active {
            Icon::PauseFill
        } else {
            Icon::PlayFill
        };
        let next = if alert.state == AlertState::Active {
            AlertState::Paused
        } else {
            AlertState::Active
        };
        for (n, (icon, tip)) in [
            (Icon::Trash, "Delete"),
            (Icon::Pencil, "Edit"),
            (
                toggle_icon,
                crate::ui::alert::center::toggle_title(alert.state),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let at = Rect::from_min_size(
                Pos2::new(right - 24.0 - 26.0 * n as f32, rect.center().y - 12.0),
                Vec2::splat(24.0),
            );
            let id = Id::unique(("alert-pane-act", alert.id, n));
            if kit::hover_button(ui, at, id, icon, tip, true, true).clicked() {
                actions.push(match n {
                    0 => AlertPaneAction::Delete(alert.id),
                    1 => AlertPaneAction::Edit(alert.id),
                    _ => AlertPaneAction::SetState(alert.id, next),
                });
            }
        }
        right -= 26.0 * 3.0;
    } else if columns.last_triggered
        && let Some(at) = input.last_fired.get(&alert.id)
    {
        let text = relative_time(input.now_ms, *at);
        text_line(
            ui,
            Pos2::new(right - 70.0, rect.top() + 6.0),
            70.0,
            &text,
            kit::size::CAPTION,
            theme::text_secondary(),
        );
    }
    let width = right - left - 8.0;
    let mut y = rect.top() + 5.0;
    if columns.name {
        let name = match alert.timeframe.as_deref() {
            Some(tf) => format!("{}, {tf}", alert.asset.symbol),
            None => alert.asset.symbol.clone(),
        };
        text_line(
            ui,
            Pos2::new(left, y),
            width,
            &name,
            kit::size::BODY,
            theme::text_primary(),
        );
        y += 17.0;
    }
    text_line(
        ui,
        Pos2::new(left, y),
        width,
        &condition_text(&alert.condition),
        kit::size::CAPTION,
        theme::text_secondary(),
    );
    if columns.message && !alert.note.is_empty() && y + 14.0 < rect.bottom() - 10.0 {
        text_line(
            ui,
            Pos2::new(left, y + 13.0),
            width,
            &alert.note,
            kit::size::CAPTION,
            theme::text_tertiary(),
        );
    }
    if matches!(alert.state, AlertState::Paused | AlertState::Triggered) && !hovered {
        let label = if alert.state == AlertState::Paused {
            "Paused"
        } else {
            "Triggered"
        };
        // Paused is just off; a triggered alert has news, so it takes the warning tone.
        let tone = if alert.state == AlertState::Paused {
            kit::Tone::Neutral
        } else {
            kit::Tone::Warning
        };
        kit::paint_status_badge(ui, right, rect.bottom() - 12.0, label, tone);
    }
    if response.clicked() {
        state.selected = Some(PaneRow::Price(alert.id));
        actions.push(AlertPaneAction::Open(PaneRow::Price(alert.id)));
    }
    let paused = alert.state == AlertState::Active;
    let id = alert.id;
    egui::Popup::context_menu(&response)
        .frame(kit::menu_frame())
        .show(|ui| {
            ui.set_width(160.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            if kit::menu_item(ui, Icon::Pencil, "Edit\u{2026}", true, false) {
                actions.push(AlertPaneAction::Edit(id));
                ui.close();
            }
            let (label, icon, next) = if paused {
                ("Pause", Icon::PauseFill, AlertState::Paused)
            } else {
                ("Resume", Icon::PlayFill, AlertState::Active)
            };
            if kit::menu_item(
                ui,
                icon,
                label,
                alert.state != AlertState::Unsupported,
                false,
            ) {
                actions.push(AlertPaneAction::SetState(id, next));
                ui.close();
            }
            if kit::menu_item(ui, Icon::Trash, "Delete", true, true) {
                actions.push(AlertPaneAction::Delete(id));
                ui.close();
            }
        });
}

fn script_row(
    ui: &mut egui::Ui,
    state: &mut AlertPaneState,
    script: &PineAlertSubscription,
    actions: &mut Vec<AlertPaneAction>,
) {
    let selected = state.selected == Some(PaneRow::Script(script.id));
    let (rect, response, hovered) =
        row_frame(ui, Id::unique(("alert-pane-script", script.id)), selected);
    let left = rect.left() + MARGIN + 4.0;
    let mut right = rect.right() - MARGIN;
    if hovered {
        let paused = script.state == PineAlertState::Paused;
        let at = Rect::from_min_size(
            Pos2::new(right - 24.0, rect.center().y - 12.0),
            Vec2::splat(24.0),
        );
        if kit::hover_button(
            ui,
            at,
            Id::unique(("alert-pane-script-del", script.id)),
            Icon::Trash,
            "Delete",
            true,
            true,
        )
        .clicked()
        {
            actions.push(AlertPaneAction::DeleteScript(script.id));
        }
        let at = at.translate(Vec2::new(-26.0, 0.0));
        let (icon, tip) = if paused {
            (Icon::PlayFill, "Resume")
        } else {
            (Icon::PauseFill, "Pause")
        };
        if kit::hover_button(
            ui,
            at,
            Id::unique(("alert-pane-script-tog", script.id)),
            icon,
            tip,
            true,
            true,
        )
        .clicked()
        {
            actions.push(if paused {
                AlertPaneAction::RearmScript(script.id)
            } else {
                AlertPaneAction::PauseScript(script.id)
            });
        }
        right -= 52.0;
    }
    let width = right - left - 8.0;
    let symbol = script.symbol_key.rsplit(':').next().unwrap_or_default();
    text_line(
        ui,
        Pos2::new(left, rect.top() + 5.0),
        width,
        &format!("{symbol}, {}", script.script_name),
        kit::size::BODY,
        theme::text_primary(),
    );
    text_line(
        ui,
        Pos2::new(left, rect.top() + 22.0),
        width,
        "Script alert",
        kit::size::CAPTION,
        theme::text_secondary(),
    );
    if response.clicked() {
        state.selected = Some(PaneRow::Script(script.id));
        actions.push(AlertPaneAction::Open(PaneRow::Script(script.id)));
    }
}

fn log_list(ui: &mut egui::Ui, state: &mut AlertPaneState, input: &AlertPaneInput, height: f32) {
    let ids = pane::log_rows(
        input.history,
        input.alerts,
        &input.prefs,
        &input.focus,
        &state.search,
    );
    if ids.is_empty() {
        let (rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
        kit::empty_state(ui, rect, Icon::ClockArrow, "Nothing has triggered yet.", "");
        return;
    }
    let events: HashMap<u64, &AlertTriggerEvent> =
        input.history.iter().map(|e| (e.id, e)).collect();
    // Clicks are collected into the state's selection; the caller reads `take_opened_event`.
    egui::ScrollArea::vertical()
        .id_salt("alert-pane-log")
        .max_height(height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            kit::scroll::keep_bars_visible(ui);
            for id in ids {
                let Some(event) = events.get(&id) else {
                    continue;
                };
                let (rect, response, _) = row_frame(ui, Id::unique(("alert-pane-log-row", id)), false);
                let left = rect.left() + MARGIN + 4.0;
                text_line(
                    ui,
                    Pos2::new(left, rect.top() + 5.0),
                    rect.width() - 24.0,
                    &log_text(event),
                    kit::size::BODY,
                    theme::text_primary(),
                );
                text_line(
                    ui,
                    Pos2::new(left, rect.top() + 22.0),
                    rect.width() - 24.0,
                    &relative_time(input.now_ms, event.timestamp_ms),
                    kit::size::CAPTION,
                    theme::text_secondary(),
                );
                if response.clicked() {
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(Id::unique("alert-pane-opened-event"), id));
                }
            }
        });
}

/// The log row clicked this frame, if any.
pub fn take_opened_event(ctx: &egui::Context) -> Option<u64> {
    ctx.data_mut(|d| {
        let id = Id::unique("alert-pane-opened-event");
        let value = d.get_temp::<u64>(id);
        d.remove::<u64>(id);
        value
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::alert::pine::PineAlertSubscription;
    use crate::model::alert::{AlertAsset, AlertCondition};
    use crate::ui::render_tests::{Screen, gallery_dir};
    use crate::ui::theme::AppTheme;
    use degenview_market_core::{DataSource, InstrumentId};

    fn alert(id: u64, symbol: &str, state: AlertState, tf: Option<&str>) -> PriceAlert {
        let asset = AlertAsset::new(
            InstrumentId::new(DataSource::Binance, format!("{symbol}USDT")),
            symbol,
            symbol,
        );
        let mut alert = PriceAlert::new(
            asset,
            AlertCondition::CrossesAbove {
                target: 100.0 * id as f64,
            },
            id as i64,
        );
        alert.id = id;
        alert.state = state;
        alert.timeframe = tf.map(str::to_owned);
        alert
    }

    fn fixture() -> Vec<PriceAlert> {
        vec![
            alert(1, "BTC", AlertState::Active, Some("1h")),
            alert(2, "ETH", AlertState::Active, Some("1D")),
            alert(3, "SOL", AlertState::Paused, None),
            alert(4, "BTC", AlertState::Triggered, Some("1h")),
        ]
    }

    #[test]
    fn the_more_menu_labels_include_every_row_that_sets_its_width() {
        for label in [
            "Restart all inactive",
            "Pause all",
            "Delete all inactive",
            "Open Alerts window\u{2026}",
            "Alerts settings\u{2026}",
        ] {
            assert!(MORE_LABELS.contains(&label), "{label}");
        }
        assert_eq!(sort_label(PaneSort::Newest), "Newest first");
    }

    /// The pane as pictures, in both themes. Run by hand with `DEGENVIEW_GALLERY_DIR` set.
    #[test]
    #[ignore = "writes images for a person to look at"]
    fn gallery_of_the_alerts_pane() {
        if gallery_dir().is_none() {
            return;
        }
        let alerts = fixture();
        let scripts: Vec<PineAlertSubscription> = Vec::new();
        let history: Vec<AlertTriggerEvent> = Vec::new();
        let (last_fired, muted) = (HashMap::from([(4, 1_000)]), HashSet::new());
        let cases: [(&str, &[PriceAlert], PaneTab, bool, bool); 5] = [
            ("empty", &[], PaneTab::Alerts, false, false),
            ("list", &alerts, PaneTab::Alerts, false, false),
            ("filtered", &alerts, PaneTab::Alerts, true, false),
            ("log", &alerts, PaneTab::Log, false, false),
            ("menu", &alerts, PaneTab::Alerts, false, true),
        ];
        for (theme_name, app_theme) in [("dark", AppTheme::Dark), ("light", AppTheme::Light)] {
            for (name, list, tab, filtered, menu) in cases {
                let mut state = AlertPaneState {
                    tab,
                    ..Default::default()
                };
                let mut prefs = AlertPanePrefs::default();
                prefs.columns.last_triggered = true;
                if filtered {
                    prefs.show = ShowAlerts::Inactive;
                    state.search = "zzz".into();
                }
                let mut screen = Screen::new(egui::vec2(320.0, 640.0));
                crate::ui::theme::apply(&screen.ctx, app_theme);
                let mut last = None;
                for frame in 0..5 {
                    crate::ui::theme::sync(&screen.ctx);
                    let click = (menu && frame == 2).then(|| {
                        let at = Pos2::new(320.0 - MARGIN - 14.0, MARGIN + 36.0 + 14.0);
                        [
                            egui::Event::PointerMoved(at),
                            egui::Event::PointerButton {
                                pos: at,
                                button: egui::PointerButton::Primary,
                                pressed: true,
                                modifiers: Default::default(),
                            },
                            egui::Event::PointerButton {
                                pos: at,
                                button: egui::PointerButton::Primary,
                                pressed: false,
                                modifiers: Default::default(),
                            },
                        ]
                    });
                    last = Some(screen.run(click.into_iter().flatten().collect(), |ui| {
                        egui::Frame::new().fill(theme::chrome()).show(ui, |ui| {
                            let input = AlertPaneInput {
                                alerts: list,
                                scripts: &scripts,
                                history: &history,
                                last_fired: &last_fired,
                                muted: &muted,
                                prefs,
                                focus: PaneFocus::default(),
                                now_ms: 100_000,
                            };
                            show(ui, &mut state, &input);
                        });
                    }));
                }
                screen.save(
                    &format!("alerts-pane-{name}-{theme_name}"),
                    last.expect("a frame"),
                );
            }
        }
    }
}
