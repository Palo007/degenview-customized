//! The cards under a Pine tool's row: what a compile found (each error with its line) and the
//! headline numbers of a backtest. Both are built from the card the model kept of the tool's
//! answer (see `model::copilot::pine`), so every number on them is one the tool returned.

use crate::model::copilot::pine::{Card, Compile, Report};
use crate::ui::icons::{self, Icon};
use crate::ui::{kit, theme};
use eframe::egui::{self, Margin, Ui};

/// The most error lines a compile card lists; the rest is a count.
const SHOWN: usize = 4;

pub(super) fn show(ui: &mut Ui, card: &Card) {
    egui::Frame::new()
        .fill(theme::with_alpha(theme::text_primary(), 0.04))
        .stroke(egui::Stroke::new(1.0, kit::hairline()))
        .corner_radius(6.0)
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            match card {
                Card::Compile(compile) => compile_card(ui, compile),
                Card::Report(report) => report_card(ui, report),
            }
        });
}

/// "Compiled with no errors" or "Compile failed: 2 errors, 1 warning".
pub(super) fn compile_headline(compile: &Compile) -> String {
    let count = |n: u64, word: &str| format!("{n} {word}{}", if n == 1 { "" } else { "s" });
    if compile.success {
        if compile.warnings == 0 {
            "Compiled with no errors".to_owned()
        } else {
            format!("Compiled with {}", count(compile.warnings, "warning"))
        }
    } else {
        format!(
            "Compile failed: {}, {}",
            count(compile.errors, "error"),
            count(compile.warnings, "warning")
        )
    }
}

fn compile_card(ui: &mut Ui, compile: &Compile) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if compile.success {
            icons::inline(ui, Icon::Check, 12.0, kit::GREEN);
        } else {
            icons::inline(ui, Icon::Xmark, 12.0, kit::RED);
        }
        ui.label(kit::text(
            compile_headline(compile),
            kit::size::SUBHEADLINE,
            kit::SEMIBOLD,
            theme::text_primary(),
        ));
    });
    // Errors first: they are what has to be fixed.
    let mut items: Vec<_> = compile.items.iter().collect();
    items.sort_by_key(|item| !item.error);
    for item in items.iter().take(SHOWN) {
        let place = format!("Line {}:{}", item.line, item.column);
        let color = if item.error {
            kit::RED
        } else {
            theme::text_secondary()
        };
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(kit::text(
                place,
                kit::size::CAPTION + 1.0,
                kit::REGULAR,
                color,
            ));
            ui.add(
                egui::Label::new(kit::text(
                    &item.message,
                    kit::size::SUBHEADLINE,
                    kit::REGULAR,
                    theme::text_secondary(),
                ))
                .wrap(),
            );
        });
    }
    let hidden = (compile.errors + compile.warnings).saturating_sub(SHOWN as u64);
    if hidden > 0 && compile.items.len() >= SHOWN {
        ui.label(kit::text(
            format!("and {hidden} more"),
            kit::size::CAPTION + 1.0,
            kit::REGULAR,
            theme::text_tertiary(),
        ));
    }
}

/// The five headline numbers, as label and value; a number the report did not give reads "n/a".
pub(super) fn report_stats(report: &Report) -> Vec<(&'static str, String)> {
    let number = |value: Option<f64>, format: fn(f64) -> String| {
        value.map_or_else(|| "n/a".to_owned(), format)
    };
    vec![
        ("Net profit", number(report.net_profit, signed)),
        (
            "Profit factor",
            number(report.profit_factor, |v| format!("{v:.2}")),
        ),
        ("Max drawdown", number(report.max_drawdown, grouped)),
        (
            "Trades",
            report
                .closed_trades
                .map_or_else(|| "n/a".to_owned(), |n| n.to_string()),
        ),
        (
            "Win rate",
            number(report.win_rate, |v| format!("{:.0}%", v * 100.0)),
        ),
    ]
}

/// The script, market and timeframe the report was made for: "SMA cross, BTCUSDT, 1d".
pub(super) fn report_subject(report: &Report) -> String {
    [&report.script, &report.market, &report.timeframe]
        .into_iter()
        .flatten()
        .cloned()
        .collect::<Vec<_>>()
        .join(", ")
}

