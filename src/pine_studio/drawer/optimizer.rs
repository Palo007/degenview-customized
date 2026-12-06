//! The Optimizer view of a strategy's Report tab: the search form, the Run / Cancel row with its
//! progress, and the notes under it. The heatmap and the results table are drawn by their own
//! modules, called from here. Everything is borrowed from `optimizer::View`; what the user asks for
//! comes back as `Action`s for the preview to carry out.

use super::tab_chrome as chrome;
use crate::i18n::tr;
use crate::pine::inputs::values::InputValues;
use crate::pine_studio::inputs;
use crate::pine_studio::optimizer::{Action, RunNote, View};
use crate::service::fx::day_key;
use crate::ui::kit::loading::LoadingIndicator;
use crate::ui::{kit, theme};
use eframe::egui::{self, Align, Layout, Ui};

/// Shown when the script has nothing the optimizer can vary.
const NO_INPUTS: &str = "This strategy has no number, true/false or list inputs to optimize.";

/// The reminder that a best past result may be luck.
const LUCK: &str = "Best past results can be luck: check the out-of-sample column and the Monte Carlo before trusting them.";

/// Draws the view. Returns what the user asked for this frame.
pub(super) fn show(ui: &mut Ui, view: &View) -> Vec<Action> {
    let mut actions = Vec::new();
    if view.schema.inputs.iter().all(|d| !d.id.starts_with("opt:")) {
        ui.label(kit::text(
            NO_INPUTS,
            kit::size::BODY,
            kit::REGULAR,
            theme::text_secondary(),
        ));
        return actions;
    }
    let edits = inputs::cards(ui, &view.schema, view.values, |_| true);
    if !edits.is_empty() {
        let mut next: InputValues = view.values.clone();
        for edit in edits {
            crate::pine::inputs::values::apply_edit(&mut next, &view.schema, edit);
        }
        if next != *view.values {
            actions.push(Action::Edit(next));
        }
    }
    ui.add_space(chrome::SECTION);
    run_row(ui, view, &mut actions);
    notes(ui, view);
    if let Some(heatmap) = &view.heatmap {
        actions.extend(super::optimizer_heatmap::show(
            ui,
            heatmap,
            view.axes,
            view.metric,
            view.selected,
        ));
    } else if !view.rows.is_empty() {
        ui.add_space(chrome::SECTION);
        ui.label(kit::text(
            "Pick exactly two inputs to see a heatmap.",
            kit::size::CAPTION,
            kit::REGULAR,
            theme::text_secondary(),
        ));
    }
    actions.extend(super::optimizer_results::show(ui, view));
    actions
}

fn run_row(ui: &mut Ui, view: &View, actions: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if view.running.is_some() {
                if kit::push_button(ui, None, "Cancel", true).clicked() {
                    actions.push(Action::Cancel);
                }
            } else {
                let blocked = match (&view.can_run, &view.estimate) {
                    (Err(reason), _) => Some((*reason).to_owned()),
                    (_, Err(message)) => Some(message.clone()),
                    _ => None,
                };
                let response = kit::push_button(ui, None, tr!("Run"), blocked.is_none());
                if let Some(reason) = &blocked {
                    response.on_disabled_hover_text(reason);
                } else if response.clicked() {
                    actions.push(Action::Run);
                }
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if let Some(progress) = view.running {
                    ui.add(LoadingIndicator::new().size(14.0));
                    ui.add(
                        egui::Label::new(kit::text(
                            running_text(progress.done, progress.total, progress.failed),
                            kit::size::CAPTION,
                            kit::REGULAR,
                            theme::text_secondary(),
                        ))
                        .truncate(),
                    );
                } else {
                    let (text, color) = match &view.estimate {
                        Ok((combinations, runs)) => {
                            (estimate_text(*combinations, *runs), theme::text_secondary())
                        }
                        Err(message) => (message.clone(), theme::DOWN),
                    };
                    ui.add(
                        egui::Label::new(kit::text(text, kit::size::CAPTION, kit::REGULAR, color))
                            .truncate(),
                    );
                }
            });
        });
    });
}

fn notes(ui: &mut Ui, view: &View) {
    match view.outcome {
        Some(Ok(note)) => chrome::footnote(ui, &run_note_text(note, view.rows.len())),
        Some(Err(message)) => {
            ui.add_space(6.0);
            ui.label(kit::text(
                message.as_str(),
                kit::size::CAPTION,
                kit::REGULAR,
                theme::DOWN,
            ));
        }
        None => {}
    }
    if view.stale && !view.rows.is_empty() {
        chrome::footnote(ui, "Run on an earlier version of the script");
    }
    if !view.rows.is_empty() {
        chrome::footnote(ui, LUCK);
    }
}

/// `12345` as `12,345`.
pub(super) fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn estimate_text(combinations: usize, runs: usize) -> String {
    tr!(
        "{combinations} combinations · {runs} runs",
        combinations = thousands(combinations),
        runs = thousands(runs)
    )
}

fn running_text(done: usize, total: usize, failed: usize) -> String {
    let mut text = format!("Running {} of {}", thousands(done), thousands(total));
    if failed > 0 {
        text.push_str(&format!(" \u{b7} {failed} failed"));
    }
    text
}

fn run_note_text(note: &RunNote, done: usize) -> String {
    if note.cancelled {
        return format!(
            "Cancelled after {} of {}",
            thousands(done),
            thousands(note.total)
        );
    }
    let mut parts = vec![format!(
        "{} combinations in {} s",
        thousands(note.total),
        note.elapsed.as_secs().max(1)
    )];
    if let Some(cut) = note.cut_time {
        parts.push(format!("in-sample to {}", day_key(cut)));
    }
    if note.failed > 0 {
        parts.push(format!("{} failed", note.failed));
    }
    parts.join(" \u{b7} ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn numbers_get_separators() {
        assert_eq!(thousands(7), "7");
        assert_eq!(thousands(2000), "2,000");
        assert_eq!(thousands(1234567), "1,234,567");
    }

    #[test]
    fn the_texts_read_plainly() {
        assert_eq!(
            running_text(312, 2000, 1),
            "Running 312 of 2,000 \u{b7} 1 failed"
        );
        assert_eq!(running_text(3, 10, 0), "Running 3 of 10");
        let note = RunNote {
            total: 2000,
            runs: 4000,
            failed: 3,
            elapsed: Duration::from_secs(41),
            cut_time: Some(1_709_251_200_000),
            cancelled: false,
        };
        assert_eq!(
            run_note_text(&note, 2000),
            "2,000 combinations in 41 s \u{b7} in-sample to 2024-03-01 \u{b7} 3 failed"
        );
        let cancelled = RunNote {
            cancelled: true,
            runs: 312,
            ..note
        };
        assert_eq!(
            run_note_text(&cancelled, 312),
            "Cancelled after 312 of 2,000"
        );
    }
}
