//! Codex chat rewinds: the RPC and the registry side of ending a rewind.
//!
//! A rewind keeps its chat locked (`rewinding`) from the preview until the reply. The window
//! that started it may close or switch projects in between, so ending it only needs the
//! project and chat captured at the start, never a window.

use crate::words::ChatText;
use std::path::Path;

use crate::context::{Cx, ReadCx};
use creso_agents::{AgentError, ChatMessageRole, ContextAttachment, LocalSessionId, RewindPlan};

use creso_chats_client::protocol::RewoundPrompt;

use super::{AgentRegistry, normalize_workspace_path};

impl AgentRegistry {
    /// Starts a Codex thread rewind RPC on the global hub.
    ///
    /// # Errors
    /// Returns an error if the rewind cannot be sent to a live agent session.
    pub fn rewind_session(
        local_id: LocalSessionId,
        plan: RewindPlan,
        cx: &ReadCx<'_>,
    ) -> Result<async_channel::Receiver<Result<RewindPlan, AgentError>>, AgentError> {
        cx.global::<Self>().hub.rewind(local_id, plan)
    }

    /// Ends a rewind of `local_id` in the project at `cwd` (the project the rewind started in)
    /// and unlocks the chat.
    ///
    /// With `rewound_from`, the agent has rewound its thread: the message with that id and every
    /// later one leave the chat, and the chat is saved. Without it (cancelled or failed), the
    /// messages stay as they are.
    ///
    /// Returns the number of messages left, or `None` when the chat no longer exists.
    pub fn finish_rewind(
        cwd: &Path,
        local_id: LocalSessionId,
        rewound_from: Option<u64>,
        cx: &mut Cx<'_>,
    ) -> Option<usize> {
        let canonical = normalize_workspace_path(cwd);
        let remaining = Self::with_session_mut(&canonical, local_id, true, cx, |s| {
            s.rewinding = false;
            if let Some(first_removed) = rewound_from {
                s.messages.retain(|msg| msg.id < first_removed);
                s.last_error = None;
            }
            s.messages.len()
        })?;
        if rewound_from.is_some() {
            Self::clear_usage_limit_continue(&canonical, local_id, cx);
            Self::persist_live_session(&canonical, local_id, cx);
        }
        Some(remaining)
    }

    /// Sends the edited prompt of a finished rewind if it should be sent and the agent takes it.
    /// Otherwise it is kept as a system message if it should be, so its text is not lost.
    ///
    /// Returns `true` when the prompt was sent.
    pub(crate) fn go_on_after_rewind(
        cwd: &Path,
        local_id: LocalSessionId,
        prompt: RewoundPrompt,
        cx: &mut Cx<'_>,
    ) -> bool {
        let RewoundPrompt {
            text,
            attachments,
            send,
            keep,
        } = prompt;
        let canonical = normalize_workspace_path(cwd);
        if send && Self::dispatch_prompt_now(&canonical, local_id, &text, &attachments, cx) {
            return true;
        }
        if keep {
            Self::keep_unsent_rewind_prompt(&canonical, local_id, &text, attachments, cx);
        }
        false
    }

    /// Adds the edited prompt of a rewind that was not sent to the chat as a system message.
    pub fn keep_unsent_rewind_prompt(
        cwd: &Path,
        local_id: LocalSessionId,
        text: &str,
        attachments: Vec<ContextAttachment>,
        cx: &mut Cx<'_>,
    ) {
        let canonical = normalize_workspace_path(cwd);
        let pushed = Self::with_session_mut(&canonical, local_id, true, cx, |s| {
            s.push_message(
                ChatMessageRole::System,
                format!("{}\n\n{text}", ChatText::UnsentRewindPrompt.text()),
                attachments,
                false,
            );
        })
        .is_some();
        if pushed {
            Self::persist_live_session(&canonical, local_id, cx);
        }
    }
}

#[cfg(test)]
mod tests;
