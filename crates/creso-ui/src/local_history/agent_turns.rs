//! Feeds agent turn activity (file-edit claims and turn ends) into the project's local history.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use creso_agents::{AgentEvent, ChatMessageRole, ToolCallStatus};
use creso_history::TurnRef;
use gpui_kit::App;
use tracing::warn;

use super::LocalHistory;
use crate::agent_panel::AgentSessionState;

/// Files a tool-call update announces it edits (only for file-edit tools that did not fail).
pub(crate) fn edit_claim(event: &AgentEvent) -> Option<Vec<PathBuf>> {
    match event {
        AgentEvent::ToolCallUpdated { tool_call, .. }
            if tool_call.status != ToolCallStatus::Failed && tool_call.is_file_edit() =>
        {
            Some(tool_call.touched_files.clone())
        }
        _ => None,
    }
}

/// History-relevant result of applying one agent event to a session.
#[derive(Debug)]
pub(crate) struct TurnActivity {
    turn: TurnRef,
    label: String,
    started: SystemTime,
    at: SystemTime,
    claim: Option<Vec<PathBuf>>,
    ended: bool,
}

impl TurnActivity {
    /// Builds the activity after an event was applied. Returns `None` for events that neither
    /// claim files nor end the turn (streaming text, thoughts, usage, …).
    pub(crate) fn after_event(
        session: Option<&AgentSessionState>,
        was_busy: bool,
        claim: Option<Vec<PathBuf>>,
    ) -> Option<Self> {
        let session = session.filter(|session| !session.ephemeral)?;
        let ended = was_busy && !session.run_state.is_busy();
        if claim.is_none() && !ended {
            return None;
        }
        let prompt_id = session
            .messages
            .iter()
            .rev()
            .find(|message| message.role == ChatMessageRole::User)?
            .id;
        let at = SystemTime::now();
        let started = session
            .turn_started_at
            .and_then(|started| at.checked_sub(started.elapsed()))
            .unwrap_or(at);
        Some(Self {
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

    /// Writes the activity to the history of the project at the canonical `cwd`.
    pub(crate) fn record(self, cwd: &Path, cx: &mut App) {
        if !LocalHistory::enabled(cx) {
            return;
        }
        let store = LocalHistory::store(cwd, cx);
        cx.background_executor()
            .spawn(async move {
                if let Some(paths) = &self.claim
                    && let Err(err) =
                        store.record_claim(&self.turn, &self.label, self.started, self.at, paths)
                {
                    warn!(?err, "Local history could not record an agent edit");
                }
                if self.ended
                    && let Err(err) = store.record_turn_end(&self.turn, self.at)
                {
                    warn!(
                        ?err,
                        "Local history could not record the end of an agent turn"
                    );
                }
            })
            .detach();
    }
}
