//! Watched `git` processes for network operations: cancellation, a stall timeout, and cleanup of
//! the whole process group (`git` plus helpers such as `ssh` or credential helpers).

use std::io::{ErrorKind, Read};
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use tracing::{debug, warn};

use super::GitRepo;
use crate::{GitError, GitErrorCode};

/// How long a network operation may print nothing before it is stopped.
///
/// With `--progress`, `git fetch`, `pull`, and `push` report every transfer step, so a transfer
/// that keeps moving is never cut off; only a connection that stopped answering hits this limit.
pub const NETWORK_STALL_TIMEOUT: Duration = Duration::from_secs(120);

/// How long a network operation may print nothing while a Git hook or Git LFS may run during it.
///
/// Hooks and LFS transfers can legitimately print nothing for minutes. A transfer that keeps
/// printing progress is never cut off, however long it takes.
pub const NETWORK_TOTAL_TIMEOUT: Duration = Duration::from_mins(10);

/// Hooks that can run during `git push` without printing anything.
const PUSH_HOOKS: &[&str] = &["pre-push", "reference-transaction"];

/// Hooks that can run during `git pull` (merge or rebase plus checkout) without printing anything.
const PULL_HOOKS: &[&str] = &[
    "pre-merge-commit",
    "prepare-commit-msg",
    "commit-msg",
    "post-commit",
    "post-merge",
    "pre-rebase",
    "post-rewrite",
    "post-checkout",
    "reference-transaction",
];

/// Hooks that can run during `git fetch` without printing anything.
const FETCH_HOOKS: &[&str] = &["reference-transaction"];

/// Labels of the progress lines Git prints with `--progress`.
const PROGRESS_LABELS: &[&str] = &[
    "Enumerating objects",
    "Counting objects",
    "Compressing objects",
    "Writing objects",
    "Receiving objects",
    "Unpacking objects",
    "Resolving deltas",
    "Checking connectivity",
    "Checking objects",
    "Updating files",
    "Finding sources",
    "Filtering content",
];

/// How often the watcher checks the child, the cancel flag, and the timeouts.
const POLL_INTERVAL: Duration = Duration::from_millis(50);

/// How long `git` gets after `SIGTERM` to remove its lock files before the group is killed.
#[cfg(unix)]
const TERMINATE_GRACE: Duration = Duration::from_secs(2);

/// Shared flag that stops a running network Git operation from another thread.
///
/// Clones share the same flag. Cancelling is permanent for the token.
#[derive(Debug, Clone, Default)]
pub struct GitCancelToken(Arc<AtomicBool>);

impl GitCancelToken {
    /// Creates a token that is not cancelled yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Requests cancellation; the running `git` process (and its children) is stopped.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    /// Returns `true` once [`Self::cancel`] was called on this token or one of its clones.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// Limits applied while a watched `git` process runs.
#[derive(Debug, Clone, Copy, Default)]
struct Watch<'a> {
    cancel: Option<&'a GitCancelToken>,
    /// Stop when nothing was printed for this long.
    stall_timeout: Option<Duration>,
    /// Stop after this much wall-clock time, output or not.
    total_timeout: Option<Duration>,
    /// A Git hook or Git LFS may run without printing anything during the operation.
    silent_steps: bool,
}

/// Why a watched process was stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stop {
    Cancelled,
    Stalled(Duration),
    TimedOut(Duration),
}

impl Watch<'_> {
    /// Decides whether to stop, given the time since start and since the last output.
    fn stop_reason(&self, elapsed: Duration, since_output: Duration) -> Option<Stop> {
        if self.cancel.is_some_and(GitCancelToken::is_cancelled) {
            return Some(Stop::Cancelled);
        }
        if let Some(limit) = self.total_timeout
            && elapsed >= limit
        {
            return Some(Stop::TimedOut(limit));
        }
        if let Some(limit) = self.stall_timeout
            && since_output >= limit
        {
            return Some(Stop::Stalled(limit));
        }
        None
    }
}

impl Stop {
    fn into_error(self, args: &[&str], watch: &Watch<'_>) -> GitError {
        let subcommand = args.first().copied().unwrap_or("git");
        match self {
            Self::Cancelled => GitError::custom(subcommand, "Cancelled.", GitErrorCode::Cancelled),
            Self::Stalled(limit) => {
                let hint = if watch.silent_steps {
                    "Check your network connection, VPN, or SSH setup, and any Git hooks or Git \
                     LFS transfers that run during this operation."
                } else {
                    "Check your network connection, VPN, or SSH setup and try again."
                };
                GitError::custom(
                    subcommand,
                    format!(
                        "No progress for {}, so it was stopped. {hint}",
                        describe_duration(limit)
                    ),
                    GitErrorCode::NetworkTimeout,
                )
            }
            Self::TimedOut(limit) => GitError::command_failed(
                args,
                String::new(),
                format!("git command timed out after {}s", limit.as_secs()),
            ),
        }
    }
}

