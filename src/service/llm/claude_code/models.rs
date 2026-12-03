//! The models the CLI offers, from the `initialize` answer's `models` list. The CLI names them
//! by alias (`sonnet`), with the display name and what each supports.

use serde_json::Value;

/// The alias that means "whatever the account's default is"; the app always names a model.
const DEFAULT_ALIAS: &str = "default";

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ModelChoice {
    /// What `--model` is given.
    pub value: String,
    /// What the pull-down shows.
    pub name: String,
    pub description: String,
    pub supports_effort: bool,
    pub effort_levels: Vec<String>,
}

impl ModelChoice {
    fn alias(value: &str, name: &str) -> Self {
        Self {
            value: value.to_owned(),
            name: name.to_owned(),
            description: String::new(),
            supports_effort: false,
            effort_levels: Vec::new(),
        }
    }
}

/// The last list a check of the CLI brought, kept for screens that must not ask the CLI
/// themselves (the co-pilot's model menu).
static LOADED: std::sync::Mutex<Vec<ModelChoice>> = std::sync::Mutex::new(Vec::new());

/// Remembers the models a check found. An empty list is ignored.
pub fn remember(models: &[ModelChoice]) {
    if !models.is_empty() {
        *degenview_market_core::lock::lock(&LOADED) = models.to_vec();
    }
}

/// The models the last check found; empty until one has run.
pub fn loaded() -> Vec<ModelChoice> {
    degenview_market_core::lock::lock(&LOADED).clone()
}

/// The list used when the CLI could not be asked.
pub fn fallback() -> Vec<ModelChoice> {
    vec![
        ModelChoice::alias("haiku", "Haiku"),
        ModelChoice::alias("sonnet", "Sonnet"),
        ModelChoice::alias("opus", "Opus"),
    ]
}

/// The models of an `initialize` answer (its `response` object), without the `default` alias.
/// Read leniently: an entry with no `value` is skipped, and an answer with no usable entry is
/// an empty list.
pub fn parse(response: &Value) -> Vec<ModelChoice> {
    let text = |entry: &Value, key: &str| {
        entry
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_default()
    };
    response
        .get("models")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let value = text(entry, "value");
            if value.is_empty() || value == DEFAULT_ALIAS {
                return None;
            }
            let name = Some(text(entry, "displayName"))
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| value.clone());
            let effort_levels = entry
                .get("supportedEffortLevels")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|level| level.as_str().map(str::to_owned))
                .collect();
            Some(ModelChoice {
                description: text(entry, "description"),
                supports_effort: entry
                    .get("supportsEffort")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                effort_levels,
                value,
                name,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The `initialize` answer the CLI gave in a captured turn.
    fn captured() -> Value {
        const STDOUT: &str = include_str!(
            "../../../../tests/fixtures/claude_cli/mock_mcp_tool_and_permission.stdout.ndjson"
        );
        STDOUT
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .find_map(|message| {
                let response = message.get("response")?;
                (response.get("subtype")? == "success")
                    .then(|| response.get("response").cloned())
                    .flatten()
                    .filter(|body| body.get("models").is_some())
            })
            .expect("the capture has an initialize answer")
    }

    #[test]
    fn the_capture_lists_models_without_the_default_alias() {
        let models = parse(&captured());
        assert!(models.len() >= 3);
        assert!(models.iter().all(|model| model.value != "default"));
        let sonnet = models.iter().find(|model| model.value == "sonnet").unwrap();
        assert_eq!(sonnet.name, "Sonnet 5.5");
        assert!(sonnet.supports_effort);
        assert!(sonnet.effort_levels.contains(&"high".to_owned()));
    }

    #[test]
    fn an_answer_without_models_is_an_empty_list_and_odd_entries_are_skipped() {
        assert!(parse(&serde_json::json!({})).is_empty());
        let odd = serde_json::json!({"models": [{"displayName": "No value"}, 7, {"value": "x"}]});
        let models = parse(&odd);
        assert_eq!(models.len(), 1);
        assert_eq!(
            models[0].name, "x",
            "a missing display name falls back to the alias"
        );
        assert!(!models[0].supports_effort);
    }

    #[test]
    fn the_fallback_has_the_three_aliases_the_default_model_is_among() {
        let values: Vec<_> = fallback().into_iter().map(|model| model.value).collect();
        assert_eq!(values, ["haiku", "sonnet", "opus"]);
        assert!(values.contains(&super::super::DEFAULT_MODEL.to_owned()));
    }
}
