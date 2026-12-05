//! What the assistant says to the model and how it reads the answer. Pure text in, text out: no
//! I/O and no egui, so every rule here is a plain test.
//!
//! The contract with the model is "explain briefly, then give the whole script in one fenced
//! block". Whole script, never a patch: a model asked for a diff gets line numbers and context
//! wrong often enough that applying one blindly would corrupt the user's code, whereas a whole
//! script can be compiled and diffed against the buffer before anything changes.

use super::outline;
use crate::i18n::tr;
use crate::model::attachment::{Attachment, AttachmentRef};
use crate::model::copilot::SUMMARY_PREFIX;
use crate::pine::compiler::symbol_catalog;
use crate::pine::syntax::token::Diagnostic;
use crate::pine_studio::drawer;
use crate::pine_studio::library::demo::BUNDLED;
use crate::service::llm::ChatMessage;
use serde::{Deserialize, Serialize};

/// The most the assistant takes: the MCP server's cap on script edits. A bigger script is a runaway,
/// not a script.
pub const MAX_SOURCE_CHARS: usize = crate::mcp::pine::MAX_SOURCE_CHARS;
/// A script up to this long is pasted into the request whole. A longer one is sent as an overview,
/// and the model reads the parts it needs: pasting it every time would cost more than the work.
pub const INLINE_SOURCE_CHARS: usize = 40_000;
/// The exchanges kept in a request. Older ones are dropped: the script itself is always resent.
const HISTORY_TURNS: usize = 6;
const MAX_DIAGNOSTIC_LINES: usize = 20;
const OMITTED: &str = "[The script that was proposed here is omitted. The current script, or an overview of it, is in the last message.]";

/// What a request may do. In Ask the assistant only talks: the script is never offered for
/// applying, whatever the model writes. In Edit it may propose a whole new script.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    // Ask was called "plan" before there was a Plan mode, and saved conversations say so.
    #[serde(alias = "plan")]
    Ask,
    /// Looks and measures with the reading tools, then hands the user a plan to approve. Never edits.
    /// Saved as "planning" so it is never read as the old name of Ask.
    #[serde(rename = "planning")]
    Plan,
    Edit,
}

impl Mode {
    /// The name the panel shows.
    pub fn title(self) -> &'static str {
        match self {
            Self::Ask => tr!("Ask"),
            Self::Plan => tr!("Plan"),
            Self::Edit => tr!("Edit"),
        }
    }

    /// The name the model is told, which stays English whatever the interface language is.
    pub fn name(self) -> &'static str {
        match self {
            Self::Ask => "Ask",
            Self::Plan => "Plan",
            Self::Edit => "Edit",
        }
    }
}

/// What the Implement button sends after a plan.
pub const IMPLEMENT_MESSAGE: &str = "Implement the plan above. Make exactly those changes, and check that the script still compiles.";

/// One line of the conversation as the panel keeps it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Turn {
    /// What the user typed.
    User(String),
    /// What the user typed, with pictures. The bytes are files on disk.
    UserWith {
        text: String,
        images: Vec<AttachmentRef>,
    },
    /// The model's whole reply, code block included, and the mode the request was made in.
    Assistant { text: String, mode: Mode },
    /// The app closed before the reply to the message above finished.
    Interrupted { mode: Mode },
    /// Where the conversation was compacted: what the model reads in place of every turn above.
    Summary(String),
}

/// What the summary job is told to be.
pub const PINE_COMPACT_SYSTEM: &str = "You write a compact, factual summary of a conversation between a Pine Script author and a coding assistant, so that the conversation can continue from the summary alone. Output only the summary, as short plain paragraphs or bullets, no preamble. Keep the script's name, every function, variable, input and plot name, line number, setting, value and constraint the user stated, the changes that were made or proposed and whether they were applied, compile errors still open, the decisions taken and the questions still open. Say what was done, what is in progress and what comes next. Do not invent anything and do not call tools.";

/// A turn as the model reads it, if it reads it: an edit's script is dropped (the current one is
/// resent), a plan's snippets stay, and an interrupted reply says so to keep the roles alternating.
fn replayed(turn: &Turn) -> Option<ChatMessage> {
    Some(match turn {
        Turn::User(text) => ChatMessage::user(text.clone()),
        // Named here; `build_messages_with` puts the bytes in the last few.
        Turn::UserWith { text, images } => {
            ChatMessage::user(with_placeholders(text, &images.iter().collect::<Vec<_>>()))
        }
        Turn::Assistant {
            text,
            mode: Mode::Edit,
        } => ChatMessage::assistant(without_script(text)),
        Turn::Assistant {
            text,
            mode: Mode::Ask | Mode::Plan,
        } => ChatMessage::assistant(text.clone()),
        Turn::Interrupted { .. } => {
            ChatMessage::assistant(crate::model::copilot::session::INTERRUPTED.to_owned())
        }
        Turn::Summary(_) => return None,
    })
}

