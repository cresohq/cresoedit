//! Local Unix domain socket server, per-session token store, and stdio MCP bridge client.

use std::collections::HashMap;
use std::io::{self, BufRead as _, BufReader, Read as _, Write as _};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, PermissionsExt as _};
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use subtle::ConstantTimeEq as _;
use tracing::{debug, warn};

use super::delegation::DELEGATION_TOOLS;
use super::docs;
use super::model::CallerIdentity;
use super::protocol::{ToolCallOutcome, handle_jsonrpc_line_for};
use super::setup::TOOL_PROPOSE_CHANGES;
use super::{
    DELEGATE_TIMEOUT_MARGIN_SECS, MCP_DELEGATE_TIMEOUT_ENV, MCP_SOCKET_ENV, MCP_TOKEN_ENV,
    MCP_TOOLS_ENV, PROPOSAL_WAIT_SECS, ToolAccess,
};

/// Per-connection socket I/O timeout so a hung peer never stalls a bridge or worker thread.
pub const SOCKET_IO_TIMEOUT: Duration = Duration::from_secs(5);

/// Maximum incoming IPC request size in bytes (512 KiB, room for a full proposal of changes).
const MAX_IPC_REQUEST_BYTES: u64 = 512 * 1024;

/// Maximum incoming MCP stdio JSON-RPC line size in bytes (1 MiB).
const MAX_STDIO_LINE_BYTES: u64 = 1024 * 1024;

/// Maximum IPC response size read by the stdio bridge client (4 MiB).
const MAX_IPC_RESPONSE_BYTES: u64 = 4 * 1024 * 1024;

/// Maximum concurrent IPC handler threads so one stalled client cannot block other agents.
#[cfg(unix)]
const MAX_CONCURRENT_IPC_CONNECTIONS: usize = 16;

/// Bounded wait when stopping the accept thread in case the socket file was unlinked externally.
#[cfg(unix)]
const STOP_WAIT_TIMEOUT: Duration = Duration::from_millis(500);

/// Maximum safe Unix domain socket path length (macOS `sun_path` is 104 bytes incl. NUL).
#[cfg(unix)]
const MAX_SOCKET_DIR_LEN: usize = 72;

/// JSON line sent from `cresoedit --mcp` to the running CresoEdit socket listener.
#[derive(Serialize, Deserialize)]
struct IpcRequest {
    token: String,
    tool: String,
    arguments: Value,
}

/// JSON line sent back by CresoEdit over the local socket.
#[derive(Debug, Serialize, Deserialize)]
struct IpcResponse {
    ok: bool,
    text: String,
}

/// Result of validating a bearer token against [`TokenStore`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenCheck {
    /// Token matched a registered session.
    Valid(CallerIdentity),
    /// The CresoEdit MCP server was disabled.
    Disabled,
    /// Token was missing, unknown, or revoked.
    Invalid,
}

struct TokenState {
    enabled: bool,
    tokens: HashMap<String, CallerIdentity>,
}

/// Thread-safe registry of active per-session bearer tokens.
pub struct TokenStore {
    state: Mutex<TokenState>,
}

impl std::fmt::Debug for TokenStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let count = self
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .tokens
            .len();
        f.debug_struct("TokenStore")
            .field("active_tokens", &count)
            .finish()
    }
}

impl Default for TokenStore {
    fn default() -> Self {
        Self::new(true)
    }
}

impl TokenStore {
    /// Creates a new token store with the given initial `enabled` state.
    #[must_use]
    pub fn new(enabled: bool) -> Self {
        Self {
            state: Mutex::new(TokenState {
                enabled,
                tokens: HashMap::new(),
            }),
        }
    }

    /// Generates a fresh 256-bit hex token and binds it to `caller`, replacing any prior token
    /// for the same `(project_root, chat_id)` so reconnects never leak tokens.
    ///
    /// # Errors
    ///
    /// Returns an I/O error if OS randomness fails.
    pub fn register(&self, caller: CallerIdentity) -> io::Result<String> {
        let token = generate_token()?;
        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        guard.tokens.retain(|_, existing| {
            !(existing.chat_id == caller.chat_id && existing.project_root == caller.project_root)
        });
        guard.tokens.insert(token.clone(), caller);
        Ok(token)
    }

