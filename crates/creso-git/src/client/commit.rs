use super::GitRepo;
use crate::parser::parse_log_graph;
use crate::{CommitNode, CommitOptions, GitError, GitErrorCode, GitIdentity};

const SCISSORS: &[u8] = b"------------------------ >8 ------------------------";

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

    /// Finishes an in-progress merge with the default merge commit message.
    ///
    /// Git adds the conflicted files to that message as comments and only strips them for a
    /// message edited in an editor. They are left out here; other lines starting with `#` (an
    /// issue number, for example) stay.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if committing the merge fails.
    pub fn continue_merge(&self) -> Result<String, GitError> {
        let prepared = self
            .git_dir_path("MERGE_MSG")
            .and_then(|path| super::remote::read_file(&path).ok())
            .unwrap_or_default();
        let stdout = match without_conflict_list(&prepared) {
            Some(message) => {
                let args = ["commit", "--cleanup=whitespace", "-F", "-"];
                self.retry_on_lock(&args, || self.run_git_stdin(&args, message))?
            }
            None => self.run_git(&["commit", "--no-edit"])?,
        };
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
    /// With `allow_if_pushed`, the commit is only removed locally: it stays on the remote, and
    /// the branch ends up one commit behind its upstream.
    ///
    /// # Errors
    ///
    /// Returns [`GitError::NothingToUndo`] without commits, [`GitError::CannotUndoRootCommit`]
    /// for the repository's first commit, or another [`GitError`] when undo is refused or
    /// `git reset` fails.
    pub fn undo_last_commit(&self, allow_if_pushed: bool) -> Result<String, GitError> {
        let message = self.head_commit_message()?;
        if !allow_if_pushed && self.status()?.head_is_pushed() {
            return Err(GitError::CommitAlreadyPushed);
        }
        if !self.head_has_parent()? {
            return Err(GitError::CannotUndoRootCommit);
        }
        self.run_git(&["reset", "--soft", "HEAD~1"])?;
        Ok(message)
    }

    /// `true` when `HEAD` has a parent commit (it is not the repository's root commit).
    fn head_has_parent(&self) -> Result<bool, GitError> {
        match self.run_git(&["rev-parse", "--verify", "--quiet", "HEAD^"]) {
            Ok(_) => Ok(true),
            Err(GitError::CommandFailed { .. }) => Ok(false),
            Err(other) => Err(other),
        }
    }

    /// Reads the effective commit identity (`user.name` / `user.email`) for this repo.
    ///
    /// # Errors
    ///
    /// Returns [`GitError`] if invoking `git config` fails at the OS level.
    pub fn identity(&self) -> Result<GitIdentity, GitError> {
        let mut command = super::new_git_command();
        command.arg("-C").arg(&self.root).args([
            "config",
            "--null",
            "--get-regexp",
            r"^user\.(name|email)$",
        ]);
        let output = super::git_output(command)?;
        // Git exits with 1 when neither is set.
        if !output.status.success() {
            return Ok(GitIdentity::default());
        }
        Ok(parse_identity_z(&output.stdout))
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
        if !allow_if_pushed && self.status()?.head_is_pushed() {
            return Err(GitError::CommitAlreadyPushedAmend);
        }
        let stdout = match message.map(str::trim).filter(|m| !m.is_empty()) {
            Some(msg) => self.run_git(&["commit", "--amend", "-m", msg])?,
            None => self.run_git(&["commit", "--amend", "--no-edit"])?,
        };
        Ok(String::from_utf8_lossy(&stdout).trim().to_owned())
    }
}

/// The merge message before the list of conflicted files Git appended to it, or `None` when it
/// has no such list.
///
/// The list ends the message: `# Conflicts:` and one `#\t<path>` line per file, with
/// `core.commentChar` in place of `#`.
fn without_conflict_list(message: &[u8]) -> Option<&[u8]> {
    let mut rest = message.trim_ascii_end();
    let mut comment: Option<&[u8]> = None;
    loop {
        let start = rest
            .iter()
            .rposition(|&byte| byte == b'\n')
            .map_or(0, |newline| newline + 1);
        let (before, line) = rest.split_at_checked(start)?;
        if let Some(prefix) = comment
            && line.strip_prefix(prefix) == Some(b" Conflicts:")
        {
            return Some(before_scissors(before, prefix).trim_ascii_end());
        }
        let prefix = line.split(|&byte| byte == b'\t').next()?;
        let is_path = prefix.len() < line.len() && !prefix.is_empty();
        if !is_path || comment.is_some_and(|known| known != prefix) {
            return None;
        }
        comment = Some(prefix);
        rest = before.strip_suffix(b"\n")?;
    }
}

/// The part of `message` before the scissors line, which `commit.cleanup = scissors` puts above
/// the list of conflicted files.
fn before_scissors<'a>(message: &'a [u8], comment: &[u8]) -> &'a [u8] {
    let mut end = 0;
    for line in message.split_inclusive(|&byte| byte == b'\n') {
        if line
            .strip_prefix(comment)
            .is_some_and(|rest| rest.trim_ascii() == SCISSORS)
        {
            return message.get(..end).unwrap_or(message);
        }
        end += line.len();
    }
    message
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

/// Reads the NUL-separated `key\nvalue` pairs of `git config --null --get-regexp`. The last
/// value of a key wins, as for `git config --get`.
fn parse_identity_z(stdout: &[u8]) -> GitIdentity {
    let mut identity = GitIdentity::default();
    for entry in String::from_utf8_lossy(stdout).split('\0') {
        // A key without `=` in the config file has no value here.
        let (key, value) = entry.split_once('\n').unwrap_or((entry, ""));
        match key {
            "user.name" => value.trim().clone_into(&mut identity.name),
            "user.email" => value.trim().clone_into(&mut identity.email),
            _ => {}
        }
    }
    identity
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
mod tests;
