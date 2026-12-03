//! The assistant's `backtest` tool: runs the draft as a strategy on a frozen copy of the preview
//! chart's bars, with input values and strategy properties the model chooses, and tells it the key
//! figures and a short list of trades, in words.
//!
//! It runs on its own session (`host::pine::run_strategy`), so it shares nothing with the preview or
//! a chart. A backtest cannot be stopped mid-run: `cancel` is read before it starts and after it ends.
//! The bars are never sent anywhere; only the figures are.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::Value;

use super::tools::Outcome;
use crate::host::pine::run_strategy;
use crate::pine::compiler::program::InputValue;
use crate::pine::strategy::metrics::{
    Side, buy_and_hold, max_run_up, sharpe, side_metrics, sortino,
};
use crate::pine::strategy::properties::{DateRange, StrategyProperties};
use crate::pine::strategy::{CommissionType, QuantityType, StrategyReport};
use crate::pine_studio::debug::DebugFeed;

/// Trades listed: the first and the last few, so the answer stays small.
const TRADES_HEAD: usize = 5;
const TRADES_TAIL: usize = 5;

/// What a backtest ran with, for the run history.
pub struct Ran {
    pub report: StrategyReport,
    pub inputs: HashMap<String, InputValue>,
    pub properties: StrategyProperties,
}

pub struct BacktestTool {
    /// The preview chart's bars as they were when the request was sent; `None` if it had none.
    feed: Option<DebugFeed>,
    /// The Properties the user saved for the script in the preview; the call's own arguments win.
    saved: StrategyProperties,
}

impl BacktestTool {
    pub fn new(feed: Option<DebugFeed>) -> Self {
        Self {
            feed,
            saved: StrategyProperties::NONE,
        }
    }

    /// Defaults from the preview's saved Properties, so the model sees the user's results.
    pub fn with_saved(mut self, saved: StrategyProperties) -> Self {
        self.saved = saved;
        self
    }

    pub fn feed(&self) -> Option<&DebugFeed> {
        self.feed.as_ref()
    }

    pub fn saved(&self) -> &StrategyProperties {
        &self.saved
    }

    /// Backtests `source`. `args` is the call's JSON: `inputs` (variable name to value) and the
    /// property fields of `properties_from`. Anything that stops it is an error answer the model can read.
    #[cfg(test)]
    pub fn run(&self, source: &str, args: &Value, cancel: &AtomicBool) -> Outcome {
        self.run_with(source, args, cancel).0
    }

    /// Like `run`, and hands back what a successful run used so it can be recorded.
    pub fn run_with(
        &self,
        source: &str,
        args: &Value,
        cancel: &AtomicBool,
    ) -> (Outcome, Option<Ran>) {
        let Some(feed) = &self.feed else {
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
            Ok(properties) => self.saved.merged(&properties),
            Err(message) => return (Outcome::error(message), None),
        };
        let mut inputs = feed.inputs.clone();
        inputs.extend(inputs_from(args));
        if cancel.load(Ordering::Relaxed) {
            return (Outcome::error("Stopped."), None);
        }
        let (output, failure) =
            run_strategy(source, &feed.bars, &feed.symbol, &inputs, &properties);
        if cancel.load(Ordering::Relaxed) {
            return (Outcome::error("Stopped."), None);
        }
        if let Some(error) = failure {
            return (
                Outcome::error(format!("The script failed: {}", error.message)),
                None,
            );
        }
        let Some(report) = output.strategy else {
            return (
                Outcome::error(
                    "The script is not a strategy (it has no strategy() declaration), so there is nothing to backtest.",
                ),
                None,
            );
        };
        let content = describe(&report, &feed.label, output.bar_count);
        let side = side_metrics(&report, Side::All);
        let summary = format!(
            "Backtested the draft \u{b7} {} trades \u{b7} net {}",
            side.trades,
            money(side.net_profit)
        );
        let outcome = Outcome {
            content,
            is_error: false,
            summary,
            plan: None,
        };
        (
            outcome,
            Some(Ran {
                report,
                inputs,
                properties,
            }),
        )
    }
}

