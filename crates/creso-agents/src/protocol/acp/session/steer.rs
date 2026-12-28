//! Sending a queued message into the turn that runs now.

use async_channel::Sender;
use tracing::warn;

use super::{AcpEventLoopState, AcpSession, acp_prompt_content, send_acp_prompt};
use crate::hub::SessionLaunchSpec;
use crate::protocol::acp::steering::{STEERING_METHOD, steering_params};
use crate::protocol::jsonrpc::JsonRpcProcess;
use crate::{AgentError, AgentEvent, ContextAttachment, LocalSessionId, SteerOutcome};

/// Steers a message into the running turn, or reports it as requeued when it cannot be sent.
///
/// The Claude adapter refuses `_session/steering` in a turn the agent started itself (after a
/// background task or a wake-up). There it takes a normal prompt into the running turn, which
/// from then on ends with the response to that prompt.
pub(super) fn steer_acp_prompt(
    (local_id, spec, session): (LocalSessionId, &SessionLaunchSpec, &AcpSession),
    rpc: &JsonRpcProcess,
    prompt_id: u64,
    message: (&str, &[ContextAttachment]),
    state: &mut AcpEventLoopState,
    event_tx: &Sender<AgentEvent>,
) {
    let own_turn =
        state.prompts_in_flight.is_empty() && state.async_tasks.autonomous_turn().is_some();
    let sent = if !session.supports_steering {
        Ok(Some(SteerOutcome::Requeue))
    } else if own_turn {
        send_acp_prompt(spec, session, rpc, message, state).map(|()| Some(SteerOutcome::Injected))
    } else {
        send_steering(session, rpc, message).map(|id| {
            state.steers.insert(id, prompt_id);
            None
        })
    };
    let outcome = sent.unwrap_or_else(|err| {
        warn!(local_id, prompt_id, %err, "Could not steer message into the running turn");
        Some(SteerOutcome::Requeue)
    });
    if let Some(outcome) = outcome {
        let _ = event_tx.send_blocking(AgentEvent::SteerFinished {
            local_id,
            prompt_id,
            outcome,
        });
    }
}

/// Sends `_session/steering` without waiting; returns its request ID.
fn send_steering(
    session: &AcpSession,
    rpc: &JsonRpcProcess,
    (prompt, attachments): (&str, &[ContextAttachment]),
) -> Result<u64, AgentError> {
    let content = acp_prompt_content(prompt, attachments, session.supports_images)?;
    rpc.send_ordered(
        STEERING_METHOD,
        &steering_params(&session.remote_id, &content),
    )
}