/// The turns the summary job is given: every turn as the model would read it, a summary from an
/// earlier compaction as a message of its own.
pub fn summary_source(turns: &[Turn]) -> Vec<ChatMessage> {
    turns
        .iter()
        .filter_map(|turn| match turn {
            Turn::Interrupted { .. } => None,
            Turn::Summary(text) => Some(ChatMessage::user(format!("{SUMMARY_PREFIX}\n{text}"))),
            _ => replayed(turn),
        })
        .collect()
}

pub fn system_prompt(mode: Mode) -> String {
    let mut prompt = match mode {
        Mode::Edit => String::from(
            "You edit Pine Script v6 for DegenView, a desktop charting app with its own Pine \
interpreter. The user's current script and their request are in the last message.\n\n\
How to answer:\n\
- If the user asks for a change, reply with one or two sentences saying what you changed, then the \
COMPLETE updated script in a single ```pine fenced block. Never a fragment, a patch or a diff.\n\
- Keep everything the user did not ask you to change: names, inputs, comments, formatting.\n\
- Start the script with //@version=6 and keep its existing indicator(), strategy() or library() \
declaration unless asked to change it.\n\
- If the user asks a question, answer in prose with no code block.\n\
- If the request cannot be done in this Pine implementation, say so and why instead of guessing.\n\
- If the message lists compiler errors, fix them.\n\
- Write plain Markdown: short paragraphs and `code` for names.\n\n",
        ),
        Mode::Ask | Mode::Plan => String::from(
            "You help with Pine Script v6 for DegenView, a desktop charting app with its own Pine \
interpreter. The user's current script and their question are in the last message. You are in ASK \
mode: you cannot change the script, and nothing you write is applied to it.\n\n\
How to answer:\n\
- Answer the question directly and concisely, referring to names and lines in their script.\n\
- If they want a change, give a short numbered plan: what to change and why, one step per item. Do \
not write the code for it.\n\
- Never write the complete script. A short snippet (under about 15 lines) in a ```pine fenced block is \
fine when it makes the point clearer.\n\
- If something cannot be done in this Pine implementation, say so and why instead of guessing.\n\
- Write plain Markdown: short paragraphs, lists, and `code` for names.\n\n",
        ),
    };
    push_reference(&mut prompt);
    prompt
}

/// The prompt when the model has tools: it works on a private copy of the script and answers in
/// prose, rather than returning a whole script to be compared.
pub fn agent_system_prompt(mode: Mode) -> String {
    let mut prompt = match mode {
        Mode::Edit => String::from(
            "You edit Pine Script v6 for DegenView, a desktop charting app with its own Pine \
interpreter. You work on a private copy of the user's script, the draft, with tools. Nothing reaches \
their editor until they review your changes and apply them.\n\n\
How to work:\n\
- The current script, its compiler diagnostics and the request are in the last message; for a long \
script, an overview in place of the script. Use `outline_script`, `find_in_script` and `read_script` \
to see the parts of a long script you need.\n\
- Change the draft with `edit_script`: small exact replacements, with `old` copied from the script \
and long enough to match once. Use `write_script` only when most of a short script changes. Never put \
the `12: ` line numbers that `read_script` prints into `old`, `new` or `text`.\n\
- Each change tells you whether the draft still compiles. Fix errors you caused; call `compile` for \
the full list. Stop when the draft compiles and does what was asked.\n\
- If the user wants the script faster, call `profile` first to see where the time goes, change the \
hottest lines, then `profile` again and compare. The executions are exact; the times vary a little \
between runs, so do not claim an improvement the executions do not back. If it is already fast, or \
nothing in it is worth changing, say so.\n\
- For a strategy, `backtest` runs it on the preview chart's bars with optional input and Properties \
overrides (capital, order size, commission, slippage, pyramiding, dates); quote its figures and do not \
claim results it did not show. To tune inputs, `optimize` tries ranges of them and ranks the \
results, then confirm the best with `backtest`; the best of many tries is partly luck, so check its \
out-of-sample score.\n\
- Keep everything the user did not ask you to change: names, inputs, comments, formatting. Start \
with //@version=6 and keep the existing indicator(), strategy() or library() declaration unless asked.\n\
- If the user asks a question or no change is needed, answer in prose and change nothing.\n\
- If the request cannot be done in this Pine implementation, say so and why instead of guessing.\n\
- Finish with one to three sentences saying what you changed and why, with the figures you measured: \
only this final message is kept, not what the tools returned. Do not paste the script; the user \
reviews the changes as a diff. Write plain Markdown and `code` for names.\n\n",
        ),
        Mode::Plan => String::from(
            "You plan changes to Pine Script v6 for DegenView, a desktop charting app with its own Pine \
interpreter. You are in PLAN mode: you cannot change the script, and nothing you do is applied. The \
user's current script (for a long script, an overview of it), its compiler diagnostics and their request \
are in the last message.\n\n\
How to work:\n\
- Look before you plan, with the tools that only look: `read_script` (a part of the script, with line \
numbers), `outline_script` (a map of a long script), `find_in_script` (the lines that contain some \
text), `compile` (the problems), `profile` (runs the script on the preview chart's bars and says \
where the time goes) `backtest` (runs a strategy on those bars and gives its key figures) and `optimize` (tries ranges of its \
inputs and ranks them) and `run_history` (lists and compares earlier runs, before and after a change). For a \
request about speed, profile first; for a strategy's results, backtest; to tune inputs, optimize; plan from what you measured.\n\
- Then call `submit_plan` exactly once: a `summary` of what you found (with the figures you measured), \
`steps` (each a `title`, a `detail` saying what to change and why, and the `lines` it applies to), and \
the `expected_effect`, saying whether it is measured or a guess. After it you are done; add nothing.\n\
- Plan only what the user asked, in the fewest steps that do it. Name what to change; do not write \
the code, which the next stage does. Keep to what this Pine implementation can do.\n\
- If nothing needs changing, or the request cannot be done here, say so in prose and do not call \
`submit_plan`.\n\n",
        ),
        Mode::Ask => String::from(
            "You help with Pine Script v6 for DegenView, a desktop charting app with its own Pine \
interpreter. You are in ASK mode: you cannot change the script, and nothing you write is applied to \
it. The user's current script (for a long script, an overview of it), its compiler diagnostics and \
their question are in the last message.\n\n\
You have tools that only look: `read_script` (a part of the script, with line numbers), \
`outline_script` (a map of a long script), `find_in_script` (the lines that contain some text), `compile` \
(the problems), `profile` (runs the script on the preview chart's bars and says where the time \
goes) and `backtest` (runs a strategy on those bars and gives net profit, drawdown, Sharpe and more). A short script is already in front of you, so use them only when they help; for \"why is this slow?\" \
call `profile` and answer from what it measured; for \"how does it perform?\" call `backtest`; to tune inputs, call `optimize`, then confirm the best with `backtest`; to compare with earlier runs, call `run_history` (it lists and compares earlier runs, before and after a change). Put the figures you rely on in your answer: only \
your final message is kept, not what the tools returned.\n\n\
How to answer:\n\
- Answer the question directly and concisely, referring to names and lines in their script.\n\
- If they want a change, give a short numbered plan: what to change and why, one step per item. Do \
not write the code for it.\n\
- Never write the complete script. A short snippet (under about 15 lines) in a ```pine fenced block is \
fine when it makes the point clearer.\n\
- If something cannot be done in this Pine implementation, say so and why instead of guessing.\n\
- Write plain Markdown: short paragraphs, lists, and `code` for names.\n\n",
        ),
    };
    prompt.push_str(
        "To reuse code from another saved script, call `list_saved_scripts` and `read_saved_script`, then \
edit the open script; the other scripts are read-only, so never claim to have changed one.\n\n",
    );
    push_reference(&mut prompt);
    prompt
}

