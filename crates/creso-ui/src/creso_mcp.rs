//! Built-in CresoEdit MCP server service for GPUI.
//!
//! Unused means free: while `config.cresoedit_mcp_server` is off, no global is created, no socket
//! is bound, no listener thread or query task runs, and nothing is attached to sessions.
//!
//! When enabled, a background local listener (Unix socket or Windows named pipe) handles
//! authentication and tool formatting off the UI thread, requesting in-memory snapshots from a
//! single demand-driven foreground task only when an agent actually invokes a tool. Agent snapshots are revision-cached (`Arc`) and never
//! trigger `cx.notify()` or filesystem I/O on the UI thread.

mod delegation;
pub(crate) mod setup;
mod snapshots;
pub(crate) use delegation::wanted as delegation_wanted;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{SystemTime, UNIX_EPOCH};

use creso_agents::SessionLaunchSpec;
use creso_agents::creso_mcp::delegation::DELEGATION_TOOLS;
use creso_agents::creso_mcp::model::{
    AgentSnapshotEntry, CallerIdentity, DiagnosticsSnapshot, EditorSnapshot,
    filter_and_format_agents, format_diagnostics, format_editor_state,
};
use creso_agents::creso_mcp::protocol::ToolCallOutcome;
use creso_agents::creso_mcp::setup::{TOOL_GET_SETTINGS, TOOL_OPEN_SETTINGS, TOOL_PROPOSE_CHANGES};
use creso_agents::creso_mcp::transport::{McpSocketServer, SOCKET_IO_TIMEOUT, TokenStore};
use creso_agents::creso_mcp::{
    CRESOEDIT_MCP_SERVER_KEY, TOOL_GET_DIAGNOSTICS, TOOL_GET_EDITOR_STATE, TOOL_LIST_ACTIVE_AGENTS,
    ToolAccess, build_launch_server,
};
use gpui_kit::{App, BorrowAppContext as _, Global, Task};
use serde_json::Value;
use tracing::{info, warn};

/// Foreground query sent by a background socket worker only when an agent calls a tool.
enum McpQuery {
    ListActiveAgents {
        reply: mpsc::SyncSender<Arc<[AgentSnapshotEntry]>>,
    },
    GetEditorState {
        raw_cwd: PathBuf,
        canonical_cwd: PathBuf,
        reply: mpsc::SyncSender<EditorSnapshot>,
    },
    GetDiagnostics {
        raw_cwd: PathBuf,
        canonical_cwd: PathBuf,
        reply: mpsc::SyncSender<DiagnosticsSnapshot>,
    },
    /// Delegation tools; answered by [`delegation::answer`].
    Delegation(delegation::DelegationQuery),
    /// Settings tools; answered by [`setup::answer`].
    Setup(Box<setup::SetupQuery>),
}

/// Active socket server, executable path, and query task while the setting is enabled.
///
/// `query_task` is declared first so Rust drops it (closing `query_rx` on the GPUI thread) before
/// `server` stops and joins the `creso-mcp-listener` OS thread.
struct RunningServer {
    query_task: Task<()>,
    executable: PathBuf,
    socket_path: PathBuf,
    tokens: Arc<TokenStore>,
    server: McpSocketServer,
}

impl RunningServer {
    /// Cancels the foreground query task on the GPUI thread and disables tokens before handing the
    /// socket listener to the background executor to stop.
    fn into_background_stopper(self) -> McpSocketServer {
        let Self {
            query_task,
            tokens,
            server,
            ..
        } = self;
        drop(query_task);
        tokens.disable_and_clear();
        server
    }
}

/// Process-wide service for CresoEdit's built-in MCP server.
pub(crate) struct CresoMcpService {
    /// The socket runs: the read-only tools or delegation are on.
    enabled: bool,
    /// Tool groups new chats get: the read-only tools (Settings → MCP Servers → CresoEdit MCP
    /// server), delegation (on with at least one allowed target), and proposing setup changes
    /// (Settings → Agents).
    groups: ToolAccess,
    generation: u64,
    running: Option<RunningServer>,
    /// Revision-cached snapshot of all chats so repeated calls do zero work when unchanged.
    pub(super) agents_cache: Option<(u64, Arc<[AgentSnapshotEntry]>)>,
}

impl Global for CresoMcpService {}

/// Stops the running socket server; sessions get the server removed on their next start.
fn stop_server(cx: &mut App) {
    let stopped = cx.update_global::<CresoMcpService, _>(|svc, _| {
        svc.enabled = false;
        svc.generation = svc.generation.wrapping_add(1);
        svc.agents_cache = None;
        svc.running.take()
    });
    if let Some(running) = stopped {
        let mut server = running.into_background_stopper();
        cx.background_executor()
            .spawn(async move {
                server.stop();
            })
            .detach();
        info!("Stopped CresoEdit MCP server");
    }
    crate::extension_mcp::mark_changed_sessions(cx);
}

