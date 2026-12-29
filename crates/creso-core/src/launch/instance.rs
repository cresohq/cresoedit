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

use super::{ChatLink, LaunchActivation, LaunchRequest};

const LOCK_NAME: &str = "instance.lock";
const SOCKET_NAME: &str = "instance.sock";
/// First line of a request: the activation tokens, then the paths. A version the listener does
/// not know is ignored without an answer.
const HEADER: &[u8] = b"cresoedit-launch 2\n";
/// First line of a request that shows a chat: like [`HEADER`], with the link before the paths.
const HEADER_CHAT: &[u8] = b"cresoedit-launch 3\n";
/// First line of the request of CresoEdit before activation tokens were handed over: the paths
/// only. Still read, and sent to an instance that does not answer [`HEADER`].
const HEADER_V1: &[u8] = b"cresoedit-launch 1\n";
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

/// Sends `request` to the instance behind `socket` and waits until it took over. An instance of
/// an older CresoEdit ignores the current version: it gets the paths in the old one. One that
/// cannot show a chat opens its project.
fn forward(socket: &Path, request: &LaunchRequest) -> Result<(), InstanceError> {
    if let Some(chat) = &request.chat {
        match send(socket, &encode_chat(request, chat)) {
            Err(InstanceError::NoAnswer) => debug!("The running instance cannot show a chat"),
            result => return result,
        }
        let mut paths = request.paths.clone();
        paths.extend(chat.project.is_absolute().then(|| chat.project.clone()));
        let without = LaunchRequest {
            paths,
            chat: None,
            activation: request.activation.clone(),
        };
        return forward(socket, &without);
    }
    match send(socket, &encode(request)) {
        Err(InstanceError::NoAnswer) => {
            debug!("The running instance speaks an older launch version");
            send(socket, &encode_v1(request))
        }
        result => result,
    }
}

/// Sends one encoded request and waits for the answer.
fn send(socket: &Path, bytes: &[u8]) -> Result<(), InstanceError> {
    let mut stream = connect(socket)?;
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    stream.write_all(bytes)?;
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

/// The header line, the Wayland activation token and the X11 startup id (each empty when missing,
/// followed by a NUL byte), then every path followed by a NUL byte.
fn encode(request: &LaunchRequest) -> Vec<u8> {
    let mut bytes = HEADER.to_vec();
    push_tokens(&mut bytes, &request.activation);
    push_paths(&mut bytes, &request.paths);
    bytes
}

fn encode_chat(request: &LaunchRequest, chat: &ChatLink) -> Vec<u8> {
    let mut bytes = HEADER_CHAT.to_vec();
    push_tokens(&mut bytes, &request.activation);
    bytes.extend_from_slice(chat.to_string().as_bytes());
    bytes.push(0);
    push_paths(&mut bytes, &request.paths);
    bytes
}

fn push_tokens(bytes: &mut Vec<u8>, activation: &LaunchActivation) {
    for token in [
        &activation.xdg_activation_token,
        &activation.desktop_startup_id,
    ] {
        // A token never holds a NUL byte; one that does would end its record early.
        if let Some(token) = token.as_deref().filter(|token| !token.contains('\0')) {
            bytes.extend_from_slice(token.as_bytes());
        }
        bytes.push(0);
    }
}

/// The request in the version an older instance reads: the paths only.
fn encode_v1(request: &LaunchRequest) -> Vec<u8> {
    let mut bytes = HEADER_V1.to_vec();
    push_paths(&mut bytes, &request.paths);
    bytes
}

fn push_paths(bytes: &mut Vec<u8>, paths: &[PathBuf]) {
    for path in paths {
        bytes.extend_from_slice(path.as_os_str().as_bytes());
        bytes.push(0);
    }
}

/// The request in `bytes`, in the current or an older version. `None` for another version, a
/// token that is not UTF-8, or a path that is not absolute.
fn decode(bytes: &[u8]) -> Option<LaunchRequest> {
    if let Some(body) = bytes.strip_prefix(HEADER_V1) {
        return Some(LaunchRequest {
            paths: decode_paths(body)?,
            chat: None,
            activation: LaunchActivation::default(),
        });
    }
    let (body, names_chat) = match bytes.strip_prefix(HEADER_CHAT) {
        Some(body) => (body, true),
        None => (bytes.strip_prefix(HEADER)?, false),
    };
    let (xdg_activation_token, body) = split_token(body)?;
    let (desktop_startup_id, body) = split_token(body)?;
    let (chat, body) = if names_chat {
        let (link, body) = split_token(body)?;
        (Some(ChatLink::parse(&link?)?), body)
    } else {
        (None, body)
    };
    Some(LaunchRequest {
        paths: decode_paths(body)?,
        chat,
        activation: LaunchActivation {
            xdg_activation_token,
            desktop_startup_id,
        },
    })
}

/// The token before the first NUL byte (`None` inside when it is empty), and the rest after it.
fn split_token(body: &[u8]) -> Option<(Option<String>, &[u8])> {
    let end = body.iter().position(|byte| *byte == 0)?;
    let (token, rest) = body.split_at(end);
    let token = std::str::from_utf8(token).ok()?;
    Some((
        (!token.is_empty()).then(|| token.to_owned()),
        rest.get(1..)?,
    ))
}

/// Paths, each followed by a NUL byte. `None` when one is not absolute or the last has no NUL.
fn decode_paths(body: &[u8]) -> Option<Vec<PathBuf>> {
    if body.is_empty() {
        return Some(Vec::new());
    }
    body.strip_suffix(&[0])?
        .split(|byte| *byte == 0)
        .map(|path| {
            let path = PathBuf::from(std::ffi::OsString::from_vec(path.to_vec()));
            path.is_absolute().then_some(path)
        })
        .collect()
}

#[cfg(test)]
mod tests;
