//! The Object Tree's rows: the chart's symbol, the markets compared on it, its indicators and
//! scripts, and its drawings.
//!
//! A view over state the chart already owns (`IndicatorConfig`, the Pine instances, the compared
//! markets, the drawing list), rebuilt from it; nothing here is stored. Drawings are listed topmost first, the order
//! the chart paints them back to front reversed, so the row on top is the one drawn on top.
//! Pure: the panel draws the rows and the workspace applies what the user does to them.

use crate::i18n::{tr, tr_c};
use crate::model::drawings::Drawing;
use crate::model::drawings::folders::folders;
use crate::model::drawings::label::Folder;
use crate::model::drawings::pane::PaneRef;
use crate::model::overlay::{OverlayId, OverlayList};
use crate::model::pine::instance::PineInstance;
use crate::model::{BuiltIn, IndicatorConfig, Tool};

/// An indicator row's identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IndicatorKey {
    BuiltIn(BuiltIn),
    /// A script instance, by its id on the chart.
    Script(u64),
}

/// What a row stands for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Key {
    Heading(Section),
    Symbol,
    /// A market compared on the chart, by its id on the chart.
    Overlay(OverlayId),
    Indicator(IndicatorKey),
    Drawing(u64),
    /// A folder of drawings, by its id among the chart's folders.
    Folder(u64),
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Section {
    Symbol,
    Overlays,
    Indicators,
    Drawings,
}