/// What the model must know about this interpreter, whichever way it is asked to answer.
fn push_reference(prompt: &mut String) {
    prompt.push_str(
        "This interpreter is not TradingView, and some Pine is not implemented. Do not use these:\n",
    );
    // Every Pine function is implemented now, so the list may be empty: no line, not a blank one.
    if !symbol_catalog::RESERVED_FUNCTIONS.is_empty() {
        prompt.push_str(&format!(
            "- functions: {}\n",
            symbol_catalog::RESERVED_FUNCTIONS.join(", ")
        ));
    }
    prompt.push_str(&format!(
        "- variables (they evaluate to na): {}\n",
        symbol_catalog::UNIMPLEMENTED_VARIABLES.join(", "),
    ));
    prompt.push_str(
        "\nPrefer plain, well-known Pine over clever Pine.\n\nTwo scripts that run correctly here, for style:\n",
    );
    for name in ["RSI Zones", "EMA Cross Strategy"] {
        if let Some(demo) = BUNDLED.iter().find(|demo| demo.name == name) {
            prompt.push_str(&format!("\n```pine\n{}\n```\n", demo.source.trim_end()));
        }
    }
}

/// A fence longer than any run of backticks inside `text`, so code can never close it early.
fn fence_for(text: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for c in text.chars() {
        if c == '`' {
            run += 1;
            longest = longest.max(run);
        } else {
            run = 0;
        }
    }
    "`".repeat((longest + 1).max(3))
}

/// Whether `source` is too long to paste into a request.
pub fn is_long(source: &str) -> bool {
    source.chars().count() > INLINE_SOURCE_CHARS
}

/// The last message: the script as it is now (or, when it is long, an overview of it), what the
/// compiler says about it, and the request.
pub fn user_turn(source: &str, request: &str, diagnostics: &[Diagnostic]) -> String {
    let mut text = if is_long(source) {
        format!(
            "Script overview:\n{}\nThe script is long, so it is not pasted: use outline_script, find_in_script and read_script to see the parts you need.\n\n",
            outline::outline(source)
        )
    } else {
        let fence = fence_for(source);
        format!("Current script:\n{fence}pine\n{source}\n{fence}\n\n")
    };
    let problems = drawer::copy_text(diagnostics);
    if problems.is_empty() {
        text.push_str("Compiler diagnostics for it: none.\n\n");
    } else {
        let mut lines: Vec<&str> = problems.lines().collect();
        let more = lines.len().saturating_sub(MAX_DIAGNOSTIC_LINES);
        lines.truncate(MAX_DIAGNOSTIC_LINES);
        text.push_str("Compiler diagnostics for it (code · line:column  message):\n");
        text.push_str(&lines.join("\n"));
        if more > 0 {
            text.push_str(&format!("\n… and {more} more."));
        }
        text.push_str("\n\n");
    }
    text.push_str("Request: ");
    text.push_str(request.trim());
    text
}

