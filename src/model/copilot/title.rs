//! The title of a saved conversation: what the model is asked, and how its answer is cleaned up
//! into something that fits a menu row. Pure.

/// The longest name a person can give a conversation.
pub const MAX_TITLE_CHARS: usize = 80;

/// `text` as a title a person chose: whitespace collapsed to single spaces, cut to
/// [MAX_TITLE_CHARS] characters. May be empty.
pub fn clean_title(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_TITLE_CHARS)
        .collect()
}

/// The longest title kept, with the three dots a cut one ends in.
const MAX_CHARS: usize = 50;
/// How much of the first exchange the title request quotes.
const QUOTE_CHARS: usize = 1_500;

/// Words a title keeps in lower case unless they start or end it.
const MINOR: &[&str] = &[
    "a", "an", "and", "as", "at", "but", "by", "for", "from", "in", "nor", "of", "on", "or", "per",
    "the", "to", "via", "vs", "with",
];

/// Labels a model puts in front of a title it was asked for.
const LABELS: &[&str] = &[
    "title",
    "conversation",
    "conversation title",
    "chat title",
    "session title",
    "subject",
];

pub const TITLE_SYSTEM: &str = "You write titles for chat conversations. Reply with the title \
only: at most six words, no quotes, no trailing punctuation, no label, in the language of the \
conversation.";

/// What to ask for the title of a conversation that opened with `user` and was answered with
/// `reply`.
pub fn title_request(user: &str, reply: &str) -> String {
    let cut = |text: &str| text.trim().chars().take(QUOTE_CHARS).collect::<String>();
    format!(
        "Write a title for this conversation.\n\n<user>\n{}\n</user>\n\n<assistant>\n{}\n</assistant>",
        cut(user),
        cut(reply)
    )
}

/// The title a model's answer stands for, or none when nothing usable is left.
pub fn normalize_title(raw: &str) -> Option<String> {
    let text = without_thinking(raw);
    let mut title = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?
        .to_owned();
    loop {
        let before = title.clone();
        title = title
            .trim()
            .trim_start_matches(['#', '*'])
            .trim_end_matches('*')
            .trim_matches(|c| {
                matches!(
                    c,
                    '"' | '\'' | '`' | '\u{201c}' | '\u{201d}' | '\u{2018}' | '\u{2019}'
                )
            })
            .trim()
            .to_owned();
        title = strip_label(&title);
        if title == before {
            break;
        }
    }
    if title.is_empty() {
        return None;
    }
    Some(cap(&title_case(&title)))
}

/// `text` without its <think> blocks; one never closed takes the rest with it.
fn without_thinking(text: &str) -> String {
    let mut rest = text;
    let mut out = String::new();
    while let Some(start) = rest.find("<think>") {
        out.push_str(&rest[..start]);
        match rest[start..].find("</think>") {
            Some(end) => rest = &rest[start + end + "</think>".len()..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

fn strip_label(title: &str) -> String {
    if let Some((label, rest)) = title.split_once(':')
        && label.chars().count() <= 20
    {
        let label = label
            .trim()
            .trim_matches(['*', '#'])
            .trim()
            .to_ascii_lowercase();
        if LABELS.contains(&label.as_str()) {
            return rest.trim().to_owned();
        }
    }
    title.to_owned()
}

fn title_case(title: &str) -> String {
    let words: Vec<&str> = title.split_whitespace().collect();
    let last = words.len().saturating_sub(1);
    words
        .iter()
        .enumerate()
        .map(|(index, word)| {
            let untouched =
                word.contains(['.', '/', '\\']) || word.chars().skip(1).any(char::is_uppercase);
            if untouched {
                return (*word).to_owned();
            }
            if index != 0 && index != last && MINOR.contains(&word.to_lowercase().as_str()) {
                return word.to_lowercase();
            }
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn cap(title: &str) -> String {
    if title.chars().count() <= MAX_CHARS {
        return title.to_owned();
    }
    let kept: String = title.chars().take(MAX_CHARS - 3).collect();
    format!("{}...", kept.trim_end())
}
