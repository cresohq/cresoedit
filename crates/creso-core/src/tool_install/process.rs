//! Running the installer process until it exits, times out, or is cancelled.
//!
//! On Unix the installer leads its own process group, so stopping it also stops the helpers it
//! started (Homebrew runs `curl`, `git`, and Ruby children). A stop asks the group to end with
//! `SIGTERM` (Homebrew and rustup clean up their locks and partial downloads), then kills what
//! is left with `SIGKILL` after a short grace period. Windows has no such groups: a stop there
//! ends the installer and everything it started at once.

use std::io::{self, Read as _, Seek as _};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Longest pause between two checks for an exit or a cancel.
const POLL_MAX: Duration = Duration::from_millis(50);
/// How long a stopped installer may take to clean up before it is killed.
const STOP_GRACE: Duration = Duration::from_secs(3);

/// Stops a running install from another thread. Clones share the same flag.
#[derive(Clone, Debug, Default)]
pub struct InstallCancel(Arc<AtomicBool>);

impl InstallCancel {
    /// A handle that has not been cancelled.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Asks the install to stop. The installer is stopped within a moment; the install then
    /// ends with [`super::InstallError::Cancelled`].
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    /// Whether [`Self::cancel`] was called.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// How the installer process ended.
#[derive(Debug)]
pub(super) enum Ended {
    /// It exited on its own.
    Exited(ExitStatus),
    /// It ran past the time limit and was stopped.
    TimedOut,
    /// The install was cancelled and the installer was stopped.
    Cancelled,
}

/// Lets the installer lead its own process group (Unix), so [`wait`] can stop its helpers too.
#[cfg(unix)]
pub(super) fn own_group(command: &mut Command) {
    std::os::unix::process::CommandExt::process_group(command, 0);
}

/// What `command` prints, when it succeeds within `timeout`. It gets no input and is stopped with
/// the processes it started once the time is up. Blocking.
///
/// # Errors
///
/// Fails when the program cannot be started, reports a failure, or takes too long.
pub fn read_output(command: &mut Command, timeout: Duration) -> io::Result<Vec<u8>> {
    // A file, not a pipe: a helper that keeps running would hold a pipe open.
    let mut stdout = tempfile::tempfile()?;
    crate::child_env::sanitize(command);
    crate::child_env::hide_console(command);
    command
        .stdin(Stdio::null())
        .stdout(stdout.try_clone()?)
        .stderr(Stdio::null());
    #[cfg(unix)]
    own_group(command);
    let mut child = command.spawn()?;
    match wait(&mut child, timeout, &InstallCancel::new())? {
        Ended::Exited(status) if status.success() => {
            stdout.rewind()?;
            let mut bytes = Vec::new();
            stdout.read_to_end(&mut bytes)?;
            Ok(bytes)
        }
        Ended::Exited(status) => Err(io::Error::other(format!("it ended with {status}"))),
        Ended::TimedOut | Ended::Cancelled => Err(io::ErrorKind::TimedOut.into()),
    }
}

/// Waits for `child` to exit, stopping it (and its process group) once `timeout` passed or
/// `cancel` was cancelled. Returns only after the child has been reaped.
///
/// # Errors
///
/// Fails when the child's state cannot be read.
pub(super) fn wait(
    child: &mut Child,
    timeout: Duration,
    cancel: &InstallCancel,
) -> io::Result<Ended> {
    let deadline = Instant::now() + timeout;
    let mut pause = Duration::from_millis(1);
    loop {
        if has_exited(child)? {
            return child.wait().map(Ended::Exited);
        }
        if cancel.is_cancelled() {
            stop(child)?;
            return Ok(Ended::Cancelled);
        }
        let now = Instant::now();
        if now >= deadline {
            stop(child)?;
            return Ok(Ended::TimedOut);
        }
        std::thread::sleep(pause.min(deadline - now));
        pause = (pause * 2).min(POLL_MAX);
    }
}

/// Asks `child` and its group to end, kills them after [`STOP_GRACE`], and reaps `child`.
fn stop(child: &mut Child) -> io::Result<()> {
    // Without process groups there is no gentle stop to wait for.
    if cfg!(unix) {
        signal_group(child, Signal::Terminate);
        let deadline = Instant::now() + STOP_GRACE;
        while !has_exited(child)? && Instant::now() < deadline {
            std::thread::sleep(POLL_MAX);
        }
    }
    // Also when the leader is gone: helpers that ignored the request are still in the group.
    signal_group(child, Signal::Kill);
    let _ = child.kill();
    child.wait().map(|_| ())
}

#[derive(Clone, Copy)]
enum Signal {
    Terminate,
    Kill,
}

/// Whether `child` has exited, without reaping it: while it is not reaped, its pid (the id of
/// its process group) cannot belong to another process, so signaling the group stays safe.
#[cfg(unix)]
fn has_exited(child: &Child) -> io::Result<bool> {
    use rustix::process::{Pid, WaitId, WaitIdOptions, waitid};
    let options = WaitIdOptions::EXITED | WaitIdOptions::NOWAIT | WaitIdOptions::NOHANG;
    waitid(WaitId::Pid(Pid::from_child(child)), options)
        .map(|status| status.is_some())
        .map_err(io::Error::from)
}

#[cfg(not(unix))]
fn has_exited(child: &mut Child) -> io::Result<bool> {
    child.try_wait().map(|status| status.is_some())
}

/// Sends `signal` to the process group `child` leads (not yet reaped, see [`has_exited`]).
#[cfg(unix)]
fn signal_group(child: &Child, signal: Signal) {
    use rustix::process::{Pid, kill_process_group};
    let signal = match signal {
        Signal::Terminate => rustix::process::Signal::TERM,
        Signal::Kill => rustix::process::Signal::KILL,
    };
    let _ = kill_process_group(Pid::from_child(child), signal);
}

/// Without process groups there is only the hard stop: of the installer with its helpers on
/// Windows, of the installer alone elsewhere.
#[cfg(not(unix))]
fn signal_group(child: &mut Child, signal: Signal) {
    if matches!(signal, Signal::Kill) {
        #[cfg(windows)]
        crate::process_tree::end(child);
        let _ = child.kill();
    }
}