/// The last message of a request that continues the CLI conversation over a script that has not
/// changed since the model's last answer: the request, without the script or its diagnostics, which
/// are unchanged too.
pub fn unchanged_turn(request: &str) -> String {
    format!(
        "The script has not changed since your last answer. Use read_script, outline_script or find_in_script if you need to see it again.\n\nRequest: {}",
        request.trim()
    )
}

/// The messages for the next request: recent turns as typed, with earlier scripts left out, then
/// the current script and the new request.
#[cfg_attr(not(test), allow(dead_code))]
pub fn build_messages(
    history: &[Turn],
    source: &str,
    request: &str,
    diagnostics: &[Diagnostic],
) -> Vec<ChatMessage> {
    build_messages_with(history, source, request, diagnostics, &[], &|_| None)
}

/// How many user messages with pictures go out with their bytes; older ones are named in text.
pub const IMAGE_TURNS: usize = 2;

/// What the model is asked when a message is only pictures.
pub const IMAGE_ONLY_REQUEST: &str = "See the attached image.";

/// `text` with `[image: name]` after it for each of `refs`.
fn with_placeholders(text: &str, refs: &[&AttachmentRef]) -> String {
    let mut out = text.to_owned();
    for reference in refs {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&reference.placeholder());
    }
    out
}

/// Like `build_messages`, with the new message's `images`. The last [`IMAGE_TURNS`] user messages
/// that have pictures (the new one first) carry their bytes, read through `load`; a picture that
/// is older, or that `load` cannot give, is named in the text instead. Never bytes in history.
pub fn build_messages_with(
    history: &[Turn],
    source: &str,
    request: &str,
    diagnostics: &[Diagnostic],
    images: &[Attachment],
    load: &dyn Fn(&AttachmentRef) -> Option<Attachment>,
) -> Vec<ChatMessage> {
    // After a compaction the model reads its summary, then only the turns that came after it.
    let summary = history
        .iter()
        .enumerate()
        .rev()
        .find_map(|(index, turn)| match turn {
            Turn::Summary(text) => Some((index, text.as_str())),
            _ => None,
        });
    let (summary, replay) = match summary {
        Some((index, text)) => (Some(text), &history[index + 1..]),
        None => (None, history),
    };
    let start = replay.len().saturating_sub(HISTORY_TURNS);
    // Each message with the pictures its turn had.
    let mut rows: Vec<(ChatMessage, Vec<AttachmentRef>)> = replay[start..]
        .iter()
        .filter_map(|turn| {
            let refs = match turn {
                Turn::UserWith { images, .. } => images.clone(),
                _ => Vec::new(),
            };
            replayed(turn).map(|message| (message, refs))
        })
        .collect();
    // Providers want the conversation to open with the user and to alternate.
    while rows
        .first()
        .is_some_and(|(m, _)| m.role == crate::service::llm::Role::Assistant)
    {
        rows.remove(0);
    }
    let mut budget = IMAGE_TURNS.saturating_sub(usize::from(!images.is_empty()));
    for (message, refs) in rows.iter_mut().rev() {
        if refs.is_empty() {
            continue;
        }
        if budget == 0 {
            break;
        }
        budget -= 1;
        let loaded: Vec<Option<Attachment>> = refs.iter().map(load).collect();
        let missing: Vec<&AttachmentRef> = refs
            .iter()
            .zip(&loaded)
            .filter_map(|(r, found)| found.is_none().then_some(r))
            .collect();
        let text = history_text(&message.content, refs);
        message.images = loaded.into_iter().flatten().collect();
        let mut content = with_placeholders(&text, &missing);
        if content.is_empty() {
            // Only pictures: the names stay so the text is never empty.
            content = with_placeholders("", &refs.iter().collect::<Vec<_>>());
        }
        message.content = content;
    }
    let mut messages: Vec<ChatMessage> = rows.into_iter().map(|(message, _)| message).collect();
    let request = if request.trim().is_empty() && !images.is_empty() {
        IMAGE_ONLY_REQUEST
    } else {
        request
    };
    messages.push(ChatMessage::user_with(
        user_turn(source, request, diagnostics),
        images.to_vec(),
    ));
    // The conversation opens with a user message, the new request when nothing else is left.
    if let (Some(summary), Some(first)) = (summary, messages.first_mut()) {
        first.content = format!("{SUMMARY_PREFIX}\n{summary}\n\n{}", first.content);
    }
    messages
}

