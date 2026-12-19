//! Unix domain socket endpoint in a user-only (`0o700`) folder.

use std::io::{self, BufRead as _, BufReader, Read as _, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, PermissionsExt as _};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde_json::Value;
use tracing::{debug, warn};

use super::{
    BUSY_TEXT, INVALID_REQUEST_TEXT, MAX_CONCURRENT_IPC_CONNECTIONS, MAX_IPC_REQUEST_BYTES,
    MAX_IPC_RESPONSE_BYTES, NOT_RUNNING_TEXT, SOCKET_IO_TIMEOUT, TokenStore, ToolHandler,
    decode_response, dispatch_ipc_line, encode_request, encode_response, exceeds_limit,
};
use crate::creso_mcp::protocol::ToolCallOutcome;

/// Bounded wait when stopping the accept thread in case the socket file was unlinked externally.
const STOP_WAIT_TIMEOUT: Duration = Duration::from_millis(500);

/// Maximum safe Unix domain socket path length (macOS `sun_path` is 104 bytes incl. NUL).
const MAX_SOCKET_DIR_LEN: usize = 72;

/// Local Unix socket server accepting tool calls from `cresoedit --mcp` processes.
pub struct McpSocketServer {
    socket_path: PathBuf,
    tokens: Arc<TokenStore>,
    stopped: Arc<AtomicBool>,
    done_rx: Option<mpsc::Receiver<()>>,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for McpSocketServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpSocketServer")
            .field("socket_path", &self.socket_path)
            .finish_non_exhaustive()
    }
}

impl McpSocketServer {
    /// Starts listening in the default private runtime/temp directory.
    ///
    /// # Errors
    ///
    /// Returns an I/O error if the private socket directory or Unix socket cannot be created.
    pub fn start_default(tokens: Arc<TokenStore>, handler: ToolHandler) -> io::Result<Self> {
        let dir = private_socket_dir()?;
        Self::start_in(&dir, tokens, handler)
    }

    /// Starts listening inside `dir`, binding a user-only socket (`0o600`).
    ///
    /// # Errors
    ///
    /// Returns an I/O error if binding the Unix socket or spawning the listener thread fails.
    pub fn start_in(dir: &Path, tokens: Arc<TokenStore>, handler: ToolHandler) -> io::Result<Self> {
        static NEXT_SEQ: AtomicU64 = AtomicU64::new(1);
        let seq = NEXT_SEQ.fetch_add(1, Ordering::Relaxed);
        let socket_path = dir.join(format!("mcp-{}-{seq}.sock", std::process::id()));
        let _ = std::fs::remove_file(&socket_path);
        let listener = UnixListener::bind(&socket_path)?;
        std::fs::set_permissions(&socket_path, std::fs::Permissions::from_mode(0o600))?;

        let stopped = Arc::new(AtomicBool::new(false));
        let thread_stopped = Arc::clone(&stopped);
        let thread_tokens = Arc::clone(&tokens);
        let (done_tx, done_rx) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name(String::from("creso-mcp-listener"))
            .spawn(move || {
                accept_loop(&listener, &thread_stopped, &thread_tokens, &handler);
                let _ = done_tx.try_send(());
            })?;

        Ok(Self {
            socket_path,
            tokens,
            stopped,
            done_rx: Some(done_rx),
            thread: Some(thread),
        })
    }

    /// Path of the bound Unix domain socket.
    #[must_use]
    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    /// Stops the listener, revokes all tokens, waits briefly for the accept thread (without
    /// deadlocking if the socket file was unlinked externally), and removes the socket.
    pub fn stop(&mut self) {
        self.tokens.disable_and_clear();
        if !self.stopped.swap(true, Ordering::SeqCst) {
            // Wake the blocking `accept()` call cleanly.
            let _ = UnixStream::connect(&self.socket_path);
        }
        let exited = self
            .done_rx
            .take()
            .is_some_and(|rx| rx.recv_timeout(STOP_WAIT_TIMEOUT).is_ok());
        if let Some(handle) = self.thread.take()
            && exited
        {
            let _ = handle.join();
        }
        let _ = std::fs::remove_file(&self.socket_path);
    }
}

impl Drop for McpSocketServer {
    fn drop(&mut self) {
        self.stop();
    }
}

struct ActiveConnectionGuard(Arc<AtomicUsize>);

impl Drop for ActiveConnectionGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

fn accept_loop(
    listener: &UnixListener,
    stopped: &AtomicBool,
    tokens: &Arc<TokenStore>,
    handler: &ToolHandler,
) {
    let active = Arc::new(AtomicUsize::new(0));
    for stream in listener.incoming() {
        if stopped.load(Ordering::SeqCst) {
            break;
        }
        match stream {
            Ok(mut stream) => {
                let prev = active.fetch_add(1, Ordering::AcqRel);
                if prev >= MAX_CONCURRENT_IPC_CONNECTIONS {
                    active.fetch_sub(1, Ordering::AcqRel);
                    if let Some(encoded) =
                        encode_response(&ToolCallOutcome::Err(String::from(BUSY_TEXT)))
                    {
                        let _ = stream.write_all(encoded.as_bytes());
                        let _ = stream.flush();
                    }
                    continue;
                }
                let guard = ActiveConnectionGuard(Arc::clone(&active));
                let worker_tokens = Arc::clone(tokens);
                let worker_handler = Arc::clone(handler);
                if thread::Builder::new()
                    .name(String::from("creso-mcp-conn"))
                    .spawn(move || {
                        let _guard = guard;
                        handle_connection(stream, &worker_tokens, &worker_handler);
                    })
                    .is_err()
                {
                    warn!("Could not spawn CresoEdit MCP connection worker");
                }
            }
            Err(err) => {
                if !stopped.load(Ordering::SeqCst) {
                    warn!(%err, "CresoEdit MCP socket accept failed");
                }
            }
        }
    }
}

