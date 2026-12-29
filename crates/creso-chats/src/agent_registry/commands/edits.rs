//! Changes a view makes to one chat: its composer, its queue, and notes in its transcript.

use std::path::Path;
use std::time::SystemTime;

use creso_agents::{AgentRunState, ChatMessageRole, ContextAttachment, LocalSessionId, ProviderId};

use crate::agent_panel::mark_exited;
use crate::agent_registry::AgentRegistry;
use crate::context::Cx;

impl AgentRegistry {
    /// Adds `attachment` to the composer of the chat. The caller redraws itself.
    pub fn attach(
        cwd: &Path,
        local_id: LocalSessionId,
        attachment: ContextAttachment,
        cx: &mut Cx<'_>,
    ) {
        Self::with_session_mut(cwd, local_id, cx, |chat| {
            chat.attachments.push(attachment);
        });
    }

    /// Removes the attachment at `index` of the composer.
    pub fn detach(cwd: &Path, local_id: LocalSessionId, index: usize, cx: &mut Cx<'_>) {
        Self::with_session_mut(cwd, local_id, cx, |chat| {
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
        Self::with_session_mut(cwd, local_id, cx, |chat| {
            chat.attachments = attachments;
        });
    }

    /// Empties the composer after its prompt was sent. The caller redraws itself.
    pub fn clear_attachments(cwd: &Path, local_id: LocalSessionId, cx: &mut Cx<'_>) {
        Self::with_session_mut(cwd, local_id, cx, |chat| chat.attachments.clear());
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
        Self::with_session_mut(cwd, local_id, cx, |chat| {
            chat.attachments.clear();
            chat.scheduled_prompts.enqueue(prompt, attachments, send_at);
        });
        Self::persist_live_session(cwd, local_id, cx);
        Self::ensure_timer_running(cx);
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
        Self::with_session_mut(cwd, local_id, cx, |chat| {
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
        Self::with_session_mut(cwd, local_id, cx, |chat| {
            chat.prompt_queue.edit(id, text, attachments)
        })
        .unwrap_or(false)
    }

    /// Removes queued prompt `id`.
    pub fn remove_queued_prompt(cwd: &Path, local_id: LocalSessionId, id: u64, cx: &mut Cx<'_>) {
        Self::with_session_mut(cwd, local_id, cx, |chat| {
            chat.remove_queued_prompt(id);
        });
    }

    /// Empties the queue, except for the prompt `keep` that already waits for the connection.
    pub fn clear_queue(cwd: &Path, local_id: LocalSessionId, keep: Option<u64>, cx: &mut Cx<'_>) {
        Self::with_session_mut(cwd, local_id, cx, |chat| {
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
        Self::with_session_mut(cwd, local_id, cx, |chat| chat.rewinding = true);
    }

    /// Adds a note for the reader to the transcript and saves it.
    pub fn add_note(cwd: &Path, local_id: LocalSessionId, note: String, cx: &mut Cx<'_>) {
        let added = Self::with_session_mut(cwd, local_id, cx, |chat| {
            chat.push_message(ChatMessageRole::System, note, Vec::new(), false);
        });
        if added.is_some() {
            Self::persist_live_session(cwd, local_id, cx);
        }
    }

    /// Clears the error of a chat whose folder is trusted now: its next message connects again.
    pub fn folder_trusted(cwd: &Path, local_id: LocalSessionId, cx: &mut Cx<'_>) {
        Self::with_session_mut(cwd, local_id, cx, |chat| {
            mark_exited(chat);
            chat.last_error = None;
            chat.run_state = AgentRunState::Idle;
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

    /// Notes for each running chat whether its MCP servers differ from what a new one would get.
    pub fn mark_changed_servers(cx: &mut Cx<'_>) {
        let Some(registry) = cx.try_global::<Self>() else {
            return;
        };
        let mut changes = Vec::new();
        for (path, runtime) in &registry.workspaces {
            let now = cx.servers_fingerprint(path);
            let running = runtime
                .sessions
                .iter()
                .filter(|chat| chat.hub_connected && chat.target.is_none());
            let changed = running.filter_map(|chat| {
                let changed = chat.mcp.fingerprint != now;
                (chat.mcp_changed != changed).then_some((path.clone(), chat.local_id, changed))
            });
            changes.extend(changed);
        }
        if changes.is_empty() {
            return;
        }
        cx.update_global::<Self, _>(|registry, _| {
            for (path, local_id, changed) in changes {
                let runtime = registry.workspaces.get_mut(&path);
                if let Some(chat) = runtime.and_then(|runtime| runtime.session_mut(local_id)) {
                    chat.mcp_changed = changed;
                }
            }
        });
    }
}
