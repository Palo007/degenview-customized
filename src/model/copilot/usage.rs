//! What a conversation has used: tokens and the CLI's reference cost per model, summed over its
//! turns, and the usage-limit warning a run can raise. Pure: the Claude Code backend fills
//! [TurnUsage] from the result message, the pane only formats it.

use serde::{Deserialize, Serialize};

/// A context longer than this (tokens) can lower the quality of the answers.
pub const LONG_CONTEXT: u64 = 200_000;

/// One model's share of a turn, or of a whole conversation.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct ModelUsage {
    /// The model id the CLI reports, such as `claude-haiku-5-5`.
    pub model: String,
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    /// The CLI's reference estimate in US dollars. A subscription has no per-token bill.
    pub cost_usd: f64,
}

impl ModelUsage {
    /// Tokens in, out and cached.
    pub fn tokens(&self) -> u64 {
        self.input + self.output + self.cache_read + self.cache_write
    }

    /// Input and cache, what the model read: the same sum the context is made of.
    pub fn cache(&self) -> u64 {
        self.cache_read + self.cache_write
    }

    fn add(&mut self, other: &ModelUsage) {
        self.input += other.input;
        self.output += other.output;
        self.cache_read += other.cache_read;
        self.cache_write += other.cache_write;
        self.cost_usd += other.cost_usd;
    }
}

/// What one turn used, as its result message reports it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TurnUsage {
    pub models: Vec<ModelUsage>,
    /// Tokens the model read for its last step: input plus cache. Zero when unknown.
    pub context: u64,
    /// The context window of the model that did most of the work, in tokens. Zero when unknown.
    pub window: u64,
}

/// What a conversation has used so far. Saved with it; an old save has none.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct UsageTotals {
    models: Vec<ModelUsage>,
    /// The context of the latest finished turn.
    context: u64,
    /// The window the CLI reported for it; zero when it did not.
    window: u64,
    turns: u32,
}

impl UsageTotals {
    /// Whether no turn has finished: the usage row is not shown.
    pub fn is_empty(&self) -> bool {
        self.turns == 0
    }

    #[cfg(test)]
    pub fn turns(&self) -> u32 {
        self.turns
    }

    pub fn models(&self) -> &[ModelUsage] {
        &self.models
    }

    /// The context of the latest finished turn, in tokens.
    pub fn context(&self) -> u64 {
        self.context
    }

    /// Forgets the context: the conversation was just compacted, and the next turn measures it
    /// again.
    pub fn reset_context(&mut self) {
        self.context = 0;
    }

    /// Adds a finished turn: its models are summed into the models of the same id.
    pub fn add(&mut self, turn: &TurnUsage) {
        for usage in &turn.models {
            match self.models.iter_mut().find(|m| m.model == usage.model) {
                Some(total) => total.add(usage),
                None => self.models.push(usage.clone()),
            }
        }
        if turn.context > 0 {
            self.context = turn.context;
        }
        if turn.window > 0 {
            self.window = turn.window;
        }
        self.turns += 1;
    }

    /// Every model together.
    pub fn total(&self) -> ModelUsage {
        let mut total = ModelUsage::default();
        for usage in &self.models {
            total.add(usage);
        }
        total
    }

    /// Past the length where quality can drop.
    pub fn is_long(&self) -> bool {
        self.context > LONG_CONTEXT
    }

    /// The row under the header:
    /// `Context 237.0k / 1.0M — long · sonnet: 610.0k · $0.3145`.
    #[cfg(test)]
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if let Some(context) = self.context_text() {
            parts.push(context);
        }
        parts.extend(self.rest_text());
        parts.join(" \u{b7} ")
    }

    /// The first part of the row, which is drawn amber when the context is long; none before a
    /// turn has measured it.
    pub fn context_text(&self) -> Option<String> {
        if self.context == 0 {
            return None;
        }
        let window = if self.window > 0 {
            format!(" / {}", format_tokens(self.window))
        } else {
            String::new()
        };
        let long = if self.is_long() { " \u{2014} long" } else { "" };
        Some(format!(
            "Context {}{window}{long}",
            format_tokens(self.context)
        ))
    }

    /// The rest of the row: each model's tokens (in, out and cache) and the cost.
    pub fn rest_text(&self) -> Vec<String> {
        let mut parts: Vec<String> = self
            .models
            .iter()
            .map(|usage| {
                format!(
                    "{}: {}",
                    model_label(&usage.model).to_lowercase(),
                    format_tokens(usage.tokens())
                )
            })
            .collect();
        parts.push(format_cost(self.total().cost_usd));
        parts
    }

    /// The popover's line about the main session: `237.0k tokens now of 1.0M window.`, and
    /// without a known window `237.0k tokens now.`
    pub fn context_line(&self) -> String {
        if self.window > 0 {
            format!(
                "{} tokens now of {} window.",
                format_tokens(self.context),
                format_tokens(self.window)
            )
        } else {
            format!("{} tokens now.", format_tokens(self.context))
        }
    }

    /// The amber advice under the context line, only when the context is long.
    pub fn long_note(&self) -> Option<String> {
        self.is_long().then(|| {
            format!(
                "Above {} quality can drop; consider /compact or a new chat.",
                format_tokens(LONG_CONTEXT)
            )
        })
    }
}

