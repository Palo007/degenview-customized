//! Which provider and model the assistant uses. Saved as the local `ai.prefs` setting: it names
//! the user's own account and server, so it never syncs. The API keys are not here; they live in
//! the Keychain (`keychain::ai_keys`).

use super::ProviderKind;
use super::claude_code::DEFAULT_MODEL;
use crate::store::Store;
use serde::{Deserialize, Serialize};

/// The Pine Studio assistant's model pick that lets the app choose per mode: Sonnet for Ask and
/// Edit, Opus for Plan.
pub const PINE_AUTO_MODEL: &str = "auto";

/// What answers the Pine Studio assistant's requests.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PineBackend {
    /// The user's Claude subscription, through the Claude Code CLI.
    ClaudeCode,
    /// The provider chosen in the panel's menu, over its HTTP API and the user's key. Also what a
    /// value from a newer build reads as (serde needs that variant last), so it cannot reset the
    /// other settings.
    #[default]
    #[serde(other)]
    Api,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AiPrefs {
    pub provider: ProviderKind,
    pub openai_model: String,
    pub anthropic_model: String,
    pub compatible_model: String,
    /// The server the compatible provider talks to.
    pub compatible_base_url: String,
    /// Apply a clean change from an Edit request to the editor without asking. Off (Manual) until
    /// the user turns it on. A safety choice about this user's own scripts, so it stays on this Mac
    /// with the rest of `ai.prefs`.
    pub auto_apply: bool,
    /// The model alias the chart co-pilot asks Claude Code for.
    pub claude_code_model: String,
    /// Whether the Pine Studio assistant uses an API provider or Claude Code.
    pub pine_backend: PineBackend,
    /// The model alias the Pine Studio assistant asks Claude Code for, or [`PINE_AUTO_MODEL`].
    pub pine_claude_code_model: String,
    /// The `claude` executable to run; none means look for it.
    pub claude_code_path: Option<String>,
    /// Let the chart co-pilot search the web and read public pages (the CLI's WebSearch and
    /// WebFetch). On unless the user turns it off.
    pub copilot_web_tools: bool,
    /// Let the chart co-pilot hand data reading and news search to Haiku helper agents. On unless
    /// the user turns it off.
    pub copilot_helpers: bool,
    /// Keep a log of every co-pilot run in a folder on this computer, for troubleshooting. On
    /// unless the user turns it off.
    pub copilot_run_logs: bool,
}

impl Default for AiPrefs {
    fn default() -> Self {
        Self {
            provider: ProviderKind::default(),
            openai_model: String::new(),
            anthropic_model: String::new(),
            compatible_model: String::new(),
            compatible_base_url: String::new(),
            auto_apply: false,
            claude_code_model: DEFAULT_MODEL.to_owned(),
            pine_backend: PineBackend::default(),
            pine_claude_code_model: PINE_AUTO_MODEL.to_owned(),
            claude_code_path: None,
            copilot_web_tools: true,
            copilot_helpers: true,
            copilot_run_logs: true,
        }
    }
}

impl AiPrefs {
    pub const KEY: &'static str = "ai.prefs";

    pub fn load(store: &Store) -> Self {
        store.setting(Self::KEY).unwrap_or_default()
    }

    pub fn save(&self, store: &Store) -> Result<(), String> {
        store
            .set_setting(Self::KEY, self)
            .map_err(|error| error.to_string())
    }

    /// The model for `kind`: what the user typed, else that provider's suggestion.
    pub fn model(&self, kind: ProviderKind) -> String {
        let typed = match kind {
            ProviderKind::OpenAi => &self.openai_model,
            ProviderKind::Anthropic => &self.anthropic_model,
            ProviderKind::Compatible => &self.compatible_model,
        }
        .trim();
        if typed.is_empty() {
            kind.default_model().to_owned()
        } else {
            typed.to_owned()
        }
    }

    pub fn set_model(&mut self, kind: ProviderKind, model: &str) {
        let model = model.trim().to_owned();
        match kind {
            ProviderKind::OpenAi => self.openai_model = model,
            ProviderKind::Anthropic => self.anthropic_model = model,
            ProviderKind::Compatible => self.compatible_model = model,
        }
    }