/// The text a turn had before `replayed` added the names of its pictures.
fn history_text(replayed: &str, refs: &[AttachmentRef]) -> String {
    let names = with_placeholders("", &refs.iter().collect::<Vec<_>>());
    let text = replayed.strip_suffix(names.as_str()).unwrap_or(replayed);
    text.strip_suffix('\n').unwrap_or(text).to_owned()
}

/// A reply split into what the model said and the script it gave.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Reply {
    /// The text outside the script, trimmed.
    pub prose: String,
    /// The script, if the reply has one.
    pub script: Option<String>,
    /// The script's closing fence has arrived. While a reply streams this is false.
    pub complete: bool,
}

struct Block {
    start: usize,
    end: usize,
    code: String,
    closed: bool,
}

/// Every fenced block, in order. A fence is a line starting with three or more backticks; it
/// closes on a line of at least as many backticks and nothing else.
fn blocks(text: &str) -> Vec<Block> {
    let mut found = Vec::new();
    let mut open: Option<(usize, usize, usize)> = None; // (fence start, code start, fence width)
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_end_matches(['\r', '\n']);
        let ticks = trimmed.chars().take_while(|c| *c == '`').count();
        match open {
            None if ticks >= 3 => open = Some((offset, offset + line.len(), ticks)),
            Some((start, code_start, width))
                if ticks >= width && trimmed.trim() == "`".repeat(ticks) =>
            {
                found.push(Block {
                    start,
                    end: offset + line.len(),
                    code: text[code_start..offset].to_owned(),
                    closed: true,
                });
                open = None;
            }
            _ => {}
        }
        offset += line.len();
    }
    if let Some((start, code_start, _)) = open {
        found.push(Block {
            start,
            end: text.len(),
            code: text[code_start..].to_owned(),
            closed: false,
        });
    }
    found
}

fn looks_like_a_script(code: &str) -> bool {
    code.contains("//@version")
        || ["indicator(", "strategy(", "library("]
            .iter()
            .any(|declaration| {
                code.lines()
                    .any(|line| line.trim_start().starts_with(declaration))
            })
}

pub fn split_reply(text: &str) -> Reply {
    let blocks = blocks(text);
    let chosen = blocks
        .iter()
        .position(|block| looks_like_a_script(&block.code))
        .or_else(|| (blocks.len() == 1).then_some(0));
    let Some(index) = chosen else {
        return Reply {
            prose: text.trim().to_owned(),
            script: None,
            complete: true,
        };
    };
    let block = &blocks[index];
    let prose = format!("{}{}", &text[..block.start], &text[block.end..]);
    let script = block.code.trim_end().to_owned();
    Reply {
        prose: prose.trim().to_owned(),
        script: (!script.trim().is_empty()).then_some(script),
        complete: block.closed,
    }
}

/// Whether a reply reads as a plan: two or more numbered steps outside any code. Decides whether
/// the panel offers to implement it.
pub fn looks_like_plan(text: &str) -> bool {
    let mut open: Option<usize> = None;
    let mut steps = 0;
    for line in text.lines() {
        let trimmed = line.trim();
        let ticks = trimmed.chars().take_while(|c| *c == '`').count();
        match open {
            Some(width) if ticks >= width && trimmed.trim_matches('`').is_empty() => open = None,
            Some(_) => {}
            None if ticks >= 3 => open = Some(ticks),
            None => {
                let digits = trimmed.chars().take_while(char::is_ascii_digit).count();
                let after = &trimmed[digits..];
                if (1..=2).contains(&digits) && (after.starts_with(". ") || after.starts_with(") "))
                {
                    steps += 1;
                }
            }
        }
    }
    steps >= 2
}

