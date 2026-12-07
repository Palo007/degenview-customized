//! Paper trading on a chart card: the SELL / BUY pills in the card header, and the markers drawn
//! over the plot — one dashed rule and tag pill per open position and per working order, with a
//! close / cancel button, and the order pills draggable to a new price.
//!
//! Markers sit on the chart's own price scale (the one candles and drawings use), so a rule lies
//! exactly at its price when the chart zooms or the axis is dragged. Pure views returning actions;
//! the host applies them to the store.

use crate::i18n::tr;
use crate::model::chart::context::Target;
use crate::model::paper::display::{LabelSide, PnlUnit, label_x, pnl_text};
use crate::model::paper::engine::pnl_at;
use crate::model::paper::format::{self as fmt, pnl_tone};
use crate::model::paper::ticket::rounded_to_tick;
use crate::model::paper::{
    PaperCurrency, PaperOrder, PaperOrderRole, PaperOrderSide, PaperOrderType, PaperPosition,
};
use crate::trading::prefs::{Alignment, ChartTradingPrefs, ControlsVisibility, PnlMode};
use crate::ui::accessibility;
use crate::ui::chart::card::PriceScale;
use crate::ui::icons::{self, Icon};
use crate::ui::paper::tables::{pnl_color, position_tint, side_tint};
use crate::ui::theme;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use std::sync::Arc;

pub const PILL_HEIGHT: f32 = 20.0;

// MARK: Quick trade

/// "Sell $67,432.19" tooltips and accessibility text for the header pills.
pub fn quick_trade_help(side: PaperOrderSide, price_text: &str) -> String {
    tr!(
        "{side} {price} — places a market order at the size shown",
        side = side.label(),
        price = price_text
    )
}

/// Height of a header pill.
pub(in crate::ui) const QUICK_TRADE_HEIGHT: f32 = 24.0;
/// Gap between the two header pills.
const QUICK_TRADE_GAP: f32 = 4.0;

/// What a header pill says: the side and the price an order would open at.
fn quick_trade_text(side: PaperOrderSide, price_text: &str) -> String {
    format!("{}  {price_text}", side.badge_text())
}

/// What a click in the header's SELL / size / BUY block asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuickTrade {
    /// An instant market order on that side (the card's owner applies the one-click rules).
    Side(PaperOrderSide),
    /// The size between the pills: open the order ticket.
    Size,
}

/// Width of the size label between the pills; nothing when there is no size to show.
fn size_width(ui: &egui::Ui, size_text: &str) -> f32 {
    if size_text.is_empty() {
        return 0.0;
    }
    ui.painter()
        .layout_no_wrap(
            size_text.to_owned(),
            FontId::proportional(11.5),
            theme::text_secondary(),
        )
        .size()
        .x
        + 12.0
}

/// The room SELL, the size and BUY take in a card header for `price_text`, so the header can
/// reserve exactly that much instead of a guess a long price would overflow.
pub fn quick_trade_width(ui: &egui::Ui, price_text: &str, size_text: &str) -> f32 {
    let pill = |side| {
        ui.painter()
            .layout_no_wrap(
                quick_trade_text(side, price_text),
                FontId::proportional(11.5),
                side_tint(side),
            )
            .size()
            .x
            + 18.0
    };
    let size = size_width(ui, size_text);
    let gaps = if size > 0.0 { 2.0 } else { 1.0 };
    pill(PaperOrderSide::Sell) + size + pill(PaperOrderSide::Buy) + QUICK_TRADE_GAP * gaps
}

/// SELL, the order size and BUY in a chart card's header: two tinted pills, each with the price an
/// order would open at, and the size they trade between them. A pill places a market order of that
/// size (the owner applies the one-click rules); the size opens the order ticket. Returns what was
/// clicked.
///
/// The block is laid out left to right on its own, so SELL is always the left pill, even in the
/// header's right-to-left end.
pub fn quick_trade_buttons(
    ui: &mut egui::Ui,
    price_text: &str,
    size_text: &str,
) -> Option<QuickTrade> {
    let size = Vec2::new(
        quick_trade_width(ui, price_text, size_text),
        QUICK_TRADE_HEIGHT,
    );
    ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Min), |ui| {
        let mut clicked = None;
        ui.spacing_mut().item_spacing.x = QUICK_TRADE_GAP;
        for side in [PaperOrderSide::Sell, PaperOrderSide::Buy] {
            if side == PaperOrderSide::Buy {
                let width = size_width(ui, size_text);
                if width > 0.0 {
                    let (rect, response) = ui
                        .allocate_exact_size(Vec2::new(width, QUICK_TRADE_HEIGHT), Sense::click());
                    let color = if response.hovered() {
                        theme::text_primary()
                    } else {
                        theme::text_secondary()
                    };
                    ui.painter().text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        size_text,
                        FontId::proportional(11.5),
                        color,
                    );
                    let response =
                        accessibility::label(response, format!("Order size {size_text}"))
                            .on_hover_text("Order size — click to open the order ticket")
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if response.clicked() {
                        clicked = Some(QuickTrade::Size);
                    }
                }
            }
            let tint = side_tint(side);
            let galley = ui.painter().layout_no_wrap(
                quick_trade_text(side, price_text),
                FontId::proportional(11.5),
                tint,
            );
            let size = Vec2::new(galley.size().x + 18.0, QUICK_TRADE_HEIGHT);
            let (rect, response) = ui.allocate_exact_size(size, Sense::click());
            let alpha = if response.hovered() { 0.24 } else { 0.14 };
            ui.painter()
                .rect_filled(rect, 6.0, tint.gamma_multiply(alpha));
            ui.painter().galley(
                Pos2::new(rect.left() + 9.0, rect.center().y - galley.size().y / 2.0),
                galley,
                tint,
            );
            // The header is drawn over the plot, whose crosshair cursor would show here.
            let response = accessibility::label(
                response,
                tr!(
                    "{side} at {price}",
                    side = side.badge_text(),
                    price = price_text
                ),
            )
            .on_hover_text(quick_trade_help(side, price_text))
            .on_hover_cursor(egui::CursorIcon::PointingHand);
            if response.clicked() {
                clicked = Some(QuickTrade::Side(side));
            }
        }
        clicked
    })
    .inner
}

// MARK: Pills

/// What one marker's tag pill says.
#[derive(Clone, Debug, PartialEq)]
pub struct Pill {
    pub tag: String,
    pub tint: Color32,
    pub text: String,
    pub pnl: Option<(String, Color32)>,
    pub close_label: String,
}

/// Take profit green, stop loss and plain stops orange-red, resting limits in the accent colour.
#[cfg(test)]
pub fn position_pill(position: &PaperPosition, pnl: f64, currency: PaperCurrency) -> Pill {
    let side = position.side();
    let size = fmt::quantity(position.quantity(), &position.instrument);
    let entry = fmt::price(position.average_entry_price, &position.instrument);
    Pill {
        tag: side.badge_text().to_owned(),
        tint: position_tint(side),
        text: format!("{size} @ {entry}"),
        pnl: Some((
            fmt::signed_money(pnl, currency),
            pnl_color(pnl_tone(pnl), theme::text_secondary()),
        )),
        close_label: if side.is_long() {
            tr!("Close paper long position, {size}", size = size)
        } else {
            tr!("Close paper short position, {size}", size = size)
        },
    }
}

pub fn order_tint(order: &PaperOrder) -> Color32 {
    match order.role {
        PaperOrderRole::TakeProfit => theme::UP,
        PaperOrderRole::StopLoss => theme::DOWN,
        PaperOrderRole::Entry => match order.kind {
            PaperOrderType::Stop | PaperOrderType::StopLimit => theme::REPLAY,
            _ => theme::ACCENT,
        },
    }
}

pub fn order_pill(order: &PaperOrder, displayed_price: f64) -> Pill {
    let instrument = &order.instrument;
    let price = fmt::price(displayed_price, instrument);
    let quantity = fmt::quantity(order.remaining_quantity(), instrument);
    Pill {
        tag: if order.role == PaperOrderRole::Entry {
            order.kind.badge_text().to_owned()
        } else {
            order.role.badge_text().to_owned()
        },
        tint: order_tint(order),
        text: format!("{} {quantity} @ {price}", order.side.badge_text()),
        pnl: None,
        close_label: cancel_label(order.side, order.kind, &price),
    }
}

