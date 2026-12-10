//! The drawer's tabs at the sizes a person can leave it at: none of them draws past the room it is
//! given (the body scrolls instead), at a quarter of the width and at a hundredth of the height.
//! With `DEGENVIEW_GALLERY_DIR` set, each frame is also written as a picture to look at.

use std::time::Instant;

use eframe::egui::{Id, Ui, vec2};

use crate::pine::builtins::alert::frequency::AlertFrequency;
use crate::pine::compiler::program::VisualOutput;
use crate::pine::compiler::program::{InputControl, InputDefinition, InputSchema, InputValue};
use crate::pine::logs::{LogBatch, LogEvent, LogHistory, LogLevel};
use crate::pine::runtime::state::AlertEvent;
use crate::pine::strategy::{StrategyReport, Trade};
use crate::pine::syntax::token::{
    Diagnostic, DiagnosticCategory, DiagnosticSeverity, SourcePosition, SourceRange,
};
use crate::pine_studio::drawer;
use crate::pine_studio::profiler::Status;
use crate::pine_studio::profiler::ui::{self, TabView};
use crate::ui::pine::logs_view::{self, Feed, LogsState, ScriptEntry};
use crate::ui::render_tests::{Screen, gallery_dir};

const SIZES: [(f32, f32); 5] = [
    (320.0, 90.0),
    (480.0, 140.0),
    (900.0, 200.0),
    (1400.0, 300.0),
    (900.0, 640.0),
];

/// What the tabs draw that is data, not interface text: the script's own lines and alerts, the
/// compiler's messages and codes, log lines, a symbol, and the words the tests hand a tab as a
/// status or an input's title.
const DATA: &[&str] = &[
    "BTCUSDT",
    "total",
    "sq(",
    "plot(",
    "loop for i",
    "w = weight",
    "PINE",
    "log.info(",
    "input.int(",
    "strategy.entry(",
    "Crossed the signal line",
    "signal",
    "2023-11-14",
    "The argument 'length'",
    "Unused variable",
    "Undefined variable",
    "is called in a loop",
    "The input",
    "The script did not compile",
    "The chart has no bars yet",
    "Length: 20",
    "Opening range minutes",
    "Daily ATR length",
    "Division by zero.",
    "Fast length",
    "Slow length",
    "A rather long label that cannot fit a narrow row",
];

/// Draws `body` over several frames in a window of `size`, asserting it takes no more than the
/// window, and writes the last frame when a gallery folder is set. It is drawn twice: in English
/// and in the pseudo-locale, whose longer text must fit as well.
fn fits(tab: &str, state: &str, size: (f32, f32), mut body: impl FnMut(&mut Ui)) {
    use crate::i18n::{Locale, with_locale};
    for (locale, suffix) in [(Locale::ENGLISH, ""), (Locale::PSEUDO, "-pseudo")] {
        with_locale(locale, || {
            let mut screen = Screen::new(vec2(size.0, size.1));
            let mut last = None;
            for _ in 0..4 {
                last = Some(screen.run(Vec::new(), |ui| {
                    let room = ui.max_rect();
                    ui.painter()
                        .rect_filled(room, 0.0, crate::ui::theme::background());
                    body(ui);
                    let used = ui.min_rect();
                    assert!(
                        used.height() <= room.height() + 1.0 && used.width() <= room.width() + 1.0,
                        "{tab} ({state}{suffix}) at {size:?} used {:?} of {:?}",
                        used.size(),
                        room.size()
                    );
                }));
            }
            if locale == Locale::PSEUDO {
                let loose = crate::ui::trade::pseudo_text::untranslated(
                    last.as_ref().expect("a frame"),
                    DATA,
                );
                assert!(
                    loose.is_empty(),
                    "{tab} ({state}) has text that skipped tr!: {loose:?}"
                );
            }
            if gallery_dir().is_some() {
                screen.save(
                    &format!("drawer-{tab}-{state}{suffix}-{}x{}", size.0, size.1),
                    last.expect("a frame"),
                );
            }
        });
    }
}

fn diagnostic(code: &str, severity: DiagnosticSeverity, line: usize, message: &str) -> Diagnostic {
    Diagnostic {
        code: code.into(),
        severity,
        category: DiagnosticCategory::Semantic,
        message: message.into(),
        range: SourceRange::new(
            SourcePosition::new(line, 4, line * 20),
            SourcePosition::new(line, 9, line * 20 + 5),
        ),
    }
}

fn trade(id: usize, long: bool, profit: f64) -> Trade {
    Trade {
        id,
        entry_id: "Long".into(),
        exit_id: "Exit".into(),
        is_long: long,
        quantity: 1.0,
        entry_bar: id * 3,
        entry_time: 0,
        entry_price: 100.0 + id as f64,
        exit_bar: id * 3 + 2,
        exit_time: 0,
        exit_price: 101.0 + id as f64,
        commission: 0.0,
        profit,
        ..Trade::default()
    }
}

fn alert(id: usize, live: bool) -> AlertEvent {
    AlertEvent {
        id,
        site: 0,
        bar: id,
        time: 1_700_000_000_000 + id as i64 * 60_000,
        message: format!("Crossed the signal line on bar {id}"),
        frequency: AlertFrequency::OncePerBar,
        is_realtime: live,
        is_confirmed: true,
    }
}

fn strategy(trades: usize) -> StrategyReport {
    strategy_of((1..=trades).map(|id| if id % 3 == 0 { -40.0 } else { 65.0 }))
}

