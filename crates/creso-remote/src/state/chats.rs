//! Reading the chats of a workspace for the HTTP routes.

use std::path::PathBuf;
use std::sync::Arc;

use creso_agents::chat_search::ActiveChatSource;

use super::RemoteBridge;
use crate::protocol::{ArchivedChatSnapshot, ChatDetailDto, WorkspaceChatsResponse};

/// The chats of a workspace as a search reads them. Messages of active chats are shared, and
/// archived ones are read from disk while searching.
pub(crate) struct SearchedChats {
    pub(crate) active: Vec<ActiveChatSource>,
    pub(crate) archived: Arc<Vec<ArchivedChatSnapshot>>,
}

impl RemoteBridge {
    /// Returns overview, active/archived chat summaries, and provider options for one workspace.
    #[must_use]
    pub fn workspace_chats(&self, workspace_id: &str) -> Option<WorkspaceChatsResponse> {
        let guard = self.inner.workspaces.read().ok()?;
        let ws = guard.get(workspace_id)?;
        let workspace = ws.overview.clone()?;
        let active = ws.active_chats.iter().map(|c| c.summary.clone()).collect();
        let archived = ws
            .archived_chats
            .iter()
            .map(|c| c.summary.clone())
            .collect();
        let pilot = self.pilot_status(workspace_id);
        Some(WorkspaceChatsResponse {
            workspace,
            active,
            archived,
            providers: ws.providers.clone(),
            pilot,
        })
    }

    /// Returns the full detail payload for an active chat.
    #[must_use]
    pub fn active_chat_detail(&self, workspace_id: &str, chat_id: &str) -> Option<ChatDetailDto> {
        let guard = self.inner.workspaces.read().ok()?;
        let ws = guard.get(workspace_id)?;
        ws.active_chats
            .iter()
            .find(|chat| chat.summary.chat_id == chat_id)
            .cloned()
    }

    /// The folder of a project phones can see.
    pub(crate) fn project_root(&self, workspace_id: &str) -> Option<PathBuf> {
        let guard = self.inner.workspaces.read().ok()?;
        Some(guard.get(workspace_id)?.root_path.clone())
    }

    pub(crate) fn archived_chat(
        &self,
        workspace_id: &str,
        chat_id: &str,
    ) -> Option<(PathBuf, ArchivedChatSnapshot)> {
        let guard = self.inner.workspaces.read().ok()?;
        let ws = guard.get(workspace_id)?;
        let chat = ws
            .archived_chats
            .iter()
            .find(|chat| chat.summary.chat_id == chat_id)?;
        Some((ws.root_path.clone(), chat.clone()))
    }

    /// The chats a search in the workspace reads, in the order of the lists.
    pub(crate) fn searched_chats(&self, workspace_id: &str) -> Option<SearchedChats> {
        let guard = self.inner.workspaces.read().ok()?;
        let ws = guard.get(workspace_id)?;
        let active = ws.active_chats.iter().map(|chat| ActiveChatSource {
            chat_id: chat.summary.chat_id.clone(),
            title: chat.summary.title.clone(),
            provider: chat.summary.provider,
            updated_at_secs: chat.summary.updated_at_secs,
            messages: chat.messages.clone(),
        });
        Some(SearchedChats {
            active: active.collect(),
            archived: ws.archived_chats.clone(),
        })
    }
}
