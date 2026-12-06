//! Steering a user message into the running Codex turn (`turn/steer`, app-server v2).

use std::time::Duration;

use async_channel::Sender;
use serde_json::{Value, json};
use tracing::debug;

use super::CodexSessionState;
use super::commands::{CodexCommands, steer_input};
use crate::protocol::jsonrpc::JsonRpcProcess;
use crate::{AgentError, AgentEvent, ContextAttachment, LocalSessionId, SteerOutcome};

const STEER_TIMEOUT: Duration = Duration::from_secs(20);

/// `turn/steer` params, or `None` when no turn runs or the prompt needs a turn of its own.
fn steer_params(
    thread_id: &str,
    active_turn_id: Option<&str>,
    commands: &CodexCommands,
    prompt: &str,
    attachments: &[ContextAttachment],
) -> Option<Value> {
    let turn_id = active_turn_id?;
    let input = steer_input(commands, prompt, attachments)?;
    Some(json!({ "threadId": thread_id, "expectedTurnId": turn_id, "input": input }))
}

/// Codex rejects a steer whose `expectedTurnId` is no longer running, and one into a turn that
/// cannot take messages (`/review`, `/compact`). The message then goes back to the queue.
const fn steer_outcome(result: &Result<Value, AgentError>) -> SteerOutcome {
    if result.is_ok() {
        SteerOutcome::Injected
    } else {
        SteerOutcome::Requeue
    }
}

/// Sends `turn/steer` and reports the outcome as [`AgentEvent::SteerFinished`].
pub(super) fn steer(
    local_id: LocalSessionId,
    rpc: &JsonRpcProcess,
    state: &CodexSessionState,
    prompt_id: u64,
    prompt: &str,
    attachments: &[ContextAttachment],
    event_tx: &Sender<AgentEvent>,
) {
    let params = steer_params(
        &state.thread_id,
        state.active_turn_id.as_deref(),
        &state.commands,
        prompt,
        attachments,
    );
    let outcome = params.map_or(SteerOutcome::Requeue, |params| {
        let result = rpc.call("turn/steer", &params, STEER_TIMEOUT);
        if let Err(err) = &result {
            debug!(local_id, prompt_id, error = %err, "Codex refused steered message");
        }
        steer_outcome(&result)
    });
    let _ = event_tx.send_blocking(AgentEvent::SteerFinished {
        local_id,
        prompt_id,
        outcome,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_params_with_the_running_turn_and_the_turn_start_input() {
        let commands = CodexCommands::default();
        assert_eq!(
            steer_params("t-1", Some("turn-7"), &commands, "Use the v2 API", &[]),
            Some(json!({
                "threadId": "t-1",
                "expectedTurnId": "turn-7",
                "input": [{ "type": "text", "text": "Use the v2 API" }],
            }))
        );
    }

    #[test]
    fn needs_a_running_turn_and_a_plain_prompt() {
        let commands = CodexCommands::default();
        assert_eq!(steer_params("t-1", None, &commands, "Hi", &[]), None);
        assert_eq!(
            steer_params("t-1", Some("turn-7"), &commands, "/compact", &[]),
            None
        );
        assert_eq!(
            steer_params("t-1", Some("turn-7"), &commands, "/review the parser", &[]),
            None
        );
    }

    #[test]
    fn requeues_when_codex_refuses_the_steer() {
        assert_eq!(
            steer_outcome(&Ok(json!({ "turnId": "turn-7" }))),
            SteerOutcome::Injected
        );
        assert_eq!(
            steer_outcome(&Err(AgentError::Protocol(String::from(
                "[-32600] expected turn turn-7 is not running"
            )))),
            SteerOutcome::Requeue
        );
        assert_eq!(
            steer_outcome(&Err(AgentError::Timeout(String::from("turn/steer")))),
            SteerOutcome::Requeue
        );
    }
}
