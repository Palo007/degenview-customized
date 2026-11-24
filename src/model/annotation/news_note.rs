//! The News note drawing: one event on the chart, written by the co-pilot (or any MCP client) with
//! the sources it rests on. It is a small pill near the bar it is about, joined to that bar by a
//! thin leader; clicking the pill opens a card with the text and the links.
//!
//! This is saved data, and it syncs with the chart's drawings. A build that does not know the kind
//! keeps the stored drawing untouched as `Drawing::Unreadable` (see `DRAWING_FORMAT`), so an old
//! build or another device never loses or strips a note.

use crate::model::drawings::Anchor;
use serde::{Deserialize, Serialize};

/// Longest title, in characters.
pub const MAX_TITLE: usize = 80;
/// Longest body, in characters.
pub const MAX_BODY: usize = 600;
/// Most sources one note lists.
pub const MAX_SOURCES: usize = 8;
/// Longest source title, in characters.
pub const MAX_SOURCE_TITLE: usize = 160;
/// Longest site name, in characters.
pub const MAX_SITE: usize = 80;
/// Longest source address, in bytes.
pub const MAX_URL: usize = 2_048;
/// A sentiment this far from zero (or more) is shown green or red; nearer is neutral gray.
pub const TONE_THRESHOLD: f32 = 0.15;

/// How a note leans, from its sentiment.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tone {
    Positive,
    Negative,
    Neutral,
}

/// One page a note rests on.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct NewsSource {
    pub title: String,
    /// An `http` or `https` address; nothing else is ever stored or opened.
    pub url: String,
    /// The site's name as the reader knows it ("Reuters"); the host when none was given.
    #[serde(default)]
    pub site: String,
}

impl NewsSource {
    /// A source from what a client gave: the address checked (see [`clean_url`]), the words cut.
    /// `None` for an address that is not a plain web address.
    pub fn new(title: &str, url: &str, site: &str) -> Option<Self> {
        let url = clean_url(url)?;
        let host = host_of(&url)?;
        let site = cut(site.trim(), MAX_SITE);
        let title = cut(title.trim(), MAX_SOURCE_TITLE);
        Some(Self {
            title: if title.is_empty() {
                host.clone()
            } else {
                title
            },
            url,
            site: if site.is_empty() { host } else { site },
        })
    }

    /// The host the favicon is fetched from.
    pub fn host(&self) -> Option<String> {
        host_of(&self.url)
    }
}

/// What a news note says.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct NewsNote {
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub sources: Vec<NewsSource>,
    /// From -1 (bearish) to 1 (bullish).
    #[serde(default)]
    pub sentiment: f32,
    /// Where the user dragged the pill's top-left corner to, pinned to data (time and price)
    /// like OpenChart's label anchor, so it follows the chart and survives a timeframe switch.
    /// `None` is automatic placement near the bar (and stacking). An older build ignores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<Anchor>,
}

impl NewsNote {
    /// A note with its words cut to the limits, the sentiment clamped (a NaN is neutral) and no
    /// more than [`MAX_SOURCES`] sources. `None` when there is no title left.
    pub fn new(title: &str, body: &str, sources: Vec<NewsSource>, sentiment: f32) -> Option<Self> {
        let note = Self {
            title: cut(title.trim(), MAX_TITLE),
            body: cut(body.trim(), MAX_BODY),
            sources: sources.into_iter().take(MAX_SOURCES).collect(),
            sentiment: clamp_sentiment(sentiment),
            label: None,
        };
        note.is_valid().then_some(note)
    }

    /// Whether the note is one that can be shown: a title, and every limit kept.
    pub fn is_valid(&self) -> bool {
        !self.title.trim().is_empty()
            && self.title.chars().count() <= MAX_TITLE
            && self.body.chars().count() <= MAX_BODY
            && self.sources.len() <= MAX_SOURCES
            && self.sentiment.is_finite()
            && (-1.0..=1.0).contains(&self.sentiment)
            && self.label.is_none_or(|label| label.is_finite())
            && self
                .sources
                .iter()
                .all(|source| clean_url(&source.url).as_deref() == Some(source.url.as_str()))
    }

