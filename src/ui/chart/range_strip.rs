//! The strip of time-range buttons (1D to All) under a chart's plot, like TradingView's bottom bar.
//! It only draws and reports a click; the workspace sets the candle length and scrolls the chart.
//! Flat gray text: no button is kept selected, since a range stops being "the" view the moment
//! the chart is panned.

use crate::model::chart::range::TimeRange;
use crate::ui::theme;
use eframe::egui::{self, Align2, Id, Rect, Sense, Stroke, Ui, pos2, vec2};

/// The strip's height.
pub const HEIGHT: f32 = 24.0;
/// The shortest space for a chart and its strip together; a card with less has no strip.
pub const MIN_CARD_HEIGHT: f32 = 260.0;

const FONT_SIZE: f32 = 11.5;
const PADDING: f32 = 7.0;
const GAP: f32 = 2.0;
const INSET: f32 = 6.0;

/// Draws the buttons in `rect` (`HEIGHT` tall) and returns the one clicked. `salt` tells the
/// strips of different charts apart.
pub fn show(ui: &mut Ui, rect: Rect, salt: u64) -> Option<TimeRange> {
    let painter = ui.painter().clone();
    painter.hline(
        rect.x_range(),
        rect.top(),
        Stroke::new(1.0, theme::border()),
    );
    let font = egui::FontId::proportional(FONT_SIZE);
    let mut picked = None;
    let mut left = rect.left() + INSET;
    for range in TimeRange::BUTTONS {
        let width = painter
            .layout_no_wrap(
                range.label().to_owned(),
                font.clone(),
                theme::text_secondary(),
            )
            .size()
            .x
            + 2.0 * PADDING;
        let button = Rect::from_min_size(
            pos2(left, rect.center().y - (HEIGHT - 6.0) / 2.0),
            vec2(width, HEIGHT - 6.0),
        );
        left = button.right() + GAP;
        let response = ui
            .interact(
                button,
                Id::unique(("range_button", salt, range.label())),
                Sense::click(),
            )
            .on_hover_text(range.description())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let color = if response.hovered() {
            painter.rect_filled(button, 4.0, theme::surface_selected());
            theme::text_primary()
        } else {
            theme::text_secondary()
        };
        painter.text(
            button.center(),
            Align2::CENTER_CENTER,
            range.label(),
            font.clone(),
            color,
        );
        if response.clicked() {
            picked = Some(range);
        }
    }
    picked
}
