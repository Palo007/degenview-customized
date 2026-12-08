//! The drawings of a whole layout, market by market: what "Manage layout drawings" lists, and
//! what removing from it takes away.
//!
//! A layout's charts each keep the drawings of the market on screen and, parked, those of the
//! markets they showed before. Here those are merged by market, so a symbol shown on two charts is
//! one entry, and a removal is planned as the drawings to drop from each chart.

use super::Drawing;
use super::market::MarketDrawings;
use std::collections::BTreeMap;

/// What one chart of the layout holds.
pub struct ChartDrawings<'a> {
    pub chart: u64,
    /// The key of the market on screen (`InstrumentId::key`).
    pub market: &'a str,
    /// The name and the source of that market, as the chart shows them.
    pub label: &'a str,
    pub detail: &'a str,
    /// The drawings on screen.
    pub shown: &'a [Drawing],
    /// The drawings of the markets the chart is not showing.
    pub parked: &'a MarketDrawings,
}

/// One drawing of a symbol, on one chart.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub chart: u64,
    pub id: u64,
    pub name: String,
    /// Whether its chart shows the symbol now, so removing it can be undone.
    pub on_screen: bool,
    /// When it was drawn or last changed (unix seconds); `None` when that was never kept.
    pub changed_at: Option<i64>,
}

/// A market with the drawings the layout holds for it, topmost first.
#[derive(Clone, Debug, PartialEq)]
pub struct Symbol {
    pub market: String,
    pub label: String,
    pub detail: String,
    pub entries: Vec<Entry>,
}

impl Symbol {
    /// Whether every drawing is on a chart that shows the symbol: only then can a removal be undone.
    #[cfg(test)]
    pub fn undoable(&self) -> bool {
        self.entries.iter().all(|entry| entry.on_screen)
    }
}

/// What to remove.
#[derive(Clone, Debug, PartialEq)]
pub enum Removal {
    /// Every drawing of a market, on every chart.
    Symbol(String),
    Drawing {
        market: String,
        chart: u64,
        id: u64,
    },
    /// These drawings, as (market, chart, id): what a filtered list shows.
    Many(Vec<(String, u64, u64)>),
}

/// The drawings to drop from one chart.
#[derive(Clone, Debug, PartialEq)]
pub struct Cut {
    pub chart: u64,
    /// The market the drawings are of (the parked set to drop them from).
    pub market: String,
    pub ids: Vec<u64>,
    /// Whether they are on screen (dropped by drawing commands) or parked.
    pub on_screen: bool,
}

/// The layout's markets that have drawings, by name.
pub fn list(charts: &[ChartDrawings]) -> Vec<Symbol> {
    let mut found: BTreeMap<String, Symbol> = BTreeMap::new();
    for chart in charts {
        let sets = std::iter::once((chart.market, chart.shown, true))
            .chain(
                chart
                    .parked
                    .sets()
                    .map(|(market, set)| (market, set, false)),
            )
            .filter(|(market, ..)| !market.is_empty());
        for (market, set, on_screen) in sets {
            let entries = entries(chart.chart, set, on_screen);
            if entries.is_empty() {
                continue;
            }
            let symbol = found.entry(market.to_owned()).or_insert_with(|| {
                let (label, detail) = if on_screen {
                    (chart.label.to_owned(), chart.detail.to_owned())
                } else {
                    spelled(market)
                };
                Symbol {
                    market: market.to_owned(),
                    label,
                    detail,
                    entries: Vec::new(),
                }
            });
            if on_screen && symbol.label != chart.label {
                symbol.label = chart.label.to_owned();
                symbol.detail = chart.detail.to_owned();
            }
            symbol.entries.extend(entries);
        }
    }
    let mut symbols: Vec<Symbol> = found.into_values().collect();
    symbols.sort_by_cached_key(|symbol| (symbol.label.to_lowercase(), symbol.market.clone()));
    symbols
}

/// The name of a market that no chart shows, from its key: "binance:BTCUSDT".
fn spelled(market: &str) -> (String, String) {
    match market.split_once(':') {
        Some((source, symbol)) => (symbol.to_owned(), source.to_owned()),
        None => (market.to_owned(), String::new()),
    }
}

