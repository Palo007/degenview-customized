//! The Trading page: how orders and positions behave and look on charts. Every row saves as it is
//! changed (no Save bar); the page returns the whole new value through `SettingsAction`.

use crate::model::paper::prefs::PaperPrefs;
use crate::trading::prefs::{Alignment, ChartTradingPrefs, ControlsVisibility, PnlMode};
use crate::ui::icons::Icon;
use crate::ui::kit;
use crate::ui::settings::card;
use crate::ui::settings::window::{SettingsAction, section};
use eframe::egui::Ui;

const PICKER_WIDTH: f32 = 168.0;
const INDENT: f32 = 26.0;

pub fn body(
    ui: &mut Ui,
    chart: ChartTradingPrefs,
    paper: PaperPrefs,
    actions: &mut Vec<SettingsAction>,
) {
    let mut prefs = chart;
    let mut sound = paper;

    section(ui, "General", None, |ui| {
        switch_card(
            ui,
            Icon::ArrowLeftRight,
            "Buy/sell buttons",
            "Shows SELL and BUY buttons on the chart.",
            &mut prefs.buy_sell_buttons,
            true,
        );
        ui.add_space(8.0);
        switch_card(
            ui,
            Icon::Bolt,
            "One-click trading",
            "Paper trading: place, change and cancel orders from the chart without the ticket. Live orders follow each broker's confirmation settings.",
            &mut prefs.one_click,
            true,
        );
        ui.add_space(8.0);
        size_card(ui, &mut prefs.default_order_size);
        ui.add_space(8.0);
        replay_balance_card(ui, &mut sound.replay_balance);
        ui.add_space(8.0);
        switch_card(
            ui,
            Icon::SpeakerWave,
            "Execution sound",
            "Plays a sound when a paper order fills.",
            &mut sound.fill_sound,
            true,
        );
        ui.add_space(8.0);
        switch_card(
            ui,
            Icon::BellBadge,
            "Show only rejection notifications",
            "Live trading notices: only orders a broker rejected.",
            &mut prefs.rejections_only,
            true,
        );
    });

    ui.add_space(18.0);
    section(ui, "Appearance", None, |ui| {
        switch_card(
            ui,
            Icon::ChartUptrend,
            "Positions and orders",
            "Shows open positions and working orders as lines on the chart.",
            &mut prefs.positions_and_orders,
            true,
        );
        let lines = prefs.positions_and_orders;
        ui.add_space(8.0);
        indented(ui, |ui| {
            switch_card(
                ui,
                Icon::Undo,
                "Reverse position button",
                "Shows a button on the position line that reverses it.",
                &mut prefs.reverse_button,
                lines,
            );
            ui.add_space(8.0);
            let labels = titles(&ControlsVisibility::ALL.map(ControlsVisibility::title));
            let mut selected = index_of(&ControlsVisibility::ALL, prefs.controls);
            picker_card(
                ui,
                Icon::Sliders,
                "Trading controls",
                "When the buttons on a line are drawn.",
                &labels,
                &mut selected,
                lines,
            );
            prefs.controls = ControlsVisibility::ALL[selected];
        });
        ui.add_space(8.0);
        let mut pnl = prefs.pnl_shown();
        if switch_card(
            ui,
            Icon::Gauge,
            "Profit and loss value",
            "Shows the profit or loss on position and bracket lines.",
            &mut pnl,
            lines,
        ) {
            let mode = pnl.then_some(PnlMode::Money);
            prefs.pnl_positions = mode;
            prefs.pnl_brackets = mode;
        }
        ui.add_space(8.0);
        indented(ui, |ui| {
            pnl_card(ui, "Positions", &mut prefs.pnl_positions, lines);
            ui.add_space(8.0);
            pnl_card(ui, "Brackets", &mut prefs.pnl_brackets, lines);
        });
        ui.add_space(8.0);
        switch_card(
            ui,
            Icon::List,
            "Extended price lines",
            "Draws price lines across the entire chart width.",
            &mut prefs.extended_lines,
            lines,
        );
        ui.add_space(8.0);
        let labels = titles(&Alignment::ALL.map(Alignment::title));
        let mut selected = index_of(&Alignment::ALL, prefs.alignment);
        picker_card(
            ui,
            Icon::MacWindow,
            "Order and position alignment",
            "Where the labels of lines sit on the chart.",
            &labels,
            &mut selected,
            lines,
        );
        prefs.alignment = Alignment::ALL[selected];
    });

    if prefs != chart {
        actions.push(SettingsAction::SetChartTradingPrefs(prefs));
    }
    if sound != paper {
        actions.push(SettingsAction::SetPaperPrefs(sound));
    }
}

