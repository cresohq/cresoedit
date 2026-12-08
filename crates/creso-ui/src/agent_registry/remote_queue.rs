//! Removing queued prompts from the Remote Companion.

use std::path::Path;

use creso_remote::QueuedPromptEditError;
use gpui_kit::App;

use super::AgentRegistry;
use super::runtime::normalize_workspace_path;
use crate::agent_panel::AgentSessionState;

impl AgentRegistry {
    /// Removes queued prompt `prompt_id` of `chat_id` like the desktop trash button: closes a
    /// desktop queue editor open on it and resumes the queue when that editor had paused it.
    pub(super) fn remove_remote_queued_prompt(
        cwd: &Path,
        chat_id: &str,
        prompt_id: u64,
        cx: &mut App,
    ) -> Result<(), QueuedPromptEditError> {
        let canonical = normalize_workspace_path(cwd);
        let local_id = Self::find_local_id_by_chat_id(&canonical, chat_id, cx)
            .ok_or(QueuedPromptEditError::Missing)?;
        Self::with_session_mut(&canonical, local_id, false, cx, |session| {
            remove_unsent_prompt(session, prompt_id)
        })
        .unwrap_or(Err(QueuedPromptEditError::Missing))?;
        let resume = Self::update_chat_ui_in_windows(&canonical, chat_id, cx, |ui| {
            ui.discard_queue_edit(prompt_id)
        });
        Self::notify_workspace_windows(&canonical, cx);
        if resume {
            Self::dispatch_next_queued_prompt(&canonical, local_id, cx);
        }
        Ok(())
    }
}

/// Removes a queued prompt unless it is gone or already on its way out, the same rules as a
/// queued edit from the companion.
fn remove_unsent_prompt(
    session: &mut AgentSessionState,
    prompt_id: u64,
) -> Result<(), QueuedPromptEditError> {
    if !session.prompt_queue.iter().any(|item| item.id == prompt_id) {
        return Err(QueuedPromptEditError::Missing);
    }
    if session.send_now == Some(prompt_id) {
        return Err(QueuedPromptEditError::Sending);
    }
    session
        .remove_queued_prompt(prompt_id)
        .then_some(())
        .ok_or(QueuedPromptEditError::Missing)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use creso_agents::ProviderId;

    use super::*;

    #[test]
    fn removes_only_waiting_prompts() {
        let mut session = AgentSessionState::new(
            1,
            "chat".into(),
            PathBuf::from("/workspace"),
            ProviderId::Codex,
            None,
            None,
            "New chat".into(),
        );
        let first = session.prompt_queue.enqueue("First".into(), Vec::new());
        let second = session.prompt_queue.enqueue("Second".into(), Vec::new());
        session.send_now = Some(second);

        assert_eq!(
            remove_unsent_prompt(&mut session, second),
            Err(QueuedPromptEditError::Sending)
        );
        assert_eq!(remove_unsent_prompt(&mut session, first), Ok(()));
        assert_eq!(
            remove_unsent_prompt(&mut session, first),
            Err(QueuedPromptEditError::Missing)
        );
        assert_eq!(session.send_now, Some(second));
        let ids: Vec<u64> = session.prompt_queue.iter().map(|item| item.id).collect();
        assert_eq!(ids, vec![second]);
    }
}
