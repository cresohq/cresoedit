//! Socket workers wait for delegation responses. The UI thread passes the calls on to the chat
//! logic.

use std::sync::mpsc;
use std::time::Duration;

use creso_agents::creso_mcp::DELEGATE_TIMEOUT_MARGIN_SECS;
use creso_agents::creso_mcp::delegation::{DelegationRequest, TOOL_LIST_DELEGATION_TARGETS};
use creso_agents::creso_mcp::model::CallerIdentity;
use creso_agents::creso_mcp::protocol::ToolCallOutcome;
use creso_chats_client::protocol::{Answer, Command};
use creso_core::agent_delegation::TIMEOUT_MINUTES_STEPS;
use creso_kit::App;
use creso_ui_agents::chats;
use serde_json::Value;

use super::{McpQuery, encode_json_outcome};
use crate::app_state::AppState;

/// A delegation tool call waiting for the UI thread.
pub(super) struct DelegationQuery {
    caller: CallerIdentity,
    /// None lists available targets without acting on a run.
    request: Option<DelegationRequest>,
    reply: mpsc::SyncSender<Result<Value, String>>,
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

/// Whether delegation is on in Settings.
pub(crate) fn is_active(cx: &App) -> bool {
    cx.try_global::<AppState>()
        .is_some_and(|app| app.config.agent_delegation.is_active())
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
    let request = if tool == TOOL_LIST_DELEGATION_TARGETS {
        None
    } else {
        match DelegationRequest::parse(tool, arguments) {
            Ok(request) => Some(request),
            Err(error) => return ToolCallOutcome::Err(error),
        }
    };
    let run_result = matches!(
        request,
        Some(DelegationRequest::Start(_) | DelegationRequest::Continue { .. })
    );
    let (reply, reply_rx) = mpsc::sync_channel(1);
    let query = DelegationQuery {
        caller: caller.clone(),
        request,
        reply,
    };
    if query_tx.send_blocking(McpQuery::Delegation(query)).is_err() {
        return shutting_down();
    }
    match reply_rx.recv_timeout(longest_wait()) {
        Err(_) => ToolCallOutcome::Err(String::from("Delegation ended without a result.")),
        Ok(Err(message)) => ToolCallOutcome::Err(message),
        Ok(Ok(value)) => {
            let outcome = encode_json_outcome(&value);
            let rejected = value.get("run_id").is_none();
            if (run_result || rejected)
                && matches!(
                    value.get("status").and_then(Value::as_str),
                    Some("failed" | "cancelled" | "timed_out")
                )
            {
                ToolCallOutcome::Err(outcome.text().to_owned())
            } else {
                outcome
            }
        }
    }
}

fn shutting_down() -> ToolCallOutcome {
    ToolCallOutcome::Err(String::from(
        "CresoEdit MCP server is disabled or shutting down.",
    ))
}

/// Runs on the UI thread.
pub(super) fn answer(query: DelegationQuery, cx: &mut App) {
    let DelegationQuery {
        caller,
        request,
        reply,
    } = query;
    let command = Command::Delegate {
        project: caller.project_root,
        chat_id: caller.chat_id,
        cwd: caller.cwd,
        request,
    };
    chats::ask(command, cx, move |answer, _| {
        let result = match answer {
            Ok(Answer::Delegated(result)) => result,
            Ok(_) => Err(String::from("Delegation ended without a result.")),
            Err(error) => Err(error.to_string()),
        };
        // The agent may be gone meanwhile.
        let _ = reply.try_send(result);
    });
}
