//! Where the agent of a chat runs, when an extension provides the place.

use std::path::Path;

use creso_agents::ContextAttachment;
use creso_agents::chat_store::TargetBinding;
use creso_extension_api::targets::Phase;
use creso_ssh::RemotePath;
use serde::{Deserialize, Serialize};

use crate::words::{ChatError, ChatText};

/// The target of a chat and its state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetInfo {
    pub binding: TargetBinding,
    pub state: Phase,
    /// What the target says about its state.
    pub message: String,
    /// The extension that provides the target runs.
    pub live: bool,
}

impl TargetInfo {
    /// The target of a chat whose extension does not run (it is restored, or was closed).
    #[must_use]
    pub fn ended(binding: TargetBinding) -> Self {
        Self {
            binding,
            state: Phase::Ended,
            message: ChatText::TargetUnavailable.text(),
            live: false,
        }
    }

    /// The folder paths in the chat are relative to.
    #[must_use]
    pub fn path_root(&self) -> &Path {
        let path = &self.binding.location;
        RemotePath::parse(path).map_or(path.as_path(), |remote| Path::new(remote.client_path()))
    }

    /// Points attachments of files in `project` to the same files in the target.
    pub fn map_attachments(&self, project: &Path, attachments: &mut [ContextAttachment]) {
        for item in attachments {
            if let Ok(rel) = item.path.strip_prefix(project) {
                item.path = self.path_root().join(rel);
            }
        }
    }

    /// The working directory of the ready target.
    ///
    /// # Errors
    /// Returns an error if the target is not ready.
    pub fn location(&self) -> Result<&Path, ChatError> {
        if self.live && self.state == Phase::Ready {
            Ok(&self.binding.location)
        } else {
            Err(ChatError::TargetUnavailable)
        }
    }
}
