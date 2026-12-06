//! Comparing two run-history entries: figure rows with a better or worse tone, and the lists of
//! what changed between them (inputs, properties, market, script). Pure; the view only draws it.

use super::{Entry, StoredFigures};
use crate::i18n::tr;
use crate::model::pine::instance::StoredInput;
use std::collections::BTreeMap;

/// Which direction of change is an improvement for a figure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Better {
    Higher,
    Lower,
    Neither,
}

/// How a change reads: better, worse, equal, or not comparable.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tone {
    Better,
    Worse,
    Same,
    Unknown,
}

/// How a figure is written.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Format {
    Money,
    Percent,
    Ratio,
    Count,
}

/// One line of the Before / After table.
#[derive(Clone, Debug, PartialEq)]
pub struct FigureRow {
    pub title: &'static str,
    pub before: Option<f64>,
    pub after: Option<f64>,
    pub change: Option<f64>,
    pub tone: Tone,
    pub format: Format,
}

/// One thing that differs; a missing side means it exists on the other side only.
#[derive(Clone, Debug, PartialEq)]
pub struct Diff {
    pub name: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

const EPSILON: f64 = 1e-9;

fn row(
    title: &'static str,
    before: Option<f64>,
    after: Option<f64>,
    better: Better,
    format: Format,
) -> FigureRow {
    let (change, tone) = match (before, after) {
        (Some(b), Some(a)) => {
            let delta = a - b;
            let tone = if delta.abs() <= EPSILON {
                Tone::Same
            } else {
                match better {
                    Better::Higher if delta > 0.0 => Tone::Better,
                    Better::Higher => Tone::Worse,
                    Better::Lower if delta < 0.0 => Tone::Better,
                    Better::Lower => Tone::Worse,
                    Better::Neither => Tone::Unknown,
                }
            };
            (Some(delta), tone)
        }
        _ => (None, Tone::Unknown),
    };
    FigureRow {
        title,
        before,
        after,
        change,
        tone,
        format,
    }
}

/// The figures table, in the order of the single-run grid. Max drawdown is better when lower;
/// trades are never toned.
pub fn figure_rows(before: &StoredFigures, after: &StoredFigures) -> Vec<FigureRow> {
    use Better::{Higher, Lower, Neither};
    vec![
        row(
            tr!("Net profit"),
            Some(before.net_profit),
            Some(after.net_profit),
            Higher,
            Format::Money,
        ),
        row(
            tr!("Net %"),
            Some(before.net_percent),
            Some(after.net_percent),
            Higher,
            Format::Percent,
        ),
        row(
            tr!("Profit factor"),
            before.profit_factor,
            after.profit_factor,
            Higher,
            Format::Ratio,
        ),
        row(
            tr!("Max drawdown"),
            Some(before.max_drawdown),
            Some(after.max_drawdown),
            Lower,
            Format::Money,
        ),
        row(
            tr!("Trades"),
            Some(before.trades as f64),
            Some(after.trades as f64),
            Neither,
            Format::Count,
        ),
        row(
            tr!("Win %"),
            before.win_rate,
            after.win_rate,
            Higher,
            Format::Percent,
        ),
        row(
            tr!("Sharpe"),
            before.sharpe,
            after.sharpe,
            Higher,
            Format::Ratio,
        ),
        row(
            tr!("Sortino"),
            before.sortino,
            after.sortino,
            Higher,
            Format::Ratio,
        ),
    ]
}

/// An input value as text; a colour is `#RRGGBBAA`.
pub fn value_text(value: &StoredInput) -> String {
    match value {
        StoredInput::Int(v) => v.to_string(),
        StoredInput::Float(v) => v.to_string(),
        StoredInput::Bool(v) => v.to_string(),
        StoredInput::String(v) | StoredInput::Source(v) => v.clone(),
        StoredInput::Color(v) => format!("#{v:08X}"),
    }
}

/// The inputs whose value differs, in the before run's order, then those only the after run has.
pub fn input_diffs(before: &Entry, after: &Entry) -> Vec<Diff> {
    let mut out = Vec::new();
    for b in &before.inputs {
        match after.inputs.iter().find(|a| a.id == b.id) {
            Some(a) if a.value == b.value => {}
            Some(a) => out.push(Diff {
                name: b.title.clone(),
                before: Some(value_text(&b.value)),
                after: Some(value_text(&a.value)),
            }),
            None => out.push(Diff {
                name: b.title.clone(),
                before: Some(value_text(&b.value)),
                after: None,
            }),
        }
    }
    for a in &after.inputs {
        if !before.inputs.iter().any(|b| b.id == a.id) {
            out.push(Diff {
                name: a.title.clone(),
                before: None,
                after: Some(value_text(&a.value)),
            });
        }
    }
    out
}

/// The strategy properties whose value differs, by name.
pub fn property_diffs(before: &Entry, after: &Entry) -> Vec<Diff> {
    map_diffs(&before.properties, &after.properties)
}

fn map_diffs(
    before: &BTreeMap<String, StoredInput>,
    after: &BTreeMap<String, StoredInput>,
) -> Vec<Diff> {
    let mut names: Vec<&String> = before.keys().chain(after.keys()).collect();
    names.sort();
    names.dedup();
    names
        .into_iter()
        .filter(|name| before.get(*name) != after.get(*name))
        .map(|name| Diff {
            name: name.clone(),
            before: before.get(name).map(value_text),
            after: after.get(name).map(value_text),
        })
        .collect()
}

/// Market, timeframe, bar count and script: what the run was run on.
pub fn context_diffs(before: &Entry, after: &Entry) -> Vec<Diff> {
    let mut out = Vec::new();
    let mut push = |name: &str, b: String, a: String| {
        if a != b {
            out.push(Diff {
                name: name.to_string(),
                before: Some(b),
                after: Some(a),
            });
        }
    };
    let market = |e: &Entry| format!("{} ({:?})", e.symbol, e.data_source);
    push("Market", market(before), market(after));
    push(
        "Timeframe",
        before.timeframe.clone(),
        after.timeframe.clone(),
    );
    push(tr!("Bars"), before.bars.to_string(), after.bars.to_string());
    push(
        "Script",
        before.source_hash.clone(),
        after.source_hash.clone(),
    );
    out
}

/// The older entry first, whatever the argument order (by time, then id).
pub fn ordered<'a>(a: &'a Entry, b: &'a Entry) -> (&'a Entry, &'a Entry) {
    if (b.at_ms, b.id) < (a.at_ms, a.id) {
        (b, a)
    } else {
        (a, b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pine_studio::run_history::{InputRow, Origin};
    use degenview_market_core::DataSource;

    fn figs(net: f64, dd: f64, trades: usize, pf: Option<f64>) -> StoredFigures {
        StoredFigures {
            trades,
            net_profit: net,
            net_percent: net / 100.0,
            profit_factor: pf,
            max_drawdown: dd,
            max_drawdown_fraction: 0.1,
            win_rate: Some(50.0),
            sharpe: None,
            sortino: None,
        }
    }

    fn tone(rows: &[FigureRow], title: &str) -> Tone {
        rows.iter().find(|r| r.title == title).unwrap().tone
    }

    fn entry(id: u64, at_ms: i64) -> Entry {
        Entry {
            id,
            at_ms,
            origin: Origin::Preview,
            label: None,
            pinned: false,
            key: "k".into(),
            source_hash: "h1".into(),
            symbol: "BTCUSDT".into(),
            data_source: DataSource::Binance,
            timeframe: "1h".into(),
            bars: 10,
            first_bar_ms: 0,
            last_bar_ms: 10,
            inputs: vec![
                InputRow {
                    id: "len".into(),
                    title: "Length".into(),
                    value: StoredInput::Int(20),
                },
                InputRow {
                    id: "old".into(),
                    title: "Old".into(),
                    value: StoredInput::Bool(true),
                },
                InputRow {
                    id: "same".into(),
                    title: "Same".into(),
                    value: StoredInput::Int(1),
                },
            ],
            properties: Default::default(),
            figures: None,
            optimizer: None,
        }
    }

    #[test]
    fn higher_profit_is_better_lower_is_worse_equal_is_same() {
        let rows = figure_rows(&figs(100.0, 5.0, 3, None), &figs(150.0, 5.0, 3, None));
        assert_eq!(tone(&rows, "Net profit"), Tone::Better);
        assert_eq!(rows[0].change, Some(50.0));
        let rows = figure_rows(&figs(100.0, 5.0, 3, None), &figs(50.0, 5.0, 3, None));
        assert_eq!(tone(&rows, "Net profit"), Tone::Worse);
        let rows = figure_rows(&figs(100.0, 5.0, 3, None), &figs(100.0, 5.0, 3, None));
        assert_eq!(tone(&rows, "Net profit"), Tone::Same);
    }

    #[test]
    fn larger_drawdown_is_worse() {
        let rows = figure_rows(&figs(1.0, 5.0, 3, None), &figs(1.0, 9.0, 3, None));
        assert_eq!(tone(&rows, "Max drawdown"), Tone::Worse);
        let rows = figure_rows(&figs(1.0, 9.0, 3, None), &figs(1.0, 5.0, 3, None));
        assert_eq!(tone(&rows, "Max drawdown"), Tone::Better);
    }

    #[test]
    fn missing_side_is_unknown() {
        let rows = figure_rows(&figs(1.0, 5.0, 3, Some(1.5)), &figs(1.0, 5.0, 3, None));
        let pf = rows.iter().find(|r| r.title == "Profit factor").unwrap();
        assert_eq!(pf.tone, Tone::Unknown);
        assert_eq!(pf.change, None);
    }

    #[test]
    fn trades_are_never_toned() {
        for (a, b) in [(3, 3), (3, 9), (9, 3)] {
            let rows = figure_rows(&figs(1.0, 5.0, a, None), &figs(1.0, 5.0, b, None));
            let t = tone(&rows, "Trades");
            assert!(t == Tone::Same || t == Tone::Unknown, "{t:?}");
        }
    }

    #[test]
    fn ordered_puts_older_first() {
        let (old, new) = (entry(1, 100), entry(2, 200));
        assert_eq!(ordered(&old, &new).0.id, 1);
        assert_eq!(ordered(&new, &old).0.id, 1);
        let (a, b) = (entry(1, 100), entry(2, 100));
        assert_eq!(ordered(&b, &a).0.id, 1);
    }

    #[test]
    fn input_diffs_list_changed_removed_and_added() {
        let before = entry(1, 1);
        let mut after = entry(2, 2);
        after.inputs[0].value = StoredInput::Int(30);
        after.inputs.remove(1);
        after.inputs.push(InputRow {
            id: "new".into(),
            title: "New".into(),
            value: StoredInput::String("x".into()),
        });
        let d = input_diffs(&before, &after);
        assert_eq!(
            d,
            vec![
                Diff {
                    name: "Length".into(),
                    before: Some("20".into()),
                    after: Some("30".into())
                },
                Diff {
                    name: "Old".into(),
                    before: Some("true".into()),
                    after: None
                },
                Diff {
                    name: "New".into(),
                    before: None,
                    after: Some("x".into())
                },
            ]
        );
        assert!(input_diffs(&before, &before).is_empty());
    }

    #[test]
    fn property_diffs_cover_changed_and_one_sided() {
        let mut before = entry(1, 1);
        let mut after = entry(2, 2);
        before.properties.insert("a".into(), StoredInput::Int(1));
        after.properties.insert("a".into(), StoredInput::Int(2));
        before.properties.insert("b".into(), StoredInput::Int(1));
        after.properties.insert("c".into(), StoredInput::Int(3));
        before.properties.insert("z".into(), StoredInput::Int(9));
        after.properties.insert("z".into(), StoredInput::Int(9));
        let d = property_diffs(&before, &after);
        let names: Vec<&str> = d.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(names, ["a", "b", "c"]);
        assert_eq!(d[1].after, None);
        assert_eq!(d[2].before, None);
    }

    #[test]
    fn context_diffs_name_timeframe_and_script() {
        let before = entry(1, 1);
        let mut after = entry(2, 2);
        assert!(context_diffs(&before, &after).is_empty());
        after.timeframe = "4h".into();
        after.source_hash = "h2".into();
        let d = context_diffs(&before, &after);
        let names: Vec<&str> = d.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(names, ["Timeframe", "Script"]);
        assert_eq!(d[0].before.as_deref(), Some("1h"));
        assert_eq!(d[0].after.as_deref(), Some("4h"));
    }

    #[test]
    fn value_text_for_each_variant() {
        assert_eq!(value_text(&StoredInput::Int(-3)), "-3");
        assert_eq!(value_text(&StoredInput::Float(1.5)), "1.5");
        assert_eq!(value_text(&StoredInput::Bool(false)), "false");
        assert_eq!(value_text(&StoredInput::String("s".into())), "s");
        assert_eq!(value_text(&StoredInput::Source("close".into())), "close");
        assert_eq!(value_text(&StoredInput::Color(0xFF8000FF)), "#FF8000FF");
    }
}
