//! The tools the assistant may call, and the private copy of the script they work on.
//!
//! The assistant never touches the editor. A request starts with a [`Draft`], a copy of the open
//! script, and every tool reads or changes that copy. What comes out is compared with the script the
//! request started from and offered as a proposal, which the user reviews and applies as before. No
//! egui and no store here: a tool is text in, text out, so every rule is a plain test.
//!
//! The draft is kept with `\n` line endings whatever the file uses. A model writes `\n`, so an exact
//! match for text it copied would never succeed on a CRLF file; the file's own endings come back when
//! the proposal is built (`ai::match_line_endings`).

use super::backtest::{BacktestTool, Ran};
use super::optimize;
use super::outline;
use super::plan::Plan;
use super::profile::ProfileTool;
use super::prompt::{INLINE_SOURCE_CHARS, Mode};
use super::run_history;
use crate::clock::now_ms;
use crate::host::pine::optimize::{Request, Summary};
use crate::i18n::{tr, tr_n};
use crate::pine::compiler::program::InputValue;
use crate::pine::compiler::{self};
use crate::pine::strategy::properties::StrategyProperties;
use crate::pine::syntax::token::{Diagnostic, DiagnosticSeverity, Limits};
use crate::pine_studio::debug::DebugFeed;
use crate::pine_studio::drawer;
use crate::pine_studio::properties::to_values;
use crate::pine_studio::run_history::HistoryLink;
use crate::pine_studio::run_history::Origin;
use crate::pine_studio::run_history::panel;
use crate::pine_studio::run_history::record::{self, RunParts};
use crate::service::llm::{ToolCall, ToolSpec};
use crate::store::scripts::registry::LibraryRegistry;
use serde_json::{Value, json};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

/// What a tool's answer may hold. The model gets a cut one with a note saying so.
const MAX_RESULT_CHARS: usize = 8_000;
/// Lines `find_in_script` lists unless the call asks for fewer or more, and the most it will list.
const DEFAULT_FIND_LINES: usize = 40;
const MAX_FIND_LINES: usize = 80;
/// A found line is cut here: one minified line must not fill the answer.
const MAX_FOUND_LINE_CHARS: usize = 200;
/// Lines `read_script` returns for one call.
const MAX_READ_LINES: usize = 400;
const MAX_DIAGNOSTIC_LINES: usize = 20;
/// Problems listed after an edit; the full list is one `compile` away.
const MAX_PROBLEMS_AFTER_EDIT: usize = 5;
/// Places listed when `old` matches more than once.
const MAX_MATCHES_LISTED: usize = 6;

/// How a script is compiled for the diagnostics a tool reports.
pub type Compiler = fn(&str) -> Vec<Diagnostic>;

pub fn normalize(text: &str) -> String {
    text.replace("\r\n", "\n")
}

/// The assistant's working copy. Shared, so the panel can read how far it got when the user stops
/// a request that is still running.
#[derive(Clone, Default)]
pub struct Draft(Arc<Mutex<String>>);

impl Draft {
    pub fn new(source: &str) -> Self {
        Self(Arc::new(Mutex::new(normalize(source))))
    }

    pub fn text(&self) -> String {
        self.0.lock().map(|text| text.clone()).unwrap_or_default()
    }

    fn set(&self, text: String) {
        if let Ok(mut current) = self.0.lock() {
            *current = text;
        }
    }
}

/// What a tool call came to: what the model is told, and the line the panel shows.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Outcome {
    pub content: String,
    pub is_error: bool,
    pub summary: String,
    /// The plan `submit_plan` was given, which ends the request.
    pub plan: Option<Plan>,
}

impl Outcome {
    fn ok(content: String, summary: String) -> Self {
        Self {
            content: cap(content),
            is_error: false,
            summary,
            plan: None,
        }
    }

    /// An answer that is already bounded, so it is not cut at `MAX_RESULT_CHARS`.
    pub(super) fn bounded(content: String, summary: String) -> Self {
        Self {
            content,
            is_error: false,
            summary,
            plan: None,
        }
    }

    pub(in crate::pine_studio) fn error(message: impl Into<String>) -> Self {
        let message = message.into();
        Self {
            summary: message.clone(),
            content: message,
            is_error: true,
            plan: None,
        }
    }
}

/// What a tool is for, which decides the modes that have it.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// Looks, so every mode has it.
    Read,
    /// Changes the draft, so only Edit has it.
    Write,
    /// Hands the user a plan, so only Plan has it.
    Plan,
}

struct Tool {
    name: &'static str,
    kind: Kind,
}

const TOOLS: [Tool; 14] = [
    Tool {
        name: "read_script",
        kind: Kind::Read,
    },
    Tool {
        name: "outline_script",
        kind: Kind::Read,
    },
    Tool {
        name: "find_in_script",
        kind: Kind::Read,
    },
    Tool {
        name: "list_saved_scripts",
        kind: Kind::Read,
    },
    Tool {
        name: "read_saved_script",
        kind: Kind::Read,
    },
    Tool {
        name: "find_in_saved_script",
        kind: Kind::Read,
    },
    Tool {
        name: "compile",
        kind: Kind::Read,
    },
    Tool {
        name: "profile",
        kind: Kind::Read,
    },
    Tool {
        name: "backtest",
        kind: Kind::Read,
    },
    Tool {
        name: "optimize",
        kind: Kind::Read,
    },
    Tool {
        name: "run_history",
        kind: Kind::Read,
    },
    Tool {
        name: "edit_script",
        kind: Kind::Write,
    },
    Tool {
        name: "write_script",
        kind: Kind::Write,
    },
    Tool {
        name: "submit_plan",
        kind: Kind::Plan,
    },
];

fn allowed(tool: &Tool, mode: Mode) -> bool {
    match tool.kind {
        Kind::Read => true,
        Kind::Write => mode == Mode::Edit,
        Kind::Plan => mode == Mode::Plan,
    }
}

/// A script of the library as it was saved, for the tools that read other scripts. A copy taken
/// when the request is sent, so the worker never touches the store.
#[derive(Clone, Debug)]
pub struct SavedScript {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub source: String,
    /// The script the request is about. Its saved text may differ from the draft.
    pub open: bool,
}

/// The tools of one request, and the draft they work on.
#[derive(Clone)]
pub struct ToolBox {
    mode: Mode,
    draft: Draft,
    compile: Compiler,
    profile: Arc<ProfileTool>,
    backtest: Arc<BacktestTool>,
    /// The stored runs of the open script; none in tests, the gallery and with no script.
    history: Option<HistoryLink>,
    /// The saved scripts, read-only; none in tests and the gallery.
    library: Arc<Vec<SavedScript>>,
}

impl ToolBox {
    pub fn new(mode: Mode, source: &str, compile: Compiler) -> Self {
        Self {
            mode,
            draft: Draft::new(source),
            compile,
            profile: Arc::new(ProfileTool::new(None)),
            backtest: Arc::new(BacktestTool::new(None)),
            history: None,
            library: Arc::new(Vec::new()),
        }
    }

    /// Lets the saved-script tools read these scripts, as saved. They never change one.
    pub fn with_library(mut self, scripts: Vec<SavedScript>) -> Self {
        self.library = Arc::new(scripts);
        self
    }

    /// Lets `run_history` read the open script's stored runs.
    pub fn with_history(mut self, link: Option<HistoryLink>) -> Self {
        self.history = link;
        self
    }

    /// Gives `profile` and `backtest` the preview chart's bars to run the draft on. Without them they answer that
    /// there is nothing to run on.
    pub fn with_bars(mut self, feed: Option<DebugFeed>) -> Self {
        self.profile = Arc::new(ProfileTool::new(feed.clone()));
        let saved = self.backtest.saved().clone();
        self.backtest = Arc::new(BacktestTool::new(feed).with_saved(saved));
        self
    }

    /// Makes `backtest` start from the Properties the user saved in the preview; a call's own
    /// arguments win.
    pub fn with_properties(mut self, saved: StrategyProperties) -> Self {
        let feed = self.backtest.feed().cloned();
        self.backtest = Arc::new(BacktestTool::new(feed).with_saved(saved));
        self
    }

    pub fn draft(&self) -> &Draft {
        &self.draft
    }

    /// What the model is offered in this mode.
    pub fn specs(&self) -> Vec<ToolSpec> {
        TOOLS
            .iter()
            .filter(|tool| allowed(tool, self.mode))
            .map(|tool| spec(tool.name))
            .collect()
    }

