//! History-relevant changes produced by agent session events.

use crate::context::Clock;
use std::path::PathBuf;

use creso_agents::{AgentEvent, ToolCallStatus};
use creso_chats_client::turns::TurnActivity;
use creso_history::TurnRef;

use crate::agent_panel::AgentSessionState;

/// Files a tool-call update announces it edits (only for file-edit tools that did not fail).
pub(super) fn edit_claim(event: &AgentEvent) -> Option<Vec<PathBuf>> {
    match event {
        AgentEvent::ToolCallUpdated { tool_call, .. }
            if tool_call.status != ToolCallStatus::Failed && tool_call.is_file_edit() =>
        {
            Some(tool_call.touched_files.clone())
        }
        _ => None,
    }
}

/// Builds the activity after an event was applied. Returns `None` for events that neither
/// claim files nor end the turn (streaming text, thoughts, usage, …).
pub(super) fn after_event(
    session: Option<&AgentSessionState>,
    was_busy: bool,
    claim: Option<Vec<PathBuf>>,
    Clock { now, time: at }: Clock,
) -> Option<TurnActivity> {
    let session = session.filter(|session| !session.ephemeral)?;
    let ended = was_busy && !session.run_state.is_busy();
    if claim.is_none() && !ended {
        return None;
    }
    let prompt_id = session
        .messages
        .iter()
        .rev()
        .find(|message| message.is_turn_prompt())?
        .id;

    let started = session
        .turn_started_at
        .and_then(|started| at.checked_sub(now.saturating_duration_since(started)))
        .unwrap_or(at);
    Some(TurnActivity {
        turn: TurnRef {
            chat_id: session.chat_id.clone(),
            prompt_id,
        },
        label: format!("{} · {}", session.provider.display_name(), session.title),
        started,
        at,
        claim,
        ended,
    })
}