/// The tool groups `config` turns on: the read-only tools, delegation, proposing setup
/// changes, and proposing MCP servers.
pub(crate) fn groups_from_config(config: &creso_core::AppConfig) -> ToolAccess {
    ToolAccess {
        inspect: config.cresoedit_mcp_server,
        delegate: config.agent_delegation.is_active(),
        propose: config.agent_setup_changes,
        propose_mcp: config.agent_setup_mcp_servers,
        live: false,
    }
}

/// `requested` with proposing only on top of the read-only tools, and proposing MCP servers
/// only on top of proposing.
const fn effective_groups(requested: ToolAccess) -> ToolAccess {
    let propose = requested.inspect && requested.propose;
    ToolAccess {
        inspect: requested.inspect,
        delegate: requested.delegate,
        propose,
        propose_mcp: propose && requested.propose_mcp,
        live: false,
    }
}

/// Reconciles the built-in MCP server with the requested groups: the read-only tools setting
/// (`inspect`), whether delegation is on (`delegate`), whether chats may propose setup changes
/// (`propose`, only with the read-only tools), and whether those may add MCP servers
/// (`propose_mcp`, only with `propose`). The socket runs while `inspect` or `delegate` is on.
///
/// Unused means free: calling with both `false` before the service has ever started creates no
/// global and spawns no tasks.
pub(crate) fn apply_setting(requested: ToolAccess, cx: &mut App) {
    let groups = effective_groups(requested);
    let enabled = groups.inspect || groups.delegate;
    let groups_changed = cx.has_global::<CresoMcpService>()
        && cx.update_global::<CresoMcpService, _>(|svc, _| {
            let changed = svc.groups != groups;
            svc.groups = groups;
            changed
        });
    let currently_enabled = cx
        .try_global::<CresoMcpService>()
        .is_some_and(|svc| svc.enabled);
    if enabled == currently_enabled {
        if groups_changed {
            crate::extension_mcp::mark_changed_sessions(cx);
        }
        return;
    }

    if !enabled {
        stop_server(cx);
        return;
    }

    let generation = if cx.has_global::<CresoMcpService>() {
        cx.update_global::<CresoMcpService, _>(|svc, _| {
            svc.enabled = true;
            svc.generation = svc.generation.wrapping_add(1);
            svc.generation
        })
    } else {
        cx.set_global(CresoMcpService {
            enabled: true,
            groups,
            generation: 1,
            running: None,
            agents_cache: None,
        });
        1
    };

    let (query_tx, query_rx) = async_channel::bounded::<McpQuery>(64);
    let tokens = Arc::new(TokenStore::new(true));
    let server_tokens = Arc::clone(&tokens);
    let handler: creso_agents::creso_mcp::transport::ToolHandler =
        Arc::new(move |caller, tool, arguments| {
            handle_tool_call_on_worker(&query_tx, &caller, &tool, &arguments)
        });

    let start_task = cx.background_executor().spawn(async move {
        let executable = std::env::current_exe()?;
        let server = McpSocketServer::start_default(server_tokens, handler)?;
        Ok::<(PathBuf, McpSocketServer), std::io::Error>((executable, server))
    });

    cx.spawn(async move |cx| {
        let started = start_task.await;
        cx.update(|cx| {
            let is_current = cx
                .try_global::<CresoMcpService>()
                .is_some_and(|svc| svc.enabled && svc.generation == generation);
            match started {
                Ok((executable, mut server)) => {
                    if !is_current {
                        cx.background_executor()
                            .spawn(async move {
                                server.stop();
                            })
                            .detach();
                        return;
                    }
                    let socket_path = server.socket_path().to_path_buf();
                    let query_task = spawn_query_task(query_rx, cx);
                    info!(socket = %socket_path.display(), "Started CresoEdit MCP server");
                    cx.update_global::<CresoMcpService, _>(|svc, _| {
                        svc.running = Some(RunningServer {
                            query_task,
                            executable,
                            socket_path,
                            tokens,
                            server,
                        });
                    });
                    crate::extension_mcp::mark_changed_sessions(cx);
                }
                Err(err) => {
                    warn!(%err, "Could not start CresoEdit MCP server");
                    if is_current {
                        cx.update_global::<CresoMcpService, _>(|svc, _| {
                            // Reset enabled so a later toggle or config reload can retry cleanly.
                            svc.enabled = false;
                            svc.running = None;
                        });
                    }
                }
            }
        });
    })
    .detach();
}

