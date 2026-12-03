//! The assistant's `optimize` tool: tries many values of a strategy's inputs on a frozen copy of the
//! preview chart's bars, ranks the combinations by a metric and tells the model the best few, in
//! words. It changes nothing in the editor or the Optimizer tab.
//!
//! The search itself is `host::pine::optimize::run`; this file only turns the call's JSON into a
//! request (with messages the model can act on) and the summary into a short answer.

use std::fmt::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Map, Value};

use super::backtest::{date_text, money, properties_from};
use super::tools::Outcome;
use crate::host::pine::optimize::{self, Request};
use crate::pine::compiler::program::{InputDefinition, InputValue};
use crate::pine::compiler::{self};
use crate::pine::strategy::optimizer::{
    Axis, DEFAULT_IN_SAMPLE, DEFAULT_MIN_TRADES, DEFAULT_SAMPLES, Figures, Metric, Range, Row,
    Search, default_range, is_eligible, pickable, rank,
};
use crate::pine::strategy::properties::StrategyProperties;
use crate::pine::syntax::token::{Limits, ValueType};
use crate::pine_studio::debug::DebugFeed;
use crate::store::scripts::registry::LibraryRegistry;

/// Rows listed in the answer.
const TOP: usize = 10;

/// Optimizes `source`. `args` is the call's JSON: `inputs` (input id to a range), `metric`,
/// `search`, `samples`, `min_trades`, `in_sample_percent` and the property fields of
/// `properties_from`. Anything that stops it is an error answer the model can read.
#[cfg(test)]
pub fn run(
    source: &str,
    args: &Value,
    feed: Option<&DebugFeed>,
    saved: &StrategyProperties,
    cancel: &AtomicBool,
) -> Outcome {
    run_with(source, args, feed, saved, cancel).0
}

/// Like `run`, and hands back the request and summary of a finished search so it can be recorded.
pub fn run_with(
    source: &str,
    args: &Value,
    feed: Option<&DebugFeed>,
    saved: &StrategyProperties,
    cancel: &AtomicBool,
) -> (Outcome, Option<(Request, optimize::Summary)>) {
    let Some(feed) = feed else {
        return (
            Outcome::error(
                "There are no bars to run the script on: the preview chart has not loaded any. Tell the user.",
            ),
            None,
        );
    };
    if source
        .lines()
        .any(|line| line.trim_start().starts_with("library("))
    {
        return (
            Outcome::error("A library exports functions; there is nothing to run."),
            None,
        );
    }
    let properties = match properties_from(args) {
        Ok(properties) => saved.merged(&properties),
        Err(message) => return (Outcome::error(message), None),
    };
    let request = match request_from(source, args, feed, properties) {
        Ok(request) => request,
        Err(message) => return (Outcome::error(message), None),
    };
    if cancel.load(Ordering::Relaxed) {
        return (Outcome::error("Stopped."), None);
    }
    let summary = match optimize::run(&request, cancel, &|_, _| {}) {
        Ok(summary) => summary,
        Err(error) => return (Outcome::error(error.to_string()), None),
    };
    if summary.cancelled || cancel.load(Ordering::Relaxed) {
        return (Outcome::error("Stopped."), None);
    }
    let outcome = answer(&request, &summary, &feed.label);
    (outcome, Some((request, summary)))
}

fn request_from(
    source: &str,
    args: &Value,
    feed: &DebugFeed,
    properties: StrategyProperties,
) -> Result<Request, String> {
    let program = compiler::compile(source, Limits::default(), &LibraryRegistry);
    let defs = &program.input_schema.inputs;
    let axes = axes_from(args, defs)?;
    let metric = match args.get("metric") {
        None | Some(Value::Null) => Metric::default(),
        Some(value) => value.as_str().and_then(Metric::from_key).ok_or_else(|| {
            let keys: Vec<&str> = Metric::ALL.iter().map(|m| m.key()).collect();
            format!("metric must be one of: {}.", keys.join(", "))
        })?,
    };
    let search = match args.get("search").and_then(Value::as_str) {
        None | Some("grid") => Search::Grid,
        Some("random") => Search::Random {
            samples: whole(args, "samples")?.unwrap_or(DEFAULT_SAMPLES),
        },
        Some(_) => return Err("search must be \"grid\" or \"random\".".to_owned()),
    };
    let min_trades = whole(args, "min_trades")?.unwrap_or(DEFAULT_MIN_TRADES);
    let in_sample = match whole(args, "in_sample_percent")? {
        None => DEFAULT_IN_SAMPLE,
        Some(0) => 0,
        Some(percent @ 50..=90) => percent as u8,
        Some(_) => {
            return Err("in_sample_percent must be 0 (no split) or from 50 to 90.".to_owned());
        }
    };
    Ok(Request {
        source: source.to_owned(),
        bars: Arc::new(feed.bars.clone()),
        symbol: feed.symbol.clone(),
        base_inputs: feed.inputs.clone(),
        properties,
        axes,
        search,
        metric,
        min_trades,
        in_sample,
    })
}

