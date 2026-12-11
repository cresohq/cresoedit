//! Linked worktrees (`git worktree add/remove`) used to run work beside the user's checkout.

use std::path::Path;

use super::GitRepo;
use crate::GitError;

impl GitRepo {
    /// Fetches one branch from `remote` so `remote/branch` is current.
    ///
    /// Runs as a watched network command: the cancel token stops it, and so does a remote that
    /// sends nothing for the stall timeout.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if the fetch fails, stalls, or is cancelled.
    pub fn fetch_branch(&self, remote: &str, branch: &str) -> Result<(), GitError> {
        if branch.trim().is_empty() || branch.starts_with('-') {
            return Err(GitError::InvalidBranchName(branch.to_owned()));
        }
        self.run_git_network(&["fetch", "--quiet", "--", remote, branch])?;
        Ok(())
    }

    /// Creates a linked worktree at `path` on a new branch `branch` starting at `start_point`.
    ///
    /// An existing local branch of the same name is reset to `start_point` (`-B`), so a retried
    /// run starts clean. The user's own checkout is not touched.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] for an invalid branch name or if Git cannot create the worktree.
    pub fn add_worktree(
        &self,
        path: &Path,
        branch: &str,
        start_point: &str,
    ) -> Result<Self, GitError> {
        let trimmed = branch.trim();
        if trimmed.is_empty() || trimmed.contains(' ') || trimmed.starts_with('-') {
            return Err(GitError::InvalidBranchName(branch.to_owned()));
        }
        let path_arg = path.to_string_lossy();
        self.run_git(&[
            "worktree",
            "add",
            "--quiet",
            "-B",
            trimmed,
            path_arg.as_ref(),
            start_point,
        ])?;
        Self::discover(path)
    }

    /// Removes a linked worktree (discarding its changes) and prunes stale entries.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if Git refuses to remove the worktree.
    pub fn remove_worktree(&self, path: &Path) -> Result<(), GitError> {
        let path_arg = path.to_string_lossy();
        let removed = self.run_git(&[
            "worktree",
            "remove",
            "--force",
            "--force",
            path_arg.as_ref(),
        ]);
        // A worktree whose folder is already gone is only cleaned up by `prune`.
        self.run_git(&["worktree", "prune"])?;
        if removed.is_err() && path.exists() {
            removed?;
        }
        Ok(())
    }

    /// Lists the paths of all worktrees of this repository (main checkout first).
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git worktree list` fails.
    pub fn worktree_paths(&self) -> Result<Vec<std::path::PathBuf>, GitError> {
        let out = self.run_git(&["worktree", "list", "--porcelain"])?;
        Ok(String::from_utf8_lossy(&out)
            .lines()
            .filter_map(|line| line.strip_prefix("worktree "))
            .map(std::path::PathBuf::from)
            .collect())
    }

    /// Number of commits on `HEAD` that are not on `upstream` (e.g. `origin/main`).
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git rev-list` fails.
    pub fn commits_ahead_of(&self, upstream: &str) -> Result<u64, GitError> {
        let range = format!("{upstream}..HEAD");
        let out = self.run_git(&["rev-list", "--count", range.as_str()])?;
        Ok(String::from_utf8_lossy(&out).trim().parse().unwrap_or(0))
    }

    /// Pushes `HEAD` to `remote` as `branch` (`git push <remote> HEAD:refs/heads/<branch>`).
    ///
    /// Runs as a watched network command, like [`Self::fetch_branch`].
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if the push is rejected, fails, stalls, or is cancelled.
    pub fn push_head_to(&self, remote: &str, branch: &str) -> Result<(), GitError> {
        if branch.trim().is_empty() || branch.starts_with('-') {
            return Err(GitError::InvalidBranchName(branch.to_owned()));
        }
        let refspec = format!("HEAD:refs/heads/{branch}");
        self.run_git_network(&["push", "--", remote, refspec.as_str()])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
