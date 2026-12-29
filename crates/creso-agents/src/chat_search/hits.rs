//! What a search over a project's chats reads and the hits it reports. The editor and the phone
//! server share it, so both find the same.

#[cfg(test)]
mod tests;

use std::sync::Arc;

use super::{ChatMatch, ChatSearchQuery, search_chat};
use crate::chat_files::ChatFilesError;
use crate::{ArchivedChat, ChatMessage, ProviderId, SearchMessage};

/// An active chat as the search reads it: its messages are shared with the live session.
#[derive(Debug, Clone)]
pub struct ActiveChatSource {
    /// The chat's ID.
    pub chat_id: String,
    /// Its title, which is searched too.
    pub title: String,
    /// Its agent.
    pub provider: ProviderId,
    /// When it changed last (UNIX seconds).
    pub updated_at_secs: u64,
    /// Its prompts and replies, in timeline order.
    pub messages: Vec<Arc<ChatMessage>>,
}

/// One chat that matches the query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatSearchHit {
    /// The chat's ID.
    pub chat_id: String,
    /// Its title.
    pub title: String,
    /// Its agent.
    pub provider: ProviderId,
    /// When it changed last (UNIX seconds).
    pub updated_at_secs: u64,
    /// Whether it is in the archive.
    pub archived: bool,
    /// Where it matched.
    pub found: ChatMatch,
}

/// Searches active chats in the order given, each one when its turn comes.
pub fn search_active<'a>(
    query: &'a ChatSearchQuery,
    chats: impl IntoIterator<Item = &'a ActiveChatSource>,
) -> impl Iterator<Item = ChatSearchHit> {
    chats.into_iter().filter_map(|chat| {
        let messages = chat
            .messages
            .iter()
            .map(|message| (message.role, message.text.as_str()));
        let found = search_chat(query, &chat.title, messages)?;
        Some(ChatSearchHit {
            chat_id: chat.chat_id.clone(),
            title: chat.title.clone(),
            provider: chat.provider,
            updated_at_secs: chat.updated_at_secs,
            archived: false,
            found,
        })
    })
}

/// Searches archived chats in the order given, reading each one's text with `load` when its turn
/// comes.
///
/// The text is dropped right after its chat is searched. A chat whose transcript cannot be read is
/// still found by its title.
pub fn search_archived<'a>(
    query: &'a ChatSearchQuery,
    entries: impl IntoIterator<Item = &'a ArchivedChat>,
    load: impl Fn(&ArchivedChat) -> Result<Vec<SearchMessage>, ChatFilesError>,
) -> impl Iterator<Item = ChatSearchHit> {
    entries.into_iter().filter_map(move |entry| {
        let messages = load(entry).unwrap_or_else(|err| {
            tracing::warn!(chat_id = %entry.id, error = %err, "Could not search archived chat");
            Vec::new()
        });
        let texts = messages
            .iter()
            .map(|message| (message.role, message.text.as_str()));
        let found = search_chat(query, &entry.title, texts)?;
        Some(ChatSearchHit {
            chat_id: entry.id.clone(),
            title: entry.title.clone(),
            provider: entry.provider,
            updated_at_secs: entry.updated_at_secs,
            archived: true,
            found,
        })
    })
}