    /// What the panel says while a call runs.
    pub fn label(call: &ToolCall) -> String {
        match call.name.as_str() {
            "read_script" => match (line_arg(&call.input, "start"), line_arg(&call.input, "end")) {
                (Some(start), Some(end)) => {
                    tr!("Reading lines {start}–{end}", start = start, end = end)
                }
                (Some(start), None) => tr!("Reading from line {start}", start = start),
                _ => tr!("Reading the script").to_owned(),
            },
            "outline_script" => "Outlining the script".to_owned(),
            "find_in_script" => match string_arg(&call.input, "query") {
                Some(query) => format!("Searching for {}", shortened(query)),
                None => "Searching the script".to_owned(),
            },
            "list_saved_scripts" => "Listing the saved scripts".to_owned(),
            "read_saved_script" => match string_arg(&call.input, "script") {
                Some(script) => format!("Reading {}", shortened(script)),
                None => "Reading a saved script".to_owned(),
            },
            "find_in_saved_script" => match string_arg(&call.input, "query") {
                Some(query) => format!("Searching a saved script for {}", shortened(query)),
                None => "Searching a saved script".to_owned(),
            },
            "compile" => tr!("Compiling the draft").to_owned(),
            "profile" => tr!("Profiling the draft").to_owned(),
            "backtest" => "Backtesting the draft".to_owned(),
            "optimize" => match optimize::input_count(&call.input) {
                0 => "Optimizing the draft".to_owned(),
                1 => "Optimizing 1 input".to_owned(),
                count => format!("Optimizing {count} inputs"),
            },
            "run_history" => match string_arg(&call.input, "action") {
                Some("compare") => "Comparing two runs".to_owned(),
                _ => "Reading the run history".to_owned(),
            },
            "submit_plan" => tr!("Writing up the plan").to_owned(),
            "edit_script" => tr!("Editing the script").to_owned(),
            "write_script" => tr!("Rewriting the script").to_owned(),
            other => tr!("Calling {tool}", tool = other),
        }
    }

    /// Runs one call. A call the model got wrong is an error result it can read and correct, never
    /// a failure of the request.
    pub fn run(&self, call: &ToolCall, cancel: &AtomicBool) -> Outcome {
        if let Some(reason) = &call.malformed {
            return Outcome::error(format!(
                "Could not read the arguments of `{}`. {reason} Call it again with a JSON object.",
                call.name
            ));
        }
        let Some(tool) = TOOLS.iter().find(|tool| tool.name == call.name) else {
            let available: Vec<&str> = TOOLS
                .iter()
                .filter(|tool| allowed(tool, self.mode))
                .map(|tool| tool.name)
                .collect();
            return Outcome::error(format!(
                "There is no tool named `{}`. Available: {}.",
                call.name,
                available.join(", ")
            ));
        };
        if !allowed(tool, self.mode) {
            return Outcome::error(format!(
                "`{}` is not available here: you are in {} mode and cannot change the script.",
                call.name,
                self.mode.name()
            ));
        }
        match tool.name {
            "read_script" => self.read(&call.input),
            "outline_script" => self.outline_draft(),
            "find_in_script" => self.find(&call.input),
            "list_saved_scripts" => self.list_saved(),
            "read_saved_script" => self.read_saved(&call.input),
            "find_in_saved_script" => self.find_saved(&call.input),
            "compile" => self.compile_draft(),
            "profile" => self.profile_draft(cancel),
            "backtest" => self.backtest_draft(&call.input, cancel),
            "optimize" => self.optimize_draft(&call.input, cancel),
            "run_history" => run_history::run(self.history.as_ref(), &call.input),
            "submit_plan" => Self::submit(&call.input),
            "edit_script" => self.edit(&call.input),
            _ => self.write(&call.input),
        }
    }

    fn read(&self, input: &Value) -> Outcome {
        let text = self.draft.text();
        let lines: Vec<&str> = text.lines().collect();
        let total = lines.len();
        if total == 0 {
            return Outcome::ok(
                "The script is empty.".to_owned(),
                tr!("Read the script").to_owned(),
            );
        }
        let start = line_arg(input, "start").unwrap_or(1);
        if start == 0 || start > total {
            return Outcome::error(format!(
                "Line {start} is outside the script, which has {total} lines."
            ));
        }
        let limit = start + MAX_READ_LINES - 1;
        let end = line_arg(input, "end")
            .unwrap_or(total)
            .min(total)
            .min(limit);
        if end < start {
            return Outcome::error(format!("`end` ({end}) is before `start` ({start})."));
        }
        let mut out = format!("Lines {start}\u{2013}{end} of {total} of the draft:\n");
        for (index, line) in lines[start - 1..end].iter().enumerate() {
            out.push_str(&format!("{}: {line}\n", start + index));
        }
        if end < total && line_arg(input, "end").is_none_or(|asked| asked > end) {
            out.push_str(&format!(
                "(Stopped at line {end}; call again with `start` {} for more.)\n",
                end + 1
            ));
        }
        let summary = if start == 1 && end == total {
            tr_n!(
                total,
                "Read the script · {count} line",
                "Read the script · {count} lines"
            )
        } else {
            tr!("Read lines {start}–{end}", start = start, end = end)
        };
        Outcome::ok(out, summary)
    }

    /// The saved scripts, one line each, the open one marked.
    fn list_saved(&self) -> Outcome {
        if self.library.is_empty() {
            return Outcome::ok(
                "There are no saved scripts to read.".to_owned(),
                "Listed the saved scripts \u{b7} none".to_owned(),
            );
        }
        let mut out = format!("{} saved scripts:\n", self.library.len());
        for script in self.library.iter() {
            out.push_str(&format!(
                "- id {} \u{b7} {} \u{b7} {} \u{b7} {} lines{}\n",
                script.id,
                script.name,
                script.kind,
                script.source.lines().count(),
                if script.open { " (open)" } else { "" }
            ));
        }
        out.push_str("Saved text only; the open script's unsaved changes are in the draft.\n");
        Outcome::ok(
            out,
            format!("Listed the saved scripts \u{b7} {}", self.library.len()),
        )
    }

    /// The saved script a call names, by id or by exact name, or the error to give the model.
    #[allow(clippy::result_large_err)] // The error is the tool's answer, built once per call.
    fn saved_by(&self, input: &Value) -> Result<&SavedScript, Outcome> {
        let Some(wanted) = string_arg(input, "script").map(str::trim) else {
            return Err(Outcome::error(
                "`script` is needed: the id or the exact name of a saved script. Call `list_saved_scripts`.",
            ));
        };
        if let Some(script) = self.library.iter().find(|script| script.id == wanted) {
            return Ok(script);
        }
        let named: Vec<&SavedScript> = self
            .library
            .iter()
            .filter(|script| script.name == wanted)
            .collect();
        match named.as_slice() {
            [one] => Ok(one),
            [] => {
                let names: Vec<String> = self
                    .library
                    .iter()
                    .map(|script| format!("`{}`", script.name))
                    .collect();
                Err(Outcome::error(format!(
                    "No saved script has the id or name `{wanted}`. Saved scripts: {}.",
                    if names.is_empty() {
                        "none".to_owned()
                    } else {
                        names.join(", ")
                    }
                )))
            }
            many => {
                let ids: Vec<&str> = many.iter().map(|script| script.id.as_str()).collect();
                Err(Outcome::error(format!(
                    "{} saved scripts are named `{wanted}`. Use one of their ids: {}.",
                    many.len(),
                    ids.join(", ")
                )))
            }
        }
    }

    /// Lines of a saved script, numbered like `read_script`.
    fn read_saved(&self, input: &Value) -> Outcome {
        let script = match self.saved_by(input) {
            Ok(script) => script,
            Err(outcome) => return outcome,
        };
        let text = normalize(&script.source);
        let lines: Vec<&str> = text.lines().collect();
        let total = lines.len();
        if total == 0 {
            return Outcome::ok(
                format!("The saved script `{}` is empty.", script.name),
                format!("Read {} \u{b7} empty", shortened(&script.name)),
            );
        }
        let start = line_arg(input, "start").unwrap_or(1);
        if start == 0 || start > total {
            return Outcome::error(format!(
                "Line {start} is outside `{}`, which has {total} lines.",
                script.name
            ));
        }
        let limit = start + MAX_READ_LINES - 1;
        let end = line_arg(input, "end")
            .unwrap_or(total)
            .min(total)
            .min(limit);
        if end < start {
            return Outcome::error(format!("`end` ({end}) is before `start` ({start})."));
        }
        let mut out = format!(
            "Lines {start}\u{2013}{end} of {total} of the saved script `{}` (read-only, as saved):\n",
            script.name
        );
        for (index, line) in lines[start - 1..end].iter().enumerate() {
            out.push_str(&format!("{}: {line}\n", start + index));
        }
        if end < total && line_arg(input, "end").is_none_or(|asked| asked > end) {
            out.push_str(&format!(
                "(Stopped at line {end}; call again with `start` {} for more.)\n",
                end + 1
            ));
        }
        Outcome::ok(
            out,
            format!(
                "Read {} \u{b7} lines {start}\u{2013}{end}",
                shortened(&script.name)
            ),
        )
    }