/// A strategy that closed a trade for each of `profits`, three bars apart, on 10,000 of capital,
/// its equity the closed profits plus a little open-trade drift.
fn strategy_of(profits: impl Iterator<Item = f64>) -> StrategyReport {
    let trades: Vec<Trade> = profits
        .enumerate()
        .map(|(index, profit)| trade(index + 1, index % 2 == 1, profit))
        .collect();
    let capital = 10_000.0;
    let bars = trades.len() * 3 + 6;
    let equity = (0..bars)
        .map(|bar| {
            let closed: f64 = trades
                .iter()
                .filter(|trade| trade.exit_bar <= bar)
                .map(|trade| trade.profit)
                .sum();
            capital + closed + (bar as f64 * 0.9).sin() * 12.0
        })
        .collect();
    StrategyReport {
        declared: Default::default(),
        settings: crate::pine::strategy::StrategySettings {
            initial_capital: capital,
            ..Default::default()
        },
        trades,
        open_trades: Vec::new(),
        equity,
        times: Vec::new(),
        closes: Vec::new(),
        open_profit: 0.0,
        chart: crate::model::ChartKind::Standard,
    }
}

/// The painted figures reach the accessibility tree: a screen reader finds each one by name.
#[test]
fn the_report_figures_are_named_for_a_screen_reader() {
    use crate::pine::strategy::monte_carlo::MonteCarlo;
    use crate::ui::accessibility::AccessNodes;
    use crate::ui::pine::report::PineReportFormat;
    use eframe::egui::{Context, Pos2, RawInput, Rect};

    let report = strategy(24);
    let simulated = MonteCarlo::run(&report).unwrap();
    let wanted = [
        format!(
            "Net profit {}, {}",
            PineReportFormat::signed_money(report.net_profit()),
            PineReportFormat::percent(report.return_fraction(), true)
        ),
        format!(
            "Win rate: {}, {} of 24",
            PineReportFormat::percent(report.win_rate().unwrap(), false),
            report.win_count()
        ),
        "Closed trades: 24".to_owned(),
        format!(
            "Chance of a loss: {}",
            PineReportFormat::percent(simulated.loss_probability, false)
        ),
    ];

    let ctx = Context::default();
    let mut nodes = AccessNodes::start(&ctx);
    let visual = VisualOutput {
        strategy: Some(report),
        ..Default::default()
    };
    for frame in 0..3 {
        let raw = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900.0, 1400.0))),
            time: Some(f64::from(frame) * 0.1),
            ..Default::default()
        };
        nodes.absorb(ctx.run_ui(raw, |ui| {
            drawer::report(ui, Some(&visual), &Default::default(), None, None, true);
        }));
    }
    for label in &wanted {
        assert!(nodes.find(label).is_some(), "no node named {label:?}");
    }
}

#[test]
fn inputs_fit_the_drawer() {
    use crate::pine::syntax::token::ValueType;
    let definition = |id: &str, kind, default| InputDefinition {
        id: id.into(),
        kind,
        control: InputControl::Standard,
        default_value: default,
        title: Some(format!("The {id} input")),
        tooltip: None,
        group: None,
        inline: None,
        confirm: false,
        min_value: None,
        max_value: None,
        step: None,
        options: None,
        option_titles: None,
        display: crate::pine::outputs::DISPLAY_ALL,
        active: None,
    };
    let six = InputSchema {
        inputs: (0..6)
            .map(|index| {
                definition(
                    &format!("input{index}"),
                    ValueType::Int,
                    InputValue::Int(14),
                )
            })
            .collect(),
    };
    let cases = [("none", InputSchema::default()), ("six", six)];
    for (state, schema) in &cases {
        for size in SIZES {
            let values = crate::pine::inputs::values::InputValues::new();
            fits("inputs", state, size, |ui| {
                crate::pine_studio::inputs::show(ui, schema, &values);
            });
        }
    }
}

#[test]
fn properties_fit_the_drawer() {
    use crate::pine::strategy::StrategySettings;
    for size in SIZES {
        let values = crate::pine::inputs::values::InputValues::new();
        fits("properties", "defaults", size, |ui| {
            super::properties::show(ui, &StrategySettings::default(), &values);
        });
    }
}

#[test]
fn performance_fits_the_drawer() {
    for (state, report) in [
        ("empty", strategy(0)),
        ("some", strategy(7)),
        ("many", strategy(60)),
    ] {
        for size in SIZES {
            fits("performance", state, size, |ui| {
                super::tab_chrome::scroll(ui, "performance", |ui| {
                    super::performance::performance(ui, &report);
                });
            });
        }
    }
}

#[test]
fn problems_fit_the_drawer() {
    use DiagnosticSeverity::{Error, Warning};
    let long =
        "The argument 'length' of ta.sma() must be a series int, but a series float was given here";
    let cases: [(&str, Vec<Diagnostic>); 4] = [
        ("none", Vec::new()),
        ("errors", vec![diagnostic("PINE1001", Error, 3, long); 6]),
        (
            "warnings",
            vec![diagnostic(
                "PINE7001",
                Warning,
                9,
                "plot() is called in a loop",
            )],
        ),
        (
            "mixed",
            vec![
                diagnostic("PINE1001", Error, 3, long),
                diagnostic("PINE2002", Warning, 8, "Unused variable 'x'"),
            ],
        ),
    ];
    for (state, list) in &cases {
        for size in SIZES {
            let mut copied = None::<Instant>;
            fits("problems", state, size, |ui| {
                drawer::problems(ui, list, &mut copied);
            });
        }
    }
}