/// "Cancel paper buy limit order at 67,432": the pill's tooltip and spoken name. One whole message
/// for each side and type, because a language that changes a word with the ones beside it cannot
/// do that from two translated labels, and lowercasing a label is not how every language writes
/// one inside a sentence.
fn cancel_label(side: PaperOrderSide, kind: PaperOrderType, price: &str) -> String {
    use PaperOrderSide::{Buy, Sell};
    use PaperOrderType::{Limit, Market, Stop, StopLimit};
    match (side, kind) {
        (Buy, Market) => tr!("Cancel paper buy market order at {price}", price = price),
        (Buy, Limit) => tr!("Cancel paper buy limit order at {price}", price = price),
        (Buy, Stop) => tr!("Cancel paper buy stop order at {price}", price = price),
        (Buy, StopLimit) => tr!(
            "Cancel paper buy stop limit order at {price}",
            price = price
        ),
        (Sell, Market) => tr!("Cancel paper sell market order at {price}", price = price),
        (Sell, Limit) => tr!("Cancel paper sell limit order at {price}", price = price),
        (Sell, Stop) => tr!("Cancel paper sell stop order at {price}", price = price),
        (Sell, StopLimit) => tr!(
            "Cancel paper sell stop limit order at {price}",
            price = price
        ),
    }
}

/// The price an order's marker sits at; a market order has none. A stop-limit rests at its stop
/// until it triggers, then at its limit.
pub fn marker_price(order: &PaperOrder) -> Option<f64> {
    match order.kind {
        PaperOrderType::Limit => order.limit_price,
        PaperOrderType::Stop => order.stop_price,
        PaperOrderType::StopLimit if order.stop_triggered => order.limit_price,
        PaperOrderType::StopLimit => order.stop_price,
        PaperOrderType::Market => None,
    }
}

/// Where a dragged order lands: the pointer's price on the chart scale, on the instrument's tick.
/// None for a price that would not be positive.
pub(in crate::ui) fn dropped_price(scale: &PriceScale, y: f32, order: &PaperOrder) -> Option<f64> {
    let price = rounded_to_tick(scale.price(y), &order.instrument);
    (price > 0.0 && price.is_finite()).then_some(price)
}

// MARK: Overlay

/// One position and its open P&L, as the host supplies them.
pub struct OverlayPosition<'a> {
    pub position: &'a PaperPosition,
    pub unrealized_pnl: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PaperOverlayAction {
    ClosePosition {
        account_id: u64,
        instrument_key: String,
    },
    ReversePosition {
        account_id: u64,
        instrument_key: String,
    },
    /// An order marker was dropped on a new price.
    ModifyOrder {
        order_id: u64,
        price: f64,
    },
    CancelOrder(u64),
    /// A take profit or stop loss was dragged out of a position and dropped on `price`.
    Protect {
        account_id: u64,
        instrument_key: String,
        role: PaperOrderRole,
        price: f64,
    },
}

pub struct PaperOverlayInput<'a> {
    pub positions: &'a [OverlayPosition<'a>],
    pub orders: &'a [PaperOrder],
    pub currency: PaperCurrency,
    pub prefs: ChartTradingPrefs,
}

/// A marker that was right-clicked, and where.
#[derive(Clone, Debug, PartialEq)]
pub struct MarkerMenu {
    pub target: Target,
    pub at: Pos2,
}

/// Draws the markers over `plot` and returns what the user did to them, and the marker they
/// right-clicked, if any.
pub(in crate::ui) fn show(
    ui: &mut egui::Ui,
    plot: Rect,
    scale: &PriceScale,
    input: &PaperOverlayInput,
) -> (Vec<PaperOverlayAction>, Option<MarkerMenu>) {
    let mut actions = Vec::new();
    let mut menu = None;
    let style = MarkerStyle::from_prefs(&input.prefs);
    for entry in input.positions {
        let y = scale.y(entry.position.average_entry_price);
        let id = egui::Id::unique((
            "paper-position",
            entry.position.account_id,
            &entry.position.instrument.key,
        ));
        let result = position_line(ui, plot, y, entry, input, id);
        if let Some(at) = result.secondary {
            menu = Some(MarkerMenu {
                target: Target::Position {
                    key: entry.position.instrument.key.clone(),
                },
                at,
            });
        }
        if result.closed {
            actions.push(PaperOverlayAction::ClosePosition {
                account_id: entry.position.account_id,
                instrument_key: entry.position.instrument.key.clone(),
            });
        }
        if result.reversed {
            actions.push(PaperOverlayAction::ReversePosition {
                account_id: entry.position.account_id,
                instrument_key: entry.position.instrument.key.clone(),
            });
        }
        actions.extend(protection_chips(
            ui,
            plot,
            scale,
            entry,
            input,
            id,
            result.label,
            result.controls,
        ));
    }
    for order in input.orders {
        let Some(price) = marker_price(order) else {
            continue;
        };
        let id = egui::Id::unique(("paper-order", order.id));
        let base_y = scale.y(price);
        // While dragging, the pill follows the pointer and shows the price it would land on.
        let dragging_y = ui.ctx().data(|data| data.get_temp::<f32>(id.with("y")));
        let shown_price = dragging_y
            .and_then(|y| dropped_price(scale, y, order))
            .unwrap_or(price);
        let y = dragging_y.unwrap_or(base_y);
        let result = if order.role == PaperOrderRole::Entry {
            let pill = order_pill(order, shown_price);
            marker(ui, plot, y, &pill, id, true, style)
        } else {
            bracket_marker(ui, plot, y, order, shown_price, input, id, style)
        };
        if let Some(at) = result.secondary {
            menu = Some(MarkerMenu {
                target: Target::Order { id: order.id },
                at,
            });
        }
        if result.closed {
            ui.ctx().data_mut(|data| data.remove::<f32>(id.with("y")));
            actions.push(PaperOverlayAction::CancelOrder(order.id));
            continue;
        }
        match result.drag {
            Drag::Moving(y) => ui.ctx().data_mut(|data| {
                data.insert_temp(id.with("y"), y);
            }),
            Drag::Dropped(y) => {
                ui.ctx().data_mut(|data| data.remove::<f32>(id.with("y")));
                if let Some(price) = dropped_price(scale, y, order) {
                    actions.push(PaperOverlayAction::ModifyOrder {
                        order_id: order.id,
                        price,
                    });
                }
            }
            Drag::None => {}
        }
    }
    (actions, menu)
}

pub(in crate::ui) enum Drag {
    None,
    Moving(f32),
    Dropped(f32),
}

pub(in crate::ui) struct MarkerResult {
    pub(in crate::ui) closed: bool,
    pub(in crate::ui) drag: Drag,
    /// Where the pill was right-clicked.
    pub(in crate::ui) secondary: Option<Pos2>,
    /// The pill's body was clicked (not dragged, not its close mark).
    pub(in crate::ui) clicked: bool,
}

/// A marker's pill, measured and placed.
struct PillLayout {
    y: f32,
    rect: Rect,
    close_rect: Rect,
    tag_width: f32,
    tag: Arc<egui::Galley>,
    text: Arc<egui::Galley>,
    pnl: Option<Arc<egui::Galley>>,
}

/// How the prefs of Settings ▸ Trading shape an order or position marker.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MarkerStyle {
    pub align: LabelSide,
    /// The rule runs across the whole plot; otherwise from the label to the right edge.
    pub extended: bool,
    /// The close mark is always drawn; otherwise only near the line.
    pub always_controls: bool,
}

impl Default for MarkerStyle {
    fn default() -> Self {
        Self {
            align: LabelSide::Right,
            extended: true,
            always_controls: true,
        }
    }
}

impl MarkerStyle {
    pub fn from_prefs(prefs: &ChartTradingPrefs) -> Self {
        Self {
            align: match prefs.alignment {
                Alignment::Left => LabelSide::Left,
                Alignment::Center => LabelSide::Center,
                Alignment::Right => LabelSide::Right,
            },
            extended: prefs.extended_lines,
            always_controls: prefs.controls == ControlsVisibility::Always,
        }
    }
}

/// How close the pointer must be to a line for its controls to show.
const NEAR_LINE: f32 = 14.0;

/// Whether the pointer is over `rect` or within [`NEAR_LINE`] of the rule at `y` on the plot.
fn pointer_near(ui: &egui::Ui, plot: Rect, y: f32, rect: Rect) -> bool {
    ui.input(|input| input.pointer.hover_pos())
        .is_some_and(|at| rect.contains(at) || (plot.contains(at) && (at.y - y).abs() <= NEAR_LINE))
}

