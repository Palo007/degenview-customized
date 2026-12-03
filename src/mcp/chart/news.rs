//! `degenview_add_news_notes`: the arguments a client sends for news notes on a chart, their
//! checking, and the plan that turns them into drawings. Pure, like `data`: tested without the app.

use crate::mcp::bridge::McpError;
use crate::mcp::chart::data::{bar_at, counted, iso};
use crate::mcp::chart::drawings::{MAX_DRAWINGS_PER_CHART, TimeArg, parse_time};
use crate::model::annotation::news_note::{
    MAX_BODY, MAX_SITE, MAX_SOURCE_TITLE, MAX_SOURCES, MAX_TITLE, MAX_URL, NewsNote, NewsSource,
    clean_url,
};
use crate::model::{Anchor, Drawing, Geometry};
use degenview_market_core::Kline;
use schemars::JsonSchema;
use serde::Deserialize;

/// News notes one call may add (one undo step).
pub const MAX_NEWS_NOTES_PER_CALL: usize = 12;

/// A page a note rests on.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NewsSourceArg {
    /// The page's headline.
    #[schemars(length(max = 160))]
    pub title: String,
    /// The page's address: `http` or `https` only, on a public site (no IP addresses).
    #[schemars(length(min = 1, max = 2048))]
    pub url: String,
    /// The site's name, such as `Reuters`. Default: its host.
    #[schemars(length(max = 80))]
    pub site: Option<String>,
}

/// One news note, as sent.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NewsNoteArg {
    /// The bar the event belongs to: a `time` copied from `degenview_get_candles`, or epoch
    /// milliseconds. It snaps to the bar it falls in; before or after the loaded candles it is
    /// moved to the first or last one.
    pub time: TimeArg,
    /// Where on the bar the note points, as a price above zero. Default: the bar's high for a note
    /// that is not bearish (sentiment 0 or more), its low for a bearish one.
    pub price: Option<f64>,
    /// What happened and how the market moved, up to 80 characters: `Oct 20: tariff pause, +3.1%`.
    #[schemars(length(min = 1, max = 80))]
    pub title: String,
    /// A few sentences that say why it matters, up to 600 characters.
    #[schemars(length(max = 600))]
    pub body: Option<String>,
    /// Up to 8 pages the note rests on. A note with none is allowed but says nothing a reader can check.
    #[schemars(length(max = 8))]
    #[serde(default)]
    pub sources: Vec<NewsSourceArg>,
    /// From -1 (bearish) to 1 (bullish); beyond that it is clamped. Default 0. Above 0.15 the pill
    /// is outlined green, below -0.15 red, else gray.
    pub sentiment: Option<f32>,
}

/// A checked news note, waiting for the candles to place it.
#[derive(Debug, Clone, PartialEq)]
pub struct NewNewsNote {
    pub time_ms: i64,
    pub price: Option<f64>,
    pub note: NewsNote,
}

fn invalid(message: impl Into<String>) -> McpError {
    McpError::InvalidArgument(message.into())
}

fn too_long(what: &str, text: &str, limit: usize) -> Result<(), McpError> {
    let count = text.chars().count();
    if count > limit {
        return Err(invalid(format!(
            "{what} is {count} characters; the limit is {limit}"
        )));
    }
    Ok(())
}

impl NewsNoteArg {
    pub fn check(&self) -> Result<NewNewsNote, McpError> {
        let time_ms = parse_time(&self.time)?;
        if let Some(price) = self.price
            && (!price.is_finite() || price <= 0.0)
        {
            return Err(invalid("price must be a number above zero"));
        }
        if self.title.trim().is_empty() {
            return Err(invalid("title is empty"));
        }
        too_long("title", &self.title, MAX_TITLE)?;
        let body = self.body.as_deref().unwrap_or_default();
        too_long("body", body, MAX_BODY)?;
        if self.sources.len() > MAX_SOURCES {
            return Err(invalid(format!(
                "{} sources; the limit is {MAX_SOURCES}",
                self.sources.len()
            )));
        }
        let sentiment = self.sentiment.unwrap_or(0.0);
        if sentiment.is_nan() {
            return Err(invalid("sentiment is not a number"));
        }
        let mut sources = Vec::new();
        for (index, source) in self.sources.iter().enumerate() {
            let at = index + 1;
            if source.url.len() > MAX_URL || clean_url(&source.url).is_none() {
                return Err(invalid(format!(
                    "source {at}: the url must be an http or https address on a public site"
                )));
            }
            too_long(
                &format!("source {at} title"),
                &source.title,
                MAX_SOURCE_TITLE,
            )?;
            too_long(
                &format!("source {at} site"),
                source.site.as_deref().unwrap_or_default(),
                MAX_SITE,
            )?;
            sources.push(
                NewsSource::new(
                    &source.title,
                    &source.url,
                    source.site.as_deref().unwrap_or(""),
                )
                .ok_or_else(|| invalid(format!("source {at}: the url is not usable")))?,
            );
        }
        let note = NewsNote::new(&self.title, body, sources, sentiment)
            .ok_or_else(|| invalid("the note is not valid"))?;
        Ok(NewNewsNote {
            time_ms,
            price: self.price,
            note,
        })
    }
}