fn report_card(ui: &mut Ui, report: &Report) {
    if !report.available {
        let reason = report
            .reason
            .as_deref()
            .unwrap_or("The chart has no report yet");
        ui.label(kit::text(
            reason,
            kit::size::SUBHEADLINE,
            kit::REGULAR,
            theme::text_secondary(),
        ));
        return;
    }
    let subject = report_subject(report);
    if !subject.is_empty() {
        ui.label(kit::text(
            subject,
            kit::size::SUBHEADLINE,
            kit::SEMIBOLD,
            theme::text_primary(),
        ));
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(18.0, 6.0);
        for (index, (label, value)) in report_stats(report).into_iter().enumerate() {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(kit::text(
                    label,
                    kit::size::CAPTION + 0.5,
                    kit::REGULAR,
                    theme::text_tertiary(),
                ));
                // Net profit is the one number that carries a state, so it is the one in colour.
                let color = match (index, report.net_profit) {
                    (0, Some(profit)) if profit > 0.0 => kit::GREEN,
                    (0, Some(profit)) if profit < 0.0 => kit::RED,
                    _ => theme::text_primary(),
                };
                ui.label(kit::text(value, kit::size::BODY, kit::SEMIBOLD, color));
            });
        }
    });
}

/// 1234.5 as "1,234.50".
fn grouped(value: f64) -> String {
    let text = format!("{:.2}", value.abs());
    let (whole, fraction) = text.split_once('.').unwrap_or((&text, "00"));
    let mut out = String::new();
    for (index, digit) in whole.chars().enumerate() {
        if index > 0 && (whole.len() - index) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    let sign = if value < 0.0 { "-" } else { "" };
    format!("{sign}{out}.{fraction}")
}

/// 1234.5 as "+1,234.50".
fn signed(value: f64) -> String {
    if value > 0.0 {
        format!("+{}", grouped(value))
    } else {
        grouped(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::copilot::pine::Diagnostic;

    fn report() -> Report {
        Report {
            available: true,
            reason: None,
            script: Some("SMA cross".into()),
            market: Some("BTCUSDT".into()),
            timeframe: Some("1d".into()),
            net_profit: Some(-1234.5),
            profit_factor: Some(0.8),
            max_drawdown: Some(5000.0),
            closed_trades: Some(17),
            win_rate: Some(0.412),
        }
    }

    #[test]
    fn the_report_card_has_the_five_headline_numbers() {
        assert_eq!(
            report_stats(&report()),
            vec![
                ("Net profit", "-1,234.50".to_owned()),
                ("Profit factor", "0.80".to_owned()),
                ("Max drawdown", "5,000.00".to_owned()),
                ("Trades", "17".to_owned()),
                ("Win rate", "41%".to_owned()),
            ]
        );
        assert_eq!(report_subject(&report()), "SMA cross, BTCUSDT, 1d");
        let gap = Report {
            net_profit: None,
            win_rate: None,
            ..report()
        };
        assert_eq!(report_stats(&gap)[0].1, "n/a");
        assert_eq!(report_stats(&gap)[4].1, "n/a");
        assert_eq!(signed(12.0), "+12.00");
        assert_eq!(grouped(999.999), "1,000.00");
    }

    #[test]
    fn the_compile_card_counts_errors_and_warnings() {
        let item = |error| Diagnostic {
            error,
            code: "PINE0001".into(),
            message: "m".into(),
            line: 1,
            column: 1,
        };
        let mut compile = Compile {
            success: false,
            errors: 1,
            warnings: 2,
            items: vec![item(true)],
        };
        assert_eq!(
            compile_headline(&compile),
            "Compile failed: 1 error, 2 warnings"
        );
        compile.success = true;
        compile.errors = 0;
        assert_eq!(compile_headline(&compile), "Compiled with 2 warnings");
        compile.warnings = 0;
        assert_eq!(compile_headline(&compile), "Compiled with no errors");
    }
}