    /// The lines of a saved script that hold `query`.
    fn find_saved(&self, input: &Value) -> Outcome {
        let script = match self.saved_by(input) {
            Ok(script) => script,
            Err(outcome) => return outcome,
        };
        let Some(query) = string_arg(input, "query") else {
            return Outcome::error("`find_in_saved_script` needs `query`, a string.");
        };
        if query.is_empty() || query.contains('\n') {
            return Outcome::error("`query` must be some text on a single line.");
        }
        let shown = line_arg(input, "max")
            .unwrap_or(DEFAULT_FIND_LINES)
            .clamp(1, MAX_FIND_LINES);
        let text = normalize(&script.source);
        let found: Vec<(usize, &str)> = text
            .lines()
            .enumerate()
            .filter(|(_, line)| line.contains(query))
            .map(|(index, line)| (index + 1, line))
            .collect();
        let summary = format!(
            "Searched {} for {} \u{b7} {} match{}",
            shortened(&script.name),
            shortened(query),
            found.len(),
            if found.len() == 1 { "" } else { "es" }
        );
        if found.is_empty() {
            return Outcome::ok(
                format!(
                    "No line of the saved script `{}` contains `{query}`.",
                    script.name
                ),
                summary,
            );
        }
        let mut out = format!(
            "{} line{} of the saved script `{}` contain `{query}`:\n",
            found.len(),
            if found.len() == 1 { "" } else { "s" },
            script.name
        );
        for (number, line) in found.iter().take(shown) {
            out.push_str(&format!(
                "{number}: {}\n",
                shortened_to(line.trim_end(), MAX_FOUND_LINE_CHARS)
            ));
        }
        if found.len() > shown {
            out.push_str(&format!(
                "(Showing the first {shown}; narrow the query, or pass a larger `max` up to {MAX_FIND_LINES}.)\n"
            ));
        }
        Outcome::ok(out, summary)
    }

    fn outline_draft(&self) -> Outcome {
        let text = self.draft.text();
        let lines = text.lines().count();
        Outcome::bounded(
            outline::outline(&text),
            format!("Outlined the script \u{b7} {lines} lines"),
        )
    }

    /// The lines of the draft that hold `query`, as `read_script` would number them.
    fn find(&self, input: &Value) -> Outcome {
        let Some(query) = string_arg(input, "query") else {
            return Outcome::error("`find_in_script` needs `query`, a string.");
        };
        if query.is_empty() || query.contains('\n') {
            return Outcome::error("`query` must be some text on a single line.");
        }
        let shown = line_arg(input, "max")
            .unwrap_or(DEFAULT_FIND_LINES)
            .clamp(1, MAX_FIND_LINES);
        let text = self.draft.text();
        let found: Vec<(usize, &str)> = text
            .lines()
            .enumerate()
            .filter(|(_, line)| line.contains(query))
            .map(|(index, line)| (index + 1, line))
            .collect();
        let summary = format!(
            "Searched for {} \u{b7} {} match{}",
            shortened(query),
            found.len(),
            if found.len() == 1 { "" } else { "es" }
        );
        if found.is_empty() {
            return Outcome::ok(format!("No line of the draft contains `{query}`."), summary);
        }
        let mut out = format!(
            "{} line{} contain `{query}`:\n",
            found.len(),
            if found.len() == 1 { "" } else { "s" }
        );
        for (number, line) in found.iter().take(shown) {
            out.push_str(&format!(
                "{number}: {}\n",
                shortened_to(line.trim_end(), MAX_FOUND_LINE_CHARS)
            ));
        }
        if found.len() > shown {
            out.push_str(&format!(
                "(Showing the first {shown}; narrow the query, or pass a larger `max` up to {MAX_FIND_LINES}.)\n"
            ));
        }
        Outcome::ok(out, summary)
    }

    fn compile_draft(&self) -> Outcome {
        let diagnostics = (self.compile)(&self.draft.text());
        let shown = drawer::problems_summary(&diagnostics);
        if diagnostics.is_empty() {
            return Outcome::ok(
                "No problems: the draft compiles with no errors or warnings.".to_owned(),
                tr!("Compiled · {summary}", summary = shown),
            );
        }
        let summary = model_summary(&diagnostics);
        let all = drawer::copy_text(&diagnostics);
        let mut lines: Vec<&str> = all.lines().collect();
        let more = lines.len().saturating_sub(MAX_DIAGNOSTIC_LINES);
        lines.truncate(MAX_DIAGNOSTIC_LINES);
        let mut out = format!(
            "{summary} (code \u{b7} line:column  message):\n{}",
            lines.join("\n")
        );
        if more > 0 {
            out.push_str(&format!("\n\u{2026} and {more} more."));
        }
        Outcome::ok(out, tr!("Compiled · {summary}", summary = shown))
    }

    /// Takes the plan. It ends the request: the user reads it and decides.
    fn submit(input: &Value) -> Outcome {
        match Plan::parse(input) {
            Ok(plan) => Outcome {
                content: "Plan submitted. The user will review it. Say nothing more.".to_owned(),
                is_error: false,
                summary: tr_n!(
                    plan.steps.len(),
                    "Submitted the plan · {count} step",
                    "Submitted the plan · {count} steps"
                ),
                plan: Some(plan),
            },
            Err(reason) => Outcome::error(format!("The plan was not accepted. {reason}")),
        }
    }

    /// Profiles the draft, which has to compile first: a script with errors has nothing to run.
    fn profile_draft(&self, cancel: &AtomicBool) -> Outcome {
        let text = self.draft.text();
        let diagnostics = (self.compile)(&text);
        if diagnostics
            .iter()
            .any(|d| d.severity == DiagnosticSeverity::Error)
        {
            let all = drawer::copy_text(&diagnostics);
            let shown: Vec<&str> = all.lines().take(MAX_PROBLEMS_AFTER_EDIT).collect();
            return Outcome::error(format!(
                "The draft has errors, so it cannot be profiled. Fix them first:\n{}",
                shown.join("\n")
            ));
        }
        let mut outcome = self.profile.run(&text, cancel);
        outcome.content = cap(outcome.content);
        outcome
    }

    /// Backtests the draft, which has to compile first: a script with errors has nothing to run.
    fn backtest_draft(&self, input: &Value, cancel: &AtomicBool) -> Outcome {
        let text = self.draft.text();
        let diagnostics = (self.compile)(&text);
        if diagnostics
            .iter()
            .any(|d| d.severity == DiagnosticSeverity::Error)
        {
            let all = drawer::copy_text(&diagnostics);
            let shown: Vec<&str> = all.lines().take(MAX_PROBLEMS_AFTER_EDIT).collect();
            return Outcome::error(format!(
                "The draft has errors, so it cannot be backtested. Fix them first:\n{}",
                shown.join("\n")
            ));
        }
        let (mut outcome, ran) = self.backtest.run_with(&text, input, cancel);
        if let Some(ran) = ran {
            self.record_backtest(&text, &ran);
        }
        outcome.content = cap(outcome.content);
        outcome
    }

    /// Optimizes the draft's inputs; like `backtest`, the draft has to compile first.
    fn optimize_draft(&self, input: &Value, cancel: &AtomicBool) -> Outcome {
        let text = self.draft.text();
        let diagnostics = (self.compile)(&text);
        if diagnostics
            .iter()
            .any(|d| d.severity == DiagnosticSeverity::Error)
        {
            let all = drawer::copy_text(&diagnostics);
            let shown: Vec<&str> = all.lines().take(MAX_PROBLEMS_AFTER_EDIT).collect();
            return Outcome::error(format!(
                "The draft has errors, so it cannot be optimized. Fix them first:\n{}",
                shown.join("\n")
            ));
        }
        let (mut outcome, ran) = optimize::run_with(
            &text,
            input,
            self.backtest.feed(),
            self.backtest.saved(),
            cancel,
        );
        if let Some((request, summary)) = ran {
            self.record_optimizer(&text, &request, &summary);
        }
        outcome.content = cap(outcome.content);
        outcome
    }

    /// What a draft's run is recorded with: the open script's link and the chart's bars.
    fn run_parts(
        &self,
        origin: Origin,
        text: &str,
        inputs: &std::collections::HashMap<String, InputValue>,
        properties: &StrategyProperties,
    ) -> Option<(HistoryLink, RunParts)> {
        let link = self.history.clone()?;
        let feed = self.backtest.feed()?;
        let schema = compiler::compile(text, Limits::default(), &LibraryRegistry).input_schema;
        let mut stored = link.base_properties.clone();
        stored.extend(record::properties_map(&to_values(properties)));
        let parts = RunParts {
            origin,
            source_hash: record::source_hash(text),
            symbol: link.symbol.clone(),
            data_source: link.data_source,
            timeframe: link.timeframe.clone(),
            bars: feed.bars.len(),
            first_bar_ms: feed.bars.first()?.open_time,
            last_bar_ms: feed.bars.last()?.open_time,
            inputs: record::effective_inputs(&schema, inputs),
            properties: stored,
            now_ms: now_ms(),
        };
        Some((link, parts))
    }

    fn record_backtest(&self, text: &str, ran: &Ran) {
        let Some((link, parts)) =
            self.run_parts(Origin::Assistant, text, &ran.inputs, &ran.properties)
        else {
            return;
        };
        if let Some(entry) = record::backtest_entry(parts, &ran.report) {
            panel::lock(&link.store).add(entry);
            panel::flush(&link.store);
        }
    }

    fn record_optimizer(&self, text: &str, request: &Request, summary: &Summary) {
        let Some((link, parts)) = self.run_parts(
            Origin::AssistantOptimizer,
            text,
            &request.base_inputs,
            &request.properties,
        ) else {
            return;
        };
        if let Some(entry) = record::optimizer_entry(parts, request, summary) {
            panel::lock(&link.store).add(entry);
            panel::flush(&link.store);
        }
    }

