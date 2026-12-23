//! Safe, pure-Rust Git client wrapping the local `git` CLI with strict path safety.

mod blame;
mod branches;
mod commit;
mod history;
mod inside_repo;
mod merge;
mod numstat;
mod refs;
mod remote;
mod stash;
mod status;
mod targets;
pub use targets::TargetReview;
mod submodules;
mod sync;
mod watch;
mod worktree;
mod worktrees;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use tracing::{debug, warn};

use crate::{GitError, UntrustedRepository};

pub use refs::RefsOverview;
pub use watch::{GitCancelToken, NETWORK_STALL_TIMEOUT, NETWORK_TOTAL_TIMEOUT};

/// Maximum retry attempts for transient Git lock failures (`index.lock`, `cannot lock ref`).
///
/// Mirrors VS Code / Cursor's `Repository.retryRun` backoff (`50ms * i^2`, up to 10 retries).
const MAX_LOCK_RETRIES: u64 = 10;

fn literal_pathspec(rel_path: &str) -> String {
    // Keep an empty path invalid: the magic prefix alone matches all files.
    if rel_path.is_empty() {
        return String::new();
    }
    format!(":(literal){rel_path}")
}

/// Builds a `git` command with `AppImage` runtime variables stripped from its environment and
/// the common install folders appended to `PATH`, so hooks, Git LFS, `gpg`, and credential
/// helpers are found when CresoEdit was started from Finder or a desktop launcher.
fn new_git_command() -> Command {
    let mut command = creso_core::search_path::command("git");
    creso_core::child_env::sanitize(&mut command);
    creso_core::child_env::hide_console(&mut command);
    command
}

/// Runs a fully built `git` command without input, on the SSH host for remote repositories,
/// and collects its output.
fn git_output(command: Command) -> Result<std::process::Output, GitError> {
    Ok(remote::prepare(command)?.output_without_input()?)
}

/// Why `git rev-parse --show-toplevel` failed in `path`, from its untranslated error output.
fn discover_error(path: &Path, stderr: &str) -> GitError {
    if let Some(untrusted) = UntrustedRepository::from_stderr(path, stderr) {
        return GitError::Untrusted(untrusted);
    }
    let no_working_tree = ["not a git repository", "must be run in a work tree"];
    if no_working_tree.iter().any(|text| stderr.contains(text)) {
        return GitError::NotARepository(path.to_path_buf());
    }
    GitError::command_failed(&["rev-parse", "--show-toplevel"], "", stderr)
}

/// Handle to a discovered Git repository working tree.
#[derive(Debug, Clone)]
pub struct GitRepo {
    root: PathBuf,
    /// Cancels network operations (fetch, pull, push, sync, publish) started through this handle.
    cancel: Option<GitCancelToken>,
    /// How long a network operation may run without printing anything before it is stopped.
    stall_timeout: Duration,
    /// What the refs looked like when last read, see [`Self::refs_overview`].
    refs: refs::RefsCache,
    /// The last status, see [`Self::status_after_changes`].
    status_cache: status::StatusCache,
}

impl GitRepo {
    /// Discovers the enclosing Git repository root for `path`.
    ///
    /// # Errors
    ///
    /// Returns [`GitError::NotARepository`] if `path` is not inside a Git working tree,
    /// [`GitError::Untrusted`] if Git refuses the repository because of who owns the folder, and
    /// another error if Git could not look (a missing folder, a lost SSH connection).
    pub fn discover(path: &Path) -> Result<Self, GitError> {
        let mut command = new_git_command();
        command
            .arg("-C")
            .arg(path)
            // The reason for a refusal is read from the untranslated message.
            .env("LC_ALL", "C")
            .args(["rev-parse", "--show-toplevel"]);
        let output = git_output(command)?;

        if !output.status.success() {
            return Err(discover_error(
                path,
                &String::from_utf8_lossy(&output.stderr),
            ));
        }

        let raw = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        if raw.is_empty() {
            return Err(GitError::NotARepository(path.to_path_buf()));
        }
        // The host prints its own absolute path; keep the remote form.
        let canonical = if let Some(host) = creso_ssh::host_of(path) {
            creso_ssh::encode(host, &raw)
        } else {
            let root_path = PathBuf::from(raw);
            root_path.canonicalize().unwrap_or(root_path)
        };
        Ok(Self {
            root: canonical,
            cancel: None,
            stall_timeout: NETWORK_STALL_TIMEOUT,
            refs: refs::RefsCache::default(),
            status_cache: status::StatusCache::default(),
        })
    }

