//! A short map of a long script: where its functions, types, inputs and order calls are. The
//! assistant gets this instead of the script itself once the script is too long to paste into every
//! request, and asks for the parts it needs with `find_in_script` and `read_script`.
//!
//! Built from the symbol table and the lexer's tokens, the same sources the editor uses, so it works
//! on a script that does not compile. Pure text in, text out.

use crate::pine::syntax::lexer::Lexer;
use crate::pine::syntax::token::{Token, TokenKind, ValueType};
use crate::pine_studio::editor::symbols::{self, Kind};
use std::collections::BTreeMap;

/// Functions, methods, types and enums listed before the rest is counted.
const MAX_DEFINITIONS: usize = 80;
const MAX_INPUTS: usize = 40;
/// Line numbers shown for one kind of call.
const MAX_CALL_LINES: usize = 8;
/// A listed line is cut here, so one long signature cannot fill the outline.
const MAX_ENTRY_CHARS: usize = 80;
/// The most characters an outline holds, whatever the script: its listed lines, its call summaries and
/// its header.
#[cfg(test)]
const MAX_OUTLINE_CHARS: usize = 10_000;
const DECLARATIONS: [&str; 3] = ["indicator", "strategy", "library"];
/// Calls counted by name: what a script draws and what it alerts on.
const OUTPUT_CALLS: [&str; 9] = [
    "plot",
    "plotshape",
    "plotchar",
    "plotarrow",
    "plotcandle",
    "plotbar",
    "bgcolor",
    "barcolor",
    "alertcondition",
];

/// The outline of `source`: its declaration, size, order and plot calls, definitions with their
/// line ranges, and inputs. Lines are counted from 1, as `read_script` prints them.
pub fn outline(source: &str) -> String {
    let lines: Vec<&str> = source.lines().collect();
    let tokens = Lexer::new(source).lex().tokens;
    let mut out = String::new();
    out.push_str(&format!(
        "{} lines, {} characters.\n",
        lines.len(),
        source.chars().count()
    ));
    if let Some(declaration) = declaration(&tokens) {
        out.push_str(&format!("Declaration: {declaration}\n"));
    }
    push_calls(&mut out, &tokens);
    push_definitions(&mut out, source, &lines);
    push_inputs(&mut out, &tokens);
    out
}

/// `indicator("Name")` and the line it is on.
fn declaration(tokens: &[Token]) -> Option<String> {
    tokens.windows(2).find_map(|pair| {
        let TokenKind::Identifier(name) = &pair[0].kind else {
            return None;
        };
        let top_level = pair[0].range.start.column == 1;
        (top_level && DECLARATIONS.contains(&name.as_str()) && pair[1].kind == TokenKind::LeftParen)
            .then(|| {
                let title = tokens
                    .iter()
                    .skip_while(|t| t.range.start.offset <= pair[1].range.start.offset)
                    .find_map(|t| match &t.kind {
                        TokenKind::String(text) => Some(format!(" \"{text}\"")),
                        _ => None,
                    })
                    .unwrap_or_default();
                format!("{name}{title} at line {}", pair[0].range.start.line)
            })
    })
}

/// The identifier chain that starts at `index` and is called, such as `strategy.entry` or `plot`.
/// A name after a dot belongs to something else and is skipped.
fn called_name(tokens: &[Token], index: usize) -> Option<(String, usize)> {
    if index > 0 && tokens[index - 1].kind == TokenKind::Dot {
        return None;
    }
    let TokenKind::Identifier(first) = &tokens[index].kind else {
        return None;
    };
    let mut name = first.clone();
    let mut at = index + 1;
    if let (Some(dot), Some(next)) = (tokens.get(at), tokens.get(at + 1))
        && dot.kind == TokenKind::Dot
        && let Some(member) = member_name(&next.kind)
    {
        name = format!("{name}.{member}");
        at += 2;
    }
    (tokens.get(at)?.kind == TokenKind::LeftParen).then_some((name, tokens[index].range.start.line))
}