fn layout_pill(
    painter: &egui::Painter,
    plot: Rect,
    y: f32,
    pill: &Pill,
    text_color: Color32,
    style: MarkerStyle,
) -> PillLayout {
    let y = clamped_marker_y(plot, y);
    let tag = painter.layout_no_wrap(pill.tag.clone(), FontId::proportional(10.0), pill.tint);
    let text = painter.layout_no_wrap(pill.text.clone(), FontId::monospace(10.5), text_color);
    let pnl = pill
        .pnl
        .as_ref()
        .map(|(text, color)| painter.layout_no_wrap(text.clone(), FontId::monospace(10.5), *color));
    let tag_width = tag.size().x + 12.0;
    let body_width =
        text.size().x + pnl.as_ref().map_or(0.0, |pnl| pnl.size().x + 6.0) + 6.0 + 10.0 + 14.0;
    let width = tag_width + body_width;
    let rect = Rect::from_min_size(
        Pos2::new(
            label_x(style.align, plot.left(), plot.right(), width),
            y - PILL_HEIGHT / 2.0,
        ),
        Vec2::new(width, PILL_HEIGHT),
    );
    let close_rect = Rect::from_center_size(
        Pos2::new(rect.right() - 11.0, rect.center().y),
        Vec2::splat(PILL_HEIGHT - 2.0),
    );
    PillLayout {
        y,
        rect,
        close_rect,
        tag_width,
        tag,
        text,
        pnl,
    }
}

/// The dashed rule, left edge of the plot to the pill.
fn paint_rule(
    painter: &egui::Painter,
    plot: Rect,
    layout: &PillLayout,
    pill: &Pill,
    style: MarkerStyle,
) {
    let rule = Stroke::new(1.0, pill.tint.gamma_multiply(0.7));
    let (from, to) = if style.extended {
        (plot.left(), plot.right())
    } else {
        (layout.rect.right(), plot.right())
    };
    for dash in egui::Shape::dashed_line(
        &[Pos2::new(from, layout.y), Pos2::new(to, layout.y)],
        rule,
        4.0,
        3.0,
    ) {
        painter.add(dash);
    }
}

/// The pill itself; `hot` lights its close mark.
fn paint_pill(
    painter: &egui::Painter,
    layout: PillLayout,
    pill: &Pill,
    hot: bool,
    show_close: bool,
) {
    let PillLayout {
        rect,
        close_rect,
        tag_width,
        tag,
        text,
        pnl,
        ..
    } = layout;
    painter.rect_filled(rect, 6.0, theme::chrome().gamma_multiply(0.94));
    let tag_rect = Rect::from_min_size(rect.min, Vec2::new(tag_width, PILL_HEIGHT));
    painter.rect_filled(tag_rect, 6.0, pill.tint.gamma_multiply(0.18));
    painter.rect_stroke(
        rect,
        6.0,
        Stroke::new(1.0, pill.tint.gamma_multiply(0.8)),
        egui::StrokeKind::Inside,
    );
    painter.galley(
        Pos2::new(tag_rect.left() + 6.0, rect.center().y - tag.size().y / 2.0),
        tag,
        pill.tint,
    );
    let mut x = tag_rect.right() + 7.0;
    let text_width = text.size().x;
    painter.galley(
        Pos2::new(x, rect.center().y - text.size().y / 2.0),
        text,
        Color32::WHITE,
    );
    x += text_width + 6.0;
    if let Some(pnl) = pnl {
        painter.galley(
            Pos2::new(x, rect.center().y - pnl.size().y / 2.0),
            pnl,
            Color32::WHITE,
        );
    }
    if !show_close {
        return;
    }
    let alpha = if hot { 1.0 } else { 0.55 };
    painter.text(
        close_rect.center(),
        Align2::CENTER_CENTER,
        "✕",
        FontId::proportional(9.0),
        Color32::from_gray(170).gamma_multiply(alpha),
    );
}