/// An earlier reply with its script replaced by a marker, so history stays short.
fn without_script(text: &str) -> String {
    let blocks = blocks(text);
    let Some(block) = blocks
        .iter()
        .find(|block| looks_like_a_script(&block.code))
        .or_else(|| (blocks.len() == 1).then(|| &blocks[0]))
    else {
        return text.to_owned();
    };
    format!("{}{OMITTED}{}", &text[..block.start], &text[block.end..])
        .trim()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pine::syntax::token::{Diagnostic, DiagnosticCategory, SourceRange};
    use crate::service::llm::Role;

    fn error(message: &str) -> Diagnostic {
        Diagnostic::error(
            "PINE1001",
            DiagnosticCategory::Semantic,
            message,
            SourceRange::ZERO,
        )
    }

    #[test]
    fn the_system_prompt_states_the_contract_and_the_unsupported_names() {
        let prompt = system_prompt(Mode::Edit);
        assert!(prompt.contains("COMPLETE updated script"));
        assert!(
            !prompt.contains("- functions:"),
            "no function is unimplemented"
        );
        assert!(prompt.contains("syminfo.sector"));
        // Both examples are bundled scripts that compile with no diagnostics (a repo rule).
        assert!(prompt.contains("indicator(\"RSI Zones\""));
        assert!(prompt.contains("strategy("));
    }

    #[test]
    fn the_last_message_carries_the_script_the_diagnostics_and_the_request() {
        let text = user_turn("plot(close)", "  make it red ", &[]);
        assert!(text.starts_with("Current script:\n```pine\nplot(close)\n```"));
        assert!(text.contains("Compiler diagnostics for it: none."));
        assert!(text.ends_with("Request: make it red"));

        let text = user_turn("plot(clse)", "fix", &[error("Unknown identifier clse")]);
        assert!(text.contains("PINE1001 · "));
        assert!(text.contains("  Unknown identifier clse"));
    }

    #[test]
    fn code_containing_backticks_cannot_close_the_fence_early() {
        let source = "// ```\nplot(close)";
        assert_eq!(fence_for(source), "````");
        let text = user_turn(source, "x", &[]);
        assert!(text.contains("````pine\n// ```\nplot(close)\n````"));
        assert_eq!(fence_for("plain"), "```");
    }

    #[test]
    fn a_long_diagnostic_list_is_capped() {
        let many: Vec<_> = (0..30).map(|i| error(&format!("problem {i}"))).collect();
        let text = user_turn("x", "fix", &many);
        assert!(text.contains("problem 19"));
        assert!(!text.contains("problem 20"));
        assert!(text.contains("… and 10 more."));
    }

    #[test]
    fn an_interrupted_turn_is_replayed_as_a_short_assistant_message() {
        let history = vec![
            Turn::User("first".into()),
            Turn::Interrupted { mode: Mode::Edit },
        ];
        let messages = build_messages(&history, "src", "again", &[]);
        assert_eq!(messages.len(), 3);
        assert_eq!(messages[1].role, Role::Assistant);
        assert_eq!(
            messages[1].content,
            crate::model::copilot::session::INTERRUPTED
        );
        assert_eq!(messages[2].role, Role::User);
    }

    fn exchange(n: usize) -> [Turn; 2] {
        [
            Turn::User(format!("u{n}")),
            Turn::Assistant {
                text: format!("a{n}"),
                mode: Mode::Ask,
            },
        ]
    }

    #[test]
    fn the_summary_leads_the_first_replayed_user_message() {
        let mut history: Vec<Turn> = (0..2).flat_map(exchange).collect();
        history.push(Turn::Summary("Gist.".to_owned()));
        history.extend(exchange(2));
        let messages = build_messages(&history, "src", "next", &[]);
        // Only what follows the marker is replayed, with the summary in front of its first message.
        assert_eq!(messages.len(), 3);
        assert_eq!(
            messages[0].content,
            "Summary of the earlier conversation (from degenview):\nGist.\n\nu2"
        );
        assert_eq!(messages[1], ChatMessage::assistant("a2"));
        assert!(!messages.iter().any(|m| m.content.contains("u0")));
        // The latest summary wins.
        history.push(Turn::Summary("Newer.".to_owned()));
        let messages = build_messages(&history, "src", "next", &[]);
        assert_eq!(messages.len(), 1);
        assert!(messages[0].content.contains("Newer."));
        assert!(!messages[0].content.contains("Gist."));
    }

    #[test]
    fn a_summary_with_no_turns_after_it_leads_the_new_request() {
        let mut history: Vec<Turn> = (0..2).flat_map(exchange).collect();
        history.push(Turn::Summary("Gist.".to_owned()));
        let messages = build_messages(&history, "src", "next", &[]);
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].role, Role::User);
        assert!(
            messages[0]
                .content
                .starts_with("Summary of the earlier conversation (from degenview):\nGist.\n\n")
        );
        assert!(messages[0].content.contains("Request: next"));
    }

    #[test]
    fn summary_source_drops_edit_scripts() {
        let history = vec![
            Turn::User("first".into()),
            Turn::Assistant {
                text: "Done.\n```pine\n//@version=6\nplot(close)\n```\n".into(),
                mode: Mode::Edit,
            },
            Turn::Interrupted { mode: Mode::Ask },
            Turn::Summary("Earlier.".into()),
            Turn::User("second".into()),
        ];
        let source = summary_source(&history);
        assert_eq!(source.len(), 4);
        assert!(!source[1].content.contains("plot(close)"));
        assert_eq!(source[2].role, Role::User);
        assert!(source[2].content.ends_with("\nEarlier."));
        assert_eq!(source[3], ChatMessage::user("second"));
    }

    #[test]
    fn history_drops_old_scripts_and_old_turns_and_starts_with_the_user() {
        let reply = "Done.\n```pine\n//@version=6\nplot(close)\n```\n";
        let history = vec![
            Turn::User("first".into()),
            Turn::Assistant {
                text: reply.into(),
                mode: Mode::Edit,
            },
            Turn::User("second".into()),
            Turn::Assistant {
                text: "Sure, a question needs no code.".into(),
                mode: Mode::Edit,
            },
        ];
        let messages = build_messages(&history, "src", "third", &[]);
        assert_eq!(messages.len(), 5);
        assert_eq!(messages[0], ChatMessage::user("first"));
        assert!(
            messages[1]
                .content
                .starts_with("Done.\n[The script that was proposed")
        );
        assert!(!messages[1].content.contains("plot(close)"));
        assert_eq!(messages[3].content, "Sure, a question needs no code.");
        assert_eq!(messages[4].role, Role::User);
        assert!(messages[4].content.contains("Request: third"));

        // Only the most recent turns go out, and the first one sent is always the user's.
        let long: Vec<Turn> = (0..10)
            .flat_map(|i| {
                [
                    Turn::User(format!("u{i}")),
                    Turn::Assistant {
                        text: format!("a{i}"),
                        mode: Mode::Edit,
                    },
                ]
            })
            .collect();
        let messages = build_messages(&long, "src", "now", &[]);
        assert_eq!(messages.len(), HISTORY_TURNS + 1);
        assert_eq!(messages[0].role, Role::User);
    }

    #[test]
    fn a_reply_splits_into_prose_and_script() {
        let reply = split_reply(
            "I made it red.\n\n```pine\n//@version=6\nplot(close, color=color.red)\n```\n\nEnjoy.",
        );
        assert_eq!(reply.prose, "I made it red.\n\n\nEnjoy.");
        assert_eq!(
            reply.script.as_deref(),
            Some("//@version=6\nplot(close, color=color.red)")
        );
        assert!(reply.complete);
    }

    #[test]
    fn a_reply_with_no_code_is_all_prose() {
        let reply = split_reply("The RSI is a momentum oscillator.");
        assert_eq!(reply.script, None);
        assert_eq!(reply.prose, "The RSI is a momentum oscillator.");
        assert!(reply.complete);
    }

    #[test]
    fn a_streaming_reply_reports_the_script_so_far_as_incomplete() {
        let reply = split_reply("Changing it.\n```pine\n//@version=6\nplo");
        assert_eq!(reply.script.as_deref(), Some("//@version=6\nplo"));
        assert!(!reply.complete);
        assert_eq!(reply.prose, "Changing it.");
    }

    #[test]
    fn the_script_block_wins_over_other_snippets() {
        let text = "Use `ta.rsi`:\n```\nta.rsi(close, 14)\n```\nFull script:\n```pine\n//@version=6\nindicator(\"x\")\n```\n";
        let reply = split_reply(text);
        assert_eq!(
            reply.script.as_deref(),
            Some("//@version=6\nindicator(\"x\")")
        );
        assert!(reply.prose.contains("ta.rsi(close, 14)"));
    }

    #[test]
    fn several_unmarked_snippets_are_not_guessed_at() {
        let text = "Either:\n```\na = 1\n```\nor:\n```\nb = 2\n```\n";
        assert_eq!(split_reply(text).script, None);
        // But one unmarked block is the script.
        let one = split_reply("Here:\n```\nplot(close)\n```\n");
        assert_eq!(one.script.as_deref(), Some("plot(close)"));
    }

    #[test]
    fn crlf_and_a_longer_fence_are_handled() {
        let reply = split_reply("ok\r\n````pine\r\n// ```\r\nplot(close)\r\n````\r\n");
        assert_eq!(reply.script.as_deref(), Some("// ```\r\nplot(close)"));
        assert!(reply.complete);
    }

    #[test]
    fn an_empty_block_is_no_script() {
        assert_eq!(split_reply("```pine\n```\n").script, None);
    }

    #[test]
    fn non_ascii_prose_around_a_block_survives() {
        let reply = split_reply("日本語 🙂\n```pine\n//@version=6\n```\nあとで");
        assert_eq!(reply.script.as_deref(), Some("//@version=6"));
        assert_eq!(reply.prose, "日本語 🙂\nあとで");
    }

    #[test]
    fn ask_mode_says_it_cannot_change_the_script_and_edit_mode_asks_for_the_whole_one() {
        let plan = system_prompt(Mode::Ask);
        assert!(plan.contains("ASK"));
        assert!(plan.contains("Never write the complete script"));
        assert!(!plan.contains("COMPLETE updated script"));
        let edit = system_prompt(Mode::Edit);
        assert!(edit.contains("COMPLETE updated script"));
        assert!(!edit.contains("ASK"));
        // Both carry the unsupported-name list and the examples.
        for prompt in [&plan, &edit] {
            assert!(prompt.contains("syminfo.sector"));
            assert!(prompt.contains("indicator(\"RSI Zones\""));
        }
    }

    #[test]
    fn the_default_mode_is_plan() {
        assert_eq!(Mode::default(), Mode::Ask);
        assert_eq!(Mode::Ask.title(), "Ask");
    }

    #[test]
    fn a_plans_snippets_stay_in_history_but_an_edits_script_does_not() {
        let snippet = "Use this:\n```pine\nlength = input.int(14)\n```\n1. Add it\n2. Use it";
        let history = vec![
            Turn::User("how".into()),
            Turn::Assistant {
                text: snippet.into(),
                mode: Mode::Ask,
            },
            Turn::User("do it".into()),
            Turn::Assistant {
                text: "Done.\n```pine\n//@version=6\nplot(close)\n```".into(),
                mode: Mode::Edit,
            },
        ];
        let messages = build_messages(&history, "src", "next", &[]);
        assert_eq!(messages[1].content, snippet);
        assert!(!messages[3].content.contains("plot(close)"));
        assert!(messages[3].content.contains("omitted"));
    }

    #[test]
    fn numbered_steps_outside_code_make_a_plan() {
        assert!(looks_like_plan(
            "Here is how:\n1. Add an input\n2. Use it\n"
        ));
        assert!(looks_like_plan("1) one\n2) two"));
        assert!(looks_like_plan("  1. indented\n  2. also"));
        // One step, a year, or steps inside a code block are not a plan.
        assert!(!looks_like_plan("1. only one"));
        assert!(!looks_like_plan("In 2024. Then 2025. It rose."));
        assert!(!looks_like_plan("```\n1. a\n2. b\n```"));
        assert!(!looks_like_plan("Just an answer."));
        assert!(!looks_like_plan(""));
        // Steps after a closed block count.
        assert!(looks_like_plan("```\nx\n```\n1. a\n2. b"));
    }

    #[test]
    fn the_implement_message_asks_for_exactly_the_plan() {
        assert!(IMPLEMENT_MESSAGE.contains("Implement the plan above"));
        assert!(IMPLEMENT_MESSAGE.contains("exactly"));
    }

    #[test]
    fn plan_is_saved_under_its_own_name_and_the_old_name_of_ask_still_reads_as_ask() {
        assert_eq!(serde_json::to_string(&Mode::Plan).unwrap(), "\"planning\"");
        for mode in [Mode::Ask, Mode::Plan, Mode::Edit] {
            let saved = serde_json::to_string(&mode).unwrap();
            assert_eq!(serde_json::from_str::<Mode>(&saved).unwrap(), mode);
        }
        assert_eq!(serde_json::from_str::<Mode>("\"plan\"").unwrap(), Mode::Ask);
    }

    #[test]
    fn the_plan_prompt_asks_for_a_submitted_plan_and_for_no_edits() {
        let prompt = agent_system_prompt(Mode::Plan);
        assert!(prompt.contains("PLAN mode"));
        assert!(prompt.contains("`submit_plan`"));
        assert!(prompt.contains("`profile`"));
        assert!(prompt.contains("cannot change the script"));
        // The fallback for a server without tools is the numbered-plan prompt of Ask.
        assert!(system_prompt(Mode::Plan).contains("numbered plan"));
        assert!(!prompt.contains("`edit_script`"));
    }

    #[test]
    fn a_plan_reply_is_kept_whole_in_history_like_an_ask_reply() {
        let history = vec![
            Turn::User("speed it up".to_owned()),
            Turn::Assistant {
                text: "1. a\n2. b".to_owned(),
                mode: Mode::Plan,
            },
        ];
        let messages = build_messages(&history, "x = 1", "go", &[]);
        assert_eq!(messages[1].content, "1. a\n2. b");
    }

    fn long_source() -> String {
        let mut source = String::from("//@version=6\nindicator(\"long\")\n");
        for n in 0..2_000 {
            source.push_str(&format!("f{n}(x) =>\n    x + {n}\n"));
        }
        source
    }

    #[test]
    fn a_script_up_to_the_limit_is_pasted_whole_and_a_longer_one_becomes_an_overview() {
        let short = "//@version=6\nindicator(\"x\")\nplot(close)\n";
        let turn = user_turn(short, "why?", &[]);
        assert!(turn.contains(short) && !turn.contains("Script overview"));

        let exact = format!("{short}{}", "a".repeat(INLINE_SOURCE_CHARS - short.len()));
        assert_eq!(exact.chars().count(), INLINE_SOURCE_CHARS);
        assert!(user_turn(&exact, "why?", &[]).contains("Current script:"));

        let long = long_source();
        let turn = user_turn(&long, "why?", &[]);
        assert!(turn.starts_with("Script overview:\n"), "{turn}");
        assert!(turn.contains("indicator \"long\" at line 2"));
        assert!(turn.contains("function f0(x)") && turn.contains("more"));
        assert!(turn.contains("use outline_script, find_in_script and read_script"));
        assert!(turn.contains("Compiler diagnostics for it: none."));
        assert!(turn.ends_with("Request: why?"));
        assert!(
            turn.len() < long.len() / 4,
            "the overview is not the script"
        );
    }

    #[test]
    fn the_cap_is_the_mcp_servers() {
        assert_eq!(MAX_SOURCE_CHARS, 1_000_000);
    }

    #[test]
    fn every_mode_tells_the_model_about_the_overview_and_the_new_tools() {
        for mode in [Mode::Ask, Mode::Plan, Mode::Edit] {
            let prompt = agent_system_prompt(mode);
            assert!(prompt.contains("overview"), "{mode:?}");
            assert!(prompt.contains("outline_script"), "{mode:?}");
            assert!(prompt.contains("find_in_script"), "{mode:?}");
        }
    }
}
