//! The name a person gives a drawing and the folder they file it in.
//!
//! Both are optional and live in one field of the drawing, written only while one of them is set,
//! so a drawing with neither is stored exactly as it was before they existed. A folder is not a
//! record of its own: it is the `{id, name}` its members carry, so each drawing stays one
//! self-contained record that syncs and merges by itself, and a folder with no member is gone.

use serde::{Deserialize, Serialize};

/// Longest name, in characters, for a drawing or a folder.
pub const MAX_NAME_CHARS: usize = 60;

/// A folder as its members record it. Ids are unique among one market's folders.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct Folder {
    pub id: u64,
    pub name: String,
}

/// A drawing's own name (empty: the tool's default), its folder, if any, and whether the chart
/// co-pilot or another MCP client drew it.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct Label {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<Folder>,
    /// Drawn by an AI client. Builds that predate the mark read the drawing as any other (an
    /// unknown key is ignored) and drop the mark if they save it again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ai: bool,
    /// When the drawing was drawn or last changed, in unix seconds. `None`: saved before the time
    /// was kept. Older builds ignore it and drop it when they save the drawing again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed_at: Option<i64>,
}

impl Label {
    /// Nothing to store: no name, no folder, not AI-made and no time of change.
    pub fn is_empty(&self) -> bool {
        self.is_plain() && !self.ai && self.changed_at.is_none()
    }

    /// Neither a name nor a folder, the two parts that older builds cannot read (the AI mark is
    /// ignored by them, so it never raises the format a drawing needs).
    pub fn is_plain(&self) -> bool {
        self.name.is_empty() && self.folder.is_none()
    }
}

/// Plain user text as a name: control characters dropped, trimmed, at most [`MAX_NAME_CHARS`]
/// characters. Empty means "no name".
pub fn clean(text: &str) -> String {
    let kept: String = text.chars().filter(|c| !c.is_control()).collect();
    kept.trim()
        .chars()
        .take(MAX_NAME_CHARS)
        .collect::<String>()
        .trim_end()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_trimmed_capped_and_free_of_control_characters() {
        assert_eq!(clean("  Entry\tzone \n"), "Entryzone");
        assert_eq!(clean("   "), "");
        assert_eq!(clean(&"x".repeat(200)).chars().count(), MAX_NAME_CHARS);
        assert_eq!(clean(&format!("{} y", "x".repeat(59))), "x".repeat(59));
    }

    #[test]
    fn the_ai_mark_is_stored_only_when_set_and_older_builds_read_it_as_nothing() {
        let marked = Label {
            ai: true,
            ..Label::default()
        };
        assert!(!marked.is_empty());
        assert!(
            marked.is_plain(),
            "it never raises the format a drawing needs"
        );
        assert_eq!(serde_json::to_string(&marked).unwrap(), r#"{"ai":true}"#);
        let back: Label = serde_json::from_str(r#"{"ai":true}"#).unwrap();
        assert!(back.ai);
        // A label saved before the mark existed reads as not AI-made.
        assert!(
            !serde_json::from_str::<Label>(r#"{"name":"Entry"}"#)
                .unwrap()
                .ai
        );
        // And a build that predates the mark reads what this one writes: the unknown key is
        // ignored, the name and folder are kept.
        #[derive(Debug, PartialEq, Deserialize)]
        struct Old {
            #[serde(default)]
            name: String,
        }
        let old: Old = serde_json::from_str(r#"{"name":"Entry","ai":true}"#).unwrap();
        assert_eq!(old.name, "Entry");
    }

    #[test]
    fn an_empty_label_stores_nothing_and_a_missing_one_reads_as_empty() {
        assert_eq!(serde_json::to_string(&Label::default()).unwrap(), "{}");
        assert_eq!(
            serde_json::from_str::<Label>("{}").unwrap(),
            Label::default()
        );
        let both = Label {
            name: "Entry".into(),
            folder: Some(Folder {
                id: 2,
                name: "Plan".into(),
            }),
            ai: true,
            changed_at: Some(1_700_000_000),
        };
        let back: Label = serde_json::from_str(&serde_json::to_string(&both).unwrap()).unwrap();
        assert_eq!(back, both);
    }
}