/// A dashed rule across the plot at `y`, ending in the pill against the right edge.
pub(in crate::ui) fn marker(
    ui: &mut egui::Ui,
    plot: Rect,
    y: f32,
    pill: &Pill,
    id: egui::Id,
    draggable: bool,
    style: MarkerStyle,
) -> MarkerResult {
    let painter = ui.painter().with_clip_rect(plot);
    let layout = layout_pill(&painter, plot, y, pill, ui.visuals().text_color(), style);
    let (y, rect, close_rect) = (layout.y, layout.rect, layout.close_rect);
    paint_rule(&painter, plot, &layout, pill, style);
    let dragging = ui
        .ctx()
        .data(|data| data.get_temp::<f32>(id.with("y")))
        .is_some();
    let show_close = style.always_controls || dragging || pointer_near(ui, plot, y, rect);

    // Close first, so it takes the click over the draggable body. Hidden, it takes nothing.
    let close = ui.interact(
        if show_close {
            close_rect
        } else {
            Rect::NOTHING
        },
        id.with("close"),
        Sense::click(),
    );
    let body = ui.interact(
        rect,
        id.with("body"),
        if draggable {
            Sense::click_and_drag()
        } else {
            Sense::click()
        },
    );
    paint_pill(
        &painter,
        layout,
        pill,
        body.hovered() || close.hovered(),
        show_close,
    );

    // The body is registered after the close mark and so lies over it: a click on the mark may be
    // reported to either, so both are read.
    let on_mark = show_close
        && body
            .interact_pointer_pos()
            .is_some_and(|at| close_rect.contains(at));
    let closed =
        close.clone().on_hover_text(&pill.close_label).clicked() || (body.clicked() && on_mark);
    let clicked = body.clicked() && !closed;
    let drag = if !draggable {
        Drag::None
    } else if body.dragged() {
        body.interact_pointer_pos().map_or(Drag::None, |pos| {
            Drag::Moving(clamped_marker_y(plot, pos.y))
        })
    } else if body.drag_stopped() {
        body.interact_pointer_pos().map_or(Drag::Dropped(y), |pos| {
            Drag::Dropped(clamped_marker_y(plot, pos.y))
        })
    } else {
        Drag::None
    };
    let secondary = body
        .secondary_clicked()
        .then(|| body.interact_pointer_pos())
        .flatten();
    if secondary.is_some() {
        // The card reads it next frame.
        ui.ctx().request_repaint();
    }
    if draggable && body.hovered() && !close.hovered() {
        body.on_hover_text(tr!("Drag to modify; release to commit"));
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    MarkerResult {
        closed,
        drag,
        secondary,
        clicked,
    }
}

// MARK: Position line

const BUTTON: f32 = 18.0;
const BUTTON_GAP: f32 = 4.0;

/// A position line measured and placed: the close and reverse buttons, then the `qty | P&L` label.
struct PositionLayout {
    y: f32,
    left: f32,
    right: f32,
    tint: Color32,
    close: Rect,
    reverse: Rect,
    label: Rect,
    qty: Arc<egui::Galley>,
    pnl: Option<(Arc<egui::Galley>, f32)>,
}

fn pnl_unit(mode: PnlMode) -> PnlUnit {
    match mode {
        PnlMode::Money => PnlUnit::Money,
        PnlMode::Ticks => PnlUnit::Ticks,
        PnlMode::Percent => PnlUnit::Percent,
    }
}

fn position_layout(
    painter: &egui::Painter,
    plot: Rect,
    y: f32,
    entry: &OverlayPosition,
    input: &PaperOverlayInput,
) -> PositionLayout {
    let position = entry.position;
    let y = clamped_marker_y(plot, y);
    let tint = position_tint(position.side());
    let qty = painter.layout_no_wrap(
        fmt::quantity(position.quantity(), &position.instrument),
        FontId::proportional(11.0),
        theme::text_primary(),
    );
    let pnl = input.prefs.pnl_positions.map(|mode| {
        // The price the profit was worked out at, from the profit itself.
        let price = if position.signed_quantity != 0.0 {
            position.average_entry_price + entry.unrealized_pnl / position.signed_quantity
        } else {
            position.average_entry_price
        };
        let text = pnl_text(
            pnl_unit(mode),
            entry.unrealized_pnl,
            position.average_entry_price,
            price,
            position.signed_quantity,
            position.instrument.tick_size,
            input.currency,
        );
        let color = pnl_color(pnl_tone(entry.unrealized_pnl), theme::text_secondary());
        let galley = painter.layout_no_wrap(text, FontId::proportional(11.0), color);
        let width = galley.size().x;
        (galley, width)
    });
    let label_width = 8.0 + qty.size().x + pnl.as_ref().map_or(0.0, |(_, w)| 13.0 + w) + 8.0;
    let reverse_room = if input.prefs.reverse_button {
        BUTTON + BUTTON_GAP
    } else {
        0.0
    };
    let group_width = BUTTON + BUTTON_GAP + reverse_room + label_width;
    let left = label_x(
        MarkerStyle::from_prefs(&input.prefs).align,
        plot.left(),
        plot.right(),
        group_width,
    );
    let button = |x: f32| Rect::from_min_size(Pos2::new(x, y - BUTTON / 2.0), Vec2::splat(BUTTON));
    let close = button(left);
    let reverse = if input.prefs.reverse_button {
        button(left + BUTTON + BUTTON_GAP)
    } else {
        Rect::NOTHING
    };
    let label = Rect::from_min_size(
        Pos2::new(
            left + BUTTON + BUTTON_GAP + reverse_room,
            y - PILL_HEIGHT / 2.0,
        ),
        Vec2::new(label_width, PILL_HEIGHT),
    );
    PositionLayout {
        y,
        left: plot.left(),
        right: plot.right(),
        tint,
        close,
        reverse,
        label,
        qty,
        pnl,
    }
}

/// The rule, the label and, when `controls`, the two buttons (`hot` marks the one pointed at).
fn paint_position_with(
    painter: &egui::Painter,
    line: &PositionLayout,
    style: MarkerStyle,
    reverse_button: bool,
    controls: bool,
    hot: Option<PositionPart>,
) {
    let tint = line.tint;
    let (from, to) = if style.extended {
        (line.left, line.right)
    } else {
        (line.label.right(), line.right)
    };
    for dot in egui::Shape::dashed_line(
        &[Pos2::new(from, line.y), Pos2::new(to, line.y)],
        Stroke::new(1.0, tint.gamma_multiply(0.7)),
        2.0,
        3.0,
    ) {
        painter.add(dot);
    }
    if controls {
        let close_hot = hot == Some(PositionPart::Close);
        painter.circle_filled(
            line.close.center(),
            BUTTON / 2.0,
            tint.gamma_multiply(if close_hot { 1.0 } else { 0.85 }),
        );
        icons::paint(painter, line.close.shrink(5.0), Icon::Xmark, Color32::WHITE);
        if reverse_button {
            painter.circle_filled(line.reverse.center(), BUTTON / 2.0, theme::chrome());
            painter.circle_stroke(
                line.reverse.center(),
                BUTTON / 2.0 - 0.5,
                Stroke::new(
                    1.0,
                    tint.gamma_multiply(if hot == Some(PositionPart::Reverse) {
                        1.0
                    } else {
                        0.8
                    }),
                ),
            );
            icons::paint(
                painter,
                line.reverse.shrink(4.5),
                Icon::ArrowLeftRight,
                tint,
            );
        }
    }
    paint_label(
        painter,
        line.label,
        tint,
        &line.qty,
        line.pnl.as_ref().map(|(pnl, _)| pnl),
    );
}

/// The `qty | P&L` label of a position or bracket line.
fn paint_label(
    painter: &egui::Painter,
    label: Rect,
    tint: Color32,
    qty: &Arc<egui::Galley>,
    pnl: Option<&Arc<egui::Galley>>,
) {
    painter.rect_filled(label, 4.0, theme::chrome());
    painter.rect_stroke(label, 4.0, Stroke::new(1.0, tint), egui::StrokeKind::Inside);
    let mut x = label.left() + 8.0;
    painter.galley(
        Pos2::new(x, label.center().y - qty.size().y / 2.0),
        qty.clone(),
        theme::text_primary(),
    );
    x += qty.size().x;
    if let Some(pnl) = pnl {
        x += 6.0;
        painter.line_segment(
            [
                Pos2::new(x, label.top() + 5.0),
                Pos2::new(x, label.bottom() - 5.0),
            ],
            Stroke::new(1.0, tint.gamma_multiply(0.5)),
        );
        x += 7.0;
        painter.galley(
            Pos2::new(x, label.center().y - pnl.size().y / 2.0),
            pnl.clone(),
            theme::text_primary(),
        );
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PositionPart {
    Close,
    Reverse,
}

pub(in crate::ui) struct PositionResult {
    pub(in crate::ui) closed: bool,
    pub(in crate::ui) reversed: bool,
    /// Where the label was right-clicked.
    pub(in crate::ui) secondary: Option<Pos2>,
    /// The label's rectangle, which the take profit and stop loss chips hang from.
    pub(in crate::ui) label: Rect,
    /// The line's controls are showing.
    pub(in crate::ui) controls: bool,
}

/// A position's line: close and reverse buttons, then `qty | P&L`, on a dotted rule. The buttons
/// show always, or only near the line; hidden, they take no clicks, so the plot keeps its gestures.
fn position_line(
    ui: &mut egui::Ui,
    plot: Rect,
    y: f32,
    entry: &OverlayPosition,
    input: &PaperOverlayInput,
    id: egui::Id,
) -> PositionResult {
    let painter = ui.painter().with_clip_rect(plot);
    let style = MarkerStyle::from_prefs(&input.prefs);
    let line = position_layout(&painter, plot, y, entry, input);
    let group = line.close.union(line.label);
    let show = style.always_controls || pointer_near(ui, plot, line.y, group);
    let reverse_on = input.prefs.reverse_button;
    let off = Rect::NOTHING;
    let close = ui.interact(
        if show { line.close } else { off },
        id.with("close"),
        Sense::click(),
    );
    let reverse = ui.interact(
        if show && reverse_on {
            line.reverse
        } else {
            off
        },
        id.with("reverse"),
        Sense::click(),
    );
    let body = ui.interact(line.label, id.with("body"), Sense::click());
    let hot = if close.hovered() {
        Some(PositionPart::Close)
    } else if reverse.hovered() {
        Some(PositionPart::Reverse)
    } else {
        None
    };
    paint_position_with(&painter, &line, style, reverse_on, show, hot);
    let secondary = body
        .secondary_clicked()
        .then(|| body.interact_pointer_pos())
        .flatten();
    if secondary.is_some() {
        // The card reads it next frame.
        ui.ctx().request_repaint();
    }
    let close = accessibility::label(close, "Close position".to_owned())
        .on_hover_text("Close position")
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let reverse = accessibility::label(reverse, "Reverse position".to_owned())
        .on_hover_text("Reverse position")
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    PositionResult {
        closed: show && close.clicked(),
        reversed: show && reverse_on && reverse.clicked(),
        secondary,
        label: line.label,
        controls: show,
    }
}

// MARK: Take profit and stop loss

const CHIP_WIDTH: f32 = 34.0;
const CHIP_HEIGHT: f32 = 16.0;

fn role_name(role: PaperOrderRole) -> &'static str {
    match role {
        PaperOrderRole::TakeProfit => "take profit",
        PaperOrderRole::StopLoss => "stop loss",
        PaperOrderRole::Entry => "order",
    }
}

fn role_tag(role: PaperOrderRole) -> &'static str {
    match role {
        PaperOrderRole::TakeProfit => "TP",
        PaperOrderRole::StopLoss => "SL",
        PaperOrderRole::Entry => "",
    }
}

fn role_tint(role: PaperOrderRole) -> Color32 {
    match role {
        PaperOrderRole::TakeProfit => theme::UP,
        _ => theme::DOWN,
    }
}

/// The working take profit or stop loss that protects `position`, if there is one.
fn protection_order<'a>(
    input: &'a PaperOverlayInput,
    position: &PaperPosition,
    role: PaperOrderRole,
) -> Option<&'a PaperOrder> {
    input.orders.iter().find(|order| {
        order.role == role
            && order.account_id == position.account_id
            && order.instrument.key == position.instrument.key
            && order.status.is_working()
    })
}

/// The position an order's profit and loss is worked out against.
fn position_of<'a, 'b>(
    input: &'b PaperOverlayInput<'a>,
    order: &PaperOrder,
) -> Option<&'b OverlayPosition<'a>> {
    input.positions.iter().find(|entry| {
        entry.position.account_id == order.account_id
            && entry.position.instrument.key == order.instrument.key
    })
}

/// Where the chip for `role` sits: take profit above the position label, stop loss below it.
fn chip_rect(label: Rect, role: PaperOrderRole) -> Rect {
    let top = if role == PaperOrderRole::TakeProfit {
        label.top() - 2.0 - CHIP_HEIGHT
    } else {
        label.bottom() + 2.0
    };
    Rect::from_min_size(
        Pos2::new(label.left(), top),
        Vec2::new(CHIP_WIDTH, CHIP_HEIGHT),
    )
}

