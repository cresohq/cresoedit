//! Password, passphrase, and host key prompts of `ssh`, answered in CresoEdit's window.
//!
//! `ssh` runs without a terminal, so it asks through `SSH_ASKPASS`: it starts the program
//! named there with the prompt as argument and reads the answer from its output. CresoEdit
//! names its own executable and passes a private channel in [`ASKPASS_SOCKET_ENV`]: a Unix
//! socket in a private folder, or on Windows a named pipe only the user may open. Started that
//! way, the executable only forwards the prompt over the channel ([`run_client_from_env`]) and
//! prints the reply. Answers live in memory only: they are never written to disk or logged.

use std::ffi::OsString;
#[cfg(unix)]
use std::io::Read;
use std::io::{self, Write};
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
#[cfg(unix)]
use std::time::Duration;

use tracing::debug;
#[cfg(unix)]
use tracing::warn;

#[cfg(any(windows, test))]
pub(crate) mod remember;
#[cfg(windows)]
mod windows;

/// Environment variable that carries the socket of the window that asks.
pub const ASKPASS_SOCKET_ENV: &str = "CRESO_SSH_ASKPASS_SOCKET";

/// How long a client may stay silent before it is dropped. The client is CresoEdit itself and
/// sends its prompt right away; the wait for the user's answer has no limit.
#[cfg(unix)]
const PROMPT_WAIT: Duration = Duration::from_secs(5);

/// What `ssh` asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptKind {
    /// A yes/no question, such as confirming an unknown host key.
    Confirm,
    /// A secret: password, key passphrase, or one-time code. Typed text is hidden.
    Secret,
}

/// A prompt of `ssh` to show in the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskpassRequest {
    /// The SSH destination being connected.
    pub host: String,
    /// The prompt text exactly as `ssh` wrote it (it includes host key fingerprints).
    pub prompt: String,
    /// How to ask.
    pub kind: PromptKind,
}

impl AskpassRequest {
    /// Classifies `prompt` for `host`.
    pub fn new(host: &str, prompt: &str) -> Self {
        let lower = prompt.to_ascii_lowercase();
        let kind = if lower.contains("(yes/no") || lower.contains("continue connecting") {
            PromptKind::Confirm
        } else {
            PromptKind::Secret
        };
        Self {
            host: host.to_owned(),
            prompt: prompt.trim().to_owned(),
            kind,
        }
    }
}

/// Answers prompts: `Some(answer)` to reply, `None` to cancel the login.
pub type AskpassHandler = Arc<dyn Fn(AskpassRequest) -> Option<String> + Send + Sync>;

/// Shared flag and condvar used to signal cancellation or shutdown across threads.
pub(crate) type Signal = Arc<(Mutex<bool>, Condvar)>;

/// A channel that forwards the prompts of one connection to a handler.
pub struct AskpassServer {
    /// The socket path, or the pipe name on Windows.
    socket: PathBuf,
    stop: Signal,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for AskpassServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AskpassServer")
            .field("socket", &self.socket)
            .finish_non_exhaustive()
    }
}

/// Numbers the channels of this process.
static NEXT: AtomicU64 = AtomicU64::new(0);

impl AskpassServer {
    /// Listens for prompts while connecting to `host`. On Unix the socket goes in the private
    /// folder `dir`; Windows names a pipe instead and ignores `dir`.
    ///
    /// # Errors
    ///
    /// Returns an I/O error when the socket cannot be created.
    pub fn start(dir: &Path, host: &str, handler: AskpassHandler) -> io::Result<Self> {
        Self::start_inner(dir, host, handler, None)
    }

    /// Starts a prompt server wired to `Connection::connect`: cancelling a secret prompt signals
    /// `abort` and holds the reply until the server drops (after `ssh` is killed), so OpenSSH
    /// cannot send extra failed password attempts before exiting.
    pub(crate) fn start_for_connect(
        dir: &Path,
        host: &str,
        handler: AskpassHandler,
        abort: Signal,
    ) -> io::Result<Self> {
        Self::start_inner(dir, host, handler, Some(abort))
    }

    #[cfg(unix)]
    fn start_inner(
        dir: &Path,
        host: &str,
        handler: AskpassHandler,
        abort: Option<Signal>,
    ) -> io::Result<Self> {
        let socket = dir.join(format!(
            "askpass-{}-{}.sock",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket)?;
        let stop = Arc::new((Mutex::new(false), Condvar::new()));
        let thread_stop = Arc::clone(&stop);
        let host = host.to_owned();
        let thread = thread::Builder::new()
            .name("creso-ssh-askpass".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    if *thread_stop.0.lock().unwrap_or_else(PoisonError::into_inner) {
                        break;
                    }
                    match stream {
                        Ok(stream) => {
                            serve(stream, &host, &handler, abort.as_deref(), &thread_stop);
                        }
                        Err(err) => warn!(%err, "SSH prompt socket failed"),
                    }
                }
            })?;
        Ok(Self {
            socket,
            stop,
            thread: Some(thread),
        })
    }

    #[cfg(windows)]
    fn start_inner(
        _dir: &Path,
        host: &str,
        handler: AskpassHandler,
        abort: Option<Signal>,
    ) -> io::Result<Self> {
        let name = windows::pipe_name(NEXT.fetch_add(1, Ordering::Relaxed))?;
        let listener = windows::listen(&name)?;
        let stop = Arc::new((Mutex::new(false), Condvar::new()));
        let thread_stop = Arc::clone(&stop);
        let host = host.to_owned();
        let thread = thread::Builder::new()
            .name("creso-ssh-askpass".into())
            .spawn(move || {
                windows::serve(&listener, &host, &handler, abort.as_deref(), &thread_stop);
            })?;
        Ok(Self {
            socket: PathBuf::from(name),
            stop,
            thread: Some(thread),
        })
    }

    /// Environment that makes `ssh` ask through this server.
    pub fn env(&self) -> Vec<(OsString, OsString)> {
        let program = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("cresoedit"));
        // A console program would open a console window, and take the keyboard focus, on every
        // prompt `ssh` hands to it.
        #[cfg(windows)]
        let program = windows::windowless_program(program);
        let mut env = vec![
            (OsString::from("SSH_ASKPASS"), program.into_os_string()),
            (
                OsString::from("SSH_ASKPASS_REQUIRE"),
                OsString::from("force"),
            ),
            (
                OsString::from(ASKPASS_SOCKET_ENV),
                self.socket.clone().into_os_string(),
            ),
        ];
        // Releases before OpenSSH 8.4 only use `SSH_ASKPASS` when `DISPLAY` is set.
        if std::env::var_os("DISPLAY").is_none() {
            env.push((OsString::from("DISPLAY"), OsString::from("cresoedit:0")));
        }
        env
    }
}