fn whole(args: &Value, name: &str) -> Result<Option<usize>, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_f64()
            .filter(|n| *n >= 0.0 && n.fract() == 0.0 && *n < 1e9)
            .map(|n| Some(n as usize))
            .ok_or_else(|| format!("{name} must be a whole number, zero or more.")),
    }
}

/// One axis per key of `inputs`.
fn axes_from(args: &Value, defs: &[InputDefinition]) -> Result<Vec<Axis>, String> {
    let empty = Map::new();
    let map = match args.get("inputs") {
        None | Some(Value::Null) => &empty,
        Some(Value::Object(map)) => map,
        Some(_) => {
            return Err(format!(
                "`inputs` must be an object. {}",
                pickable_list(defs)
            ));
        }
    };
    if map.is_empty() {
        return Err(format!(
            "`inputs` names no input to vary. Give each as an id with a range, such as {{\"len\": {{\"from\": 5, \"to\": 20, \"step\": 5}}}}, or {{}} for its default range. {}",
            pickable_list(defs)
        ));
    }
    let mut axes = Vec::new();
    for (id, spec) in map {
        let Some(def) = defs.iter().find(|def| &def.id == id) else {
            return Err(format!(
                "The script has no input \"{id}\". {}",
                pickable_list(defs)
            ));
        };
        if !pickable(def) {
            return Err(format!(
                "Input \"{id}\" cannot be varied (only numbers, true/false and fixed choices can). {}",
                pickable_list(defs)
            ));
        }
        axes.push(Axis {
            id: id.clone(),
            title: def.title.clone().unwrap_or_else(|| id.clone()),
            range: range_from(def, spec).map_err(|message| format!("{id}: {message}"))?,
        });
    }
    Ok(axes)
}

fn pickable_list(defs: &[InputDefinition]) -> String {
    let lines: Vec<String> = defs
        .iter()
        .filter_map(|def| {
            let range = default_range(def)?;
            Some(format!(
                "{} (default {}; {})",
                def.id,
                value_text(&def.default_value),
                range_text(&range)
            ))
        })
        .collect();
    if lines.is_empty() {
        "The script has no input that can be varied.".to_owned()
    } else {
        format!("Inputs that can be varied: {}.", lines.join("; "))
    }
}

fn range_text(range: &Range) -> String {
    match range {
        Range::Numeric { from, to, step, .. } => format!("from {from} to {to} step {step}"),
        Range::List(values) => {
            let list: Vec<String> = values.iter().map(value_text).collect();
            format!("values {}", list.join(", "))
        }
    }
}

fn value_text(value: &InputValue) -> String {
    match value {
        InputValue::Int(v) => v.to_string(),
        InputValue::Float(v) => v.to_string(),
        InputValue::Bool(v) => v.to_string(),
        InputValue::String(v) => format!("\"{v}\""),
        other => format!("{other:?}"),
    }
}

fn value_json(value: &InputValue) -> Value {
    match value {
        InputValue::Int(v) => Value::from(*v),
        InputValue::Float(v) => Value::from(*v),
        InputValue::Bool(v) => Value::from(*v),
        InputValue::String(v) => Value::from(v.clone()),
        other => Value::from(format!("{other:?}")),
    }
}

fn field(spec: &Value, name: &str) -> Result<Option<f64>, String> {
    match spec.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_f64()
            .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
            .filter(|n| n.is_finite())
            .map(Some)
            .ok_or_else(|| format!("\"{name}\" must be a number.")),
    }
}

