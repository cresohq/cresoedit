//! Pasted images. The client that pastes one decodes it; until its image or its failure arrives,
//! the chat waits and nothing can be sent.

use crate::words::ChatText;
use std::path::{Path, PathBuf};

use crate::context::Cx;
use creso_agents::{AttachedImage, ContextAttachment, LocalSessionId};

use super::AgentRegistry;
use crate::agent_panel::AgentSessionState;

impl AgentRegistry {
    /// Marks a chat as waiting for the image of `paste`, which keeps Send disabled.
    pub(crate) fn begin_paste(cwd: &Path, local_id: LocalSessionId, paste: u64, cx: &mut Cx<'_>) {
        Self::with_session_mut(cwd, local_id, cx, |session| {
            session.pending_image_pastes.insert(paste);
        });
    }

    /// Ends the paste `paste` of a chat, with its image if it could be read. Returns whether the
    /// image is attached now.
    pub(crate) fn finish_paste(
        cwd: &Path,
        local_id: LocalSessionId,
        paste: u64,
        image: Option<AttachedImage>,
        cx: &mut Cx<'_>,
    ) -> bool {
        Self::with_session_mut(cwd, local_id, cx, |session| {
            let waited = session.pending_image_pastes.remove(&paste);
            match image {
                Some(image) if waited => {
                    attach(session, image);
                    true
                }
                _ => false,
            }
        })
        .unwrap_or(false)
    }
}

fn attach(session: &mut AgentSessionState, image: AttachedImage) {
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
}

#[cfg(test)]
mod tests;
