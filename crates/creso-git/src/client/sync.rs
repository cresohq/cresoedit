use super::GitRepo;
use crate::{GitError, PullMode};

impl GitRepo {
    /// Fetches updates from all configured remotes.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git fetch` fails.
    pub fn fetch(&self) -> Result<(), GitError> {
        self.run_git(&["fetch", "--all", "--prune"])?;
        Ok(())
    }

    /// Pulls updates for the current branch using [`PullMode::Merge`].
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git pull` fails.
    pub fn pull(&self) -> Result<String, GitError> {
        self.pull_with(PullMode::Merge)
    }

    /// Pulls updates for the current branch using `mode`.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git pull` fails.
    pub fn pull_with(&self, mode: PullMode) -> Result<String, GitError> {
        let stdout = match mode {
            PullMode::Merge => self.run_git(&["pull", "--no-rebase", "--ff", "--no-edit"])?,
            PullMode::FfOnly => self.run_git(&["pull", "--ff-only"])?,
            PullMode::Rebase => self.run_git(&["pull", "--rebase"])?,
        };
        Ok(String::from_utf8_lossy(&stdout).trim().to_owned())
    }

    /// Fetches and merges the current upstream, then pushes only after a successful merge.
    ///
    /// # Errors
    ///
    /// Returns an error if fetching, merging, or pushing fails, or if the branch changes.
    pub fn sync(&self) -> Result<(), GitError> {
        self.sync_upstream(None)
    }

    /// Syncs only if the branch selected in the caller is still checked out.
    ///
    /// # Errors
    ///
    /// Returns an error if the branch differs or syncing fails.
    pub fn sync_branch(&self, expected: &str) -> Result<(), GitError> {
        self.sync_upstream(Some(expected))
    }

    fn sync_upstream(&self, expected: Option<&str>) -> Result<(), GitError> {
        let status = self.status()?;
        if expected.is_some_and(|branch| status.detached || status.branch != branch) {
            return Err(sync_branch_changed());
        }
        if status.detached || status.upstream.is_none() {
            return Err(GitError::CommandFailed {
                subcommand: "sync".to_owned(),
                stderr: "Publish the current branch before syncing.".to_owned(),
            });
        }
        if status.in_merge || status.in_rebase || !status.conflicted.is_empty() {
            return Err(GitError::CommandFailed {
                subcommand: "sync".to_owned(),
                stderr: "Finish the current Git operation before syncing.".to_owned(),
            });
        }
        let remote = self.config_value(&format!("branch.{}.remote", status.branch))?;
        let upstream = self.config_value(&format!("branch.{}.merge", status.branch))?;
        self.run_git(&["fetch", "--", &remote, &upstream])?;
        let fetched = self.run_git(&["rev-parse", "--verify", "FETCH_HEAD"])?;
        let fetched = String::from_utf8_lossy(&fetched);
        self.ensure_sync_branch(&status.branch)?;
        self.run_git(&[
            "merge",
            "--ff",
            "--no-edit",
            "--no-autostash",
            "--no-overwrite-ignore",
            "--",
            fetched.trim(),
        ])?;
        self.ensure_sync_branch(&status.branch)?;
        let source = format!("refs/heads/{}:{upstream}", status.branch);
        self.run_git(&["push", "--no-follow-tags", "--", &remote, &source])?;
        Ok(())
    }

    fn ensure_sync_branch(&self, branch: &str) -> Result<(), GitError> {
        let current = self.run_git(&["rev-parse", "--symbolic-full-name", "HEAD"])?;
        let expected = format!("refs/heads/{branch}");
        if String::from_utf8_lossy(&current).trim_end() != expected {
            return Err(sync_branch_changed());
        }
        Ok(())
    }

    /// Pushes the current branch to its configured upstream.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git push` fails.
    pub fn push(&self) -> Result<String, GitError> {
        let stdout = self.run_git(&["push"])?;
        Ok(String::from_utf8_lossy(&stdout).trim().to_owned())
    }

    /// Publishes the current branch (`git push -u <remote> HEAD`), defaulting to `origin`.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if push fails.
    pub fn publish(&self, remote: Option<&str>) -> Result<String, GitError> {
        let remote_name = remote.unwrap_or("origin");
        let stdout = self.run_git(&["push", "-u", remote_name, "HEAD"])?;
        Ok(String::from_utf8_lossy(&stdout).trim().to_owned())
    }
}

fn sync_branch_changed() -> GitError {
    GitError::CommandFailed {
        subcommand: "sync".to_owned(),
        stderr: "The current branch changed. Start Sync again from the desired branch.".to_owned(),
    }
}
