//! Hands the Remote Companion port over between CresoEdit processes.
//!
//! Several CresoEdit processes (editor windows, the standalone CLI) may have the Remote
//! Companion enabled for the same port. Exactly one of them serves it; the others stand by and
//! take over as soon as the serving one quits, crashes, or turns Remote off.
//!
//! The protocol uses three files per port in the `remote` folder of
//! [`creso_core::paths::app_state_dir`], next to the paired devices, so only processes that share
//! the same paired devices hand the port over to each other:
//!
//! - `server-<port>.lock`: an advisory exclusive lock held by the serving process for as long as
//!   it serves. The OS releases it when the process exits or crashes.
//! - `server-<port>.sock`: a Unix socket the serving process listens on (it never accepts).
//!   Standby processes connect to it and block on a read; the read returns as soon as the
//!   serving process closes the socket, on purpose or because it exited. Closing the standby's
//!   own end ends the wait at once, so turning Remote off leaves no thread behind.
//! - `server-<port>.gate`: a lock held only for the few microseconds it takes to claim the port
//!   lock and create or connect to the socket. It makes sure a standby never sees the port lock
//!   held without the socket existing yet.
//!
//! The waits are plain blocking OS calls on one dedicated thread: no polling and no timers. The
//! one exception is the short moment while a serving process goes away: the OS may close its
//! socket a moment before its lock, so a claim then finds the lock held without a socket and
//! retries after [`UNWATCHED_RETRY_DELAY`] for a few times (see [`standby_retry_delay`]).

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
#[cfg(unix)]
use std::io::Read;
#[cfg(unix)]
use std::net::Shutdown;
#[cfg(unix)]
use std::os::unix::fs::DirBuilderExt;
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use tracing::warn;

/// Delay between the quick bind retries after `AddrInUse` (covers a quick app restart).
pub const QUICK_BIND_RETRY_DELAY: Duration = Duration::from_millis(500);

/// Number of quick bind retries after `AddrInUse` before falling back to slow retries.
pub const MAX_QUICK_BIND_RETRIES: usize = 3;

/// Delay between retries while a program that is not CresoEdit holds the port.
pub const FOREIGN_PORT_RETRY_DELAY: Duration = Duration::from_mins(5);

/// Returns how long to wait before trying to start the server again after the start numbered
/// `attempt` (starting at `0`) failed, or `None` when it should not be retried on its own.
///
/// Only a port in use is retried: quickly at first, then every [`FOREIGN_PORT_RETRY_DELAY`]
/// for as long as Remote stays enabled.
#[must_use]
pub const fn bind_retry_delay(attempt: usize, addr_in_use: bool) -> Option<Duration> {
    if !addr_in_use {
        None
    } else if attempt < MAX_QUICK_BIND_RETRIES {
        Some(QUICK_BIND_RETRY_DELAY)
    } else {
        Some(FOREIGN_PORT_RETRY_DELAY)
    }
}

/// Delay between claims while the port lock is held but its holder has no socket to wait on.
pub const UNWATCHED_RETRY_DELAY: Duration = Duration::from_millis(100);

/// Number of quick claims while the holder has no socket, before falling back to slow retries.
pub const MAX_UNWATCHED_RETRIES: usize = 20;

/// Returns how long to wait before claiming the port again after the claim numbered `attempt`
/// found it held by a process that cannot be waited on.
///
/// That holder is usually going away (its socket is closed, its lock not yet), so the first
/// retries are quick. A holder that lasts (it could not create its socket) is retried every
/// [`FOREIGN_PORT_RETRY_DELAY`].
#[must_use]
pub const fn standby_retry_delay(attempt: usize) -> Duration {
    if attempt < MAX_UNWATCHED_RETRIES {
        UNWATCHED_RETRY_DELAY
    } else {
        FOREIGN_PORT_RETRY_DELAY
    }
}

/// Files that coordinate the hand-over of one port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandoverPaths {
    #[cfg(unix)]
    gate: PathBuf,
    lock: PathBuf,
    #[cfg(unix)]
    socket: PathBuf,
}

impl HandoverPaths {
    /// Paths for `port` inside `dir`.
    #[must_use]
    pub fn in_dir(dir: &Path, port: u16) -> Self {
        Self {
            #[cfg(unix)]
            gate: dir.join(format!("server-{port}.gate")),
            lock: dir.join(format!("server-{port}.lock")),
            #[cfg(unix)]
            socket: dir.join(format!("server-{port}.sock")),
        }
    }

    /// Paths for `port` next to the paired devices, shared by the editor and the CLI.
    #[must_use]
    pub fn for_port(port: u16) -> Self {
        Self::in_dir(&creso_core::paths::app_state_dir().join("remote"), port)
    }
}

/// Result of [`claim`].
#[derive(Debug)]
pub enum Claim {
    /// This process holds the port lock and may serve the port until the lease is dropped.
    Acquired(ServerLease),
    /// Another CresoEdit process serves the port.
    ///
    /// Holds what to wait on with [`Standby::spawn`], or `None` when the serving process has no
    /// hand-over socket (it is just going away, or it could not create one) and cannot be
    /// waited on: claim again after [`standby_retry_delay`].
    HeldByOther(Option<Waiter>),
}

/// A connection to the process serving a port, to wait on with [`Standby::spawn`].
#[derive(Debug)]
#[cfg(unix)]
pub struct Waiter(UnixStream);

