//! Compact, Swift-style controls for the indicators applied to a chart.

use super::card::ChartCard;
use crate::host::pine::chart::FailedBar;
use crate::i18n::{tr, tr_n};
pub use crate::model::BuiltIn;
use crate::model::overlay::{OverlayCommand, OverlayId};
use crate::model::pine::bundled::BundledIndicator;
use crate::model::pine::script::LocalScript;
use crate::model::{EMA_PERIODS, IndicatorConfig};
use crate::pine::syntax::token::{Diagnostic, SourceRange};
use crate::ui::icons::{self, Icon};
use crate::ui::kit::loading::LoadingIndicator;
use crate::ui::kit::{self, size};
use crate::ui::theme;
use eframe::egui::{self, Color32, Galley, Rect, Sense, Ui, Vec2, pos2, vec2};
use std::sync::Arc;
use std::time::Instant;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Kind {
    BuiltIn(BuiltIn),
    Script(u64),
    /// A market compared on the chart.
    Overlay(OverlayId),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Add(BuiltIn),
    /// Apply a saved script to the chart, after the ones already there.
    AddScript(Arc<LocalScript>),
    /// Apply an indicator bundled with the app to the chart, after the ones already there.
    AddBundled(&'static BundledIndicator),
    ToggleVisible(Kind),
    /// Open the Volume indicator's settings (bar colours, moving average).
    ConfigureVolume,
    Remove(BuiltIn),
    /// Take a script off the chart (undoable; the saved script stays).
    RemoveScript(u64),
    EmaPeriod(usize),
    /// Open (or put away) a script's settings popover, pointing at the chip `Rect`.
    ConfigureScript(u64, Rect),
    /// Ask for every point of a script again, by clicks on the chart.
    ResetPoints(u64),
    /// Set a script's inputs (the whole set) after one of its handles was dragged on the chart.
    SetScriptInputs(
        u64,
        std::collections::HashMap<String, crate::pine::compiler::program::InputValue>,
    ),
    /// Select an indicator: a script then shows its points on the chart.
    Select(Kind),
    OpenIndicatorSettings,
    /// Open the Pine logs pane on a script.
    OpenPineLogs(u64),
    /// Open (or put away) a compared market's settings popover, pointing at its row `Rect` on
    /// the chart's overlay card.
    ConfigureOverlay(OverlayId, Rect),
    /// Change a compared market.
    Overlay(OverlayCommand),
}

struct Item {
    kind: Kind,
    title: String,
    visible: bool,
    /// Why the last run failed, as the warning mark's tooltip says it.
    error: Option<String>,
    /// The script is still running and has been for a while, or waits for its inputs.
    busy: bool,
    /// The script waits for its inputs and is not on the chart yet: it can only be taken off.
    pending: bool,
}

/// What a chip says about its script beside the name.
#[derive(Clone, Copy, PartialEq)]
enum Mark {
    /// The last run failed.
    Warning,
    /// A slow run is in progress.
    Busy,
}

impl Mark {
    /// The side of the square the mark is drawn in.
    fn size(self) -> f32 {
        match self {
            Self::Warning => 9.0,
            Self::Busy => 10.0,
        }
    }

    fn paint(self, ui: &Ui, center: egui::Pos2) {
        let rect = Rect::from_center_size(center, Vec2::splat(self.size()));
        match self {
            Self::Warning => icons::paint(ui.painter(), rect, Icon::TriangleFill, kit::ORANGE),
            Self::Busy => LoadingIndicator::new().size(self.size()).paint_at(ui, rect),
        }
    }
}

/// The strip's items, left to right: the chart's scripts newest first, then the built-in
/// indicators in their fixed order. A script added now lands at the left and pushes the oldest
/// chips into the "+N" pill at the right. Built-ins are on/off flags with no record of when they
/// were applied, so they stay behind the scripts rather than jumping to the left when added.
fn items(config: &IndicatorConfig, card: &ChartCard) -> Vec<Item> {
    let now = Instant::now();
    // The newest first, and a script still being added is newer than any on the chart.
    let waiting = card.pending_scripts().iter().rev().map(|pending| Item {
        kind: Kind::Script(pending.id),
        title: pending.name.clone(),
        visible: true,
        error: None,
        busy: true,
        pending: true,
    });
    let scripts = card.pine_instances().iter().rev().map(|instance| Item {
        kind: Kind::Script(instance.id),
        title: instance.name.clone(),
        visible: instance.visible,
        error: card.pine_status(instance.id).and_then(|status| {
            let mut tip = error_tip(status.error?);
            if let Some(failed) = status.failed_bar {
                let offset = |ms| card.utc_offset_secs(ms, failed.intraday);
                tip.push_str(&failed_bar_tip(&failed, offset));
            }
            Some(tip)
        }),
        busy: card.pine_busy(instance.id, now),
        pending: false,
    });
    let built_ins = BuiltIn::ALL
        .into_iter()
        .filter(|kind| kind.applied(config))
        .map(|kind| Item {
            kind: Kind::BuiltIn(kind),
            title: kind.chip_title(config),
            visible: !kind.hidden(config),
            error: None,
            busy: false,
            pending: false,
        });
    waiting.chain(scripts).chain(built_ins).collect()
}

/// What the warning mark says when the pointer is on it: where the script failed and why. A
/// failure with no message still says so, so the mark never has an empty tooltip.
fn error_tip(error: &Diagnostic) -> String {
    let message = error.message.trim();
    let message = if message.is_empty() {
        tr!("Script stopped with an error").to_owned()
    } else {
        message.to_owned()
    };
    // A failure with no place in the source (a timeout, a missing resource) has the zero range.
    let start = error.range.start;
    let mut tip = if start.line == 0 || error.range == SourceRange::ZERO {
        message
    } else {
        tr!(
            "Line {line}: {message}",
            line = start.line,
            message = message
        )
    };
    if !error.code.trim().is_empty() {
        tip.push_str(&format!(" ({})", error.code.trim()));
    }
    tip
}

/// The lines under a failure while running: the bar it stopped on, and how to get Pine Studio
/// to run over the same bars when the chart hands the script more than Studio loads by default.
/// `offset` gives the chart's seconds east of UTC at a time.
fn failed_bar_tip(failed: &FailedBar, offset: impl Fn(i64) -> i64) -> String {
    use crate::pine_studio::properties::{DEFAULT_BARS, MAX_BARS};
    use crate::ui::kit::time_text::{date_text, date_time_text};
    let when = |ms: i64| {
        if failed.intraday {
            date_time_text(ms, offset(ms))
        } else {
            date_text(ms + offset(ms) * 1_000)
        }
    };
    let bar = failed.index + 1;
    let total = failed.total;
    let mut tip = String::from("\n");
    tip.push_str(&match failed.open_time_ms {
        Some(ms) => tr!(
            "Stopped on bar {bar} of {total} ({time}).",
            bar = bar,
            total = total,
            time = when(ms)
        ),
        None => tr!("Stopped on bar {bar} of {total}.", bar = bar, total = total),
    });
    if total > DEFAULT_BARS {
        tip.push('\n');
        match failed.first_open_time_ms.filter(|_| total > MAX_BARS) {
            Some(first) => tip.push_str(&tr!(
                "Pine Studio runs on at most {max} bars. Set its From date to {date} to run on the same bars as this chart.",
                max = MAX_BARS,
                date = when(first)
            )),
            None => tip.push_str(&tr!(
                "Pine Studio runs on the last {count} bars unless told otherwise. Set its Bars property to {total} to run on the same bars as this chart.",
                count = DEFAULT_BARS,
                total = total
            )),
        }
    }
    tip
}

/// Which script's settings popover is up, as (chart id, instance id), so its chip keeps its
/// controls showing meanwhile. Instance ids are per chart, so the chart has to be part of it.
fn open_script_popover_id() -> egui::Id {
    egui::Id::new("open-script-popover")
}

pub fn set_open_script_popover(ctx: &egui::Context, script: Option<(u64, u64)>) {
    ctx.data_mut(|data| data.insert_temp(open_script_popover_id(), script));
}

pub(in crate::ui) fn open_script_popover(ctx: &egui::Context) -> Option<(u64, u64)> {
    ctx.data(|data| data.get_temp::<Option<(u64, u64)>>(open_script_popover_id()))
        .flatten()
}

// MARK: Legend

/// A legend row: its height, the size of the name in it and the most of the row a name takes.
const ROW_HEIGHT: f32 = 20.0;
const NAME_SIZE: f32 = 12.0;
const NAME_MAX_WIDTH: f32 = 240.0;
/// The room either side of a row's content.
const ROW_PADDING: f32 = 6.0;
/// How far a row's name starts from the legend's left edge, so others can line up with it.
pub const TEXT_INSET: f32 = ROW_PADDING;
/// The gap between rows.
const ROW_GAP: f32 = 2.0;
/// A hover control is a 16pt square with a 10pt glyph, 1pt apart.
const CONTROL_SIZE: f32 = 16.0;
const CONTROL_GLYPH: f32 = 10.0;
/// The fold button under the rows.
const TOGGLE_SIZE: Vec2 = Vec2::new(22.0, 16.0);
const SPACING: f32 = 4.0;

impl BuiltIn {
    pub(in crate::ui) fn icon(self) -> Icon {
        match self {
            Self::Volume => Icon::BarChart,
            Self::Rsi => Icon::Waveform,
            Self::Ema => Icon::ChartUptrend,
            Self::Bollinger => Icon::Bands,
            Self::TrendFlips => Icon::Cycle,
        }
    }
}

impl Item {
    /// An item with a title and nothing else to say.
    #[cfg(test)]
    fn bare(kind: Kind, title: &str, visible: bool) -> Self {
        Self {
            kind,
            title: title.to_owned(),
            visible,
            error: None,
            busy: false,
            pending: false,
        }
    }

    /// The mark beside the name: a failure outranks a run in progress.
    fn mark(&self) -> Option<Mark> {
        if self.error.is_some() {
            Some(Mark::Warning)
        } else if self.busy {
            Some(Mark::Busy)
        } else {
            None
        }
    }

    /// The room the mark takes after the name, gap included.
    fn mark_room(&self) -> f32 {
        self.mark().map_or(0.0, |mark| SPACING + mark.size())
    }

    fn has_settings(&self) -> bool {
        !self.pending
            && matches!(
                self.kind,
                Kind::Script(_) | Kind::BuiltIn(BuiltIn::Ema | BuiltIn::Volume)
            )
    }

    fn title_galley(&self, ui: &Ui, visible_color: Color32) -> Arc<Galley> {
        kit::galley(
            ui,
            &self.title,
            NAME_SIZE,
            kit::MEDIUM,
            visible_color,
            NAME_MAX_WIDTH,
        )
    }
}

/// `Color.primary.opacity(0.7)` for a showing indicator, secondary for a hidden one.
fn name_color(visible: bool) -> Color32 {
    if visible {
        kit::primary(0.7)
    } else {
        theme::text_secondary()
    }
}

fn folded_id(chart_id: u64) -> egui::Id {
    egui::Id::new(("indicator-legend-folded", chart_id))
}

/// Whether the chart's legend is folded to its button. View state, not saved.
fn is_folded(ctx: &egui::Context, chart_id: u64) -> bool {
    ctx.data(|data| data.get_temp::<bool>(folded_id(chart_id)))
        .unwrap_or(false)
}

/// How the legend's rows fit the height they have.
#[derive(Debug, PartialEq)]
struct Fit {
    /// Rows drawn, from the top of the list.
    rows: usize,
    /// Indicators left out, named by a "+N more" line.
    more: usize,
    height: f32,
}

/// The legend's rows for `count` indicators in `room` points, and the height they take with the
/// fold button under them. A legend that is folded, or has nothing in it, takes only the button
/// (or nothing).
fn fit(count: usize, folded: bool, room: f32) -> Fit {
    if count == 0 {
        return Fit {
            rows: 0,
            more: 0,
            height: 0.0,
        };
    }
    let toggle = ROW_GAP + TOGGLE_SIZE.y;
    if folded {
        return Fit {
            rows: 0,
            more: 0,
            height: toggle,
        };
    }
    let stride = ROW_HEIGHT + ROW_GAP;
    let lines = ((room - toggle) / stride).floor().max(1.0) as usize;
    let rows = if count > lines {
        lines.saturating_sub(1).max(1)
    } else {
        count
    };
    let more = count - rows;
    let drawn = rows + usize::from(more > 0);
    Fit {
        rows,
        more,
        height: drawn as f32 * stride - ROW_GAP + toggle,
    }
}

/// The height the legend takes under the header, in `room` points: what the body leaves free
/// for the cards it draws under the legend.
pub fn height(
    ctx: &egui::Context,
    card: &ChartCard,
    config: &IndicatorConfig,
    chart_id: u64,
    room: f32,
) -> f32 {
    fit(items(config, card).len(), is_folded(ctx, chart_id), room).height
}

/// The legend, as TradingView draws it under the market's name: one row per indicator, the
/// chart's scripts newest first, then the built-ins. A row is its name (dim while hidden) and a
/// mark for a failed or slow script; under the pointer it gets a frame and its controls (show or
/// hide, settings, remove, more). A button under the rows folds them. `room` is the height it may
/// take. Returns a deferred edit so the workspace can change the chart after drawing it.
pub fn show(
    ui: &mut Ui,
    card: &ChartCard,
    config: &IndicatorConfig,
    chart_id: u64,
    room: f32,
) -> Option<Action> {
    let items = items(config, card);
    if items.is_empty() {
        return None;
    }
    let ctx = ui.ctx().clone();
    let folded = is_folded(&ctx, chart_id);
    let fit = fit(items.len(), folded, room);
    let mut action = None;
    ui.spacing_mut().item_spacing = vec2(0.0, ROW_GAP);
    for item in items.iter().take(fit.rows) {
        row(ui, item, card, config, chart_id, &mut action);
    }
    if fit.more > 0 {
        let text = kit::galley(
            ui,
            &tr!("+{count} more", count = fit.more),
            NAME_SIZE - 1.0,
            kit::MEDIUM,
            theme::text_secondary(),
            NAME_MAX_WIDTH,
        );
        let (rect, _) = ui.allocate_exact_size(
            vec2(2.0 * ROW_PADDING + text.size().x, ROW_HEIGHT),
            Sense::hover(),
        );
        ui.painter().galley(
            pos2(
                rect.left() + ROW_PADDING,
                rect.center().y - text.size().y / 2.0,
            ),
            text,
            theme::text_secondary(),
        );
    }
    let (rect, response) = ui.allocate_exact_size(TOGGLE_SIZE, Sense::click());
    let tip = if folded {
        tr_n!(
            items.len(),
            "Show {count} indicator",
            "Show {count} indicators"
        )
    } else {
        tr!("Hide indicators").to_string()
    };
    let response = crate::ui::accessibility::label(response, &tip)
        .on_hover_text(&tip)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let strength = if response.hovered() { 0.10 } else { 0.0 };
    ui.painter().rect(
        rect,
        4.0,
        kit::primary(strength),
        egui::Stroke::new(1.0, theme::border()),
        egui::StrokeKind::Inside,
    );
    icons::paint(
        ui.painter(),
        Rect::from_center_size(rect.center(), Vec2::splat(9.0)),
        if folded {
            Icon::ChevronDown
        } else {
            Icon::ChevronUp
        },
        kit::primary(0.75),
    );
    if response.clicked() {
        ctx.data_mut(|data| data.insert_temp(folded_id(chart_id), !folded));
    }
    action
}

struct Look {
    icon: Icon,
    glyph: f32,
    tint: Color32,
    danger: bool,
}

/// A small round icon button: `glyph` points of `icon` in `tint`, with a wash behind it under the
/// pointer (red for a `danger` button). `slot` is the hit area.
fn icon_button(ui: &mut Ui, slot: Rect, id: egui::Id, look: Look, label: &str) -> egui::Response {
    let Look {
        icon,
        glyph,
        tint,
        danger,
    } = look;
    let response = ui
        .interact(slot, id, Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let response = crate::ui::accessibility::label(response, label).on_hover_text(label);
    let hovered = response.hovered();
    if hovered {
        let wash = if danger {
            kit::RED.gamma_multiply(0.18)
        } else {
            kit::primary(0.12)
        };
        ui.painter()
            .circle_filled(slot.center(), slot.width().min(slot.height()) / 2.0, wash);
    }
    let ink = match (danger, hovered) {
        (true, true) => kit::RED,
        (_, true) => kit::primary(0.95),
        _ => tint,
    };
    icons::paint(
        ui.painter(),
        Rect::from_center_size(slot.center(), Vec2::splat(glyph)),
        icon,
        ink,
    );
    response
}

/// What removes `item` from the chart.
fn remove_action(item: &Item) -> Action {
    match item.kind {
        Kind::BuiltIn(kind) => Action::Remove(kind),
        Kind::Script(id) => Action::RemoveScript(id),
        Kind::Overlay(id) => Action::Overlay(OverlayCommand::Remove(id)),
    }
}

/// One legend row. Its width follows its content, and grows by the controls while the pointer is
/// on it (or one of its menus or its script's settings are up); whether it was under the pointer
/// is read from the last frame, so the width cannot flip-flop.
fn row(
    ui: &mut Ui,
    item: &Item,
    card: &ChartCard,
    config: &IndicatorConfig,
    chart_id: u64,
    action: &mut Option<Action>,
) {
    let id = ui.id().with(("indicator-row", item.kind));
    let ctx = ui.ctx().clone();
    let hovered = ctx.data(|data| data.get_temp::<bool>(id).unwrap_or(false));
    let popup_open = egui::Popup::is_id_open(&ctx, id.with("period"))
        || egui::Popup::is_id_open(&ctx, id.with("more"))
        || matches!(item.kind, Kind::Script(script) if open_script_popover(&ctx) == Some((chart_id, script)));
    let selected = card.selected_indicator() == Some(item.kind);
    // A script still waiting for its inputs has only the way to take it off.
    let controls = hovered || popup_open;
    let opacity = if item.visible { 1.0 } else { 0.55 };

    let name = item.title_galley(ui, name_color(item.visible));
    let buttons = control_buttons(item);
    // The eye and the settings, then remove and more.
    let count = if item.pending { 1 } else { buttons.len() + 2 };
    let controls_width = if controls {
        SPACING + count as f32 * CONTROL_SIZE + (count - 1) as f32
    } else {
        0.0
    };
    let (rect, body) = ui.allocate_exact_size(
        vec2(
            2.0 * ROW_PADDING + name.size().x + item.mark_room() + controls_width,
            ROW_HEIGHT,
        ),
        Sense::click(),
    );
    if selected {
        ui.painter().rect(
            rect,
            4.0,
            kit::primary(0.18),
            egui::Stroke::new(1.0, kit::primary(0.55)),
            egui::StrokeKind::Inside,
        );
    } else if controls {
        ui.painter().rect(
            rect,
            4.0,
            theme::chrome().gamma_multiply(0.94),
            egui::Stroke::new(1.0, theme::border()),
            egui::StrokeKind::Inside,
        );
    }

    // The name: opens the settings when there are any, otherwise it just shows or hides.
    let name_rect = Rect::from_min_size(
        pos2(rect.left() + ROW_PADDING, rect.top()),
        vec2(name.size().x, ROW_HEIGHT),
    );
    let name_response = ui
        .interact(name_rect, id.with("name"), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let name_response = crate::ui::accessibility::label(
        name_response,
        if item.has_settings() {
            tr!("Settings {title}", title = item.title)
        } else {
            chip_description(item)
        },
    );
    let name_response = match (item.has_settings(), &item.error) {
        (true, Some(error)) => name_response.on_hover_text(format!(
            "{}\n\n{}",
            tr!("Edit {title}", title = item.title),
            error
        )),
        (true, None) => name_response.on_hover_text(tr!("Edit {title}", title = item.title)),
        (false, Some(error)) => name_response.on_hover_text(error),
        (false, None) => name_response,
    };
    // The row answers a right click as one, though the name lies over it.
    let clicks = body.clone().union(name_response.clone());
    let mut x = name_rect.right();
    ui.painter().galley(
        pos2(name_rect.left(), rect.center().y - name.size().y / 2.0),
        name,
        name_color(item.visible),
    );
    if body.clicked() && !item.pending {
        *action = Some(Action::Select(item.kind));
    }
    if name_response.clicked() && !item.pending {
        match item.kind {
            Kind::BuiltIn(BuiltIn::Ema) => {}
            Kind::BuiltIn(BuiltIn::Volume) => *action = Some(Action::ConfigureVolume),
            Kind::Script(script) => *action = Some(Action::ConfigureScript(script, rect)),
            Kind::BuiltIn(_) => *action = Some(Action::ToggleVisible(item.kind)),
            // A compared market has no row here: it is on the overlay card.
            Kind::Overlay(_) => {}
        }
    }
    if item.kind == Kind::BuiltIn(BuiltIn::Ema) {
        egui::Popup::menu(&name_response)
            .id(id.with("period"))
            .frame(kit::menu_frame())
            .gap(6.0)
            .show(|ui| ema_menu(ui, config, action));
    }
    if let Some(mark) = item.mark() {
        x += SPACING;
        mark.paint(ui, pos2(x + mark.size() / 2.0, rect.center().y));
        // The warning says why the script failed; the whole row height answers the pointer, as
        // the mark itself is too small to find.
        if let (Mark::Warning, Some(error)) = (mark, &item.error) {
            let hit = Rect::from_min_size(
                pos2(x - SPACING / 2.0, rect.top()),
                vec2(mark.size() + SPACING, ROW_HEIGHT),
            );
            let response = ui.interact(hit, id.with("error"), Sense::hover());
            crate::ui::accessibility::label_as(response, egui::WidgetType::Label, error.clone())
                .on_hover_text(error);
        }
        x += mark.size();
    }
    if controls {
        x += SPACING;
        let slot = |index: usize| {
            Rect::from_min_size(
                pos2(
                    x + index as f32 * (CONTROL_SIZE + 1.0),
                    rect.center().y - CONTROL_SIZE / 2.0,
                ),
                Vec2::splat(CONTROL_SIZE),
            )
        };
        let look = |icon: Icon, danger: bool| Look {
            icon,
            glyph: CONTROL_GLYPH,
            tint: kit::primary(0.85 * opacity),
            danger,
        };
        for (index, button) in buttons.iter().enumerate() {
            let label = (button.describe)(&item.title);
            let response = icon_button(
                ui,
                slot(index),
                id.with(("control", index)),
                look(button.icon, false),
                &label,
            );
            if response.clicked() {
                *action = Some(match button.action.clone() {
                    // The popover points at the whole row, not the little button.
                    Action::ConfigureScript(id, _) => Action::ConfigureScript(id, rect),
                    other => other,
                });
            }
        }
        let label = tr!("Remove {title}", title = item.title);
        if icon_button(
            ui,
            slot(buttons.len()),
            id.with("remove"),
            look(Icon::Trash, true),
            &label,
        )
        .clicked()
        {
            *action = Some(remove_action(item));
        }
        if !item.pending {
            let label = tr!("More for {title}", title = item.title);
            let more = icon_button(
                ui,
                slot(buttons.len() + 1),
                id.with("more-button"),
                look(Icon::Ellipsis, false),
                &label,
            );
            egui::Popup::menu(&more)
                .id(id.with("more"))
                .frame(kit::menu_frame())
                .gap(6.0)
                .show(|ui| item_menu(ui, item, rect, card, config, action));
        }
    }

    let under_pointer = ctx
        .pointer_hover_pos()
        .is_some_and(|pos| rect.contains(pos));
    ctx.data_mut(|data| data.insert_temp(id, under_pointer));
    item_context_menu(ui, &clicks, item, rect, card, config, action);
}

struct Control {
    icon: Icon,
    /// What the control does to the indicator titled so, for its tooltip and screen readers.
    describe: fn(&str) -> String,
    action: Action,
}

/// What a chip says to a screen reader: whether its indicator is shown.
fn chip_description(item: &Item) -> String {
    if item.visible {
        tr!("{title}, shown", title = item.title)
    } else {
        tr!("{title}, hidden", title = item.title)
    }
}

/// The eye and, where the indicator has settings, the settings control. Removing is the x.
fn control_buttons(item: &Item) -> Vec<Control> {
    if item.pending {
        return Vec::new();
    }
    let mut buttons = vec![Control {
        icon: if item.visible {
            Icon::Eye
        } else {
            Icon::EyeSlash
        },
        describe: if item.visible {
            |title| tr!("Hide {title}", title = title)
        } else {
            |title| tr!("Show {title}", title = title)
        },
        action: Action::ToggleVisible(item.kind),
    }];
    match item.kind {
        Kind::BuiltIn(BuiltIn::Ema) => buttons.push(Control {
            icon: Icon::Sliders,
            describe: |title| tr!("Settings {title}", title = title),
            action: Action::OpenIndicatorSettings,
        }),
        Kind::Script(id) => buttons.push(Control {
            icon: Icon::Sliders,
            describe: |title| tr!("Settings {title}", title = title),
            action: Action::ConfigureScript(id, Rect::NOTHING),
        }),
        Kind::BuiltIn(BuiltIn::Volume) => buttons.push(Control {
            icon: Icon::Sliders,
            describe: |title| tr!("Settings {title}", title = title),
            action: Action::ConfigureVolume,
        }),
        Kind::BuiltIn(_) | Kind::Overlay(_) => {}
    }
    buttons
}

/// A small section label in a menu.
pub(crate) fn menu_heading(ui: &mut Ui, title: &str) {
    ui.horizontal(|ui| {
        ui.add_space(10.0);
        ui.label(kit::text(
            title,
            size::CAPTION + 0.5,
            kit::SEMIBOLD,
            theme::text_tertiary(),
        ));
    });
    ui.add_space(2.0);
}

fn ema_menu(ui: &mut Ui, config: &IndicatorConfig, action: &mut Option<Action>) {
    ui.spacing_mut().item_spacing.y = 0.0;
    menu_heading(ui, tr!("EMA period"));
    for period in EMA_PERIODS {
        if kit::menu_item_marked(
            ui,
            Icon::Check,
            &period.to_string(),
            config.ema_period == period,
        ) {
            *action = Some(Action::EmaPeriod(period));
            ui.close();
        }
    }
}

/// The right-click menu of a chip or list row.
fn item_context_menu(
    _ui: &Ui,
    body: &egui::Response,
    item: &Item,
    chip: Rect,
    card: &ChartCard,
    config: &IndicatorConfig,
    action: &mut Option<Action>,
) {
    body.context_menu(|ui| item_menu(ui, item, chip, card, config, action));
}

fn item_menu(
    ui: &mut Ui,
    item: &Item,
    chip: Rect,
    card: &ChartCard,
    config: &IndicatorConfig,
    action: &mut Option<Action>,
) {
    ui.spacing_mut().item_spacing.y = 0.0;
    if item.pending {
        kit::menu_fit_rows(ui, &[(tr!("Remove"), None)]);
        if kit::menu_item(ui, Icon::Trash, tr!("Remove"), true, true) {
            *action = Some(remove_action(item));
            ui.close();
        }
        return;
    }
    let resettable = matches!(item.kind, Kind::Script(id) if card.has_point_inputs(id));
    let (icon, label) = if item.visible {
        (Icon::EyeSlash, tr!("Hide"))
    } else {
        (Icon::Eye, tr!("Show"))
    };
    let mut rows = vec![(label, None)];
    if matches!(item.kind, Kind::Script(_)) {
        rows.push((tr!("Settings…"), None));
        rows.extend(resettable.then(|| (tr!("Reset points…"), None)));
        rows.push((tr!("Pine logs"), None));
    }
    rows.push((tr!("Remove"), None));
    let periods = EMA_PERIODS.map(|period| period.to_string());
    if item.kind == Kind::BuiltIn(BuiltIn::Ema) {
        // Not the heading: it is smaller and starts further left than any row.
        rows.extend(periods.iter().map(|period| (period.as_str(), None)));
    }
    kit::menu_fit_rows(ui, &rows);
    if kit::menu_item(ui, icon, label, true, false) {
        *action = Some(Action::ToggleVisible(item.kind));
        ui.close();
    }
    match item.kind {
        Kind::BuiltIn(BuiltIn::Ema) => {
            kit::menu_separator(ui);
            ema_menu(ui, config, action);
        }
        Kind::Script(id) => {
            if kit::menu_item(ui, Icon::Sliders, tr!("Settings…"), true, false) {
                *action = Some(Action::ConfigureScript(id, chip));
                ui.close();
            }
            if resettable && kit::menu_item(ui, Icon::Target, tr!("Reset points…"), true, false) {
                *action = Some(Action::ResetPoints(id));
                ui.close();
            }
            if kit::menu_item(ui, Icon::DocText, tr!("Pine logs"), true, false) {
                *action = Some(Action::OpenPineLogs(id));
                ui.close();
            }
        }
        Kind::BuiltIn(_) | Kind::Overlay(_) => {}
    }
    kit::menu_separator(ui);
    if kit::menu_item(ui, Icon::Trash, tr!("Remove"), true, true) {
        *action = Some(remove_action(item));
        ui.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use degenview_market_core::DataSource;

    #[test]
    fn built_in_visibility_keeps_the_applied_chip() {
        let mut config = IndicatorConfig {
            show_ema: true,
            ..IndicatorConfig::default()
        };
        BuiltIn::Ema.toggle_visible(&mut config);
        assert!(BuiltIn::Ema.applied(&config));
        assert!(!config.drawn().show_ema);
        BuiltIn::Ema.toggle_visible(&mut config);
        assert!(config.drawn().show_ema);
    }

    #[test]
    fn strip_contains_hidden_built_ins_and_applied_scripts() {
        let config = IndicatorConfig {
            show_ema: true,
            hide_ema: true,
            ..IndicatorConfig::default()
        };
        let mut card = ChartCard::default();
        let script_id = card.add_pine_instance(None, "My script", "plot(close)");
        let items = items(&config, &card);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].kind, Kind::Script(script_id));
        assert_eq!(items[1].title, "EMA 20");
        assert!(!items[1].visible);
    }

    #[test]
    fn the_newest_script_is_leftmost_and_the_oldest_folds_first() {
        let config = IndicatorConfig {
            show_ema: true,
            ..IndicatorConfig::default()
        };
        let mut card = ChartCard::default();
        let scripts: Vec<u64> = (1..=4)
            .map(|n| card.add_pine_instance(None, &format!("Script {n}"), "plot(close)"))
            .collect();
        let kinds: Vec<_> = items(&config, &card).iter().map(|item| item.kind).collect();
        assert_eq!(
            kinds,
            vec![
                Kind::Script(scripts[3]),
                Kind::Script(scripts[2]),
                Kind::Script(scripts[1]),
                Kind::Script(scripts[0]),
                Kind::BuiltIn(BuiltIn::Ema),
            ]
        );
    }

    #[test]
    fn older_indicator_configs_default_to_visible() {
        let json = r#"{"show_volume":false,"show_rsi":false,"show_ema":true,"ema_period":50,"show_bollinger":false,"show_trend_flips":false}"#;
        let config: IndicatorConfig = serde_json::from_str(json).unwrap();
        assert!(config.drawn().show_ema);
        assert!(!config.hide_ema);
    }

    #[test]
    fn the_legend_fits_its_rows_to_its_room_and_folds_to_its_button() {
        let stride = ROW_HEIGHT + ROW_GAP;
        let toggle = ROW_GAP + TOGGLE_SIZE.y;
        assert_eq!(
            fit(0, false, 500.0).height,
            0.0,
            "nothing to list, no button"
        );
        assert_eq!(
            fit(3, false, 500.0),
            Fit {
                rows: 3,
                more: 0,
                height: 3.0 * stride - ROW_GAP + toggle
            }
        );
        // Room for three lines: two rows and a "+N more" line.
        let tight = fit(6, false, 3.0 * stride + toggle);
        assert_eq!((tight.rows, tight.more), (2, 4));
        assert!(tight.height <= 3.0 * stride + toggle);
        // Never less than one row, however short the chart.
        assert_eq!(fit(4, false, 0.0).rows, 1);
        assert_eq!(
            fit(4, true, 500.0).height,
            toggle,
            "folded: only the button"
        );
    }

    fn legend_frame(
        screen: &mut crate::ui::render_tests::Screen,
        card: &ChartCard,
        config: &IndicatorConfig,
        events: Vec<egui::Event>,
        picked: &mut Option<Action>,
    ) -> egui::FullOutput {
        screen.run(events, |ui| {
            ui.add_space(24.0);
            ui.horizontal(|ui| {
                ui.add_space(20.0);
                ui.vertical(|ui| {
                    if let Some(action) = show(ui, card, config, 1, 400.0) {
                        *picked = Some(action);
                    }
                });
            });
        })
    }

    #[test]
    fn the_legend_has_a_row_per_indicator_and_a_hovered_row_shows_its_controls() {
        use crate::ui::render_tests::Screen;
        let config = IndicatorConfig {
            show_ema: true,
            show_bollinger: true,
            ..IndicatorConfig::default()
        };
        let mut card = ChartCard::default();
        let script = card.add_pine_instance(Some("a".into()), "Squeeze Momentum", "plot(close)");
        let mut screen = Screen::new(egui::vec2(560.0, 420.0));
        let mut picked = None;
        let mut last = legend_frame(&mut screen, &card, &config, Vec::new(), &mut picked);
        let rows: Vec<egui::Pos2> = ["Squeeze Momentum", "EMA 20", "BB"]
            .iter()
            .map(|name| text_pos(&last, name).unwrap_or_else(|| panic!("a row for {name}")))
            .collect();
        assert!(
            rows.windows(2).all(|pair| pair[1].y > pair[0].y),
            "one indicator a row, newest script first: {rows:?}"
        );
        assert!(
            rows.windows(2)
                .all(|pair| (pair[1].x - pair[0].x).abs() < 40.0),
            "the rows line up on the left"
        );
        // Hover the script's row: its controls come, and the trash removes it.
        let name = rows[0];
        legend_frame(
            &mut screen,
            &card,
            &config,
            vec![egui::Event::PointerMoved(name)],
            &mut picked,
        );
        for _ in 0..2 {
            last = legend_frame(&mut screen, &card, &config, Vec::new(), &mut picked);
        }
        let trash = last
            .shapes
            .iter()
            .filter(|clipped| clipped.clip_rect.contains(name))
            .count();
        assert!(trash > 0);
        let row_right = name.x + 200.0;
        // The controls sit after the name, in the row's height: find the remove button by
        // pressing along the row until a click reports it.
        let mut x = name.x;
        while x < row_right && picked.is_none() {
            x += 4.0;
            let at = egui::pos2(x, name.y);
            let click = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            legend_frame(
                &mut screen,
                &card,
                &config,
                vec![egui::Event::PointerMoved(at)],
                &mut picked,
            );
            legend_frame(&mut screen, &card, &config, vec![click(true)], &mut picked);
            legend_frame(&mut screen, &card, &config, vec![click(false)], &mut picked);
            if matches!(
                picked,
                Some(Action::ConfigureScript(..))
                    | Some(Action::ToggleVisible(_))
                    | Some(Action::Select(_))
            ) {
                picked = None;
            }
        }
        assert_eq!(picked, Some(Action::RemoveScript(script)));
    }

    #[test]
    fn the_fold_button_hides_the_rows_and_brings_them_back() {
        use crate::ui::render_tests::Screen;
        let config = IndicatorConfig {
            show_ema: true,
            ..IndicatorConfig::default()
        };
        let card = ChartCard::default();
        let mut screen = Screen::new(egui::vec2(400.0, 300.0));
        let mut picked = None;
        let mut last = legend_frame(&mut screen, &card, &config, Vec::new(), &mut picked);
        let row = text_pos(&last, "EMA 20").expect("the row");
        // The button is under the row, at the legend's left.
        let button = egui::pos2(
            20.0 + TOGGLE_SIZE.x / 2.0,
            row.y + ROW_HEIGHT / 2.0 + ROW_GAP + TOGGLE_SIZE.y / 2.0 + 1.0,
        );
        let click = |pressed| egui::Event::PointerButton {
            pos: button,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        legend_frame(
            &mut screen,
            &card,
            &config,
            vec![egui::Event::PointerMoved(button)],
            &mut picked,
        );
        legend_frame(&mut screen, &card, &config, vec![click(true)], &mut picked);
        legend_frame(&mut screen, &card, &config, vec![click(false)], &mut picked);
        last = legend_frame(&mut screen, &card, &config, Vec::new(), &mut picked);
        assert!(text_pos(&last, "EMA 20").is_none(), "folded");
        assert!(is_folded(&screen.ctx, 1));
        assert_eq!(picked, None, "folding changes nothing on the chart");
    }

    #[test]
    fn removing_takes_a_built_in_or_a_script_off_the_chart() {
        let item = |kind| Item::bare(kind, "x", true);
        assert_eq!(
            remove_action(&item(Kind::BuiltIn(BuiltIn::Rsi))),
            Action::Remove(BuiltIn::Rsi)
        );
        assert_eq!(
            remove_action(&item(Kind::Script(7))),
            Action::RemoveScript(7)
        );
    }

    #[test]
    fn a_failure_outranks_a_run_in_progress_and_each_takes_room() {
        let mut item = Item::bare(Kind::Script(1), "Script", true);
        assert_eq!(item.mark_room(), 0.0);
        item.busy = true;
        assert!(item.mark() == Some(Mark::Busy));
        assert_eq!(item.mark_room(), SPACING + 10.0);
        item.error = Some("Line 3: boom".to_owned());
        assert!(item.mark() == Some(Mark::Warning));
        assert_eq!(item.mark_room(), SPACING + 9.0);
    }

    #[test]
    fn the_warning_tip_says_where_and_why_and_is_never_empty() {
        use crate::pine::syntax::token::DiagnosticCategory;
        let mut error = Diagnostic::error(
            "PINE-RT-001",
            DiagnosticCategory::Runtime,
            "Index 5 is out of bounds",
            SourceRange::ZERO,
        );
        assert_eq!(error_tip(&error), "Index 5 is out of bounds (PINE-RT-001)");
        error.range.start.line = 12;
        assert_eq!(
            error_tip(&error),
            "Line 12: Index 5 is out of bounds (PINE-RT-001)"
        );
        error.message = "  ".into();
        error.code = String::new();
        assert_eq!(error_tip(&error), "Line 12: Script stopped with an error");
    }

    #[test]
    fn a_failure_far_back_names_its_bar_and_how_pine_studio_reaches_it() {
        let failed = |index, total| FailedBar {
            index,
            total,
            open_time_ms: Some(1_700_000_000_000),
            first_open_time_ms: Some(1_600_000_000_000),
            intraday: false,
        };
        let utc = |_| 0;
        // Within what Pine Studio loads: only where it stopped.
        assert_eq!(
            failed_bar_tip(&failed(9, 300), utc),
            "\nStopped on bar 10 of 300 (Nov 14, 2023)."
        );
        let tip = failed_bar_tip(&failed(99, 3_000), utc);
        assert!(tip.contains("Stopped on bar 100 of 3000"), "{tip}");
        assert!(tip.contains("Set its Bars property to 3000"), "{tip}");
        let tip = failed_bar_tip(&failed(99, 30_000), utc);
        assert!(tip.contains("Set its From date to Sep 13, 2020"), "{tip}");
        let tip = failed_bar_tip(
            &FailedBar {
                open_time_ms: None,
                ..failed(4, 10)
            },
            utc,
        );
        assert_eq!(tip, "\nStopped on bar 5 of 10.");
    }

    #[test]
    fn chip_titles_and_controls_follow_the_indicator() {
        let item = |kind, visible| Item::bare(kind, "x", visible);
        assert_eq!(
            control_buttons(&item(Kind::BuiltIn(BuiltIn::Rsi), true)).len(),
            1
        );
        assert_eq!(
            control_buttons(&item(Kind::BuiltIn(BuiltIn::Ema), true)).len(),
            2
        );
        assert_eq!(control_buttons(&item(Kind::Script(1), true)).len(), 2);
        assert_eq!(
            control_buttons(&item(Kind::Script(1), false))[0].action,
            Action::ToggleVisible(Kind::Script(1))
        );
        assert!(item(Kind::Script(1), true).has_settings());
        assert!(!item(Kind::BuiltIn(BuiltIn::Bollinger), true).has_settings());
    }

    fn text_pos(output: &egui::FullOutput, wanted: &str) -> Option<egui::Pos2> {
        fn walk(shape: &egui::Shape, wanted: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(text) if text.galley.text() == wanted => {
                    Some(text.pos + text.galley.size() / 2.0)
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| walk(shape, wanted)),
                _ => None,
            }
        }
        output
            .shapes
            .iter()
            .find_map(|clipped| walk(&clipped.shape, wanted))
    }

    /// The legend at rest, with a row hovered, and folded, as pictures. Run by hand with
    /// `DEGENVIEW_GALLERY_DIR` set.
    #[test]
    #[ignore = "writes images for a person to look at"]
    fn gallery_of_the_legend() {
        use crate::ui::render_tests::{Screen, gallery_dir};
        if gallery_dir().is_none() {
            return;
        }
        let config = IndicatorConfig {
            show_volume: true,
            show_rsi: true,
            show_ema: true,
            show_bollinger: true,
            hide_rsi: true,
            ..IndicatorConfig::default()
        };
        let mut card = ChartCard::default();
        card.add_pine_instance(Some("a".into()), "Squeeze Momentum", "plot(close)");
        card.add_pine_instance(Some("b".into()), "Liquidity Sweeps Pro", "plot(close)");
        let mut screen = Screen::new(egui::vec2(480.0, 260.0));
        let mut picked = None;
        let mut last = legend_frame(&mut screen, &card, &config, Vec::new(), &mut picked);
        for _ in 0..3 {
            last = legend_frame(&mut screen, &card, &config, Vec::new(), &mut picked);
        }
        screen.save("legend-rest", last);
        let first = text_pos(
            &legend_frame(&mut screen, &card, &config, Vec::new(), &mut picked),
            "Liquidity Sweeps Pro",
        )
        .expect("first row");
        legend_frame(
            &mut screen,
            &card,
            &config,
            vec![egui::Event::PointerMoved(first)],
            &mut picked,
        );
        last = legend_frame(&mut screen, &card, &config, Vec::new(), &mut picked);
        for _ in 0..2 {
            last = legend_frame(&mut screen, &card, &config, Vec::new(), &mut picked);
        }
        screen.save("legend-hover", last);
        screen
            .ctx
            .data_mut(|data| data.insert_temp(folded_id(1), true));
        last = legend_frame(&mut screen, &card, &config, Vec::new(), &mut picked);
        for _ in 0..2 {
            last = legend_frame(&mut screen, &card, &config, Vec::new(), &mut picked);
        }
        screen.save("legend-folded", last);
    }

    fn card_comparing(symbols: &[&str]) -> ChartCard {
        use crate::model::overlay::OverlayList;
        use crate::model::overlay::feed::{OverlayFeed, OverlayStatus};
        let main = degenview_market_core::InstrumentId::new(DataSource::Binance, "BTCUSDT");
        let mut list = OverlayList::new();
        for symbol in symbols {
            list.add(
                &main,
                degenview_market_core::InstrumentId::new(DataSource::Binance, *symbol),
                None,
            );
        }
        let feeds = (0..list.len())
            .map(|_| OverlayFeed::empty(OverlayStatus::Ready))
            .collect();
        let mut card = ChartCard::default();
        card.set_overlays(list, feeds, 1, DataSource::Binance, "BTCUSDT");
        card
    }

    #[test]
    fn compared_markets_are_not_chips() {
        // They are rows of the chart's overlay card (with the eye, settings and remove), so the
        // strip lists only the indicators and scripts however many markets are compared.
        let config = IndicatorConfig {
            show_ema: true,
            ..IndicatorConfig::default()
        };
        let symbols: Vec<String> = (0..60).map(|n| format!("S{n}USDT")).collect();
        let refs: Vec<&str> = symbols.iter().map(String::as_str).collect();
        let mut card = card_comparing(&refs);
        let script = card.add_pine_instance(None, "My script", "plot(close)");
        let kinds: Vec<_> = items(&config, &card).iter().map(|item| item.kind).collect();
        assert_eq!(
            kinds,
            vec![Kind::Script(script), Kind::BuiltIn(BuiltIn::Ema)]
        );
        // The legend takes the height of its two rows and the button, whatever is compared.
        let ctx = egui::Context::default();
        assert_eq!(
            height(&ctx, &card, &config, 1, 500.0),
            fit(2, false, 500.0).height
        );
    }
}