    /// The same note brought back inside the limits, as a stored or synced one may have broken
    /// them: words cut, sentiment clamped, a source with a bad address dropped.
    pub fn sanitized(mut self) -> Self {
        self.title = cut(self.title.trim(), MAX_TITLE);
        self.body = cut(self.body.trim(), MAX_BODY);
        self.sentiment = clamp_sentiment(self.sentiment);
        self.label = self.label.filter(Anchor::is_finite);
        self.sources = self
            .sources
            .iter()
            .filter_map(|source| NewsSource::new(&source.title, &source.url, &source.site))
            .take(MAX_SOURCES)
            .collect();
        self
    }

    pub fn tone(&self) -> Tone {
        if self.sentiment > TONE_THRESHOLD {
            Tone::Positive
        } else if self.sentiment < -TONE_THRESHOLD {
            Tone::Negative
        } else {
            Tone::Neutral
        }
    }

    /// Where the note sits on its bar when no price was given: the bar's high for a note that is
    /// not bearish, its low for one that is.
    pub fn rests_on_high(&self) -> bool {
        self.sentiment >= 0.0
    }

    /// A key that says two notes are the same event: the first source's address, else the title.
    /// Used to keep a client that asks twice from drawing the note twice.
    pub fn dedupe_key(&self) -> String {
        match self.sources.first() {
            Some(source) => source.url.to_ascii_lowercase(),
            None => self.title.to_lowercase(),
        }
    }

    /// The distinct hosts of the sources, in order: what the badges show.
    pub fn hosts(&self) -> Vec<String> {
        let mut hosts: Vec<String> = Vec::new();
        for host in self.sources.iter().filter_map(NewsSource::host) {
            if !hosts.contains(&host) {
                hosts.push(host);
            }
        }
        hosts
    }

    /// "3 sources · 2026-04-30" (the date of the bar the note is on).
    pub fn byline(&self, time_ms: i64) -> String {
        let count = self.sources.len();
        let date = date_label(time_ms);
        match count {
            0 => date,
            1 => format!("1 source · {date}"),
            n => format!("{n} sources · {date}"),
        }
    }

    /// What lists say of the note.
    pub fn summary(&self) -> String {
        self.title.clone()
    }
}

fn clamp_sentiment(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

/// `text` cut to `limit` characters, with no control characters.
pub fn cut(text: &str, limit: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control() || matches!(c, '\n'))
        .take(limit)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// A web address a note may carry: `http` or `https`, a host, no user name or password, no
/// spaces or control characters, at most [`MAX_URL`] bytes, and a host that is a name (never an
/// IP address, `localhost` or a single label), so a note can never point the app at the machine
/// or the network it runs on. Returns the address trimmed. `None` for anything else.
pub fn clean_url(input: &str) -> Option<String> {
    let url = input.trim();
    if url.is_empty() || url.len() > MAX_URL {
        return None;
    }
    if url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    let lower = url.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.contains('@') {
        return None;
    }
    host_name(authority)?;
    Some(url.to_owned())
}

/// The lower-case host of an address [`clean_url`] accepts.
pub fn host_of(url: &str) -> Option<String> {
    let lower = url.trim().to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))?;
    host_name(rest.split(['/', '?', '#']).next()?)
}

