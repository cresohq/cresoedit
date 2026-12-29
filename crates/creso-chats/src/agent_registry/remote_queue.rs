//! Removing queued prompts and planning prompts for later from the Remote Companion.

use std::path::Path;
use std::time::SystemTime;

use crate::context::Cx;
use creso_agents::ContextAttachment;
use creso_remote::{QueuedPromptEditError, SchedulePromptError, SchedulePromptRequest};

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
        cx: &mut Cx<'_>,
    ) -> Result<(), QueuedPromptEditError> {
        let canonical = normalize_workspace_path(cwd);
        let local_id = Self::find_local_id_by_chat_id(&canonical, chat_id, cx)
            .ok_or(QueuedPromptEditError::Missing)?;
        Self::change_queue(&canonical, local_id, cx, |session| {
            remove_unsent_prompt(session, prompt_id)
        })
        .unwrap_or(Err(QueuedPromptEditError::Missing))?;
        let resume = crate::clients::drop_held(&canonical, chat_id, prompt_id, cx);
        if resume {
            Self::dispatch_next_queued_prompt(&canonical, local_id, cx);
        }
        Ok(())
    }

    /// Plans a prompt from the companion like the desktop composer clock: the chat keeps it until
    /// `send_at`, and the registry timer sends it with or without an open window.
    pub(super) fn schedule_remote_prompt(
        cwd: &Path,
        chat_id: &str,
        request: &SchedulePromptRequest,
        cx: &mut Cx<'_>,
    ) -> Result<(), SchedulePromptError> {
        let enabled = cx
            .settings()
            .is_none_or(|settings| settings.planned_messages);
        let canonical = normalize_workspace_path(cwd);
        let local_id = Self::find_local_id_by_chat_id(&canonical, chat_id, cx)
            .ok_or(SchedulePromptError::Missing)?;
        let mentions = &request.mentions;
        let picked = Self::attach_mentions(&canonical, request.text.trim(), mentions, cx);
        let planned = picked.map_err(SchedulePromptError::Mention)?;
        let now = cx.time();
        Self::with_session_mut(&canonical, local_id, cx, |session| {
            plan_prompt(session, enabled, request, planned, now)
        })
        .unwrap_or(Err(SchedulePromptError::Missing))?;
        Self::persist_live_session(&canonical, local_id, cx);
        Self::ensure_timer_running(cx);
        Ok(())
    }
}

/// Adds a planned prompt with this text and these attachments to `session` when planned messages are on and the request is valid.
fn plan_prompt(
    session: &mut AgentSessionState,
    enabled: bool,
    request: &SchedulePromptRequest,
    (text, attachments): (String, Vec<ContextAttachment>),
    now: SystemTime,
) -> Result<u64, SchedulePromptError> {
    if !enabled {
        return Err(SchedulePromptError::Disabled);
    }
    let (_, send_at) = request.validate(now)?;
    Ok((session.scheduled_prompts).enqueue(text, attachments, send_at))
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
    use std::time::{Duration, UNIX_EPOCH};

    use creso_agents::ProviderId;
    use creso_remote::PromptMentions;

    use super::*;

    fn session() -> AgentSessionState {
        AgentSessionState::new(
            1,
            "chat".into(),
            PathBuf::from("/workspace"),
            ProviderId::Codex,
            None,
            None,
            "New chat".into(),
        )
    }

    #[test]
    fn plans_prompts_only_when_enabled_and_valid() {
        let mut session = session();
        let later = || (String::from("later"), Vec::new());
        let now = UNIX_EPOCH + Duration::from_secs(10_000);
        let request = SchedulePromptRequest {
            text: String::from(" later "),
            send_at_secs: 10_600,
            mentions: PromptMentions::default(),
        };
        assert_eq!(
            plan_prompt(&mut session, false, &request, later(), now),
            Err(SchedulePromptError::Disabled)
        );
        let past = SchedulePromptRequest {
            send_at_secs: 1,
            ..request.clone()
        };
        assert_eq!(
            plan_prompt(&mut session, true, &past, later(), now),
            Err(SchedulePromptError::InvalidTime)
        );
        assert!(session.scheduled_prompts.is_empty());

        let id = plan_prompt(&mut session, true, &request, later(), now);
        let planned = session.scheduled_prompts.iter().next();
        assert_eq!(planned.map(|item| item.id), id.ok());
        assert_eq!(planned.map(|item| item.text.as_str()), Some("later"));
        assert_eq!(
            session.scheduled_prompts.next_send_at(),
            Some(UNIX_EPOCH + Duration::from_secs(10_600))
        );
        assert!(session.prompt_queue.is_empty());
    }

    #[test]
    fn removes_only_waiting_prompts() {
        let mut session = session();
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
