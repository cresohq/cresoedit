//! Changes the user makes to a saved chat itself: its title and its "come back to this" mark.

use creso_core::clock::unix_secs;

use super::{WorkspaceChatStore, clamp_chat_title};

impl WorkspaceChatStore {
    /// Renames `chat_id` and locks the title against future provider updates.
    ///
    /// Returns `true` when the chat existed and the trimmed title was non-empty.
    pub fn rename(&mut self, chat_id: &str, title: impl Into<String>) -> bool {
        let title = clamp_chat_title(&title.into());
        if title.is_empty() {
            return false;
        }
        if let Some(chat) = self.chats.iter_mut().find(|c| c.id == chat_id) {
            chat.title = title;
            chat.title_locked = true;
            chat.updated_at_secs = unix_secs().max(chat.updated_at_secs);
        } else if let Some(chat) = self.archive.iter_mut().find(|c| c.id == chat_id) {
            chat.title = title;
            chat.title_locked = true;
            chat.updated_at_secs = unix_secs().max(chat.updated_at_secs);
            self.archive_dirty = true;
        } else {
            return false;
        }
        self.sort_newest_first();
        true
    }

    /// Sets or clears the mark of the active chat `chat_id`, keeping its activity time and order.
    /// Returns `true` when the store has that chat.
    pub fn set_marked(&mut self, chat_id: &str, marked: bool) -> bool {
        let Some(chat) = self.chats.iter_mut().find(|chat| chat.id == chat_id) else {
            return false;
        };
        chat.marked = marked;
        true
    }
}
