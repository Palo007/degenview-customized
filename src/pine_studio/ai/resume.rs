//! Continuing the Claude Code conversation of the open chat instead of starting a new one for each
//! request. The chat the app keeps is authoritative: the CLI conversation is continued only while
//! it holds exactly what the chat says, and only for the same script and model. Kept in memory;
//! nothing here is saved.

use crate::model::pine::script::ScriptId;

/// The CLI conversation the open chat last ran in, and what it was told.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CliChat {
    pub id: String,
    /// The model it ran on (the one the CLI was asked for).
    pub model: String,
    /// How many turns of the chat it holds, with the reply it ended on.
    pub covers: usize,
    /// A hash of the script as the model last saw it, when the model left it as it was. None
    /// after a request that changed its draft: the model's own copy is not the editor's.
    pub source_hash: Option<u64>,
    pub script_id: Option<ScriptId>,
}

/// What a request does about the CLI conversation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Resume {
    pub id: String,
    /// The script is the one the model last saw, so the message need not carry it again.
    pub unchanged: bool,
}

/// FNV-1a: stable across versions, and not a secret.
pub fn source_hash(source: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in source.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// The conversation to continue for a request on `model` about `source`, with `turns` turns in the
/// chat so far, or none: then the request starts a conversation of its own, as it always did.
pub fn plan(
    chat: Option<&CliChat>,
    script_id: Option<&ScriptId>,
    model: &str,
    turns: usize,
    source: &str,
) -> Option<Resume> {
    let chat = chat?;
    if chat.id.is_empty()
        || chat.script_id.as_ref() != script_id
        || chat.model != model
        || chat.covers != turns
    {
        return None;
    }
    Some(Resume {
        id: chat.id.clone(),
        unchanged: chat.source_hash == Some(source_hash(source)),
    })
}

/// What a request that ended well leaves, after its reply joined the chat (`turns` turns).
/// `left_as_is` is false when the model changed its draft of `base`.
pub fn remember(
    id: String,
    model: &str,
    script_id: Option<&ScriptId>,
    turns: usize,
    base: &str,
    left_as_is: bool,
) -> CliChat {
    CliChat {
        id,
        model: model.to_owned(),
        covers: turns,
        source_hash: left_as_is.then(|| source_hash(base)),
        script_id: script_id.cloned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chat() -> CliChat {
        remember(
            "abc-1".into(),
            "sonnet",
            Some(&"s1".to_owned()),
            2,
            "plot(close)",
            true,
        )
    }

    #[test]
    fn it_resumes_only_the_same_script_model_and_turns() {
        let id = "s1".to_owned();
        let chat = chat();
        let go = |script: Option<&ScriptId>, model: &str, turns: usize| {
            plan(Some(&chat), script, model, turns, "plot(close)")
        };
        assert_eq!(
            go(Some(&id), "sonnet", 2).map(|r| r.id),
            Some("abc-1".into())
        );
        assert_eq!(go(Some(&"s2".to_owned()), "sonnet", 2), None);
        assert_eq!(go(None, "sonnet", 2), None);
        assert_eq!(go(Some(&id), "opus", 2), None);
        // A turn was removed or added behind the conversation's back.
        assert_eq!(go(Some(&id), "sonnet", 0), None);
        assert_eq!(go(Some(&id), "sonnet", 4), None);
        assert_eq!(plan(None, Some(&id), "sonnet", 2, ""), None);
    }

    #[test]
    fn the_unchanged_message_carries_the_request_and_not_the_script() {
        use crate::pine_studio::ai::prompt;
        let said = prompt::unchanged_turn("  make it 20 ");
        assert!(said.starts_with("The script has not changed since your last answer."));
        assert!(said.ends_with("Request: make it 20"));
        assert!(!said.contains("Current script"));
        let whole = prompt::user_turn("plot(close)", "make it 20", &[]);
        assert!(whole.contains("Current script"));
    }

    #[test]
    fn the_script_is_left_out_only_while_it_is_unchanged() {
        let id = "s1".to_owned();
        let chat = chat();
        let same = plan(Some(&chat), Some(&id), "sonnet", 2, "plot(close)").unwrap();
        assert!(same.unchanged);
        let edited = plan(Some(&chat), Some(&id), "sonnet", 2, "plot(open)").unwrap();
        assert!(!edited.unchanged);
        // The model changed its own draft: what it holds is not the editor's.
        let changed = remember("abc-1".into(), "sonnet", Some(&id), 2, "plot(close)", false);
        let resumed = plan(Some(&changed), Some(&id), "sonnet", 2, "plot(close)").unwrap();
        assert!(!resumed.unchanged);
    }
}