impl Section {
    fn title(self) -> &'static str {
        match self {
            Self::Symbol => tr!("Symbol"),
            Self::Overlays => tr!("Compared symbols"),
            Self::Indicators => tr!("Indicators"),
            Self::Drawings => tr!("Drawings"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub key: Key,
    pub label: String,
    pub detail: String,
    /// `Some` when the row can be hidden: `true` while it shows.
    pub shown: Option<bool>,
    /// `Some` when the row can be locked: `true` while it is.
    pub locked: Option<bool>,
    /// The tool that drew a drawing, for its icon.
    pub tool: Option<Tool>,
    /// On a heading, how many rows its section holds (before any filter); on a folder, how many
    /// drawings it holds.
    pub count: usize,
    /// For a drawing, the folder it is filed in: its row sits under that folder's.
    pub group: Option<u64>,
    /// Whether the label is a name the user gave, rather than the tool's own.
    pub named: bool,
    /// Whether an AI client (the co-pilot or an MCP client) drew the drawing.
    pub ai: bool,
}

impl Row {
    /// A row with nothing optional: the caller sets what applies.
    pub fn new(key: Key, label: impl Into<String>) -> Self {
        Self {
            key,
            label: label.into(),
            detail: String::new(),
            shown: None,
            locked: None,
            tool: None,
            count: 0,
            group: None,
            named: false,
            ai: false,
        }
    }
}

/// What the tree lists.
pub struct Inputs<'a> {
    pub title: &'a str,
    pub source: &'a str,
    pub indicators: &'a IndicatorConfig,
    pub scripts: &'a [PineInstance],
    /// The markets compared on the chart, in the order they are drawn.
    pub overlays: &'a OverlayList,
    pub drawings: &'a [Drawing],
}

/// Where a pane drawing lives: its script's name (folded or not), or that the script is gone.
fn pane_detail(scripts: &[PineInstance], pane: &PaneRef) -> String {
    match scripts
        .iter()
        .find(|script| script.id == pane.instance && script.pane_key() == pane.script)
    {
        Some(script) if script.pane.collapsed => format!("In {} (folded)", script.name),
        Some(script) => format!("In {}", script.name),
        None => "Its indicator is not on the chart".to_owned(),
    }
}

/// The rows for `filter` (empty lists everything; otherwise a case-insensitive match on the
/// label or detail, with only the headings that still have rows).
pub fn rows(inputs: &Inputs, filter: &str) -> Vec<Row> {
    let needle = filter.trim().to_lowercase();
    let matches = |row: &Row| {
        needle.is_empty()
            || row.label.to_lowercase().contains(&needle)
            || row.detail.to_lowercase().contains(&needle)
    };
    let heading = |section: Section, count: usize| Row {
        count,
        ..Row::new(Key::Heading(section), section.title())
    };

    let mut sections: Vec<(Section, Vec<Row>)> = Vec::new();
    sections.push((
        Section::Symbol,
        vec![Row {
            detail: inputs.source.to_owned(),
            ..Row::new(Key::Symbol, inputs.title)
        }],
    ));

    // The compared markets, in the order the list holds them (the legend's order too).
    let overlays: Vec<Row> = inputs
        .overlays
        .iter()
        .map(|overlay| Row {
            detail: overlay.instrument.source.display_name().to_owned(),
            shown: Some(overlay.visible),
            ..Row::new(Key::Overlay(overlay.id), overlay.name())
        })
        .collect();
    sections.push((Section::Overlays, overlays));

    let mut indicators = Vec::new();
    for indicator in BuiltIn::ALL
        .into_iter()
        .filter(|indicator| indicator.applied(inputs.indicators))
    {
        indicators.push(Row {
            detail: indicator.display_title().to_owned(),
            shown: Some(!indicator.hidden(inputs.indicators)),
            ..Row::new(
                Key::Indicator(IndicatorKey::BuiltIn(indicator)),
                indicator.chip_title(inputs.indicators),
            )
        });
    }
    for script in inputs.scripts {
        indicators.push(Row {
            detail: tr!("Script").to_owned(),
            shown: Some(script.visible),
            ..Row::new(
                Key::Indicator(IndicatorKey::Script(script.id)),
                script.name.clone(),
            )
        });
    }
    sections.push((Section::Indicators, indicators));

    // Topmost first. A name is its drawing's rank among the drawings of its tool by id, oldest
    // first, so it stays with the drawing when the stack is reordered (by id, not by place: a
    // drawing dropped to the bottom still reads "Trend line 4"). A drawing this version cannot
    // read (a tool, or a field, from a newer build) is listed too, so it is not just invisible: it
    // can be deleted, nothing else.
    let name_of = |drawing: &Drawing| drawing.tool().map_or(tr!("Drawing"), |tool| tool.label());
    let listed = |drawing: &&Drawing| {
        !matches!(drawing, Drawing::Unreadable(_))
            && drawing.tool().is_some()
            && !drawing.is_ruler()
    };
    let mut ids: std::collections::HashMap<&'static str, Vec<u64>> =
        std::collections::HashMap::new();
    for drawing in inputs.drawings.iter().filter(listed) {
        ids.entry(name_of(drawing)).or_default().push(drawing.id());
    }
    let mut unreadable_ids: Vec<u64> = inputs
        .drawings
        .iter()
        .filter(|drawing| matches!(drawing, Drawing::Unreadable(_)))
        .map(Drawing::stored_id)
        .collect();
    for list in ids.values_mut().chain([&mut unreadable_ids]) {
        list.sort_unstable();
    }
    let rank = |list: &[u64], id: u64| list.partition_point(|other| *other < id) + 1;
    let mut drawings: Vec<Row> = inputs
        .drawings
        .iter()
        .filter_map(|drawing| {
            if let Drawing::Unreadable(_) = drawing {
                // A row that is not even a drawing (no id) is not an object.
                let id = drawing.stored_id();
                return (id != 0).then(|| Row {
                    detail: tr!("Update DegenView to see it").to_owned(),
                    ..Row::new(
                        Key::Drawing(id),
                        tr!(
                            "From a newer version {number}",
                            number = rank(&unreadable_ids, id)
                        ),
                    )
                });
            }
            if !listed(&drawing) {
                return None;
            }
            // A name is the user's; the tool's numbered label stays beside it as the detail, so a
            // named drawing is still found by what it is.
            let tool_name = name_of(drawing);
            let default = tr_c!(
                "a numbered drawing, such as Trend Line 3",
                "{name} {number}",
                name = tool_name,
                number = rank(&ids[tool_name], drawing.id())
            );
            let summary = drawing
                .summary()
                .unwrap_or_else(|| drawing.text().to_owned());
            let label = drawing.label();
            let named = !label.name.is_empty();
            let summary = match drawing.pane() {
                Some(pane) if summary.is_empty() => pane_detail(inputs.scripts, pane),
                Some(pane) => format!("{summary} · {}", pane_detail(inputs.scripts, pane)),
                None => summary,
            };
            Some(Row {
                detail: match (named, summary.is_empty()) {
                    (false, _) => summary,
                    (true, true) => default.clone(),
                    (true, false) => format!("{default} · {summary}"),
                },
                shown: Some(!drawing.hidden()),
                locked: Some(drawing.locked()),
                tool: drawing.tool(),
                group: label.folder.as_ref().map(|folder| folder.id),
                named,
                ai: drawing.ai(),
                ..Row::new(
                    Key::Drawing(drawing.id()),
                    if named { label.name.clone() } else { default },
                )
            })
        })
        .collect();
    drawings.reverse();
    sections.push((
        Section::Drawings,
        file_in_folders(drawings, &folders(inputs.drawings)),
    ));

    let mut out = Vec::new();
    for (section, rows) in sections {
        let total = rows
            .iter()
            .filter(|row| !matches!(row.key, Key::Folder(_)))
            .count();
        let rows = if section == Section::Drawings {
            filter_folders(rows, &matches)
        } else {
            rows.into_iter().filter(|row| matches(row)).collect()
        };
        if rows.is_empty() {
            continue;
        }
        out.push(heading(section, total));
        out.extend(rows);
    }
    out
}

/// Puts each folder's row at its topmost member, with all its members right under it (in their
/// stacking order), and the drawings that are in no folder where they were. The paint order is
/// untouched: this is only how the list reads.
fn file_in_folders(drawings: Vec<Row>, folders: &[Folder]) -> Vec<Row> {
    let mut out = Vec::with_capacity(drawings.len());
    let mut placed = std::collections::HashSet::new();
    for row in &drawings {
        let Some(id) = row.group else {
            out.push(row.clone());
            continue;
        };
        if !placed.insert(id) {
            continue;
        }
        let members: Vec<&Row> = drawings.iter().filter(|r| r.group == Some(id)).collect();
        let name = folders
            .iter()
            .find(|folder| folder.id == id)
            .map_or("", |folder| folder.name.as_str());
        out.push(Row {
            shown: Some(members.iter().any(|member| member.shown == Some(true))),
            locked: Some(members.iter().all(|member| member.locked == Some(true))),
            count: members.len(),
            ..Row::new(
                Key::Folder(id),
                if name.is_empty() { "Folder" } else { name },
            )
        });
        out.extend(members.into_iter().cloned());
    }
    out
}

/// The filter over the drawings section: a folder stays with the members that match, or with
/// all of them when its own name matches, and goes when nothing under it does.
fn filter_folders(rows: Vec<Row>, matches: &dyn Fn(&Row) -> bool) -> Vec<Row> {
    let mut out = Vec::new();
    let mut rows = rows.into_iter().peekable();
    while let Some(row) = rows.next() {
        let Key::Folder(id) = row.key else {
            if matches(&row) {
                out.push(row);
            }
            continue;
        };
        let mut members = Vec::new();
        while let Some(member) = rows.next_if(|next| next.group == Some(id)) {
            members.push(member);
        }
        let by_name = matches(&row);
        members.retain(|member| by_name || matches(member));
        if !members.is_empty() {
            out.push(row);
            out.extend(members);
        }
    }
    out
}

// MARK: Reordering

/// What a row can be moved among: rows of one kind are one stack. Built-in indicators have a fixed
/// order, so they are in none.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Stack {
    Overlays,
    Scripts,
    Drawings,
}

