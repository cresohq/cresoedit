use super::GitRepo;
use crate::parser::parse_log_graph;
use crate::{CommitNode, GitError, GitIdentity};

impl GitRepo {
    /// Creates a commit from currently staged changes with `message`.
    ///
    /// # Errors
    ///
    /// Returns [`GitError::EmptyCommitMessage`] or [`GitError::CommandFailed`].
    pub fn commit(&self, message: &str) -> Result<String, GitError> {
        let trimmed = message.trim();
        if trimmed.is_empty() {
            return Err(GitError::EmptyCommitMessage);
        }
        let stdout = self.run_git(&["commit", "-m", trimmed])?;
        Ok(String::from_utf8_lossy(&stdout).trim().to_owned())
    }

    /// Returns the full subject+body message of `HEAD`, or [`GitError::NothingToUndo`] if unborn.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] when `git log` fails or HEAD has no commits.
    pub fn head_commit_message(&self) -> Result<String, GitError> {
        match self.run_git(&["log", "-1", "--pretty=format:%B"]) {
            Ok(stdout) => Ok(String::from_utf8_lossy(&stdout).trim_end().to_owned()),
            Err(GitError::CommandFailed { .. }) => Err(GitError::NothingToUndo),
            Err(other) => Err(other),
        }
    }

    /// Soft-resets `HEAD~1`, keeping the undone commit's changes staged.
    ///
    /// When `allow_if_pushed` is `false` and the tip commit is already on the upstream
    /// (`ahead == 0` with an upstream configured), returns [`GitError::CommitAlreadyPushed`].
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] when undo is refused or `git reset` fails.
    pub fn undo_last_commit(&self, allow_if_pushed: bool) -> Result<String, GitError> {
        let message = self.head_commit_message()?;
        if !allow_if_pushed {
            let summary = self.status()?;
            if summary.upstream.is_some() && summary.ahead == 0 {
                return Err(GitError::CommitAlreadyPushed);
            }
        }
        self.run_git(&["reset", "--soft", "HEAD~1"])?;
        Ok(message)
    }

    /// Reads the effective commit identity (`user.name` / `user.email`) for this repo.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if invoking `git config` fails at the OS level.
    pub fn identity(&self) -> Result<GitIdentity, GitError> {
        Ok(GitIdentity {
            name: self.config_value("user.name")?,
            email: self.config_value("user.email")?,
        })
    }

    /// Writes a local (`--local`) commit identity for this repository.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git config` fails.
    pub fn set_local_identity(&self, name: &str, email: &str) -> Result<(), GitError> {
        let trimmed_name = name.trim();
        let trimmed_email = email.trim();
        if trimmed_name.is_empty() || trimmed_email.is_empty() {
            return Err(GitError::CommandFailed {
                subcommand: String::from("config"),
                stderr: String::from("user.name and user.email must not be empty"),
            });
        }
        self.run_git(&["config", "--local", "user.name", trimmed_name])?;
        self.run_git(&["config", "--local", "user.email", trimmed_email])?;
        Ok(())
    }

    /// Returns a structured commit history suitable for a graph / history panel.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git log` fails.
    pub fn log_graph(&self, limit: usize) -> Result<Vec<CommitNode>, GitError> {
        let capped = limit.clamp(1, 500);
        let max_count = format!("--max-count={capped}");
        // Record separator RS (0x1e) keeps subject text from colliding with field splits.
        let stdout = self.run_git(&[
            "log",
            "--graph",
            "--all",
            "--date-order",
            &max_count,
            "--pretty=format:\x1e%H\x1f%h\x1f%P\x1f%D\x1f%s\x1f%an\x1f%at",
        ])?;
        Ok(parse_log_graph(&stdout))
    }

    /// Returns a unified patch for `rev` (commit-vs-parent), suitable for the Diff viewer.
    ///
    /// For root commits this falls back to `git show` against an empty tree.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git show` fails.
    pub fn commit_show(&self, rev: &str) -> Result<String, GitError> {
        let trimmed = rev.trim();
        if trimmed.is_empty() {
            return Err(GitError::CommandFailed {
                subcommand: String::from("show"),
                stderr: String::from("empty revision"),
            });
        }
        let stdout = self.run_git(&[
            "show",
            "--no-color",
            "--format=",
            "--patch",
            "--find-renames",
            trimmed,
        ])?;
        Ok(String::from_utf8_lossy(&stdout).into_owned())
    }

    /// Returns a short metadata header for `rev` (hash, author, subject, body).
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if `git show` fails.
    pub fn commit_summary(&self, rev: &str) -> Result<String, GitError> {
        let trimmed = rev.trim();
        if trimmed.is_empty() {
            return Err(GitError::CommandFailed {
                subcommand: String::from("show"),
                stderr: String::from("empty revision"),
            });
        }
        let stdout = self.run_git(&[
            "show",
            "--no-patch",
            "--no-color",
            "--pretty=format:%h %an <%ae>%n%ci%n%s%n%n%b",
            trimmed,
        ])?;
        Ok(String::from_utf8_lossy(&stdout).trim().to_owned())
    }

    /// Amends `HEAD` with the currently staged index.
    ///
    /// When `message` is `None`/empty, keeps the previous message (`--no-edit`).
    /// Refuses when the tip is already published (`ahead == 0` with upstream) unless
    /// `allow_if_pushed` is `true`.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] when amend is refused or fails.
    pub fn amend(&self, message: Option<&str>, allow_if_pushed: bool) -> Result<String, GitError> {
        if !allow_if_pushed {
            let summary = self.status()?;
            if summary.upstream.is_some() && summary.ahead == 0 {
                return Err(GitError::CommitAlreadyPushedAmend);
            }
        }
        let stdout = match message.map(str::trim).filter(|m| !m.is_empty()) {
            Some(msg) => self.run_git(&["commit", "--amend", "-m", msg])?,
            None => self.run_git(&["commit", "--amend", "--no-edit"])?,
        };
        Ok(String::from_utf8_lossy(&stdout).trim().to_owned())
    }
}
