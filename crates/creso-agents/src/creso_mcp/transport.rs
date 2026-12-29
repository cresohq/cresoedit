//! Local per-user IPC server, per-session token store, and stdio MCP bridge client.
//!
//! The endpoint is a Unix domain socket in a private folder on Unix and a named
//! pipe that only the current user may open on Windows. Both speak the same
//! protocol: one JSON request line, one JSON reply line, one connection per tool call.

#[cfg(windows)]
mod named_pipe;
#[cfg(any(windows, test))]
mod pipe_identity;
#[cfg(unix)]
mod unix_socket;

use std::collections::HashMap;
use std::io::{self, BufRead as _, BufReader, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(windows)]
pub use named_pipe::{McpSocketServer, call_socket, call_socket_waiting};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use subtle::ConstantTimeEq as _;
use tracing::warn;
#[cfg(unix)]
pub use unix_socket::{McpSocketServer, call_socket, call_socket_waiting, private_socket_dir};

use super::delegation::DELEGATION_TOOLS;
use super::docs;
use super::live::{LIVE_TOOLS, LIVE_WAIT_SECS};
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
const MAX_CONCURRENT_IPC_CONNECTIONS: usize = 16;

/// Reply when [`MAX_CONCURRENT_IPC_CONNECTIONS`] requests are already running.
const BUSY_TEXT: &str = "Too many concurrent CresoEdit MCP requests.";

/// Reply when a request could not be read (timeout, invalid UTF-8, or over the size limit).
const INVALID_REQUEST_TEXT: &str = "Invalid or oversized request.";

/// Reply of the bridge when no server listens at the configured endpoint.
const NOT_RUNNING_TEXT: &str = "CresoEdit MCP server is disabled or CresoEdit is not running.";

/// JSON line sent from `cresoedit --mcp` to the running CresoEdit listener.
#[derive(Serialize, Deserialize)]
struct IpcRequest {
    token: String,
    tool: String,
    arguments: Value,
}

/// JSON line sent back by CresoEdit over the local endpoint.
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

/// How long a call waits for its token to be known.
const TOKEN_WAIT: Duration = Duration::from_secs(1);

/// Thread-safe registry of active per-session bearer tokens.
pub struct TokenStore {
    state: Mutex<TokenState>,
    /// Woken for every new token.
    allowed: Condvar,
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
            .finish_non_exhaustive()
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
            allowed: Condvar::new(),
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
        self.allow(token.clone(), caller);
        Ok(token)
    }

    /// Binds `token` to `caller`, replacing any prior token for the same chat.
    pub fn allow(&self, token: String, caller: CallerIdentity) {
        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        guard.tokens.retain(|_, existing| {
            !(existing.chat_id == caller.chat_id && existing.project_root == caller.project_root)
        });
        guard.tokens.insert(token, caller);
        drop(guard);
        self.allowed.notify_all();
    }

    /// Like [`Self::verify`], but waits a moment for a token that is not known yet: the program
    /// that starts the agent tells this one about it at the same time.
    #[must_use]
    pub fn verify_soon(&self, candidate: &str) -> TokenCheck {
        let deadline = Instant::now() + TOKEN_WAIT;
        loop {
            let guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            let check = guard.check(candidate);
            let left = deadline.saturating_duration_since(Instant::now());
            if !matches!(check, TokenCheck::Invalid) || candidate.is_empty() || left.is_zero() {
                return check;
            }
            drop(self.allowed.wait_timeout(guard, left));
        }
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
        guard.check(candidate)
    }
}

impl TokenState {
    fn check(&self, candidate: &str) -> TokenCheck {
        if !self.enabled {
            return TokenCheck::Disabled;
        }
        if candidate.is_empty() {
            return TokenCheck::Invalid;
        }
        let candidate_bytes = candidate.as_bytes();
        let mut matched: Option<CallerIdentity> = None;
        for (stored, caller) in &self.tokens {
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

/// Authenticates one request line and runs its tool when the caller's token allows it.
fn dispatch_ipc_line(line: &str, tokens: &TokenStore, handler: &ToolHandler) -> ToolCallOutcome {
    let Ok(request) = serde_json::from_str::<IpcRequest>(line) else {
        return ToolCallOutcome::Err(String::from("Malformed IPC request."));
    };
    match tokens.verify_soon(&request.token) {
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

/// Encodes the request line (with its trailing newline) the bridge sends for one tool call.
fn encode_request(token: &str, tool: &str, arguments: &Value) -> Option<String> {
    let request = IpcRequest {
        token: token.to_owned(),
        tool: tool.to_owned(),
        arguments: arguments.clone(),
    };
    serde_json::to_string(&request)
        .ok()
        .map(|encoded| encoded + "\n")
}

/// Encodes the reply line (with its trailing newline) the server sends for `outcome`.
fn encode_response(outcome: &ToolCallOutcome) -> Option<String> {
    let response = IpcResponse {
        ok: !outcome.is_error(),
        text: outcome.text().to_owned(),
    };
    serde_json::to_string(&response)
        .ok()
        .map(|encoded| encoded + "\n")
}

/// Decodes a reply line read by the bridge.
fn decode_response(line: &str) -> ToolCallOutcome {
    match serde_json::from_str::<IpcResponse>(line) {
        Ok(resp) if resp.ok => ToolCallOutcome::Ok(resp.text),
        Ok(resp) => ToolCallOutcome::Err(resp.text),
        Err(_) => ToolCallOutcome::Err(String::from(
            "CresoEdit MCP server returned an invalid response.",
        )),
    }
}

/// Whether a line read under a `limit + 1` byte cap exceeded `limit`.
fn exceeds_limit(line: &str, limit: u64) -> bool {
    u64::try_from(line.len()).unwrap_or(u64::MAX) > limit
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
        if exceeds_limit(&line, MAX_STDIO_LINE_BYTES) {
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

/// Endpoint, token, and tool groups of one `cresoedit --mcp` bridge process.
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
                name if LIVE_TOOLS.contains(&name) => Duration::from_secs(LIVE_WAIT_SECS),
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
    call_socket_waiting(socket, token, tool, arguments, wait)
}

#[cfg(test)]
mod tests;