    /// Returns a handle whose network operations stop as soon as `token` is cancelled.
    ///
    /// Local operations (status, commit, stage, checkout, …) ignore the token.
    #[must_use]
    pub fn with_cancel_token(mut self, token: GitCancelToken) -> Self {
        self.cancel = Some(token);
        self
    }

    /// Overrides how long a network operation may go without output before it is stopped.
    ///
    /// Defaults to [`NETWORK_STALL_TIMEOUT`].
    #[cfg(all(test, unix))]
    #[must_use]
    pub(crate) const fn with_stall_timeout(mut self, timeout: Duration) -> Self {
        self.stall_timeout = timeout;
        self
    }

    /// Returns the canonical root directory of the repository.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Converts an absolute file path inside this repo into a Git-relative path.
    pub fn relative_path(&self, absolute: &Path) -> Option<String> {
        let canonical = if creso_ssh::is_remote(absolute) {
            absolute.to_path_buf()
        } else {
            absolute
                .canonicalize()
                .unwrap_or_else(|_| absolute.to_path_buf())
        };
        canonical.strip_prefix(&self.root).ok().map(git_path)
    }

    /// Runs a Git command inside `self.root` with automatic backoff retries on transient lock errors.
    fn run_git(&self, args: &[&str]) -> Result<Vec<u8>, GitError> {
        self.retry_on_lock(args, || self.run_git_once(args))
    }

    /// Retries `run` with backoff while it fails on a transient Git lock error.
    fn retry_on_lock(
        &self,
        args: &[&str],
        mut run: impl FnMut() -> Result<Vec<u8>, GitError>,
    ) -> Result<Vec<u8>, GitError> {
        let mut attempt: u64 = 0;
        loop {
            attempt += 1;
            match run() {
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

    /// Builds a `git` command for `self.root` that never waits on a terminal or an editor.
    ///
    /// For a repository on an SSH host, the command runs `git` there.
    fn base_command(&self, args: &[&str]) -> Result<remote::GitCommand, GitError> {
        let mut command = new_git_command();
        // Keep machine-readable tracking messages stable and never block waiting on a terminal.
        command
            .arg("-C")
            .arg(&self.root)
            .env("LC_ALL", "C")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_EDITOR", "true")
            // These process-wide overrides can reinterpret the pathspecs we pass explicitly.
            .env_remove("GIT_LITERAL_PATHSPECS")
            .env_remove("GIT_GLOB_PATHSPECS")
            .env_remove("GIT_NOGLOB_PATHSPECS")
            .env_remove("GIT_ICASE_PATHSPECS")
            .args(args);
        remote::prepare(command)
    }

    /// Runs a single Git invocation inside `self.root` without retries.
    fn run_git_once(&self, args: &[&str]) -> Result<Vec<u8>, GitError> {
        debug!(repo = %self.root.display(), ?args, "Executing git");
        let output = self.base_command(args)?.output_without_input()?;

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
        // Bound to a name: a remote command holds its connection slot until Git ends.
        let mut command = self.base_command(args)?;
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;

        if let Some(mut handle) = child.stdin.take() {
            handle.write_all(stdin)?;
        }

        let output = child.wait_with_output()?;
        command.note_exit(output.status);
        if !output.status.success() {
            let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            return Err(GitError::command_failed(args, stdout, stderr));
        }
        Ok(output.stdout)
    }

    /// Reads a single Git config value, returning an empty string when the key is unset.
    fn config_value(&self, key: &str) -> Result<String, GitError> {
        let mut command = new_git_command();
        command
            .arg("-C")
            .arg(&self.root)
            .args(["config", "--get", key]);
        let output = git_output(command)?;
        if !output.status.success() {
            return Ok(String::new());
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    }
}

/// A repo-relative path as Git writes it: components joined with `/`.
///
/// On Windows `Path` also splits at `\`, which Git pathspecs and its output never use, so
/// `src\lib.rs` becomes `src/lib.rs`. On Unix a backslash stays part of the file name.
fn git_path(rel: &Path) -> String {
    let mut out = String::new();
    for component in rel.components() {
        if !out.is_empty() {
            out.push('/');
        }
        out.push_str(&component.as_os_str().to_string_lossy());
    }
    out
}

#[cfg(test)]
mod discover_tests;
#[cfg(test)]
mod hook_path_tests;
#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests;