    /// Removes every token belonging to `chat_id` in `project_root`.
    pub fn revoke_chat(&self, project_root: &Path, chat_id: &str) {
        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        guard.tokens.retain(|_, caller| {
            !(caller.chat_id == chat_id && caller.project_root == project_root)
        });
    }

    /// Marks the server disabled and clears all issued tokens.
    pub fn disable_and_clear(&self) {
        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        guard.enabled = false;
        guard.tokens.clear();
    }

    /// Validates `candidate` in constant time across equal-length stored tokens.
    #[must_use]
    pub fn verify(&self, candidate: &str) -> TokenCheck {
        let guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if !guard.enabled {
            return TokenCheck::Disabled;
        }
        if candidate.is_empty() {
            return TokenCheck::Invalid;
        }
        let candidate_bytes = candidate.as_bytes();
        let mut matched: Option<CallerIdentity> = None;
        for (stored, caller) in &guard.tokens {
            let stored_bytes = stored.as_bytes();
            if stored_bytes.len() == candidate_bytes.len()
                && bool::from(stored_bytes.ct_eq(candidate_bytes))
            {
                matched = Some(caller.clone());
            }
        }
        matched.map_or(TokenCheck::Invalid, TokenCheck::Valid)
    }
}

/// Generates a 256-bit cryptographically random hex token.
///
/// # Errors
///
/// Returns an I/O error if the OS RNG fails.
pub fn generate_token() -> io::Result<String> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes).map_err(|err| io::Error::other(err.to_string()))?;
    Ok(hex::encode(bytes))
}

/// Callback invoked on the server worker thread for each authenticated tool call.
pub type ToolHandler = Arc<dyn Fn(CallerIdentity, String, Value) -> ToolCallOutcome + Send + Sync>;

/// Local Unix socket server accepting tool calls from `cresoedit --mcp` processes.
#[cfg(unix)]
pub struct McpSocketServer {
    socket_path: PathBuf,
    tokens: Arc<TokenStore>,
    stopped: Arc<AtomicBool>,
    done_rx: Option<mpsc::Receiver<()>>,
    thread: Option<JoinHandle<()>>,
}

#[cfg(unix)]
impl std::fmt::Debug for McpSocketServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpSocketServer")
            .field("socket_path", &self.socket_path)
            .finish_non_exhaustive()
    }
}

#[cfg(unix)]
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

#[cfg(unix)]
impl Drop for McpSocketServer {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(unix)]
struct ActiveConnectionGuard(Arc<AtomicUsize>);

#[cfg(unix)]
impl Drop for ActiveConnectionGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

