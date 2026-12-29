//! Tests for the open order of a workspace's chats.

use std::path::PathBuf;

use creso_agents::ProviderId;

use super::*;
use crate::agent_panel::AgentSessionState;

/// `(name, opened_at_ms)` pairs.
fn names(items: &[(&'static str, u64)]) -> Vec<&'static str> {
    items.iter().map(|(name, _)| *name).collect()
}

fn stored(id: &str, opened_at_ms: u64) -> StoredChat {
    let mut session = AgentSessionState::new(
        1,
        id.to_owned(),
        PathBuf::from("/tmp/project"),
        ProviderId::Codex,
        None,
        None,
        id.to_owned(),
    );
    session.opened_at_ms = opened_at_ms;
    session.to_stored_chat(false)
}

/// The ids and open times `restore_order` returns for `saved`.
fn restored(saved: Vec<StoredChat>) -> Vec<(String, u64)> {
    restore_order(saved)
        .into_iter()
        .map(|chat| (chat.id, chat.opened_at_ms))
        .collect()
}

#[test]
fn the_sidebar_lists_the_latest_opened_chat_first() {
    let sessions = vec![("a", 10), ("b", 20), ("restored", 40), ("c", 30)];
    let sorted = newest_first(sessions, |(_, opened)| *opened);
    assert_eq!(names(&sorted), ["restored", "c", "b", "a"]);
}

#[test]
fn chats_with_the_same_open_time_list_the_last_added_first() {
    let sessions = vec![("old-1", 0), ("old-2", 0), ("new", 5)];
    let sorted = newest_first(sessions, |(_, opened)| *opened);
    assert_eq!(names(&sorted), ["new", "old-2", "old-1"]);
}

#[test]
fn a_restart_restores_the_open_order() {
    // The store lists the most recently active chat first; "first" was opened first but has the
    // latest message.
    let saved = vec![
        stored("first", 10),
        stored("third", 30),
        stored("second", 20),
    ];
    let order: Vec<String> = restore_order(saved)
        .into_iter()
        .map(|chat| chat.id)
        .collect();
    assert_eq!(order, ["first", "second", "third"]);
    let sidebar = newest_first(order, |id| match id.as_str() {
        "first" => 10,
        "second" => 20,
        _ => 30,
    });
    assert_eq!(sidebar, ["third", "second", "first"]);
}

#[test]
fn chats_saved_without_an_open_time_are_numbered_in_activity_order_before_newer_ones() {
    let saved = vec![stored("new", 50), stored("recent", 0), stored("stale", 0)];
    assert_eq!(
        restored(saved),
        [
            (String::from("stale"), 1),
            (String::from("recent"), 2),
            (String::from("new"), 50),
        ]
    );
}

#[test]
fn numbered_old_chats_keep_their_order_after_new_messages() {
    // "stale" got a message after the first load, so the store now lists it first.
    let saved = vec![stored("stale", 1), stored("new", 50), stored("recent", 2)];
    let order: Vec<String> = restore_order(saved)
        .into_iter()
        .map(|chat| chat.id)
        .collect();
    assert_eq!(order, ["stale", "recent", "new"]);
}
