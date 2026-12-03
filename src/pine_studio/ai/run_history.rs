//! The assistant's `run_history` tool: lists and compares the runs stored for the open script.
//!
//! Read-only. The answer is plain text the model can quote: run ids, UTC dates and figures with fixed
//! names, newest first. No egui, no files: the store is read through a [`HistoryLink`].

use super::tools::Outcome;
use crate::pine_studio::run_history::compare::{self, Tone};
use crate::pine_studio::run_history::panel::lock;
use crate::pine_studio::run_history::{Entry, HistoryLink, StoredFigures};
use degenview_market_core::calendar::civil_from_days;
use serde_json::Value;

/// Runs `list` shows unless the call asks for fewer or more, and the most it will show.
const DEFAULT_LIMIT: usize = 10;
const MAX_LIMIT: usize = 30;

/// What the tool says when there is nothing to read. Not an error: the user simply has no runs yet.
pub(super) const NONE: &str = "There is no run history for this script yet.";

pub(super) fn run(link: Option<&HistoryLink>, args: &Value) -> Outcome {
    let Some(link) = link else {
        return Outcome::bounded(NONE.to_owned(), "No run history".to_owned());
    };
    match args.get("action").and_then(Value::as_str) {
        Some("list") => {
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .map_or(DEFAULT_LIMIT, |n| (n as usize).clamp(1, MAX_LIMIT));
            list_text(link, limit)
        }
        Some("compare") => compare_text(link, args),
        Some(other) => Outcome::error(format!(
            "Unknown action \"{other}\". Use \"list\" or \"compare\"."
        )),
        None => Outcome::error("`run_history` needs an `action`: \"list\" or \"compare\"."),
    }
}

/// The newest `limit` runs, one line each.
pub(super) fn list_text(link: &HistoryLink, limit: usize) -> Outcome {
    let store = lock(&link.store);
    let entries = store.entries();
    if entries.is_empty() {
        return Outcome::bounded(NONE.to_owned(), "No run history".to_owned());
    }
    let shown = entries.len().min(limit);
    let mut text = format!(
        "Run history, newest first ({shown} of {} runs). \"script_changed\" means the script was edited \
after that run.\n",
        entries.len()
    );
    for entry in entries.iter().take(limit) {
        text.push_str(&line(entry, link.current_hash.as_deref()));
        text.push('\n');
    }
    Outcome::bounded(text, format!("Read {shown} runs"))
}

/// Two runs side by side: their figures, then what differs.
pub(super) fn compare_text(link: &HistoryLink, args: &Value) -> Outcome {
    let ids: Vec<u64> = args
        .get("ids")
        .and_then(Value::as_array)
        .map(|ids| ids.iter().filter_map(Value::as_u64).collect())
        .unwrap_or_default();
    let [a, b] = ids[..] else {
        return Outcome::error("`compare` needs `ids`: exactly two run ids, such as [3, 5].");
    };
    let store = lock(&link.store);
    let valid = || {
        store
            .entries()
            .iter()
            .map(|e| e.id.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let (Some(first), Some(second)) = (store.get(a), store.get(b)) else {
        let missing: Vec<String> = [a, b]
            .iter()
            .filter(|id| store.get(**id).is_none())
            .map(|id| id.to_string())
            .collect();
        let valid = valid();
        return Outcome::error(format!(
            "No run with id {}. Valid ids: {}.",
            missing.join(" or "),
            if valid.is_empty() {
                "none yet".to_owned()
            } else {
                valid
            }
        ));
    };
    let (before, after) = compare::ordered(first, second);
    let mut text = format!(
        "Before: {}\nAfter: {}\n",
        line(before, link.current_hash.as_deref()),
        line(after, link.current_hash.as_deref())
    );
    match (&before.figures, &after.figures) {
        (Some(x), Some(y)) => {
            text.push_str("Figures (before -> after, change, verdict):\n");
            for row in compare::figure_rows(x, y) {
                let value = |v: Option<f64>| v.map_or("n/a".to_owned(), |v| format!("{v:.2}"));
                let verdict = match row.tone {
                    Tone::Better => "better",
                    Tone::Worse => "worse",
                    Tone::Same => "same",
                    Tone::Unknown => "n/a",
                };
                text.push_str(&format!(
                    "- {}: {} -> {}, change {}, {verdict}\n",
                    row.title,
                    value(row.before),
                    value(row.after),
                    row.change.map_or("n/a".to_owned(), |c| format!("{c:+.2}")),
                ));
            }
        }
        _ => text.push_str("Figures: one of the runs has none, so they are not compared.\n"),
    }
    let sections = [
        ("Inputs", compare::input_diffs(before, after)),
        ("Properties", compare::property_diffs(before, after)),
        ("Context", compare::context_diffs(before, after)),
    ];
    for (title, diffs) in sections {
        if diffs.is_empty() {
            text.push_str(&format!("{title} that differ: none\n"));
            continue;
        }
        text.push_str(&format!("{title} that differ:\n"));
        for diff in diffs {
            let side = |s: Option<String>| s.unwrap_or_else(|| "(absent)".to_owned());
            text.push_str(&format!(
                "- {}: {} -> {}\n",
                diff.name,
                side(diff.before),
                side(diff.after)
            ));
        }
    }
    Outcome::bounded(text, "Compared two runs".to_owned())
}

/// One run on one line: `#id date origin "label" market timeframe | figures | flags`.
fn line(entry: &Entry, current: Option<&str>) -> String {
    let mut text = format!(
        "#{} {} {}",
        entry.id,
        date(entry.at_ms),
        entry.origin.title().to_lowercase()
    );
    if let Some(label) = &entry.label {
        text.push_str(&format!(" \"{label}\""));
    }
    text.push_str(&format!(
        " {} {:?} {} | ",
        entry.symbol, entry.data_source, entry.timeframe
    ));
    text.push_str(&match &entry.figures {
        Some(f) => figures(f),
        None => "no figures".to_owned(),
    });
    if entry.pinned {
        text.push_str(" | pinned");
    }
    if current.is_some_and(|hash| hash != entry.source_hash) {
        text.push_str(" | script_changed");
    }
    text
}

fn figures(f: &StoredFigures) -> String {
    let opt =
        |name: &str, v: Option<f64>| v.map(|v| format!(", {name} {v:.2}")).unwrap_or_default();
    format!(
        "net_profit {:.2}, net_percent {:.2}%, trades {}, max_drawdown {:.2}{}{}{}{}",
        f.net_profit,
        f.net_percent,
        f.trades,
        f.max_drawdown,
        opt("profit_factor", f.profit_factor),
        opt("win_rate_percent", f.win_rate.map(|w| w * 100.0)),
        opt("sharpe", f.sharpe),
        opt("sortino", f.sortino),
    )
}

/// The UTC day, `YYYY-MM-DD`.
fn date(ms: i64) -> String {
    let (year, month, day) = civil_from_days(ms.div_euclid(86_400_000));
    format!("{year:04}-{month:02}-{day:02}")
}