impl Drop for AskpassServer {
    fn drop(&mut self) {
        *self.stop.0.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.stop.1.notify_all();
        // Wakes the accept loop so it sees the stop flag.
        #[cfg(unix)]
        let _ = UnixStream::connect(&self.socket);
        #[cfg(windows)]
        let wake = windows::wake(&self.socket);
        // A client that never sends its prompt is dropped after a few seconds, so this wait has
        // an end.
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        #[cfg(windows)]
        drop(wake);
        #[cfg(unix)]
        let _ = std::fs::remove_file(&self.socket);
    }
}

/// Answers one prompt: reads it, asks the handler, writes `1\n<answer>` or `0\n`.
#[cfg(unix)]
fn serve(
    mut stream: UnixStream,
    host: &str,
    handler: &AskpassHandler,
    abort: Option<&(Mutex<bool>, Condvar)>,
    stop: &(Mutex<bool>, Condvar),
) {
    // Fails on macOS when the client is already gone; the read then ends by itself.
    let _ = stream.set_read_timeout(Some(PROMPT_WAIT));
    let mut prompt = String::new();
    if stream.read_to_string(&mut prompt).is_err() || prompt.is_empty() {
        return;
    }
    let reply = reply_for(&prompt, host, handler, abort, stop);
    let _ = stream.write_all(reply.as_bytes());
}

/// The reply to `prompt`: `1\n<answer>`, or `0\n` when the user cancelled. Cancelling a secret
/// during a login signals `abort` and waits for `stop`, so `ssh` gets no answer before it is
/// ended and cannot try again.
fn reply_for(
    prompt: &str,
    host: &str,
    handler: &AskpassHandler,
    abort: Option<&(Mutex<bool>, Condvar)>,
    stop: &(Mutex<bool>, Condvar),
) -> String {
    debug!(host, "SSH asks for input");
    let request = AskpassRequest::new(host, prompt);
    let kind = request.kind;
    handler(request).map_or_else(
        || {
            if kind == PromptKind::Secret
                && let Some((abort_lock, abort_cvar)) = abort
            {
                *abort_lock.lock().unwrap_or_else(PoisonError::into_inner) = true;
                abort_cvar.notify_all();
                let guard = stop.0.lock().unwrap_or_else(PoisonError::into_inner);
                drop(stop.1.wait_while(guard, |stopped| !*stopped));
            }
            "0\n".to_owned()
        },
        |answer| format!("1\n{answer}"),
    )
}

/// Sends `prompt` to the socket and returns the answer, or `None` when the user cancelled.
///
/// # Errors
///
/// Returns an I/O error when the socket is unreachable.
#[cfg(unix)]
pub fn ask(socket: &Path, prompt: &str) -> io::Result<Option<String>> {
    let mut stream = UnixStream::connect(socket)?;
    stream.write_all(prompt.as_bytes())?;
    stream.shutdown(std::net::Shutdown::Write)?;
    let mut reply = String::new();
    stream.read_to_string(&mut reply)?;
    Ok(parse_reply(&reply))
}

/// Sends `prompt` to the pipe named `socket` and returns the answer, or `None` when the user
/// cancelled.
///
/// # Errors
///
/// Returns an I/O error when the pipe is unreachable or is not a CresoEdit prompt pipe.
#[cfg(windows)]
pub fn ask(socket: &Path, prompt: &str) -> io::Result<Option<String>> {
    windows::ask(socket, prompt).map(|reply| parse_reply(&reply))
}

/// The answer in a reply, `None` for a cancelled prompt.
fn parse_reply(reply: &str) -> Option<String> {
    reply.strip_prefix("1\n").map(ToOwned::to_owned)
}

/// Runs the askpass side when the process was started by `ssh` as `SSH_ASKPASS`.
///
/// Returns `None` for a normal start. Otherwise it forwards the prompt, prints the answer, and
/// returns the exit code the process should end with (`0` answered, `1` cancelled or failed).
pub fn run_client_from_env() -> Option<u8> {
    let socket = std::env::var_os(ASKPASS_SOCKET_ENV)?;
    let prompt = std::env::args().nth(1).unwrap_or_default();
    let code = match ask(Path::new(&socket), &prompt) {
        Ok(Some(answer)) => {
            let mut stdout = io::stdout().lock();
            let written = stdout
                .write_all(answer.as_bytes())
                .and_then(|()| stdout.write_all(b"\n"))
                .and_then(|()| stdout.flush());
            u8::from(written.is_err())
        }
        Ok(None) | Err(_) => 1,
    };
    Some(code)
}

#[cfg(test)]
mod tests;