impl GitRepo {
    /// Runs a network command (`fetch`, `pull`, `push`) that the cancel token can stop and that
    /// stops by itself when it prints nothing for the stall timeout.
    ///
    /// Adds `--progress` so Git reports transfer progress without a terminal. Lock contention is
    /// retried like [`Self::run_git`].
    pub(super) fn run_git_network(&self, args: &[&str]) -> Result<Vec<u8>, GitError> {
        let mut with_progress = Vec::with_capacity(args.len() + 1);
        with_progress.extend(args.first().copied());
        with_progress.push("--progress");
        with_progress.extend(args.iter().skip(1).copied());
        let watch = self.network_watch(args.first().copied().unwrap_or_default());
        self.retry_on_lock(&with_progress, || {
            self.run_git_watched(&with_progress, watch)
        })
    }

    /// Picks the limits for a network `subcommand`: the stall timeout while every step reports
    /// progress, otherwise (hooks or Git LFS may run silently) the longer
    /// [`NETWORK_TOTAL_TIMEOUT`] since the last output. Neither caps the total run time.
    fn network_watch(&self, subcommand: &str) -> Watch<'_> {
        let silent_steps = match subcommand {
            "push" => self.has_hook(PUSH_HOOKS),
            "pull" => self.has_hook(PULL_HOOKS) || self.uses_lfs(),
            "fetch" => self.has_hook(FETCH_HOOKS),
            _ => false,
        };
        let stall_timeout = if silent_steps {
            self.stall_timeout.max(NETWORK_TOTAL_TIMEOUT)
        } else {
            self.stall_timeout
        };
        Watch {
            cancel: self.cancel.as_ref(),
            stall_timeout: Some(stall_timeout),
            total_timeout: None,
            silent_steps,
        }
    }

    /// Returns `true` when any of the `names` hooks exists in the repository's hooks directory
    /// (respecting `core.hooksPath` and linked worktrees).
    fn has_hook(&self, names: &[&str]) -> bool {
        if creso_ssh::is_remote(&self.root) {
            // Assume hooks on a host: they then get the longer silent-step allowance.
            return true;
        }
        self.git_path("hooks")
            .is_some_and(|dir| names.iter().any(|name| dir.join(name).is_file()))
    }

    /// Returns `true` when the repository uses Git LFS (it has a `.git/lfs` store), whose
    /// downloads during checkout print no progress without a terminal.
    fn uses_lfs(&self) -> bool {
        if creso_ssh::is_remote(&self.root) {
            return true;
        }
        self.git_path("lfs").is_some_and(|dir| dir.is_dir())
    }

    /// Resolves `git rev-parse --git-path <name>` to an absolute path.
    fn git_path(&self, name: &str) -> Option<PathBuf> {
        let output = self.run_git_once(&["rev-parse", "--git-path", name]).ok()?;
        let raw = String::from_utf8_lossy(&output);
        Some(self.root.join(raw.trim()))
    }

    /// Runs a Git command with a hard wall-clock timeout, stopping it (and its children) if it
    /// takes longer.
    ///
    /// Used by periodic background fetches so an unreachable remote can never stall user Git
    /// actions indefinitely.
    pub(super) fn run_git_with_timeout(
        &self,
        args: &[&str],
        timeout: Duration,
    ) -> Result<Vec<u8>, GitError> {
        let watch = Watch {
            total_timeout: Some(timeout),
            ..Watch::default()
        };
        self.run_git_watched(args, watch)
    }

    fn run_git_watched(&self, args: &[&str], watch: Watch<'_>) -> Result<Vec<u8>, GitError> {
        if watch.cancel.is_some_and(GitCancelToken::is_cancelled) {
            return Err(Stop::Cancelled.into_error(args, &watch));
        }
        debug!(repo = %self.root.display(), ?args, ?watch, "Executing git (watched)");
        let mut command = self.base_command(args)?;
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // Own process group, so stopping it also reaches `ssh` and other helpers Git started.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut *command, 0);
        let mut child = command.spawn()?;

        let start = Instant::now();
        let last_output = Arc::new(AtomicU64::new(0));
        let stdout = child
            .stdout
            .take()
            .map(|pipe| spawn_reader(pipe, start, Arc::clone(&last_output)));
        let stderr = child
            .stderr
            .take()
            .map(|pipe| spawn_reader(pipe, start, Arc::clone(&last_output)));

        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {}
                Err(err) => {
                    terminate(&mut child);
                    return Err(err.into());
                }
            }
            let elapsed = start.elapsed();
            let since_output =
                elapsed.saturating_sub(Duration::from_millis(last_output.load(Ordering::Relaxed)));
            if let Some(stop) = watch.stop_reason(elapsed, since_output) {
                warn!(repo = %self.root.display(), ?args, ?stop, "Stopping git process group");
                terminate(&mut child);
                // The readers are not joined: a helper that left the group could keep the pipes
                // open forever. They end on their own once the pipes close.
                return Err(stop.into_error(args, &watch));
            }
            thread::sleep(POLL_INTERVAL);
        };
        command.note_exit(status);

        let stdout = stdout.and_then(|h| h.join().ok()).unwrap_or_default();
        let stderr = stderr.and_then(|h| h.join().ok()).unwrap_or_default();
        if !status.success() {
            let stdout = String::from_utf8_lossy(&stdout).trim().to_owned();
            let stderr = strip_progress(&String::from_utf8_lossy(&stderr));
            return Err(GitError::command_failed(args, stdout, stderr));
        }
        Ok(stdout)
    }
}

