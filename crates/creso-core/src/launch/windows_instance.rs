//! One running CresoEdit per user session on Windows.
//!
//! Works like the Unix version: the first process takes a lock file and serves a named pipe. A
//! later `cresoedit` (a second start, or a file opened from the Explorer) finds the lock taken,
//! sends its [`LaunchRequest`] through the pipe and exits. The pipe has a random name that the
//! first process writes next to the lock, so no other user can take its place. Windows releases
//! the lock when the process ends: a crash leaves nothing behind that blocks the next start.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read, Write};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use interprocess::ConnectWaitMode;
use interprocess::os::windows::named_pipe::{
    DuplexPipeStream, PipeListener, PipeListenerOptions, pipe_mode::Bytes,
};
use interprocess::os::windows::security_descriptor::SecurityDescriptor;
use thiserror::Error;
use tracing::debug;
use widestring::U16CString;

use super::{LaunchActivation, LaunchRequest};

const LOCK_NAME: &str = "instance.lock";
/// Holds the full name of the running instance's pipe.
const PIPE_FILE: &str = "instance.pipe";
/// Every pipe of an instance is a local pipe whose name starts like this.
const PIPE_PREFIX: &str = r"\\.\pipe\cresoedit-";
/// First bytes of a request. A version the listener does not know is ignored without an answer.
const HEADER: &[u8] = b"cresoedit-launch-windows 1\n";
/// Answer of the listener once it took over a request.
const ACK: &[u8] = b"ok";
/// Upper bound for one request; a command line is far smaller.
const MAX_REQUEST_BYTES: u32 = 1 << 20;
/// The first instance creates its pipe right after taking the lock: wait this long for it.
const CONNECT_ATTEMPTS: u32 = 40;
const CONNECT_PAUSE: Duration = Duration::from_millis(50);
const IO_TIMEOUT: Duration = Duration::from_secs(3);
/// How often a reader looks for more of a request that has not fully arrived.
const READ_POLL: Duration = Duration::from_millis(10);
/// Only the owner of the pipe, the user who started the instance, may open it. Remote clients
/// are rejected as well (`accept_remote` stays off).
const OWNER_ONLY_SDDL: &str = "D:P(A;;GA;;;OW)";

type Listener = PipeListener<Bytes, Bytes>;
type Stream = DuplexPipeStream<Bytes>;

/// Why a launch could not be coordinated with other instances.
#[derive(Debug, Error)]
pub enum InstanceError {
    /// The lock file or the pipe could not be used.
    #[error("instance pipe: {0}")]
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

/// The pipe of the running instance, and the lock that marks it as running.
#[derive(Debug)]
pub struct InstanceListener {
    listener: Listener,
    lock: File,
}

/// Makes this process the instance for `dir`, or hands `request` to the one that is.
///
/// `dir` holds the lock file and the name of the pipe. It should be a folder of this user only
/// (CresoEdit uses `run` in `%APPDATA%\cresoedit`).
///
/// A process run as administrator uses its own instance in `dir\\elevated`: a normal launch can
/// neither reach its pipe (owned by the Administrators group at high integrity) nor should it
/// hand files to it, so normal launches keep forwarding to a normal instance.
///
/// # Errors
/// When `dir`, the lock file or the pipe cannot be used, or the other instance does not answer.
/// The caller can then run on its own: nothing is shared with the other process.
pub fn claim(dir: &Path, request: &LaunchRequest) -> Result<Claim, InstanceError> {
    let dir = &instance_folder(dir, is_elevated());
    fs::create_dir_all(dir)?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(LOCK_NAME))?;
    let name_file = dir.join(PIPE_FILE);
    match lock.try_lock() {
        Ok(()) => {
            let name = new_pipe_name()?;
            let listener = create_listener(&name)?;
            write_name(dir, &name_file, &name)?;
            Ok(Claim::Primary(InstanceListener { listener, lock }))
        }
        Err(TryLockError::WouldBlock) => {
            forward(&name_file, &encode(request))?;
            Ok(Claim::Forwarded)
        }
        Err(TryLockError::Error(err)) => Err(err.into()),
    }
}

/// The folder of the instance for a process that is (or is not) elevated.
fn instance_folder(dir: &Path, elevated: bool) -> PathBuf {
    if elevated {
        dir.join("elevated")
    } else {
        dir.to_owned()
    }
}

/// Whether this process runs as administrator (an elevated token). Unknown counts as normal.
fn is_elevated() -> bool {
    let token = winsafe::HACCESSTOKEN::GetCurrentProcessToken();
    match token.GetTokenInformation(winsafe::co::TOKEN_INFORMATION_CLASS::Elevation) {
        Ok(winsafe::TokenInfo::Elevation(elevation)) => elevation.TokenIsElevated(),
        Ok(_) => false,
        Err(err) => {
            debug!(?err, "Could not tell whether this process is elevated");
            false
        }
    }
}

