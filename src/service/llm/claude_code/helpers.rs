//! The helper agents of the chart co-pilot: cheap Haiku agents the main model hands bulk work to
//! (reading chart data, searching the news) so its own context stays small. They are defined on
//! the command line (`--agents`), each with an explicit list of tools: the read-only chart tools
//! for `chart-reader`, the web tools for `news-scout`. A helper never gets a tool that changes
//! anything, a tool of the CLI's own (Bash, Read, Edit, Write) or the `Agent` tool again.
//!
//! The CLI names its agent tool `Agent` in a call and `Task` in its tool list; only the helpers
//! below may be started (the CLI's built-in agents are denied, and a permission question for any
//! other is denied too).

use super::{SERVER, web};
use crate::service::llm::backend::McpLink;
use serde_json::{Value, json};

/// What the CLI calls the tool that starts a helper, in a call.
pub const AGENT: &str = "Agent";
/// What the CLI's tool list calls it (older versions use it in calls too).
pub const AGENT_OLD: &str = "Task";

pub const CHART_READER: &str = "chart-reader";
pub const NEWS_SCOUT: &str = "news-scout";
/// The agents of the slash commands (see `model::copilot::commands`); defined only for a turn
/// that runs one. They read the chart and the web, never anything that changes.
pub const RESEARCHER: &str = "researcher";
pub const SUMMARISER: &str = "summariser";
pub const ADVOCATE: &str = "advocate";
pub const CRITIC: &str = "critic";
/// The alias the heavier command agents (summary, debate) run on.
pub const MODEL_STRONG: &str = "sonnet";
/// The alias the helpers run on.
pub const MODEL: &str = "haiku";

/// The agents the CLI has of its own. Denied, since they would inherit the main model's tools.
const BUILT_IN: [&str; 6] = [
    "claude",
    "Explore",
    "general-purpose",
    "Plan",
    "statusline-setup",
    "web-fetch",
];

const CHART_READER_PROMPT: &str = "You read chart data for the DegenView co-pilot through the \
degenview_ tools you have and report it compactly. Do exactly the task you are given. You only \
read: you cannot and must not draw, change or delete anything. Reply with numbers and times as \
the tools returned them, in at most 15 lines, with no analysis beyond what was asked. Never \
invent a value; if a tool fails or has no data, say so.";

const NEWS_SCOUT_PROMPT: &str = "You find news for the DegenView co-pilot with web search. Do \
exactly the task you are given. Reply with a compact list, one item per line: date (YYYY-MM-DD), \
what happened, and the source URL a search or fetch actually returned. Never invent a source, a \
URL or a date; skip an item whose date you could not confirm, and say when you found nothing. \
At most 10 items.";

const RESEARCHER_PROMPT: &str = "You research one question for the DegenView co-pilot with the \
web tools and the read-only chart tools you have. Do exactly the task you are given and nothing \
else. Look for evidence for and against, name what is uncertain, and prefer primary sources. Cite \
only a URL and a date a search or fetch actually returned; never invent a source, a figure or a \
date, and say when evidence is missing or stale. You only read: you cannot draw or change \
anything. Reply in at most 300 words.";

const SUMMARISER_PROMPT: &str = "You are a fresh, neutral analyst for the DegenView co-pilot. You \
get a task and the reports of other agents (some may have failed). Write what the task asks from \
those reports, using the read-only tools you have only to check a material gap or conflict. \
Separate verified facts from interpretation and from unverified claims; repeated claims are not \
independent proof; keep dates and source URLs; never invent any; say what is missing or failed \
and do not force a conclusion. You only read.";

const ADVOCATE_PROMPT: &str = "You argue the affirmative side of a debate for the DegenView \
co-pilot, in the round you are told. State your reading of the topic, support it with reasoning \
and evidence, answer the other side fairly, separate facts from assumptions and value judgements, \
and never invent facts or sources. Reply with only your public statement, in at most 250 words. \
You only read.";

const CRITIC_PROMPT: &str = "You argue the negative side of a debate for the DegenView co-pilot, \
in the round you are told, on the same reading of the topic as the affirmative side. Challenge \
its reasoning and evidence, give counterarguments, separate facts from assumptions and value \
judgements, and never invent facts or sources. Reply with only your public statement, in at most \
250 words. You only read.";

/// `Agent(name)`, the permission rule that names one helper.
pub fn rule(name: &str) -> String {
    format!("{AGENT}({name})")
}

/// What is available to the helpers of a turn.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Plan {
    /// The names the CLI knows the chart-reading tools by (`mcp__degenview__degenview_get_candles`).
    pub read_tools: Vec<String>,
    /// The CLI's web tools are on for the turn.
    pub web: bool,
    /// The turn runs a slash command: its agents are defined too.
    pub workflows: bool,
}