/// The `inputs` object as input values, by the name of the variable each is assigned to.
fn inputs_from(args: &Value) -> HashMap<String, InputValue> {
    let mut out = HashMap::new();
    let Some(map) = args.get("inputs").and_then(Value::as_object) else {
        return out;
    };
    for (name, value) in map {
        let value = match value {
            Value::Bool(flag) => InputValue::Bool(*flag),
            Value::Number(number) => match number.as_i64() {
                Some(int) => InputValue::Int(int),
                None => match number.as_f64() {
                    Some(float) => InputValue::Float(float),
                    None => continue,
                },
            },
            Value::String(text) => InputValue::String(text.clone()),
            _ => continue,
        };
        out.insert(name.clone(), value);
    }
    out
}

fn number(args: &Value, name: &str) -> Result<Option<f64>, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_f64()
            .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
            .filter(|n| n.is_finite())
            .map(Some)
            .ok_or_else(|| format!("{name} must be a number.")),
    }
}

fn count(args: &Value, name: &str) -> Result<Option<usize>, String> {
    match number(args, name)? {
        None => Ok(None),
        Some(n) if n >= 0.0 && n.fract() == 0.0 => Ok(Some(n as usize)),
        Some(_) => Err(format!("{name} must be a whole number, zero or more.")),
    }
}

/// The property overrides in a call: `initial_capital`, `order_size` + `order_size_type`
/// (`fixed`, `cash` or `percent_of_equity`), `commission` + `commission_type` (`percent`,
/// `cash_per_order` or `cash_per_contract`), `slippage` (ticks), `pyramiding`, and `from` / `to`
/// (`YYYY-MM-DD`, UTC; `to` is exclusive).
pub fn properties_from(args: &Value) -> Result<StrategyProperties, String> {
    let quantity_type = match args.get("order_size_type").and_then(Value::as_str) {
        None => None,
        Some("fixed") => Some(QuantityType::Fixed),
        Some("cash") => Some(QuantityType::Cash),
        Some("percent_of_equity") => Some(QuantityType::PercentOfEquity),
        Some(_) => {
            return Err("order_size_type must be fixed, cash or percent_of_equity.".to_owned());
        }
    };
    let commission_type = match args.get("commission_type").and_then(Value::as_str) {
        None => None,
        Some("percent") => Some(CommissionType::Percent),
        Some("cash_per_order") => Some(CommissionType::CashPerOrder),
        Some("cash_per_contract") => Some(CommissionType::CashPerContract),
        Some(_) => {
            return Err(
                "commission_type must be percent, cash_per_order or cash_per_contract.".to_owned(),
            );
        }
    };
    let from = date(args, "from")?;
    let to = date(args, "to")?;
    if let (Some(from), Some(to)) = (from, to)
        && from >= to
    {
        return Err("from must be before to.".to_owned());
    }
    Ok(StrategyProperties {
        initial_capital: number(args, "initial_capital")?,
        quantity_type,
        quantity_value: number(args, "order_size")?,
        commission_type,
        commission_value: number(args, "commission")?,
        slippage: count(args, "slippage")?,
        pyramiding: count(args, "pyramiding")?,
        fill_on_standard_ohlc: None,
        date_range: (from.is_some() || to.is_some()).then_some(DateRange { from, to }),
    })
}

fn date(args: &Value, name: &str) -> Result<Option<i64>, String> {
    let Some(text) = args.get(name).and_then(Value::as_str) else {
        return Ok(None);
    };
    parse_date(text)
        .map(Some)
        .ok_or_else(|| format!("{name} must be a date like 2024-01-31."))
}

/// Midnight UTC of `YYYY-MM-DD` in milliseconds.
pub(in crate::pine_studio) fn parse_date(text: &str) -> Option<i64> {
    let mut parts = text.trim().split('-');
    let year: i64 = parts.next()?.parse().ok()?;
    let month: i64 = parts.next()?.parse().ok()?;
    let day: i64 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Howard Hinnant's days-from-civil.
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some((era * 146_097 + doe - 719_468) * 86_400_000)
}

