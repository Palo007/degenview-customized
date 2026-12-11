//! The Data sources page: one switch per market data source. A source that is off leaves the
//! symbol picker and the portfolio asset picker and is never searched; charts already open on it
//! keep drawing. The Alpaca and CoinMarketCap pages, where their keys are entered, are separate.

use crate::ui::settings::window::{SettingsAction, card, section};
use crate::ui::{kit, theme};
use degenview_market_core::DataSource;
use eframe::egui::{self, Vec2};

/// The sources as the page groups them, in the order it lists them. Every source is in one group.
pub const GROUPS: [(&str, &[DataSource]); 5] = [
    (
        "Crypto exchanges",
        &[
            DataSource::Binance,
            DataSource::BinanceUsdm,
            DataSource::Coinbase,
            DataSource::Okx,
            DataSource::Kraken,
            DataSource::Bybit,
            DataSource::Bitget,
            DataSource::KuCoin,
            DataSource::Gate,
            DataSource::Mexc,
            DataSource::Bitvavo,
            DataSource::Bitstamp,
            DataSource::Hyperliquid,
        ],
    ),
    ("Forex", &[DataSource::Tiingo, DataSource::Oanda]),
    (
        "Stocks",
        &[
            DataSource::Alpaca,
            DataSource::TradingView,
            DataSource::Yahoo,
        ],
    ),
    (
        "Prediction markets",
        &[DataSource::Polymarket, DataSource::Kalshi],
    ),
    (
        "Data aggregators",
        &[
            DataSource::CoinGecko,
            DataSource::DexScreener,
            DataSource::CoinMarketCap,
            DataSource::CryptoCap,
            DataSource::Biquote,
        ],
    ),
];

const LOGO: f32 = 20.0;

pub fn body(ui: &mut egui::Ui, actions: &mut Vec<SettingsAction>) {
    for (title, sources) in GROUPS {
        section(ui, title, None, |ui| {
            card(ui, |ui| {
                for (index, source) in sources.iter().enumerate() {
                    if index > 0 {
                        kit::divider(ui);
                    }
                    if let Some(enabled) = source_row(ui, *source) {
                        actions.push(SettingsAction::SetSourceEnabled(*source, enabled));
                    }
                }
            });
        });
    }
    ui.add(
        egui::Label::new(kit::text(
            "A source that is off is hidden from the pickers and never searched. Charts already open on it keep working.",
            kit::size::CAPTION + 0.5,
            kit::REGULAR,
            theme::text_secondary(),
        ))
        .wrap(),
    );
}

/// One source: its logo and name, and its switch at the right. Returns the new state when the
/// switch was flipped.
fn source_row(ui: &mut egui::Ui, source: DataSource) -> Option<bool> {
    let mut flipped = None;
    ui.horizontal(|ui| {
        ui.set_min_height(LOGO + 4.0);
        ui.spacing_mut().item_spacing = Vec2::new(10.0, 0.0);
        kit::source_logo::show(ui, source, LOGO);
        ui.label(kit::text(
            source.display_name(),
            kit::size::SUBHEADLINE + 1.0,
            kit::REGULAR,
            theme::text_primary(),
        ));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let mut enabled = source.is_enabled();
            if crate::ui::settings::card::switch(ui, &mut enabled) {
                flipped = Some(enabled);
            }
        });
    });
    flipped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_source_is_on_the_page_exactly_once() {
        let listed: Vec<DataSource> = GROUPS
            .iter()
            .flat_map(|(_, sources)| sources.iter().copied())
            .collect();
        // A formula is made of other sources, so it has no switch of its own.
        let provided = || {
            DataSource::ALL
                .into_iter()
                .filter(|s| *s != DataSource::Formula)
        };
        assert_eq!(listed.len(), provided().count());
        for source in provided() {
            assert_eq!(
                listed.iter().filter(|listed| **listed == source).count(),
                1,
                "{source:?}"
            );
        }
    }

    #[test]
    fn drawing_the_page_changes_nothing_with_sources_on_and_off() {
        use crate::ui::render_tests::Screen;
        let _theme = crate::ui::theme::RestoreDefaultTheme;
        DataSource::Kalshi.set_enabled(false);
        let mut screen = Screen::new(Vec2::new(616.0, 900.0));
        let mut actions = Vec::new();
        for _ in 0..3 {
            actions.clear();
            screen.run(Vec::new(), |ui| body(ui, &mut actions));
        }
        assert!(actions.is_empty());
        assert!(!DataSource::Kalshi.is_enabled());
    }
}
