//! Move scheduled prompts through the live chat's regular send queue.

use std::{path::Path, time::SystemTime};

use crate::context::Cx;
use creso_agents::{LocalSessionId, ScheduledPrompt};

use super::AgentRegistry;
use crate::agent_panel::AgentSessionState;

impl AgentRegistry {
    pub(super) fn drain_due_scheduled_prompts(cx: &mut Cx<'_>) {
        if !cx.has_global::<Self>() {
            return;
        }
        let now = cx.time();
        let ready = cx.update_global::<Self, _>(|registry, _| {
            let mut ready = Vec::new();
            // Planned messages send while the app runs, with or without an open window.
            // Those of a project whose folder is missing wait until it is back.
            let present = registry.workspaces.iter_mut();
            for (cwd, runtime) in present.filter(|(_, runtime)| runtime.root_dir_exists) {
                for session in &mut runtime.sessions {
                    if queue_due_prompts(session, now) {
                        ready.push((cwd.clone(), session.local_id));
                    }
                }
            }
            ready
        });
        for (cwd, local_id) in ready {
            Self::start_prompt_queue(&cwd, local_id, cx);
        }
    }

    pub fn send_scheduled_prompt_now(
        cwd: &Path,
        local_id: LocalSessionId,
        id: u64,
        cx: &mut Cx<'_>,
    ) -> bool {
        let queued = Self::with_session_mut(cwd, local_id, cx, |session| {
            queue_selected_prompt(session, id)
        }) == Some(true);
        if queued {
            Self::start_prompt_queue(cwd, local_id, cx);
        }
        queued
    }

    /// Connects a parked chat if needed and starts sending its queued prompts.
    pub(super) fn start_prompt_queue(cwd: &Path, local_id: LocalSessionId, cx: &mut Cx<'_>) {
        if Self::holds_for_change(cwd, local_id, cx) {
            return;
        }
        let needs_connection = cx
            .global::<Self>()
            .workspaces
            .get(cwd)
            .and_then(|runtime| runtime.session(local_id))
            .is_some_and(|session| !session.hub_connected);
        let live_id = if needs_connection {
            Self::ensure_session_connected(cwd, local_id, cx)
        } else {
            local_id
        };
        // A reconnect starts in Connecting. The Connected event drains the queue once ready.
        Self::dispatch_next_queued_prompt(cwd, live_id, cx);
    }
}

fn queue_due_prompts(session: &mut AgentSessionState, now: SystemTime) -> bool {
    if session.rewinding
        || session.queue_paused
        || session
            .scheduled_prompts
            .next_send_at()
            .is_none_or(|send_at| send_at > now)
    {
        return false;
    }
    for prompt in session.scheduled_prompts.take_due(now) {
        queue_prompt(session, prompt);
    }
    true
}

fn queue_selected_prompt(session: &mut AgentSessionState, id: u64) -> bool {
    if session.rewinding {
        return false;
    }
    let Some(prompt) = session.scheduled_prompts.remove(id) else {
        return false;
    };
    let id = queue_prompt(session, prompt);
    if session.queue_paused {
        // The others stay paused.
        session.send_now = Some(id);
    }
    true
}

fn queue_prompt(session: &mut AgentSessionState, prompt: ScheduledPrompt) -> u64 {
    session
        .prompt_queue
        .enqueue(prompt.text, prompt.attachments)
}

#[cfg(test)]
mod tests {
    use std::{path::PathBuf, time::Duration};

    use creso_agents::{AgentRunState, ProviderId};

    use super::*;

    fn parked_chat() -> AgentSessionState {
        let mut session = AgentSessionState::new(
            1,
            String::from("codex-1"),
            PathBuf::from("/workspace"),
            ProviderId::Codex,
            None,
            None,
            String::from("Chat"),
        );
        session.mark_parked();
        session
    }

    #[test]
    fn due_prompts_wait_in_send_order_while_a_parked_chat_reconnects() {
        let mut session = parked_chat();
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(60);
        let later = now + Duration::from_secs(60);
        session.prompt_queue.enqueue("earlier".into(), Vec::new());
        session
            .scheduled_prompts
            .enqueue("first".into(), Vec::new(), now);
        let future = session
            .scheduled_prompts
            .enqueue("later".into(), Vec::new(), later);
        session
            .scheduled_prompts
            .enqueue("second".into(), Vec::new(), now);

        assert!(queue_due_prompts(&mut session, now));
        assert!(!session.hub_connected);
        assert_eq!(session.run_state, AgentRunState::Idle);
        assert_eq!(session.messages.len(), 0);
        assert_eq!(
            session
                .prompt_queue
                .iter()
                .map(|item| item.text.as_str())
                .collect::<Vec<_>>(),
            ["earlier", "first", "second"],
        );
        assert_eq!(
            session.scheduled_prompts.iter().next().map(|item| item.id),
            Some(future)
        );
        assert!(!queue_due_prompts(&mut session, now));
    }

    #[test]
    fn send_now_queues_only_the_selected_prompt_once() {
        let mut session = parked_chat();
        let now = SystemTime::UNIX_EPOCH;
        let first = session
            .scheduled_prompts
            .enqueue("first".into(), Vec::new(), now);
        let second = session
            .scheduled_prompts
            .enqueue("second".into(), Vec::new(), now);

        session.rewinding = true;
        assert!(!queue_selected_prompt(&mut session, second));
        assert!(!queue_due_prompts(&mut session, now));
        session.rewinding = false;
        assert!(queue_selected_prompt(&mut session, second));
        assert!(!queue_selected_prompt(&mut session, second));
        assert_eq!(
            session
                .prompt_queue
                .iter()
                .next()
                .map(|item| item.text.as_str()),
            Some("second")
        );
        assert_eq!(
            session.scheduled_prompts.iter().next().map(|item| item.id),
            Some(first)
        );
    }
}