fn paint_chip(painter: &egui::Painter, rect: Rect, role: PaperOrderRole, hot: bool) {
    let tint = role_tint(role);
    painter.rect_filled(rect, 4.0, theme::chrome());
    painter.rect_stroke(
        rect,
        4.0,
        Stroke::new(1.0, tint.gamma_multiply(if hot { 1.0 } else { 0.7 })),
        egui::StrokeKind::Inside,
    );
    // A grip of two columns of three dots.
    for column in 0..2 {
        for row in 0..3 {
            painter.circle_filled(
                Pos2::new(
                    rect.left() + 7.0 + column as f32 * 3.5,
                    rect.center().y + (row as f32 - 1.0) * 3.5,
                ),
                0.9,
                theme::text_secondary(),
            );
        }
    }
    painter.text(
        Pos2::new(rect.right() - 8.0, rect.center().y),
        Align2::CENTER_CENTER,
        role_tag(role),
        FontId::proportional(10.0),
        tint,
    );
}

/// The `P&L` text of a bracket line at `price`, when the prefs show it.
fn bracket_pnl(
    entry: Option<&OverlayPosition>,
    price: f64,
    input: &PaperOverlayInput,
) -> Option<(String, Color32)> {
    let mode = input.prefs.pnl_brackets?;
    let position = entry?.position;
    let pnl = pnl_at(position, price);
    let text = pnl_text(
        pnl_unit(mode),
        pnl,
        position.average_entry_price,
        price,
        position.signed_quantity,
        position.instrument.tick_size,
        input.currency,
    );
    Some((text, pnl_color(pnl_tone(pnl), theme::text_secondary())))
}

/// A bracket line measured and placed: the cancel button, then the `qty | P&L` label.
struct BracketLayout {
    y: f32,
    left: f32,
    right: f32,
    tint: Color32,
    cancel: Rect,
    label: Rect,
    qty: Arc<egui::Galley>,
    pnl: Option<Arc<egui::Galley>>,
}

fn bracket_layout(
    painter: &egui::Painter,
    plot: Rect,
    y: f32,
    tint: Color32,
    quantity: String,
    pnl: Option<(String, Color32)>,
    style: MarkerStyle,
) -> BracketLayout {
    let y = clamped_marker_y(plot, y);
    let qty = painter.layout_no_wrap(quantity, FontId::proportional(11.0), theme::text_primary());
    let pnl =
        pnl.map(|(text, color)| painter.layout_no_wrap(text, FontId::proportional(11.0), color));
    let label_width =
        8.0 + qty.size().x + pnl.as_ref().map_or(0.0, |pnl| 13.0 + pnl.size().x) + 8.0;
    let left = label_x(
        style.align,
        plot.left(),
        plot.right(),
        BUTTON + BUTTON_GAP + label_width,
    );
    BracketLayout {
        y,
        left: plot.left(),
        right: plot.right(),
        tint,
        cancel: Rect::from_min_size(Pos2::new(left, y - BUTTON / 2.0), Vec2::splat(BUTTON)),
        label: Rect::from_min_size(
            Pos2::new(left + BUTTON + BUTTON_GAP, y - PILL_HEIGHT / 2.0),
            Vec2::new(label_width, PILL_HEIGHT),
        ),
        qty,
        pnl,
    }
}

/// The rule, the label and, when `controls`, the cancel button.
fn paint_bracket(
    painter: &egui::Painter,
    line: &BracketLayout,
    style: MarkerStyle,
    controls: bool,
    hot: bool,
) {
    let (from, to) = if style.extended {
        (line.left, line.right)
    } else {
        (line.label.right(), line.right)
    };
    for dash in egui::Shape::dashed_line(
        &[Pos2::new(from, line.y), Pos2::new(to, line.y)],
        Stroke::new(1.0, line.tint.gamma_multiply(0.7)),
        4.0,
        3.0,
    ) {
        painter.add(dash);
    }
    if controls {
        let center = line.cancel.center();
        painter.circle_filled(center, BUTTON / 2.0, theme::chrome());
        painter.circle_stroke(
            center,
            BUTTON / 2.0 - 0.5,
            Stroke::new(1.0, line.tint.gamma_multiply(if hot { 1.0 } else { 0.8 })),
        );
        icons::paint(painter, line.cancel.shrink(4.5), Icon::Minus, line.tint);
    }
    paint_label(painter, line.label, line.tint, &line.qty, line.pnl.as_ref());
}