/// The drawings for `specs`, with ids from `first_id`. All or none: a note that cannot be placed,
/// that is already on the chart (the same first source, or the same title with none), or that
/// would take the chart past its limit refuses the call.
pub fn plan_add_news(
    existing: &[Drawing],
    candles: &[Kline],
    first_id: u64,
    specs: &[NewNewsNote],
) -> Result<Vec<Drawing>, McpError> {
    if first_id.checked_add(specs.len() as u64).is_none() {
        return Err(McpError::ResourceLimit(
            "This chart has run out of drawing ids; no more drawings can be added".into(),
        ));
    }
    if counted(existing) + specs.len() > MAX_DRAWINGS_PER_CHART {
        return Err(McpError::ResourceLimit(format!(
            "A chart holds at most {MAX_DRAWINGS_PER_CHART} drawings; this one has {}",
            counted(existing)
        )));
    }
    let (Some(first), Some(last)) = (candles.first(), candles.last()) else {
        return Err(invalid(
            "the chart has no candles loaded to place a news note on",
        ));
    };
    let mut seen: Vec<(String, u64)> = existing
        .iter()
        .filter_map(|drawing| match drawing.geometry() {
            Some(Geometry::News { note, .. }) => Some((note.dedupe_key(), drawing.id())),
            _ => None,
        })
        .collect();
    specs
        .iter()
        .enumerate()
        .map(|(index, spec)| {
            let label = |message: String| invalid(format!("News note {}: {message}", index + 1));
            let key = spec.note.dedupe_key();
            if let Some((_, id)) = seen.iter().find(|(known, _)| *known == key) {
                return Err(label(format!(
                    "already on the chart (drawing {id}, or an earlier note of this call)"
                )));
            }
            let id = first_id + index as u64;
            seen.push((key, id));
            // Inside the candles the note snaps to its bar; outside, to the nearest end.
            let time = spec.time_ms.clamp(first.open_time, last.open_time);
            let bar = bar_at(candles, time).unwrap_or(last);
            let price = spec.price.unwrap_or(if spec.note.rests_on_high() {
                bar.high
            } else {
                bar.low
            });
            if !price.is_finite() || price <= 0.0 {
                return Err(label("the bar has no usable price; give a price".into()));
            }
            Drawing::news(
                id,
                Anchor {
                    time_ms: bar.open_time,
                    price,
                },
                spec.note.clone(),
            )
            .map(|mut note| {
                note.set_ai(true);
                note
            })
            .ok_or_else(|| label(format!("is not valid at {}", iso(bar.open_time))))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: i64 = 1_700_000_000_000;
    const DAY: i64 = 86_400_000;

    fn bars(count: i64) -> Vec<Kline> {
        (0..count)
            .map(|index| Kline {
                open_time: T0 + index * DAY,
                close_time: T0 + (index + 1) * DAY - 1,
                open: 100.0 + index as f64,
                high: 105.0 + index as f64,
                low: 95.0 + index as f64,
                close: 101.0 + index as f64,
                volume: 1.0,
            })
            .collect()
    }

    fn arg(title: &str) -> NewsNoteArg {
        NewsNoteArg {
            time: TimeArg::Millis(T0 + 2 * DAY + 5),
            price: None,
            title: title.into(),
            body: Some("Why it matters.".into()),
            sources: vec![NewsSourceArg {
                title: "Story".into(),
                url: "https://www.reuters.com/markets/story".into(),
                site: Some("Reuters".into()),
            }],
            sentiment: Some(0.6),
        }
    }

    #[test]
    fn a_good_note_is_checked_and_placed_on_its_bars_high() {
        let spec = arg("Oct 20: tariff pause, +3.1%").check().unwrap();
        let planned = plan_add_news(&[], &bars(10), 4, &[spec]).unwrap();
        let Some(Geometry::News { anchor, note }) = planned[0].geometry() else {
            panic!("a news note: {:?}", planned[0]);
        };
        assert_eq!(planned[0].id(), 4);
        assert_eq!(anchor.time_ms, T0 + 2 * DAY);
        assert_eq!(anchor.price, 107.0);
        assert_eq!(note.sources[0].site, "Reuters");
        assert_eq!(planned[0].tool(), Some(crate::model::Tool::NewsNote));
    }

    #[test]
    fn a_bearish_note_rests_on_the_low_and_a_given_price_wins() {
        let mut bearish = arg("Dip");
        bearish.sentiment = Some(-0.5);
        let mut priced = arg("Priced");
        priced.sentiment = Some(-0.5);
        priced.price = Some(99.5);
        priced.sources[0].url = "https://example.com/other".into();
        let specs = [bearish.check().unwrap(), priced.check().unwrap()];
        let planned = plan_add_news(&[], &bars(10), 1, &specs).unwrap();
        assert_eq!(planned[0].anchors()[0].price, 97.0);
        assert_eq!(planned[1].anchors()[0].price, 99.5);
    }

    #[test]
    fn a_time_outside_the_candles_is_moved_to_the_nearest_bar() {
        let mut early = arg("Early");
        early.time = TimeArg::Millis(T0 - 30 * DAY);
        let mut late = arg("Late");
        late.time = TimeArg::Millis(T0 + 90 * DAY);
        late.sources[0].url = "https://example.com/late".into();
        let specs = [early.check().unwrap(), late.check().unwrap()];
        let planned = plan_add_news(&[], &bars(10), 1, &specs).unwrap();
        assert_eq!(planned[0].anchors()[0].time_ms, T0);
        assert_eq!(planned[1].anchors()[0].time_ms, T0 + 9 * DAY);
        assert!(plan_add_news(&[], &[], 1, &specs).is_err());
    }

    #[test]
    fn bad_urls_are_refused_and_say_which_source() {
        for url in [
            "javascript:alert(1)",
            "file:///etc/passwd",
            "http://localhost/x",
            "https://192.168.0.1/",
            "ftp://example.com/a",
            "example.com/a",
            "",
        ] {
            let mut bad = arg("T");
            bad.sources.push(NewsSourceArg {
                title: "x".into(),
                url: url.into(),
                site: None,
            });
            let error = bad.check().unwrap_err().message();
            assert!(error.contains("source 2"), "{url}: {error}");
        }
    }

    #[test]
    fn too_long_words_and_too_many_sources_are_refused() {
        assert!(arg(&"t".repeat(81)).check().is_err());
        assert!(arg(&"t".repeat(80)).check().is_ok());
        let mut long = arg("T");
        long.body = Some("b".repeat(601));
        assert!(long.check().is_err());
        let mut many = arg("T");
        many.sources = (0..9)
            .map(|n| NewsSourceArg {
                title: "s".into(),
                url: format!("https://site{n}.example.com/"),
                site: None,
            })
            .collect();
        assert!(many.check().is_err());
        assert!(arg("   ").check().is_err());
        let mut price = arg("T");
        price.price = Some(-1.0);
        assert!(price.check().is_err());
    }

    #[test]
    fn the_sentiment_is_clamped_and_nan_refused() {
        let mut loud = arg("T");
        loud.sentiment = Some(9.0);
        assert_eq!(loud.check().unwrap().note.sentiment, 1.0);
        loud.sentiment = Some(-9.0);
        assert_eq!(loud.check().unwrap().note.sentiment, -1.0);
        loud.sentiment = Some(f32::NAN);
        assert!(loud.check().is_err());
        loud.sentiment = None;
        assert_eq!(loud.check().unwrap().note.sentiment, 0.0);
    }

    #[test]
    fn the_same_event_is_not_drawn_twice() {
        let first = plan_add_news(&[], &bars(10), 1, &[arg("A").check().unwrap()]).unwrap();
        let again = plan_add_news(&first, &bars(10), 2, &[arg("Other title").check().unwrap()]);
        assert!(
            again
                .unwrap_err()
                .message()
                .contains("already on the chart")
        );
        let twice = [arg("A").check().unwrap(), arg("B").check().unwrap()];
        assert!(plan_add_news(&[], &bars(10), 1, &twice).is_err());
    }

    #[test]
    fn a_chart_at_its_limit_takes_no_more() {
        let held: Vec<Drawing> = (0..MAX_DRAWINGS_PER_CHART as u64)
            .map(|id| {
                Drawing::news(
                    id + 1,
                    Anchor {
                        time_ms: T0,
                        price: 1.0,
                    },
                    NewsNote::new(&format!("n{id}"), "", vec![], 0.0).unwrap(),
                )
                .unwrap()
            })
            .collect();
        let error = plan_add_news(&held, &bars(3), 600, &[arg("A").check().unwrap()]);
        assert!(matches!(error, Err(McpError::ResourceLimit(_))));
    }
}
