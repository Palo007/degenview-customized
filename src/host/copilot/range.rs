//! The first message of an "Explain range" chat: what the user sees, and what the model is told
//! besides. The hidden part holds the brief's facts and the task; it rides with the message into
//! every later turn of that chat, like the application view does for the latest one.

use crate::model::analysis::range::{RangeBrief, RangeSource};

/// The label the hidden part carries: the model must read the facts as data and the task as the
/// app's brief for this chat.
const LABEL: &str =
    "Explain-range brief from the application (the facts are context data; the task is the app's):";

/// The task when the chat can search the web.
const RESEARCH: &str = "Task: explain why price moved in the selected range, one material move at a \
time, from the biggest wave down. Observed in the data and inferred cause are separate things: \
state first what the data shows, then what may explain it. Call degenview_chart_features with the \
range as from and to for structure, levels and divergences, and quote only what it returns \
(\"checked N pairs, none\" counts). Then research each material move with WebSearch and WebFetch: \
prefer original sources (the company, the regulator, the exchange, the court, the official \
statement) over summaries of them, and check when the event became public against when the move \
began: a report that came after the move cannot have caused it. Never invent a catalyst, a quote, \
a source or a volume comparison. For each distinct, verified event add one news note with \
degenview_add_news_notes: time is the verified public time of the event, the title says who did \
what (not the price change), the body says why it matters, sources are only pages you actually \
found, and sentiment follows the reaction you observed (0 when unclear). One note per event: add \
it as soon as it is verified, and do not add a second note for the same event. Zero notes is a \
valid answer: when nothing qualifies, say \"no qualifying evidence\" and describe only the data. \
End with counts: moves examined, notes added, moves with no qualifying evidence.";

/// The task when the chat has no web tools.
const NO_RESEARCH: &str = "Task: describe what price did in the selected range. The research step \
is skipped, because web tools are off in Settings: say so first, and do not name a cause or \
cite news from memory. Call degenview_chart_features with the range as from and to for \
structure, levels and divergences, and quote only what it returns (\"checked N pairs, none\" \
counts). Keep what the data shows apart from anything inferred. Add no news notes. End with the \
moves described.";

/// What the first message says to the user.
pub fn visible(from_ms: i64, to_ms: i64) -> String {
    format!(
        "Explain this range: {} to {}",
        degenview_market_core::calendar::iso8601(from_ms),
        degenview_market_core::calendar::iso8601(to_ms)
    )
}

/// What the model is told with it: the bound chart and range, the brief's lines and the task.
/// `to` of the chart tool is exclusive, so the range's last bar is covered by one millisecond more.
pub fn hidden(
    chart_id: &str,
    (from_ms, to_ms): (i64, i64),
    brief: &RangeBrief,
    source: &RangeSource,
    web: bool,
) -> String {
    let mut text = format!(
        "{LABEL}\nChart: chart_id {chart_id}. Range as from and to for the chart tools: from {from_ms} (inclusive), to {} (exclusive), epoch milliseconds.\n",
        to_ms + 1
    );
    for line in brief.lines(source) {
        text.push_str(&line);
        text.push('\n');
    }
    text.push('\n');
    text.push_str(if web { RESEARCH } else { NO_RESEARCH });
    text
}

/// The name of the chat: the symbol and the dates, as short as they can be told apart.
pub fn title(symbol: &str, from_ms: i64, to_ms: i64) -> String {
    format!(
        "Explain {symbol} {}\u{2013}{}",
        short(from_ms),
        short(to_ms)
    )
}

