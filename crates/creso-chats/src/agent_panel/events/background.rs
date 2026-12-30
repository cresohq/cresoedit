//! Transitions for work the agent does without a prompt of ours: background tasks, a scheduled
//! wake-up, and the turns the agent starts on its own.

use crate::context::Clock;
use std::sync::Arc;

use creso_agents::{AgentRunState, AutonomousTurnCause, ChatMessageRole};

use super::Effect;
use crate::agent_panel::state::AgentSessionState;

/// The agent started a turn on its own: show why and put the chat in the working state.
///
/// Sent again with a more precise cause while the turn runs; that only updates the notice.
/// A turn of a wake-up the user cancelled is stopped ([`Effect::StopCancelledWakeup`]), unless
/// a prompt of the user's still runs.
pub(super) fn apply_autonomous_turn(
    session: &mut AgentSessionState,
    cause: &AutonomousTurnCause,
    clock: Clock,
) -> Effect {
    let Clock {
        now,
        time: wall_now,
    } = clock;
    session.background.turn_started(cause, wall_now);
    // Stopping now would cancel a prompt of the user's that still runs.
    let user_turn = session.autonomous_notice.is_none() && session.run_state.is_busy();
    let stop = !user_turn && session.background.cancelled_wakeup_fired(cause, wall_now);
    let notice = cause.notice();
    if let Some(id) = session.autonomous_notice {
        if let Some(message) = session.messages.iter_mut().rfind(|m| m.id == id)
            && message.text != notice
        {
            Arc::make_mut(message).text = notice;
        }
        return if stop {
            Effect::StopCancelledWakeup
        } else {
            Effect::BackgroundChanged
        };
    }
    // Close a message an earlier turn left open, so this turn streams into its own reply.
    if let Some(last) = session.messages.last_mut().filter(|last| last.is_streaming) {
        Arc::make_mut(last).is_streaming = false;
    }
    session.text_needs_break = false;
    let id = session
        .push_message(ChatMessageRole::System, notice, Vec::new(), false)
        .id;
    session.autonomous_notice = Some(id);
    session.clear_prompt_suggestion();
    session.run_state = AgentRunState::Working;
    session.turn_started_at = Some(now);
    session.last_turn_duration = None;
    session.last_error = None;
    if stop {
        Effect::StopCancelledWakeup
    } else {
        Effect::TurnStarted
    }
}

/// Content arrived with no turn open, for example the agent's note that a background task the
/// user stopped has stopped. It stays in the transcript, but the chat does not enter the working
/// state: no turn end would follow to leave it. Turns the agent starts on its own are announced
/// first ([`apply_autonomous_turn`]).
pub(super) fn settle_out_of_turn(session: &mut AgentSessionState) -> Effect {
    if let Some(last) = session.messages.last_mut().filter(|last| last.is_streaming) {
        Arc::make_mut(last).is_streaming = false;
    }
    session.text_needs_break = false;
    session.run_state = AgentRunState::Idle;
    Effect::BackgroundChanged
}

/// Effect of a change to the chat's background tasks or wake-up.
pub(super) const fn background_effect(changed: bool) -> Effect {
    if changed {
        Effect::BackgroundChanged
    } else {
        Effect::None
    }
}

#[cfg(test)]
mod tests;
