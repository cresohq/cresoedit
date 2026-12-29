//! Marking a chat to come back to it, from its tab or the Remote Companion.

use std::path::Path;

use crate::context::Cx;
use creso_agents::LocalSessionId;

use super::runtime::WorkspaceAgentRuntime;
use super::{AgentRegistry, Used, normalize_workspace_path};

#[cfg(test)]
mod tests;

/// Sets the mark of a chat. Returns whether it had another one.
fn set_marked(runtime: &mut WorkspaceAgentRuntime, local_id: LocalSessionId, marked: bool) -> bool {
    let Some(session) = runtime.session(local_id) else {
        return false;
    };
    if session.marked == marked {
        return false;
    }
    if let Some(session) = runtime.session_mut(local_id) {
        session.marked = marked;
    }
    true
}

impl AgentRegistry {
    /// Sets or clears a chat's mark and saves it.
    pub fn set_chat_marked(cwd: &Path, local_id: LocalSessionId, marked: bool, cx: &mut Cx<'_>) {
        if !cx.has_global::<Self>() {
            return;
        }
        let canonical_cwd = normalize_workspace_path(cwd);
        cx.update_global::<Self, _>(|reg, cx| {
            let Some(runtime) = reg.workspaces.get_mut(&canonical_cwd) else {
                return;
            };
            if set_marked(runtime, local_id, marked) {
                // Its place in the lists stays.
                reg.save_chat(&canonical_cwd, local_id, Used::Before, cx);
            }
        });
    }

    pub(super) fn mark_remote_chat(cwd: &Path, chat_id: &str, marked: bool, cx: &mut Cx<'_>) {
        if let Some(local_id) = Self::find_local_id_by_chat_id(cwd, chat_id, cx) {
            Self::set_chat_marked(cwd, local_id, marked, cx);
        }
    }
}
