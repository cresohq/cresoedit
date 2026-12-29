//! What is known about a project besides its chats.

use std::cmp::Reverse;
use std::path::Path;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

/// Persistence load lifecycle for a workspace's chat store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StoreLoadState {
    #[default]
    Unloaded,
    Loading,
    Loaded,
}

/// How many chats of a workspace are in each status the status bar shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct StatusCounts {
    /// Running a turn or connecting.
    pub working: usize,
    /// Waiting for the user's approval.
    pub approvals: usize,
    /// Between turns, with background tasks running or a wake-up pending.
    pub background: usize,
}

/// What the hidden sessions of a project do.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct HiddenWork {
    /// Without the sessions in `wakeups`.
    pub counts: StatusCounts,
    /// Idle sessions that only wait for a wake-up: until when each counts as background work.
    pub wakeups: Vec<SystemTime>,
    /// How many of `counts` go on when the editor closes. The others are requests of its own.
    pub goes_on: usize,
}

/// How long the work of agents lasts, ordered from none to open-ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AgentWork {
    /// No turn runs and nothing is pending.
    None,
    /// Agents only wait for a wake-up they scheduled. It counts until this time, and no event
    /// follows when it passes.
    Until(SystemTime),
    /// A turn runs or waits for an approval, or background tasks run.
    Running,
}

/// Orders the session list (oldest opened first) newest first for the fullscreen sidebar.
///
/// Chats with the same open time are listed in reverse session order, so the most recently added
/// one comes first.
#[must_use]
pub fn newest_first<T>(mut sessions: Vec<T>, opened_at_ms: impl Fn(&T) -> u64) -> Vec<T> {
    sessions.reverse();
    sessions.sort_by_key(|session| Reverse(opened_at_ms(session)));
    sessions
}

/// Extracts a short readable project name from a workspace root path.
#[must_use]
pub fn display_name(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .map_or_else(|| path.display().to_string(), ToOwned::to_owned)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{display_name, newest_first};

    fn sidebar(chats: &[(&'static str, u64)]) -> Vec<&'static str> {
        let sorted = newest_first(chats.to_vec(), |(_, opened)| *opened);
        sorted.into_iter().map(|(name, _)| name).collect()
    }

    #[test]
    fn the_sidebar_lists_the_latest_opened_chat_first() {
        let chats = [("a", 10), ("b", 20), ("restored", 40), ("c", 30)];
        assert_eq!(sidebar(&chats), ["restored", "c", "b", "a"]);
    }

    #[test]
    fn chats_with_the_same_open_time_list_the_last_added_first() {
        let chats = [("old-1", 0), ("old-2", 0), ("new", 5)];
        assert_eq!(sidebar(&chats), ["new", "old-2", "old-1"]);
    }

    #[test]
    fn display_name_prefers_folder_basename() {
        assert_eq!(display_name(Path::new("/Users/dev/cresoedit")), "cresoedit");
        assert_eq!(display_name(Path::new("/")), "/");
    }
}