/// Stops the socket listener cleanly during app shutdown.
pub(crate) fn shutdown(cx: &mut App) -> Task<()> {
    let background = cx.background_executor().clone();
    let stopped = if cx.has_global::<CresoMcpService>() {
        cx.update_global::<CresoMcpService, _>(|svc, _| {
            svc.enabled = false;
            svc.generation = svc.generation.wrapping_add(1);
            svc.agents_cache = None;
            svc.running.take()
        })
    } else {
        None
    };
    let server = stopped.map(RunningServer::into_background_stopper);
    background.spawn(async move {
        if let Some(mut server) = server {
            server.stop();
        }
    })
}

/// Returns `true` when the read-only tools are running and ready to attach to local sessions.
#[must_use]
pub(crate) fn is_active(cx: &App) -> bool {
    cx.try_global::<CresoMcpService>()
        .is_some_and(|svc| svc.enabled && svc.groups.inspect && svc.running.is_some())
}

/// Attaches the built-in `cresoedit` MCP server to `spec` for a local non-oneshot session, with
/// the read-only tools when they are on and the delegation tools when the chat turned
/// delegation on.
///
/// Returns the tool groups attached (empty when none). Reads memory only (no filesystem I/O).
pub(crate) fn attach_builtin(
    spec: &mut SessionLaunchSpec,
    project_root: &Path,
    run_cwd: &Path,
    chat_id: &str,
    cx: &App,
) -> ToolAccess {
    if spec.oneshot_text
        || creso_ssh::RemotePath::parse(project_root).is_some()
        || creso_ssh::RemotePath::parse(run_cwd).is_some()
    {
        return ToolAccess::default();
    }
    let Some(svc) = cx.try_global::<CresoMcpService>().filter(|svc| svc.enabled) else {
        return ToolAccess::default();
    };
    let Some(running) = svc.running.as_ref() else {
        return ToolAccess::default();
    };
    // Unattended runs (Pilot, routines) have nobody watching for a dialog.
    let propose = svc.groups.propose && spec.access == creso_agents::SessionAccess::Interactive;
    let access = ToolAccess {
        inspect: svc.groups.inspect,
        delegate: svc.groups.delegate
            && crate::agent_registry::AgentRegistry::chat_delegation_enabled(
                project_root,
                chat_id,
                cx,
            ),
        propose,
        propose_mcp: propose && svc.groups.propose_mcp,
        live: false,
    };
    if access.is_empty() {
        return access;
    }
    let caller = CallerIdentity {
        chat_id: chat_id.to_owned(),
        project_root: project_root.to_path_buf(),
        cwd: run_cwd.to_path_buf(),
        access,
    };
    let token = match running.tokens.register(caller) {
        Ok(token) => token,
        Err(err) => {
            warn!(%err, "Could not generate per-session token for CresoEdit MCP server");
            return ToolAccess::default();
        }
    };
    spec.mcp_servers
        .retain(|server| server.key != CRESOEDIT_MCP_SERVER_KEY);
    spec.mcp_servers.push(build_launch_server(
        &running.executable,
        &running.socket_path,
        &token,
        access,
        delegation::timeout_secs(),
    ));
    access
}

/// Revokes any tokens issued for `chat_id` in `project_root` (no filesystem I/O).
pub(crate) fn revoke_chat(project_root: &Path, chat_id: &str, cx: &App) {
    let Some(running) = cx
        .try_global::<CresoMcpService>()
        .and_then(|svc| svc.running.as_ref())
    else {
        return;
    };
    running.tokens.revoke_chat(project_root, chat_id);
}

