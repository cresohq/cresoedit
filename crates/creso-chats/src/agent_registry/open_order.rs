//! The order in which a workspace's chats were opened (started or restored from the archive).
//!
//! The session list keeps chats in the order they were opened, oldest first: the dock's tab row
//! and keyboard tab switching use it as is, the fullscreen sidebar lists it newest first. Each
//! chat saves its open time, so a restart restores the same order. Sending a message never moves
//! a chat. Chats saved before the open time was recorded have `0`: on the first load they keep
//! their saved order (least recently active first) ahead of every newer chat, and get the open
//! times 1, 2, 3, … in that order, so later restarts keep it even after they get new messages.

use creso_agents::chat_files::SavedChat;

/// Orders saved active chats by when they opened, oldest first.
///
/// The chat store supplies them in descending order of activity. Chats without a saved open
/// time receive one that preserves their existing order.
///
/// Returns each chat with whether it got its open time here.
pub fn restore_order(mut chats: Vec<SavedChat>) -> Vec<(SavedChat, bool)> {
    chats.reverse();
    chats.sort_by_key(|saved| saved.chat.opened_at_ms);
    let numbers = 1..;
    chats
        .into_iter()
        .zip(numbers)
        .map(|(mut saved, number)| {
            // They come first, so their place is their number.
            let unknown = saved.chat.opened_at_ms == 0;
            if unknown {
                saved.chat.opened_at_ms = number;
            }
            (saved, unknown)
        })
        .collect()
}

#[cfg(test)]
mod tests;