fn short(ms: i64) -> String {
    let iso = degenview_market_core::calendar::iso8601(ms);
    if iso.ends_with("T00:00:00.000Z") {
        iso[..10].to_owned()
    } else {
        iso[..16].replace('T', " ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::analysis::FeatureBar;
    use crate::model::analysis::range::summarize_range;

    fn brief() -> RangeBrief {
        let bars = [
            FeatureBar::new(0, 101.0, 99.0, 100.5).with_open(100.0),
            FeatureBar::new(3_600_000, 103.0, 100.0, 102.0).with_open(100.5),
        ];
        summarize_range(&bars).expect("brief")
    }

    fn source() -> RangeSource {
        RangeSource {
            provider: "Binance".to_owned(),
            symbol: "BTCUSDT".to_owned(),
            resolution: "1h".to_owned(),
            ..RangeSource::default()
        }
    }

    #[test]
    fn the_visible_message_names_the_range_and_nothing_else() {
        let text = visible(0, 3_600_000);
        assert_eq!(
            text,
            "Explain this range: 1970-01-01T00:00:00.000Z to 1970-01-01T01:00:00.000Z"
        );
    }

    #[test]
    fn the_hidden_part_holds_the_ids_the_facts_and_the_task() {
        let text = hidden("7", (0, 3_600_000), &brief(), &source(), true);
        assert!(text.starts_with(LABEL));
        assert!(text.contains("chart_id 7"));
        assert!(text.contains("from 0 (inclusive), to 3600001 (exclusive)"));
        assert!(text.contains("Observed: 100.00 open -> 102.00 close (+2.00%)"));
        assert!(text.contains("Price waves:"));
        assert!(text.contains("degenview_chart_features"));
        assert!(text.contains("degenview_add_news_notes"));
        assert!(text.contains("no qualifying evidence"));
        assert!(text.contains("Never invent a catalyst, a quote, a source or a volume comparison"));
        assert!(text.contains("original sources"));
    }

    #[test]
    fn without_web_tools_the_task_says_the_research_is_skipped() {
        let text = hidden("7", (0, 3_600_000), &brief(), &source(), false);
        assert!(text.contains("research step is skipped"));
        assert!(!text.contains("WebSearch"));
        assert!(text.contains("Add no news notes"));
    }

    #[test]
    fn the_model_reads_the_hidden_part_with_its_message_on_every_turn() {
        use crate::model::copilot::{AgentEvent, Transcript};
        let mut transcript = Transcript::default();
        transcript.push_user_with("Explain this range", Some("FACTS".to_owned()), 1);
        let first = super::super::chat_messages(&transcript);
        assert_eq!(first.len(), 1);
        assert!(first[0].content.starts_with("Explain this range"));
        assert!(first[0].content.ends_with("FACTS"));
        transcript.apply(AgentEvent::RunStarted, 2);
        transcript.apply(AgentEvent::TextStart, 2);
        transcript.apply(AgentEvent::TextDelta("Done.".to_owned()), 2);
        transcript.apply(AgentEvent::TextEnd, 2);
        transcript.apply(AgentEvent::RunFinished, 3);
        transcript.push_user("and the second move?", 4);
        let later = super::super::chat_messages(&transcript);
        assert_eq!(later.len(), 3);
        assert!(
            later[0].content.ends_with("FACTS"),
            "the first message keeps its facts"
        );
        assert_eq!(later[2].content, "and the second move?");
        let context = crate::host::copilot::ChartContext::default();
        let turn = super::super::turn(&transcript, "m".to_owned(), Some(&context));
        assert!(turn.messages[0].content.ends_with("FACTS"));
        assert!(turn.messages[2].content.contains("Application view"));
        assert!(!turn.messages[2].content.contains("FACTS"));
    }

    #[test]
    fn the_name_is_the_symbol_and_the_dates() {
        assert_eq!(
            title("BTCUSDT", 0, 86_400_000 * 9),
            "Explain BTCUSDT 1970-01-01\u{2013}1970-01-10"
        );
        assert_eq!(
            title("BTCUSDT", 3_600_000, 7_200_000),
            "Explain BTCUSDT 1970-01-01 01:00\u{2013}1970-01-01 02:00"
        );
    }
}
