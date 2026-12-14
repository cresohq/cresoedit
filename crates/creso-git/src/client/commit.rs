use super::GitRepo;
use crate::parser::parse_log_graph;
use crate::{CommitNode, CommitOptions, GitError, GitErrorCode, GitIdentity};

impl GitRepo {
    /// Creates a commit with VS Code / Cursor-compatible [`CommitOptions`].
    ///
    /// When `options.all` is `true`, stages all tracked and untracked changes first
    /// (`git add -A`) before committing, mirroring VS Code's Smart Commit.
    ///
    /// # Errors
    ///
    /// Returns [`GitError::EmptyCommitMessage`] or [`GitError::CommandFailed`].
    pub fn commit_with_options(&self, options: &CommitOptions) -> Result<String, GitError> {
        let trimmed = options.message.trim();
        if trimmed.is_empty() && !options.amend {
            return Err(GitError::EmptyCommitMessage);
        }
        if options.all {
            self.stage_all()?;
        }
        let mut args: Vec<&str> = vec!["commit"];
        if options.amend {
            args.push("--amend");
        }
        if options.empty {
            args.push("--allow-empty");
        }
        if options.no_verify {
            args.push("--no-verify");
        }
        if options.signoff {
            args.push("--signoff");
        }
        if trimmed.is_empty() {
            args.push("--no-edit");
        } else {
            args.push("-m");
            args.push(trimmed);
        }
        let stdout = self.run_git(&args)?;
        Ok(String::from_utf8_lossy(&stdout).trim().to_owned())
    }

    /// Finishes an in-progress merge with the default merge commit message (`git commit --no-edit`).
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if committing the merge fails.
    pub fn continue_merge(&self) -> Result<String, GitError> {
        let stdout = self.run_git(&["commit", "--no-edit"])?;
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

    /// Reads the effective global/system Git commit identity outside any repository.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if invoking `git config` fails at the OS level.
    pub fn global_identity() -> Result<GitIdentity, GitError> {
        global_identity_with_file(None)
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
            return Err(GitError::custom(
                "config",
                "user.name and user.email must not be empty",
                GitErrorCode::NoUserNameConfigured,
            ));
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
            return Err(GitError::custom(
                "show",
                "empty revision",
                GitErrorCode::Unknown,
            ));
        }
        let stdout = self.run_git(&[
            "show",
            "--no-color",
            "--format=",
            "--patch",
            "--no-ext-diff",
            "--find-renames",
            trimmed,
        ])?;
        Ok(String::from_utf8_lossy(&stdout).into_owned())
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

/// Reads `user.name` and `user.email` using `git config --get`, optionally scoped to a specific
/// config file (used in tests so global user configuration is not touched).
fn global_identity_with_file(
    config_file: Option<&std::path::Path>,
) -> Result<GitIdentity, GitError> {
    Ok(GitIdentity {
        name: read_global_config_value("user.name", config_file)?,
        email: read_global_config_value("user.email", config_file)?,
    })
}

fn read_global_config_value(
    key: &str,
    config_file: Option<&std::path::Path>,
) -> Result<String, GitError> {
    if let Some(path) = config_file {
        return read_git_config(&["config", "--file"], Some(path), key);
    }
    let global = read_git_config(&["config", "--global"], None, key)?;
    if !global.is_empty() {
        return Ok(global);
    }
    read_git_config(&["config", "--system"], None, key)
}

fn read_git_config(
    args: &[&str],
    file: Option<&std::path::Path>,
    key: &str,
) -> Result<String, GitError> {
    let mut command = super::new_git_command();
    command.args(args);
    if let Some(path) = file {
        command.arg(path);
    }
    command.args(["--get", key]);
    let output = super::git_output(command)?;
    if !output.status.success() {
        return Ok(String::new());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fs;

    use tempfile::tempdir;

    use super::global_identity_with_file;

    #[test]
    fn reads_global_identity_from_config_file() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let cfg = dir.path().join("gitconfig");
        fs::write(
            &cfg,
            "[user]\n\tname = Ada Lovelace\n\temail = ada@example.com\n",
        )?;
        let identity = global_identity_with_file(Some(&cfg))?;
        assert_eq!(identity.name, "Ada Lovelace");
        assert_eq!(identity.email, "ada@example.com");
        assert!(identity.is_complete());
        Ok(())
    }

    #[test]
    fn missing_keys_yield_empty_identity() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let cfg = dir.path().join("empty.gitconfig");
        fs::write(&cfg, "")?;
        let identity = global_identity_with_file(Some(&cfg))?;
        assert_eq!(identity.name, "");
        assert_eq!(identity.email, "");
        assert!(!identity.is_complete());
        Ok(())
    }
}