/// Runs on a background socket worker thread: canonicalizes paths off the UI thread, asks the
/// foreground task for an in-memory snapshot with a bounded timeout, and formats the response.
#[expect(
    clippy::disallowed_methods,
    reason = "runs on a background socket worker thread"
)]
fn handle_tool_call_on_worker(
    query_tx: &async_channel::Sender<McpQuery>,
    caller: &CallerIdentity,
    tool: &str,
    arguments: &Value,
) -> ToolCallOutcome {
    // The bridge answers the documentation tools itself; this covers direct socket callers.
    if let Some(outcome) = creso_agents::creso_mcp::docs::call_tool(tool, arguments) {
        return outcome;
    }
    match tool {
        TOOL_LIST_ACTIVE_AGENTS => {
            let (reply_tx, reply_rx) = mpsc::sync_channel(1);
            if query_tx
                .send_blocking(McpQuery::ListActiveAgents { reply: reply_tx })
                .is_err()
            {
                return ToolCallOutcome::Err(String::from(
                    "CresoEdit MCP server is disabled or shutting down.",
                ));
            }
            let agents = match await_inspect(
                &reply_rx,
                "Timed out collecting active agents from CresoEdit.",
            ) {
                Ok(agents) => agents,
                Err(outcome) => return outcome,
            };
            let payload = filter_and_format_agents(&agents, caller, now_epoch_secs());
            encode_json_outcome(&payload)
        }
        TOOL_GET_EDITOR_STATE => {
            let canonical_cwd =
                std::fs::canonicalize(&caller.cwd).unwrap_or_else(|_| caller.cwd.clone());
            let (reply_tx, reply_rx) = mpsc::sync_channel(1);
            if query_tx
                .send_blocking(McpQuery::GetEditorState {
                    raw_cwd: caller.cwd.clone(),
                    canonical_cwd,
                    reply: reply_tx,
                })
                .is_err()
            {
                return ToolCallOutcome::Err(String::from(
                    "CresoEdit MCP server is disabled or shutting down.",
                ));
            }
            let snapshot = match await_inspect(
                &reply_rx,
                "Timed out collecting editor state from CresoEdit.",
            ) {
                Ok(snapshot) => snapshot,
                Err(outcome) => return outcome,
            };
            encode_json_outcome(&format_editor_state(&snapshot))
        }
        TOOL_GET_DIAGNOSTICS => {
            let canonical_cwd =
                std::fs::canonicalize(&caller.cwd).unwrap_or_else(|_| caller.cwd.clone());
            let (reply_tx, reply_rx) = mpsc::sync_channel(1);
            if query_tx
                .send_blocking(McpQuery::GetDiagnostics {
                    raw_cwd: caller.cwd.clone(),
                    canonical_cwd,
                    reply: reply_tx,
                })
                .is_err()
            {
                return ToolCallOutcome::Err(String::from(
                    "CresoEdit MCP server is disabled or shutting down.",
                ));
            }
            let snapshot = match await_inspect(
                &reply_rx,
                "Timed out collecting diagnostics from CresoEdit.",
            ) {
                Ok(snapshot) => snapshot,
                Err(outcome) => return outcome,
            };
            let file_filter = arguments.get("file").and_then(Value::as_str);
            encode_json_outcome(&format_diagnostics(&snapshot, file_filter, &caller.cwd))
        }
        name if DELEGATION_TOOLS.contains(&name) => {
            delegation::handle_on_worker(query_tx, caller, tool, arguments)
        }
        TOOL_GET_SETTINGS | TOOL_OPEN_SETTINGS | TOOL_PROPOSE_CHANGES => {
            setup::handle_on_worker(query_tx, caller, tool, arguments)
        }
        _ => ToolCallOutcome::Err(format!("Unknown tool: {tool}")),
    }
}

/// Waits for the UI thread's answer to a read-only tool call. The UI thread drops the reply
/// channel when the read-only tools were turned off after the chat started.
fn await_inspect<T>(reply_rx: &mpsc::Receiver<T>, timed_out: &str) -> Result<T, ToolCallOutcome> {
    reply_rx.recv_timeout(SOCKET_IO_TIMEOUT).map_err(|error| {
        ToolCallOutcome::Err(match error {
            mpsc::RecvTimeoutError::Disconnected => {
                String::from("CresoEdit's read-only tools are turned off in Settings.")
            }
            mpsc::RecvTimeoutError::Timeout => timed_out.to_owned(),
        })
    })
}

fn encode_json_outcome(payload: &Value) -> ToolCallOutcome {
    match serde_json::to_string_pretty(payload) {
        Ok(text) => ToolCallOutcome::Ok(text),
        Err(err) => ToolCallOutcome::Err(format!("Failed to format tool output: {err}")),
    }
}

fn spawn_query_task(query_rx: async_channel::Receiver<McpQuery>, cx: &App) -> Task<()> {
    cx.spawn(async move |cx| {
        while let Ok(query) = query_rx.recv().await {
            cx.update(|cx| answer_query(query, cx));
        }
    })
}

fn answer_query(query: McpQuery, cx: &mut App) {
    // Chats started earlier keep their tokens: dropping the reply refuses a read-only tool
    // the user has turned off since.
    let inspect = cx
        .try_global::<CresoMcpService>()
        .is_some_and(|svc| svc.groups.inspect);
    if !inspect && !matches!(query, McpQuery::Delegation(_)) {
        return;
    }
    match query {
        McpQuery::ListActiveAgents { reply } => {
            let _ = reply.try_send(snapshots::cached_agents_snapshot(cx));
        }
        McpQuery::GetEditorState {
            raw_cwd,
            canonical_cwd,
            reply,
        } => {
            let _ = reply.try_send(snapshots::collect_editor_snapshot(
                &raw_cwd,
                &canonical_cwd,
                cx,
            ));
        }
        McpQuery::GetDiagnostics {
            raw_cwd,
            canonical_cwd,
            reply,
        } => {
            let _ = reply.try_send(snapshots::collect_diagnostics_snapshot(
                &raw_cwd,
                &canonical_cwd,
                cx,
            ));
        }
        McpQuery::Delegation(query) => delegation::answer(query, cx),
        McpQuery::Setup(query) => setup::answer(*query, cx),
    }
}

fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}