#[cfg(unix)]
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
                    let busy = IpcResponse {
                        ok: false,
                        text: String::from("Too many concurrent CresoEdit MCP requests."),
                    };
                    if let Ok(encoded) = serde_json::to_string(&busy) {
                        let _ = writeln!(stream, "{encoded}");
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

#[cfg(unix)]
fn handle_connection(mut stream: UnixStream, tokens: &TokenStore, handler: &ToolHandler) {
    let _ = stream.set_read_timeout(Some(SOCKET_IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(SOCKET_IO_TIMEOUT));

    let outcome = match read_bounded_line(&stream, MAX_IPC_REQUEST_BYTES) {
        Ok(Some(line)) => dispatch_ipc_line(&line, tokens, handler),
        Ok(None) => return,
        Err(err) => {
            debug!(%err, "CresoEdit MCP socket read failed");
            ToolCallOutcome::Err(String::from("Invalid or oversized request."))
        }
    };

    let response = IpcResponse {
        ok: !outcome.is_error(),
        text: outcome.text().to_owned(),
    };
    if let Ok(encoded) = serde_json::to_string(&response) {
        let _ = writeln!(stream, "{encoded}");
        let _ = stream.flush();
    }
}

fn dispatch_ipc_line(line: &str, tokens: &TokenStore, handler: &ToolHandler) -> ToolCallOutcome {
    let Ok(request) = serde_json::from_str::<IpcRequest>(line) else {
        return ToolCallOutcome::Err(String::from("Malformed IPC request."));
    };
    match tokens.verify(&request.token) {
        TokenCheck::Valid(caller) if caller.access.allows(&request.tool) => {
            handler(caller, request.tool, request.arguments)
        }
        TokenCheck::Valid(_) => ToolCallOutcome::Err(format!(
            "The tool `{}` is not available in this chat.",
            request.tool
        )),
        TokenCheck::Disabled => ToolCallOutcome::Err(String::from(
            "CresoEdit MCP server is disabled in Settings → MCP Servers.",
        )),
        TokenCheck::Invalid => ToolCallOutcome::Err(String::from(
            "Invalid or expired CresoEdit MCP session token.",
        )),
    }
}

fn read_bounded_line<R: io::Read>(reader: R, limit: u64) -> io::Result<Option<String>> {
    let mut limited = BufReader::new(reader.take(limit.saturating_add(1)));
    let mut line = String::new();
    let bytes = limited.read_line(&mut line)?;
    if bytes == 0 {
        return Ok(None);
    }
    if u64::try_from(line.len()).unwrap_or(u64::MAX) > limit {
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
#[cfg(unix)]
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
#[cfg(unix)]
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
#[cfg(unix)]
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
            return ToolCallOutcome::Err(String::from(
                "CresoEdit MCP server is disabled or CresoEdit is not running.",
            ));
        }
        Err(err) => {
            return ToolCallOutcome::Err(format!(
                "Could not connect to CresoEdit MCP server: {err}"
            ));
        }
    };
    let _ = stream.set_read_timeout(Some(reply_timeout));
    let _ = stream.set_write_timeout(Some(SOCKET_IO_TIMEOUT));

    let request = IpcRequest {
        token: token.to_owned(),
        tool: tool.to_owned(),
        arguments: arguments.clone(),
    };
    let Ok(encoded) = serde_json::to_string(&request) else {
        return ToolCallOutcome::Err(String::from("Failed to serialize MCP request."));
    };
    if let Err(err) = writeln!(stream, "{encoded}").and_then(|()| stream.flush()) {
        return ToolCallOutcome::Err(format!("Failed to write to CresoEdit MCP server: {err}"));
    }

    match read_bounded_line(&stream, MAX_IPC_RESPONSE_BYTES) {
        Ok(Some(line)) => match serde_json::from_str::<IpcResponse>(&line) {
            Ok(resp) if resp.ok => ToolCallOutcome::Ok(resp.text),
            Ok(resp) => ToolCallOutcome::Err(resp.text),
            Err(_) => ToolCallOutcome::Err(String::from(
                "CresoEdit MCP server returned an invalid response.",
            )),
        },
        Ok(None) => ToolCallOutcome::Err(String::from(
            "CresoEdit MCP server closed the connection without replying.",
        )),
        Err(err) => ToolCallOutcome::Err(format!("Timed out or failed reading reply: {err}")),
    }
}

/// Runs the stdio MCP JSON-RPC loop, forwarding `tools/call` to the running CresoEdit instance.
///
/// Each `tools/call` runs on its own thread, so a long delegated run never holds up other calls
/// (including parallel delegations) of the same agent.
///
/// # Errors
///
/// Returns an I/O error if reading stdin or writing stdout fails.
pub fn run_stdio_bridge() -> io::Result<()> {
    let config = Arc::new(BridgeConfig {
        socket: std::env::var_os(MCP_SOCKET_ENV).map(PathBuf::from),
        token: std::env::var(MCP_TOKEN_ENV).ok(),
        access: ToolAccess::from_env(std::env::var(MCP_TOOLS_ENV).ok().as_deref()),
        delegate_wait: delegate_wait(std::env::var(MCP_DELEGATE_TIMEOUT_ENV).ok().as_deref()),
    });

    let stdin = io::stdin();
    let mut reader = BufReader::new(stdin.lock());
    loop {
        let mut line = String::new();
        let bytes = (&mut reader)
            .take(MAX_STDIO_LINE_BYTES.saturating_add(1))
            .read_line(&mut line)?;
        if bytes == 0 {
            break;
        }
        if u64::try_from(line.len()).unwrap_or(u64::MAX) > MAX_STDIO_LINE_BYTES {
            let reply = serde_json::json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": { "code": -32600, "message": "Request line exceeds size limit" },
            });
            write_reply(&reply)?;
            // Drain the remainder of the oversized line until newline or EOF.
            let mut discard = Vec::new();
            let _ = reader.read_until(b'\n', &mut discard);
            continue;
        }
        if is_tool_call(&line) {
            let config = Arc::clone(&config);
            let spawned = thread::Builder::new()
                .name(String::from("creso-mcp-call"))
                .spawn(move || {
                    if let Some(reply) = config.handle(&line) {
                        let _ = write_reply(&reply);
                    }
                });
            if let Err(err) = spawned {
                warn!(%err, "Could not start a CresoEdit MCP call thread");
            }
            continue;
        }
        if let Some(reply) = config.handle(&line) {
            write_reply(&reply)?;
        }
    }
    Ok(())
}

