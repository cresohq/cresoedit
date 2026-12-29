//! Clipboard image pastes that decode in the background before they become chat attachments.
//!
//! A pending paste belongs to a chat in the shared registry, not to the window that started it:
//! paste IDs are unique across all windows, and the decode result goes back to the chat it was
//! pasted into even when that window has since switched projects or closed.

use crate::words::ChatText;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::context::Cx;
use creso_agents::{AgentError, AttachedImage, ContextAttachment, LocalSessionId};

use super::{AgentRegistry, WorkspaceAgentRuntime, normalize_workspace_path};
use crate::agent_panel::AgentSessionState;

/// Process-wide source of paste IDs, so pastes from different windows never share one.
static NEXT_IMAGE_PASTE_ID: AtomicU64 = AtomicU64::new(1);

/// A paste waiting for its image to decode, bound to the chat it was pasted into.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingImagePaste {
    pub cwd: PathBuf,
    pub chat_id: String,
    pub id: u64,
}

/// What became of a finished paste.
#[derive(Debug)]
pub enum ImagePasteOutcome {
    /// The image was added to the chat's attachments.
    Attached,
    /// The image could not be decoded; the chat no longer waits for it.
    Failed(AgentError),
    /// The chat is gone or no longer waits for this paste.
    Stale,
}

fn next_image_paste_id() -> u64 {
    NEXT_IMAGE_PASTE_ID.fetch_add(1, Ordering::Relaxed)
}

impl AgentRegistry {
    /// Marks `local_id` in `cwd` as waiting for a pasted image, which keeps Send disabled.
    pub fn begin_image_paste(
        cwd: &Path,
        local_id: LocalSessionId,
        cx: &mut Cx<'_>,
    ) -> Option<PendingImagePaste> {
        if !cx.has_global::<Self>() {
            return None;
        }
        let canonical = normalize_workspace_path(cwd);
        let id = next_image_paste_id();
        let chat_id = cx.update_global::<Self, _>(|reg, _| {
            reg.workspaces
                .get_mut(&canonical)?
                .begin_image_paste(local_id, id)
        })?;
        Self::notify_workspace_windows(&canonical, cx);
        Some(PendingImagePaste {
            cwd: canonical,
            chat_id,
            id,
        })
    }

    /// Resolves `paste` in the chat it was pasted into and refreshes every window showing it.
    pub fn finish_image_paste(
        paste: &PendingImagePaste,
        decoded: Result<AttachedImage, AgentError>,
        cx: &mut Cx<'_>,
    ) -> ImagePasteOutcome {
        if !cx.has_global::<Self>() {
            return ImagePasteOutcome::Stale;
        }
        let outcome = cx.update_global::<Self, _>(|reg, _| {
            reg.workspaces
                .get_mut(&paste.cwd)
                .map_or(ImagePasteOutcome::Stale, |rt| {
                    rt.finish_image_paste(&paste.chat_id, paste.id, decoded)
                })
        });
        if !matches!(outcome, ImagePasteOutcome::Stale) {
            Self::notify_workspace_windows(&paste.cwd, cx);
        }
        outcome
    }
}

impl AgentRegistry {
    /// Ends the paste `paste` of a chat, with its image if it could be read. Returns whether the
    /// image is attached now.
    pub(crate) fn finish_paste(
        cwd: &Path,
        local_id: LocalSessionId,
        paste: u64,
        image: Option<AttachedImage>,
        cx: &mut Cx<'_>,
    ) -> bool {
        Self::with_session_mut(cwd, local_id, true, cx, |session| {
            if let Some(image) = image {
                let outcome = finish_session_paste(session, paste, Ok(image));
                matches!(outcome, ImagePasteOutcome::Attached)
            } else {
                session.pending_image_pastes.remove(&paste);
                false
            }
        })
        .unwrap_or(false)
    }
}

impl WorkspaceAgentRuntime {
    /// Records paste `id` on `local_id` and returns the chat it belongs to.
    pub fn begin_image_paste(&mut self, local_id: LocalSessionId, id: u64) -> Option<String> {
        let session = self.session_mut(local_id)?;
        session.pending_image_pastes.insert(id);
        Some(session.chat_id.clone())
    }

    /// Resolves paste `id` in the chat `chat_id`, wherever that chat's session now lives.
    pub fn finish_image_paste(
        &mut self,
        chat_id: &str,
        id: u64,
        decoded: Result<AttachedImage, AgentError>,
    ) -> ImagePasteOutcome {
        self.sessions
            .iter_mut()
            .find(|s| !s.ephemeral && s.chat_id == chat_id)
            .map_or(ImagePasteOutcome::Stale, |s| {
                finish_session_paste(s, id, decoded)
            })
    }
}

fn finish_session_paste(
    session: &mut AgentSessionState,
    id: u64,
    decoded: Result<AttachedImage, AgentError>,
) -> ImagePasteOutcome {
    if !session.pending_image_pastes.remove(&id) {
        return ImagePasteOutcome::Stale;
    }
    match decoded {
        Ok(image) => {
            let next = session
                .attachments
                .iter()
                .filter(|chip| chip.image.is_some())
                .count()
                + 1;
            session.attachments.push(ContextAttachment {
                label: ChatText::Screenshot(next).text(),
                path: PathBuf::new(),
                line_range: None,
                snippet: None,
                image: Some(image),
                prompt_skill: false,
                inline_range: None,
            });
            ImagePasteOutcome::Attached
        }
        Err(err) => ImagePasteOutcome::Failed(err),
    }
}

#[cfg(test)]
mod tests;
