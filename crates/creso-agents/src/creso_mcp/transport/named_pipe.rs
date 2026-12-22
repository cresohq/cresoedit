//! Windows named pipe endpoint that only the current user can open.
//!
//! The pipe is created as the first instance of a random name, rejects remote clients, and has a
//! protected DACL granting the current user's SID alone (see [`super::pipe_identity`]). All pipe
//! I/O runs on a private current-thread Tokio runtime, so every read and write is bounded by a
//! timeout without polling; tool handlers run on Tokio's blocking pool.

use std::io::{self, Read as _};
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use interprocess::ConnectWaitMode;
use interprocess::os::windows::named_pipe::PipeListenerOptions;
use interprocess::os::windows::named_pipe::pipe_mode::Bytes;
use interprocess::os::windows::named_pipe::tokio::{PipeListener, PipeStream};
use interprocess::os::windows::security_descriptor::SecurityDescriptor;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::runtime::Runtime;
use tokio::sync::{Semaphore, oneshot};
use tokio::task::JoinSet;
use tokio::time::timeout;
use tracing::{debug, error, warn};
use wait_timeout::ChildExt as _;
use widestring::U16CString;

use super::pipe_identity::{
    NONCE_HEX_LEN, parse_whoami_sid, pipe_name, pipe_server_pid, user_only_sddl,
};
use super::{
    BUSY_TEXT, INVALID_REQUEST_TEXT, MAX_CONCURRENT_IPC_CONNECTIONS, MAX_IPC_REQUEST_BYTES,
    MAX_IPC_RESPONSE_BYTES, NOT_RUNNING_TEXT, SOCKET_IO_TIMEOUT, TokenStore, ToolHandler,
    decode_response, dispatch_ipc_line, encode_request, encode_response, exceeds_limit,
};
use crate::creso_mcp::protocol::ToolCallOutcome;

/// Bounded wait for the listener thread when stopping.
const STOP_WAIT_TIMEOUT: Duration = Duration::from_millis(500);

/// Bounded time to close open connections when stopping (within [`STOP_WAIT_TIMEOUT`]).
const STOP_DRAIN_TIMEOUT: Duration = Duration::from_millis(300);

/// Driver time after dropping pipes so their cancelled I/O completes and the handles close.
const CANCEL_SETTLE_TIME: Duration = Duration::from_millis(20);

/// Accept errors in a row after which the listener gives up instead of spinning.
const MAX_CONSECUTIVE_ACCEPT_ERRORS: u32 = 32;

/// `CREATE_NO_WINDOW`: no console window flashes for the one-time `whoami` lookup.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

type Pipe = PipeStream<Bytes, Bytes>;

/// Local named pipe server accepting tool calls from `cresoedit --mcp` processes.
pub struct McpSocketServer {
    pipe_path: PathBuf,
    tokens: Arc<TokenStore>,
    shutdown: Option<oneshot::Sender<()>>,
    done_rx: Option<mpsc::Receiver<()>>,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for McpSocketServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpSocketServer")
            .field("pipe_path", &self.pipe_path)
            .finish_non_exhaustive()
    }
}

impl McpSocketServer {
    /// Creates a user-only named pipe and starts serving it on a background thread.
    ///
    /// # Errors
    ///
    /// Returns an I/O error if the current user's SID cannot be read, the pipe name is already
    /// taken, or the pipe, its runtime, or the listener thread cannot be created.
    pub fn start_default(tokens: Arc<TokenStore>, handler: ToolHandler) -> io::Result<Self> {
        static NEXT_SEQ: AtomicU64 = AtomicU64::new(1);
        let sid = current_user_sid()?;
        let seq = NEXT_SEQ.fetch_add(1, Ordering::Relaxed);
        let name = pipe_name(std::process::id(), seq, &random_nonce()?);
        let sddl = U16CString::from_str(user_only_sddl(&sid))
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidInput, err))?;
        let descriptor = SecurityDescriptor::deserialize(&sddl)?;

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let listener = {
            let _entered = runtime.enter();
            let mut options = PipeListenerOptions::new().path(name.as_str());
            options.security_descriptor = Some(descriptor);
            // `accept_remote` stays off: the pipe is created with PIPE_REJECT_REMOTE_CLIENTS, and
            // the first instance with FILE_FLAG_FIRST_PIPE_INSTANCE, so a squatted name fails.
            options.create_tokio_duplex::<Bytes>()?
        };

        let (shutdown_tx, shutdown_rx) = oneshot::channel();
        let (done_tx, done_rx) = mpsc::sync_channel(1);
        let thread_tokens = Arc::clone(&tokens);
        let thread = thread::Builder::new()
            .name(String::from("creso-mcp-listener"))
            .spawn(move || {
                serve(&runtime, listener, shutdown_rx, thread_tokens, handler);
                // Connections are closed by `serve`; running handlers finish on their own.
                runtime.shutdown_background();
                let _ = done_tx.try_send(());
            })?;

        Ok(Self {
            pipe_path: PathBuf::from(name),
            tokens,
            shutdown: Some(shutdown_tx),
            done_rx: Some(done_rx),
            thread: Some(thread),
        })
    }

    /// Full name of the pipe (`\\.\pipe\creso-mcp-…`), handed to agents as the endpoint.
    #[must_use]
    pub fn socket_path(&self) -> &Path {
        &self.pipe_path
    }

    /// Revokes all tokens, stops accepting, closes open connections, and waits briefly for the
    /// listener thread. The pipe name disappears with its last instance.
    pub fn stop(&mut self) {
        self.tokens.disable_and_clear();
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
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
    }
}