    fn edit(&self, input: &Value) -> Outcome {
        let (Some(old), Some(new)) = (string_arg(input, "old"), string_arg(input, "new")) else {
            return Outcome::error("`edit_script` needs `old` and `new`, both strings.");
        };
        let (old, new) = (normalize(old), normalize(new));
        if old.is_empty() {
            return Outcome::error(
                "`old` is empty. Give the exact text to replace, with enough lines around it to be unique.",
            );
        }
        if old == new {
            return Outcome::error("`old` and `new` are the same, so nothing would change.");
        }
        let text = self.draft.text();
        let places: Vec<usize> = text.match_indices(&old).map(|(at, _)| at).collect();
        match places.as_slice() {
            [] => Outcome::error(not_found(&text, &old)),
            [at] => {
                let start_line = text[..*at].matches('\n').count() + 1;
                let edited = format!("{}{new}{}", &text[..*at], &text[at + old.len()..]);
                self.draft.set(edited);
                let end_line = start_line + new.matches('\n').count();
                self.after_change(false, start_line, end_line)
            }
            many => {
                let lines: Vec<String> = many
                    .iter()
                    .take(MAX_MATCHES_LISTED)
                    .map(|at| (text[..*at].matches('\n').count() + 1).to_string())
                    .collect();
                Outcome::error(format!(
                    "`old` matches {} places (lines {}{}). Include more of the surrounding lines so it matches once.",
                    many.len(),
                    lines.join(", "),
                    if many.len() > MAX_MATCHES_LISTED {
                        ", \u{2026}"
                    } else {
                        ""
                    }
                ))
            }
        }
    }

    fn write(&self, input: &Value) -> Outcome {
        let Some(text) = string_arg(input, "text") else {
            return Outcome::error("`write_script` needs `text`, a string with the whole script.");
        };
        if text.trim().is_empty() {
            return Outcome::error("`text` is empty. Give the whole script.");
        }
        if self.draft.text().chars().count() > INLINE_SOURCE_CHARS {
            return Outcome::error(
                "The script is long: sending all of it back costs as much as reading it. Change it with `edit_script`, a piece at a time.",
            );
        }
        let text = normalize(text);
        let lines = text.lines().count().max(1);
        self.draft.set(text);
        self.after_change(true, 1, lines)
    }

    /// What a change did, without a second call: the model sees at once whether it still compiles.
    fn after_change(&self, rewrite: bool, first: usize, last: usize) -> Outcome {
        let text = self.draft.text();
        let diagnostics = (self.compile)(&text);
        let summary = drawer::problems_summary(&diagnostics);
        let for_model = model_summary(&diagnostics);
        let total = text.lines().count();
        let verb = if rewrite { "Rewrote" } else { "Edited" };
        let place = if rewrite {
            format!("the whole script ({total} lines)")
        } else if first == last {
            format!("line {first}")
        } else {
            format!("lines {first}\u{2013}{last}")
        };
        let mut out = format!("{verb} {place}. The draft has {total} lines. Now: {for_model}.");
        if diagnostics
            .iter()
            .any(|d| d.severity == DiagnosticSeverity::Error)
        {
            let all = drawer::copy_text(&diagnostics);
            let shown: Vec<&str> = all.lines().take(MAX_PROBLEMS_AFTER_EDIT).collect();
            out.push_str(&format!("\n{}", shown.join("\n")));
        }
        // What the panel shows is in the user's language; `out` above is for the model.
        let shown = match (rewrite, first == last) {
            (true, _) => tr_n!(
                total,
                "Rewrote the whole script ({count} line) · {summary}",
                "Rewrote the whole script ({count} lines) · {summary}",
                summary = summary
            ),
            (false, true) => tr!(
                "Edited line {line} · {summary}",
                line = first,
                summary = summary
            ),
            (false, false) => tr!(
                "Edited lines {first}–{last} · {summary}",
                first = first,
                last = last,
                summary = summary
            ),
        };
        Outcome::ok(out, shown)
    }
}

/// Why `old` was not found, with the most likely reason first.
fn not_found(text: &str, old: &str) -> String {
    let mut message = String::from(
        "`old` was not found in the draft. It must match exactly, spaces and indentation included.",
    );
    if text.contains(old.trim()) {
        message.push_str(" The text is there, but not with the spaces or blank lines around it that you gave: copy it from `read_script`.");
    } else {
        message.push_str(
            " Do not include the `12: ` line numbers `read_script` prints. Read the lines again, then copy from them.",
        );
    }
    message
}

fn string_arg<'a>(input: &'a Value, name: &str) -> Option<&'a str> {
    input.get(name).and_then(Value::as_str)
}

fn line_arg(input: &Value, name: &str) -> Option<usize> {
    let value = input.get(name)?;
    value
        .as_u64()
        .map(|n| n as usize)
        // Some models send numbers as text.
        .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
}

fn shortened(text: &str) -> String {
    shortened_to(text, 40)
}

fn shortened_to(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut kept: String = text.chars().take(max.saturating_sub(1)).collect();
    kept.push('\u{2026}');
    kept
}

/// Cuts a long answer on a character boundary and says so.
fn cap(text: String) -> String {
    if text.chars().count() <= MAX_RESULT_CHARS {
        return text;
    }
    let kept: String = text.chars().take(MAX_RESULT_CHARS).collect();
    let cut = text.chars().count() - MAX_RESULT_CHARS;
    format!("{kept}\n\u{2026} (cut: {cut} more characters)")
}

