//! What a chat search reads and the hits it reports, apart from GPUI.

use std::sync::Arc;

use creso_agents::chat_files::ChatFilesError;
use creso_agents::{
    ArchivedChat, ChatMatch, ChatMessage, ChatSearchQuery, ProviderId, SearchMessage, search_chat,
};

/// An active chat as the search reads it: its messages are shared with the live session.
pub(super) struct ActiveChatSource {
    pub(super) chat_id: String,
    pub(super) title: String,
    pub(super) provider: ProviderId,
    pub(super) updated_at_secs: u64,
    pub(super) messages: Vec<Arc<ChatMessage>>,
}

/// One chat that matches the query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ChatSearchHit {
    pub(super) chat_id: String,
    pub(super) title: String,
    pub(super) provider: ProviderId,
    pub(super) updated_at_secs: u64,
    pub(super) archived: bool,
    pub(super) found: ChatMatch,
}

/// Searches active chats in the order given.
pub(super) fn search_active(
    query: &ChatSearchQuery,
    sources: &[ActiveChatSource],
) -> Vec<ChatSearchHit> {
    sources
        .iter()
        .filter_map(|chat| {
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
        .collect()
}

/// Searches archived chats in the order given, reading each one's text with `load`. The text is
/// dropped right after its chat is searched. A chat whose transcript cannot be read is still
/// found by its title.
pub(super) fn search_archived(
    query: &ChatSearchQuery,
    entries: &[ArchivedChat],
    load: impl Fn(&ArchivedChat) -> Result<Vec<SearchMessage>, ChatFilesError>,
) -> Vec<ChatSearchHit> {
    entries
        .iter()
        .filter_map(|entry| {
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
        .collect()
}

#[cfg(test)]
mod tests;