impl Drop for McpSocketServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn serve(
    runtime: &Runtime,
    listener: PipeListener<Bytes, Bytes>,
    mut shutdown: oneshot::Receiver<()>,
    tokens: Arc<TokenStore>,
    handler: ToolHandler,
) {
    runtime.block_on(async move {
        let slots = Arc::new(Semaphore::new(MAX_CONCURRENT_IPC_CONNECTIONS));
        let mut connections = JoinSet::new();
        let mut failures = 0_u32;
        loop {
            let accepted = tokio::select! {
                biased;
                _ = &mut shutdown => break,
                // Reap finished connections so the set only holds running ones.
                Some(_) = connections.join_next(), if !connections.is_empty() => continue,
                accepted = listener.accept() => accepted,
            };
            let stream = match accepted {
                Ok(stream) => {
                    failures = 0;
                    stream
                }
                Err(err) => {
                    failures = failures.saturating_add(1);
                    if failures >= MAX_CONSECUTIVE_ACCEPT_ERRORS {
                        error!(%err, "CresoEdit MCP pipe keeps failing; stopped accepting");
                        break;
                    }
                    warn!(%err, "CresoEdit MCP pipe accept failed");
                    continue;
                }
            };
            if let Ok(permit) = Arc::clone(&slots).try_acquire_owned() {
                let tokens = Arc::clone(&tokens);
                let handler = Arc::clone(&handler);
                connections.spawn(async move {
                    let _permit = permit;
                    handle_connection(stream, tokens, handler).await;
                });
            } else {
                connections.spawn(async move {
                    write_outcome(&stream, &ToolCallOutcome::Err(String::from(BUSY_TEXT))).await;
                });
            }
        }
        drop(listener);
        close_connections(connections).await;
    });
}

/// Aborts every open connection and keeps the I/O driver running until their pipe handles are
/// closed. A Tokio pipe only closes its handle once the driver has seen its pending I/O cancelled:
/// dropping the tasks after the runtime stopped would leave clients waiting for a reply until
/// their own timeout. Bounded by [`STOP_DRAIN_TIMEOUT`].
async fn close_connections(mut connections: JoinSet<()>) {
    connections.abort_all();
    let drained = timeout(STOP_DRAIN_TIMEOUT, async {
        while connections.join_next().await.is_some() {}
        // One more driver turn delivers the cancellations of the dropped pipes.
        tokio::time::sleep(CANCEL_SETTLE_TIME).await;
    })
    .await;
    if drained.is_err() {
        warn!("CresoEdit MCP pipe connections did not close in time");
    }
}

async fn handle_connection(stream: Pipe, tokens: Arc<TokenStore>, handler: ToolHandler) {
    let read = timeout(
        SOCKET_IO_TIMEOUT,
        read_bounded_line(&stream, MAX_IPC_REQUEST_BYTES),
    )
    .await;
    let outcome = match read {
        Ok(Ok(Some(line))) => {
            let call =
                tokio::task::spawn_blocking(move || dispatch_ipc_line(&line, &tokens, &handler));
            call.await.unwrap_or_else(|err| {
                warn!(%err, "CresoEdit MCP tool call ended abnormally");
                ToolCallOutcome::Err(String::from("The CresoEdit MCP tool call failed."))
            })
        }
        Ok(Ok(None)) => return,
        Ok(Err(err)) => {
            debug!(%err, "CresoEdit MCP pipe read failed");
            ToolCallOutcome::Err(String::from(INVALID_REQUEST_TEXT))
        }
        Err(_) => {
            debug!("CresoEdit MCP pipe read timed out");
            ToolCallOutcome::Err(String::from(INVALID_REQUEST_TEXT))
        }
    };
    write_outcome(&stream, &outcome).await;
}

/// Writes the reply line and waits (bounded) until the client has read it.
async fn write_outcome(stream: &Pipe, outcome: &ToolCallOutcome) {
    let Some(encoded) = encode_response(outcome) else {
        return;
    };
    let _ = timeout(SOCKET_IO_TIMEOUT, write_all_flushed(stream, &encoded)).await;
}

async fn write_all_flushed(stream: &Pipe, text: &str) -> io::Result<()> {
    let mut writer = stream;
    writer.write_all(text.as_bytes()).await?;
    writer.flush().await
}

