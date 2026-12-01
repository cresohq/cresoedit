//! Safe, pure-Rust Git client wrapping the local `git` CLI with strict path safety.

mod blame;
mod branches;
mod commit;
mod merge;
mod stash;
mod status;
mod submodules;
mod sync;
mod worktree;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use tracing::{debug, warn};

use crate::GitError;

/// Maximum retry attempts for transient Git lock failures (`index.lock`, `cannot lock ref`).
///
/// Mirrors VS Code / Cursor's `Repository.retryRun` backoff (`50ms * i^2`, up to 10 retries).
const MAX_LOCK_RETRIES: u64 = 10;

/// Handle to a discovered Git repository working tree.
#[derive(Debug, Clone)]
pub struct GitRepo {
    root: PathBuf,
}

impl GitRepo {
    /// Discovers the enclosing Git repository root for `path`.
    ///
    /// # Errors
    ///
    /// Returns [`GitError::NotARepository`] if `path` is not inside a Git working tree.
    pub fn discover(path: &Path) -> Result<Self, GitError> {
        let output = Command::new("git")
            .arg("-C")
            .arg(path)
            .args(["rev-parse", "--show-toplevel"])
            .output()?;

        if !output.status.success() {
            return Err(GitError::NotARepository(path.to_path_buf()));
        }

        let raw = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        if raw.is_empty() {
            return Err(GitError::NotARepository(path.to_path_buf()));
        }
        let root_path = PathBuf::from(raw);
        let canonical = root_path.canonicalize().unwrap_or(root_path);
        Ok(Self { root: canonical })
    }

    /// Returns the canonical root directory of the repository.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Converts an absolute file path inside this repo into a Git-relative forward-slash path.
    pub fn relative_path(&self, absolute: &Path) -> Option<String> {
        let canonical = absolute
            .canonicalize()
            .unwrap_or_else(|_| absolute.to_path_buf());
        canonical
            .strip_prefix(&self.root)
            .ok()
            .map(|rel| rel.to_string_lossy().replace('\\', "/"))
    }

    /// Runs a Git command inside `self.root` with automatic backoff retries on transient lock errors.
    fn run_git(&self, args: &[&str]) -> Result<Vec<u8>, GitError> {
        let mut attempt: u64 = 0;
        loop {
            attempt += 1;
            match self.run_git_once(args) {
                Ok(stdout) => return Ok(stdout),
                Err(err) if attempt <= MAX_LOCK_RETRIES && err.is_retryable_lock() => {
                    let delay =
                        Duration::from_millis(attempt.saturating_mul(attempt).saturating_mul(50));
                    warn!(
                        repo = %self.root.display(),
                        ?args,
                        attempt,
                        delay_ms = delay.as_millis(),
                        code = ?err.code(),
                        "Git lock contention detected; retrying"
                    );
                    thread::sleep(delay);
                }
                Err(err) => return Err(err),
            }
        }
    }

    /// Runs a single Git invocation inside `self.root` without retries.
    fn run_git_once(&self, args: &[&str]) -> Result<Vec<u8>, GitError> {
        debug!(repo = %self.root.display(), ?args, "Executing git");
        // Keep machine-readable tracking messages stable and never require a terminal.
        let output = Command::new("git")
            .arg("-C")
            .arg(&self.root)
            .env("LC_ALL", "C")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_EDITOR", "true")
            .args(args)
            .output()?;

        if !output.status.success() {
            let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            return Err(GitError::command_failed(args, stdout, stderr));
        }

        Ok(output.stdout)
    }

    /// Runs a Git command with `stdin` piped as the process standard input.
    fn run_git_stdin(&self, args: &[&str], stdin: &[u8]) -> Result<Vec<u8>, GitError> {
        debug!(repo = %self.root.display(), ?args, "Executing git (stdin)");
        let mut child = Command::new("git")
            .arg("-C")
            .arg(&self.root)
            .env("LC_ALL", "C")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_EDITOR", "true")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;

        if let Some(mut handle) = child.stdin.take() {
            handle.write_all(stdin)?;
        }

        let output = child.wait_with_output()?;
        if !output.status.success() {
            let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            return Err(GitError::command_failed(args, stdout, stderr));
        }
        Ok(output.stdout)
    }

    /// Ensures `rel_path` resolves inside this repository and returns the absolute path.
    fn resolve_inside_repo(&self, rel_path: &str) -> Result<PathBuf, GitError> {
        let full = self.root.join(rel_path);
        let canonical_parent = full.parent().map_or_else(
            || self.root.clone(),
            |parent| {
                parent
                    .canonicalize()
                    .unwrap_or_else(|_| parent.to_path_buf())
            },
        );
        if !canonical_parent.starts_with(&self.root) {
            return Err(GitError::OutsideRepository(full));
        }
        Ok(full)
    }

    /// Reads a single Git config value, returning an empty string when the key is unset.
    fn config_value(&self, key: &str) -> Result<String, GitError> {
        let output = Command::new("git")
            .arg("-C")
            .arg(&self.root)
            .args(["config", "--get", key])
            .output()?;
        if !output.status.success() {
            return Ok(String::new());
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    }
}

#[cfg(test)]
mod tests;