/// The toolbar's button, clicked for real, puts every problem on the clipboard in one command (a
/// second copy in the same frame would leave only the last).
#[test]
fn the_copy_button_copies_every_problem_at_once() {
    use DiagnosticSeverity::{Error, Warning};
    use eframe::egui::{Event, Modifiers, PointerButton, pos2};
    let list = vec![
        diagnostic("E1", Error, 3, "first error"),
        diagnostic("E2", Error, 5, "second error"),
        diagnostic("E3", Error, 7, "third error"),
        diagnostic("W1", Warning, 9, "a warning"),
    ];
    let mut screen = Screen::new(vec2(900.0, 300.0));
    let mut copied = None::<Instant>;
    let mut copies: Vec<String> = Vec::new();
    let frame = |screen: &mut Screen, events: Vec<Event>, copied: &mut Option<Instant>| {
        let output = screen.run(events, |ui| {
            drawer::problems(ui, &list, copied);
        });
        output
            .platform_output
            .commands
            .into_iter()
            .filter_map(|command| match command {
                eframe::egui::OutputCommand::CopyText(text) => Some(text),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    frame(&mut screen, Vec::new(), &mut copied);
    // The button is somewhere along the toolbar: click along it until one lands.
    'scan: for x in (700..890).step_by(6) {
        let at = pos2(x as f32, 23.0);
        frame(&mut screen, vec![Event::PointerMoved(at)], &mut copied);
        for pressed in [true, false] {
            copies.extend(frame(
                &mut screen,
                vec![Event::PointerButton {
                    pos: at,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }],
                &mut copied,
            ));
        }
        if !copies.is_empty() {
            break 'scan;
        }
    }
    assert_eq!(copies.len(), 1, "one copy: {copies:?}");
    let lines: Vec<&str> = copies[0].lines().collect();
    assert_eq!(lines.len(), 4, "every problem is in it: {:?}", copies[0]);
    assert!(lines[0].contains("first error") && lines[3].contains("a warning"));
}

#[test]
fn problems_are_counted_in_words() {
    use DiagnosticSeverity::{Error, Warning};
    let one = |severity| diagnostic("X", severity, 1, "m");
    assert_eq!(drawer::problems_summary(&[]), "No problems");
    assert_eq!(drawer::problems_summary(&[one(Error)]), "1 error");
    assert_eq!(
        drawer::problems_summary(&[one(Warning), one(Warning)]),
        "2 warnings"
    );
    assert_eq!(
        drawer::problems_summary(&[one(Error), one(Error), one(Warning)]),
        "2 errors \u{b7} 1 warning"
    );
}

#[test]
fn report_fits_the_drawer() {
    let cases: [(&str, Option<VisualOutput>); 6] = [
        ("none", None),
        (
            "alerts",
            Some(VisualOutput {
                alerts: (0..7).map(|i| alert(i, i % 3 == 0)).collect(),
                ..Default::default()
            }),
        ),
        (
            "strategy",
            Some(VisualOutput {
                strategy: Some(strategy(24)),
                ..Default::default()
            }),
        ),
        (
            "strategy-no-trades",
            Some(VisualOutput {
                strategy: Some(strategy(0)),
                ..Default::default()
            }),
        ),
        (
            "few-trades",
            Some(VisualOutput {
                strategy: Some(strategy(4)),
                ..Default::default()
            }),
        ),
        (
            "both",
            Some(VisualOutput {
                strategy: Some(strategy(130)),
                alerts: (0..120).map(|i| alert(i, i % 4 == 0)).collect(),
                ..Default::default()
            }),
        ),
    ];
    for (state, visual) in &cases {
        for size in SIZES {
            fits("report", state, size, |ui| {
                drawer::report(ui, visual.as_ref(), &Default::default(), None, None, true);
            });
        }
    }
}

/// The Report tab's Optimizer view fits a narrow and a wide drawer in each of its scenes.
#[test]
fn the_optimizer_view_fits_the_drawer() {
    use super::ReportView;
    use crate::pine_studio::optimizer::{Scene, sample_view};
    let visual = VisualOutput {
        strategy: Some(dated_strategy()),
        ..Default::default()
    };
    for (name, scene) in [
        ("fresh", Scene::Fresh),
        ("results", Scene::Results),
        ("running", Scene::Running),
    ] {
        let sample = sample_view(scene);
        for size in [(380.0, 640.0), (1000.0, 640.0)] {
            fits("report-optimizer", name, size, |ui| {
                ui.data_mut(|d| {
                    d.insert_temp(Id::unique("script-report-view"), ReportView::Optimizer);
                });
                drawer::report(
                    ui,
                    Some(&visual),
                    &Default::default(),
                    Some(&sample.view()),
                    None,
                    true,
                );
            });
        }
    }
}

/// Run asks the preview to run, and the segment is listed only with a view.
#[test]
fn clicking_run_asks_for_a_run() {
    use super::ReportView;
    use crate::pine_studio::optimizer::{Action, Scene, sample_view};
    use eframe::egui::{Event, Modifiers, PointerButton, pos2};
    let visual = VisualOutput {
        strategy: Some(dated_strategy()),
        ..Default::default()
    };
    let sample = sample_view(Scene::Results);
    let mut screen = Screen::new(vec2(380.0, 2400.0));
    let frame = |screen: &mut Screen, events: Vec<Event>| {
        let mut actions = Vec::new();
        screen.run(events, |ui| {
            ui.data_mut(|d| {
                d.insert_temp(Id::unique("script-report-view"), ReportView::Optimizer);
            });
            let view = sample.view();
            actions = drawer::report(
                ui,
                Some(&visual),
                &Default::default(),
                Some(&view),
                None,
                true,
            )
            .optimizer;
        });
        actions
    };
    frame(&mut screen, Vec::new());
    let mut seen = Vec::new();
    'scan: for y in (40..2400).step_by(6) {
        for x in [330.0, 345.0, 360.0] {
            let at = pos2(x, y as f32);
            frame(&mut screen, vec![Event::PointerMoved(at)]);
            for pressed in [true, false] {
                seen.extend(frame(
                    &mut screen,
                    vec![Event::PointerButton {
                        pos: at,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers: Modifiers::NONE,
                    }],
                ));
            }
            if seen.contains(&Action::Run) {
                break 'scan;
            }
        }
    }
    assert!(seen.contains(&Action::Run), "no Run among {seen:?}");
}

fn history_entry(id: u64, at_ms: i64, net: f64) -> crate::pine_studio::run_history::Entry {
    use crate::model::pine::instance::StoredInput;
    use crate::pine_studio::run_history::{Entry, InputRow, Origin, StoredFigures};
    use degenview_market_core::DataSource;
    Entry {
        id,
        at_ms,
        origin: Origin::Preview,
        label: None,
        pinned: false,
        key: format!("k{id}"),
        source_hash: "h".into(),
        symbol: "BTCUSDT".into(),
        data_source: DataSource::Binance,
        timeframe: "1h".into(),
        bars: 500,
        first_bar_ms: 1_700_000_000_000,
        last_bar_ms: 1_705_000_000_000,
        inputs: vec![InputRow {
            id: "len".into(),
            title: "Length".into(),
            value: StoredInput::Int(20),
        }],
        properties: Default::default(),
        figures: Some(StoredFigures {
            trades: 42,
            net_profit: net,
            net_percent: net / 100.0,
            profit_factor: Some(1.4),
            max_drawdown: 900.0,
            max_drawdown_fraction: 0.12,
            win_rate: Some(0.55),
            sharpe: Some(1.1),
            sortino: None,
        }),
        optimizer: None,
    }
}

/// The Report tab's History view fits a narrow and a wide drawer: empty, a list, and one run open.
#[test]
fn the_history_view_fits_the_drawer() {
    use super::ReportView;
    use crate::pine_studio::run_history::View;
    let visual = VisualOutput {
        strategy: Some(dated_strategy()),
        ..Default::default()
    };
    let mut entries = vec![
        history_entry(3, 3_000, 1234.5),
        history_entry(2, 2_000, -80.0),
        history_entry(1, 1_000, 0.0),
    ];
    entries[1].pinned = true;
    entries[0].label = Some("A rather long label that cannot fit a narrow row".into());
    for (name, list, selected) in [
        ("empty", Vec::new(), vec![]),
        ("list", entries.clone(), vec![]),
        ("one", entries.clone(), vec![3]),
    ] {
        for size in [(380.0, 900.0), (1000.0, 900.0)] {
            fits("report-history", name, size, |ui| {
                ui.data_mut(|d| {
                    d.insert_temp(Id::unique("script-report-view"), ReportView::History);
                });
                let view = View {
                    entries: &list,
                    selected: &selected,
                    now_key: Some("k3"),
                    current_hash: Some("other"),
                    renaming: None,
                    opt_selected: None,
                    note: None,
                    pinned_full: false,
                };
                drawer::report(
                    ui,
                    Some(&visual),
                    &Default::default(),
                    None,
                    Some(&view),
                    true,
                );
            });
        }
    }
}

/// A click on the first row of the History list selects that run (the pinned one is first).
#[test]
fn clicking_a_history_row_selects_it() {
    use super::ReportView;
    use crate::pine_studio::run_history::{Action, View};
    use eframe::egui::{Event, Modifiers, PointerButton, pos2};
    let visual = VisualOutput {
        strategy: Some(dated_strategy()),
        ..Default::default()
    };
    let mut entries = vec![
        history_entry(3, 3_000, 10.0),
        history_entry(2, 2_000, 20.0),
        history_entry(1, 1_000, 30.0),
    ];
    entries[1].pinned = true;
    let mut screen = Screen::new(vec2(380.0, 900.0));
    let frame = |screen: &mut Screen, events: Vec<Event>| {
        let mut actions = Vec::new();
        screen.run(events, |ui| {
            ui.data_mut(|d| {
                d.insert_temp(Id::unique("script-report-view"), ReportView::History);
            });
            let view = View {
                entries: &entries,
                selected: &[],
                now_key: None,
                current_hash: None,
                renaming: None,
                opt_selected: None,
                note: None,
                pinned_full: false,
            };
            actions = drawer::report(
                ui,
                Some(&visual),
                &Default::default(),
                None,
                Some(&view),
                true,
            )
            .history;
        });
        actions
    };
    frame(&mut screen, Vec::new());
    let mut seen = Vec::new();
    'scan: for y in (40..400).step_by(4) {
        let at = pos2(150.0, y as f32);
        frame(&mut screen, vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            seen.extend(frame(
                &mut screen,
                vec![Event::PointerButton {
                    pos: at,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                }],
            ));
        }
        if !seen.is_empty() {
            break 'scan;
        }
    }
    assert_eq!(seen.first(), Some(&Action::Select(2)), "saw {seen:?}");
}

