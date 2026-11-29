use super::GitRepo;
use crate::parser::parse_branches;
use crate::{BranchInfo, GitError};

impl GitRepo {
    /// Lists local and remote branches sorted with the active branch first.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git for-each-ref` fails.
    pub fn branches(&self) -> Result<Vec<BranchInfo>, GitError> {
        let stdout = self.run_git(&[
            "for-each-ref",
            "--sort=-committerdate",
            "--sort=-HEAD",
            "--format=%(HEAD)%09%(refname)%09%(upstream)%09%(upstream:track,nobracket)%09%(symref)%09%(contents:subject)",
            "refs/heads",
            "refs/remotes",
        ])?;

        Ok(parse_branches(&stdout))
    }

    /// Switches the working tree to an existing branch.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if switching fails (e.g., conflicting local edits).
    pub fn switch_branch(&self, branch: &str) -> Result<(), GitError> {
        let trimmed = branch.trim();
        if trimmed.is_empty() {
            return Err(GitError::InvalidBranchName(branch.to_owned()));
        }
        self.run_git(&["switch", "--no-overwrite-ignore", "--", trimmed])?;
        Ok(())
    }

    /// Creates and switches to a local branch tracking the given remote ref.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] for invalid remote refs or if Git cannot create the local branch.
    pub fn switch_remote_branch(&self, reference: &str) -> Result<(), GitError> {
        if !reference.starts_with("refs/remotes/") {
            return Err(GitError::InvalidBranchName(reference.to_owned()));
        }
        self.run_git(&[
            "switch",
            "--no-overwrite-ignore",
            "--track",
            "--",
            reference,
        ])?;
        Ok(())
    }

    /// Creates a new local branch at HEAD and switches to it immediately.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if the branch name is invalid or already exists.
    pub fn create_and_switch_branch(&self, branch: &str) -> Result<(), GitError> {
        self.create_and_switch_branch_from(branch, None)
    }

    /// Creates a new local branch from `start_point` (or `HEAD` when `None`) and switches to it.
    ///
    /// `start_point` may be a local branch, remote-tracking ref (`origin/main`), or commit hash.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if the branch name is invalid or creation fails.
    pub fn create_and_switch_branch_from(
        &self,
        branch: &str,
        start_point: Option<&str>,
    ) -> Result<(), GitError> {
        let trimmed = branch.trim();
        if trimmed.is_empty() || trimmed.contains(' ') {
            return Err(GitError::InvalidBranchName(branch.to_owned()));
        }
        match start_point.map(str::trim).filter(|s| !s.is_empty()) {
            Some(start) => {
                self.run_git(&[
                    "switch",
                    "--no-overwrite-ignore",
                    "--no-track",
                    "-c",
                    trimmed,
                    "--",
                    start,
                ])?;
            }
            None => {
                self.run_git(&["switch", "--no-overwrite-ignore", "-c", trimmed])?;
            }
        }
        Ok(())
    }

    /// Deletes a local branch. Refuses to delete the currently checked-out branch.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] when the name is invalid, current, or deletion fails.
    pub fn delete_branch(&self, branch: &str, force: bool) -> Result<(), GitError> {
        let trimmed = branch.trim();
        if trimmed.is_empty() || trimmed.contains(' ') {
            return Err(GitError::InvalidBranchName(branch.to_owned()));
        }
        let summary = self.status()?;
        if !summary.detached && summary.branch == trimmed {
            return Err(GitError::CannotDeleteCurrentBranch(trimmed.to_owned()));
        }
        let flag = if force { "-D" } else { "-d" };
        self.run_git(&["branch", flag, trimmed])?;
        Ok(())
    }

    /// Renames a local branch (`git branch -m`).
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if either name is invalid or rename fails.
    pub fn rename_branch(&self, from: &str, to: &str) -> Result<(), GitError> {
        let from = from.trim();
        let to = to.trim();
        if from.is_empty() || from.contains(' ') {
            return Err(GitError::InvalidBranchName(from.to_owned()));
        }
        if to.is_empty() || to.contains(' ') {
            return Err(GitError::InvalidBranchName(to.to_owned()));
        }
        self.run_git(&["branch", "-m", from, to])?;
        Ok(())
    }
}