/// The name after a dot. `input.int` and `input.float` name a type, which the lexer makes a keyword.
fn member_name(kind: &TokenKind) -> Option<String> {
    Some(match kind {
        TokenKind::Identifier(name) => name.clone(),
        TokenKind::TypeKeyword(ValueType::Int) => "int".to_owned(),
        TokenKind::TypeKeyword(ValueType::Float) => "float".to_owned(),
        TokenKind::TypeKeyword(ValueType::Bool) => "bool".to_owned(),
        TokenKind::TypeKeyword(ValueType::String) => "string".to_owned(),
        TokenKind::TypeKeyword(ValueType::Color) => "color".to_owned(),
        TokenKind::TypeKeyword(ValueType::Time) => "time".to_owned(),
        _ => return None,
    })
}

fn push_calls(out: &mut String, tokens: &[Token]) {
    let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for index in 0..tokens.len() {
        if let Some((name, line)) = called_name(tokens, index)
            && (name.starts_with("strategy.") || OUTPUT_CALLS.contains(&name.as_str()))
            && !matches!(name.as_str(), "strategy.convert_to_account")
        {
            groups.entry(name).or_default().push(line);
        }
    }
    for (name, lines) in groups {
        let shown: Vec<String> = lines
            .iter()
            .take(MAX_CALL_LINES)
            .map(usize::to_string)
            .collect();
        let more = lines.len().saturating_sub(MAX_CALL_LINES);
        out.push_str(&format!(
            "{name}: {} call{}, line{} {}{}\n",
            lines.len(),
            if lines.len() == 1 { "" } else { "s" },
            if shown.len() == 1 { "" } else { "s" },
            shown.join(", "),
            if more > 0 {
                format!(" and {more} more")
            } else {
                String::new()
            }
        ));
    }
}

fn push_definitions(out: &mut String, source: &str, lines: &[&str]) {
    let table = symbols::analyze(source);
    let line_starts = line_starts(source);
    let mut entries = Vec::new();
    for symbol in table.top_level() {
        let label = match symbol.kind {
            Kind::Function => "function",
            Kind::Method => "method",
            Kind::Type => "type",
            Kind::Enum => "enum",
            _ => continue,
        };
        let first = line_of(&line_starts, symbol.declaration.start);
        let last = block_end(lines, first);
        let params: Vec<&str> = symbol.params.iter().map(|p| p.text.as_str()).collect();
        let name = if matches!(symbol.kind, Kind::Function | Kind::Method) {
            format!("{}({})", symbol.name, params.join(", "))
        } else {
            symbol.name.clone()
        };
        entries.push(entry(
            &format!("{first}-{last}"),
            &format!("{label} {name}"),
        ));
    }
    push_section(out, "Definitions (lines, name)", entries, MAX_DEFINITIONS);
}

fn push_inputs(out: &mut String, tokens: &[Token]) {
    let mut entries = Vec::new();
    for index in 0..tokens.len() {
        let Some((call, line)) = called_name(tokens, index) else {
            continue;
        };
        if !call.starts_with("input.") {
            continue;
        }
        // `len = input.int(14, "Length")`: the variable before the `=` and the first text in the call.
        let variable = index
            .checked_sub(2)
            .filter(|_| tokens[index - 1].kind == TokenKind::Assign)
            .and_then(|at| match &tokens[at].kind {
                TokenKind::Identifier(name) => Some(format!("{name} = ")),
                _ => None,
            })
            .unwrap_or_default();
        let title = tokens[index..]
            .iter()
            .take_while(|t| t.kind != TokenKind::Newline)
            .find_map(|t| match &t.kind {
                TokenKind::String(text) => Some(format!(" \"{text}\"")),
                _ => None,
            })
            .unwrap_or_default();
        entries.push(entry(
            &line.to_string(),
            &format!("{variable}{call}{title}"),
        ));
    }
    push_section(out, "Inputs (line, declaration)", entries, MAX_INPUTS);
}

fn push_section(out: &mut String, title: &str, entries: Vec<String>, max: usize) {
    if entries.is_empty() {
        return;
    }
    out.push_str(&format!("{title}:\n"));
    let more = entries.len().saturating_sub(max);
    for line in entries.into_iter().take(max) {
        out.push_str(&line);
        out.push('\n');
    }
    if more > 0 {
        out.push_str(&format!("\u{2026} {more} more\n"));
    }
}

