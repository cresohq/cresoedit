//! Marking a chat to come back to it, from its tab or the Remote Companion.

use std::path::Path;

use creso_agents::LocalSessionId;
use creso_kit::{App, BorrowAppContext};

use super::runtime::WorkspaceAgentRuntime;
use super::{AgentRegistry, StoreLoadState, normalize_workspace_path};

#[cfg(test)]
mod tests;

/// What setting a mark changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MarkChange {
    /// The chat is gone or already had this value.
    None,
    /// Only the open chat changed; it has nothing worth saving yet, or its store is not loaded.
    Session,
    /// The chat store changed as well and must be saved.
    Stored,
}

fn set_marked(
    runtime: &mut WorkspaceAgentRuntime,
    local_id: LocalSessionId,
    marked: bool,
) -> MarkChange {
    let Some(session) = runtime.session_mut(local_id) else {
        return MarkChange::None;
    };
    if session.marked == marked {
        return MarkChange::None;
    }
    session.marked = marked;
    let chat_id = session.chat_id.clone();
    if session.ephemeral
        || runtime.load_state != StoreLoadState::Loaded
        || runtime.chat_store.load_error().is_some()
    {
        return MarkChange::Session;
    }
    if runtime.chat_store.set_marked(&chat_id, marked) {
        return MarkChange::Stored;
    }
    let unsaved = runtime
        .session(local_id)
        .filter(|session| session.has_persistable_content())
        .map(|session| session.to_stored_chat(false));
    let Some(unsaved) = unsaved else {
        return MarkChange::Session;
    };
    runtime.chat_store.upsert(unsaved);
    MarkChange::Stored
}

impl AgentRegistry {
    /// Sets or clears a chat's mark, saves it, and updates the windows of its project.
    pub fn set_chat_marked(cwd: &Path, local_id: LocalSessionId, marked: bool, cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let canonical_cwd = normalize_workspace_path(cwd);
        let change = cx.update_global::<Self, _>(|reg, cx| {
            let Some(runtime) = reg.workspaces.get_mut(&canonical_cwd) else {
                return MarkChange::None;
            };
            let change = set_marked(runtime, local_id, marked);
            if change == MarkChange::Stored {
                let snapshot = runtime.chat_store.take_persist_snapshot();
                reg.persistence
                    .persist_async(canonical_cwd.clone(), snapshot, cx);
            }
            change
        });
        if change != MarkChange::None {
            Self::notify_workspace_windows(&canonical_cwd, cx);
        }
    }

    pub(super) fn mark_remote_chat(cwd: &Path, chat_id: &str, marked: bool, cx: &mut App) {
        if let Some(local_id) = Self::find_local_id_by_chat_id(cwd, chat_id, cx) {
            Self::set_chat_marked(cwd, local_id, marked, cx);
        }
    }
}