/// Two picked runs side by side fit the drawer, narrow and wide.
#[test]
fn the_history_compare_view_fits_the_drawer() {
    use super::ReportView;
    use crate::model::pine::instance::StoredInput;
    use crate::pine_studio::run_history::View;
    let visual = VisualOutput {
        strategy: Some(dated_strategy()),
        ..Default::default()
    };
    let before = history_entry(1, 1_000, 100.0);
    let mut after = history_entry(2, 2_000, 1234.5);
    after.inputs[0].value = StoredInput::Int(30);
    after.source_hash = "changed".into();
    after.bars = 700;
    let entries = vec![after, before];
    for (name, figures) in [("figures", true), ("no-figures", false)] {
        let mut list = entries.clone();
        if !figures {
            list[0].figures = None;
        }
        for size in [(380.0, 1100.0), (1000.0, 1100.0)] {
            fits("report-history-compare", name, size, |ui| {
                ui.data_mut(|d| {
                    d.insert_temp(Id::unique("script-report-view"), ReportView::History);
                });
                let view = View {
                    entries: &list,
                    selected: &[1, 2],
                    now_key: None,
                    current_hash: Some("changed"),
                    renaming: None,
                    opt_selected: None,
                    note: None,
                    pinned_full: false,
                };
                drawer::report(
                    ui,
                    Some(&visual),
                    &Default::default(),
                    None,
                    Some(&view),
                    true,
                );
            });
        }
    }
}