    /// The base URL to use for `kind`; empty means the provider's own.
    pub fn base_url(&self, kind: ProviderKind) -> &str {
        match kind {
            ProviderKind::Compatible => self.compatible_base_url.trim(),
            _ => "",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_or_partial_setting_decodes_to_defaults() {
        let prefs: AiPrefs = serde_json::from_str("{}").unwrap();
        assert_eq!(prefs, AiPrefs::default());
        let prefs: AiPrefs = serde_json::from_str(r#"{"provider":"anthropic"}"#).unwrap();
        assert_eq!(prefs.provider, ProviderKind::Anthropic);
    }

    #[test]
    fn claude_code_defaults_to_sonnet_and_a_search_for_the_executable() {
        let prefs: AiPrefs = serde_json::from_str("{}").unwrap();
        assert_eq!(prefs.claude_code_model, "sonnet");
        assert_eq!(prefs.claude_code_path, None);
        let set: AiPrefs =
            serde_json::from_str(r#"{"claudeCodeModel":"haiku","claudeCodePath":"/x/claude"}"#)
                .unwrap();
        assert_eq!(set.claude_code_model, "haiku");
        assert_eq!(set.claude_code_path.as_deref(), Some("/x/claude"));
    }

    #[test]
    fn the_pine_assistant_uses_the_api_until_claude_code_is_chosen() {
        let old: AiPrefs =
            serde_json::from_str(r#"{"provider":"anthropic","autoApply":true}"#).unwrap();
        assert_eq!(old.pine_backend, PineBackend::Api);
        assert_eq!(old.pine_claude_code_model, PINE_AUTO_MODEL);
        assert_eq!(PINE_AUTO_MODEL, "auto");
        let kept: AiPrefs = serde_json::from_str(r#"{"pineClaudeCodeModel":"sonnet"}"#).unwrap();
        assert_eq!(kept.pine_claude_code_model, "sonnet");
        let chosen: AiPrefs = serde_json::from_str(
            r#"{"pineBackend":"claudeCode","pineClaudeCodeModel":"opus","claudeCodeModel":"haiku"}"#,
        )
        .unwrap();
        assert_eq!(chosen.pine_backend, PineBackend::ClaudeCode);
        assert_eq!(chosen.pine_claude_code_model, "opus");
        // The co-pilot's own pick is a separate setting.
        assert_eq!(chosen.claude_code_model, "haiku");
        // A backend a newer build added reads as the API and keeps the other settings.
        let newer: AiPrefs =
            serde_json::from_str(r#"{"pineBackend":"somethingNew","autoApply":true}"#).unwrap();
        assert_eq!(newer.pine_backend, PineBackend::Api);
        assert!(newer.auto_apply);
    }

    #[test]
    fn web_tools_are_on_unless_saved_off() {
        assert!(AiPrefs::default().copilot_web_tools);
        let old: AiPrefs = serde_json::from_str(r#"{"provider":"openAi"}"#).unwrap();
        assert!(old.copilot_web_tools);
        let off: AiPrefs = serde_json::from_str(r#"{"copilotWebTools":false}"#).unwrap();
        assert!(!off.copilot_web_tools);
    }

    #[test]
    fn helpers_and_run_logs_are_on_unless_saved_off() {
        let prefs = AiPrefs::default();
        assert!(prefs.copilot_helpers && prefs.copilot_run_logs);
        let old: AiPrefs = serde_json::from_str(r#"{"provider":"openAi"}"#).unwrap();
        assert!(old.copilot_helpers && old.copilot_run_logs);
        let off: AiPrefs =
            serde_json::from_str(r#"{"copilotHelpers":false,"copilotRunLogs":false}"#).unwrap();
        assert!(!off.copilot_helpers && !off.copilot_run_logs);
    }

    #[test]
    fn auto_apply_is_off_unless_it_was_saved_on() {
        assert!(!AiPrefs::default().auto_apply);
        let old: AiPrefs = serde_json::from_str(r#"{"provider":"openAi"}"#).unwrap();
        assert!(!old.auto_apply);
        let on: AiPrefs = serde_json::from_str(r#"{"autoApply":true}"#).unwrap();
        assert!(on.auto_apply);
    }

    #[test]
    fn the_model_falls_back_to_the_providers_suggestion() {
        let mut prefs = AiPrefs::default();
        assert_eq!(
            prefs.model(ProviderKind::Anthropic),
            ProviderKind::Anthropic.default_model()
        );
        prefs.set_model(ProviderKind::Anthropic, "  my-model ");
        assert_eq!(prefs.model(ProviderKind::Anthropic), "my-model");
        assert_eq!(
            prefs.model(ProviderKind::OpenAi),
            ProviderKind::OpenAi.default_model()
        );
        prefs.set_model(ProviderKind::Anthropic, "   ");
        assert_eq!(
            prefs.model(ProviderKind::Anthropic),
            ProviderKind::Anthropic.default_model()
        );
    }

    #[test]
    fn only_the_compatible_provider_has_its_own_base_url() {
        let prefs = AiPrefs {
            compatible_base_url: " http://localhost:11434/v1 ".to_owned(),
            ..AiPrefs::default()
        };
        assert_eq!(
            prefs.base_url(ProviderKind::Compatible),
            "http://localhost:11434/v1"
        );
        assert_eq!(prefs.base_url(ProviderKind::OpenAi), "");
    }

    #[test]
    fn prefs_round_trip_through_the_store_and_stay_local() {
        let store = Store::open_in_memory().unwrap();
        assert_eq!(AiPrefs::load(&store), AiPrefs::default());
        let mut prefs = AiPrefs {
            provider: ProviderKind::Compatible,
            ..AiPrefs::default()
        };
        prefs.set_model(ProviderKind::Compatible, "llama");
        prefs.auto_apply = true;
        prefs.save(&store).unwrap();
        assert_eq!(AiPrefs::load(&store), prefs);
        assert_eq!(
            crate::sync::record::policy::setting_policy(AiPrefs::KEY),
            crate::sync::record::policy::SettingPolicy::Local
        );
    }
}
