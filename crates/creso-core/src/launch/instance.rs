//! One running CresoEdit per user session.
//!
//! The first process takes a lock file and listens on a Unix socket next to it. A later
//! `cresoedit` (a second start, or a file opened from the file manager) finds the lock taken,
//! sends its [`LaunchRequest`] to the socket and exits. The lock is released by the system when
//! the process ends, so a crash leaves nothing behind that blocks the next start.

use std::fs::{self, File, OpenOptions, Permissions, TryLockError};
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use thiserror::Error;
use tracing::debug;

use super::LaunchRequest;

const LOCK_NAME: &str = "instance.lock";
const SOCKET_NAME: &str = "instance.sock";
/// First line of a request. A different version is ignored by the listener.
const HEADER: &[u8] = b"cresoedit-launch 1\n";
/// Answer of the listener once it took over a request.
const ACK: &[u8] = b"ok";
/// Upper bound for one request; a command line is far smaller.
const MAX_REQUEST_BYTES: u64 = 1 << 20;
/// The first instance binds its socket right after taking the lock: wait this long for it.
const CONNECT_ATTEMPTS: u32 = 40;
const CONNECT_PAUSE: Duration = Duration::from_millis(50);
const IO_TIMEOUT: Duration = Duration::from_secs(3);

/// Why a launch could not be coordinated with other instances.
#[derive(Debug, Error)]
pub enum InstanceError {
    /// The lock file or the socket could not be used.
    #[error("instance socket: {0}")]
    Io(#[from] io::Error),
    /// Another instance holds the lock but did not take over the request.
    #[error("the running instance did not answer")]
    NoAnswer,
}

/// The outcome of [`claim`].
#[derive(Debug)]
pub enum Claim {
    /// This process is the instance. It should serve later launches with the listener.
    Primary(InstanceListener),
    /// Another instance took over the request. This process has nothing left to do.
    Forwarded,
}

/// The socket of the running instance, and the lock that marks it as running.
#[derive(Debug)]
pub struct InstanceListener {
    listener: UnixListener,
    lock: File,
}

/// Makes this process the instance for `dir`, or hands `request` to the one that is.
///
/// `dir` holds the lock file and the socket. It is created for this user only.
///
/// # Errors
/// When `dir`, the lock file or the socket cannot be used, or the other instance does not answer.
/// The caller can then run on its own: nothing is shared with the other process.
pub fn claim(dir: &Path, request: &LaunchRequest) -> Result<Claim, InstanceError> {
    fs::create_dir_all(dir)?;
    fs::set_permissions(dir, Permissions::from_mode(0o700))?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(LOCK_NAME))?;
    let socket = dir.join(SOCKET_NAME);
    match lock.try_lock() {
        Ok(()) => {
            // A socket file here was left by an instance that no longer runs.
            match fs::remove_file(&socket) {
                Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err.into()),
                _ => {}
            }
            let listener = UnixListener::bind(&socket)?;
            Ok(Claim::Primary(InstanceListener { listener, lock }))
        }
        Err(TryLockError::WouldBlock) => {
            forward(&socket, request)?;
            Ok(Claim::Forwarded)
        }
        Err(TryLockError::Error(err)) => Err(err.into()),
    }
}

impl InstanceListener {
    /// Calls `handler` on a background thread for every launch that is handed over, for as long
    /// as the process runs. The thread sleeps until a launch arrives.
    ///
    /// # Errors
    /// When the thread cannot be started.
    pub fn serve<F>(self, mut handler: F) -> io::Result<()>
    where
        F: FnMut(LaunchRequest) + Send + 'static,
    {
        thread::Builder::new()
            .name(String::from("cresoedit-instance"))
            .spawn(move || {
                let Self { listener, lock } = self;
                for stream in &listener {
                    match stream.and_then(|mut stream| receive(&mut stream)) {
                        Ok(Some(request)) => handler(request),
                        Ok(None) => debug!("Ignored an unknown launch request"),
                        Err(err) => {
                            debug!(?err, "Could not read a launch request");
                            // Keeps a failing `accept` from spinning.
                            thread::sleep(CONNECT_PAUSE);
                        }
                    }
                }
                drop(lock);
            })
            .map(drop)
    }
}

/// Sends `request` to the instance behind `socket` and waits until it took over.
fn forward(socket: &Path, request: &LaunchRequest) -> Result<(), InstanceError> {
    let mut stream = connect(socket)?;
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    stream.write_all(&encode(request))?;
    stream.shutdown(Shutdown::Write)?;
    let mut answer = Vec::with_capacity(ACK.len());
    stream.take(ACK.len() as u64).read_to_end(&mut answer)?;
    if answer == ACK {
        Ok(())
    } else {
        Err(InstanceError::NoAnswer)
    }
}

fn connect(socket: &Path) -> io::Result<UnixStream> {
    let mut attempt = 1;
    loop {
        match UnixStream::connect(socket) {
            Ok(stream) => return Ok(stream),
            Err(err) if attempt >= CONNECT_ATTEMPTS => return Err(err),
            Err(_) => {
                attempt += 1;
                thread::sleep(CONNECT_PAUSE);
            }
        }
    }
}

/// Reads one request and confirms it. `None` when the sender speaks another version.
fn receive(stream: &mut UnixStream) -> io::Result<Option<LaunchRequest>> {
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    let mut bytes = Vec::new();
    stream.take(MAX_REQUEST_BYTES).read_to_end(&mut bytes)?;
    let request = decode(&bytes);
    if request.is_some() {
        stream.write_all(ACK)?;
    }
    Ok(request)
}

/// The header line, then every path followed by a NUL byte.
fn encode(request: &LaunchRequest) -> Vec<u8> {
    let mut bytes = HEADER.to_vec();
    for path in &request.paths {
        bytes.extend_from_slice(path.as_os_str().as_bytes());
        bytes.push(0);
    }
    bytes
}

/// The request in `bytes`. `None` for another version or a path that is not absolute.
fn decode(bytes: &[u8]) -> Option<LaunchRequest> {
    let body = bytes.strip_prefix(HEADER)?;
    let body = if body.is_empty() {
        body
    } else {
        body.strip_suffix(&[0])?
    };
    let paths = if body.is_empty() {
        Vec::new()
    } else {
        body.split(|byte| *byte == 0)
            .map(|path| {
                let path = PathBuf::from(std::ffi::OsString::from_vec(path.to_vec()));
                path.is_absolute().then_some(path)
            })
            .collect::<Option<Vec<_>>>()?
    };
    Some(LaunchRequest { paths })
}

#[cfg(test)]
mod tests;
