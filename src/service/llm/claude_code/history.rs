//! The conversation as the CLI is given it. The app's history is authoritative and the CLI
//! accepts only user messages, so what came before the last question is replayed as text.

use super::protocol::UserBlock;
use crate::service::llm::{ChatMessage, Role};

/// The blocks of the one user message of a turn. Everything before the last user message is a
/// text block of its own, "Conversation so far: ... Human:" (an earlier image shows as its
/// placeholder); the last user message follows with its images, then its text. A history that
/// does not end with the user continues from the whole replay. `None` when there is nothing to
/// say.
pub fn user_blocks(messages: &[ChatMessage]) -> Option<Vec<UserBlock>> {
    let last_user = messages.last().filter(|message| {
        message.role == Role::User
            && (!message.content.trim().is_empty() || !message.images.is_empty())
    });
    let (earlier, last) = match last_user {
        Some(last) => (&messages[..messages.len() - 1], Some(last)),
        None => (messages, None),
    };
    let replay = earlier
        .iter()
        .filter_map(|message| {
            let mut text = message.content.trim().to_owned();
            for image in &message.images {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(&image.placeholder());
            }
            let who = match message.role {
                Role::User => "Human",
                Role::Assistant => "Assistant",
            };
            (!text.is_empty()).then(|| format!("{who}: {text}"))
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    if replay.is_empty() && last.is_none() {
        return None;
    }
    let mut blocks = Vec::new();
    if !replay.is_empty() {
        blocks.push(UserBlock::Text(format!(
            "Conversation so far:\n\n{replay}\n\nHuman:"
        )));
    }
    match last {
        Some(last) => {
            blocks.extend(last.images.iter().cloned().map(UserBlock::Image));
            if !last.content.trim().is_empty() {
                blocks.push(UserBlock::Text(last.content.clone()));
            }
        }
        None => blocks.push(UserBlock::Text(
            "Continue from the conversation above.".to_owned(),
        )),
    }
    Some(blocks)
}