fn spec(name: &str) -> ToolSpec {
    let (description, schema) = match name {
        "read_script" => (
            "Reads lines of the draft, which is your working copy of the script, with line numbers. \
The numbers are only for reference: never include them in text you give to another tool. With no \
arguments it reads from line 1 (at most 400 lines at a time).",
            json!({"type": "object", "properties": {
                "start": {"type": "integer", "description": "First line, counting from 1."},
                "end": {"type": "integer", "description": "Last line, inclusive."},
            }}),
        ),
        "outline_script" => (
            "A map of the draft: its declaration, size, order and plot calls, its functions, methods and \
types with their line ranges, and its inputs. Use it first on a long script. Takes no arguments.",
            json!({"type": "object", "properties": {}}),
        ),
        "find_in_script" => (
            "Lists the lines of the draft that contain some text (exact, case-sensitive), with their line \
numbers and how many lines match in all. Use it to find where a name is defined or used, then \
`read_script` around the hits.",
            json!({"type": "object", "properties": {
                "query": {"type": "string", "description": "The text to look for, on one line."},
                "max": {"type": "integer", "description": "Most lines to list. Default 40, at most 80."},
            }, "required": ["query"]}),
        ),
        "list_saved_scripts" => (
            "Lists the user's saved scripts: id, name, type and line count, the open script marked \
\"(open)\". Read-only, and only the saved text: never another script's unsaved draft. To change a \
script the user must open it; you can only change the draft of the open script. Takes no arguments.",
            json!({"type": "object", "properties": {}}),
        ),
        "read_saved_script" => (
            "Reads lines of another saved script, with line numbers, to reuse its code. Read-only, and \
only the saved text: never another script's unsaved draft. You cannot change it; to change a script \
the user must open it. With no `start` it reads from line 1 (at most 400 lines at a time).",
            json!({"type": "object", "properties": {
                "script": {"type": "string", "description": "The id or the exact name of a saved script."},
                "start": {"type": "integer", "description": "First line, counting from 1."},
                "end": {"type": "integer", "description": "Last line, inclusive."},
            }, "required": ["script"]}),
        ),
        "find_in_saved_script" => (
            "Lists the lines of another saved script that contain some text (exact, case-sensitive), \
with their line numbers. Read-only, and only the saved text: never another script's unsaved draft. \
You cannot change it; to change a script the user must open it.",
            json!({"type": "object", "properties": {
                "script": {"type": "string", "description": "The id or the exact name of a saved script."},
                "query": {"type": "string", "description": "The text to look for, on one line."},
                "max": {"type": "integer", "description": "Most lines to list. Default 40, at most 80."},
            }, "required": ["script", "query"]}),
        ),
        "compile" => (
            "Compiles the draft and lists its errors and warnings. Takes no arguments.",
            json!({"type": "object", "properties": {}}),
        ),
        "profile" => (
            "Runs the draft on the preview chart's bars (at most 500) and says where the time goes: \
the hottest lines with their share, time and number of executions, the hottest block and function. \
Use it to find what is slow before changing anything, and again after a change to check it. The \
draft must compile. Takes no arguments.",
            json!({"type": "object", "properties": {}}),
        ),
        "backtest" => (
            "Runs the draft, a strategy, on the preview chart's bars and returns its key figures \
(net profit, win rate, profit factor, drawdown, Sharpe, Sortino, buy and hold) and a short trade \
summary. Every argument is optional. `inputs` overrides script inputs by variable name; the other \
arguments override the strategy's Properties for this run only and change nothing in the editor. \
The draft must compile and call `strategy()`.",
            json!({"type": "object", "properties": {
                "inputs": {"type": "object", "description": "Input overrides: variable name to value."},
                "initial_capital": {"type": "number", "description": "Starting capital."},
                "order_size": {"type": "number", "description": "Default order size, in the unit of order_size_type."},
                "order_size_type": {"type": "string", "enum": ["fixed", "cash", "percent_of_equity"]},
                "commission": {"type": "number", "description": "Commission, in the unit of commission_type."},
                "commission_type": {"type": "string", "enum": ["percent", "cash_per_order", "cash_per_contract"]},
                "slippage": {"type": "number", "description": "Slippage in ticks."},
                "pyramiding": {"type": "integer", "description": "Most entries in one direction."},
                "from": {"type": "string", "description": "First day that may open trades, YYYY-MM-DD (UTC)."},
                "to": {"type": "string", "description": "Day trading stops, YYYY-MM-DD (UTC), exclusive."},
            }}),
        ),
        "optimize" => (
            "Tries many values of a strategy's inputs on the preview chart's bars and returns the best \
combinations, ranked by a metric on the first part of the bars (in-sample), with the score on the rest \
(out-of-sample) beside it, and the best inputs ready to pass to `backtest`. `inputs` is required: an \
input id to `{\"from\": n, \"to\": n, \"step\": n}` or `{\"values\": [..]}`; `{}` means the input's \
default range. A grid over 20,000 combinations is refused: use wider steps, fewer inputs or \
`search: \"random\"`. The other arguments override the strategy's Properties for these runs only, as in \
`backtest`. The draft must compile and call `strategy()`; nothing in the editor changes.",
            json!({"type": "object", "properties": {
                "inputs": {"type": "object", "description": "Inputs to vary: input id to {from, to, step}, {values: [..]} or {} for its default range."},
                "metric": {"type": "string", "enum": ["net_profit", "net_percent", "profit_factor", "sharpe", "sortino", "win_rate", "max_drawdown", "return_over_drawdown"], "description": "What to maximise. Default net_profit."},
                "search": {"type": "string", "enum": ["grid", "random"], "description": "Every combination (default) or a random sample."},
                "samples": {"type": "integer", "description": "Random search only: combinations to try. Default 100, at most 20000."},
                "min_trades": {"type": "integer", "description": "Rows with fewer trades are not ranked. Default 10."},
                "in_sample_percent": {"type": "integer", "description": "Percent of the bars used to rank; the rest checks it. 0 for no split, else 50 to 90. Default 70."},
                "initial_capital": {"type": "number", "description": "Starting capital."},
                "order_size": {"type": "number", "description": "Default order size, in the unit of order_size_type."},
                "order_size_type": {"type": "string", "enum": ["fixed", "cash", "percent_of_equity"]},
                "commission": {"type": "number", "description": "Commission, in the unit of commission_type."},
                "commission_type": {"type": "string", "enum": ["percent", "cash_per_order", "cash_per_contract"]},
                "slippage": {"type": "number", "description": "Slippage in ticks."},
                "pyramiding": {"type": "integer", "description": "Most entries in one direction."},
                "from": {"type": "string", "description": "First day that may open trades, YYYY-MM-DD (UTC)."},
                "to": {"type": "string", "description": "Day trading stops, YYYY-MM-DD (UTC), exclusive."},
            }, "required": ["inputs"]}),
        ),
        "run_history" => (
            "Reads the runs stored for the open script, newest first: preview runs, Optimizer runs and \
your own `backtest` and `optimize` calls, as the Report tab History lists them. \"list\" gives each \
run's id, date, origin, market, key figures, whether it is pinned and whether the script changed \
since. \"compare\" takes two ids and gives the figures before and after, what changed in the inputs \
and Properties, and whether each figure got better or worse. Use it to check a change against an \
earlier run. It only reads.",
            json!({"type": "object", "properties": {
                "action": {"type": "string", "enum": ["list", "compare"]},
                "limit": {"type": "integer", "description": "list only: most runs to show, 1 to 30. Default 10."},
                "ids": {"type": "array", "items": {"type": "integer"}, "description": "compare only: exactly two run ids from `list`."},
            }, "required": ["action"]}),
        ),
        "submit_plan" => (
            "Gives the user your plan to approve, revise or discard. Call it once, when you have looked \
enough, and say nothing after it.",
            json!({"type": "object", "properties": {
                "summary": {"type": "string", "description": "What you found, with the figures you measured, and what the plan comes to."},
                "steps": {"type": "array", "description": "The steps, in order.", "items": {
                    "type": "object", "properties": {
                        "title": {"type": "string", "description": "A short name for the step."},
                        "detail": {"type": "string", "description": "What to change and why."},
                        "lines": {"type": "string", "description": "The lines it applies to, such as \"12-20\"."},
                    }, "required": ["title", "detail"]}},
                "expected_effect": {"type": "string", "description": "What the user should see afterwards, and whether that is measured or a guess."},
            }, "required": ["summary", "steps"]}),
        ),
        "edit_script" => (
            "Replaces one piece of the draft. `old` must match the draft exactly (spaces, indentation \
and all) and exactly once, so include enough surrounding lines to be unique. Prefer several small \
edits to rewriting. The answer says whether the draft still compiles.",
            json!({"type": "object", "properties": {
                "old": {"type": "string", "description": "The exact text to replace, without line numbers."},
                "new": {"type": "string", "description": "What to put there. May be empty to delete."},
            }, "required": ["old", "new"]}),
        ),
        _ => (
            "Replaces the whole draft. Use it only when most of the script changes; otherwise use \
`edit_script`. The answer says whether the draft still compiles.",
            json!({"type": "object", "properties": {
                "text": {"type": "string", "description": "The complete script."},
            }, "required": ["text"]}),
        ),
    };
    ToolSpec {
        name: name.to_owned(),
        description: description.to_owned(),
        schema,
    }
}

