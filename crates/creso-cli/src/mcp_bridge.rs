//! Local IPC MCP bridge for `cresocli` so orchestrating agents can call `cresoedit` delegation
//! tools (`list_delegation_targets`, `delegate_task`, `wait_for_tasks`, `get_task_status`,
//! `cancel_task`, `continue_task`) even without the desktop app running.

use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use creso_agents::creso_mcp::delegation::{
    DELEGATION_TOOLS, DelegationRequest, TOOL_LIST_DELEGATION_TARGETS, resolve_targets,
    targets_json,
};
use creso_agents::creso_mcp::model::CallerIdentity;
use creso_agents::creso_mcp::protocol::ToolCallOutcome;
use creso_agents::creso_mcp::transport::{McpSocketServer, TokenStore, ToolHandler};
use creso_agents::creso_mcp::{ToolAccess, build_launch_server};
use creso_agents::{AgentProfilesConfig, McpServer, ProviderId};
use creso_core::agent_delegation::AgentDelegationSettings;
use serde_json::Value;

use crate::wording::{errors_for_terminal, for_terminal};

/// Incoming authenticated delegation MCP request forwarded to the TUI main loop.
#[derive(Debug)]
pub(crate) struct IncomingDelegationCall {
    pub(crate) request: DelegationRequest,
    pub(crate) reply: async_channel::Sender<Result<Value, String>>,
}

/// Running local MCP socket server for one `cresocli` session.
pub(crate) struct CliMcpBridge {
    server: McpSocketServer,
    tokens: Arc<TokenStore>,
    project: PathBuf,
    chat_id: String,
    token: String,
    timeout_secs: u64,
}

impl std::fmt::Debug for CliMcpBridge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CliMcpBridge")
            .field("timeout_secs", &self.timeout_secs)
            .finish_non_exhaustive()
    }
}

/// The answer that comes within `limit`. A channel for tasks cannot wait with a limit on a thread,
/// so a thread of its own takes the answer.
fn recv_timeout<T: Send + 'static>(
    answer: async_channel::Receiver<T>,
    limit: Duration,
) -> Option<T> {
    let (tx, rx) = mpsc::sync_channel(1);
    let taker = move || {
        if let Ok(answer) = answer.recv_blocking() {
            // Nobody waits any more after the limit.
            let _ = tx.send(answer);
        }
    };
    std::thread::spawn(taker);
    rx.recv_timeout(limit).ok()
}

impl CliMcpBridge {
    /// Starts the local IPC listener and registers a session token scoped strictly to delegation.
    pub(crate) fn start(
        project: &Path,
        chat_id: &str,
        timeout_secs: u64,
        tx: mpsc::Sender<IncomingDelegationCall>,
        list_targets: Arc<dyn Fn() -> Value + Send + Sync>,
    ) -> Result<Self, String> {
        let tokens = Arc::new(TokenStore::new(true));
        let access = ToolAccess {
            inspect: false,
            delegate: true,
            propose: false,
            propose_mcp: false,
            live: false,
        };
        let token = tokens
            .register(CallerIdentity {
                chat_id: chat_id.to_owned(),
                project_root: project.to_path_buf(),
                cwd: project.to_path_buf(),
                access,
            })
            .map_err(|err| format!("failed to register MCP token: {err}"))?;

        let wait_limit = Duration::from_secs(timeout_secs.saturating_add(30));
        let handler: ToolHandler = Arc::new(move |_caller, tool, arguments| {
            if !DELEGATION_TOOLS.contains(&tool.as_str()) {
                return ToolCallOutcome::Err(format!("Tool not available in cresocli: {tool}"));
            }
            if tool == TOOL_LIST_DELEGATION_TARGETS {
                return ToolCallOutcome::Ok(list_targets().to_string());
            }
            let request = match DelegationRequest::parse(&tool, &arguments) {
                Ok(req) => req,
                Err(err) => return ToolCallOutcome::Err(err),
            };
            let (reply_tx, reply_rx) = async_channel::bounded(1);
            if tx
                .send(IncomingDelegationCall {
                    request,
                    reply: reply_tx,
                })
                .is_err()
            {
                return ToolCallOutcome::Err(String::from("The cresocli session has ended."));
            }
            match recv_timeout(reply_rx, wait_limit) {
                Some(Ok(val)) => ToolCallOutcome::Ok(errors_for_terminal(val).to_string()),
                Some(Err(err)) => ToolCallOutcome::Err(for_terminal(&err)),
                None => ToolCallOutcome::Err(String::from("Delegation request timed out.")),
            }
        });

        let server = McpSocketServer::start_default(Arc::clone(&tokens), handler)
            .map_err(|err| format!("failed to start local MCP socket: {err}"))?;
        Ok(Self {
            server,
            tokens,
            project: project.to_path_buf(),
            chat_id: chat_id.to_owned(),
            token,
            timeout_secs,
        })
    }

    /// Builds the [`McpServer`] entry pointing at `cresocli --mcp` to attach to the parent session.
    pub(crate) fn launch_server(&self) -> Result<McpServer, String> {
        let exe = std::env::current_exe()
            .map_err(|err| format!("failed to resolve cresocli executable path: {err}"))?;
        let access = ToolAccess {
            inspect: false,
            delegate: true,
            propose: false,
            propose_mcp: false,
            live: false,
        };
        Ok(build_launch_server(
            &exe,
            self.server.socket_path(),
            &self.token,
            access,
            self.timeout_secs,
        ))
    }
}

impl Drop for CliMcpBridge {
    fn drop(&mut self) {
        self.tokens.revoke_chat(&self.project, &self.chat_id);
        self.tokens.disable_and_clear();
        self.server.stop();
    }
}

/// Builds the JSON payload returned by `list_delegation_targets`.
pub(crate) fn build_targets_payload(
    settings: &AgentDelegationSettings,
    profiles: &AgentProfilesConfig,
    chat_provider: Option<ProviderId>,
) -> Value {
    let resolved = resolve_targets(settings, profiles);
    targets_json(&resolved, settings, chat_provider, |_| None)
}
