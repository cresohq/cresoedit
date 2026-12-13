//! Password, passphrase, and host key prompts of `ssh`, answered in CresoEdit's window.
//!
//! `ssh` runs without a terminal, so it asks through `SSH_ASKPASS`: it starts the program
//! named there with the prompt as argument and reads the answer from its output. CresoEdit
//! names its own executable and passes a private socket in [`ASKPASS_SOCKET_ENV`]; started
//! that way, the executable only forwards the prompt over the socket
//! ([`run_client_from_env`]) and prints the reply. Answers live in memory only: they are never
//! written to disk or logged.

use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};

use tracing::{debug, warn};

/// Environment variable that carries the socket of the window that asks.
pub const ASKPASS_SOCKET_ENV: &str = "CRESO_SSH_ASKPASS_SOCKET";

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

/// A socket that forwards the prompts of one connection attempt to a handler.
pub struct AskpassServer {
    socket: PathBuf,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for AskpassServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AskpassServer")
            .field("socket", &self.socket)
            .finish_non_exhaustive()
    }
}

impl AskpassServer {
    /// Listens in the private folder `dir` for prompts while connecting to `host`.
    ///
    /// # Errors
    ///
    /// Returns an I/O error when the socket cannot be created.
    pub fn start(dir: &Path, host: &str, handler: AskpassHandler) -> io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let socket = dir.join(format!(
            "askpass-{}-{}.sock",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket)?;
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = Arc::clone(&stop);
        let host = host.to_owned();
        let thread = thread::Builder::new()
            .name("creso-ssh-askpass".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    if thread_stop.load(Ordering::Acquire) {
                        break;
                    }
                    match stream {
                        Ok(stream) => serve(stream, &host, &handler),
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

    /// Environment that makes `ssh` ask through this server.
    pub fn env(&self) -> Vec<(OsString, OsString)> {
        let program = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("cresoedit"));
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
        self.stop.store(true, Ordering::Release);
        // Wakes the accept loop so it sees the stop flag.
        let _ = UnixStream::connect(&self.socket);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let _ = std::fs::remove_file(&self.socket);
    }
}

/// Answers one prompt: reads it, asks the handler, writes `1\n<answer>` or `0\n`.
fn serve(mut stream: UnixStream, host: &str, handler: &AskpassHandler) {
    let mut prompt = String::new();
    if stream.read_to_string(&mut prompt).is_err() || prompt.is_empty() {
        return;
    }
    debug!(host, "SSH asks for input");
    let reply = handler(AskpassRequest::new(host, &prompt))
        .map_or_else(|| "0\n".to_owned(), |answer| format!("1\n{answer}"));
    let _ = stream.write_all(reply.as_bytes());
}

/// Sends `prompt` to the socket and returns the answer, or `None` when the user cancelled.
///
/// # Errors
///
/// Returns an I/O error when the socket is unreachable.
pub fn ask(socket: &Path, prompt: &str) -> io::Result<Option<String>> {
    let mut stream = UnixStream::connect(socket)?;
    stream.write_all(prompt.as_bytes())?;
    stream.shutdown(std::net::Shutdown::Write)?;
    let mut reply = String::new();
    stream.read_to_string(&mut reply)?;
    Ok(reply.strip_prefix("1\n").map(ToOwned::to_owned))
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
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn classifies_prompts() {
        let confirm = AskpassRequest::new(
            "devbox",
            "The authenticity of host 'devbox' can't be established.\nAre you sure you want to continue connecting (yes/no/[fingerprint])? ",
        );
        assert_eq!(confirm.kind, PromptKind::Confirm);
        let secret = AskpassRequest::new("devbox", "me@devbox's password: ");
        assert_eq!(secret.kind, PromptKind::Secret);
        assert_eq!(secret.prompt, "me@devbox's password:");
    }

    #[test]
    fn forwards_prompts_and_answers() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let seen = Arc::new(Mutex::new(Vec::new()));
        let seen_by_handler = Arc::clone(&seen);
        let handler: AskpassHandler = Arc::new(move |request: AskpassRequest| {
            if let Ok(mut seen) = seen_by_handler.lock() {
                seen.push(request.prompt.clone());
            }
            (request.kind == PromptKind::Secret).then(|| "s3cret".to_owned())
        });
        let server = AskpassServer::start(dir.path(), "devbox", handler)?;
        let socket = server
            .env()
            .into_iter()
            .find(|(key, _)| key == ASKPASS_SOCKET_ENV)
            .map(|(_, value)| PathBuf::from(value))
            .ok_or_else(|| io::Error::other("socket env missing"))?;
        assert_eq!(ask(&socket, "Password: ")?, Some("s3cret".to_owned()));
        assert_eq!(ask(&socket, "continue connecting (yes/no)? ")?, None);
        drop(server);
        assert!(!socket.exists(), "socket removed");
        assert_eq!(seen.lock().map_or(0, |s| s.len()), 2);
        Ok(())
    }
}