fn titles(titles: &[&str]) -> Vec<String> {
    titles.iter().map(|title| (*title).to_owned()).collect()
}

fn index_of<T: PartialEq + Copy>(all: &[T], value: T) -> usize {
    all.iter().position(|item| *item == value).unwrap_or(0)
}

fn indented(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
    ui.horizontal_top(|ui| {
        ui.add_space(INDENT);
        ui.vertical(|ui| body(ui));
    });
}

/// A card with a switch; dimmed and inert while `enabled` is false. Returns whether it changed.
fn switch_card(
    ui: &mut Ui,
    icon: Icon,
    title: &str,
    hint: &str,
    value: &mut bool,
    enabled: bool,
) -> bool {
    kit::dimmed(ui, enabled, |ui| {
        card::card(ui, icon, title, Some(hint), |ui| {
            card::switch_enabled(ui, value, enabled)
        })
    })
}

fn picker_card(
    ui: &mut Ui,
    icon: Icon,
    title: &str,
    hint: &str,
    labels: &[String],
    selected: &mut usize,
    enabled: bool,
) {
    kit::dimmed(ui, enabled, |ui| {
        card::card_reserving(ui, icon, title, Some(hint), PICKER_WIDTH + 24.0, |ui| {
            if let Some(index) = kit::menu_picker(ui, PICKER_WIDTH, labels, *selected, enabled) {
                *selected = index;
            }
        });
    });
}

/// "Default order size": the size a quick order from the chart uses on a market where none was
/// used before. The text is kept while it is typed; only a size that can be ordered is applied.
fn size_card(ui: &mut Ui, size: &mut f64) {
    let id = eframe::egui::Id::unique("trading-default-order-size");
    let mut text: String = ui
        .data(|data| data.get_temp(id))
        .unwrap_or_else(|| crate::trading::prefs::compact_size(*size).replace(['K', 'M'], ""));
    if *size >= 1_000.0 {
        text = format!("{size}");
    }
    card::card_reserving(
        ui,
        Icon::Gauge,
        "Default order size",
        Some(
            "The size of an order placed from the chart on a market where you have not ordered before. After that, the last size you used there.",
        ),
        PICKER_WIDTH + 24.0,
        |ui| {
            let response = kit::plain_field(
                ui,
                id.with("edit"),
                &mut text,
                "1",
                14.0,
                400.0,
                PICKER_WIDTH,
            );
            if response.changed()
                && let Ok(value) = text.trim().replace(',', "").parse::<f64>()
                && crate::trading::prefs::valid_size(value)
            {
                *size = value;
            }
        },
    );
    ui.data_mut(|data| data.insert_temp(id, text));
}

/// "Replay starting balance": what Bar Replay's own paper account starts with (USD). Applied as it
/// is typed and used at the next replay start or reset; the text is kept while it is typed.
fn replay_balance_card(ui: &mut Ui, balance: &mut f64) {
    let id = eframe::egui::Id::unique("trading-replay-balance");
    let mut text: String = ui
        .data(|data| data.get_temp(id))
        .unwrap_or_else(|| format!("{balance}"));
    card::card_reserving(
        ui,
        Icon::Gauge,
        "Replay starting balance",
        Some("Bar Replay trades on its own account, reset when the replay ends. In USD."),
        PICKER_WIDTH + 24.0,
        |ui| {
            let response = kit::plain_field(
                ui,
                id.with("edit"),
                &mut text,
                "100000",
                14.0,
                400.0,
                PICKER_WIDTH,
            );
            if response.changed() {
                apply_replay_balance(&text, balance);
            }
        },
    );
    ui.data_mut(|data| data.insert_temp(id, text));
}

/// Writes what was typed to the pref when it is a balance the account can start with.
fn apply_replay_balance(text: &str, balance: &mut f64) {
    if let Some(value) = parse_replay_balance(text) {
        *balance = value;
    }
}

