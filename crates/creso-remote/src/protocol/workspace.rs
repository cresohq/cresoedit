//! An open project in the list of projects.

use serde::{Deserialize, Serialize};

/// Lightweight overview of one open CresoEdit workspace window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceOverviewDto {
    /// Stable identifier for this open workspace window (canonical path hash or window ID).
    pub id: String,
    /// Short project folder name (e.g. `cresoedit`).
    pub name: String,
    /// Full workspace root path on the host machine.
    pub path: String,
    /// Number of active (non-archived) chats in this workspace.
    pub active_chat_count: usize,
    /// Number of archived chats in this workspace.
    pub archived_chat_count: usize,
    /// Number of sessions currently connecting or streaming.
    pub working_count: usize,
    /// Number of sessions currently paused awaiting permission or plan approval.
    pub approval_count: usize,
    /// Number of other chats in which only a proposal of setup changes waits for the user. Apart
    /// from `approval_count`, so that clients that cannot show one do not count it.
    #[serde(default, skip_serializing_if = "super::summary::is_zero")]
    pub setup_count: usize,
    /// Number of sessions currently in an error state.
    pub error_count: usize,
    /// Current Git branch name, if the workspace is inside a Git repository.
    pub git_branch: Option<String>,
    /// Total count of uncommitted Git entries (staged + unstaged + untracked + conflicted).
    pub git_dirty_count: usize,
    /// Whether this project currently has an open desktop CresoEdit window.
    #[serde(default)]
    pub window_open: bool,
    /// Whether this project is pinned as always-available for Remote Companion.
    #[serde(default)]
    pub pinned: bool,
}