/// Claims the port described by `paths`, or connects to the process that serves it.
///
/// Blocks only for as long as another process needs to claim or release the same port.
///
/// # Errors
///
/// Returns an error when the lock directory or files cannot be created or locked.
#[cfg(unix)]
pub fn claim(paths: &HandoverPaths) -> io::Result<Claim> {
    if let Some(dir) = paths.lock.parent() {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
    }
    let gate = lock_gate(&paths.gate)?;
    let lock = open_lock_file(&paths.lock)?;
    let claim = match lock.try_lock() {
        Ok(()) => {
            let _ = fs::remove_file(&paths.socket);
            let listener = UnixListener::bind(&paths.socket)
                .inspect_err(|err| {
                    warn!(
                        ?err,
                        "Remote Companion: no hand-over socket; others cannot wait"
                    );
                })
                .ok();
            Claim::Acquired(ServerLease {
                paths: paths.clone(),
                lock,
                listener,
            })
        }
        Err(TryLockError::WouldBlock) => {
            Claim::HeldByOther(UnixStream::connect(&paths.socket).ok().map(Waiter))
        }
        Err(TryLockError::Error(err)) => return Err(err),
    };
    drop(gate);
    Ok(claim)
}

/// A separate handle waiting for the current exclusive lease to end.
#[cfg(windows)]
#[derive(Debug)]
pub struct Waiter(File);

/// Claims the port using only the lock file in the application state directory.
///
/// # Errors
/// Returns filesystem and lock errors.
#[cfg(windows)]
pub fn claim(paths: &HandoverPaths) -> io::Result<Claim> {
    if let Some(dir) = paths.lock.parent() {
        fs::create_dir_all(dir)?;
    }
    let lock = open_lock_file(&paths.lock)?;
    match lock.try_lock() {
        Ok(()) => Ok(Claim::Acquired(ServerLease { lock })),
        Err(TryLockError::WouldBlock) => Ok(Claim::HeldByOther(Some(Waiter(lock)))),
        Err(TryLockError::Error(err)) => Err(err),
    }
}

fn open_lock_file(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
}

#[cfg(unix)]
fn lock_gate(path: &Path) -> io::Result<File> {
    let gate = open_lock_file(path)?;
    gate.lock()?;
    Ok(gate)
}

/// Proof that this process serves a port. Dropping it wakes every standby process.
#[derive(Debug)]
pub struct ServerLease {
    #[cfg(unix)]
    paths: HandoverPaths,
    lock: File,
    #[cfg(unix)]
    listener: Option<UnixListener>,
}

impl Drop for ServerLease {
    fn drop(&mut self) {
        // Under the gate, so a process claiming the port meanwhile sees a consistent state.
        #[cfg(unix)]
        let gate = lock_gate(&self.paths.gate)
            .inspect_err(|err| warn!(?err, "Remote Companion: could not lock the hand-over gate"))
            .ok();
        #[cfg(unix)]
        if self.listener.take().is_some() {
            let _ = fs::remove_file(&self.paths.socket);
        }
        if let Err(err) = self.lock.unlock() {
            warn!(?err, "Remote Companion: could not release the server lock");
        }
        #[cfg(unix)]
        drop(gate);
    }
}

/// A background thread waiting until the process serving a port releases it.
///
/// Dropping it ends the wait and joins the thread without calling the callback.
#[derive(Debug)]
pub struct Standby {
    #[cfg(unix)]
    stream: UnixStream,
    cancelled: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Standby {
    /// Waits on `waiter` (from [`Claim::HeldByOther`]) on a new thread and calls `on_release`
    /// there once the serving process has closed its socket. Claim the port again then: another
    /// standby process may have won it, or the serving process may still be releasing its lock.
    ///
    /// # Errors
    ///
    /// Returns an error when the stream cannot be cloned or the thread cannot be started.
    pub fn spawn(waiter: Waiter, on_release: impl FnOnce() + Send + 'static) -> io::Result<Self> {
        let Waiter(stream) = waiter;
        #[cfg(unix)]
        let shutdown_end = stream.try_clone()?;
        let cancelled = Arc::new(AtomicBool::new(false));
        let cancel_seen = Arc::clone(&cancelled);
        let thread = thread::Builder::new()
            .name(String::from("creso-remote-standby"))
            .spawn(move || {
                #[cfg(unix)]
                wait_for_close(stream);
                #[cfg(windows)]
                loop {
                    if cancel_seen.load(Ordering::Acquire) {
                        return;
                    }
                    match stream.try_lock_shared() {
                        Ok(()) => break,
                        Err(TryLockError::WouldBlock) => {
                            thread::park_timeout(UNWATCHED_RETRY_DELAY);
                        }
                        Err(TryLockError::Error(err)) => {
                            warn!(?err, "Remote Companion: retrying claim after wait error");
                            break;
                        }
                    }
                }
                #[cfg(windows)]
                drop(stream);
                if !cancel_seen.load(Ordering::Acquire) {
                    on_release();
                }
            })?;
        Ok(Self {
            #[cfg(unix)]
            stream: shutdown_end,
            cancelled,
            thread: Some(thread),
        })
    }
}

impl Drop for Standby {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        #[cfg(unix)]
        let _ = self.stream.shutdown(Shutdown::Both);
        if let Some(thread) = self.thread.take() {
            #[cfg(windows)]
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

/// Blocks until the other end of `stream` closes (or this end is shut down).
#[cfg(unix)]
fn wait_for_close(mut stream: UnixStream) {
    let mut buf = [0_u8; 64];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => return,
            Ok(_) => {}
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return,
        }
    }
}

#[cfg(test)]
mod tests;
