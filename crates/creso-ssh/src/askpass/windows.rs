//! The prompt channel on Windows: a named pipe with a random name that only the user who
//! started CresoEdit may open (like the launch pipe in `creso-core`).
//!
//! A prompt and its reply each go as a little-endian `u32` length and UTF-8 text: a named pipe
//! has no half-close that would mark the end of the prompt.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use interprocess::ConnectWaitMode;
use interprocess::os::windows::named_pipe::{
    DuplexPipeStream, PipeListener, PipeListenerOptions, pipe_mode::Bytes,
};
use interprocess::os::windows::security_descriptor::SecurityDescriptor;
use tracing::debug;
use widestring::U16CString;

use super::{AskpassHandler, reply_for};

/// Every prompt pipe is a local pipe whose name starts like this.
const PIPE_PREFIX: &str = r"\\.\pipe\cresoedit-askpass-";
/// Only the owner of the pipe may open it; remote clients are rejected as well.
const OWNER_ONLY_SDDL: &str = "D:P(A;;GA;;;OW)";
/// Upper bound for a prompt or reply: `ssh` prompts are a few lines.
const MAX_MESSAGE_BYTES: u32 = 64 * 1024;
/// How long the server waits for a prompt once a client connected. `ssh`'s askpass sends it
/// right away; only the answer waits for the user, and that wait has no limit.
const PROMPT_WAIT: Duration = Duration::from_secs(5);
/// How often a server read looks for more of a prompt that has not fully arrived.
const READ_POLL: Duration = Duration::from_millis(10);
/// How long `ssh`'s askpass waits for a free pipe instance while another prompt is shown.
const CONNECT_WAIT: Duration = Duration::from_secs(600);

pub(super) type Listener = PipeListener<Bytes, Bytes>;
type Stream = DuplexPipeStream<Bytes>;

/// The program `ssh` runs to ask: for the package's console copy (`bin\cresoedit.exe`), the
/// windowless `cresoedit.exe` in the folder above, which opens no console window.
pub(super) fn windowless_program(program: PathBuf) -> PathBuf {
    let sibling = program.parent().and_then(|bin| {
        let is_bin = bin
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("bin"));
        is_bin.then(|| Some(bin.parent()?.join(program.file_name()?)))?
    });
    sibling.filter(|path| path.is_file()).unwrap_or(program)
}

/// A pipe name nobody can guess: the process id, a counter, and 128 random bits.
pub(super) fn pipe_name(counter: u64) -> io::Result<String> {
    let mut nonce = [0_u8; 16];
    getrandom::fill(&mut nonce).map_err(|err| io::Error::other(err.to_string()))?;
    let nonce = u128::from_le_bytes(nonce);
    Ok(format!(
        "{PIPE_PREFIX}{}-{counter}-{nonce:032x}",
        std::process::id()
    ))
}

/// Whether `name` is a local prompt pipe. A tampered variable must not send the prompt (or
/// read an answer from) another machine or another program's pipe.
fn is_prompt_pipe(name: &str) -> bool {
    name.strip_prefix(PIPE_PREFIX).is_some_and(|rest| {
        !rest.is_empty()
            && rest
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    })
}

/// Creates the first instance of the pipe; a name that is taken fails.
pub(super) fn listen(name: &str) -> io::Result<Listener> {
    let sddl = U16CString::from_str(OWNER_ONLY_SDDL)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?;
    let mut options = PipeListenerOptions::new().path(name);
    options.security_descriptor = Some(SecurityDescriptor::deserialize(&sddl)?);
    options.create_duplex::<Bytes>()
}

/// Answers prompts one after another until `stop` is set.
pub(super) fn serve(
    listener: &Listener,
    host: &str,
    handler: &AskpassHandler,
    abort: Option<&(Mutex<bool>, Condvar)>,
    stop: &(Mutex<bool>, Condvar),
) {
    for stream in listener.incoming() {
        if *stop.0.lock().unwrap_or_else(PoisonError::into_inner) {
            break;
        }
        match stream {
            Ok(mut stream) => {
                let answered = read_prompt(&mut stream).and_then(|prompt| {
                    let reply = reply_for(&prompt, host, handler, abort, stop);
                    write_message(&mut stream, &reply)
                });
                if let Err(err) = answered {
                    debug!(%err, "Could not answer an SSH prompt");
                }
            }
            Err(err) => {
                debug!(%err, "SSH prompt pipe failed");
                // Keeps a failing accept from spinning.
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

/// Connects once so the accept loop sees the stop flag. The caller keeps the connection open
/// until the loop ended: a client that already left when the loop reaches `accept` is
/// discarded there, and the loop would wait for another one.
pub(super) fn wake(name: &Path) -> Option<impl Sized> {
    let wait = ConnectWaitMode::Timeout(Duration::from_millis(200));
    Stream::connect_by_path_with_wait_mode(name.to_str()?, wait).ok()
}

/// Sends `prompt` over the pipe `name` and returns the raw reply.
pub(super) fn ask(name: &Path, prompt: &str) -> io::Result<String> {
    let name = name
        .to_str()
        .filter(|name| is_prompt_pipe(name))
        .ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "not a CresoEdit prompt pipe")
        })?;
    let mut stream =
        Stream::connect_by_path_with_wait_mode(name, ConnectWaitMode::Timeout(CONNECT_WAIT))?;
    write_message(&mut stream, prompt)?;
    read_message(&mut stream)
}

fn write_message(stream: &mut Stream, text: &str) -> io::Result<()> {
    let len = u32::try_from(text.len())
        .ok()
        .filter(|len| *len <= MAX_MESSAGE_BYTES)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "prompt too long"))?;
    stream.write_all(&len.to_le_bytes())?;
    stream.write_all(text.as_bytes())?;
    stream.flush()
}

/// Reads the prompt of a client that just connected, giving up after [`PROMPT_WAIT`]: a client
/// that never sends must not keep the server (and closing it) waiting.
fn read_prompt(stream: &mut Stream) -> io::Result<String> {
    let deadline = Instant::now() + PROMPT_WAIT;
    stream.set_nonblocking(true)?;
    let prompt = read_message_with(stream, |stream, buf| read_by(stream, buf, deadline));
    stream.set_nonblocking(false)?;
    prompt
}

/// Fills `buf` from the non-blocking `stream`, or fails with [`io::ErrorKind::TimedOut`] once
/// `deadline` passed. The pipe stream reports "no data yet" like a closed pipe, as a read of
/// zero bytes, so an empty read only means "try again" until the deadline.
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
    std::thread::sleep(READ_POLL);
    Ok(())
}

/// Reads a whole message, however long it takes (the reply waits for the user).
fn read_message(stream: &mut Stream) -> io::Result<String> {
    read_message_with(stream, Read::read_exact)
}

/// Reads a length and that many bytes of UTF-8 with `fill`.
fn read_message_with(
    stream: &mut Stream,
    mut fill: impl FnMut(&mut Stream, &mut [u8]) -> io::Result<()>,
) -> io::Result<String> {
    let mut len = [0_u8; 4];
    fill(stream, &mut len)?;
    let len = u32::from_le_bytes(len);
    if len > MAX_MESSAGE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "prompt too long",
        ));
    }
    let mut bytes = vec![0_u8; usize::try_from(len).map_err(io::Error::other)?];
    fill(stream, &mut bytes)?;
    String::from_utf8(bytes).map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))
}
