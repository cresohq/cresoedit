//! Lightweight Git status overview of a workspace (no diffs).

use serde::{Deserialize, Serialize};

/// Single file entry in the lightweight Git status overview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitFileDto {
    /// Repository-relative forward-slash path.
    pub path: String,
    /// Original path for renames/copies.
    pub original_path: Option<String>,
    /// Short single-letter status badge (`A`, `M`, `D`, `R`, `C`, `U`, `!`).
    pub badge: String,
    /// Whether the path is a Git submodule.
    pub is_submodule: bool,
}

/// Lightweight Git repository overview for a workspace (no diffs).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "Independent Git status flags serialized directly in /api/v1 JSON"
)]
pub struct GitOverviewDto {
    /// Whether the workspace is a Git repository.
    pub is_repo: bool,
    /// Current branch name or short detached OID.
    pub branch: String,
    /// Whether HEAD is detached.
    pub detached: bool,
    /// Optional upstream tracking branch.
    pub upstream: Option<String>,
    /// Commits ahead of upstream.
    pub ahead: u32,
    /// Commits behind upstream.
    pub behind: u32,
    /// Merge in progress.
    pub in_merge: bool,
    /// Rebase in progress.
    pub in_rebase: bool,
    /// Staged files.
    pub staged: Vec<GitFileDto>,
    /// Unstaged modified/deleted files.
    pub unstaged: Vec<GitFileDto>,
    /// Untracked files.
    pub untracked: Vec<GitFileDto>,
    /// Conflicted files.
    pub conflicted: Vec<GitFileDto>,
}
