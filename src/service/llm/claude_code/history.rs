//! The conversation as the CLI is given it. The app's history is authoritative and the CLI
//! accepts only user messages, so what came before the last question is replayed as text.

use crate::service::llm::{ChatMessage, Role};

/// The text blocks of the one user message of a turn. Everything before the last user message
/// is a block of its own, "Conversation so far: ... Human:"; the last user message follows as a
/// block. A history that does not end with the user continues from the whole replay. `None`
/// when there is nothing to say.
pub fn user_blocks(messages: &[ChatMessage]) -> Option<Vec<String>> {
    let last_user = messages
        .last()
        .filter(|message| message.role == Role::User && !message.content.trim().is_empty());
    let (earlier, last) = match last_user {
        Some(last) => (&messages[..messages.len() - 1], last.content.clone()),
        None => (messages, "Continue from the conversation above.".to_owned()),
    };
    let replay = earlier
        .iter()
        .filter(|message| !message.content.trim().is_empty())
        .map(|message| {
            let who = match message.role {
                Role::User => "Human",
                Role::Assistant => "Assistant",
            };
            format!("{who}: {}", message.content.trim())
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    if replay.is_empty() && last_user.is_none() {
        return None;
    }
    let mut blocks = Vec::new();
    if !replay.is_empty() {
        blocks.push(format!("Conversation so far:\n\n{replay}\n\nHuman:"));
    }
    blocks.push(last);
    Some(blocks)
}
