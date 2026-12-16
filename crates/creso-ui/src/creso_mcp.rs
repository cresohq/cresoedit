//! Built-in read-only CresoEdit MCP server service for GPUI.
//!
//! Unused means free: while `config.cresoedit_mcp_server` is off, no global is created, no socket
//! is bound, no listener thread or query task runs, and nothing is attached to sessions.
//!
//! When enabled, a background Unix socket listener handles authentication and tool formatting off
//! the UI thread, requesting in-memory snapshots from a single demand-driven foreground task only
//! when an agent actually invokes a tool. Agent snapshots are revision-cached (`Arc`) and never
//! trigger `cx.notify()` or filesystem I/O on the UI thread.

mod snapshots;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{SystemTime, UNIX_EPOCH};

use creso_agents::SessionLaunchSpec;
use creso_agents::creso_mcp::model::{
    AgentSnapshotEntry, CallerIdentity, DiagnosticsSnapshot, EditorSnapshot,
    filter_and_format_agents, format_diagnostics, format_editor_state,
};
use creso_agents::creso_mcp::protocol::ToolCallOutcome;
use creso_agents::creso_mcp::transport::{McpSocketServer, SOCKET_IO_TIMEOUT, TokenStore};
use creso_agents::creso_mcp::{
    CRESOEDIT_MCP_SERVER_KEY, TOOL_GET_DIAGNOSTICS, TOOL_GET_EDITOR_STATE, TOOL_LIST_ACTIVE_AGENTS,
    build_launch_server,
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

/// Process-wide service for CresoEdit's built-in read-only MCP server.
pub(crate) struct CresoMcpService {
    enabled: bool,
    generation: u64,
    running: Option<RunningServer>,
    /// Revision-cached snapshot of all chats so repeated calls do zero work when unchanged.
    pub(super) agents_cache: Option<(u64, Arc<[AgentSnapshotEntry]>)>,
}

impl Global for CresoMcpService {}

/// Reconciles the built-in MCP server with `enabled`.
///
/// Unused means free: calling with `false` before the service has ever started creates no global
/// and spawns no tasks.
pub(crate) fn apply_setting(enabled: bool, cx: &mut App) {
    let currently_enabled = cx
        .try_global::<CresoMcpService>()
        .is_some_and(|svc| svc.enabled);
    if enabled == currently_enabled {
        return;
    }

    if !enabled {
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

/// Returns `true` when the built-in server is running and ready to attach to local sessions.
#[must_use]
pub(crate) fn is_active(cx: &App) -> bool {
    cx.try_global::<CresoMcpService>()
        .is_some_and(|svc| svc.enabled && svc.running.is_some())
}

/// Attaches the built-in `cresoedit` MCP server to `spec` for a local non-oneshot session.
///
/// Returns `true` when the server was attached. Reads memory only (no filesystem I/O).
pub(crate) fn attach_builtin(
    spec: &mut SessionLaunchSpec,
    project_root: &Path,
    run_cwd: &Path,
    chat_id: &str,
    cx: &App,
) -> bool {
    if spec.oneshot_text
        || creso_ssh::RemotePath::parse(project_root).is_some()
        || creso_ssh::RemotePath::parse(run_cwd).is_some()
    {
        return false;
    }
    let Some(running) = cx
        .try_global::<CresoMcpService>()
        .filter(|svc| svc.enabled)
        .and_then(|svc| svc.running.as_ref())
    else {
        return false;
    };
    let caller = CallerIdentity {
        chat_id: chat_id.to_owned(),
        project_root: project_root.to_path_buf(),
        cwd: run_cwd.to_path_buf(),
    };
    let Ok(token) = running.tokens.register(caller) else {
        warn!("Could not generate per-session token for CresoEdit MCP server");
        return false;
    };
    spec.mcp_servers
        .retain(|server| server.key != CRESOEDIT_MCP_SERVER_KEY);
    spec.mcp_servers.push(build_launch_server(
        &running.executable,
        &running.socket_path,
        &token,
    ));
    true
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
            let Ok(agents) = reply_rx.recv_timeout(SOCKET_IO_TIMEOUT) else {
                return ToolCallOutcome::Err(String::from(
                    "Timed out collecting active agents from CresoEdit.",
                ));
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
            let Ok(snapshot) = reply_rx.recv_timeout(SOCKET_IO_TIMEOUT) else {
                return ToolCallOutcome::Err(String::from(
                    "Timed out collecting editor state from CresoEdit.",
                ));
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
            let Ok(snapshot) = reply_rx.recv_timeout(SOCKET_IO_TIMEOUT) else {
                return ToolCallOutcome::Err(String::from(
                    "Timed out collecting diagnostics from CresoEdit.",
                ));
            };
            let file_filter = arguments.get("file").and_then(Value::as_str);
            encode_json_outcome(&format_diagnostics(&snapshot, file_filter, &caller.cwd))
        }
        _ => ToolCallOutcome::Err(format!("Unknown tool: {tool}")),
    }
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
    }
}

fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}