/// Socket, token, and tool groups of one `cresoedit --mcp` bridge process.
struct BridgeConfig {
    socket: Option<PathBuf>,
    token: Option<String>,
    access: ToolAccess,
    delegate_wait: Duration,
}

impl BridgeConfig {
    fn handle(&self, line: &str) -> Option<Value> {
        let version = env!("CARGO_PKG_VERSION");
        handle_jsonrpc_line_for(line, version, self.access, &mut |tool, arguments| {
            // The documentation is embedded in this binary: no need to ask CresoEdit.
            if let Some(outcome) = docs::call_tool(tool, arguments) {
                return outcome;
            }
            let wait = match tool {
                name if DELEGATION_TOOLS.contains(&name) => self.delegate_wait,
                TOOL_PROPOSE_CHANGES => Duration::from_secs(PROPOSAL_WAIT_SECS),
                _ => SOCKET_IO_TIMEOUT,
            };
            call_configured_socket(
                self.socket.as_deref(),
                self.token.as_deref(),
                tool,
                arguments,
                wait,
            )
        })
    }
}

/// How long the bridge waits for a delegated run: its time limit plus a margin, so CresoEdit's
/// own timeout answers first.
fn delegate_wait(timeout_secs: Option<&str>) -> Duration {
    let secs = timeout_secs
        .and_then(|value| value.trim().parse::<u64>().ok())
        .unwrap_or(15 * 60);
    Duration::from_secs(secs.saturating_add(DELEGATE_TIMEOUT_MARGIN_SECS))
}

/// Whether a JSON-RPC line is a `tools/call` request (cheap check before parsing it fully).
fn is_tool_call(line: &str) -> bool {
    serde_json::from_str::<Value>(line).is_ok_and(|message| {
        message.get("id").is_some()
            && message.get("method").and_then(Value::as_str) == Some("tools/call")
    })
}

fn write_reply(reply: &Value) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "{reply}")?;
    stdout.flush()
}

fn call_configured_socket(
    socket: Option<&Path>,
    token: Option<&str>,
    tool: &str,
    arguments: &Value,
    wait: Duration,
) -> ToolCallOutcome {
    let (Some(socket), Some(token)) = (socket, token) else {
        return ToolCallOutcome::Err(String::from(
            "CresoEdit MCP server is not configured (missing socket or session token).",
        ));
    };
    #[cfg(unix)]
    {
        call_socket_waiting(socket, token, tool, arguments, wait)
    }
    #[cfg(not(unix))]
    {
        let _ = (socket, token, tool, arguments, wait);
        ToolCallOutcome::Err(String::from(
            "CresoEdit MCP server local transport is not supported on this platform.",
        ))
    }
}