/// The range one input's spec asks for; `{}` is its default range.
fn range_from(def: &InputDefinition, spec: &Value) -> Result<Range, String> {
    let Some(object) = spec.as_object() else {
        return Err(
            "give an object: {\"from\", \"to\", \"step\"} or {\"values\": [..]}.".to_owned(),
        );
    };
    let default = default_range(def);
    if let Some(values) = object.get("values") {
        let Some(list) = values.as_array().filter(|list| !list.is_empty()) else {
            return Err("\"values\" must be a list with at least one value.".to_owned());
        };
        let mut out = Vec::new();
        for item in list {
            out.push(list_value(def, item)?);
        }
        return Ok(Range::List(out));
    }
    let int = def.kind == ValueType::Int;
    match default {
        Some(Range::List(options)) => {
            if object.is_empty() {
                Ok(Range::List(options))
            } else {
                Err("this input takes fixed choices: give \"values\" or {}.".to_owned())
            }
        }
        Some(Range::Numeric {
            from: default_from,
            to: default_to,
            step: default_step,
            ..
        }) => {
            let given_from = field(spec, "from")?;
            let given_to = field(spec, "to")?;
            let given_step = field(spec, "step")?;
            let (mut from, mut to) = (
                given_from.unwrap_or(default_from),
                given_to.unwrap_or(default_to),
            );
            let mut step = given_step.unwrap_or(if given_from.is_some() || given_to.is_some() {
                def.step
                    .unwrap_or(if int { 1.0 } else { (to - from) / 10.0 })
            } else {
                default_step
            });
            if int {
                from = from.round();
                to = to.round();
                step = step.round();
            }
            if from > to {
                return Err(format!("\"from\" ({from}) is above \"to\" ({to})."));
            }
            if step <= 0.0 || !step.is_finite() {
                return Err("\"step\" must be above zero.".to_owned());
            }
            Ok(Range::Numeric {
                from,
                to,
                step,
                int,
            })
        }
        None => Err("this input cannot be varied.".to_owned()),
    }
}

/// One entry of `values`, as the input's own type.
fn list_value(def: &InputDefinition, item: &Value) -> Result<InputValue, String> {
    let wrong = || format!("{item} is not a valid value for this input.");
    let value = match def.kind {
        ValueType::Bool => InputValue::Bool(item.as_bool().ok_or_else(wrong)?),
        ValueType::Int => {
            let n = item
                .as_f64()
                .filter(|n| n.fract() == 0.0)
                .ok_or_else(wrong)?;
            InputValue::Int(n as i64)
        }
        ValueType::Float => InputValue::Float(item.as_f64().ok_or_else(wrong)?),
        _ => InputValue::String(item.as_str().ok_or_else(wrong)?.to_owned()),
    };
    if let Some(options) = &def.options
        && !options.contains(&value)
    {
        let list: Vec<String> = options.iter().map(value_text).collect();
        return Err(format!(
            "{} is not one of its choices: {}.",
            value_text(&value),
            list.join(", ")
        ));
    }
    Ok(value)
}

fn score_text(metric: Metric, figures: &Result<Figures, String>) -> String {
    match figures {
        Ok(f) => metric
            .score(f)
            .map_or_else(|| "n/a".to_owned(), |score| format!("{score:.2}")),
        Err(_) => "failed".to_owned(),
    }
}

