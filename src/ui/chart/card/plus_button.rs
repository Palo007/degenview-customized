//! The "+" button the crosshair carries on the price axis side of the plot.
//!
//! The crosshair paints nothing clickable, so the card keeps where the button would be
//! ([`PlusButton`], set while the crosshair is drawn) and registers it after the plot's own
//! sense: a widget registered later wins the pointer, so a press on it never pans, draws or
//! selects. A click asks the workspace to open the button's menu (alert, orders, a line) at the price
//! the button was at; price and time travel in the request, so they never depend on where the
//! pointer wanders afterwards, and nothing freezes the crosshair.

use super::*;
use crate::ui::icons::{self, Icon};

/// Side of the hit area, in points.
const SIDE: f32 = 20.0;
/// How far left of the plot's right edge the button's centre sits.
const INSET: f32 = 12.0;

/// Where the button is this frame and the crosshair price and time it stands for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PlusButton {
    pub rect: Rect,
    pub price: f64,
    pub time_ms: Option<i64>,
}

impl PlusButton {
    /// The button on the crosshair line `y` of `plot`.
    pub(super) fn at(plot: Rect, y: f32, crosshair: &CrosshairInfo) -> Self {
        Self {
            rect: Rect::from_center_size(Pos2::new(plot.right() - INSET, y), Vec2::splat(SIDE)),
            price: match crosshair.level {
                Some(HoverLevel::Price(price)) => price,
                _ => f64::NAN,
            },
            time_ms: crosshair.time.map(|period| period.from),
        }
    }

    /// The request a click on the button makes.
    pub(super) fn request(&self) -> ContextRequest {
        ContextRequest {
            at: self.rect.center_bottom(),
            time_ms: self.time_ms,
            price: self.price.is_finite().then_some(self.price),
            target: chart::context::Target::PlusButton,
        }
    }
}

impl ChartCard {
    /// Registers and paints the button, after the plot's sense so it wins the pointer. Returns
    /// the menu request when it was clicked.
    pub(super) fn show_plus_button(
        &self,
        ui: &mut egui::Ui,
        painter: &egui::Painter,
        button: PlusButton,
        chart_id: u64,
    ) -> Option<ContextRequest> {
        let tip = match button.price.is_finite().then_some(button.price) {
            Some(price) => format!(
                "Actions at {}",
                self.appearance.price_format().format(price)
            ),
            None => "Actions".to_owned(),
        };
        let response = ui
            .interact(
                button.rect,
                ui.scope_id().with(("plus-button", chart_id)),
                Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(tip);
        let color = if response.hovered() {
            painter.rect_filled(
                button.rect.shrink(1.0),
                4.0,
                crate::ui::kit::primary(if response.is_pointer_button_down_on() {
                    0.12
                } else {
                    0.07
                }),
            );
            theme::text_primary()
        } else {
            theme::text_secondary()
        };
        icons::paint(
            painter,
            Rect::from_center_size(button.rect.center(), Vec2::splat(14.0)),
            Icon::Plus,
            color,
        );
        response.clicked().then(|| button.request())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_asks_for_the_menu_at_the_crosshair_price() {
        let plot = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(400.0, 300.0));
        let crosshair = CrosshairInfo {
            frozen: false,
            owner_id: 1,
            x_fraction: 0.5,
            time: Some(crate::model::chart::sync::BarPeriod {
                from: 1_700_000_000_000,
                until: 1_700_000_060_000,
                dated: false,
                opens: 1_700_000_000_000,
            }),
            level: Some(HoverLevel::Price(118_151.0)),
        };
        let button = PlusButton::at(plot, 120.0, &crosshair);
        assert_eq!(button.rect.center(), Pos2::new(388.0, 120.0));
        let request = button.request();
        assert_eq!(request.price, Some(118_151.0));
        assert_eq!(request.time_ms, Some(1_700_000_000_000));
        assert_eq!(request.target, chart::context::Target::PlusButton);
    }
}
