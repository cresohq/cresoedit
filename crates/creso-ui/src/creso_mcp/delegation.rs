//! Delegation tools of the built-in MCP server: `list_delegation_targets` and `delegate_task`.
//!
//! A socket worker checks the call and asks the UI thread to start the run; the reply arrives on
//! a channel when the run ends (finished, failed, stopped, or out of time), so the worker waits
//! without holding the UI thread.

use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use creso_agents::creso_mcp::DELEGATE_TIMEOUT_MARGIN_SECS;
use creso_agents::creso_mcp::delegation::{
    DelegateRequest, DelegationOutcome, TOOL_DELEGATE_TASK, TOOL_LIST_DELEGATION_TARGETS,
    targets_json,
};
use creso_agents::creso_mcp::model::CallerIdentity;
use creso_agents::creso_mcp::protocol::ToolCallOutcome;
use creso_agents::creso_mcp::transport::SOCKET_IO_TIMEOUT;
use creso_core::agent_delegation::{AgentDelegationSettings, TIMEOUT_MINUTES_STEPS};
use gpui_kit::App;
use serde_json::Value;

use super::{McpQuery, encode_json_outcome};
use crate::agent_registry::AgentRegistry;
use crate::agent_registry::delegation::DelegationCall;
use crate::app_state::AppState;

/// A delegation tool call waiting for the UI thread.
pub(super) enum DelegationQuery {
    ListTargets {
        reply: mpsc::SyncSender<Value>,
    },
    Delegate {
        caller: CallerIdentity,
        request: DelegateRequest,
        reply: mpsc::SyncSender<DelegationOutcome>,
    },
}

/// Current delegation settings (defaults when the app state is not set up).
fn settings(cx: &App) -> AgentDelegationSettings {
    cx.try_global::<AppState>()
        .map_or_else(Default::default, |app| app.config.agent_delegation.clone())
}

/// How long the MCP bridge (and Codex) of a new session waits for one delegated run: the
/// longest time limit the settings offer. A limit raised later then needs no new session;
/// CresoEdit's own timer ends each run at the limit set when it started.
pub(super) fn timeout_secs() -> u64 {
    let minutes = TIMEOUT_MINUTES_STEPS.iter().copied().max().unwrap_or(60);
    u64::from(minutes).saturating_mul(60)
}

/// Longest any run can take before CresoEdit's own timer ends it, plus a margin.
fn longest_wait() -> Duration {
    Duration::from_secs(timeout_secs().saturating_add(DELEGATE_TIMEOUT_MARGIN_SECS))
}

/// Whether chat `chat_id` should get the delegation tools: delegation is on in Settings and
/// in the chat.
pub(crate) fn wanted(project: &Path, chat_id: &str, cx: &App) -> bool {
    settings(cx).is_active() && AgentRegistry::chat_delegation_enabled(project, chat_id, cx)
}

/// Runs on a socket worker thread.
pub(super) fn handle_on_worker(
    query_tx: &async_channel::Sender<McpQuery>,
    caller: &CallerIdentity,
    tool: &str,
    arguments: &Value,
) -> ToolCallOutcome {
    if !caller.access.delegate {
        return ToolCallOutcome::Err(String::from("Delegation is not turned on for this chat."));
    }
    match tool {
        TOOL_LIST_DELEGATION_TARGETS => {
            let (reply, reply_rx) = mpsc::sync_channel(1);
            if query_tx
                .send_blocking(McpQuery::Delegation(DelegationQuery::ListTargets { reply }))
                .is_err()
            {
                return shutting_down();
            }
            reply_rx.recv_timeout(SOCKET_IO_TIMEOUT).map_or_else(
                |_| ToolCallOutcome::Err(String::from("Timed out listing delegation targets.")),
                |listing| encode_json_outcome(&listing),
            )
        }
        TOOL_DELEGATE_TASK => {
            let request = match DelegateRequest::parse(arguments) {
                Ok(request) => request,
                Err(error) => return ToolCallOutcome::Err(error),
            };
            let (reply, reply_rx) = mpsc::sync_channel(1);
            let query = DelegationQuery::Delegate {
                caller: caller.clone(),
                request,
                reply,
            };
            if query_tx.send_blocking(McpQuery::Delegation(query)).is_err() {
                return shutting_down();
            }
            // The run's own timer answers first; a closed channel answers at once.
            reply_rx.recv_timeout(longest_wait()).map_or_else(
                |_| ToolCallOutcome::Err(String::from("The delegated run ended without a result.")),
                |outcome| {
                    let text = encode_json_outcome(&outcome.to_json());
                    if outcome.is_error() {
                        ToolCallOutcome::Err(text.text().to_owned())
                    } else {
                        text
                    }
                },
            )
        }
        _ => ToolCallOutcome::Err(format!("Unknown tool: {tool}")),
    }
}

fn shutting_down() -> ToolCallOutcome {
    ToolCallOutcome::Err(String::from(
        "CresoEdit MCP server is disabled or shutting down.",
    ))
}

/// Runs on the UI thread.
pub(super) fn answer(query: DelegationQuery, cx: &mut App) {
    let settings = settings(cx);
    match query {
        DelegationQuery::ListTargets { reply } => {
            let targets = if settings.is_active() {
                AgentRegistry::delegation_targets(&settings, cx)
            } else {
                Vec::new()
            };
            let _ = reply.try_send(targets_json(&targets, &settings));
        }
        DelegationQuery::Delegate {
            caller,
            request,
            reply,
        } => AgentRegistry::start_delegation(
            DelegationCall {
                project: caller.project_root,
                chat_id: caller.chat_id,
                request,
                settings,
                reply,
            },
            cx,
        ),
    }
}