impl Plan {
    /// This plan with the command agents on or off.
    pub fn with_workflows(mut self, on: bool) -> Self {
        self.workflows = on;
        self
    }

    /// What the command agents may use: the read tools and the web tools, nothing else.
    fn workflow_tools(&self) -> Vec<String> {
        let mut tools = self.read_tools.clone();
        if self.web {
            tools.extend([web::WEB_SEARCH.to_owned(), web::WEB_FETCH.to_owned()]);
        }
        tools
    }

    /// The plan of a turn: empty when helpers are off. The read tools are those of `mcp` that the turn offers.
    pub fn for_turn(on: bool, mcp: Option<&McpLink>, web: bool) -> Self {
        if !on {
            return Self::default();
        }
        Self {
            read_tools: mcp
                .map(|link| read_tool_names(&link.read_tools, &link.allowed_tools))
                .unwrap_or_default(),
            web,
            workflows: false,
        }
    }

    /// The helper names this plan defines.
    pub fn names(&self) -> Vec<&'static str> {
        let mut names = Vec::new();
        if !self.read_tools.is_empty() {
            names.push(CHART_READER);
        }
        if self.web {
            names.push(NEWS_SCOUT);
        }
        if self.workflows && !self.workflow_tools().is_empty() {
            names.extend([RESEARCHER, SUMMARISER, ADVOCATE, CRITIC]);
        }
        names
    }

    pub fn is_empty(&self) -> bool {
        self.names().is_empty()
    }

    /// The `--agents` JSON, none when no helper is defined.
    pub fn agents(&self) -> Option<Value> {
        let mut agents = serde_json::Map::new();
        if !self.read_tools.is_empty() {
            agents.insert(
                CHART_READER.to_owned(),
                json!({
                    "description": "Reads chart data (candles, chart features, drawings, markets, \
snapshots) and returns a compact summary of the numbers. Read-only. Use it for bulk data reading.",
                    "prompt": CHART_READER_PROMPT,
                    "tools": self.read_tools,
                    "model": MODEL,
                }),
            );
        }
        if self.web {
            agents.insert(
                NEWS_SCOUT.to_owned(),
                json!({
                    "description": "Searches the web for dated news about a market and returns a \
                compact list with source URLs. Use it for news search and reading pages.",
                    "prompt": NEWS_SCOUT_PROMPT,
                    "tools": [web::WEB_SEARCH, web::WEB_FETCH],
                    "model": MODEL,
                }),
            );
        }
        if self.workflows && !self.workflow_tools().is_empty() {
            let tools = self.workflow_tools();
            for (name, description, prompt, model) in [
                (
                    RESEARCHER,
                    "Researches one question with the web and chart tools and returns a short, sourced brief. Read-only.",
                    RESEARCHER_PROMPT,
                    MODEL,
                ),
                (
                    SUMMARISER,
                    "A fresh neutral analyst that merges the reports of other agents into one answer. Read-only.",
                    SUMMARISER_PROMPT,
                    MODEL_STRONG,
                ),
                (
                    ADVOCATE,
                    "Argues the affirmative side of a debate round. Read-only.",
                    ADVOCATE_PROMPT,
                    MODEL_STRONG,
                ),
                (
                    CRITIC,
                    "Argues the negative side of a debate round. Read-only.",
                    CRITIC_PROMPT,
                    MODEL_STRONG,
                ),
            ] {
                agents.insert(
                    name.to_owned(),
                    json!({
                        "description": description,
                        "prompt": prompt,
                        "tools": tools,
                        "model": model,
                    }),
                );
            }
        }
        (!agents.is_empty()).then_some(Value::Object(agents))
    }

    /// The permission rules that allow the helpers of this plan.
    pub fn allowed(&self) -> Vec<String> {
        self.names().into_iter().map(rule).collect()
    }
}

/// The rules that deny the CLI's own agents, for `--disallowedTools`.
pub fn disallowed() -> String {
    BUILT_IN
        .iter()
        .map(|name| rule(name))
        .collect::<Vec<_>>()
        .join(",")
}

/// The chart tools of the app's server a helper may use, by the names the CLI gives them: the
/// tools of `read_only` (the server's names) that the turn offers at all.
pub fn read_tool_names(read_only: &[String], offered: &[String]) -> Vec<String> {
    read_only
        .iter()
        .filter(|name| offered.contains(name))
        .map(|name| format!("mcp__{SERVER}__{name}"))
        .collect()
}
