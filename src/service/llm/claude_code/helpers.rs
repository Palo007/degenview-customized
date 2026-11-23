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
}

impl Plan {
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
