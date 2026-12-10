//! What the fork keeps on a drawing beside its filing (`filing::Filing`): whether an AI client
//! drew it, and when it last changed.
//!
//! Names and groups are upstream's `filing`. The `name` and `folder` here are only read, from
//! drawings the fork's flat folders saved (format 3 `label` key); `Drawing::migrated` moves them
//! into the filing as the drawing is read, and they are never written again.

use serde::{Deserialize, Serialize};

/// Longest name, in characters, for a drawing or a folder.
#[allow(dead_code)]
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
    #[serde(default, skip_serializing)]
    pub name: String,
    #[serde(default, skip_serializing)]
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
    /// No name and no folder: nothing for [`Drawing::migrated`] to move into the filing.
    pub fn is_plain(&self) -> bool {
        self.name.is_empty() && self.folder.is_none()
    }

    /// Nothing to store: no name, no folder, not AI-made and no time of change.
    pub fn is_empty(&self) -> bool {
        self.is_plain() && !self.ai && self.changed_at.is_none()
    }
}

/// Plain user text as a name: control characters dropped, trimmed, at most [`MAX_NAME_CHARS`]
/// characters. Empty means "no name".
#[allow(dead_code)]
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
            ai: true,
            changed_at: Some(1_700_000_000),
            ..Label::default()
        };
        let back: Label = serde_json::from_str(&serde_json::to_string(&both).unwrap()).unwrap();
        assert_eq!(back, both);
    }

    #[test]
    fn a_name_and_folder_are_read_but_never_written_again() {
        let old: Label =
            serde_json::from_str(r#"{"name":"Entry","folder":{"id":2,"name":"Plan"}}"#).unwrap();
        assert_eq!(old.name, "Entry");
        assert_eq!(old.folder.as_ref().map(|folder| folder.id), Some(2));
        assert_eq!(serde_json::to_string(&old).unwrap(), "{}");
    }
}
