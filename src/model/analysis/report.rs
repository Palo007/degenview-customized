//! Shared output helpers: rounding, UTC times and the compact table shape.

use serde::Serialize;
use serde_json::{Number, Value};

use super::drawing_checks::{AnchorReport, Checks, DrawingCheck};

/// `v` rounded to `digits` significant digits; `None` for NaN and infinity.
pub(super) fn sig(v: f64, digits: usize) -> Option<f64> {
    if !v.is_finite() {
        return None;
    }
    format!("{:.*e}", digits.saturating_sub(1), v).parse().ok()
}

/// A JSON number rounded to `digits` significant digits; null when missing or not finite.
pub(super) fn num(v: Option<f64>, digits: usize) -> Value {
    v.and_then(|v| sig(v, digits))
        .and_then(Number::from_f64)
        .map_or(Value::Null, Value::Number)
}

/// UTC times as the tools print them: a date for daily and coarser bars, else date and minute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TimeFormat {
    date_only: bool,
}

impl TimeFormat {
    /// Resolutions like `1d`, `D`, `1W` and `1M` (capital M: month) are daily or coarser; `1m`
    /// is a minute.
    pub(super) fn for_resolution(resolution: &str) -> Self {
        let unit = resolution.trim_start_matches(|c: char| c.is_ascii_digit());
        Self {
            date_only: matches!(unit, "d" | "D" | "w" | "W" | "M"),
        }
    }

    pub(super) fn format(self, time_ms: i64) -> String {
        let days = time_ms.div_euclid(86_400_000);
        let (year, month, day) = degenview_market_core::calendar::civil_from_days(days);
        if self.date_only {
            return format!("{year:04}-{month:02}-{day:02}");
        }
        let minutes = time_ms.rem_euclid(86_400_000) / 60_000;
        format!(
            "{year:04}-{month:02}-{day:02}T{:02}:{:02}",
            minutes / 60,
            minutes % 60
        )
    }
}

/// `{columns, rows}`: far fewer tokens than an array of objects.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Table {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
}

impl Table {
    pub(super) fn new<S: AsRef<str>>(columns: &[S]) -> Self {
        Self {
            columns: columns.iter().map(|c| c.as_ref().to_string()).collect(),
            rows: Vec::new(),
        }
    }
}

fn anchor_json(anchor: &AnchorReport, time: TimeFormat) -> Value {
    let mut out = serde_json::Map::new();
    out.insert("t".into(), time.format(anchor.time_ms).into());
    out.insert("price".into(), num(Some(anchor.price), 6));
    out.insert(
        "barI".into(),
        anchor.bar_index.map_or(Value::Null, Value::from),
    );
    if let Some(pivot) = anchor.nearest_pivot {
        out.insert(
            "nearestPivot".into(),
            serde_json::json!({
                "i": pivot.index,
                "kind": pivot.kind.letter(),
                "price": num(Some(pivot.price), 6),
            }),
        );
    }
    if let Some(bars_off) = anchor.bars_off {
        out.insert("barsOff".into(), bars_off.into());
    }
    if anchor.price_off_atr.is_some() {
        out.insert("priceOffAtr".into(), num(anchor.price_off_atr, 3));
    }
    if let Some(on_extreme) = anchor.on_extreme {
        out.insert("onExtreme".into(), on_extreme.into());
    }
    Value::Object(out)
}

fn checks_json(checks: &Checks) -> Value {
    match checks {
        Checks::Line {
            side,
            touches,
            close_violations,
            last_violation_i,
        } => serde_json::json!({
            "side": side.as_str(),
            "touches": touches,
            "closeViolations": close_violations,
            "lastViolationI": last_violation_i,
        }),
        Checks::Level {
            level,
            touches,
            closes_above,
            closes_below,
        } => serde_json::json!({
            "level": num(Some(*level), 6),
            "touches": touches,
            "closesAbove": closes_above,
            "closesBelow": closes_below,
        }),
    }
}

pub(super) fn drawing_json(check: &DrawingCheck, time: TimeFormat) -> Value {
    let mut out = serde_json::Map::new();
    out.insert("id".into(), check.id.clone().into());
    out.insert("type".into(), check.type_name.clone().into());
    if let Some(label) = &check.label {
        out.insert("label".into(), label.clone().into());
    }
    out.insert(
        "anchors".into(),
        check.anchors.iter().map(|a| anchor_json(a, time)).collect(),
    );
    if let Some(checks) = &check.checks {
        out.insert("checks".into(), checks_json(checks));
    }
    out.insert("issues".into(), check.issues.clone().into());
    Value::Object(out)
}