fn stack_of(key: Key) -> Option<Stack> {
    match key {
        Key::Overlay(_) => Some(Stack::Overlays),
        Key::Indicator(IndicatorKey::Script(_)) => Some(Stack::Scripts),
        Key::Drawing(_) => Some(Stack::Drawings),
        Key::Heading(_)
        | Key::Symbol
        | Key::Folder(_)
        | Key::Indicator(IndicatorKey::BuiltIn(_)) => None,
    }
}

/// Whether the user can pick the row up to reorder it. A drawing from a newer version (it has no
/// tool) stays where it is, as in the row menu.
pub fn draggable(row: &Row) -> bool {
    stack_of(row.key).is_some() && (!matches!(row.key, Key::Drawing(_)) || row.tool.is_some())
}

/// The rows `key` can be dropped among, in the order the tree shows them (itself included).
pub fn siblings(rows: &[Row], key: Key) -> Vec<Key> {
    let Some(stack) = stack_of(key) else {
        return Vec::new();
    };
    rows.iter()
        .map(|row| row.key)
        .filter(|candidate| stack_of(*candidate) == Some(stack))
        .collect()
}

/// The row `from` takes the place of when it is dropped into insertion gap `gap` (0 is above the
/// first sibling, `siblings.len()` below the last; a larger gap counts as the last). `None` when
/// the drop leaves it where it is: its own two gaps, or a row that is not among `siblings`.
pub fn drop_over(siblings: &[Key], from: Key, gap: usize) -> Option<Key> {
    let from_index = siblings.iter().position(|key| *key == from)?;
    let gap = gap.min(siblings.len());
    let to = if gap > from_index { gap - 1 } else { gap };
    (to != from_index).then(|| siblings[to])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Anchor;

    fn line(id: u64) -> Drawing {
        Drawing::build(
            crate::model::Tool::TrendLine,
            id,
            &[
                Anchor {
                    time_ms: 0,
                    price: 1.0,
                },
                Anchor {
                    time_ms: 1,
                    price: 2.0,
                },
            ],
            crate::model::Tool::TrendLine.default_style(),
        )
        .expect("a trend line")
    }

    fn inputs<'a>(
        config: &'a IndicatorConfig,
        scripts: &'a [PineInstance],
        drawings: &'a [Drawing],
    ) -> Inputs<'a> {
        static NO_OVERLAYS: std::sync::OnceLock<OverlayList> = std::sync::OnceLock::new();
        Inputs {
            title: "BTCUSDT",
            source: "Binance",
            indicators: config,
            scripts,
            overlays: NO_OVERLAYS.get_or_init(OverlayList::new),
            drawings,
        }
    }

    fn labels(rows: &[Row]) -> Vec<&str> {
        rows.iter().map(|row| row.label.as_str()).collect()
    }

    fn pane_line(id: u64, instance: u64, key: &str) -> Drawing {
        let mut drawing = line(id);
        drawing.set_pane(Some(PaneRef::new(instance, key)));
        drawing
    }

    fn detail_of(rows: &[Row], id: u64) -> String {
        rows.iter()
            .find(|row| row.key == Key::Drawing(id))
            .expect("the drawing is listed")
            .detail
            .clone()
    }

    #[test]
    fn a_pane_drawing_names_its_indicator_and_an_orphan_says_so() {
        let config = IndicatorConfig::default();
        let mut rsi = PineInstance::new(4, None, "RSI", "//@version=6");
        let drawings = [
            line(1),
            pane_line(2, 4, "RSI"),
            pane_line(3, 4, "Other"),
            pane_line(4, 9, "RSI"),
        ];
        let scripts = [rsi.clone()];
        let all = rows(&inputs(&config, &scripts, &drawings), "");
        assert_eq!(detail_of(&all, 1), "", "a main drawing is unchanged");
        assert_eq!(detail_of(&all, 2), "In RSI");
        let orphan = "Its indicator is not on the chart";
        assert_eq!(detail_of(&all, 3), orphan, "same id, another script");
        assert_eq!(detail_of(&all, 4), orphan, "no such instance");

        rsi.pane.collapsed = true;
        let scripts = [rsi];
        let folded = rows(&inputs(&config, &scripts, &drawings), "");
        assert_eq!(detail_of(&folded, 2), "In RSI (folded)");
    }

    #[test]
    fn the_filter_finds_a_pane_drawing_by_its_indicator() {
        let config = IndicatorConfig::default();
        let scripts = [PineInstance::new(4, None, "RSI", "//@version=6")];
        let drawings = [line(1), pane_line(2, 4, "RSI")];
        let found = rows(&inputs(&config, &scripts, &drawings), "rsi");
        let mut kept: Vec<Key> = found.iter().map(|row| row.key).collect();
        kept.retain(|key| matches!(key, Key::Drawing(_)));
        assert_eq!(kept, [Key::Drawing(2)]);
        assert!(
            found
                .iter()
                .any(|row| matches!(row.key, Key::Heading(Section::Drawings)))
        );
    }

    #[test]
    fn an_empty_chart_lists_only_its_symbol() {
        let config = IndicatorConfig::default();
        let rows = rows(&inputs(&config, &[], &[]), "");
        assert_eq!(labels(&rows), ["Symbol", "BTCUSDT"]);
        assert!(matches!(rows[0].key, Key::Heading(Section::Symbol)));
        assert_eq!(rows[1].key, Key::Symbol);
    }

    #[test]
    fn indicators_scripts_and_drawings_are_listed_in_sections() {
        let mut config = IndicatorConfig::default();
        BuiltIn::Ema.set_applied(&mut config, true);
        BuiltIn::Bollinger.set_applied(&mut config, true);
        BuiltIn::Bollinger.toggle_visible(&mut config);
        let scripts = [PineInstance::new(3, None, "My script", "//@version=6")];
        let drawings = [line(1), line(2)];
        let rows = rows(&inputs(&config, &scripts, &drawings), "");
        assert_eq!(
            labels(&rows),
            [
                "Symbol",
                "BTCUSDT",
                "Indicators",
                "EMA 20",
                "BB",
                "My script",
                "Drawings",
                "Trend line 2",
                "Trend line 1",
            ]
        );
        let bands = rows.iter().find(|row| row.label == "BB").unwrap();
        assert_eq!(bands.shown, Some(false), "hidden by its eye");
        let script = rows.iter().find(|row| row.label == "My script").unwrap();
        assert_eq!(script.key, Key::Indicator(IndicatorKey::Script(3)));
        assert_eq!(script.shown, Some(true));
    }

    #[test]
    fn compared_markets_are_listed_after_the_symbol_in_the_order_the_list_holds_them() {
        use crate::model::overlay::OverlayCommand;
        use degenview_market_core::{DataSource, InstrumentId};
        let config = IndicatorConfig::default();
        let main = InstrumentId::new(DataSource::Binance, "BTCUSDT");
        let mut overlays = OverlayList::new();
        let eth = overlays.add(
            &main,
            InstrumentId::new(DataSource::Binance, "ETHUSDT"),
            None,
        );
        let sol = overlays.add(
            &main,
            InstrumentId::new(DataSource::Binance, "SOLUSDT"),
            Some("Solana".into()),
        );
        let (
            crate::model::overlay::AddOutcome::Added(eth),
            crate::model::overlay::AddOutcome::Added(sol),
        ) = (eth, sol)
        else {
            panic!("both added");
        };
        overlays.apply(OverlayCommand::SetVisible(sol, false));
        let drawings = [line(1)];
        let mut input = inputs(&config, &[], &drawings);
        input.overlays = &overlays;
        let rows = rows(&input, "");
        assert_eq!(
            labels(&rows),
            [
                "Symbol",
                "BTCUSDT",
                "Compared symbols",
                "ETHUSDT",
                "Solana",
                "Drawings",
                "Trend line 1",
            ]
        );
        let row = |key| rows.iter().find(|row| row.key == key).unwrap();
        // Hidden follows the overlay's eye; there is no lock and no tool.
        assert_eq!(row(Key::Overlay(eth)).shown, Some(true));
        assert_eq!(row(Key::Overlay(sol)).shown, Some(false));
        assert_eq!(row(Key::Overlay(sol)).locked, None);
        assert_eq!(row(Key::Overlay(sol)).detail, "Binance");
        assert_eq!(row(Key::Heading(Section::Overlays)).count, 2);
        // The filter finds one by its title or its market, and drops the other sections.
        let found = super::rows(&input, "solana");
        assert_eq!(labels(&found), ["Compared symbols", "Solana"]);
    }

    #[test]
    fn drawings_run_topmost_first_and_keep_their_numbers() {
        let config = IndicatorConfig::default();
        let drawings = [line(10), line(20), line(30)];
        let rows = rows(&inputs(&config, &[], &drawings), "");
        let keys: Vec<Key> = rows
            .iter()
            .filter(|row| matches!(row.key, Key::Drawing(_)))
            .map(|row| row.key)
            .collect();
        assert_eq!(keys, [Key::Drawing(30), Key::Drawing(20), Key::Drawing(10)]);
        // The bottom drawing is number 1 whatever the order shown.
        let bottom = rows.iter().find(|row| row.key == Key::Drawing(10)).unwrap();
        assert_eq!(bottom.label, "Trend line 1");
    }

    #[test]
    fn a_drawing_keeps_its_name_when_the_stack_is_reordered() {
        let config = IndicatorConfig::default();
        // Stacked 30, 10, 20 from the bottom: ids 10, 20, 30 are numbered 1, 2, 3 whatever the order.
        let drawings = [line(30), line(10), line(20)];
        let rows = rows(&inputs(&config, &[], &drawings), "");
        let label = |id| {
            rows.iter()
                .find(|row| row.key == Key::Drawing(id))
                .map(|row| row.label.as_str())
        };
        assert_eq!(label(10), Some("Trend line 1"));
        assert_eq!(label(20), Some("Trend line 2"));
        assert_eq!(label(30), Some("Trend line 3"));
        let order: Vec<Key> = rows
            .iter()
            .filter(|row| matches!(row.key, Key::Drawing(_)))
            .map(|row| row.key)
            .collect();
        assert_eq!(
            order,
            [Key::Drawing(20), Key::Drawing(10), Key::Drawing(30)]
        );
    }

    #[test]
    fn a_hidden_or_locked_drawing_says_so() {
        let config = IndicatorConfig::default();
        let mut hidden = line(1);
        hidden.set_hidden(true);
        let mut locked = line(2);
        locked.set_locked(true);
        let drawings = [hidden, locked];
        let rows = rows(&inputs(&config, &[], &drawings), "");
        let first = rows.iter().find(|r| r.key == Key::Drawing(1)).unwrap();
        let second = rows.iter().find(|r| r.key == Key::Drawing(2)).unwrap();
        assert_eq!((first.shown, first.locked), (Some(false), Some(false)));
        assert_eq!((second.shown, second.locked), (Some(true), Some(true)));
    }

    #[test]
    fn a_drawing_from_a_newer_version_is_listed_by_the_id_it_was_saved_with_and_nothing_else() {
        let config = IndicatorConfig::default();
        let future = Drawing::Unreadable(serde_json::json!({"Spiral": {"id": 9}}));
        let drawings = [line(1), future, line(2)];
        let rows = rows(&inputs(&config, &[], &drawings), "");
        let row = rows
            .iter()
            .find(|row| row.key == Key::Drawing(9))
            .expect("listed");
        assert_eq!(row.label, "From a newer version 1");
        assert_eq!(row.detail, "Update DegenView to see it");
        // It cannot be hidden, locked, restyled or given a tool's icon: only deleted.
        assert_eq!((row.shown, row.locked, row.tool), (None, None, None));
        // It sits where it was stacked, and the drawings around it are numbered as before.
        let order: Vec<Key> = rows
            .iter()
            .filter(|row| matches!(row.key, Key::Drawing(_)))
            .map(|row| row.key)
            .collect();
        assert_eq!(order, [Key::Drawing(2), Key::Drawing(9), Key::Drawing(1)]);
        let heading = rows
            .iter()
            .find(|row| row.key == Key::Heading(Section::Drawings))
            .unwrap();
        assert_eq!(heading.count, 3);
        // The filter finds it by what it says.
        let found = super::rows(&inputs(&config, &[], &drawings), "newer version");
        assert_eq!(labels(&found), ["Drawings", "From a newer version 1"]);
    }

    #[test]
    fn rulers_and_rows_that_are_not_drawings_are_not_objects() {
        let config = IndicatorConfig::default();
        let ruler = Drawing::Ruler {
            id: 1,
            a: Anchor {
                time_ms: 0,
                price: 1.0,
            },
            b: Anchor {
                time_ms: 1,
                price: 2.0,
            },
            pane: None,
        };
        // No id: not a drawing a newer version made, just something stored.
        let junk = Drawing::Unreadable(serde_json::json!("garbage"));
        let drawings = [ruler, junk];
        let rows = rows(&inputs(&config, &[], &drawings), "");
        assert_eq!(labels(&rows), ["Symbol", "BTCUSDT"]);
    }

    #[test]
    fn headings_count_their_section_and_drawings_carry_their_tool() {
        let mut config = IndicatorConfig::default();
        BuiltIn::Ema.set_applied(&mut config, true);
        let drawings = [line(1), line(2)];
        let rows = rows(&inputs(&config, &[], &drawings), "");
        let count = |section| {
            rows.iter()
                .find(|row| row.key == Key::Heading(section))
                .map(|row| row.count)
        };
        assert_eq!(count(Section::Symbol), Some(1));
        assert_eq!(count(Section::Indicators), Some(1));
        assert_eq!(count(Section::Drawings), Some(2));
        let drawing = rows.iter().find(|r| r.key == Key::Drawing(1)).unwrap();
        assert_eq!(drawing.tool, Some(Tool::TrendLine));
        // A filter narrows the rows but a heading still reports what the section holds.
        let filtered = super::rows(&inputs(&config, &[], &drawings), "line 1");
        let heading = filtered
            .iter()
            .find(|row| row.key == Key::Heading(Section::Drawings))
            .unwrap();
        assert_eq!(heading.count, 2);
    }

    #[test]
    fn a_drop_takes_the_place_of_the_row_it_lands_on() {
        let keys: Vec<Key> = (1..=4).map(Key::Drawing).collect();
        // Gaps are numbered 0 (above the first) to 4 (below the last).
        assert_eq!(drop_over(&keys, Key::Drawing(3), 0), Some(Key::Drawing(1)));
        assert_eq!(drop_over(&keys, Key::Drawing(3), 1), Some(Key::Drawing(2)));
        assert_eq!(drop_over(&keys, Key::Drawing(1), 4), Some(Key::Drawing(4)));
        assert_eq!(drop_over(&keys, Key::Drawing(1), 3), Some(Key::Drawing(3)));
        // The two gaps beside a row leave it where it is, as does a row that is not listed.
        assert_eq!(drop_over(&keys, Key::Drawing(3), 2), None);
        assert_eq!(drop_over(&keys, Key::Drawing(3), 3), None);
        assert_eq!(drop_over(&keys, Key::Drawing(9), 0), None);
        // Past the end is the end.
        assert_eq!(drop_over(&keys, Key::Drawing(1), 99), Some(Key::Drawing(4)));
        assert_eq!(drop_over(&[], Key::Drawing(1), 0), None);
    }

    #[test]
    fn only_overlays_scripts_and_readable_drawings_move_among_their_own_kind() {
        let config = IndicatorConfig::default();
        let mut with_ema = config;
        BuiltIn::Ema.set_applied(&mut with_ema, true);
        let scripts = [
            PineInstance::new(3, None, "One", "//@version=6"),
            PineInstance::new(4, None, "Two", "//@version=6"),
        ];
        let future = Drawing::Unreadable(serde_json::json!({"Spiral": {"id": 9}}));
        let drawings = [line(1), future, line(2)];
        let rows = rows(&inputs(&with_ema, &scripts, &drawings), "");
        let row = |key| rows.iter().find(|row| row.key == key).unwrap();

        assert_eq!(
            siblings(&rows, Key::Indicator(IndicatorKey::Script(4))),
            [
                Key::Indicator(IndicatorKey::Script(3)),
                Key::Indicator(IndicatorKey::Script(4))
            ],
            "the built-in indicator is not among them"
        );
        assert_eq!(
            siblings(&rows, Key::Drawing(1)),
            [Key::Drawing(2), Key::Drawing(9), Key::Drawing(1)],
            "an unreadable drawing holds its place in the stack"
        );
        assert!(draggable(row(Key::Drawing(1))));
        assert!(!draggable(row(Key::Drawing(9))), "from a newer version");
        assert!(draggable(row(Key::Indicator(IndicatorKey::Script(3)))));
        assert!(!draggable(row(Key::Indicator(IndicatorKey::BuiltIn(
            BuiltIn::Ema
        )))));
        assert!(!draggable(row(Key::Symbol)));
        assert!(!draggable(row(Key::Heading(Section::Drawings))));
        assert!(siblings(&rows, Key::Symbol).is_empty());
    }

    #[test]
    fn the_filter_keeps_matches_and_drops_empty_sections() {
        let mut config = IndicatorConfig::default();
        BuiltIn::Ema.set_applied(&mut config, true);
        let drawings = [line(1)];
        let rows = rows(&inputs(&config, &[], &drawings), "ema");
        assert_eq!(labels(&rows), ["Indicators", "EMA 20"]);
        let rows = super::rows(&inputs(&config, &[], &drawings), "TREND");
        assert_eq!(labels(&rows), ["Drawings", "Trend line 1"]);
        let none = super::rows(&inputs(&config, &[], &drawings), "zzz");
        assert!(none.is_empty());
        // Spaces around the filter do not matter.
        let spaced = super::rows(&inputs(&config, &[], &drawings), "  ema ");
        assert_eq!(labels(&spaced), ["Indicators", "EMA 20"]);
    }

    fn filed_in(mut drawing: Drawing, id: u64, name: &str) -> Drawing {
        let mut label = drawing.label().clone();
        label.folder = Some(Folder {
            id,
            name: name.into(),
        });
        drawing.set_label(label);
        drawing
    }

    fn named(mut drawing: Drawing, name: &str) -> Drawing {
        let mut label = drawing.label().clone();
        label.name = name.into();
        drawing.set_label(label);
        drawing
    }

    #[test]
    fn a_name_replaces_the_default_label_and_the_default_stays_findable() {
        let config = IndicatorConfig::default();
        let drawings = [line(1), named(line(2), "Entry")];
        let all = rows(&inputs(&config, &[], &drawings), "");
        let entry = all.iter().find(|r| r.key == Key::Drawing(2)).unwrap();
        assert_eq!((entry.label.as_str(), entry.named), ("Entry", true));
        assert_eq!(entry.detail, "Trend line 2");
        // The numbering does not depend on names.
        assert_eq!(
            all.iter().find(|r| r.key == Key::Drawing(1)).unwrap().label,
            "Trend line 1"
        );
        let by_name = rows(&inputs(&config, &[], &drawings), "entry");
        assert_eq!(labels(&by_name), ["Drawings", "Entry"]);
        let by_tool = rows(&inputs(&config, &[], &drawings), "trend line 2");
        assert_eq!(labels(&by_tool), ["Drawings", "Entry"]);
    }

    #[test]
    fn an_ai_drawing_is_flagged_and_keeps_its_name_and_number() {
        let config = IndicatorConfig::default();
        let mut marked = line(2);
        marked.set_ai(true);
        let drawings = [line(1), marked];
        let all = rows(&inputs(&config, &[], &drawings), "");
        let flag = |id| all.iter().find(|r| r.key == Key::Drawing(id)).unwrap();
        assert!(!flag(1).ai);
        assert!(flag(2).ai);
        assert_eq!(flag(2).label, "Trend line 2");
    }

    #[test]
    fn a_folder_row_leads_its_members_which_keep_their_stacking_order() {
        let config = IndicatorConfig::default();
        // Bottom to top: 1 in the folder, 2 loose, 3 in the folder.
        let drawings = [
            filed_in(line(1), 5, "Plan"),
            line(2),
            filed_in(line(3), 5, "Plan"),
        ];
        let all = rows(&inputs(&config, &[], &drawings), "");
        let keys: Vec<Key> = all.iter().skip(2).map(|r| r.key).collect();
        assert_eq!(
            keys,
            [
                Key::Heading(Section::Drawings),
                Key::Folder(5),
                Key::Drawing(3),
                Key::Drawing(1),
                Key::Drawing(2),
            ]
        );
        let folder = all.iter().find(|r| r.key == Key::Folder(5)).unwrap();
        assert_eq!((folder.label.as_str(), folder.count), ("Plan", 2));
        assert_eq!(
            all.iter().find(|r| r.key == Key::Drawing(3)).unwrap().group,
            Some(5)
        );
        assert_eq!(
            all.iter().find(|r| r.key == Key::Drawing(2)).unwrap().group,
            None
        );
        // The badge counts drawings, not the folder row.
        assert_eq!(all[2].count, 3);
    }

    #[test]
    fn a_folder_hides_and_locks_by_what_is_inside_it() {
        let config = IndicatorConfig::default();
        let mut hidden = filed_in(line(1), 5, "Plan");
        hidden.set_hidden(true);
        let mut locked = filed_in(line(2), 5, "Plan");
        locked.set_locked(true);
        let drawings = [hidden, locked];
        let all = rows(&inputs(&config, &[], &drawings), "");
        let folder = all.iter().find(|r| r.key == Key::Folder(5)).unwrap();
        assert_eq!((folder.shown, folder.locked), (Some(true), Some(false)));
    }

    #[test]
    fn the_filter_keeps_a_folder_with_what_matches_under_it() {
        let config = IndicatorConfig::default();
        let drawings = [
            named(filed_in(line(1), 5, "Plan"), "Entry"),
            named(filed_in(line(2), 5, "Plan"), "Stop"),
            named(line(3), "Stop loose"),
        ];
        let input = inputs(&config, &[], &drawings);
        assert_eq!(
            labels(&rows(&input, "stop")),
            ["Drawings", "Stop loose", "Plan", "Stop"]
        );
        assert_eq!(
            labels(&rows(&input, "plan")),
            ["Drawings", "Plan", "Stop", "Entry"],
            "a folder that matches shows everything in it"
        );
        assert_eq!(
            labels(&rows(&input, "entry")),
            ["Drawings", "Plan", "Entry"]
        );
        assert!(rows(&input, "nothing").is_empty());
    }
}