fn optimizer_history_entry() -> crate::pine_studio::run_history::Entry {
    use crate::model::pine::instance::StoredInput;
    use crate::pine_studio::run_history::{
        OptimizerRecord, Origin, StoredAxis, StoredCell, StoredHeatmap, StoredResult, StoredRow,
        StoredSearch,
    };
    let mut entry = history_entry(5, 5_000, 900.0);
    entry.origin = Origin::Optimizer;
    let figures = entry.figures.clone().expect("figures");
    let axis = |id: &str, title: &str, from: i64| StoredAxis {
        id: id.into(),
        title: title.into(),
        values: (0..2).map(|i| StoredInput::Int(from + i)).collect(),
    };
    let mut rows = Vec::new();
    for x in 0..2 {
        for y in 0..2 {
            rows.push(StoredRow {
                index: rows.len(),
                values: vec![StoredInput::Int(10 + x), StoredInput::Int(20 + y)],
                in_sample: StoredResult::Ok(figures.clone()),
                out_of_sample: None,
            });
        }
    }
    let cell = |kept: usize| {
        Some(StoredCell {
            score: 900.0 - kept as f64,
            net_profit: 900.0 - kept as f64,
            kept: Some(kept),
        })
    };
    entry.optimizer = Some(OptimizerRecord {
        metric: "net_profit".into(),
        search: StoredSearch::Grid,
        min_trades: 1,
        in_sample: 100,
        axes: vec![
            axis("fast", "Fast length", 10),
            axis("slow", "Slow length", 20),
        ],
        total: 4,
        runs: 250,
        failed: 3,
        elapsed_ms: 42_000,
        cut_time: None,
        cancelled: true,
        rows,
        heatmap: Some(StoredHeatmap {
            xs: vec![StoredInput::Int(10), StoredInput::Int(11)],
            ys: vec![StoredInput::Int(20), StoredInput::Int(21)],
            cells: vec![cell(0), cell(1), cell(2), cell(3)],
        }),
    });
    entry
}

/// An optimizer run with two axes and a heatmap shows its table and squares inside the drawer.
#[test]
fn an_optimizer_history_entry_fits_the_drawer() {
    use super::ReportView;
    use crate::pine_studio::run_history::View;
    let visual = VisualOutput {
        strategy: Some(dated_strategy()),
        ..Default::default()
    };
    let entry = optimizer_history_entry();
    let list = vec![entry];
    for (name, selected_row) in [("none", None), ("row", Some(1))] {
        for size in [(380.0, 1600.0), (1000.0, 1600.0)] {
            fits("report-history-optimizer", name, size, |ui| {
                ui.data_mut(|d| {
                    d.insert_temp(Id::unique("script-report-view"), ReportView::History);
                });
                let view = View {
                    entries: &list,
                    selected: &[5],
                    now_key: None,
                    current_hash: None,
                    renaming: None,
                    opt_selected: selected_row,
                    note: None,
                    pinned_full: false,
                };
                drawer::report(
                    ui,
                    Some(&visual),
                    &Default::default(),
                    None,
                    Some(&view),
                    true,
                );
            });
        }
    }
}

/// A change reads green when better, red when worse and quiet otherwise.
#[test]
fn a_change_is_toned_by_whether_it_helped() {
    use super::history_compare::tone_color;
    use crate::pine_studio::run_history::compare::Tone;
    use crate::ui::theme;
    assert_eq!(tone_color(Tone::Better), theme::UP);
    assert_eq!(tone_color(Tone::Worse), theme::DOWN);
    assert_eq!(tone_color(Tone::Same), theme::text_secondary());
    assert_eq!(tone_color(Tone::Unknown), theme::text_secondary());
}

