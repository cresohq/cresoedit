//! Steering a user message into the running turn (`_session/steering`).
//!
//! The extension method of the Claude Code and `OpenCode` adapters. CresoEdit opts in to
//! `idleBehavior: "promptRequired"`, so a steer that arrives after the turn ended starts no turn
//! of its own: the message goes back to the queue, which keeps control of new turns.

use serde_json::{Value, json};

use crate::SteerOutcome;

/// JSON-RPC method that adds a message to the running turn.
pub(super) const STEERING_METHOD: &str = "_session/steering";

/// Whether the `initialize` response reports `_meta.steering.supported: true`.
pub(super) fn supports_steering(init_result: &Value) -> bool {
    [
        "/_meta/steering/supported",
        "/agentCapabilities/_meta/steering/supported",
    ]
    .iter()
    .any(|pointer| init_result.pointer(pointer).and_then(Value::as_bool) == Some(true))
}

/// `_session/steering` params with the same content blocks as `session/prompt`.
pub(super) fn steering_params(session_id: &str, prompt: &[Value]) -> Value {
    json!({
        "sessionId": session_id,
        "prompt": prompt,
        "_meta": { "steering": { "idleBehavior": "promptRequired" } },
    })
}

/// Maps the `_session/steering` answer. Only `promptRequired` and errors send the message back
/// to the queue; anything else means the agent has it, and sending it again would repeat it.
pub(super) fn steering_outcome(outcome: &Result<Value, String>) -> SteerOutcome {
    match outcome {
        Ok(result) if result.get("outcome").and_then(Value::as_str) == Some("promptRequired") => {
            SteerOutcome::Requeue
        }
        Ok(_) => SteerOutcome::Injected,
        Err(_) => SteerOutcome::Requeue,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_support_from_the_initialize_meta() {
        assert!(supports_steering(
            &json!({ "_meta": { "steering": { "supported": true } } })
        ));
        assert!(supports_steering(&json!({
            "agentCapabilities": { "_meta": { "steering": { "supported": true } } }
        })));
        assert!(!supports_steering(
            &json!({ "_meta": { "steering": { "supported": false } } })
        ));
        assert!(!supports_steering(
            &json!({ "_meta": { "steering": { "supported": "yes" } } })
        ));
        assert!(!supports_steering(
            &json!({ "agentCapabilities": { "_meta": { "claudeCode": { "promptQueueing": true } } } })
        ));
        assert!(!supports_steering(&json!({})));
    }

    #[test]
    fn builds_params_that_leave_new_turns_to_the_queue() {
        let prompt = [json!({ "type": "text", "text": "Use the other API" })];
        assert_eq!(
            steering_params("s-1", &prompt),
            json!({
                "sessionId": "s-1",
                "prompt": [{ "type": "text", "text": "Use the other API" }],
                "_meta": { "steering": { "idleBehavior": "promptRequired" } },
            })
        );
    }

    #[test]
    fn requeues_only_when_the_turn_ended_or_the_request_failed() {
        assert_eq!(
            steering_outcome(&Ok(json!({ "outcome": "injected" }))),
            SteerOutcome::Injected
        );
        assert_eq!(
            steering_outcome(&Ok(json!({ "outcome": "startedNewTurn" }))),
            SteerOutcome::Injected
        );
        assert_eq!(
            steering_outcome(&Ok(
                json!({ "outcome": "promptRequired", "reason": "noRunningTurn" })
            )),
            SteerOutcome::Requeue
        );
        assert_eq!(
            steering_outcome(&Err(String::from("[-32601] Method not found"))),
            SteerOutcome::Requeue
        );
    }
}