/// The host name in `authority` (`name` or `name:port`), when it is a public-looking name.
fn host_name(authority: &str) -> Option<String> {
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    if let Some(port) = port
        && (port.is_empty() || port.len() > 5 || !port.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let host = host.trim_end_matches('.');
    let labels: Vec<&str> = host.split('.').collect();
    let name_ok = labels.len() >= 2
        && labels.iter().all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        // The last label of an address like 10.0.0.1 is a number; no top-level domain is.
        && !labels.last().is_some_and(|tld| tld.bytes().all(|b| b.is_ascii_digit()))
        && host.len() <= 253
        && !host.ends_with(".local")
        && !host.ends_with(".internal")
        && !host.ends_with(".localhost");
    name_ok.then(|| host.to_owned())
}

/// `YYYY-MM-DD` (UTC) of a time in milliseconds.
pub fn date_label(time_ms: i64) -> String {
    let days = time_ms.div_euclid(86_400_000);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    format!("{year:04}-{month:02}-{day:02}")
}

/// The letter a source's badge shows when its favicon is not there: the first letter of the site
/// name (else of the host), upper case, or `?`.
pub fn badge_letter(site: &str) -> char {
    site.trim()
        .trim_start_matches("www.")
        .chars()
        .find(|c| c.is_alphanumeric())
        .map_or('?', |c| c.to_uppercase().next().unwrap_or(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(url: &str) -> NewsSource {
        NewsSource::new("Page", url, "").unwrap()
    }

    #[test]
    fn only_plain_web_addresses_are_accepted() {
        for good in [
            "https://www.reuters.com/markets/story-1",
            "http://example.com",
            "https://example.com:8443/a?b=c#d",
            "https://Sub.Example.CO.UK/x",
        ] {
            assert_eq!(clean_url(good).as_deref(), Some(good), "{good}");
        }
        for bad in [
            "",
            "javascript:alert(1)",
            "file:///etc/passwd",
            "ftp://example.com/x",
            "//example.com/x",
            "example.com",
            "https://",
            "https://user:pass@example.com/",
            "https://example.com/a b",
            "https://localhost/x",
            "https://127.0.0.1/x",
            "https://10.0.0.1:8080/",
            "https://[::1]/x",
            "https://intranet/x",
            "https://printer.local/",
            "https://example.com:port/",
            "https://exa_mple.com/",
            "https://example.com/\u{7}",
        ] {
            assert_eq!(clean_url(bad), None, "{bad:?}");
        }
        assert_eq!(
            clean_url(&format!("https://example.com/{}", "a".repeat(MAX_URL))),
            None
        );
    }

    #[test]
    fn a_source_names_its_host_and_defaults_its_words_to_it() {
        let source = NewsSource::new("", "https://www.Reuters.com/a", "").unwrap();
        assert_eq!(source.host().as_deref(), Some("www.reuters.com"));
        assert_eq!(source.title, "www.reuters.com");
        assert_eq!(source.site, "www.reuters.com");
        assert!(NewsSource::new("x", "javascript:1", "x").is_none());
    }

    #[test]
    fn words_are_cut_the_sentiment_clamped_and_sources_capped() {
        let sources = (0..12)
            .map(|n| source(&format!("https://site{n}.example.com/a")))
            .collect();
        let note = NewsNote::new(&"t".repeat(200), &"b".repeat(2_000), sources, 7.5).unwrap();
        assert_eq!(note.title.chars().count(), MAX_TITLE);
        assert_eq!(note.body.chars().count(), MAX_BODY);
        assert_eq!(note.sources.len(), MAX_SOURCES);
        assert_eq!(note.sentiment, 1.0);
        assert_eq!(
            NewsNote::new("a", "", vec![], -3.0).unwrap().sentiment,
            -1.0
        );
        assert_eq!(
            NewsNote::new("a", "", vec![], f32::NAN).unwrap().sentiment,
            0.0
        );
        assert!(NewsNote::new("   ", "body", vec![], 0.0).is_none());
        assert!(note.is_valid());
    }

    #[test]
    fn the_tone_follows_the_sentiment_with_a_dead_band() {
        let tone = |s: f32| NewsNote::new("a", "", vec![], s).unwrap().tone();
        assert_eq!(tone(0.16), Tone::Positive);
        assert_eq!(tone(1.0), Tone::Positive);
        assert_eq!(tone(-0.16), Tone::Negative);
        assert_eq!(tone(0.15), Tone::Neutral);
        assert_eq!(tone(-0.15), Tone::Neutral);
        assert_eq!(tone(0.0), Tone::Neutral);
    }

    #[test]
    fn a_stored_note_that_broke_the_limits_is_brought_back() {
        let stored = NewsNote {
            title: "x".repeat(500),
            body: String::new(),
            sources: vec![
                NewsSource {
                    title: "ok".into(),
                    url: "https://example.com/a".into(),
                    site: "Example".into(),
                },
                NewsSource {
                    title: "bad".into(),
                    url: "javascript:alert(1)".into(),
                    site: String::new(),
                },
            ],
            sentiment: 9.0,
            label: None,
        };
        assert!(!stored.is_valid());
        let clean = stored.sanitized();
        assert!(clean.is_valid());
        assert_eq!(clean.sources.len(), 1);
        assert_eq!(clean.sentiment, 1.0);
    }

    #[test]
    fn the_dedupe_key_is_the_first_address_else_the_title() {
        let a = NewsNote::new("T", "", vec![source("https://Example.com/A")], 0.0).unwrap();
        let b = NewsNote::new("Other", "", vec![source("https://example.com/a")], 0.0).unwrap();
        assert_eq!(a.dedupe_key(), b.dedupe_key());
        let c = NewsNote::new("Same Title", "", vec![], 0.0).unwrap();
        assert_eq!(c.dedupe_key(), "same title");
    }

    #[test]
    fn the_byline_counts_sources_and_dates_the_bar() {
        // 2024-02-29T12:00:00Z
        let time = 1_709_208_000_000;
        assert_eq!(date_label(time), "2024-02-29");
        assert_eq!(date_label(0), "1970-01-01");
        assert_eq!(date_label(-86_400_000), "1969-12-31");
        let note = NewsNote::new(
            "T",
            "",
            vec![
                source("https://a.example.com/1"),
                source("https://b.example.com/1"),
            ],
            0.0,
        )
        .unwrap();
        assert_eq!(note.byline(time), "2 sources · 2024-02-29");
        assert_eq!(
            NewsNote::new("T", "", vec![], 0.0).unwrap().byline(time),
            "2024-02-29"
        );
    }

    #[test]
    fn hosts_are_distinct_and_the_badge_letter_is_the_sites_first() {
        let note = NewsNote::new(
            "T",
            "",
            vec![
                source("https://a.example.com/1"),
                source("https://a.example.com/2"),
                source("https://b.example.com/1"),
            ],
            0.0,
        )
        .unwrap();
        assert_eq!(note.hosts(), ["a.example.com", "b.example.com"]);
        assert_eq!(badge_letter("reuters"), 'R');
        assert_eq!(badge_letter("www.bloomberg.com"), 'B');
        assert_eq!(badge_letter(""), '?');
        assert_eq!(badge_letter("  -- "), '?');
    }

    #[test]
    fn a_note_round_trips_and_an_old_row_without_the_later_fields_decodes() {
        let note = NewsNote::new("T", "B", vec![source("https://a.example.com/1")], 0.5).unwrap();
        let json = serde_json::to_string(&note).unwrap();
        assert_eq!(serde_json::from_str::<NewsNote>(&json).unwrap(), note);
        let bare: NewsNote = serde_json::from_str(r#"{"title":"Only a title"}"#).unwrap();
        assert!(bare.is_valid() && bare.sources.is_empty() && bare.sentiment == 0.0);
        assert_eq!(bare.label, None);
    }

    #[test]
    fn the_label_position_is_optional_round_trips_and_is_left_out_when_automatic() {
        let mut note = NewsNote::new("T", "", vec![], 0.0).unwrap();
        let json = serde_json::to_string(&note).unwrap();
        assert!(!json.contains("label"), "{json}");
        note.label = Some(Anchor {
            time_ms: 1_000,
            price: 12.5,
        });
        let json = serde_json::to_string(&note).unwrap();
        assert!(json.contains("label"));
        assert_eq!(serde_json::from_str::<NewsNote>(&json).unwrap(), note);
        // A row from before the field, and one from a build that reads no label, both decode.
        let old: NewsNote = serde_json::from_str(r#"{"title":"T","sentiment":0.5}"#).unwrap();
        assert_eq!(old.label, None);
        note.label = Some(Anchor {
            time_ms: 0,
            price: f64::NAN,
        });
        assert!(!note.is_valid());
        assert_eq!(note.sanitized().label, None);
    }
}