fn answer(request: &Request, summary: &optimize::Summary, label: &str) -> Outcome {
    let metric = request.metric;
    let names: Vec<String> = request.axes.iter().map(|a| a.id.clone()).collect();
    let mut out = format!(
        "Optimized {} input{} ({}) over {} combinations ({} runs, {} failed, {:.1} s) on {label}.",
        names.len(),
        if names.len() == 1 { "" } else { "s" },
        names.join(", "),
        summary.total,
        summary.runs,
        summary.failed,
        summary.elapsed.as_secs_f64()
    );
    match summary.cut_time {
        Some(cut) => {
            let _ = write!(
                out,
                " Ranked by {} on the first {} % of bars (to {}); out-of-sample is the rest.",
                metric.title(),
                request.in_sample,
                date_text(cut)
            );
        }
        None => {
            let _ = write!(
                out,
                " Ranked by {} on all bars; there is no out-of-sample check.",
                metric.title()
            );
        }
    }
    let order = rank(&summary.rows, metric, request.min_trades);
    let eligible: Vec<&Row> = order
        .iter()
        .map(|&i| &summary.rows[i])
        .filter(|row| is_eligible(row, metric, request.min_trades))
        .collect();
    let skipped = summary
        .rows
        .iter()
        .filter(|row| !is_eligible(row, metric, request.min_trades))
        .count();
    if eligible.is_empty() {
        let _ = write!(
            out,
            "\nNo combination had {} or more trades and a score, so none is ranked. Try wider ranges or a lower min_trades.",
            request.min_trades
        );
        return Outcome {
            content: out,
            is_error: false,
            summary: format!(
                "Optimized the draft \u{b7} {} combinations \u{b7} no ranked result",
                summary.total
            ),
            plan: None,
        };
    }
    let _ = write!(out, "\nTop {}:", eligible.len().min(TOP));
    for (rank, row) in eligible.iter().take(TOP).enumerate() {
        let pairs: Vec<String> = request
            .axes
            .iter()
            .zip(&row.values)
            .map(|(axis, value)| format!("{}={}", axis.id, value_text(value)))
            .collect();
        let Ok(f) = &row.in_sample else { continue };
        let oos = match &row.out_of_sample {
            Some(figures) => format!(", out-of-sample {}", score_text(metric, figures)),
            None => String::new(),
        };
        let pf = f
            .profit_factor
            .map_or_else(|| "n/a".to_owned(), |v| format!("{v:.2}"));
        let _ = write!(
            out,
            "\n{}. {}: {} {}{oos}, {} trades, net {}, PF {pf}, max DD {}",
            rank + 1,
            pairs.join(", "),
            metric.title(),
            score_text(metric, &row.in_sample),
            f.trades,
            money(f.net_profit),
            money(f.max_drawdown)
        );
    }
    if skipped > 0 {
        let _ = write!(
            out,
            "\nRows with fewer than {} trades (or no score) are not ranked: {skipped}.",
            request.min_trades
        );
    }
    let best = eligible[0];
    let mut json = Map::new();
    for (axis, value) in request.axes.iter().zip(&best.values) {
        json.insert(axis.id.clone(), value_json(value));
    }
    let _ = write!(
        out,
        "\nBest inputs: {}\nThese are past results on these bars; check out-of-sample before trusting them. Confirm the best with `backtest`.",
        Value::Object(json)
    );
    let net = best.in_sample.as_ref().map_or(0.0, |f| f.net_profit);
    Outcome {
        content: out,
        is_error: false,
        summary: format!(
            "Optimized the draft \u{b7} {} combinations \u{b7} best net {}",
            summary.total,
            money(net)
        ),
        plan: None,
    }
}