pub(in crate::pine_studio) fn date_text(ms: i64) -> String {
    let z = ms.div_euclid(86_400_000) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

pub(super) fn money(value: f64) -> String {
    if value < 0.0 {
        format!("\u{2212}{:.2}", -value)
    } else {
        format!("{value:.2}")
    }
}

fn percent(fraction: f64) -> String {
    format!("{:.2}%", fraction * 100.0)
}

fn optional(value: Option<f64>, show: impl Fn(f64) -> String) -> String {
    value.map_or_else(|| "n/a".to_owned(), show)
}

fn ratio(value: Option<f64>) -> String {
    optional(value, |v| format!("{v:.2}"))
}

fn describe(report: &StrategyReport, label: &str, bars: usize) -> String {
    let settings = &report.settings;
    let mut out = format!(
        "Backtest of the draft on {label}, {bars} bars. Initial capital {}.",
        money(settings.initial_capital)
    );
    if let Some(range) = settings.date_range {
        out.push_str(&format!(
            " New entries only from {} to {}.",
            range.from.map_or("the start".to_owned(), date_text),
            range.to.map_or("the end".to_owned(), date_text)
        ));
    }
    out.push('\n');
    let all = side_metrics(report, Side::All);
    if all.trades == 0 && report.open_trades.is_empty() {
        out.push_str("The strategy placed no trades. Check that its entry conditions can be true on these bars.\n");
        return out;
    }
    out.push_str(&format!(
        "Net profit {} ({} of capital), gross profit {}, gross loss {}, commission {}.\n",
        money(all.net_profit),
        percent(all.net_profit / settings.initial_capital.max(f64::MIN_POSITIVE)),
        money(all.gross_profit),
        money(-all.gross_loss),
        money(all.commission_paid)
    ));
    out.push_str(&format!(
        "Closed trades {} ({} won, {} lost), win rate {}, profit factor {}.\n",
        all.trades,
        all.wins,
        all.losses,
        optional(all.win_rate, percent),
        ratio(all.profit_factor)
    ));
    out.push_str(&format!(
        "Average trade {}, average win {}, average loss {}, largest win {}, largest loss {}, average bars in trade {}.\n",
        optional(all.average_trade, money),
        optional(all.average_win, money),
        optional(all.average_loss, money),
        optional(all.largest_win, money),
        optional(all.largest_loss, money),
        optional(all.average_bars_in_trade, |v| format!("{v:.1}"))
    ));
    out.push_str(&format!(
        "Longest streak: {} wins, {} losses in a row.\n",
        all.max_consecutive_wins, all.max_consecutive_losses
    ));
    for side in [Side::Long, Side::Short] {
        let part = side_metrics(report, side);
        let name = if side == Side::Long { "Long" } else { "Short" };
        out.push_str(&format!(
            "{name}: {} trades, net {}, win rate {}.\n",
            part.trades,
            money(part.net_profit),
            optional(part.win_rate, percent)
        ));
    }
    let drawdown = report.max_drawdown().0;
    out.push_str(&format!(
        "Max drawdown {}, max run-up {}, Sharpe {}, Sortino {} (monthly returns, 2%/year risk-free).\n",
        money(drawdown),
        money(max_run_up(report).0),
        ratio(sharpe(report)),
        ratio(sortino(report))
    ));
    if let Some((currency, fraction)) = buy_and_hold(report) {
        out.push_str(&format!(
            "Buy and hold over the same bars: {} ({}).\n",
            money(currency),
            percent(fraction)
        ));
    }
    if !report.open_trades.is_empty() {
        out.push_str(&format!(
            "{} trade(s) still open at the last bar, open profit {}.\n",
            report.open_trades.len(),
            money(report.open_profit)
        ));
    }
    let total = report.trades.len();
    if total > 0 {
        out.push_str("Trades (long/short, entry, exit, profit):\n");
        let line = |index: usize| {
            let trade = &report.trades[index];
            let levels = |label: &str, level: Option<f64>| {
                level.map_or(String::new(), |v| format!(" {label} {v}"))
            };
            format!(
                "#{} {} {} @ {} -> {} @ {} {}{}{}\n",
                index + 1,
                if trade.is_long { "long" } else { "short" },
                date_text(trade.entry_time),
                trade.entry_price,
                date_text(trade.exit_time),
                trade.exit_price,
                money(trade.profit),
                levels("stop", trade.planned_stop),
                levels("target", trade.planned_limit)
            )
        };
        if total <= TRADES_HEAD + TRADES_TAIL {
            (0..total).for_each(|i| out.push_str(&line(i)));
        } else {
            (0..TRADES_HEAD).for_each(|i| out.push_str(&line(i)));
            out.push_str(&format!(
                "... {} more ...\n",
                total - TRADES_HEAD - TRADES_TAIL
            ));
            (total - TRADES_TAIL..total).for_each(|i| out.push_str(&line(i)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pine::compiler::program::{ChartTheme, SymbolInfo};
    use degenview_market_core::Kline;
    use serde_json::json;

    const CROSS: &str = "//@version=6\nstrategy(\"T\", overlay = true)\nlen = input.int(5, \"Len\")\nfast = ta.sma(close, len)\nslow = ta.sma(close, 12)\nif ta.crossover(fast, slow)\n    strategy.entry(\"L\", strategy.long)\nif ta.crossunder(fast, slow)\n    strategy.close(\"L\")\n";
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

    fn run(source: &str, args: Value) -> Outcome {
        BacktestTool::new(Some(feed(200))).run(source, &args, &AtomicBool::new(false))
    }

    #[test]
    fn saved_properties_are_the_defaults_and_arguments_win() {
        let saved = StrategyProperties {
            initial_capital: Some(5000.0),
            ..StrategyProperties::NONE
        };
        let tool = BacktestTool::new(Some(feed(200))).with_saved(saved);
        let go = |args: Value| tool.run(CROSS, &args, &AtomicBool::new(false)).content;
        let plain = go(json!({}));
        let other = go(json!({ "initial_capital": 90000 }));
        let unsaved = run(CROSS, json!({}));
        assert!(plain.contains("5000"), "{plain}");
        assert!(!other.contains("Initial capital 5000"), "{other}");
        assert_ne!(plain, unsaved.content);
        assert_ne!(plain, other);
    }

    #[test]
    fn a_backtest_reports_the_key_figures() {
        let outcome = run(CROSS, json!({}));
        assert!(!outcome.is_error, "{}", outcome.content);
        let text = &outcome.content;
        assert!(text.starts_with("Backtest of the draft on TEST \u{b7} 1D, 200 bars."));
        for part in [
            "Net profit",
            "Closed trades",
            "Max drawdown",
            "Buy and hold",
            "Trades (long/short",
        ] {
            assert!(text.contains(part), "{part}: {text}");
        }
        assert!(outcome.summary.starts_with("Backtested the draft"));
        assert!(text.len() < 3_000);
    }

    #[test]
    fn a_long_trade_list_is_cut_to_its_ends() {
        let text = run(CROSS, json!({})).content;
        assert!(text.contains("more ..."), "{text}");
        assert!(text.lines().filter(|l| l.starts_with('#')).count() <= TRADES_HEAD + TRADES_TAIL);
    }

    #[test]
    fn input_overrides_change_the_run() {
        let base = run(CROSS, json!({})).content;
        let other = run(CROSS, json!({"inputs": {"len": 2}})).content;
        assert_ne!(base, other);
    }

    #[test]
    fn properties_change_the_capital_and_limit_entries() {
        let text = run(
            CROSS,
            json!({"initial_capital": 5000, "from": "2024-04-01"}),
        )
        .content;
        assert!(text.contains("Initial capital 5000.00"), "{text}");
        assert!(
            text.contains("New entries only from 2024-04-01 to the end"),
            "{text}"
        );
        let all = run(CROSS, json!({})).content;
        assert_ne!(text, all);
    }

    #[test]
    fn a_wrong_property_is_an_error_answer() {
        for args in [
            json!({"order_size_type": "lots"}),
            json!({"commission_type": "x"}),
            json!({"slippage": -1}),
            json!({"from": "yesterday"}),
            json!({"from": "2024-05-01", "to": "2024-04-01"}),
        ] {
            assert!(run(CROSS, args).is_error);
        }
    }

    #[test]
    fn an_indicator_has_nothing_to_backtest() {
        let outcome = run("//@version=6\nindicator(\"T\")\nplot(close)\n", json!({}));
        assert!(outcome.is_error);
        assert!(outcome.content.contains("not a strategy"));
    }

    #[test]
    fn no_bars_and_a_stop_are_error_answers() {
        let none = BacktestTool::new(None).run(CROSS, &json!({}), &AtomicBool::new(false));
        assert!(none.is_error);
        let stopped =
            BacktestTool::new(Some(feed(10))).run(CROSS, &json!({}), &AtomicBool::new(true));
        assert_eq!(stopped.content, "Stopped.");
    }

    #[test]
    fn dates_round_trip() {
        for text in ["1970-01-01", "2024-02-29", "2000-03-01", "1999-12-31"] {
            assert_eq!(date_text(parse_date(text).unwrap()), text);
        }
        assert_eq!(parse_date("2024-13-01"), None);
    }
}
