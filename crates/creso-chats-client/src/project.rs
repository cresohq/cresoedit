//! What is known about a project besides its chats.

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
