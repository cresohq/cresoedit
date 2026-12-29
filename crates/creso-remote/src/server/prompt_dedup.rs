//! Remembers the request IDs of recent prompts, so a prompt the companion sends again after a
//! lost answer reaches the chat only once.

use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How long a request ID is remembered. The companion retries within seconds.
const KEEP_FOR: Duration = Duration::from_mins(10);
/// Most request IDs remembered at once; the oldest is dropped first.
const MAX_ENTRIES: usize = 256;
/// Longest request ID taken. Longer IDs are ignored, and the prompt is sent like before.
const MAX_ID_LEN: usize = 128;

/// How the request IDs of other computers begin. They do not push out those of the phones.
pub(crate) const COMPUTER_REQUEST: &str = "computer\n";

/// Recent prompt request IDs per chat.
#[derive(Debug, Default)]
pub(crate) struct SentPrompts {
    entries: Mutex<VecDeque<(Instant, String)>>,
}

impl SentPrompts {
    /// Key of request `request_id` for chat `chat_id` in `workspace_id`, or `None` when the
    /// request has no usable ID.
    pub(super) fn key(
        workspace_id: &str,
        chat_id: &str,
        request_id: Option<&str>,
    ) -> Option<String> {
        let id = request_id
            .map(str::trim)
            .filter(|id| !id.is_empty() && id.len() <= MAX_ID_LEN)?;
        Some(format!("{workspace_id}\n{chat_id}\n{id}"))
    }

    /// Records `key` and returns `true` the first time, `false` for a repeat within
    /// [`KEEP_FOR`].
    pub(crate) fn first_time(&self, key: &str, now: Instant) -> bool {
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        while entries
            .front()
            .is_some_and(|(at, _)| now.saturating_duration_since(*at) > KEEP_FOR)
        {
            entries.pop_front();
        }
        if entries.iter().any(|(_, seen)| seen == key) {
            return false;
        }
        let of_computer = key.starts_with(COMPUTER_REQUEST);
        let alike = |seen: &str| seen.starts_with(COMPUTER_REQUEST) == of_computer;
        if entries.iter().filter(|(_, seen)| alike(seen)).count() >= MAX_ENTRIES
            && let Some(oldest) = entries.iter().position(|(_, seen)| alike(seen))
        {
            entries.remove(oldest);
        }
        entries.push_back((now, key.to_owned()));
        true
    }

    /// Everything remembered, oldest first.
    pub(crate) fn all(&self) -> Vec<String> {
        let entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        entries.iter().map(|(_, key)| key.clone()).collect()
    }

    pub(crate) fn contains(&self, key: &str) -> bool {
        let entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        entries.iter().any(|(_, seen)| seen == key)
    }

    /// Forgets `key` after the prompt was not delivered, so a retry is sent again.
    pub(crate) fn forget(&self, key: &str) {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|(_, seen)| seen != key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repeated_id_is_taken_once_per_chat() {
        let sent = SentPrompts::default();
        let now = Instant::now();
        let key = SentPrompts::key("ws", "chat", Some("abc"));
        let other_chat = SentPrompts::key("ws", "other", Some("abc"));
        assert!(key.as_deref().is_some_and(|key| sent.first_time(key, now)));
        assert!(!key.as_deref().is_some_and(|key| sent.first_time(key, now)));
        assert!(
            other_chat
                .as_deref()
                .is_some_and(|key| sent.first_time(key, now))
        );
    }

    #[test]
    fn missing_or_oversized_ids_are_not_tracked() {
        assert_eq!(SentPrompts::key("ws", "chat", None), None);
        assert_eq!(SentPrompts::key("ws", "chat", Some("  ")), None);
        let long = "x".repeat(MAX_ID_LEN + 1);
        assert_eq!(SentPrompts::key("ws", "chat", Some(&long)), None);
    }

    #[test]
    fn forgotten_and_expired_ids_are_taken_again() {
        let sent = SentPrompts::default();
        let now = Instant::now();
        assert!(sent.first_time("a", now));
        sent.forget("a");
        assert!(sent.first_time("a", now));
        let later = now + KEEP_FOR + Duration::from_secs(1);
        assert!(sent.first_time("a", later));
        assert!(!sent.first_time("a", later));
    }

    #[test]
    fn keeps_at_most_max_entries() {
        let sent = SentPrompts::default();
        let now = Instant::now();
        for index in 0..=MAX_ENTRIES {
            assert!(sent.first_time(&index.to_string(), now));
        }
        // Computers have a place of their own.
        for index in 0..=MAX_ENTRIES {
            assert!(sent.first_time(&format!("{COMPUTER_REQUEST}{index}"), now));
        }
        assert!(sent.contains("1"));
        // The oldest ID was dropped to make room, the newest is still known.
        assert!(sent.first_time("0", now));
        assert!(!sent.first_time(&MAX_ENTRIES.to_string(), now));
    }
}