/// The drawings of one set, topmost first, named as the Object tree names them.
fn entries(chart: u64, set: &[Drawing], on_screen: bool) -> Vec<Entry> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    let mut found: Vec<Entry> = set
        .iter()
        .filter(|drawing| !drawing.is_ruler())
        .filter_map(|drawing| {
            let tool = drawing.tool()?.label();
            let number = counts.entry(tool).or_insert(0);
            *number += 1;
            let name = drawing.filing().map_or("", |filing| filing.name.as_str());
            Some(Entry {
                chart,
                id: drawing.stored_id(),
                name: if name.is_empty() {
                    format!("{tool} {number}")
                } else {
                    name.to_owned()
                },
                on_screen,
                changed_at: drawing.changed_at(),
            })
        })
        .collect();
    found.reverse();
    found
}

/// What each chart loses to `removal`.
pub fn plan(symbols: &[Symbol], removal: &Removal) -> Vec<Cut> {
    let mut cuts: Vec<Cut> = Vec::new();
    let mut cut = |market: &str, entry: &Entry| match cuts.iter_mut().find(|cut| {
        cut.chart == entry.chart && cut.on_screen == entry.on_screen && cut.market == market
    }) {
        Some(cut) => cut.ids.push(entry.id),
        None => cuts.push(Cut {
            chart: entry.chart,
            market: market.to_owned(),
            ids: vec![entry.id],
            on_screen: entry.on_screen,
        }),
    };
    match removal {
        Removal::Symbol(market) => symbols
            .iter()
            .filter(|symbol| &symbol.market == market)
            .flat_map(|symbol| symbol.entries.iter().map(move |entry| (symbol, entry)))
            .for_each(|(symbol, entry)| cut(&symbol.market, entry)),
        Removal::Drawing { market, chart, id } => symbols
            .iter()
            .filter(|symbol| &symbol.market == market)
            .flat_map(|symbol| symbol.entries.iter().map(move |entry| (symbol, entry)))
            .filter(|(_, entry)| entry.chart == *chart && entry.id == *id)
            .for_each(|(symbol, entry)| cut(&symbol.market, entry)),
        Removal::Many(targets) => symbols
            .iter()
            .flat_map(|symbol| symbol.entries.iter().map(move |entry| (symbol, entry)))
            .filter(|(symbol, entry)| {
                targets.iter().any(|(market, chart, id)| {
                    *market == symbol.market && *chart == entry.chart && *id == entry.id
                })
            })
            .for_each(|(symbol, entry)| cut(&symbol.market, entry)),
    }
    cuts
}

/// How the list of the layout's drawings is ordered.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Sort {
    /// Symbols by name; drawings topmost first.
    #[default]
    Name,
    /// Whatever changed last first, symbols by their newest drawing; unknown times last.
    Modified,
}

/// The age it starts at.
pub const DEFAULT_AGE: i64 = 90;

const DAY: i64 = 86_400;

/// `symbols` in the order asked for.
pub fn sorted(symbols: &[Symbol], sort: Sort) -> Vec<Symbol> {
    let mut out = symbols.to_vec();
    if sort == Sort::Modified {
        // Newest first; a drawing with no time sorts after every dated one.
        let newest = |changed: Option<i64>| changed.map_or((1, 0), |at| (0, -at));
        for symbol in &mut out {
            symbol.entries.sort_by_key(|entry| newest(entry.changed_at));
        }
        out.sort_by_key(|symbol| {
            newest(
                symbol
                    .entries
                    .iter()
                    .filter_map(|entry| entry.changed_at)
                    .max(),
            )
        });
    }
    out
}

/// Whole days from `at` to `now`; a time in the future counts as today.
pub fn age_days(now: i64, at: i64) -> i64 {
    (now - at).max(0) / DAY
}

/// The drawings last changed `days` or more ago, symbol by symbol, oldest first. Drawings with no
/// time are not here: see [`unknown_age`].
pub fn older_than(symbols: &[Symbol], now: i64, days: i64) -> Vec<Symbol> {
    let mut out = filtered(symbols, |entry| {
        entry.changed_at.is_some_and(|at| age_days(now, at) >= days)
    });
    for symbol in &mut out {
        symbol.entries.sort_by_key(|entry| entry.changed_at);
    }
    out.sort_by_key(|symbol| symbol.entries.iter().filter_map(|e| e.changed_at).min());
    out
}

/// The drawings saved before their time was kept, symbol by symbol.
pub fn unknown_age(symbols: &[Symbol]) -> Vec<Symbol> {
    filtered(symbols, |entry| entry.changed_at.is_none())
}

