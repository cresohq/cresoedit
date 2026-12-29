//! Changes a view makes to one chat: its composer, its queue, and notes in its transcript.

use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;

use creso_agents::{AgentRunState, ChatMessageRole, ContextAttachment, LocalSessionId, ProviderId};
use creso_git::client::TargetReview;

use crate::agent_panel::mark_exited;
use crate::agent_registry::AgentRegistry;
use crate::agent_registry::runtime::normalize_workspace_path;
use crate::context::Cx;

impl AgentRegistry {
    /// Adds `attachment` to the composer of the chat. The caller redraws itself.
    pub fn attach(
        cwd: &Path,
        local_id: LocalSessionId,
        attachment: ContextAttachment,
        cx: &mut Cx<'_>,
    ) {
        Self::with_session_mut(cwd, local_id, false, cx, |chat| {
            chat.attachments.push(attachment);
        });
    }

    /// Removes the attachment at `index` of the composer.
    pub fn detach(cwd: &Path, local_id: LocalSessionId, index: usize, cx: &mut Cx<'_>) {
        Self::with_session_mut(cwd, local_id, true, cx, |chat| {
            if index < chat.attachments.len() {
                chat.attachments.remove(index);
            }
        });
    }

    /// Replaces the attachments of the composer.
    pub fn set_attachments(
        cwd: &Path,
        local_id: LocalSessionId,
        attachments: Vec<ContextAttachment>,
        cx: &mut Cx<'_>,
    ) {
        Self::with_session_mut(cwd, local_id, true, cx, |chat| {
            chat.attachments = attachments;
        });
    }

    /// Empties the composer after its prompt was sent. The caller redraws itself.
    pub fn clear_attachments(cwd: &Path, local_id: LocalSessionId, cx: &mut Cx<'_>) {
        Self::with_session_mut(cwd, local_id, false, cx, |chat| chat.attachments.clear());
    }

    /// Plans the prompt of the composer for `send_at` and empties its attachments.
    pub fn plan_prompt(
        cwd: &Path,
        local_id: LocalSessionId,
        prompt: String,
        attachments: Vec<ContextAttachment>,
        send_at: SystemTime,
        cx: &mut Cx<'_>,
    ) {
        Self::with_session_mut(cwd, local_id, true, cx, |chat| {
            chat.attachments.clear();
            chat.scheduled_prompts.enqueue(prompt, attachments, send_at);
        });
        Self::persist_live_session(cwd, local_id, cx);
        Self::ensure_working_timer_running(cx);
    }

    /// Queues the prompt of the composer while the agent is busy. Returns whether it is the first
    /// one that waits for the connection, or `None` when the chat is gone.
    pub fn queue_prompt(
        cwd: &Path,
        local_id: LocalSessionId,
        prompt: String,
        attachments: Vec<ContextAttachment>,
        cx: &mut Cx<'_>,
    ) -> Option<bool> {
        Self::with_session_mut(cwd, local_id, true, cx, |chat| {
            chat.queue_user_prompt(prompt, attachments, chat.run_state)
        })
    }

    /// Changes queued prompt `id`. Returns `false` when it is gone or would be empty.
    pub fn edit_queued_prompt(
        cwd: &Path,
        local_id: LocalSessionId,
        id: u64,
        text: &str,
        attachments: Vec<ContextAttachment>,
        cx: &mut Cx<'_>,
    ) -> bool {
        Self::with_session_mut(cwd, local_id, true, cx, |chat| {
            chat.prompt_queue.edit(id, text, attachments)
        })
        .unwrap_or(false)
    }

    /// Removes queued prompt `id`.
    pub fn remove_queued_prompt(cwd: &Path, local_id: LocalSessionId, id: u64, cx: &mut Cx<'_>) {
        Self::with_session_mut(cwd, local_id, true, cx, |chat| {
            chat.remove_queued_prompt(id);
        });
    }

    /// Empties the queue, except for the prompt `keep` that already waits for the connection.
    pub fn clear_queue(cwd: &Path, local_id: LocalSessionId, keep: Option<u64>, cx: &mut Cx<'_>) {
        Self::with_session_mut(cwd, local_id, true, cx, |chat| {
            if let Some(id) = keep {
                chat.prompt_queue.clear_except(id);
            } else {
                chat.prompt_queue.clear();
            }
            chat.send_now = chat.send_now.filter(|id| Some(*id) == keep);
        });
    }

    /// Holds the chat back while its files are being rewound, until [`Self::finish_rewind`].
    pub fn begin_rewind(cwd: &Path, local_id: LocalSessionId, cx: &mut Cx<'_>) {
        Self::with_session_mut(cwd, local_id, true, cx, |chat| chat.rewinding = true);
    }

    /// Adds a note for the reader to the transcript and saves it.
    pub fn add_note(cwd: &Path, local_id: LocalSessionId, note: String, cx: &mut Cx<'_>) {
        let added = Self::with_session_mut(cwd, local_id, true, cx, |chat| {
            chat.push_message(ChatMessageRole::System, note, Vec::new(), false);
        });
        if added.is_some() {
            Self::persist_live_session(cwd, local_id, cx);
        }
    }

    /// Clears the error of a chat whose folder is trusted now: its next message connects again.
    pub fn folder_trusted(cwd: &Path, local_id: LocalSessionId, cx: &mut Cx<'_>) {
        Self::with_session_mut(cwd, local_id, true, cx, |chat| {
            mark_exited(chat);
            chat.last_error = None;
            chat.run_state = AgentRunState::Idle;
        });
    }

    /// Keeps the changes a target made for review; `None` when there are none. Returns `false`
    /// when the chat does not run in a target.
    pub fn set_target_review(
        cwd: &Path,
        local_id: LocalSessionId,
        review: Option<Arc<TargetReview>>,
        cx: &mut Cx<'_>,
    ) -> bool {
        Self::with_session_mut(cwd, local_id, true, cx, |chat| {
            chat.target
                .as_mut()
                .map(|target| target.review = review)
                .is_some()
        })
        .unwrap_or(false)
    }

    /// Drops `review` after it was applied or discarded, unless a newer one took its place.
    pub fn finish_target_review(
        cwd: &Path,
        local_id: LocalSessionId,
        review: &Arc<TargetReview>,
        cx: &mut Cx<'_>,
    ) {
        Self::with_session_mut(cwd, local_id, true, cx, |chat| {
            if let Some(target) = &mut chat.target
                && target
                    .review
                    .as_ref()
                    .is_some_and(|shown| Arc::ptr_eq(shown, review))
            {
                target.review = None;
            }
        });
    }

    /// The id for a new chat of `provider`, for one whose target is prepared before it starts.
    pub fn reserve_chat_id(cwd: &Path, provider: ProviderId, cx: &mut Cx<'_>) -> String {
        cx.update_global::<Self, _>(|registry, _| {
            registry
                .ensure_workspace_mut(cwd, false)
                .alloc_chat_id(provider)
        })
    }

    /// Notes for each chat of `cwd` whether its MCP servers differ from what a new one would get.
    pub fn set_mcp_changed(cwd: &Path, chats: &[(LocalSessionId, bool)], cx: &mut Cx<'_>) {
        let canonical = normalize_workspace_path(cwd);
        cx.update_global::<Self, _>(|registry, _| {
            let Some(runtime) = registry.workspaces.get_mut(&canonical) else {
                return;
            };
            for (local_id, changed) in chats {
                if let Some(chat) = runtime.session_mut(*local_id) {
                    chat.mcp_changed = *changed;
                }
            }
        });
        Self::notify_workspace_windows(&canonical, cx);
    }
}
