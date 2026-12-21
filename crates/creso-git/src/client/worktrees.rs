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

    /// Creates a linked checkout without resetting existing branches. A start point
    /// equal to the branch reuses that local branch.
    ///
    /// # Errors
    /// Returns an error if Git cannot create or switch the checkout.
    pub fn prepare_worktree(&self, path: &Path, branch: &str, start: &str) -> Result<(), GitError> {
        self.run_git(&[
            "worktree",
            "add",
            "--quiet",
            "--detach",
            "--",
            &path.to_string_lossy(),
            start,
        ])?;
        let result = Self::discover(path).and_then(|wt| {
            if branch == start {
                wt.switch_branch(branch)
            } else {
                wt.create_and_switch_branch_from(branch, None)
            }
        });
        if result.is_err() {
            let _ = self.remove_worktree(path);
        }
        result
    }

    /// Removes only the named worktree, respecting Git's dirty and locked checks.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if Git refuses removal.
    pub fn remove_clean_worktree(&self, path: &Path) -> Result<(), GitError> {
        self.run_git(&["worktree", "remove", "--", &path.to_string_lossy()])?;
        Ok(())
    }

    /// Removes a linked worktree (discarding its changes) and prunes stale entries.
    ///
    /// Only Git deletes anything. When another program holds a file in the worktree on Windows,
    /// Git stops half-way after it has already unregistered the worktree: the rest of the folder
    /// stays where it is and an explicit error says so (on other systems, Git's own error). A folder that is not (or no longer) a
    /// worktree is never deleted.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if Git refuses to remove the worktree or leaves part of its folder.
    pub fn remove_worktree(&self, path: &Path) -> Result<(), GitError> {
        // Read before Git runs, only to explain a half-finished removal. Only Windows keeps
        // files from being deleted while a program has them open; elsewhere Git's own error says
        // what went wrong.
        let was_checkout =
            cfg!(windows) && path.join(".git").is_file() && self.is_registered_worktree(path);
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
        if let Err(err) = removed
            && path.exists()
        {
            if was_checkout && !path.join(".git").exists() {
                return Err(GitError::custom(
                    "worktree",
                    format!(
                        "Git removed the worktree {} only in part: a file in it is in use by \
                         another program. The folder is no longer a worktree; delete what is \
                         left by hand once the program has closed the file.",
                        creso_ssh::path::plain(path)
                    ),
                    crate::GitErrorCode::Unknown,
                ));
            }
            return Err(err);
        }
        Ok(())
    }

    /// Whether `path` is one of this repository's linked worktrees (`git worktree list`).
    fn is_registered_worktree(&self, path: &Path) -> bool {
        let Ok(wanted) = path.canonicalize() else {
            return false;
        };
        let Ok(out) = self.run_git(&["worktree", "list", "--porcelain", "-z"]) else {
            return false;
        };
        String::from_utf8_lossy(&out)
            .split('\0')
            .filter_map(|field| field.strip_prefix("worktree "))
            .skip(1)
            .any(|listed| Path::new(listed).canonicalize().is_ok_and(|p| p == wanted))
    }

    /// Number of commits on `HEAD` that are not on `upstream` (e.g. `origin/main`).
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git rev-list` fails.
    pub fn commits_ahead_of(&self, upstream: &str) -> Result<u64, GitError> {
        self.commits_ahead("HEAD", upstream)
    }

    /// Number of commits on `rev` (a branch or commit) that are not on `upstream`.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git rev-list` fails (for example when `rev` does not exist).
    pub fn commits_ahead(&self, rev: &str, upstream: &str) -> Result<u64, GitError> {
        let range = format!("{upstream}..{rev}");
        let out = self.run_git(&["rev-list", "--count", range.as_str(), "--"])?;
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