fn entry(place: &str, text: &str) -> String {
    let mut line = format!("{place}  {text}");
    if line.chars().count() > MAX_ENTRY_CHARS {
        line = line.chars().take(MAX_ENTRY_CHARS - 1).collect();
        line.push('\u{2026}');
    }
    line
}

/// The character index where each line starts.
fn line_starts(source: &str) -> Vec<usize> {
    let mut starts = vec![0];
    for (index, character) in source.chars().enumerate() {
        if character == '\n' {
            starts.push(index + 1);
        }
    }
    starts
}

/// The line, counted from 1, that holds the character at `index`.
fn line_of(starts: &[usize], index: usize) -> usize {
    starts.partition_point(|&start| start <= index)
}

/// The last line of the block that starts on `first`: everything up to the next line that starts in
/// column 1, less the blank and comment lines before it.
fn block_end(lines: &[&str], first: usize) -> usize {
    let starts_code = |line: &&str| {
        line.chars().next().is_some_and(|c| !c.is_whitespace()) && !line.starts_with("//")
    };
    let next = lines
        .iter()
        .skip(first)
        .position(starts_code)
        .map_or(lines.len(), |offset| first + offset);
    let mut last = next.max(first);
    while last > first && {
        let line = lines[last - 1].trim();
        line.is_empty() || line.starts_with("//")
    } {
        last -= 1;
    }
    last
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCRIPT: &str = "//@version=6\nstrategy(\"Trend\", overlay = true)\n\
len = input.int(14, \"Length\")\nmult = input.float(2.0, title = \"Mult\")\n\
type Zone\n    float top\n    float bottom\n\n\
f(float src, int n) =>\n    ta.sma(src, n)\n\n// helper\n\
method grow(Zone this, float by) =>\n    this.top += by\n\nplot(f(close, len))\n\
if ta.crossover(close, f(close, len))\n    strategy.entry(\"L\", strategy.long)\n\
if ta.crossunder(close, f(close, len))\n    strategy.close(\"L\")\n";

    #[test]
    fn the_outline_lists_the_declaration_definitions_inputs_and_calls() {
        let text = outline(SCRIPT);
        assert!(text.starts_with("20 lines, "), "{text}");
        assert!(
            text.contains("Declaration: strategy \"Trend\" at line 2"),
            "{text}"
        );
        assert!(text.contains("5-7  type Zone"), "{text}");
        assert!(
            text.contains("9-10  function f(float src, int n)"),
            "{text}"
        );
        assert!(
            text.contains("13-14  method grow(Zone this, float by)"),
            "{text}"
        );
        assert!(text.contains("3  len = input.int \"Length\""), "{text}");
        assert!(text.contains("4  mult = input.float \"Mult\""), "{text}");
        assert!(text.contains("plot: 1 call, line 16"), "{text}");
        assert!(text.contains("strategy.entry: 1 call, line 18"), "{text}");
        assert!(text.contains("strategy.close: 1 call, line 20"), "{text}");
        assert!(!text.contains("strategy.long"), "{text}");
    }

    #[test]
    fn a_script_with_nothing_to_list_still_gets_its_size() {
        assert_eq!(outline("x = 1\n"), "1 lines, 6 characters.\n");
    }

    #[test]
    fn many_calls_and_definitions_are_cut_with_a_count() {
        let mut source = String::from("//@version=6\nindicator(\"x\")\n");
        for n in 0..130 {
            source.push_str(&format!("f{n}(x) =>\n    x\n"));
        }
        for _ in 0..12 {
            source.push_str("plot(close)\n");
        }
        let text = outline(&source);
        assert!(text.contains("plot: 12 calls, lines"), "{text}");
        assert!(text.contains("and 4 more"), "{text}");
        assert!(text.contains("\u{2026} 50 more"), "{text}");
    }

    #[test]
    fn a_long_script_outline_fits_in_one_tool_answer() {
        let mut source = String::from("//@version=6\nstrategy(\"x\")\n");
        for n in 0..400 {
            source.push_str(&format!(
                "calculate_something_long_{n}(float source_value, int length_value, bool flag_value) =>\n    source_value\n"
            ));
            source.push_str(&format!("v{n} = input.int({n}, \"Input number {n}\")\n"));
        }
        assert!(outline(&source).chars().count() <= MAX_OUTLINE_CHARS);
    }
}
