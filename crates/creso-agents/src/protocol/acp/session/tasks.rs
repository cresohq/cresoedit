//! Background tasks of an ACP session: forwarding their changes, stopping them, and
//! interrupting the turn an agent started on its own.

use async_channel::Sender;
use serde_json::{Value, json};
use tracing::warn;

use super::AcpEventLoopState;
use crate::protocol::acp::background::{
    ASYNC_TASK_STOP_METHOD, AsyncTaskEvent, TASK_KILL_METHOD, autonomous_stop_reason,
};
use crate::protocol::jsonrpc::JsonRpcProcess;
use crate::{AgentEvent, LocalSessionId, ToolCallInfo};

/// Interrupts our prompt, or the turn the agent started itself, or ends a stuck turn locally.
pub(super) fn cancel_acp_turn(
    local_id: LocalSessionId,
    remote_session_id: &str,
    rpc: &JsonRpcProcess,
    state: &mut AcpEventLoopState,
    event_tx: &Sender<AgentEvent>,
) {
    if !state.prompts_in_flight.is_empty() {
        let _ = rpc.notify("session/cancel", &json!({ "sessionId": remote_session_id }));
    } else if let Some(turn_id) = state.async_tasks.autonomous_turn().map(str::to_owned) {
        // The agent started this turn itself: stopping its task interrupts it.
        stop_background_task(local_id, remote_session_id, rpc, turn_id, state, event_tx);
    } else {
        // Nothing to interrupt: end the turn locally so a chat stuck as busy recovers.
        let _ = event_tx.send_blocking(AgentEvent::TurnCompleted {
            local_id,
            stop_reason: Some(String::from("cancelled")),
        });
    }
}

/// Asks the agent to stop one task without waiting for the answer: `_x.ai/task/kill` for a
/// Grok command, `_session/async_task/stop` otherwise.
pub(super) fn stop_background_task(
    local_id: LocalSessionId,
    remote_session_id: &str,
    rpc: &JsonRpcProcess,
    task_id: String,
    state: &mut AcpEventLoopState,
    event_tx: &Sender<AgentEvent>,
) {
    let sent = state
        .grok_tasks
        .kill_params(&task_id, remote_session_id)
        .map_or_else(
            || {
                let params = json!({ "sessionId": remote_session_id, "asyncTaskId": task_id });
                rpc.send_ordered(ASYNC_TASK_STOP_METHOD, &params)
            },
            |params| rpc.send_ordered(TASK_KILL_METHOD, &params),
        );
    match sent {
        Ok(id) => {
            state.task_stops.insert(id, task_id);
        }
        Err(err) => report_failed_task_stop(local_id, &task_id, &err.to_string(), state, event_tx),
    }
}

/// The agent answered a stop request for `task_id`.
pub(super) fn finish_task_stop(
    local_id: LocalSessionId,
    task_id: &str,
    outcome: Result<Value, String>,
    state: &mut AcpEventLoopState,
    event_tx: &Sender<AgentEvent>,
) {
    match outcome.and_then(|result| state.grok_tasks.kill_answered(task_id, &result)) {
        Ok(Some(task)) => {
            let _ = event_tx.send_blocking(AgentEvent::BackgroundTaskUpdated { local_id, task });
        }
        Ok(None) => {}
        Err(message) => report_failed_task_stop(local_id, task_id, &message, state, event_tx),
    }
}

/// A stop the agent refused. A refused stop of the agent-started turn still ends the turn
/// locally so the chat does not stay busy.
fn report_failed_task_stop(
    local_id: LocalSessionId,
    task_id: &str,
    message: &str,
    state: &AcpEventLoopState,
    event_tx: &Sender<AgentEvent>,
) {
    warn!(
        local_id,
        task_id, message, "Agent did not stop background task"
    );
    if state.async_tasks.autonomous_turn() == Some(task_id) {
        let _ = event_tx.send_blocking(AgentEvent::TurnCompleted {
            local_id,
            stop_reason: Some(String::from("cancelled")),
        });
    }
}

pub(super) fn forward_async_task_event(
    local_id: LocalSessionId,
    event: AsyncTaskEvent,
    state: &AcpEventLoopState,
    event_tx: &Sender<AgentEvent>,
) {
    let event = match event {
        AsyncTaskEvent::Task(task) => AgentEvent::BackgroundTaskUpdated { local_id, task },
        AsyncTaskEvent::TurnStarted(cause) => AgentEvent::AutonomousTurnStarted { local_id, cause },
        // A prompt of ours that runs now ends with its own response.
        AsyncTaskEvent::TurnEnded(_) if !state.prompts_in_flight.is_empty() => return,
        AsyncTaskEvent::TurnEnded(task_state) => AgentEvent::TurnCompleted {
            local_id,
            stop_reason: Some(autonomous_stop_reason(task_state).to_owned()),
        },
    };
    let _ = event_tx.send_blocking(event);
}

pub(super) fn forward_tool_calls(
    local_id: LocalSessionId,
    tool_calls: impl IntoIterator<Item = ToolCallInfo>,
    event_tx: &Sender<AgentEvent>,
) {
    for tool_call in tool_calls {
        let _ = event_tx.send_blocking(AgentEvent::ToolCallUpdated {
            local_id,
            tool_call,
        });
    }
}

/// A prompt was answered with `result` (`None`: it failed): the subagents that only end with
/// the turn end.
pub(super) fn end_subagent_turn(
    local_id: LocalSessionId,
    result: Option<&Value>,
    state: &mut AcpEventLoopState,
    event_tx: &Sender<AgentEvent>,
) {
    let stop_reason = result
        .and_then(|result| result.get("stopReason"))
        .and_then(Value::as_str);
    let finished = result.is_some() && !matches!(stop_reason, Some("cancelled" | "canceled"));
    forward_tool_calls(local_id, state.subagents.end_turn(finished), event_tx);
    if !state.prompts_in_flight.is_empty() {
        state.subagents.begin_turn();
    }
}