/// A take profit or stop loss order's line: cancel button and `qty | P&L` label on a dashed rule,
/// draggable to move.
#[allow(clippy::too_many_arguments)]
fn bracket_marker(
    ui: &mut egui::Ui,
    plot: Rect,
    y: f32,
    order: &PaperOrder,
    price: f64,
    input: &PaperOverlayInput,
    id: egui::Id,
    style: MarkerStyle,
) -> MarkerResult {
    let painter = ui.painter().with_clip_rect(plot);
    let quantity = fmt::quantity(order.remaining_quantity(), &order.instrument);
    let pnl = bracket_pnl(position_of(input, order), price, input);
    let line = bracket_layout(
        &painter,
        plot,
        y,
        role_tint(order.role),
        quantity,
        pnl,
        style,
    );
    let dragging = ui
        .ctx()
        .data(|data| data.get_temp::<f32>(id.with("y")))
        .is_some();
    let show = style.always_controls
        || dragging
        || pointer_near(ui, plot, line.y, line.cancel.union(line.label));
    let cancel = ui.interact(
        if show { line.cancel } else { Rect::NOTHING },
        id.with("close"),
        Sense::click(),
    );
    let body = ui.interact(line.label, id.with("body"), Sense::click_and_drag());
    paint_bracket(&painter, &line, style, show, cancel.hovered());
    let tooltip = format!("Cancel {}", role_name(order.role));
    let cancel = accessibility::label(cancel, tooltip.clone())
        .on_hover_text(tooltip)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let closed = show && cancel.clicked();
    let drag = if body.dragged() {
        body.interact_pointer_pos().map_or(Drag::None, |pos| {
            Drag::Moving(clamped_marker_y(plot, pos.y))
        })
    } else if body.drag_stopped() {
        body.interact_pointer_pos()
            .map_or(Drag::Dropped(line.y), |pos| {
                Drag::Dropped(clamped_marker_y(plot, pos.y))
            })
    } else {
        Drag::None
    };
    let secondary = body
        .secondary_clicked()
        .then(|| body.interact_pointer_pos())
        .flatten();
    if secondary.is_some() {
        ui.ctx().request_repaint();
    }
    if body.hovered() && !cancel.hovered() {
        body.on_hover_text("Drag to modify; release to commit");
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    MarkerResult {
        closed,
        drag,
        secondary,
        clicked: false,
    }
}

/// The TP and SL chips of a position, and the ghost line of one being dragged. A chip is absent
/// while that protection exists; releasing a drag asks to add it at the price under the pointer,
/// Escape drops the drag.
#[allow(clippy::too_many_arguments)]
fn protection_chips(
    ui: &mut egui::Ui,
    plot: Rect,
    scale: &PriceScale,
    entry: &OverlayPosition,
    input: &PaperOverlayInput,
    id: egui::Id,
    label: Rect,
    controls: bool,
) -> Option<PaperOverlayAction> {
    let position = entry.position;
    let style = MarkerStyle::from_prefs(&input.prefs);
    let mut action = None;
    for role in [PaperOrderRole::TakeProfit, PaperOrderRole::StopLoss] {
        if protection_order(input, position, role).is_some() {
            continue;
        }
        let chip_id = id.with(role_tag(role));
        let state_id = chip_id.with("drag");
        // The pointer's y and whether Escape dropped the drag.
        let state = ui.ctx().data(|data| data.get_temp::<(f32, bool)>(state_id));
        let rect = chip_rect(label, role);
        let over = ui
            .input(|input| input.pointer.hover_pos())
            .is_some_and(|at| rect.contains(at));
        let visible = controls || over || state.is_some();
        let response = ui.interact(
            if visible { rect } else { Rect::NOTHING },
            chip_id,
            Sense::drag(),
        );
        let painter = ui.painter().with_clip_rect(plot);
        if visible {
            paint_chip(&painter, rect, role, response.hovered() || state.is_some());
        }
        if response.dragged() {
            let escaped = ui.input(|input| input.key_pressed(egui::Key::Escape));
            if let Some(pos) = response.interact_pointer_pos() {
                let dropped = state.is_some_and(|(_, dropped)| dropped) || escaped;
                let y = clamped_marker_y(plot, pos.y);
                ui.ctx()
                    .data_mut(|data| data.insert_temp(state_id, (y, dropped)));
                let price = rounded_to_tick(scale.price(y), &position.instrument);
                if !dropped && price > 0.0 && price.is_finite() {
                    let quantity = fmt::quantity(position.quantity(), &position.instrument);
                    let ghost = bracket_layout(
                        &painter,
                        plot,
                        y,
                        role_tint(role),
                        quantity,
                        bracket_pnl(Some(entry), price, input),
                        style,
                    );
                    paint_bracket(&painter, &ghost, style, false, false);
                }
            }
            ui.ctx().request_repaint();
        } else if response.drag_stopped() {
            let dropped = state.is_none_or(|(_, dropped)| dropped);
            ui.ctx()
                .data_mut(|data| data.remove::<(f32, bool)>(state_id));
            if let (false, Some(pos)) = (dropped, response.interact_pointer_pos()) {
                let price = rounded_to_tick(
                    scale.price(clamped_marker_y(plot, pos.y)),
                    &position.instrument,
                );
                if price > 0.0 && price.is_finite() {
                    action = Some(PaperOverlayAction::Protect {
                        account_id: position.account_id,
                        instrument_key: position.instrument.key.clone(),
                        role,
                        price,
                    });
                }
            }
        } else if visible {
            let text = format!("Drag to add {}", role_name(role));
            let response = accessibility::label(response, text.clone())
                .on_hover_text(text)
                .on_hover_cursor(egui::CursorIcon::Grab);
            drop(response);
        }
    }
    action
}

/// Draws the markers as they rest, with nothing to point at: what a snapshot shows.
pub(in crate::ui) fn paint_markers(
    painter: &egui::Painter,
    plot: Rect,
    scale: &PriceScale,
    input: &PaperOverlayInput,
    text_color: Color32,
) {
    let style = MarkerStyle::from_prefs(&input.prefs);
    for entry in input.positions {
        let y = scale.y(entry.position.average_entry_price);
        let line = position_layout(painter, plot, y, entry, input);
        paint_position_with(
            painter,
            &line,
            style,
            input.prefs.reverse_button,
            false,
            None,
        );
    }
    for order in input.orders {
        let Some(price) = marker_price(order) else {
            continue;
        };
        if order.role != PaperOrderRole::Entry {
            let quantity = fmt::quantity(order.remaining_quantity(), &order.instrument);
            let pnl = bracket_pnl(position_of(input, order), price, input);
            let line = bracket_layout(
                painter,
                plot,
                scale.y(price),
                role_tint(order.role),
                quantity,
                pnl,
                style,
            );
            paint_bracket(painter, &line, style, false, false);
            continue;
        }
        let pill = order_pill(order, price);
        let layout = layout_pill(painter, plot, scale.y(price), &pill, text_color, style);
        paint_rule(painter, plot, &layout, &pill, style);
        paint_pill(painter, layout, &pill, false, style.always_controls);
    }
}

fn clamped_marker_y(plot: Rect, y: f32) -> f32 {
    crate::ui::kit::fit::keep_within(
        y,
        plot.top() + PILL_HEIGHT / 2.0,
        plot.bottom() - PILL_HEIGHT / 2.0,
    )
}

// MARK: Card state

/// What a chart card needs to draw its paper-trading controls, and what the user did to them.
/// The workspace fills the inputs each frame and drains `actions` and `quick_trade` afterwards;
/// the default (nothing enabled) draws nothing.
#[derive(Default)]
pub struct PaperCardState {
    /// In: show the SELL / BUY pills in the card header (a paper account exists).
    pub trading_enabled: bool,
    /// In: the size a header pill orders, as the pills write it (`1K`); empty hides it.
    pub order_size: String,
    /// In: draw the position and order markers ("show trading on charts").
    pub show_markers: bool,
    /// In: this card's open positions with their unrealized P&L.
    pub positions: Vec<(PaperPosition, f64)>,
    /// In: this card's working orders.
    pub orders: Vec<PaperOrder>,
    pub currency: PaperCurrency,
    /// In: how Settings ▸ Trading wants positions and orders drawn.
    pub prefs: ChartTradingPrefs,
    /// Out: marker actions from the last frame.
    pub actions: Vec<PaperOverlayAction>,
    /// Out: the marker right-clicked in the last frame.
    pub menu: Option<MarkerMenu>,
}

impl PaperCardState {
    /// Draws the markers when they are on and there is something to mark, and returns what the
    /// user did to them and the marker they right-clicked, if any.
    pub(in crate::ui) fn show_markers(
        &self,
        ui: &mut egui::Ui,
        plot: Rect,
        scale: &PriceScale,
    ) -> (Vec<PaperOverlayAction>, Option<MarkerMenu>) {
        if !self.show_markers
            || !self.prefs.positions_and_orders
            || (self.positions.is_empty() && self.orders.is_empty())
        {
            return (Vec::new(), None);
        }
        let positions: Vec<OverlayPosition> = self
            .positions
            .iter()
            .map(|(position, unrealized_pnl)| OverlayPosition {
                position,
                unrealized_pnl: *unrealized_pnl,
            })
            .collect();
        let input = PaperOverlayInput {
            positions: &positions,
            orders: &self.orders,
            currency: self.currency,
            prefs: self.prefs,
        };
        show(ui, plot, scale, &input)
    }

    /// What a snapshot of the chart shows of the account: the markers, when the chart shows them.
    pub(in crate::ui) fn paint_markers(
        &self,
        painter: &egui::Painter,
        plot: Rect,
        scale: &PriceScale,
        text_color: Color32,
    ) {
        if !self.show_markers
            || !self.prefs.positions_and_orders
            || (self.positions.is_empty() && self.orders.is_empty())
        {
            return;
        }
        let positions: Vec<OverlayPosition> = self
            .positions
            .iter()
            .map(|(position, unrealized_pnl)| OverlayPosition {
                position,
                unrealized_pnl: *unrealized_pnl,
            })
            .collect();
        let input = PaperOverlayInput {
            positions: &positions,
            orders: &self.orders,
            currency: self.currency,
            prefs: self.prefs,
        };
        paint_markers(painter, plot, scale, &input, text_color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::paper::{PaperInstrument, PaperOrderStatus};
    use degenview_market_core::DataSource;

    fn instrument() -> PaperInstrument {
        let mut instrument = PaperInstrument::chart("BTCUSDT", "BTC/USDT", DataSource::Binance);
        instrument.tick_size = 0.01;
        instrument.quantity_increment = 0.001;
        instrument
    }

    fn order(kind: PaperOrderType, role: PaperOrderRole) -> PaperOrder {
        PaperOrder {
            id: 9,
            account_id: 1,
            instrument: instrument(),
            side: PaperOrderSide::Buy,
            kind,
            original_quantity: 1.5,
            filled_quantity: 0.5,
            average_fill_price: None,
            limit_price: Some(95.0),
            stop_price: Some(110.0),
            time_in_force: Default::default(),
            status: Default::default(),
            role,
            parent_order_id: None,
            oco_group_id: None,
            stop_triggered: false,
            reserved_margin: 0.0,
            rejection_reason: None,
            created_at: 0,
            updated_at: 0,
        }
    }

    fn scale() -> PriceScale {
        PriceScale::linear(0.0, 200.0, 0.0, 200.0)
    }

    #[test]
    fn markers_sit_at_the_price_the_order_rests_at() {
        let mut stop_limit = order(PaperOrderType::StopLimit, PaperOrderRole::Entry);
        assert_eq!(
            marker_price(&order(PaperOrderType::Limit, PaperOrderRole::Entry)),
            Some(95.0)
        );
        assert_eq!(
            marker_price(&order(PaperOrderType::Stop, PaperOrderRole::Entry)),
            Some(110.0)
        );
        assert_eq!(
            marker_price(&stop_limit),
            Some(110.0),
            "waiting on its trigger"
        );
        stop_limit.stop_triggered = true;
        assert_eq!(
            marker_price(&stop_limit),
            Some(95.0),
            "triggered: now a limit"
        );
        assert_eq!(
            marker_price(&order(PaperOrderType::Market, PaperOrderRole::Entry)),
            None
        );
    }

    #[test]
    fn order_pills_name_the_role_and_remaining_size() {
        let limit = order_pill(&order(PaperOrderType::Limit, PaperOrderRole::Entry), 95.0);
        assert_eq!(limit.tag, "LMT");
        assert_eq!(limit.text, "BUY 1 @ 95");
        assert_eq!(limit.close_label, "Cancel paper buy limit order at 95");
        assert_eq!(limit.pnl, None);
        let take_profit = order_pill(
            &order(PaperOrderType::Limit, PaperOrderRole::TakeProfit),
            120.0,
        );
        assert_eq!(take_profit.tag, "TP");
        assert_eq!(take_profit.tint, theme::UP);
        let stop_loss = order_pill(&order(PaperOrderType::Stop, PaperOrderRole::StopLoss), 90.0);
        assert_eq!(
            (stop_loss.tag.as_str(), stop_loss.tint),
            ("SL", theme::DOWN)
        );
    }

    #[test]
    fn entry_stops_are_orange_and_limits_use_the_accent() {
        assert_eq!(
            order_tint(&order(PaperOrderType::Stop, PaperOrderRole::Entry)),
            theme::REPLAY
        );
        assert_eq!(
            order_tint(&order(PaperOrderType::StopLimit, PaperOrderRole::Entry)),
            theme::REPLAY
        );
        assert_eq!(
            order_tint(&order(PaperOrderType::Limit, PaperOrderRole::Entry)),
            theme::ACCENT
        );
    }

    #[test]
    fn position_pills_show_size_entry_and_pnl() {
        let position = PaperPosition {
            account_id: 1,
            instrument: instrument(),
            signed_quantity: -2.0,
            average_entry_price: 100.0,
            realized_gross_pnl: 0.0,
            commissions: 0.0,
            opened_at: 0,
            updated_at: 0,
        };
        let pill = position_pill(&position, 12.5, PaperCurrency::Usd);
        assert_eq!(pill.tag, "SHORT");
        assert_eq!(pill.tint, theme::DOWN);
        assert_eq!(pill.text, "2 @ 100");
        assert_eq!(pill.pnl, Some(("+$12.50".to_owned(), theme::UP)));
        assert_eq!(pill.close_label, "Close paper short position, 2");
        let loss = position_pill(&position, -3.0, PaperCurrency::Usd);
        assert_eq!(loss.pnl, Some(("-$3.00".to_owned(), theme::DOWN)));
    }

    #[test]
    fn a_dropped_order_lands_on_the_tick_under_the_pointer() {
        let order = order(PaperOrderType::Limit, PaperOrderRole::Entry);
        let scale = scale();
        assert_eq!(dropped_price(&scale, 100.0, &order), Some(100.0));
        assert_eq!(
            dropped_price(&scale, 99.996, &order),
            Some(100.0),
            "snapped to a tick"
        );
        assert_eq!(
            dropped_price(&scale, 200.0, &order),
            None,
            "the bottom edge is price zero"
        );
    }

    #[test]
    fn marker_drags_are_clamped_inside_the_plot() {
        let plot = Rect::from_min_max(Pos2::new(20.0, 40.0), Pos2::new(220.0, 240.0));
        assert_eq!(clamped_marker_y(plot, -100.0), 50.0);
        assert_eq!(clamped_marker_y(plot, 120.0), 120.0);
        assert_eq!(clamped_marker_y(plot, 900.0), 230.0);
    }

    #[test]
    fn an_unconfigured_card_draws_nothing() {
        let state = PaperCardState::default();
        assert!(!state.trading_enabled && !state.show_markers);
        assert!(state.positions.is_empty() && state.orders.is_empty() && state.actions.is_empty());
    }

    #[test]
    fn the_quick_trade_tooltip_names_the_side_and_price() {
        assert_eq!(
            quick_trade_help(PaperOrderSide::Buy, "67,432.19"),
            "Buy 67,432.19 — places a market order at the size shown"
        );
    }

    /// Draws the pills at the right end of a right-to-left row, the way a card header does, and
    /// returns the pills' block, the side clicked and the cursor the frame asked for.
    fn header_row(
        screen: &mut crate::ui::render_tests::Screen,
        price_text: &str,
        events: Vec<egui::Event>,
    ) -> (Rect, Option<PaperOrderSide>, egui::CursorIcon) {
        let mut block = Rect::NOTHING;
        let mut clicked = None;
        let output = screen.run(events, |ui| {
            crate::ui::theme::sync(ui.ctx());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                let drawn = ui.scope(|ui| quick_trade_buttons(ui, price_text, "1K"));
                block = drawn.response.rect;
                clicked = match drawn.inner {
                    Some(QuickTrade::Side(side)) => Some(side),
                    _ => None,
                };
            });
        });
        (block, clicked, output.platform_output.cursor_icon)
    }

    fn press(at: Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn sell_is_the_left_pill_and_buy_the_right_even_in_a_right_to_left_row() {
        let mut screen = crate::ui::render_tests::Screen::new(Vec2::new(600.0, 100.0));
        header_row(&mut screen, "64,348", vec![]);
        let (block, _, _) = header_row(&mut screen, "64,348", vec![]);
        for (x, side) in [
            (block.left() + 10.0, PaperOrderSide::Sell),
            (block.right() - 10.0, PaperOrderSide::Buy),
        ] {
            let at = Pos2::new(x, block.center().y);
            header_row(&mut screen, "64,348", vec![egui::Event::PointerMoved(at)]);
            header_row(&mut screen, "64,348", vec![press(at, true)]);
            let (_, clicked, _) = header_row(&mut screen, "64,348", vec![press(at, false)]);
            assert_eq!(clicked, Some(side), "a click at x = {x}");
        }
    }

    #[test]
    fn the_pills_show_a_pointing_hand() {
        let mut screen = crate::ui::render_tests::Screen::new(Vec2::new(600.0, 100.0));
        header_row(&mut screen, "64,348", vec![]);
        let (block, _, _) = header_row(&mut screen, "64,348", vec![]);
        let at = block.center();
        header_row(&mut screen, "64,348", vec![egui::Event::PointerMoved(at)]);
        let (_, _, cursor) = header_row(&mut screen, "64,348", vec![]);
        assert_eq!(cursor, egui::CursorIcon::PointingHand);
    }

    #[test]
    fn the_pills_take_exactly_the_width_they_report() {
        let mut screen = crate::ui::render_tests::Screen::new(Vec2::new(600.0, 100.0));
        let mut reported = 0.0;
        screen.run(vec![], |ui| {
            reported = quick_trade_width(ui, "64,348", "1K");
        });
        let (block, _, _) = header_row(&mut screen, "64,348", vec![]);
        assert!((block.width() - reported).abs() < 0.5);
        assert_eq!(block.height(), QUICK_TRADE_HEIGHT);
    }

    #[test]
    fn the_width_grows_with_the_price() {
        let mut screen = crate::ui::render_tests::Screen::new(Vec2::new(600.0, 100.0));
        let mut widths = Vec::new();
        screen.run(vec![], |ui| {
            for price in ["0.54", "64,348", "64,348.12", "1,234,567.891"] {
                widths.push(quick_trade_width(ui, price, "1K"));
            }
        });
        assert!(
            widths.windows(2).all(|pair| pair[0] < pair[1]),
            "{widths:?}"
        );
    }

    fn bracket(role: PaperOrderRole, price: f64) -> PaperOrder {
        let mut bracket = order(PaperOrderType::Limit, role);
        bracket.side = PaperOrderSide::Sell;
        bracket.filled_quantity = 0.0;
        bracket.limit_price = Some(price);
        bracket.stop_price = Some(price);
        if role == PaperOrderRole::StopLoss {
            bracket.kind = PaperOrderType::Stop;
        }
        bracket.status = PaperOrderStatus::Working;
        bracket.id = if role == PaperOrderRole::TakeProfit {
            21
        } else {
            22
        };
        bracket
    }

    fn card(orders: Vec<PaperOrder>) -> PaperCardState {
        PaperCardState {
            show_markers: true,
            positions: vec![(position(1.5, 100.0), 4.0)],
            orders,
            currency: PaperCurrency::Usd,
            prefs: ChartTradingPrefs {
                controls: ControlsVisibility::Always,
                ..ChartTradingPrefs::default()
            },
            ..PaperCardState::default()
        }
    }

    fn plot() -> Rect {
        Rect::from_min_size(Pos2::ZERO, Vec2::new(700.0, 200.0))
    }

    /// Where the chip for `role` sits on the long position of [`card`].
    fn chip_center(
        screen: &mut crate::ui::render_tests::Screen,
        state: &PaperCardState,
        role: PaperOrderRole,
    ) -> Pos2 {
        let mut center = Pos2::ZERO;
        screen.run(vec![], |ui| {
            theme::sync(ui.ctx());
            let painter = ui.painter().clone();
            center = chip_center_with(&painter, state, role);
        });
        center
    }

    fn chip_center_with(
        painter: &egui::Painter,
        state: &PaperCardState,
        role: PaperOrderRole,
    ) -> Pos2 {
        let entry = OverlayPosition {
            position: &state.positions[0].0,
            unrealized_pnl: state.positions[0].1,
        };
        let input = PaperOverlayInput {
            positions: &[],
            orders: &[],
            currency: state.currency,
            prefs: state.prefs,
        };
        let line = position_layout(painter, plot(), scale().y(100.0), &entry, &input);
        chip_rect(line.label, role).center()
    }

    /// Drags the chip for `role` from its place to `to`, and returns what the overlay asked for
    /// when the button went up.
    fn drag_chip(
        state: &PaperCardState,
        role: PaperOrderRole,
        to: Pos2,
        escape: bool,
    ) -> Vec<PaperOverlayAction> {
        let mut screen = crate::ui::render_tests::Screen::new(Vec2::new(700.0, 200.0));
        let from = chip_center(&mut screen, state, role);
        let mut run = |events: Vec<egui::Event>| {
            let mut actions = Vec::new();
            screen.run(events, |ui| {
                theme::sync(ui.ctx());
                actions = state.show_markers(ui, plot(), &scale()).0;
            });
            actions
        };
        run(vec![]);
        run(vec![egui::Event::PointerMoved(from)]);
        run(vec![press(from, true)]);
        run(vec![egui::Event::PointerMoved(from + Vec2::new(0.0, -6.0))]);
        run(vec![egui::Event::PointerMoved(to)]);
        run(vec![]);
        if escape {
            run(vec![egui::Event::Key {
                key: egui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]);
        }
        let mut actions = run(vec![press(to, false)]);
        actions.extend(run(vec![]));
        actions
    }

    #[test]
    fn dragging_a_chip_asks_to_protect_at_the_price_under_the_pointer() {
        let state = card(vec![]);
        let to = Pos2::new(300.0, scale().y(120.004));
        let actions = drag_chip(&state, PaperOrderRole::TakeProfit, to, false);
        assert!(
            matches!(
                actions.as_slice(),
                [PaperOverlayAction::Protect { role: PaperOrderRole::TakeProfit, price, .. }]
                    if (*price - 120.0).abs() < 0.011
            ),
            "{actions:?}"
        );
    }

    #[test]
    fn escape_drops_a_chip_drag_and_an_existing_protection_hides_its_chip() {
        let to = Pos2::new(300.0, scale().y(120.0));
        let state = card(vec![]);
        assert!(drag_chip(&state, PaperOrderRole::TakeProfit, to, true).is_empty());
        let protected = card(vec![bracket(PaperOrderRole::TakeProfit, 150.0)]);
        assert!(
            protection_order(
                &PaperOverlayInput {
                    positions: &[],
                    orders: &protected.orders,
                    currency: PaperCurrency::Usd,
                    prefs: protected.prefs,
                },
                &protected.positions[0].0,
                PaperOrderRole::TakeProfit
            )
            .is_some()
        );
        let actions = drag_chip(&protected, PaperOrderRole::TakeProfit, to, false);
        assert!(actions.is_empty(), "{actions:?}");
    }

    #[test]
    fn a_bracket_line_cancels_and_moves_through_the_existing_actions() {
        let state = card(vec![bracket(PaperOrderRole::TakeProfit, 130.0)]);
        let mut screen = crate::ui::render_tests::Screen::new(Vec2::new(700.0, 200.0));
        let y = scale().y(130.0);
        let mut cancel = Pos2::ZERO;
        screen.run(vec![], |ui| {
            theme::sync(ui.ctx());
            let style = MarkerStyle::from_prefs(&state.prefs);
            let order = &state.orders[0];
            let entry = OverlayPosition {
                position: &state.positions[0].0,
                unrealized_pnl: 4.0,
            };
            let input = PaperOverlayInput {
                positions: std::slice::from_ref(&entry),
                orders: &state.orders,
                currency: state.currency,
                prefs: state.prefs,
            };
            let line = bracket_layout(
                &ui.painter().clone(),
                plot(),
                y,
                theme::UP,
                fmt::quantity(order.remaining_quantity(), &order.instrument),
                bracket_pnl(Some(&entry), 130.0, &input),
                style,
            );
            cancel = line.cancel.center();
        });
        let mut run = |events: Vec<egui::Event>| {
            let mut actions = Vec::new();
            screen.run(events, |ui| {
                theme::sync(ui.ctx());
                actions = state.show_markers(ui, plot(), &scale()).0;
            });
            actions
        };
        run(vec![]);
        run(vec![egui::Event::PointerMoved(cancel)]);
        run(vec![press(cancel, true)]);
        let mut actions = run(vec![press(cancel, false)]);
        actions.extend(run(vec![]));
        assert!(
            actions.contains(&PaperOverlayAction::CancelOrder(21)),
            "{actions:?}"
        );
    }

    fn position(signed_quantity: f64, entry: f64) -> PaperPosition {
        PaperPosition {
            account_id: 1,
            instrument: instrument(),
            signed_quantity,
            average_entry_price: entry,
            realized_gross_pnl: 0.0,
            commissions: 0.0,
            opened_at: 0,
            updated_at: 0,
        }
    }

    /// Pictures of the position line: a long and a short, with the pointer away and on the line,
    /// at each alignment. Compare with the TradingView position line.
    #[test]
    #[ignore = "writes pictures"]
    fn gallery_of_chart_trading() {
        use crate::ui::render_tests::Screen;
        let _restore = theme::RestoreDefaultTheme;
        let long = position(1.5, 100.0);
        let mut short = position(-2.0, 140.0);
        short.instrument = PaperInstrument::chart("ETHUSDT", "ETH/USDT", DataSource::Binance);
        let plot = Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(700.0, 200.0));
        for alignment in Alignment::ALL {
            for hovered in [false, true] {
                let mut screen = Screen::new(Vec2::new(700.0, 200.0));
                let mut state = PaperCardState {
                    show_markers: true,
                    positions: vec![(long.clone(), 4.0), (short.clone(), -12.5)],
                    prefs: ChartTradingPrefs {
                        alignment,
                        controls: if hovered {
                            ControlsVisibility::OnHover
                        } else {
                            ControlsVisibility::Always
                        },
                        ..ChartTradingPrefs::default()
                    },
                    ..PaperCardState::default()
                };
                state.currency = PaperCurrency::Usd;
                let at = Pos2::new(350.0, 100.0);
                let mut output = None;
                for _ in 0..3 {
                    let events = if hovered {
                        vec![egui::Event::PointerMoved(at)]
                    } else {
                        vec![]
                    };
                    output = Some(screen.run(events, |ui| {
                        theme::sync(ui.ctx());
                        let _ = state.show_markers(ui, plot, &scale());
                    }));
                }
                screen.save(
                    &format!("paper-position-{}-{}", alignment.title(), hovered),
                    output.unwrap(),
                );
            }
        }
    }

    /// Pictures of a position with its take profit and stop loss lines, and of a chip being
    /// pointed at. Compare with the TradingView brackets.
    #[test]
    #[ignore = "writes pictures"]
    fn gallery_of_brackets() {
        use crate::ui::render_tests::Screen;
        let _restore = theme::RestoreDefaultTheme;
        for (name, orders, hover) in [
            (
                "both",
                vec![
                    bracket(PaperOrderRole::TakeProfit, 140.0),
                    bracket(PaperOrderRole::StopLoss, 70.0),
                ],
                None,
            ),
            ("tp-chip", vec![], Some(PaperOrderRole::TakeProfit)),
            ("sl-chip", vec![], Some(PaperOrderRole::StopLoss)),
        ] {
            let mut screen = Screen::new(Vec2::new(700.0, 200.0));
            let state = card(orders);
            let at = hover.map(|role| chip_center(&mut screen, &state, role));
            let mut output = None;
            for _ in 0..4 {
                let events = at.map(egui::Event::PointerMoved).into_iter().collect();
                output = Some(screen.run(events, |ui| {
                    theme::sync(ui.ctx());
                    let _ = state.show_markers(ui, plot(), &scale());
                }));
            }
            screen.save(&format!("paper-brackets-{name}"), output.unwrap());
        }
    }
}