fn filtered(symbols: &[Symbol], keep: impl Fn(&Entry) -> bool) -> Vec<Symbol> {
    symbols
        .iter()
        .filter_map(|symbol| {
            let entries: Vec<Entry> = symbol.entries.iter().filter(|e| keep(e)).cloned().collect();
            (!entries.is_empty()).then(|| Symbol {
                entries,
                ..symbol.clone()
            })
        })
        .collect()
}

/// Every drawing of `symbols` as a removal.
pub fn removal_of(symbols: &[Symbol]) -> Removal {
    Removal::Many(
        symbols
            .iter()
            .flat_map(|symbol| {
                symbol
                    .entries
                    .iter()
                    .map(|entry| (symbol.market.clone(), entry.chart, entry.id))
            })
            .collect(),
    )
}

/// How long ago: "today", "3 days", "4 months", "2 years".
pub fn age_label(now: i64, at: i64) -> String {
    let days = age_days(now, at);
    let (count, unit) = match days {
        0 => return "today".to_owned(),
        1..=59 => (days, "day"),
        60..=729 => (days / 30, "month"),
        _ => (days / 365, "year"),
    };
    format!("{count} {unit}{}", if count == 1 { "" } else { "s" })
}

/// Drops `ids` from the parked drawings of `market`.
pub fn remove_parked(parked: &mut MarketDrawings, market: &str, ids: &[u64]) {
    let mut set = parked.take(market);
    set.retain(|drawing| !ids.contains(&drawing.stored_id()));
    parked.put(market, set);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::drawings::{Anchor, Tool};

    fn line(id: u64) -> Drawing {
        let anchor = |time_ms, price| Anchor { time_ms, price };
        Drawing::sample(
            Tool::TrendLine,
            id,
            &[anchor(1_000, 10.0), anchor(2_000, 20.0)],
            Tool::TrendLine.default_style(),
        )
        .expect("a trend line")
    }

    fn chart<'a>(
        id: u64,
        market: &'a str,
        shown: &'a [Drawing],
        parked: &'a MarketDrawings,
    ) -> ChartDrawings<'a> {
        ChartDrawings {
            chart: id,
            market,
            label: "BTCUSDT",
            detail: "Binance",
            shown,
            parked,
        }
    }

    fn parked() -> MarketDrawings {
        let mut parked = MarketDrawings::default();
        parked.put("coinbase:ETH-USD", vec![line(5), line(6)]);
        parked
    }

    #[test]
    fn lists_the_shown_and_the_parked_markets_by_name_with_topmost_first() {
        let shown = [line(1), line(2)];
        let parked = parked();
        let symbols = list(&[chart(10, "binance:BTCUSDT", &shown, &parked)]);
        let names: Vec<_> = symbols
            .iter()
            .map(|s| (s.label.as_str(), s.detail.as_str(), s.entries.len()))
            .collect();
        assert_eq!(
            names,
            [("BTCUSDT", "Binance", 2), ("ETH-USD", "coinbase", 2)]
        );
        let ids: Vec<_> = symbols[0]
            .entries
            .iter()
            .map(|e| (e.id, e.name.as_str()))
            .collect();
        assert_eq!(ids, [(2, "Trend line 2"), (1, "Trend line 1")]);
        assert!(symbols[0].undoable());
        assert!(!symbols[1].undoable());
    }

    #[test]
    fn a_market_on_two_charts_is_one_symbol_and_a_market_with_nothing_is_not_listed() {
        let first = [line(1)];
        let second = [line(1)];
        let none = MarketDrawings::default();
        let symbols = list(&[
            chart(10, "binance:BTCUSDT", &first, &none),
            chart(11, "binance:BTCUSDT", &second, &none),
            chart(12, "binance:SOLUSDT", &[], &none),
        ]);
        assert_eq!(symbols.len(), 1);
        assert_eq!(symbols[0].entries.len(), 2);
    }

    #[test]
    fn removing_a_symbol_cuts_every_chart_and_one_drawing_cuts_one() {
        let shown = [line(1), line(2)];
        let parked = parked();
        let symbols = list(&[chart(10, "binance:BTCUSDT", &shown, &parked)]);
        let cuts = plan(&symbols, &Removal::Symbol("binance:BTCUSDT".into()));
        assert_eq!(
            cuts,
            [Cut {
                chart: 10,
                market: "binance:BTCUSDT".into(),
                ids: vec![2, 1],
                on_screen: true
            }]
        );
        let one = Removal::Drawing {
            market: "coinbase:ETH-USD".into(),
            chart: 10,
            id: 6,
        };
        assert_eq!(
            plan(&symbols, &one),
            [Cut {
                chart: 10,
                market: "coinbase:ETH-USD".into(),
                ids: vec![6],
                on_screen: false
            }]
        );
    }

    #[test]
    fn parked_removal_drops_the_ids_and_the_emptied_market() {
        let mut parked = parked();
        remove_parked(&mut parked, "coinbase:ETH-USD", &[5]);
        assert_eq!(parked.get("coinbase:ETH-USD").len(), 1);
        remove_parked(&mut parked, "coinbase:ETH-USD", &[6]);
        assert_eq!(parked.count(), 0);
    }

    fn dated(id: u64, at: Option<i64>) -> Drawing {
        let mut drawing = line(id);
        if let Some(at) = at {
            drawing.stamp(at);
        }
        drawing
    }

    const NOW: i64 = 1_000 * DAY;

    fn aged() -> Vec<Symbol> {
        let shown = [
            dated(1, Some(NOW - 10 * DAY)),
            dated(2, Some(NOW - 200 * DAY)),
            dated(3, None),
        ];
        let mut parked = MarketDrawings::default();
        parked.put("coinbase:ETH-USD", vec![dated(5, Some(NOW - 400 * DAY))]);
        list(&[chart(10, "binance:BTCUSDT", &shown, &parked)])
    }

    #[test]
    fn old_drawings_are_those_changed_the_chosen_days_ago_oldest_first() {
        let symbols = aged();
        let old = older_than(&symbols, NOW, 90);
        let found: Vec<_> = old
            .iter()
            .map(|s| {
                (
                    s.label.as_str(),
                    s.entries.iter().map(|e| e.id).collect::<Vec<_>>(),
                )
            })
            .collect();
        assert_eq!(found, [("ETH-USD", vec![5]), ("BTCUSDT", vec![2])]);
        assert_eq!(older_than(&symbols, NOW, 365).len(), 1);
        assert_eq!(older_than(&symbols, NOW, 5).len(), 2);
        let exactly = older_than(&symbols, NOW + 80 * DAY, 90);
        assert!(exactly.iter().any(|s| s.entries.iter().any(|e| e.id == 1)));
    }

    #[test]
    fn drawings_with_no_time_are_unknown_not_old() {
        let symbols = aged();
        let unknown = unknown_age(&symbols);
        assert_eq!(unknown.len(), 1);
        assert_eq!(
            unknown[0].entries.iter().map(|e| e.id).collect::<Vec<_>>(),
            [3]
        );
        assert!(
            older_than(&symbols, NOW, 1)
                .iter()
                .flat_map(|s| &s.entries)
                .all(|e| e.id != 3)
        );
    }

    #[test]
    fn sorting_by_last_modified_puts_the_newest_first_and_unknown_last() {
        let symbols = aged();
        let by_time = sorted(&symbols, Sort::Modified);
        let ids: Vec<Vec<u64>> = by_time
            .iter()
            .map(|s| s.entries.iter().map(|e| e.id).collect())
            .collect();
        assert_eq!(ids, [vec![1, 2, 3], vec![5]]);
        assert_eq!(sorted(&symbols, Sort::Name), symbols);
    }

    #[test]
    fn removing_the_shown_drawings_cuts_exactly_those() {
        let symbols = aged();
        let old = older_than(&symbols, NOW, 90);
        let cuts = plan(&symbols, &removal_of(&old));
        assert_eq!(
            cuts,
            [
                Cut {
                    chart: 10,
                    market: "binance:BTCUSDT".into(),
                    ids: vec![2],
                    on_screen: true
                },
                Cut {
                    chart: 10,
                    market: "coinbase:ETH-USD".into(),
                    ids: vec![5],
                    on_screen: false
                },
            ]
        );
    }

    #[test]
    fn ages_read_in_days_months_and_years() {
        let ago = |days: i64| age_label(NOW, NOW - days * DAY);
        assert_eq!(ago(0), "today");
        assert_eq!(ago(1), "1 day");
        assert_eq!(ago(12), "12 days");
        assert_eq!(ago(120), "4 months");
        assert_eq!(ago(400), "13 months");
        assert_eq!(ago(800), "2 years");
        assert_eq!(age_label(NOW, NOW + DAY), "today");
    }
}
