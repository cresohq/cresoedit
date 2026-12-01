use super::GitRepo;
use std::fs;

use crate::GitError;

impl GitRepo {
    /// Checks out the `--ours` side of an unmerged path and stages the result.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if checkout or staging fails.
    pub fn checkout_ours(&self, rel_path: &str) -> Result<(), GitError> {
        self.run_git(&["checkout", "--ours", "--", rel_path])?;
        self.stage_file(rel_path)?;
        Ok(())
    }

    /// Checks out the `--theirs` side of an unmerged path and stages the result.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if checkout or staging fails.
    pub fn checkout_theirs(&self, rel_path: &str) -> Result<(), GitError> {
        self.run_git(&["checkout", "--theirs", "--", rel_path])?;
        self.stage_file(rel_path)?;
        Ok(())
    }

    /// Writes `content` into `rel_path` inside the worktree and stages the file.
    ///
    /// Used after interactive conflict resolution to persist the resolved text.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if the path escapes the repo, writing fails, or staging fails.
    pub fn write_and_stage(&self, rel_path: &str, content: &str) -> Result<(), GitError> {
        let full = self.resolve_inside_repo(rel_path)?;
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&full, content)?;
        self.stage_file(rel_path)?;
        Ok(())
    }

    /// Merges `branch` into the current HEAD.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if merge fails (including conflicts).
    pub fn merge_branch(&self, branch: &str) -> Result<String, GitError> {
        let trimmed = branch.trim();
        if trimmed.is_empty() {
            return Err(GitError::InvalidBranchName(branch.to_owned()));
        }
        let stdout = self.run_git(&[
            "merge",
            "--no-edit",
            "--no-autostash",
            "--no-overwrite-ignore",
            "--",
            trimmed,
        ])?;
        Ok(String::from_utf8_lossy(&stdout).trim().to_owned())
    }

    /// Merges a source ref only while the expected destination branch is checked out.
    ///
    /// # Errors
    ///
    /// Returns an error if the destination changed or Git cannot merge the source.
    pub fn merge_into_branch(&self, source: &str, destination: &str) -> Result<String, GitError> {
        let status = self.status()?;
        if status.detached || status.branch != destination {
            return Err(GitError::custom(
                "merge",
                format!(
                    "The current branch changed. Open Merge again to merge into {destination}."
                ),
                crate::GitErrorCode::Unknown,
            ));
        }
        self.merge_branch(source)
    }

    /// Rebases the current branch onto `onto`.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if rebase fails (including conflicts).
    pub fn rebase_onto(&self, onto: &str) -> Result<String, GitError> {
        let trimmed = onto.trim();
        if trimmed.is_empty() {
            return Err(GitError::InvalidBranchName(onto.to_owned()));
        }
        let stdout = self.run_git(&["rebase", trimmed])?;
        Ok(String::from_utf8_lossy(&stdout).trim().to_owned())
    }

    /// Aborts an in-progress merge.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if abort fails.
    pub fn abort_merge(&self) -> Result<(), GitError> {
        self.run_git(&["merge", "--abort"])?;
        Ok(())
    }

    /// Aborts an in-progress rebase.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if abort fails.
    pub fn abort_rebase(&self) -> Result<(), GitError> {
        self.run_git(&["rebase", "--abort"])?;
        Ok(())
    }

    /// Continues an in-progress rebase after conflicts are resolved.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if continue fails.
    pub fn continue_rebase(&self) -> Result<String, GitError> {
        let stdout = self.run_git(&["rebase", "--continue"])?;
        Ok(String::from_utf8_lossy(&stdout).trim().to_owned())
    }
}
