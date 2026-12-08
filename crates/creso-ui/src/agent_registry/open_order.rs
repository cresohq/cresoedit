//! The order in which a workspace's chats were opened (started or restored from the archive).
//!
//! The session list keeps chats in the order they were opened, oldest first: the dock's tab row
//! and keyboard tab switching use it as is, the fullscreen sidebar lists it newest first. Each
//! chat saves its open time, so a restart restores the same order. Sending a message never moves
//! a chat. Chats saved before the open time was recorded have `0`: on the first load they keep
//! their saved order (least recently active first) ahead of every newer chat, and get the open
//! times 1, 2, 3, … in that order, so later restarts keep it even after they get new messages.

use std::cmp::Reverse;
use std::time::{SystemTime, UNIX_EPOCH};

use creso_agents::StoredChat;

/// The current time in milliseconds since the UNIX epoch, the open time of a chat opened now.
pub(crate) fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}

/// Orders the session list (oldest opened first) newest first for the fullscreen sidebar.
///
/// Chats with the same open time are listed in reverse session order, so the most recently added
/// one comes first.
pub(crate) fn newest_first<T>(mut sessions: Vec<T>, opened_at_ms: impl Fn(&T) -> u64) -> Vec<T> {
    sessions.reverse();
    sessions.sort_by_key(|session| Reverse(opened_at_ms(session)));
    sessions
}

/// Puts saved active chats, which the chat store keeps most recently active first, into the
/// order the session list holds them: oldest opened first. Chats without an open time get one
/// that keeps this order (see the module docs).
pub(crate) fn restore_order(mut chats: Vec<StoredChat>) -> Vec<StoredChat> {
    chats.reverse();
    chats.sort_by_key(|chat| chat.opened_at_ms);
    let unknown = chats.iter_mut().filter(|chat| chat.opened_at_ms == 0);
    for (chat, opened_at_ms) in unknown.zip(1..) {
        chat.opened_at_ms = opened_at_ms;
    }
    chats
}

#[cfg(test)]
mod tests;