/// The Report tab in both themes, narrow and wide, with a strategy that wins, one that loses, one
/// with too few trades to simulate and one with none, and the pointer on a chart.
#[test]
#[ignore = "writes pictures"]
fn gallery_of_the_report() {
    use crate::ui::theme::{self, AppTheme, RestoreDefaultTheme};
    use eframe::egui::{Event, pos2};
    let _restore = RestoreDefaultTheme;
    let losing = strategy_of((1..=36).map(|id| if id % 3 == 0 { 70.0 } else { -45.0 }));
    // More trades than the simulation takes; the equity stays short so the picture is quick.
    let mut too_many = strategy(4);
    too_many.trades = (1..=20_001).map(|id| trade(id, true, 1.0)).collect();
    let cases = [
        ("winning", strategy(24)),
        ("losing", losing),
        ("few", strategy(4)),
        ("too-many", too_many),
        ("empty", strategy(0)),
    ];
    let sizes = [("narrow", 380.0, 1_000.0), ("wide", 1_000.0, 900.0)];
    for (theme_name, app_theme) in [("dark", AppTheme::Dark), ("light", AppTheme::Light)] {
        for (state, report) in &cases {
            let visual = VisualOutput {
                strategy: Some(report.clone()),
                ..Default::default()
            };
            for (size_name, width, height) in sizes {
                let hovers: &[(&str, Option<(f32, f32)>)] = match (*state, size_name) {
                    ("winning", "narrow") => &[("", None), ("-equity", Some((200.0, 395.0)))],
                    ("winning", "wide") => &[("", None), ("-fan", Some((300.0, 640.0)))],
                    _ => &[("", None)],
                };
                for (suffix, hover) in hovers {
                    let mut screen = Screen::new(vec2(width, height));
                    theme::apply(&screen.ctx, app_theme);
                    let mut last = None;
                    for _ in 0..4 {
                        let events = hover
                            .map(|(x, y)| vec![Event::PointerMoved(pos2(x, y))])
                            .unwrap_or_default();
                        last = Some(screen.run(events, |ui| {
                            ui.painter()
                                .rect_filled(ui.max_rect(), 0.0, theme::background());
                            drawer::report(
                                ui,
                                Some(&visual),
                                &Default::default(),
                                None,
                                None,
                                true,
                            );
                        }));
                    }
                    screen.save(
                        &format!("report-{state}-{size_name}-{theme_name}{suffix}"),
                        last.expect("a frame"),
                    );
                }
            }
        }
    }
}

/// A strategy with long and short trades over about seven months of two-day bars, so the monthly
/// returns exist and Sharpe and Sortino show.
fn dated_strategy() -> StrategyReport {
    let mut report = strategy_of((1..=36).map(|id| match id % 4 {
        0 => -55.0,
        1 => 80.0,
        2 => 45.0,
        _ => -20.0,
    }));
    let start = 1_704_067_200_000_i64; // 2024-01-01 UTC
    let day = 86_400_000_i64;
    let bars = report.equity.len();
    report.times = (0..bars).map(|bar| start + bar as i64 * 2 * day).collect();
    report.closes = (0..bars)
        .map(|bar| 100.0 + bar as f64 * 0.15 + (bar as f64 * 0.4).sin() * 3.0)
        .collect();
    for trade in &mut report.trades {
        trade.entry_time = report.times[trade.entry_bar.min(bars - 1)];
        trade.exit_time = report.times[trade.exit_bar.min(bars - 1)];
    }
    report
}

/// The Report tab's Performance and Properties views fit every drawer size.
#[test]
fn the_report_views_fit_the_drawer() {
    use super::ReportView;
    let visual = VisualOutput {
        strategy: Some(dated_strategy()),
        ..Default::default()
    };
    let overridden = crate::pine_studio::properties::to_values(
        &crate::pine::strategy::properties::StrategyProperties {
            initial_capital: Some(25_000.0),
            ..Default::default()
        },
    );
    for (name, view, values) in [
        ("performance", ReportView::Performance, Default::default()),
        ("properties", ReportView::Properties, overridden),
    ] {
        for size in SIZES {
            fits(&format!("report-{name}"), "dated", size, |ui| {
                ui.data_mut(|d| d.insert_temp(Id::unique("script-report-view"), view));
                drawer::report(ui, Some(&visual), &values, None, None, true);
            });
        }
    }
}

/// The Report tab's Optimizer view in both themes, narrow and wide, idle, running and with results
/// (the selected row's own run is ready, so its simulation card shows).
#[test]
#[ignore = "writes pictures"]
fn gallery_of_the_strategy_optimizer() {
    use crate::pine_studio::optimizer::{Scene, sample_view};
    use crate::ui::theme::{self, AppTheme, RestoreDefaultTheme};
    let _restore = RestoreDefaultTheme;
    let visual = VisualOutput {
        strategy: Some(dated_strategy()),
        ..Default::default()
    };
    for (scene_name, scene) in [
        ("idle", Scene::Fresh),
        ("running", Scene::Running),
        ("results", Scene::Results),
    ] {
        let mut sample = sample_view(scene);
        if scene == Scene::Results {
            // 48 rows, the best one selected and its own run ready.
            sample.panel.rows.truncate(48);
            sample.panel.order = crate::pine::strategy::optimizer::rank(
                &sample.panel.rows,
                sample.panel.metric,
                sample.panel.min_trades,
            );
            sample.panel.selected = sample.panel.order.first().copied();
            sample.panel.picked = Some(Ok(dated_strategy()));
        }
        for (theme_name, app_theme) in [("dark", AppTheme::Dark), ("light", AppTheme::Light)] {
            for (size_name, width, height) in
                [("narrow", 380.0, 3_200.0), ("wide", 1_000.0, 3_600.0)]
            {
                let mut screen = Screen::new(vec2(width, height));
                theme::apply(&screen.ctx, app_theme);
                let mut last = None;
                for _ in 0..4 {
                    last = Some(screen.run(Vec::new(), |ui| {
                        ui.painter()
                            .rect_filled(ui.max_rect(), 0.0, theme::background());
                        ui.data_mut(|d| {
                            d.insert_temp(
                                Id::unique("script-report-view"),
                                super::ReportView::Optimizer,
                            );
                        });
                        drawer::report(
                            ui,
                            Some(&visual),
                            &Default::default(),
                            Some(&sample.view()),
                            None,
                            true,
                        );
                    }));
                }
                screen.save(
                    &format!("strategy-optimizer-{scene_name}-{size_name}-{theme_name}"),
                    last.expect("a frame"),
                );
            }
        }
    }
}

