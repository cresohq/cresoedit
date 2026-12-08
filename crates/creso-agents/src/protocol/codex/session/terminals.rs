//! Background terminals of a live Codex session: forwards their starts and ends as background
//! tasks and stops them on request.

use std::time::Duration;

use async_channel::Sender;
use serde_json::{Value, json};
use tracing::warn;

use super::super::background::{BackgroundTerminals, LIST_METHOD, TERMINATE_METHOD, is_for_thread};
use crate::protocol::jsonrpc::JsonRpcProcess;
use crate::{AgentEvent, LocalSessionId};

const RPC_TIMEOUT: Duration = Duration::from_secs(3);

/// Applies one notification. At the end of a turn it asks Codex which commands still run;
/// call it before the turn's end is forwarded, so the chat never looks idle in between.
pub(super) fn observe(
    local_id: LocalSessionId,
    rpc: &JsonRpcProcess,
    thread_id: &str,
    method: &str,
    params: &Value,
    terminals: &mut BackgroundTerminals,
    event_tx: &Sender<AgentEvent>,
) {
    if !is_for_thread(params, thread_id) {
        return;
    }
    if method != "turn/completed" {
        if let Some(task) = terminals.observe(method, params) {
            let _ = event_tx.send_blocking(AgentEvent::BackgroundTaskUpdated { local_id, task });
        }
        return;
    }
    // Most turns end with every command done: no request then.
    if !terminals.has_open_commands() {
        return;
    }
    let listed = rpc
        .call(LIST_METHOD, &json!({ "threadId": thread_id }), RPC_TIMEOUT)
        .inspect_err(|err| warn!(local_id, %err, "Codex did not list background terminals"))
        .ok();
    for task in terminals.turn_ended(listed.as_ref()) {
        let _ = event_tx.send_blocking(AgentEvent::BackgroundTaskUpdated { local_id, task });
    }
}

/// Stops background task `task_id`; the task ends once Codex confirms.
pub(super) fn stop(
    local_id: LocalSessionId,
    rpc: &JsonRpcProcess,
    thread_id: &str,
    task_id: &str,
    terminals: &mut BackgroundTerminals,
    event_tx: &Sender<AgentEvent>,
) {
    let Some(process_id) = terminals.process_id(task_id) else {
        return;
    };
    let params = json!({ "threadId": thread_id, "processId": process_id });
    match rpc.call(TERMINATE_METHOD, &params, RPC_TIMEOUT) {
        Ok(result) if result.get("terminated").and_then(Value::as_bool) == Some(true) => {
            if let Some(task) = terminals.stopped(task_id) {
                let _ =
                    event_tx.send_blocking(AgentEvent::BackgroundTaskUpdated { local_id, task });
            }
        }
        Ok(_) => warn!(
            local_id,
            task_id, "Codex did not stop the background terminal"
        ),
        Err(err) => warn!(local_id, task_id, %err, "Could not stop Codex background terminal"),
    }
}