/// A balance the replay account can start with: a finite number of at least 1.
fn parse_replay_balance(text: &str) -> Option<f64> {
    let value = text.trim().replace(',', "").parse::<f64>().ok()?;
    (value.is_finite() && value >= 1.0).then_some(value)
}

/// One of the two profit and loss rows: a check and the way the value is written.
fn pnl_card(ui: &mut Ui, title: &str, mode: &mut Option<PnlMode>, enabled: bool) {
    let labels = titles(&PnlMode::ALL.map(PnlMode::title));
    kit::dimmed(ui, enabled, |ui| {
        card::card_reserving(ui, Icon::Gauge, title, None, PICKER_WIDTH + 54.0, |ui| {
            let mut shown = mode.is_some();
            let selected = index_of(&PnlMode::ALL, mode.unwrap_or_default());
            let chosen = ui
                .horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    if kit::checkbox(ui, &mut shown).changed() {
                        *mode = shown.then_some(mode.unwrap_or_default());
                    }
                    kit::menu_picker(ui, PICKER_WIDTH, &labels, selected, shown && enabled)
                })
                .inner;
            if let (Some(index), Some(_)) = (chosen, *mode) {
                *mode = Some(PnlMode::ALL[index]);
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui;

    /// The page in both themes at the narrowest window; with `DEGENVIEW_GALLERY_DIR` set the
    /// pictures are written out to look at. A change comes back as one action with the whole value.
    #[test]
    fn the_page_draws_in_both_themes_and_reports_nothing_untouched() {
        use crate::ui::render_tests::{Screen, gallery_dir};
        use crate::ui::settings::window::{
            MIN_SIZE, SIDEBAR_WIDTH, SettingsSection, WINDOW_SIZE, page_shell,
        };
        use crate::ui::theme::AppTheme;
        let _theme = crate::ui::theme::RestoreDefaultTheme;
        for (name, app_theme) in [("dark", AppTheme::Dark), ("light", AppTheme::Light)] {
            for (size_name, size) in [
                (
                    "default",
                    egui::Vec2::new(WINDOW_SIZE.x - SIDEBAR_WIDTH, 1000.0),
                ),
                (
                    "narrow",
                    egui::Vec2::new(MIN_SIZE.x - SIDEBAR_WIDTH, 1300.0),
                ),
            ] {
                let mut screen = Screen::new(size);
                crate::ui::theme::apply(&screen.ctx, app_theme);
                let mut actions = Vec::new();
                let mut last = None;
                for _ in 0..3 {
                    last = Some(screen.run(Vec::new(), |ui| {
                        let mut page = ui.new_child(egui::UiBuilder::new().max_rect(ui.max_rect()));
                        page_shell(
                            &mut page,
                            SettingsSection::Trading,
                            "How orders and positions behave and look on charts.",
                            |ui| {
                                body(
                                    ui,
                                    ChartTradingPrefs::default(),
                                    PaperPrefs::default(),
                                    &mut actions,
                                )
                            },
                        );
                    }));
                }
                assert!(
                    actions.is_empty(),
                    "{name}: untouched page pushed {actions:?}"
                );
                if gallery_dir().is_some() {
                    screen.save(
                        &format!("settings-trading-{name}-{size_name}"),
                        last.expect("a frame"),
                    );
                }
            }
        }
    }

    #[test]
    fn editing_the_replay_balance_writes_the_prefs() {
        assert_eq!(parse_replay_balance(" 25,000 "), Some(25_000.0));
        assert_eq!(parse_replay_balance("0"), None);
        assert_eq!(parse_replay_balance("abc"), None);
        assert_eq!(parse_replay_balance("inf"), None);

        let mut prefs = PaperPrefs::default();
        apply_replay_balance("2500", &mut prefs.replay_balance);
        assert_eq!(prefs.replay_balance(), 2_500.0);
        apply_replay_balance("0", &mut prefs.replay_balance);
        assert_eq!(
            prefs.replay_balance(),
            2_500.0,
            "an unusable balance is not written"
        );
    }

    #[test]
    fn the_indices_match_the_lists() {
        assert_eq!(index_of(&Alignment::ALL, Alignment::Center), 1);
        assert_eq!(index_of(&PnlMode::ALL, PnlMode::Percent), 2);
    }
}