/// The Report tab's History view in both themes, narrow and wide: empty, list, one run, compare
/// and an optimizer entry.
#[test]
#[ignore = "writes pictures"]
fn gallery_of_the_strategy_history() {
    use crate::model::pine::instance::StoredInput;
    use crate::pine_studio::run_history::View;
    use crate::ui::theme::{self, AppTheme, RestoreDefaultTheme};
    let _restore = RestoreDefaultTheme;
    let visual = VisualOutput {
        strategy: Some(dated_strategy()),
        ..Default::default()
    };
    let mut list = vec![
        history_entry(3, 3_000, 1234.5),
        history_entry(2, 2_000, -80.0),
        history_entry(1, 1_000, 0.0),
    ];
    list[1].pinned = true;
    list[0].label = Some("Wider stop".into());
    list[2].origin = crate::pine_studio::run_history::Origin::Assistant;
    list[2].source_hash = "old".into();
    let mut after = history_entry(4, 4_000, 2100.0);
    after.inputs[0].value = StoredInput::Int(30);
    after.bars = 700;
    let mut compare = vec![after, history_entry(1, 1_000, 100.0)];
    compare[1].source_hash = "old".into();
    let mut optimizer = vec![optimizer_history_entry()];
    optimizer.extend(list.clone());
    let scenes = [
        ("empty", Vec::new(), vec![], None),
        ("list", list.clone(), vec![], None),
        ("detail", list.clone(), vec![3], None),
        ("compare", compare, vec![1, 4], None),
        ("optimizer", optimizer, vec![5], Some(1)),
    ];
    for (scene, entries, selected, opt_selected) in &scenes {
        for (theme_name, app_theme) in [("dark", AppTheme::Dark), ("light", AppTheme::Light)] {
            for (size_name, width) in [("narrow", 380.0), ("wide", 1_000.0)] {
                let mut screen = Screen::new(vec2(width, 1_600.0));
                theme::apply(&screen.ctx, app_theme);
                let mut last = None;
                for _ in 0..4 {
                    last = Some(screen.run(Vec::new(), |ui| {
                        ui.painter()
                            .rect_filled(ui.max_rect(), 0.0, theme::background());
                        ui.data_mut(|d| {
                            d.insert_temp(
                                Id::unique("script-report-view"),
                                super::ReportView::History,
                            );
                        });
                        let view = View {
                            entries,
                            selected,
                            now_key: Some("k3"),
                            current_hash: Some("h"),
                            renaming: None,
                            opt_selected: *opt_selected,
                            note: None,
                            pinned_full: false,
                        };
                        drawer::report(
                            ui,
                            Some(&visual),
                            &Default::default(),
                            None,
                            Some(&view),
                            true,
                        );
                    }));
                }
                screen.save(
                    &format!("strategy-history-{scene}-{size_name}-{theme_name}"),
                    last.expect("a frame"),
                );
            }
        }
    }
}

/// The Report tab's Performance and Properties views in both themes, narrow and wide, the second
/// with one override set so the changed value shows.
#[test]
#[ignore = "writes pictures"]
fn gallery_of_the_strategy_performance() {
    strategy_view_gallery(
        "performance",
        super::ReportView::Performance,
        Default::default(),
    );
}

#[test]
#[ignore = "writes pictures"]
fn gallery_of_the_strategy_properties() {
    let overridden = crate::pine_studio::properties::to_values(
        &crate::pine::strategy::properties::StrategyProperties {
            initial_capital: Some(25_000.0),
            ..Default::default()
        },
    );
    strategy_view_gallery("properties", super::ReportView::Properties, overridden);
}

fn strategy_view_gallery(
    name: &str,
    view: super::ReportView,
    values: crate::pine::inputs::values::InputValues,
) {
    use crate::ui::theme::{self, AppTheme, RestoreDefaultTheme};
    let _restore = RestoreDefaultTheme;
    let visual = VisualOutput {
        strategy: Some(dated_strategy()),
        ..Default::default()
    };
    for (theme_name, app_theme) in [("dark", AppTheme::Dark), ("light", AppTheme::Light)] {
        for (size_name, width, height) in [("narrow", 380.0, 900.0), ("wide", 1_000.0, 900.0)] {
            let mut screen = Screen::new(vec2(width, height));
            theme::apply(&screen.ctx, app_theme);
            let mut last = None;
            for _ in 0..4 {
                last = Some(screen.run(Vec::new(), |ui| {
                    ui.painter()
                        .rect_filled(ui.max_rect(), 0.0, theme::background());
                    ui.data_mut(|d| d.insert_temp(Id::unique("script-report-view"), view));
                    drawer::report(ui, Some(&visual), &values, None, None, true);
                }));
            }
            screen.save(
                &format!("strategy-{name}-{size_name}-{theme_name}"),
                last.expect("a frame"),
            );
        }
    }
}

