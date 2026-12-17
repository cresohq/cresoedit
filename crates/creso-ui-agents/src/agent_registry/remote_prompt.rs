//! Sending prompts, optionally with images, from the Remote Companion into a chat.

use std::path::{Path, PathBuf};

use creso_agents::{AttachedImage, ContextAttachment};
use creso_remote::{SendPromptError, SendPromptReply};
use gpui_kit::{App, BorrowAppContext};

use super::AgentRegistry;
use crate::agent_panel::AgentSessionState;

impl AgentRegistry {
    /// Sends `prompt` to the chat `chat_id` in `cwd`: reconnects it if parked, queues the prompt
    /// while it is busy, and sends it right away otherwise.
    pub fn handle_remote_send_prompt(cwd: &Path, chat_id: &str, prompt: &str, cx: &mut App) {
        let _ = Self::send_remote_prompt(cwd, chat_id, prompt, Vec::new(), cx);
    }

    /// Like [`Self::handle_remote_send_prompt`] with images that were already validated off the
    /// UI thread, and reports the outcome to the waiting companion request.
    pub(super) fn handle_remote_prompt_with_images(
        cwd: &Path,
        chat_id: &str,
        prompt: &str,
        images: Vec<AttachedImage>,
        reply: Option<SendPromptReply>,
        cx: &mut App,
    ) {
        let result = Self::send_remote_prompt(cwd, chat_id, prompt, images, cx);
        if let Some(reply) = reply {
            reply.respond(result);
        }
    }

    fn send_remote_prompt(
        cwd: &Path,
        chat_id: &str,
        prompt: &str,
        images: Vec<AttachedImage>,
        cx: &mut App,
    ) -> Result<(), SendPromptError> {
        let trimmed = prompt.trim();
        if trimmed.is_empty() && images.is_empty() {
            return Err(SendPromptError::Empty);
        }
        let local_id =
            Self::find_local_id_by_chat_id(cwd, chat_id, cx).ok_or(SendPromptError::Missing)?;
        let attachments = image_attachments(images);
        let live_id = Self::ensure_session_connected(cwd, local_id, cx);
        let (connected, is_busy, has_plan) = {
            let session = cx
                .global::<Self>()
                .workspaces
                .get(cwd)
                .and_then(|rt| rt.session(live_id))
                .ok_or(SendPromptError::Missing)?;
            check_images(session, &attachments)?;
            (
                session.hub_connected,
                session.run_state.is_busy(),
                session.pending_plan.is_some(),
            )
        };
        if has_plan {
            let _ = Self::respond_plan(cwd, live_id, false, None, cx);
        }
        if !connected {
            return Err(Self::send_failure(cwd, live_id, cx));
        }
        if is_busy {
            cx.update_global::<Self, _>(|reg, _| {
                if let Some(rt) = reg.workspaces.get_mut(cwd)
                    && let Some(s) = rt.session_mut(live_id)
                {
                    queue_remote_prompt(s, trimmed.to_owned(), attachments);
                }
            });
            Self::notify_workspace_windows(cwd, cx);
            Ok(())
        } else if Self::dispatch_prompt_now(cwd, live_id, trimmed, &attachments, cx) {
            Ok(())
        } else {
            Err(Self::send_failure(cwd, live_id, cx))
        }
    }

    /// Why a prompt could not go out, from the session's last error when it has one.
    fn send_failure(
        cwd: &Path,
        local_id: creso_agents::LocalSessionId,
        cx: &App,
    ) -> SendPromptError {
        let reason = cx
            .global::<Self>()
            .workspaces
            .get(cwd)
            .and_then(|rt| rt.session(local_id))
            .and_then(|s| s.last_error.clone())
            .unwrap_or_else(|| {
                String::from(
                    "The agent is not connected. Open the chat in CresoEdit and try again.",
                )
            });
        SendPromptError::Failed(reason)
    }
}

/// Wraps images from the phone as header attachments, labeled in the order they were picked.
fn image_attachments(images: Vec<AttachedImage>) -> Vec<ContextAttachment> {
    images
        .into_iter()
        .enumerate()
        .map(|(index, image)| ContextAttachment {
            label: format!("Image {}", index + 1),
            path: PathBuf::new(),
            line_range: None,
            snippet: None,
            image: Some(image),
            prompt_skill: false,
            inline_range: None,
        })
        .collect()
}

/// Rejects images for an agent that reported it cannot take them.
fn check_images(
    session: &AgentSessionState,
    attachments: &[ContextAttachment],
) -> Result<(), SendPromptError> {
    if session.supports_images == Some(false) && attachments.iter().any(|a| a.image.is_some()) {
        Err(SendPromptError::ImagesUnsupported)
    } else {
        Ok(())
    }
}

/// Queues a prompt behind the running turn, like the desktop composer does.
fn queue_remote_prompt(
    session: &mut AgentSessionState,
    text: String,
    attachments: Vec<ContextAttachment>,
) {
    let id = session.prompt_queue.enqueue(text, attachments);
    if session.full_auto && session.automatic_prompt.is_none() {
        session.automatic_prompt = Some(id);
    }
}

#[cfg(test)]
mod tests;