/// "3 errors", "1 warning", "2 errors · 1 warning" or "No problems", always in English: the model
/// reads it, so it does not follow the language of the interface.
fn model_summary(diagnostics: &[Diagnostic]) -> String {
    let errors = diagnostics
        .iter()
        .filter(|d| d.severity == DiagnosticSeverity::Error)
        .count();
    let warnings = diagnostics.len() - errors;
    let counted =
        |count: usize, noun: &str| format!("{count} {noun}{}", if count == 1 { "" } else { "s" });
    match (errors, warnings) {
        (0, 0) => "No problems".to_owned(),
        (errors, 0) => counted(errors, "error"),
        (0, warnings) => counted(warnings, "warning"),
        (errors, warnings) => format!(
            "{} \u{b7} {}",
            counted(errors, "error"),
            counted(warnings, "warning")
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pine::{DiagnosticCategory, SourceRange};

    fn clean(_: &str) -> Vec<Diagnostic> {
        Vec::new()
    }

    fn failing(source: &str) -> Vec<Diagnostic> {
        if source.contains("oops") {
            vec![Diagnostic::error(
                "PINE3001",
                DiagnosticCategory::Runtime,
                "Undeclared identifier 'oops'",
                SourceRange::ZERO,
            )]
        } else {
            Vec::new()
        }
    }

    const SCRIPT: &str = "//@version=6\nindicator(\"x\")\nlen = 14\nplot(close)\nplot(open)\n";

    impl ToolBox {
        fn run_for_test(&self, call: &ToolCall) -> Outcome {
            self.run(call, &AtomicBool::new(false))
        }
    }

    fn call(name: &str, input: Value) -> ToolCall {
        ToolCall {
            id: "t".to_owned(),
            name: name.to_owned(),
            input,
            malformed: None,
        }
    }

    fn edit_box() -> ToolBox {
        ToolBox::new(Mode::Edit, SCRIPT, clean)
    }

    fn library_box(mode: Mode) -> ToolBox {
        let saved = |id: &str, name: &str, source: &str, open: bool| SavedScript {
            id: id.to_owned(),
            name: name.to_owned(),
            kind: "Indicator".to_owned(),
            source: source.to_owned(),
            open,
        };
        ToolBox::new(mode, SCRIPT, clean).with_library(vec![
            saved("id-a", "Alpha", "one\ntwo\nthree\n", true),
            saved("id-b", "Beta", "len = 14\nplot(close)\n", false),
            saved("id-c", "Twin", "first\n", false),
            saved("id-d", "Twin", "second\n", false),
        ])
    }

    #[test]
    fn the_list_of_saved_scripts_marks_the_open_one() {
        let out = library_box(Mode::Ask).run_for_test(&call("list_saved_scripts", json!({})));
        assert!(!out.is_error, "{}", out.content);
        assert!(
            out.content
                .contains("id-a \u{b7} Alpha \u{b7} Indicator \u{b7} 3 lines (open)")
        );
        assert!(
            out.content
                .contains("id-b \u{b7} Beta \u{b7} Indicator \u{b7} 2 lines\n")
        );
    }

    #[test]
    fn a_saved_script_is_read_by_name_and_by_id() {
        let tools = library_box(Mode::Ask);
        for wanted in ["Beta", "id-b"] {
            let out = tools.run_for_test(&call("read_saved_script", json!({"script": wanted})));
            assert!(!out.is_error, "{}", out.content);
            assert!(out.content.contains("2: plot(close)"), "{}", out.content);
        }
    }

    #[test]
    fn a_name_two_scripts_share_is_an_error_that_lists_their_ids() {
        let tools = library_box(Mode::Ask);
        let out = tools.run_for_test(&call("read_saved_script", json!({"script": "Twin"})));
        assert!(out.is_error);
        assert!(out.content.contains("id-c") && out.content.contains("id-d"));
        let out = tools.run_for_test(&call("read_saved_script", json!({"script": "Nope"})));
        assert!(out.is_error);
        assert!(out.content.contains("`Alpha`") && out.content.contains("`Beta`"));
    }

    #[test]
    fn a_range_of_a_saved_script_can_be_read_and_searched() {
        let tools = library_box(Mode::Ask);
        let out = tools.run_for_test(&call(
            "read_saved_script",
            json!({"script": "Alpha", "start": 2, "end": 3}),
        ));
        assert!(out.content.contains("2: two") && out.content.contains("3: three"));
        assert!(!out.content.contains("1: one"));
        let out = tools.run_for_test(&call(
            "find_in_saved_script",
            json!({"script": "id-b", "query": "close"}),
        ));
        assert!(out.content.contains("2: plot(close)"), "{}", out.content);
    }

    #[test]
    fn every_mode_has_the_saved_script_tools() {
        for mode in [Mode::Ask, Mode::Plan, Mode::Edit] {
            let tools = library_box(mode);
            let names: Vec<String> = tools.specs().into_iter().map(|spec| spec.name).collect();
            for name in [
                "list_saved_scripts",
                "read_saved_script",
                "find_in_saved_script",
            ] {
                assert!(names.contains(&name.to_owned()), "{mode:?} {name}");
            }
            let out = tools.run_for_test(&call("list_saved_scripts", json!({})));
            assert!(!out.is_error, "{mode:?}");
        }
    }

    #[test]
    fn ask_has_the_reading_tools_and_edit_adds_the_writing_ones() {
        let names = |mode| {
            ToolBox::new(mode, SCRIPT, clean)
                .specs()
                .into_iter()
                .map(|spec| spec.name)
                .collect::<Vec<_>>()
        };
        let reading = [
            "read_script",
            "outline_script",
            "find_in_script",
            "list_saved_scripts",
            "read_saved_script",
            "find_in_saved_script",
            "compile",
            "profile",
            "backtest",
            "optimize",
            "run_history",
        ];
        assert_eq!(names(Mode::Ask), reading);
        assert_eq!(names(Mode::Plan), [&reading[..], &["submit_plan"]].concat());
        assert_eq!(
            names(Mode::Edit),
            [&reading[..], &["edit_script", "write_script"]].concat()
        );
    }

    #[test]
    fn plan_mode_reads_and_submits_but_cannot_write_and_edit_cannot_submit() {
        let plan = ToolBox::new(Mode::Plan, SCRIPT, clean);
        let refused = plan.run_for_test(&call(
            "edit_script",
            json!({"old": "len = 14", "new": "len = 20"}),
        ));
        assert!(refused.is_error);
        assert_eq!(plan.draft().text(), SCRIPT);
        let submit = json!({"summary": "s", "steps": [{"title": "t", "detail": "d"}]});
        let edit = edit_box().run_for_test(&call("submit_plan", submit.clone()));
        assert!(edit.is_error);
        assert!(edit.plan.is_none());
        let ok = plan.run_for_test(&call("submit_plan", submit));
        assert!(!ok.is_error);
        assert_eq!(ok.summary, "Submitted the plan \u{b7} 1 step");
        assert_eq!(ok.plan.unwrap().steps[0].title, "t");
    }

    #[test]
    fn a_plan_that_is_not_accepted_says_why() {
        let plan = ToolBox::new(Mode::Plan, SCRIPT, clean);
        let outcome = plan.run_for_test(&call("submit_plan", json!({"summary": "s", "steps": []})));
        assert!(outcome.is_error);
        assert!(outcome.content.contains("not accepted"));
        assert!(outcome.plan.is_none());
    }

    #[test]
    fn every_spec_is_an_object_schema() {
        for spec in edit_box().specs() {
            assert_eq!(spec.schema["type"], "object", "{}", spec.name);
            assert!(!spec.description.is_empty());
        }
    }

    #[test]
    fn ask_cannot_write_even_if_the_model_calls_a_writing_tool() {
        let tools = ToolBox::new(Mode::Ask, SCRIPT, clean);
        let outcome = tools.run_for_test(&call(
            "edit_script",
            json!({"old": "len = 14", "new": "len = 20"}),
        ));
        assert!(outcome.is_error);
        assert!(outcome.content.contains("cannot change the script"));
        let outcome = tools.run_for_test(&call("write_script", json!({"text": "x"})));
        assert!(outcome.is_error);
        assert_eq!(tools.draft().text(), SCRIPT);
    }

    #[test]
    fn reading_numbers_the_lines_and_clamps_the_range() {
        let tools = edit_box();
        let all = tools.run_for_test(&call("read_script", json!({})));
        assert!(!all.is_error);
        assert!(
            all.content
                .starts_with("Lines 1\u{2013}5 of 5 of the draft:\n1: //@version=6\n")
        );
        assert!(all.content.contains("3: len = 14\n"));
        assert_eq!(all.summary, "Read the script \u{b7} 5 lines");
        let part = tools.run_for_test(&call("read_script", json!({"start": 3, "end": 99})));
        assert!(
            part.content
                .contains("3: len = 14\n4: plot(close)\n5: plot(open)")
        );
        assert!(!part.content.contains("2: indicator"));
        assert_eq!(part.summary, "Read lines 3\u{2013}5");
        // Numbers sent as text are read as numbers.
        let text = tools.run_for_test(&call("read_script", json!({"start": "4", "end": "4"})));
        assert!(text.content.contains("4: plot(close)"));
    }

    #[test]
    fn reading_outside_the_script_is_an_error_the_model_can_read() {
        let tools = edit_box();
        let past = tools.run_for_test(&call("read_script", json!({"start": 40})));
        assert!(past.is_error);
        assert!(past.content.contains("5 lines"));
        let backwards = tools.run_for_test(&call("read_script", json!({"start": 4, "end": 2})));
        assert!(backwards.is_error);
        let zero = tools.run_for_test(&call("read_script", json!({"start": 0})));
        assert!(zero.is_error);
    }

    #[test]
    fn a_long_script_is_read_in_pages() {
        let long: String = (1..=1000).map(|n| format!("x{n} = {n}\n")).collect();
        let tools = ToolBox::new(Mode::Edit, &long, clean);
        let page = tools.run_for_test(&call("read_script", json!({})));
        assert!(page.content.contains("400: x400 = 400"));
        assert!(!page.content.contains("401: "));
        assert!(page.content.contains("`start` 401"));
    }

    #[test]
    fn an_edit_replaces_one_exact_match_and_reports_where() {
        let tools = edit_box();
        let outcome = tools.run_for_test(&call(
            "edit_script",
            json!({"old": "len = 14", "new": "len = 20"}),
        ));
        assert!(!outcome.is_error, "{}", outcome.content);
        assert_eq!(outcome.summary, "Edited line 3 \u{b7} No problems");
        assert!(outcome.content.contains("Now: No problems."));
        assert_eq!(
            tools.draft().text(),
            "//@version=6\nindicator(\"x\")\nlen = 20\nplot(close)\nplot(open)\n"
        );
    }

    #[test]
    fn an_edit_spanning_lines_reports_the_new_range() {
        let tools = edit_box();
        let outcome = tools.run_for_test(&call(
            "edit_script",
            json!({"old": "plot(close)\n", "new": "a = 1\nb = 2\nplot(close)\n"}),
        ));
        assert_eq!(
            outcome.summary,
            "Edited lines 4\u{2013}7 \u{b7} No problems"
        );
    }

    #[test]
    fn an_edit_that_matches_nothing_says_why_and_changes_nothing() {
        let tools = edit_box();
        let missing = tools.run_for_test(&call(
            "edit_script",
            json!({"old": "len = 99", "new": "len = 1"}),
        ));
        assert!(missing.is_error);
        assert!(missing.content.contains("not found"));
        assert!(missing.content.contains("line numbers"));
        // Present, but not as written.
        let spaced = tools.run_for_test(&call(
            "edit_script",
            json!({"old": "  len = 14  ", "new": "len = 1"}),
        ));
        assert!(spaced.is_error);
        assert!(spaced.content.contains("copy it from `read_script`"));
        assert_eq!(tools.draft().text(), SCRIPT);
    }

    #[test]
    fn an_edit_that_matches_twice_lists_the_places() {
        let tools = edit_box();
        let outcome = tools.run_for_test(&call(
            "edit_script",
            json!({"old": "plot(", "new": "plot( "}),
        ));
        assert!(outcome.is_error);
        assert!(outcome.content.contains("matches 2 places (lines 4, 5)"));
        assert_eq!(tools.draft().text(), SCRIPT);
    }

    #[test]
    fn nonsense_edits_are_refused() {
        let tools = edit_box();
        assert!(
            tools
                .run_for_test(&call("edit_script", json!({"old": "", "new": "x"})))
                .is_error
        );
        assert!(
            tools
                .run_for_test(&call("edit_script", json!({"old": "len", "new": "len"})))
                .is_error
        );
        assert!(
            tools
                .run_for_test(&call("edit_script", json!({"old": "len"})))
                .is_error
        );
        assert!(
            tools
                .run_for_test(&call("edit_script", json!({"old": 3, "new": "x"})))
                .is_error
        );
        assert_eq!(tools.draft().text(), SCRIPT);
    }

    #[test]
    fn a_crlf_script_is_edited_with_unix_line_endings() {
        let crlf = SCRIPT.replace('\n', "\r\n");
        let tools = ToolBox::new(Mode::Edit, &crlf, clean);
        assert_eq!(tools.draft().text(), SCRIPT);
        let outcome = tools.run_for_test(&call(
            "edit_script",
            json!({"old": "len = 14\nplot(close)", "new": "len = 9\nplot(close)"}),
        ));
        assert!(!outcome.is_error, "{}", outcome.content);
        // What the model writes with CRLF in it is normalised too.
        let again = tools.run_for_test(&call(
            "edit_script",
            json!({"old": "len = 9\r\nplot(close)", "new": "len = 5\r\nplot(close)"}),
        ));
        assert!(!again.is_error);
        assert!(tools.draft().text().contains("len = 5\nplot(close)"));
        assert!(!tools.draft().text().contains('\r'));
    }

    #[test]
    fn a_change_reports_whether_the_draft_still_compiles() {
        let tools = ToolBox::new(Mode::Edit, SCRIPT, failing);
        let outcome = tools.run_for_test(&call(
            "edit_script",
            json!({"old": "len = 14", "new": "len = oops"}),
        ));
        assert!(!outcome.is_error);
        assert!(outcome.content.contains("Now: 1 error."));
        assert!(outcome.content.contains("PINE3001"));
        assert_eq!(outcome.summary, "Edited line 3 \u{b7} 1 error");
    }

    #[test]
    fn writing_replaces_the_whole_draft() {
        let tools = edit_box();
        let outcome = tools.run_for_test(&call(
            "write_script",
            json!({"text": "//@version=6\r\nindicator(\"y\")\r\n"}),
        ));
        assert!(!outcome.is_error);
        assert_eq!(
            outcome.summary,
            "Rewrote the whole script (2 lines) \u{b7} No problems"
        );
        assert_eq!(tools.draft().text(), "//@version=6\nindicator(\"y\")\n");
        assert!(
            tools
                .run_for_test(&call("write_script", json!({"text": "  \n"})))
                .is_error
        );
        assert!(
            tools
                .run_for_test(&call("write_script", json!({})))
                .is_error
        );
    }

    #[test]
    fn compile_lists_the_problems_and_says_so_when_there_are_none() {
        let tools = ToolBox::new(Mode::Ask, "plot(oops)", failing);
        let outcome = tools.run_for_test(&call("compile", json!({})));
        assert!(!outcome.is_error);
        assert!(outcome.content.starts_with("1 error"));
        assert!(outcome.content.contains("Undeclared identifier"));
        let ok = ToolBox::new(Mode::Ask, SCRIPT, clean).run_for_test(&call("compile", json!({})));
        assert!(ok.content.starts_with("No problems"));
        assert_eq!(ok.summary, "Compiled \u{b7} No problems");
    }

    #[test]
    fn optimizing_a_draft_with_errors_is_refused() {
        let tools = ToolBox::new(Mode::Ask, "oops", failing);
        let outcome = tools.run_for_test(&call("optimize", json!({"inputs": {"len": {}}})));
        assert!(outcome.is_error);
        assert!(
            outcome.content.contains("cannot be optimized"),
            "{}",
            outcome.content
        );
    }

    #[test]
    fn optimize_is_labelled_by_its_inputs() {
        let label = |input| ToolBox::label(&call("optimize", input));
        assert_eq!(label(json!({})), "Optimizing the draft");
        assert_eq!(
            label(json!({"inputs": {"a": {}, "b": {}}})),
            "Optimizing 2 inputs"
        );
    }

    #[test]
    fn a_call_the_model_got_wrong_is_an_error_result_not_a_failure() {
        let tools = edit_box();
        let mut bad = call("read_script", json!({}));
        bad.malformed = Some("The arguments were not valid JSON: eof.".to_owned());
        let outcome = tools.run_for_test(&bad);
        assert!(outcome.is_error);
        assert!(outcome.content.contains("not valid JSON"));
        let unknown = tools.run_for_test(&call("run_the_markets", json!({})));
        assert!(unknown.is_error);
        for name in [
            "read_script",
            "edit_script",
            "list_saved_scripts",
            "read_saved_script",
        ] {
            assert!(unknown.content.contains(name), "{}", unknown.content);
        }
    }

    #[test]
    fn a_long_answer_is_cut_with_a_note() {
        let long = "x".repeat(MAX_RESULT_CHARS + 50);
        let cut = cap(long);
        assert!(cut.ends_with("(cut: 50 more characters)"));
        assert_eq!(cap("short".to_owned()), "short");
    }

    fn stored(key: &str, at_ms: i64, net: f64) -> crate::pine_studio::run_history::Entry {
        use crate::pine_studio::run_history::{Entry, InputRow, Origin, StoredFigures};
        use degenview_market_core::DataSource;
        Entry {
            id: 0,
            at_ms,
            origin: Origin::Preview,
            label: None,
            pinned: false,
            key: key.to_owned(),
            source_hash: "h1".to_owned(),
            symbol: "BTCUSDT".to_owned(),
            data_source: DataSource::Binance,
            timeframe: "1h".to_owned(),
            bars: 10,
            first_bar_ms: 0,
            last_bar_ms: 10,
            inputs: vec![InputRow {
                id: "len".to_owned(),
                title: "Length".to_owned(),
                value: crate::model::pine::instance::StoredInput::Int(net as i64),
            }],
            properties: Default::default(),
            figures: Some(StoredFigures {
                trades: 12,
                net_profit: net,
                net_percent: net / 10.0,
                profit_factor: Some(1.5),
                max_drawdown: 50.0,
                max_drawdown_fraction: 0.05,
                win_rate: Some(0.5),
                sharpe: None,
                sortino: None,
            }),
            optimizer: None,
        }
    }

    fn history_box(runs: &[(i64, f64)]) -> ToolBox {
        use crate::pine_studio::run_history::{HistoryLink, RunHistory};
        let mut store = RunHistory::open(None, "script");
        for (n, (at, net)) in runs.iter().enumerate() {
            store.add(stored(&format!("k{n}"), *at, *net));
        }
        let link = HistoryLink {
            store: Arc::new(Mutex::new(store)),
            current_hash: Some("h2".to_owned()),
            symbol: "BTCUSDT".to_owned(),
            data_source: degenview_market_core::DataSource::Binance,
            timeframe: "1h".to_owned(),
            base_properties: Default::default(),
        };
        edit_box().with_history(Some(link))
    }

    #[test]
    fn run_history_without_a_link_says_there_is_none_and_is_not_an_error() {
        let out = edit_box().run_for_test(&call("run_history", json!({"action": "list"})));
        assert!(!out.is_error);
        assert_eq!(out.content, "There is no run history for this script yet.");
        let out = history_box(&[]).run_for_test(&call("run_history", json!({"action": "list"})));
        assert!(!out.is_error);
        assert!(out.content.contains("no run history"));
    }

    #[test]
    fn run_history_lists_newest_first_and_respects_the_limit() {
        let tools = history_box(&[
            (86_400_000, 100.0),
            (2 * 86_400_000, 200.0),
            (3 * 86_400_000, 300.0),
        ]);
        let out = tools.run_for_test(&call("run_history", json!({"action": "list"})));
        assert!(!out.is_error);
        let at = |needle: &str| out.content.find(needle).unwrap_or(usize::MAX);
        assert!(at("#3 1970-01-04") < at("#2 1970-01-03"));
        assert!(at("#2 1970-01-03") < at("#1 1970-01-02"));
        assert!(out.content.contains("net_profit 300.00"));
        assert!(out.content.contains("script_changed"));
        let out = tools.run_for_test(&call("run_history", json!({"action": "list", "limit": 1})));
        assert!(out.content.contains("#3 ") && !out.content.contains("#2 "));
        assert!(out.content.contains("1 of 3 runs"));
    }

    #[test]
    fn run_history_compares_two_runs_and_names_valid_ids_for_an_unknown_one() {
        let tools = history_box(&[(1_000, 100.0), (2_000, 300.0)]);
        let out = tools.run_for_test(&call(
            "run_history",
            json!({"action": "compare", "ids": [2, 1]}),
        ));
        assert!(!out.is_error, "{}", out.content);
        assert!(
            out.content
                .contains("- Net profit: 100.00 -> 300.00, change +200.00, better")
        );
        assert!(out.content.contains("Length: 100 -> 300"));
        let out = tools.run_for_test(&call(
            "run_history",
            json!({"action": "compare", "ids": [1, 9]}),
        ));
        assert!(out.is_error);
        assert!(
            out.content.contains("No run with id 9") && out.content.contains("Valid ids: 2, 1")
        );
        let out = tools.run_for_test(&call(
            "run_history",
            json!({"action": "compare", "ids": [1]}),
        ));
        assert!(out.is_error);
    }

    #[test]
    fn labels_say_what_a_call_is_doing() {
        let label = |name, input| ToolBox::label(&call(name, input));
        assert_eq!(label("read_script", json!({})), "Reading the script");
        assert_eq!(
            label("read_script", json!({"start": 3, "end": 9})),
            "Reading lines 3\u{2013}9"
        );
        assert_eq!(label("compile", json!({})), "Compiling the draft");
        assert_eq!(
            label("run_history", json!({"action": "list"})),
            "Reading the run history"
        );
        assert_eq!(
            label("run_history", json!({"action": "compare", "ids": [1, 2]})),
            "Comparing two runs"
        );
        assert_eq!(label("edit_script", json!({})), "Editing the script");
    }

    fn long_script() -> String {
        let mut source = String::from("//@version=6\nindicator(\"long\")\n");
        for n in 0..2_000 {
            source.push_str(&format!("f{n}(x) =>\n    x + {n}\n"));
        }
        assert!(source.chars().count() > INLINE_SOURCE_CHARS);
        source
    }

    #[test]
    fn find_lists_matching_lines_with_their_numbers_and_the_total() {
        let found = edit_box().run_for_test(&call("find_in_script", json!({"query": "plot("})));
        assert!(!found.is_error);
        assert_eq!(
            found.content,
            "2 lines contain `plot(`:\n4: plot(close)\n5: plot(open)\n"
        );
        assert_eq!(found.summary, "Searched for plot( \u{b7} 2 matches");
    }

    #[test]
    fn find_with_no_hit_says_so_and_matches_case_exactly() {
        let none = edit_box().run_for_test(&call("find_in_script", json!({"query": "PLOT"})));
        assert!(!none.is_error);
        assert_eq!(none.content, "No line of the draft contains `PLOT`.");
    }

    #[test]
    fn find_stops_at_the_asked_for_count_and_at_the_cap_but_counts_every_match() {
        let tools = ToolBox::new(Mode::Ask, &long_script(), clean);
        let few = tools.run_for_test(&call("find_in_script", json!({"query": "x + ", "max": 3})));
        assert!(
            few.content.starts_with("2000 lines contain"),
            "{}",
            few.content
        );
        assert_eq!(
            few.content
                .lines()
                .filter(|l| l.contains(":     x + "))
                .count(),
            3
        );
        assert!(few.content.contains("Showing the first 3"));
        let default = tools.run_for_test(&call("find_in_script", json!({"query": "x + "})));
        assert_eq!(
            default
                .content
                .lines()
                .filter(|l| l.contains(":     x + "))
                .count(),
            40
        );
        let capped = tools.run_for_test(&call(
            "find_in_script",
            json!({"query": "x + ", "max": 5000}),
        ));
        assert_eq!(
            capped
                .content
                .lines()
                .filter(|l| l.contains(":     x + "))
                .count(),
            80
        );
    }

    #[test]
    fn find_numbers_lines_from_one_on_a_crlf_script() {
        let tools = ToolBox::new(Mode::Ask, "a\r\nb\r\nneedle\r\n", clean);
        let found = tools.run_for_test(&call("find_in_script", json!({"query": "needle"})));
        assert_eq!(found.content, "1 line contain `needle`:\n3: needle\n");
    }

    #[test]
    fn find_needs_a_one_line_query() {
        for input in [json!({}), json!({"query": ""}), json!({"query": "a\nb"})] {
            assert!(
                edit_box()
                    .run_for_test(&call("find_in_script", input))
                    .is_error
            );
        }
    }

    #[test]
    fn outline_script_describes_the_current_draft_after_edits() {
        let tools = edit_box();
        let before = tools.run_for_test(&call("outline_script", json!({})));
        assert!(
            before.content.contains("plot: 2 calls"),
            "{}",
            before.content
        );
        tools.run_for_test(&call(
            "edit_script",
            json!({"old": "plot(open)\n", "new": ""}),
        ));
        let after = tools.run_for_test(&call("outline_script", json!({})));
        assert!(after.content.contains("plot: 1 call,"), "{}", after.content);
    }

    #[test]
    fn write_script_is_refused_on_a_long_draft_but_edit_script_still_works() {
        let tools = ToolBox::new(Mode::Edit, &long_script(), clean);
        let refused = tools.run_for_test(&call("write_script", json!({"text": "x = 1"})));
        assert!(refused.is_error);
        assert!(
            refused.content.contains("edit_script"),
            "{}",
            refused.content
        );
        assert_eq!(tools.draft().text(), normalize(&long_script()));
        let edited = tools.run_for_test(&call(
            "edit_script",
            json!({"old": "f7(x) =>\n    x + 7\n", "new": "f7(x) =>\n    x + 70\n"}),
        ));
        assert!(!edited.is_error, "{}", edited.content);
        assert!(tools.draft().text().contains("x + 70"));
    }

    #[test]
    fn the_new_tools_are_labelled() {
        assert_eq!(
            ToolBox::label(&call("outline_script", json!({}))),
            "Outlining the script"
        );
        assert_eq!(
            ToolBox::label(&call("find_in_script", json!({"query": "len"}))),
            "Searching for len"
        );
    }

    const CROSS: &str = "//@version=6\nstrategy(\"T\", overlay = true)\nlen = input.int(5, \"Len\")\nfast = ta.sma(close, len)\nslow = ta.sma(close, 12)\nif ta.crossover(fast, slow)\n    strategy.entry(\"L\", strategy.long)\nif ta.crossunder(fast, slow)\n    strategy.close(\"L\")\n";
    const FLAT: &str = "//@version=6\nstrategy(\"T\", overlay = true)\nlen = input.int(5, \"Len\")\nplot(ta.sma(close, len))\n";

    fn bars_feed() -> DebugFeed {
        use crate::pine::compiler::program::{ChartTheme, SymbolInfo};
        use degenview_market_core::Kline;
        const DAY: i64 = 86_400_000;
        let start = 1_704_067_200_000_i64;
        let bars: Vec<Kline> = (0..200)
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
            now_ms: start + 200 * DAY,
            bars,
            symbol: SymbolInfo::default(),
            inputs: Default::default(),
            visible_range: None,
            theme: ChartTheme::DARK,
            label: "TEST \u{b7} 1D".to_owned(),
            timeframe_seconds: None,
        }
    }

    fn recording_box(
        source: &str,
        linked: bool,
    ) -> (
        ToolBox,
        Option<Arc<Mutex<crate::pine_studio::run_history::RunHistory>>>,
    ) {
        use crate::pine_studio::run_history::{HistoryLink, RunHistory};
        let store = Arc::new(Mutex::new(RunHistory::open(None, "script")));
        let link = HistoryLink {
            store: store.clone(),
            current_hash: None,
            symbol: "LINKSYM".to_owned(),
            data_source: degenview_market_core::DataSource::Binance,
            timeframe: "1D".to_owned(),
            base_properties: Default::default(),
        };
        let tools = ToolBox::new(Mode::Edit, source, clean)
            .with_bars(Some(bars_feed()))
            .with_history(linked.then_some(link));
        (tools, linked.then_some(store))
    }

    fn origins(
        store: &Arc<Mutex<crate::pine_studio::run_history::RunHistory>>,
    ) -> Vec<crate::pine_studio::run_history::Origin> {
        panel::lock(store)
            .entries()
            .iter()
            .map(|e| e.origin)
            .collect()
    }

    #[test]
    fn a_backtest_adds_one_assistant_entry_and_the_same_call_again_adds_none() {
        let (tools, store) = recording_box(CROSS, true);
        let store = store.unwrap();
        let out = tools.run_for_test(&call("backtest", json!({})));
        assert!(!out.is_error, "{}", out.content);
        assert_eq!(origins(&store), [Origin::Assistant]);
        tools.run_for_test(&call("backtest", json!({})));
        assert_eq!(origins(&store).len(), 1);
        tools.run_for_test(&call("backtest", json!({"inputs": {"len": 7}})));
        assert_eq!(origins(&store).len(), 2);
    }

    #[test]
    fn an_assistant_entry_takes_the_symbol_of_the_link() {
        let (tools, store) = recording_box(CROSS, true);
        let store = store.unwrap();
        tools.run_for_test(&call("backtest", json!({})));
        let guard = panel::lock(&store);
        assert_eq!(guard.entries()[0].symbol, "LINKSYM");
    }

    #[test]
    fn a_backtest_with_no_trades_adds_no_entry() {
        let (tools, store) = recording_box(FLAT, true);
        let store = store.unwrap();
        let out = tools.run_for_test(&call("backtest", json!({})));
        assert!(!out.is_error, "{}", out.content);
        assert!(origins(&store).is_empty());
    }

    #[test]
    fn an_optimize_adds_one_assistant_optimizer_entry() {
        let (tools, store) = recording_box(CROSS, true);
        let store = store.unwrap();
        let out = tools.run_for_test(&call(
            "optimize",
            json!({"inputs": {"len": {"from": 3, "to": 8, "step": 1}}, "min_trades": 1}),
        ));
        assert!(!out.is_error, "{}", out.content);
        assert_eq!(origins(&store), [Origin::AssistantOptimizer]);
    }

    #[test]
    fn without_a_link_nothing_is_recorded_and_the_answer_is_unchanged() {
        let (tools, none) = recording_box(CROSS, false);
        assert!(none.is_none());
        let out = tools.run_for_test(&call("backtest", json!({})));
        assert!(!out.is_error, "{}", out.content);
    }
}