#[test]
fn report_says_what_it_holds() {
    let report = strategy(24);
    assert_eq!(drawer::report_summary(None, 0), "No report");
    assert_eq!(drawer::report_summary(None, 3), "Indicator \u{b7} 3 alerts");
    assert_eq!(
        drawer::report_summary(Some(&report), 0),
        "Strategy \u{b7} 24 trades"
    );
    assert_eq!(
        drawer::report_summary(Some(&report), 1),
        "Strategy \u{b7} 24 trades \u{b7} 1 alert"
    );
}

fn log_event(sequence: u64, level: LogLevel, message: &str) -> LogEvent {
    LogEvent {
        sequence,
        level,
        message: message.to_owned(),
        time_ms: 1_700_000_000_000 + sequence as i64 * 60_000,
        bar_time_ms: 0,
        bar_index: Some(sequence as i64),
        realtime: false,
        confirmed: true,
        library: None,
        range: crate::pine::SourceRange::ZERO,
        request: None,
    }
}

#[test]
fn logs_fit_the_drawer() {
    let mut full = LogHistory::default();
    let events: Vec<LogEvent> = (0..40)
        .map(|i| log_event(i, LogLevel::Info, "close 101.25, signal crossed"))
        .collect();
    full.apply(LogBatch {
        reset: true,
        from: 0,
        to: events.len() as u64,
        events,
        dropped: 0,
    });
    let empty = LogHistory::default();
    let scripts = vec![ScriptEntry {
        id: 1,
        label: "Trend strength".to_owned(),
    }];
    for (state, history, logging, search) in [
        ("intro", &empty, true, false),
        ("off", &empty, false, false),
        ("rows", &full, true, false),
        ("search", &full, true, true),
    ] {
        for size in SIZES {
            let mut view = LogsState::default();
            view.embedded = true;
            if search {
                view.filter.query = "signal".to_owned();
                view.set_range(1_700_000_000_000, 1_700_000_600_000);
            }
            view.select_valid(&scripts);
            fits("logs", state, size, |ui| {
                let feed = Feed {
                    epoch: 1,
                    history,
                    logging,
                };
                logs_view::show(ui, &mut view, &scripts, Some(feed));
            });
        }
    }
}

#[test]
fn profile_fits_the_drawer() {
    for status in [
        Status::Off,
        Status::Idle,
        Status::Waiting("The chart has no bars yet"),
        Status::Running {
            done: 120,
            total: 500,
            cancelling: false,
        },
        Status::Failed("The script did not compile".into()),
    ] {
        let state = format!("{status:?}");
        let state: String = state
            .chars()
            .filter(|c| c.is_ascii_alphabetic())
            .take(12)
            .collect();
        for size in SIZES {
            fits("profile", &state, size, |ui| {
                let view = TabView {
                    status: &status,
                    profile: None,
                    lines_match: true,
                };
                ui::tab(ui, &view);
            });
        }
    }
}

/// A finished profile of a small script, to draw.
fn finished_profile() -> crate::pine_studio::profiler::Profile {
    use crate::pine_studio::preview::RunIdentity;
    use crate::pine_studio::profiler::{Profile, ProfileKey};
    let body =
        "sq(x) =>\n    x * x\ntotal = 0.0\nfor i = 1 to 20\n    total += sq(i)\nplot(total)\n";
    let source = format!("//@version=6\nindicator(\"T\")\n{body}");
    let report = crate::pine::profile::support::report(body, 40, 1_000);
    Profile::new(
        ProfileKey::new("demo", &source, RunIdentity::for_test()),
        "BTCUSDT \u{b7} 1H".to_owned(),
        report,
        source.into(),
        1_234_000,
    )
}

/// A profile is made in one language and read in another when the language changes: its words are
/// written again, not kept.
#[test]
fn a_profile_writes_its_words_again_when_the_language_changes() {
    use crate::i18n::{Locale, with_locale};
    let profile = finished_profile();
    let label = |profile: &crate::pine_studio::profiler::Profile| {
        profile
            .marks()
            .summary
            .first()
            .map(|row| row.label)
            .expect("a summary row")
    };
    assert!(
        !label(&profile).starts_with('['),
        "English: {}",
        label(&profile)
    );
    with_locale(Locale::PSEUDO, || {
        assert!(
            label(&profile).starts_with('['),
            "pseudo: {}",
            label(&profile)
        );
    });
    assert!(!label(&profile).starts_with('['), "and back");
}

#[test]
fn a_finished_profile_fits_the_drawer_current_or_stale() {
    let profile = finished_profile();
    for (name, status, lines_match) in [
        ("ready", Status::Ready, true),
        ("stale-data", Status::Stale, true),
        ("stale-text", Status::Stale, false),
    ] {
        for size in SIZES {
            fits("profile", name, size, |ui| {
                let view = TabView {
                    status: &status,
                    profile: Some(&profile),
                    lines_match,
                };
                ui::tab(ui, &view);
            });
        }
    }
}

#[test]
fn a_stale_profile_of_the_same_text_is_navigable_and_not_current() {
    use crate::pine_studio::profiler::ui::Freshness;
    let fresh = |status: &Status, lines| Freshness::of(status, lines);
    assert_eq!(
        fresh(&Status::Ready, true),
        Freshness {
            navigable: true,
            current: true
        }
    );
    assert_eq!(
        fresh(&Status::Partial, true),
        Freshness {
            navigable: true,
            current: true
        },
        "a partial profile is of what is on screen"
    );
    assert_eq!(
        fresh(&Status::Stale, true),
        Freshness {
            navigable: true,
            current: false
        },
        "its rows can be followed, but its figures are not current"
    );
    assert_eq!(
        fresh(&Status::Stale, false),
        Freshness {
            navigable: false,
            current: false
        }
    );
}