/// Collects a pipe and records when it last produced output (milliseconds since `start`).
fn spawn_reader(
    mut pipe: impl Read + Send + 'static,
    start: Instant,
    last_output: Arc<AtomicU64>,
) -> JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut collected = Vec::new();
        let mut chunk = [0_u8; 8192];
        loop {
            match pipe.read(&mut chunk) {
                Ok(0) => break,
                Ok(read) => {
                    collected.extend_from_slice(chunk.get(..read).unwrap_or_default());
                    let elapsed = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
                    last_output.store(elapsed, Ordering::Relaxed);
                }
                Err(err) if err.kind() == ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        collected
    })
}

/// Stops `child` and every process in its group, giving Git a moment to remove its lock files.
fn terminate(child: &mut Child) {
    #[cfg(unix)]
    {
        use rustix::process::{Pid, Signal, kill_process_group};

        if let Some(group) = i32::try_from(child.id()).ok().and_then(Pid::from_raw) {
            // Git removes `index.lock` and other lock files when it gets SIGTERM.
            let _ = kill_process_group(group, Signal::TERM);
            let deadline = Instant::now() + TERMINATE_GRACE;
            while Instant::now() < deadline {
                if matches!(child.try_wait(), Ok(Some(_))) {
                    break;
                }
                thread::sleep(POLL_INTERVAL);
            }
            // Helpers may ignore SIGTERM or outlive Git; sweep whatever is left of the group.
            let _ = kill_process_group(group, Signal::KILL);
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Removes transfer progress lines (`Receiving objects: 42% (…)`) from captured `stderr`, so error
/// messages only show what Git reported besides progress.
fn strip_progress(stderr: &str) -> String {
    let kept: Vec<&str> = stderr
        .split('\n')
        .map(|line| {
            // Keep the final state of a `\r`-updated progress line; tolerate CRLF line ends.
            let line = line.trim_end_matches('\r');
            line.rsplit('\r').next().unwrap_or(line).trim_end()
        })
        .filter(|line| !line.is_empty() && !is_progress_line(line))
        .collect();
    kept.join("\n").trim().to_owned()
}

/// `Counting objects: 100% (3/3), done.` or `remote: Enumerating objects: 5, done.`
fn is_progress_line(line: &str) -> bool {
    let line = line.strip_prefix("remote: ").unwrap_or(line);
    let Some((label, rest)) = line.split_once(": ") else {
        return false;
    };
    PROGRESS_LABELS.contains(&label) && rest.trim_start().starts_with(|c: char| c.is_ascii_digit())
}

/// `2 minutes`, `45 seconds`, `300 ms`.
fn describe_duration(duration: Duration) -> String {
    let secs = duration.as_secs();
    match secs {
        0 => format!("{} ms", duration.as_millis()),
        1 => String::from("1 second"),
        60 => String::from("1 minute"),
        s if s % 60 == 0 => format!("{} minutes", s / 60),
        s => format!("{s} seconds"),
    }
}

#[cfg(test)]
mod tests;
