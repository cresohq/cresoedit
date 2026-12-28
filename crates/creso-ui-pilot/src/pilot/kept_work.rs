//! What stays on disk of a run that ended without delivering its work.
//!
//! A failed, blocked, or stopped run may leave uncommitted changes in its worktree or commits
//! that were never pushed. They stay, and the next run of the issue continues on them (see
//! `prepare.rs`); everything else is removed.

use std::path::Path;

use creso_git::{GitRepo, RepoSummary};

use super::ops::{REMOTE, delete_local_branch, git_lock, remove_worktree_dir};

/// Whether `status` shows work that only exists in the worktree. A detached `HEAD` (for example a
/// rebase the agent was stopped in) counts as such.
pub(super) const fn is_uncommitted(status: &RepoSummary) -> bool {
    status.detached
        || !(status.staged.is_empty()
            && status.unstaged.is_empty()
            && status.untracked.is_empty()
            && status.conflicted.is_empty())
}

/// Removes what a run left at `worktree` and on the local `branch`, except work: uncommitted
/// changes keep both, and commits that are not on `base` keep the branch.
pub(super) fn clean_up_unfinished(project: &Path, worktree: &Path, branch: &str, base: &str) {
    let repo = match GitRepo::discover(project) {
        Ok(repo) => repo,
        Err(err) => {
            tracing::warn!(%err, "Creso Pilot could not tidy up after a run");
            return;
        }
    };
    let _git = git_lock();
    if has_uncommitted_work(worktree) {
        tracing::info!(worktree = %worktree.display(), "Creso Pilot keeps uncommitted work");
        return;
    }
    remove_worktree_dir(&repo, worktree);
    if matches!(
        repo.commits_ahead(branch, &format!("{REMOTE}/{base}")),
        Ok(0)
    ) {
        delete_local_branch(&repo, branch);
    }
}

/// A worktree Git cannot read counts as work.
#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
fn has_uncommitted_work(worktree: &Path) -> bool {
    worktree.join(".git").exists()
        && GitRepo::discover(worktree)
            .and_then(|repo| repo.status())
            .map_or(true, |status| is_uncommitted(&status))
}

#[cfg(test)]
mod tests;
