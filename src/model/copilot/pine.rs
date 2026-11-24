//! What the pane shows of a Pine tool's answer: a compile card (the errors with their lines) and a
//! report card (the headline numbers of a backtest). A tool's answer is long and the transcript
//! keeps only its start, so the numbers are cut out of the whole text when the call ends and kept
//! in a short JSON of their own. Pure: the pane reads a card back with [`card`].

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The most diagnostics a compile card lists.
const MAX_DIAGNOSTICS: usize = 6;

/// One compiler message.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Diagnostic {
    pub error: bool,
    pub code: String,
    pub message: String,
    pub line: u64,
    pub column: u64,
}

/// The outcome of a compile.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Compile {
    pub success: bool,
    pub errors: u64,
    pub warnings: u64,
    pub items: Vec<Diagnostic>,
}

/// The headline numbers of a strategy's backtest, as the report gave them.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Report {
    /// False when the chart has no report to give; `reason` says why.
    pub available: bool,
    pub reason: Option<String>,
    pub script: Option<String>,
    pub market: Option<String>,
    pub timeframe: Option<String>,
    pub net_profit: Option<f64>,
    pub profit_factor: Option<f64>,
    pub max_drawdown: Option<f64>,
    pub closed_trades: Option<u64>,
    pub win_rate: Option<f64>,
}

/// A card the pane draws under a tool's row.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "card", rename_all = "snake_case")]
pub enum Card {
    Compile(Compile),
    Report(Report),
}

/// The short text that stands for `text`, the whole answer of `tool`, or none when the tool has no
/// card or the answer is not what the tool returns.
pub fn digest(tool: &str, text: &str) -> Option<String> {
    let value: Value = serde_json::from_str(text).ok()?;
    let card = if tool.ends_with("get_pine_report") {
        Card::Report(report(&value)?)
    } else if tool.ends_with("compile_pine_script") {
        Card::Compile(compile(&value)?)
    } else if tool.ends_with("update_pine_script") || tool.ends_with("save_pine_script") {
        // An edit answers with the compile of the text it wrote.
        Card::Compile(compile(value.get("compile")?)?)
    } else {
        return None;
    };
    serde_json::to_string(&card).ok()
}

/// The card a kept answer stands for.
pub fn card(preview: &str) -> Option<Card> {
    serde_json::from_str(preview).ok()
}

fn compile(value: &Value) -> Option<Compile> {
    let success = value.get("success")?.as_bool()?;
    let count = |key: &str| value.get(key).and_then(Value::as_u64).unwrap_or(0);
    let items = value
        .get("diagnostics")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .take(MAX_DIAGNOSTICS)
                .map(|item| Diagnostic {
                    error: item.get("severity").and_then(Value::as_str) == Some("error"),
                    code: text(item, "code").unwrap_or_default(),
                    message: text(item, "message").unwrap_or_default(),
                    line: item.get("line").and_then(Value::as_u64).unwrap_or(0),
                    column: item.get("column").and_then(Value::as_u64).unwrap_or(0),
                })
                .collect()
        })
        .unwrap_or_default();
    Some(Compile {
        success,
        errors: count("error_count"),
        warnings: count("warning_count"),
        items,
    })
}

fn report(value: &Value) -> Option<Report> {
    let available = value.get("available")?.as_bool()?;
    let context = value.get("context").filter(|context| context.is_object());
    let metrics = value.get("metrics").filter(|metrics| metrics.is_object());
    let number = |key: &str| metrics?.get(key)?.as_f64();
    Some(Report {
        available,
        reason: text(value, "reason"),
        script: context.and_then(|context| text(context, "script_name")),
        market: context.and_then(|context| text(context, "instrument")),
        timeframe: context.and_then(|context| text(context, "timeframe")),
        net_profit: number("net_profit"),
        profit_factor: number("profit_factor"),
        max_drawdown: number("max_drawdown"),
        closed_trades: metrics.and_then(|metrics| metrics.get("closed_trades")?.as_u64()),
        win_rate: number("win_rate"),
    })
}

fn text(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)?
        .as_str()
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}
