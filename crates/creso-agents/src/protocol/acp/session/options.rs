//! Runtime option changes (model, thinking level, mode) the user makes on a running ACP chat.

use std::time::Duration;

use async_channel::Sender;
use serde_json::{Value, json};

use super::super::mapping::parse_acp_config_options;
use super::AcpEventLoopState;
use super::claude_mode::resync_claude_mode;
use crate::protocol::jsonrpc::JsonRpcProcess;
use crate::{AgentEvent, LocalSessionId};

const SET_OPTION_TIMEOUT: Duration = Duration::from_secs(10);

/// Whether the notification at place `at` of the agent's output reports options from before the
/// answer at `answered_at`. It waited while the change was made, and would undo it here.
pub(super) fn is_outdated_report(params: &Value, at: u64, answered_at: u64) -> bool {
    let update = params.get("update").unwrap_or(params);
    let kind = update.get("sessionUpdate").and_then(Value::as_str);
    at < answered_at
        && matches!(
            kind,
            Some("config_option_update" | "configOptionsUpdate" | "current_mode_update")
        )
}

/// Sets the option `option_id` to `value` and reports the agent's updated options.
pub(super) fn set_acp_config_option(
    (local_id, remote_session_id): (LocalSessionId, &str),
    rpc: &JsonRpcProcess,
    state: &mut AcpEventLoopState,
    (option_id, value): (&str, &str),
    event_tx: &Sender<AgentEvent>,
) {
    if let Some(chat) = state.server.as_mut().filter(|_| option_id == "model") {
        chat.select(value);
    }
    let primary = rpc.call_at(
        "session/set_config_option",
        &json!({
            "sessionId": remote_session_id,
            "configId": option_id,
            "value": value,
        }),
        SET_OPTION_TIMEOUT,
    );
    let res = if option_id == "model" || option_id.contains("model") {
        primary.or_else(|_| {
            rpc.call_at(
                "session/set_model",
                &json!({
                    "sessionId": remote_session_id,
                    "modelId": value,
                }),
                SET_OPTION_TIMEOUT,
            )
        })
    } else {
        primary
    };
    match res {
        Ok((val, at)) => {
            let mut updated = parse_acp_config_options(&val);
            if let Some(chat) = &state.server {
                chat.restrict_update(&mut updated);
            }
            if let Some(sync) = state.claude_mode.as_mut() {
                sync.observe(&updated);
            }
            if !updated.is_empty() {
                state.options_at = at;
                let _ = event_tx.send_blocking(AgentEvent::ConfigOptionsUpdated {
                    local_id,
                    options: updated,
                });
            }
        }
        // The chat closed its agent while it applied the change; the next start brings it.
        Err(_) if rpc.was_aborted() => return,
        Err(err) => {
            let _ = event_tx.send_blocking(AgentEvent::Error {
                local_id,
                message: crate::option_error(option_id, &err),
            });
        }
    }
    // Leaving plan mode returns Claude to the mode the approval mode names.
    resync_claude_mode(local_id, remote_session_id, rpc, state, event_tx);
}
