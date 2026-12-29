//! Policy for dispatching the next queued prompt when a turn ends.

use creso_agents::AgentRunState;

use crate::agent_panel::is_cancel_reason;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum QueueAction {
    ClearSendNow,
    Dispatch,
    Pause,
}

pub(super) fn queue_action(
    state: AgentRunState,
    send_now: bool,
    stop_reason: Option<&str>,
) -> QueueAction {
    let reason = stop_reason.map(str::to_ascii_lowercase);
    if state == AgentRunState::Error || matches!(reason.as_deref(), Some("error" | "failed")) {
        QueueAction::ClearSendNow
    } else if send_now || !is_cancel_reason(stop_reason) {
        QueueAction::Dispatch
    } else {
        QueueAction::Pause
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_explicit_send_now_resumes_queue_after_cancellation() {
        for reason in ["cancelled", "CANCELED", "Interrupted"] {
            assert_eq!(
                queue_action(AgentRunState::Idle, false, Some(reason)),
                QueueAction::Pause
            );
            assert_eq!(
                queue_action(AgentRunState::Idle, true, Some(reason)),
                QueueAction::Dispatch
            );
        }
        assert_eq!(
            queue_action(AgentRunState::Idle, false, Some("end_turn")),
            QueueAction::Dispatch
        );
        assert_eq!(
            queue_action(AgentRunState::Idle, false, None),
            QueueAction::Dispatch
        );
    }

    #[test]
    fn never_dispatches_a_queued_prompt_after_failure() {
        assert_eq!(
            queue_action(AgentRunState::Error, true, None),
            QueueAction::ClearSendNow
        );
        for reason in ["error", "FAILED"] {
            assert_eq!(
                queue_action(AgentRunState::Idle, true, Some(reason)),
                QueueAction::ClearSendNow
            );
        }
    }
}
