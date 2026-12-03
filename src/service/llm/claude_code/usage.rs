//! The plan's usage, from the `get_usage` control answer: how full the 5-hour and the weekly
//! limit are and when each resets. Read leniently: the CLI adds fields all the time.

use serde_json::Value;

/// One limit's meter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Meter {
    /// 0 to 100, and more once the plan is over the limit.
    pub percent: f32,
    /// When the limit resets, in epoch milliseconds.
    pub resets_at_ms: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Quota {
    /// The account has no rate limits to show (an API-billed login, say).
    NotApplicable,
    Meters {
        five_hour: Option<Meter>,
        weekly: Option<Meter>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Usage {
    /// The plan as shown: "Pro", "Max".
    pub plan: Option<String>,
    pub quota: Quota,
}

/// The plan's name for the person: `pro` is "Pro".
pub fn plan_name(subscription_type: &str) -> Option<String> {
    let trimmed = subscription_type.trim();
    let mut chars = trimmed.chars();
    let first = chars.next()?;
    Some(first.to_uppercase().chain(chars).collect())
}

fn meter(limit: Option<&Value>) -> Option<Meter> {
    let limit = limit?;
    let percent = limit.get("utilization")?.as_f64()? as f32;
    if !percent.is_finite() {
        return None;
    }
    Some(Meter {
        percent: percent.max(0.0),
        resets_at_ms: limit
            .get("resets_at")
            .and_then(Value::as_str)
            .and_then(degenview_market_core::calendar::parse_iso8601),
    })
}

/// The usage in a `get_usage` answer (its `response` object).
pub fn parse(response: &Value) -> Usage {
    let plan = response
        .get("subscription_type")
        .and_then(Value::as_str)
        .and_then(plan_name);
    let available = response
        .get("rate_limits_available")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let limits = response
        .get("rate_limits")
        .filter(|limits| limits.is_object());
    let quota = match limits {
        Some(limits) if available => Quota::Meters {
            five_hour: meter(limits.get("five_hour")),
            weekly: meter(limits.get("seven_day")),
        },
        _ => Quota::NotApplicable,
    };
    Usage { plan, quota }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn captured() -> Value {
        const STDOUT: &str =
            include_str!("../../../../tests/fixtures/claude_cli/get_usage.stdout.ndjson");
        STDOUT
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .find_map(|message| {
                let response = message.get("response")?;
                (response.get("request_id")? == "usage1")
                    .then(|| response.get("response").cloned())
                    .flatten()
            })
            .expect("the capture has a usage answer")
    }

    #[test]
    fn the_capture_gives_both_meters_and_the_plan() {
        let usage = parse(&captured());
        assert_eq!(usage.plan.as_deref(), Some("Pro"));
        let Quota::Meters { five_hour, weekly } = usage.quota else {
            panic!("the capture has limits");
        };
        let five_hour = five_hour.expect("5-hour");
        assert_eq!(five_hour.percent, 65.0);
        // 2026-11-23T10:10:00Z, to the second.
        assert_eq!(
            five_hour.resets_at_ms.map(|ms| ms / 1_000),
            Some(1_795_428_600)
        );
        assert_eq!(weekly.expect("weekly").percent, 42.0);
    }

    #[test]
    fn a_meter_may_be_over_a_hundred_or_null_and_nothing_else_breaks() {
        let usage = parse(&json!({
            "subscription_type": "max",
            "rate_limits_available": true,
            "rate_limits": {"five_hour": {"utilization": 130.5, "resets_at": null}, "seven_day": null},
        }));
        assert_eq!(usage.plan.as_deref(), Some("Max"));
        assert_eq!(
            usage.quota,
            Quota::Meters {
                five_hour: Some(Meter {
                    percent: 130.5,
                    resets_at_ms: None
                }),
                weekly: None,
            }
        );
        let null_utilization = json!({"rate_limits": {"five_hour": {"utilization": null}}});
        assert!(matches!(
            parse(&null_utilization).quota,
            Quota::Meters {
                five_hour: None,
                ..
            }
        ));
    }

    #[test]
    fn an_account_without_rate_limits_is_not_applicable() {
        for answer in [
            json!({"rate_limits_available": false, "rate_limits": {"five_hour": {"utilization": 3}}}),
            json!({"rate_limits_available": true, "rate_limits": null}),
            json!({}),
        ] {
            assert_eq!(parse(&answer).quota, Quota::NotApplicable, "{answer}");
        }
    }
}