impl InstanceListener {
    /// Calls `handler` on a background thread for every launch that is handed over, for as long
    /// as the process runs. The thread sleeps until a launch arrives.
    ///
    /// Each connection is read on a thread of its own: a synchronous pipe has no timeouts, and a
    /// client that connects without sending must not keep later launches waiting.
    ///
    /// # Errors
    /// When the thread cannot be started.
    pub fn serve<F>(self, handler: F) -> io::Result<()>
    where
        F: FnMut(LaunchRequest) + Send + 'static,
    {
        let handler = Arc::new(Mutex::new(handler));
        thread::Builder::new()
            .name(String::from("cresoedit-instance"))
            .spawn(move || {
                let Self { listener, lock } = self;
                for stream in listener.incoming() {
                    match stream {
                        Ok(stream) => handle(stream, Arc::clone(&handler)),
                        Err(err) => {
                            debug!(?err, "Could not accept a launch request");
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

/// Reads one connection on its own thread and hands its request to `handler`.
fn handle<F>(mut stream: Stream, handler: Arc<Mutex<F>>)
where
    F: FnMut(LaunchRequest) + Send + 'static,
{
    let spawned = thread::Builder::new()
        .name(String::from("cresoedit-launch"))
        .spawn(move || match receive(&mut stream) {
            Ok(Some(request)) => {
                if let Ok(mut handler) = handler.lock() {
                    handler(request);
                }
            }
            Ok(None) => debug!("Ignored an unknown launch request"),
            Err(err) => debug!(?err, "Could not read a launch request"),
        });
    if let Err(err) = spawned {
        debug!(?err, "Could not read a launch request");
    }
}

/// A pipe name nobody can guess: the process id and 128 random bits.
fn new_pipe_name() -> io::Result<String> {
    let mut nonce = [0_u8; 16];
    getrandom::fill(&mut nonce).map_err(|err| io::Error::other(err.to_string()))?;
    let nonce = u128::from_le_bytes(nonce);
    Ok(format!("{PIPE_PREFIX}{}-{nonce:032x}", std::process::id()))
}

/// Whether `name` is a local pipe of an instance. A tampered name file must not send the
/// command line to another machine or to another program's pipe.
fn is_instance_pipe(name: &str) -> bool {
    name.strip_prefix(PIPE_PREFIX).is_some_and(|rest| {
        !rest.is_empty()
            && rest
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    })
}

fn create_listener(name: &str) -> io::Result<Listener> {
    let sddl = U16CString::from_str(OWNER_ONLY_SDDL)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?;
    let mut options = PipeListenerOptions::new().path(name);
    options.security_descriptor = Some(SecurityDescriptor::deserialize(&sddl)?);
    // The first instance is created with FILE_FLAG_FIRST_PIPE_INSTANCE: a taken name fails.
    options.create_duplex::<Bytes>()
}

/// Replaces the name file in one step, so a reader never sees half a name.
fn write_name(dir: &Path, name_file: &Path, name: &str) -> io::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(name.as_bytes())?;
    crate::sharing::persist(file, name_file)
}

/// Sends `bytes` to the instance named in `name_file` and waits until it took over. The name may
/// be missing or still name the pipe of an instance that ended: the new instance writes its
/// own right after taking the lock, so the name is read again until the pipe answers.
fn forward(name_file: &Path, bytes: &[u8]) -> Result<(), InstanceError> {
    let mut last_error = None;
    for attempt in 0..CONNECT_ATTEMPTS {
        if attempt > 0 {
            thread::sleep(CONNECT_PAUSE);
        }
        let name = match fs::read_to_string(name_file) {
            Ok(name) => name,
            Err(err) => {
                last_error = Some(err);
                continue;
            }
        };
        let name = name.trim();
        if !is_instance_pipe(name) {
            continue;
        }
        let wait = ConnectWaitMode::Timeout(CONNECT_PAUSE);
        match Stream::connect_by_path_with_wait_mode(name, wait) {
            Ok(stream) => {
                let_instance_come_forward(&stream);
                return exchange(stream, bytes.to_vec());
            }
            Err(err) => last_error = Some(err),
        }
    }
    Err(last_error.map_or(InstanceError::NoAnswer, InstanceError::Io))
}

/// Lets the running instance bring its window to the front for this launch. Windows allows that
/// only to the process the user just started (this one), so it passes the right on; without it
/// the window only flashes in the taskbar. Returns the instance's process id.
fn let_instance_come_forward(stream: &Stream) -> Option<u32> {
    let pid = stream.server_process_id().ok()?;
    if let Err(err) = winsafe::AllowSetForegroundWindow(Some(pid)) {
        // Only the foreground process may pass the right on; a launch from a script may not.
        debug!(?err, "Could not let the running instance come to the front");
    }
    Some(pid)
}

/// Writes the request and reads the answer on a helper thread: a synchronous pipe has no
/// timeouts, and an instance that hangs must not keep this launch from starting on its own.
fn exchange(mut stream: Stream, bytes: Vec<u8>) -> Result<(), InstanceError> {
    let (sender, answer) = mpsc::sync_channel(1);
    thread::Builder::new()
        .name(String::from("cresoedit-forward"))
        .spawn(move || {
            let result = (|| {
                let len = u32::try_from(bytes.len())
                    .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?;
                stream.write_all(&len.to_le_bytes())?;
                stream.write_all(&bytes)?;
                stream.flush()?;
                let mut reply = [0_u8; ACK.len()];
                stream.read_exact(&mut reply)?;
                Ok::<_, io::Error>(reply)
            })();
            let _ = sender.send(result);
        })?;
    match answer.recv_timeout(IO_TIMEOUT) {
        Ok(Ok(reply)) if reply == ACK => Ok(()),
        Ok(Err(err)) => Err(err.into()),
        Ok(Ok(_)) | Err(_) => Err(InstanceError::NoAnswer),
    }
}

/// Reads one request and confirms it. `None` when the sender speaks another version. A sender
/// that does not deliver the whole request within [`IO_TIMEOUT`] is dropped, so its connection
/// and reading thread do not stay around.
fn receive(stream: &mut Stream) -> io::Result<Option<LaunchRequest>> {
    let deadline = Instant::now() + IO_TIMEOUT;
    stream.set_nonblocking(true)?;
    let mut len = [0_u8; 4];
    read_by(stream, &mut len, deadline)?;
    let len = u32::from_le_bytes(len);
    if len > MAX_REQUEST_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "launch request too large",
        ));
    }
    let mut bytes = vec![0_u8; usize::try_from(len).map_err(io::Error::other)?];
    read_by(stream, &mut bytes, deadline)?;
    stream.set_nonblocking(false)?;
    let request = decode(&bytes);
    if request.is_some() {
        stream.write_all(ACK)?;
        stream.flush()?;
    }
    Ok(request)
}

/// Fills `buf` from the non-blocking `stream`, or fails with [`io::ErrorKind::TimedOut`] once
/// `deadline` passed.
///
/// The pipe stream reports "no data yet" (`ERROR_NO_DATA`) like a closed pipe, as a read of zero
/// bytes, so an empty read only means "try again"; a client that went away is dropped at the
/// deadline like one that stays silent.
fn read_by(stream: &mut Stream, buf: &mut [u8], deadline: Instant) -> io::Result<()> {
    let mut filled = 0;
    while let Some(rest) = buf.get_mut(filled..).filter(|rest| !rest.is_empty()) {
        match stream.read(rest) {
            Ok(read) if read > 0 => filled += read,
            Ok(_) => wait_for_more(deadline)?,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => wait_for_more(deadline)?,
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

/// Sleeps one poll interval, or fails once `deadline` passed.
fn wait_for_more(deadline: Instant) -> io::Result<()> {
    if Instant::now() >= deadline {
        return Err(io::ErrorKind::TimedOut.into());
    }
    thread::sleep(READ_POLL);
    Ok(())
}

/// The header, then every path in UTF-16 (little endian), each followed by a NUL unit. Windows
/// paths are UTF-16 and may hold unpaired surrogates, which this keeps as they are.
fn encode(request: &LaunchRequest) -> Vec<u8> {
    let mut bytes = HEADER.to_vec();
    for path in &request.paths {
        for unit in path.as_os_str().encode_wide().chain([0]) {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
    }
    bytes
}

/// The request in `bytes`. `None` for another version, an odd length, a last path without its
/// NUL unit, or a path that is not absolute.
fn decode(bytes: &[u8]) -> Option<LaunchRequest> {
    let body = bytes.strip_prefix(HEADER)?;
    let (pairs, rest) = body.as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    let units: Vec<u16> = pairs.iter().map(|pair| u16::from_le_bytes(*pair)).collect();
    let paths = if units.is_empty() {
        Vec::new()
    } else {
        units
            .strip_suffix(&[0])?
            .split(|unit| *unit == 0)
            .map(|units| {
                let path = PathBuf::from(OsString::from_wide(units));
                path.is_absolute().then_some(path)
            })
            .collect::<Option<Vec<_>>>()?
    };
    Some(LaunchRequest {
        paths,
        chat: None,
        activation: LaunchActivation::default(),
    })
}

#[cfg(test)]
#[path = "windows_instance/tests.rs"]
mod tests;
