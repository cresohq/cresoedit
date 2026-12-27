//! Commits the user submitted that are still waiting in the Git queue or running.
//!
//! A commit is marked pending the moment it is submitted, before the serialized Git queue starts
//! it, so the Commit button is disabled and spins on the next frame and a second click (or another
//! commit trigger) for the same repository cannot enqueue a second commit.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::git_panel::GitOperationStatus;

/// Panel notice for a commit that waits behind another Git job.
const WAITING_TO_COMMIT: creso_i18n::Key = tr_key!("git.git_pending_commit.waiting_to_commit");

/// Pending commits per repository root, tagged with the Git queue generation they were queued in.
#[derive(Debug, Default)]
pub(crate) struct PendingCommits {
    roots: HashMap<PathBuf, u64>,
}

impl PendingCommits {
    /// Marks a commit for `root` as pending. Returns `false` when one is already pending for that
    /// repository in the current queue `generation`, so the caller must not enqueue another.
    pub(crate) fn try_begin(&mut self, root: &Path, generation: u64) -> bool {
        if self.is_pending(root, generation) {
            return false;
        }
        self.roots.insert(root.to_path_buf(), generation);
        true
    }

    /// Clears the pending commit of `root` queued in `generation`. A completion from before a
    /// queue reset never clears a commit queued afterwards.
    pub(crate) fn finish(&mut self, root: &Path, generation: u64) {
        if self.roots.get(root) == Some(&generation) {
            self.roots.remove(root);
        }
    }

    /// Returns whether a commit for `root` is queued or running in the current queue `generation`.
    #[must_use]
    pub(crate) fn is_pending(&self, root: &Path, generation: u64) -> bool {
        self.roots.get(root) == Some(&generation)
    }

    /// Forgets every pending commit (the queue was cleared or the repository closed).
    pub(crate) fn clear(&mut self) {
        self.roots.clear();
    }
}

/// The status the Git panel shows for a repository: a pending commit counts as busy even before
/// the queue starts it, while a running operation keeps its own progress text.
#[must_use]
pub(crate) fn panel_status(
    status: Option<&GitOperationStatus>,
    commit_pending: bool,
) -> Option<GitOperationStatus> {
    match status {
        Some(status) if status.is_running() => Some(status.clone()),
        _ if commit_pending => Some(GitOperationStatus::Queued(WAITING_TO_COMMIT.text())),
        other => other.cloned(),
    }
}

#[cfg(test)]
mod tests;