/// The number of inputs a call asks to vary, for the panel's label.
pub fn input_count(args: &Value) -> usize {
    args.get("inputs")
        .and_then(Value::as_object)
        .map_or(0, Map::len)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pine::compiler::program::{ChartTheme, SymbolInfo};
    use crate::pine_studio::ai::backtest::parse_date;
    use degenview_market_core::Kline;
    use serde_json::json;
    use std::collections::HashMap;

    const CROSS: &str = "//@version=6\nstrategy(\"T\", overlay = true)\nlen = input.int(5, \"Len\")\nfast = ta.sma(close, len)\nslow = ta.sma(close, 12)\nif ta.crossover(fast, slow)\n    strategy.entry(\"L\", strategy.long)\nif ta.crossunder(fast, slow)\n    strategy.close(\"L\")\n";
    const THREE: &str = "//@version=6\nstrategy(\"T\", overlay = true)\na = input.int(5, \"A\")\nb = input.int(6, \"B\")\nc = input.int(7, \"C\")\nfast = ta.sma(close, a)\nslow = ta.sma(close, b + c)\nif ta.crossover(fast, slow)\n    strategy.entry(\"L\", strategy.long)\nif ta.crossunder(fast, slow)\n    strategy.close(\"L\")\n";
    const DAY: i64 = 86_400_000;

    fn feed(count: usize) -> DebugFeed {
        let start = parse_date("2024-01-01").unwrap();
        let bars: Vec<Kline> = (0..count)
            .map(|index| {
                let base = 100.0 + (index as f64 * 0.5).sin() * 10.0;
                Kline {
                    open_time: start + index as i64 * DAY,
                    close_time: start + (index as i64 + 1) * DAY - 1,
                    open: base,
                    high: base + 1.0,
                    low: base - 1.0,
                    close: base + 0.5,
                    volume: 10.0,
                }
            })
            .collect();
        DebugFeed {
            now_ms: bars.last().map_or(0, |bar| bar.open_time + DAY),
            bars,
            symbol: SymbolInfo::default(),
            inputs: HashMap::new(),
            visible_range: None,
            theme: ChartTheme::DARK,
            label: "TEST \u{b7} 1D".to_owned(),
            timeframe_seconds: None,
        }
    }

    fn go(source: &str, args: Value) -> Outcome {
        let feed = feed(200);
        run(
            source,
            &args,
            Some(&feed),
            &StrategyProperties::NONE,
            &AtomicBool::new(false),
        )
    }

    #[test]
    fn a_grid_answers_with_the_best_inputs() {
        let out = go(
            CROSS,
            json!({"inputs": {"len": {"from": 3, "to": 7, "step": 1}}, "min_trades": 1}),
        );
        assert!(!out.is_error, "{}", out.content);
        assert!(
            out.content.contains("over 5 combinations"),
            "{}",
            out.content
        );
        assert!(
            out.content.contains("Best inputs: {\"len\":"),
            "{}",
            out.content
        );
        assert!(
            out.summary.starts_with("Optimized the draft"),
            "{}",
            out.summary
        );
    }

    #[test]
    fn an_empty_range_is_the_default_range() {
        let out = go(CROSS, json!({"inputs": {"len": {}}, "min_trades": 1}));
        assert!(!out.is_error, "{}", out.content);
        assert!(
            out.content.contains("Optimized 1 input (len)"),
            "{}",
            out.content
        );
    }

    #[test]
    fn no_bars_is_an_error_answer() {
        let out = run(
            CROSS,
            &json!({"inputs": {"len": {}}}),
            None,
            &StrategyProperties::NONE,
            &AtomicBool::new(false),
        );
        assert!(out.is_error);
        assert!(out.content.contains("no bars"), "{}", out.content);
    }

    #[test]
    fn an_unknown_input_lists_the_ones_that_can_be_varied() {
        let out = go(CROSS, json!({"inputs": {"nope": {}}}));
        assert!(out.is_error);
        assert!(out.content.contains("no input \"nope\""), "{}", out.content);
        assert!(
            out.content.contains("len (default 5; from "),
            "{}",
            out.content
        );
        let none = go(CROSS, json!({"inputs": {}}));
        assert!(none.is_error);
        assert!(none.content.contains("len (default 5"), "{}", none.content);
    }

    #[test]
    fn a_grid_over_the_cap_names_the_cap() {
        let range = json!({"from": 1, "to": 30, "step": 1});
        let out = go(
            THREE,
            json!({"inputs": {"a": range, "b": range, "c": range}}),
        );
        assert!(out.is_error);
        assert!(out.content.contains("the cap is 20,000"), "{}", out.content);
    }

    #[test]
    fn the_metric_is_checked() {
        let ok = go(
            CROSS,
            json!({"inputs": {"len": {"from": 3, "to": 5, "step": 1}}, "metric": "sharpe", "min_trades": 1}),
        );
        assert!(!ok.is_error, "{}", ok.content);
        assert!(ok.content.contains("Ranked by Sharpe"), "{}", ok.content);
        let bad = go(CROSS, json!({"inputs": {"len": {}}, "metric": "foo"}));
        assert!(bad.is_error);
        assert!(
            bad.content.contains("net_profit") && bad.content.contains("sortino"),
            "{}",
            bad.content
        );
    }

    #[test]
    fn bad_arguments_are_error_answers() {
        assert!(go(CROSS, json!({"inputs": {"len": {"from": 9, "to": 3}}})).is_error);
        assert!(
            go(
                CROSS,
                json!({"inputs": {"len": {}}, "in_sample_percent": 20})
            )
            .is_error
        );
        assert!(go(CROSS, json!({"inputs": {"len": {}}, "search": "annealing"})).is_error);
    }

    #[test]
    fn a_stop_is_an_error_answer() {
        let feed = feed(200);
        let out = run(
            CROSS,
            &json!({"inputs": {"len": {}}}),
            Some(&feed),
            &StrategyProperties::NONE,
            &AtomicBool::new(true),
        );
        assert!(out.is_error);
        assert_eq!(out.content, "Stopped.");
    }

    #[test]
    fn random_search_and_no_split_work() {
        let out = go(
            CROSS,
            json!({"inputs": {"len": {"from": 2, "to": 30, "step": 1}}, "search": "random", "samples": 6, "in_sample_percent": 0, "min_trades": 1}),
        );
        assert!(!out.is_error, "{}", out.content);
        assert!(
            out.content.contains("over 6 combinations"),
            "{}",
            out.content
        );
        assert!(
            out.content.contains("no out-of-sample check"),
            "{}",
            out.content
        );
    }
}