/// `1.2M`, `45.2k`, or the plain count below a thousand.
pub fn format_tokens(count: u64) -> String {
    if count >= 1_000_000 {
        format!("{:.1}M", count as f64 / 1_000_000.0)
    } else if count >= 1_000 {
        format!("{:.1}k", count as f64 / 1_000.0)
    } else {
        count.to_string()
    }
}

/// `$1.23` from a dollar up, `$0.0123` below.
pub fn format_cost(usd: f64) -> String {
    if usd >= 1.0 {
        format!("${usd:.2}")
    } else {
        format!("${usd:.4}")
    }
}

/// A model id as a name: `claude-haiku-5-5` is `Haiku`, `claude-3-5-sonnet-20241022` is `Sonnet`.
/// An id with no word in it is shown as it is.
pub fn model_label(id: &str) -> String {
    let base = id.split('[').next().unwrap_or(id);
    let word = base
        .strip_prefix("claude-")
        .unwrap_or(base)
        .split('-')
        .find(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_alphabetic()));
    match word {
        Some(word) => {
            let mut chars = word.chars();
            chars
                .next()
                .map(|first| first.to_ascii_uppercase().to_string() + chars.as_str())
                .unwrap_or_default()
        }
        None if id.is_empty() => "Claude".to_owned(),
        None => id.to_owned(),
    }
}

/// A model id as a name with its version: `claude-haiku-5-5` is `Haiku 5.5`,
/// `claude-sonnet-5-5[1m]` is `Sonnet 5.5`. An id with no version is its [model_label].
pub fn model_title(id: &str) -> String {
    let base = id.split('[').next().unwrap_or(id);
    let rest = base.strip_prefix("claude-").unwrap_or(base);
    let mut version: Vec<&str> = Vec::new();
    for part in rest.split('-') {
        // A date stamp (`20241022`) is not a version.
        if !part.is_empty() && part.len() <= 2 && part.chars().all(|c| c.is_ascii_digit()) {
            version.push(part);
        }
    }
    let label = model_label(id);
    if version.is_empty() || label == id {
        label
    } else {
        format!("{label} {}", version.join("."))
    }
}

/// How close the account is to its usage limit, from the CLI's `rate_limit_event`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LimitNotice {
    /// The limit is reached: the turn cannot go on. Otherwise it is only close.
    pub rejected: bool,
    /// When the window resets, in epoch seconds, if the CLI said.
    pub resets_at: Option<i64>,
    /// Which limit it is.
    pub window: LimitWindow,
    /// How much of it is used, in percent, if the CLI said.
    pub used: Option<u8>,
}

/// Which of the plan's limits a notice is about.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum LimitWindow {
    FiveHour,
    Weekly,
    /// A weekly limit of one model family ("Opus", "Sonnet").
    WeeklyModel(&'static str),
    #[default]
    Other,
}

impl LimitWindow {
    /// The window of the CLI's `rateLimitType`.
    pub fn from_type(kind: &str) -> Self {
        match kind {
            "five_hour" => Self::FiveHour,
            "seven_day" => Self::Weekly,
            "seven_day_opus" => Self::WeeklyModel("Opus"),
            "seven_day_sonnet" => Self::WeeklyModel("Sonnet"),
            _ => Self::Other,
        }
    }
}

impl LimitNotice {
    /// The notice a status asks for; none for `allowed` and anything unknown. `utilization` is
    /// the share used, 0 to 1.
    pub fn from_status(
        status: &str,
        resets_at: Option<i64>,
        window: LimitWindow,
        utilization: Option<f64>,
    ) -> Option<Self> {
        let rejected = match status {
            "allowed_warning" => false,
            "rejected" => true,
            _ => return None,
        };
        let used = utilization
            .filter(|share| share.is_finite() && *share >= 0.0)
            .map(|share| (share * 100.0).round().min(100.0) as u8);
        Some(Self {
            rejected,
            resets_at,
            window,
            used,
        })
    }

    pub fn headline(&self) -> String {
        let name = match self.window {
            LimitWindow::FiveHour => Some("5-hour".to_owned()),
            LimitWindow::Weekly => Some("weekly".to_owned()),
            LimitWindow::WeeklyModel(model) => Some(format!("weekly {model}")),
            LimitWindow::Other => None,
        };
        match (name, self.rejected, self.used) {
            (Some(name), true, _) => {
                format!("{} limit reached.", capitalized(&format!("{name} Claude")))
            }
            (Some(name), false, Some(used)) => {
                format!("You have used {used}% of your {name} Claude limit.")
            }
            (None, true, _) => "Claude usage limit reached.".to_owned(),
            _ => "You are close to your Claude usage limit.".to_owned(),
        }
    }

    /// Whether this notice matters more than `other`: a rejection first, then the higher use.
    pub fn outranks(&self, other: &Self) -> bool {
        (self.rejected, self.used) > (other.rejected, other.used)
    }
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}