async fn read_bounded_line(stream: &Pipe, limit: u64) -> io::Result<Option<String>> {
    let mut reader = BufReader::new(stream.take(limit.saturating_add(1)));
    let mut line = String::new();
    let bytes = match reader.read_line(&mut line).await {
        Ok(bytes) => bytes,
        // A client that closed its end without sending anything.
        Err(err) if err.kind() == io::ErrorKind::BrokenPipe && line.is_empty() => 0,
        Err(err) => return Err(err),
    };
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

/// Calls one tool on the running CresoEdit pipe server.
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
///
/// The token is only sent after the pipe's server process matches the process id in its name.
#[must_use]
pub fn call_socket_waiting(
    socket_path: &Path,
    token: &str,
    tool: &str,
    arguments: &Value,
    reply_timeout: Duration,
) -> ToolCallOutcome {
    let Some((name, server_pid)) = socket_path
        .to_str()
        .and_then(|name| pipe_server_pid(name).map(|pid| (name, pid)))
    else {
        return ToolCallOutcome::Err(String::from(
            "The configured CresoEdit MCP endpoint is not a CresoEdit pipe.",
        ));
    };
    let Some(request) = encode_request(token, tool, arguments) else {
        return ToolCallOutcome::Err(String::from("Failed to serialize MCP request."));
    };
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(err) => {
            return ToolCallOutcome::Err(format!(
                "Could not start the CresoEdit MCP client: {err}"
            ));
        }
    };
    runtime.block_on(call_pipe(name, server_pid, &request, reply_timeout))
}

async fn call_pipe(
    name: &str,
    server_pid: u32,
    request: &str,
    reply_timeout: Duration,
) -> ToolCallOutcome {
    let connect =
        Pipe::connect_by_path_with_wait_mode(name, ConnectWaitMode::Timeout(SOCKET_IO_TIMEOUT));
    let stream = match connect.await {
        Ok(stream) => stream,
        Err(err)
            if matches!(
                err.kind(),
                io::ErrorKind::NotFound
                    | io::ErrorKind::ConnectionRefused
                    | io::ErrorKind::TimedOut
                    | io::ErrorKind::WouldBlock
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
    if stream.server_process_id().ok() != Some(server_pid) {
        return ToolCallOutcome::Err(String::from(
            "The CresoEdit MCP pipe is served by another process; the session token was not sent.",
        ));
    }
    match timeout(SOCKET_IO_TIMEOUT, write_all_flushed(&stream, request)).await {
        Ok(Ok(())) => {}
        Ok(Err(err)) => {
            return ToolCallOutcome::Err(format!("Failed to write to CresoEdit MCP server: {err}"));
        }
        Err(_) => {
            return ToolCallOutcome::Err(String::from(
                "Timed out writing to CresoEdit MCP server.",
            ));
        }
    }
    match timeout(
        reply_timeout,
        read_bounded_line(&stream, MAX_IPC_RESPONSE_BYTES),
    )
    .await
    {
        Ok(Ok(Some(line))) => decode_response(&line),
        Ok(Ok(None)) => ToolCallOutcome::Err(String::from(
            "CresoEdit MCP server closed the connection without replying.",
        )),
        Ok(Err(err)) => ToolCallOutcome::Err(format!("Failed reading reply: {err}")),
        Err(_) => ToolCallOutcome::Err(String::from(
            "Timed out waiting for the CresoEdit MCP server's reply.",
        )),
    }
}

/// Random hex nonce that makes the pipe name unguessable for other users.
fn random_nonce() -> io::Result<String> {
    let mut bytes = [0_u8; NONCE_HEX_LEN / 2];
    getrandom::fill(&mut bytes).map_err(|err| io::Error::other(err.to_string()))?;
    Ok(hex::encode(bytes))
}

/// SID of the user running CresoEdit, looked up once per process.
fn current_user_sid() -> io::Result<String> {
    static SID: OnceLock<String> = OnceLock::new();
    if let Some(sid) = SID.get() {
        return Ok(sid.clone());
    }
    let sid = query_user_sid()?;
    Ok(SID.get_or_init(|| sid).clone())
}

/// Asks `%SystemRoot%\System32\whoami.exe` for the current user's SID (no `PATH` lookup).
fn query_user_sid() -> io::Result<String> {
    let system_root =
        std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    let mut child = Command::new(system_root.join("System32").join("whoami.exe"))
        .args(["/user", "/fo", "csv", "/nh"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()?;
    let Some(status) = child.wait_timeout(SOCKET_IO_TIMEOUT)? else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "whoami did not answer in time",
        ));
    };
    let mut output = Vec::new();
    if let Some(mut stdout) = child.stdout.take() {
        stdout.read_to_end(&mut output)?;
    }
    if !status.success() {
        return Err(io::Error::other("whoami could not read the current user"));
    }
    parse_whoami_sid(&String::from_utf8_lossy(&output)).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "whoami returned no valid user SID",
        )
    })
}

#[cfg(test)]
mod tests;