fn handle_connection(mut stream: UnixStream, tokens: &TokenStore, handler: &ToolHandler) {
    let _ = stream.set_read_timeout(Some(SOCKET_IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(SOCKET_IO_TIMEOUT));

    let outcome = match read_bounded_line(&stream, MAX_IPC_REQUEST_BYTES) {
        Ok(Some(line)) => dispatch_ipc_line(&line, tokens, handler),
        Ok(None) => return,
        Err(err) => {
            debug!(%err, "CresoEdit MCP socket read failed");
            ToolCallOutcome::Err(String::from(INVALID_REQUEST_TEXT))
        }
    };

    if let Some(encoded) = encode_response(&outcome) {
        let _ = stream.write_all(encoded.as_bytes());
        let _ = stream.flush();
    }
}

fn read_bounded_line<R: io::Read>(reader: R, limit: u64) -> io::Result<Option<String>> {
    let mut limited = BufReader::new(reader.take(limit.saturating_add(1)));
    let mut line = String::new();
    let bytes = limited.read_line(&mut line)?;
    if bytes == 0 {
        return Ok(None);
    }
    if exceeds_limit(&line, limit) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "IPC payload exceeds size limit",
        ));
    }
    Ok(Some(line))
}

/// Creates or validates the user-only `0o700` socket directory in a short runtime/temp path so
/// Unix socket paths stay well under macOS's 104-byte `sun_path` limit.
///
/// # Errors
///
/// Returns an I/O error if the folder cannot be created or belongs to another user.
pub fn private_socket_dir() -> io::Result<PathBuf> {
    let uid = rustix::process::getuid().as_raw();
    let base = dirs::runtime_dir()
        .filter(|dir| dir.as_os_str().len() <= MAX_SOCKET_DIR_LEN)
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    let dir = base.join(format!("creso-mcp-{uid}"));
    match std::fs::DirBuilder::new().mode(0o700).create(&dir) {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
        Err(err) => return Err(err),
    }
    let meta = std::fs::symlink_metadata(&dir)?;
    if !meta.is_dir() || meta.uid() != uid {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{} is not a private folder of this user", dir.display()),
        ));
    }
    if meta.permissions().mode() & 0o077 != 0 {
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(dir)
}

/// Calls one tool on the running CresoEdit socket server.
#[must_use]
pub fn call_socket(
    socket_path: &Path,
    token: &str,
    tool: &str,
    arguments: &Value,
) -> ToolCallOutcome {
    call_socket_waiting(socket_path, token, tool, arguments, SOCKET_IO_TIMEOUT)
}

/// Calls one tool, waiting up to `reply_timeout` for its answer (long for delegated runs).
#[must_use]
pub fn call_socket_waiting(
    socket_path: &Path,
    token: &str,
    tool: &str,
    arguments: &Value,
    reply_timeout: Duration,
) -> ToolCallOutcome {
    let mut stream = match UnixStream::connect(socket_path) {
        Ok(stream) => stream,
        Err(err)
            if matches!(
                err.kind(),
                io::ErrorKind::NotFound
                    | io::ErrorKind::ConnectionRefused
                    | io::ErrorKind::TimedOut
            ) =>
        {
            return ToolCallOutcome::Err(String::from(NOT_RUNNING_TEXT));
        }
        Err(err) => {
            return ToolCallOutcome::Err(format!(
                "Could not connect to CresoEdit MCP server: {err}"
            ));
        }
    };
    let _ = stream.set_read_timeout(Some(reply_timeout));
    let _ = stream.set_write_timeout(Some(SOCKET_IO_TIMEOUT));

    let Some(encoded) = encode_request(token, tool, arguments) else {
        return ToolCallOutcome::Err(String::from("Failed to serialize MCP request."));
    };
    if let Err(err) = stream
        .write_all(encoded.as_bytes())
        .and_then(|()| stream.flush())
    {
        return ToolCallOutcome::Err(format!("Failed to write to CresoEdit MCP server: {err}"));
    }

    match read_bounded_line(&stream, MAX_IPC_RESPONSE_BYTES) {
        Ok(Some(line)) => decode_response(&line),
        Ok(None) => ToolCallOutcome::Err(String::from(
            "CresoEdit MCP server closed the connection without replying.",
        )),
        Err(err) => ToolCallOutcome::Err(format!("Timed out or failed reading reply: {err}")),
    }
}
