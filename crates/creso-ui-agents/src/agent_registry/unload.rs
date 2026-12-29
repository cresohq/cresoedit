//! Unloads a project whose folder is about to be renamed, so its chats are complete on disk and
//! no agent runs in the folder.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::context::{Cx, ReadCx, Task};

use super::delegation::RunHost;
use super::{AgentRegistry, StoreLoadState, WorkspaceAgentRuntime, normalize_workspace_path};
use creso_agents::AgentError;

impl WorkspaceAgentRuntime {
    /// Whether unloading would interrupt an agent or lose something not saved with the chats.
    /// Planned messages do not count: they are saved and continue after loading again.
    #[must_use]
    pub fn blocks_unload(&self, now: SystemTime) -> bool {
        self.load_state == StoreLoadState::Loading
            || !self.restoring_chats.is_empty()
            || self.has_active_work()
            || self.has_live_target()
            || self.has_background_work(now)
            || self.has_usage_limit_continues()
    }
}

impl AgentRegistry {
    /// The canonical path of the project at `cwd` for a new agent.
    ///
    /// # Errors
    ///
    /// A message while its folder is being renamed.
    pub(super) fn startable_path(cwd: &Path, cx: &ReadCx<'_>) -> Result<PathBuf, String> {
        let canonical = normalize_workspace_path(cwd);
        if cx.is_moving(&canonical) {
            return Err(String::from(tr!(
                "agents.shared.project_folder_is_being_renamed"
            )));
        }
        Ok(canonical)
    }

    /// Whether the project at `canonical_cwd` can be unloaded now.
    #[must_use]
    pub fn can_unload(canonical_cwd: &Path, cx: &ReadCx<'_>) -> bool {
        cx.try_global::<Self>()
            .and_then(|registry| registry.workspaces.get(canonical_cwd))
            .is_none_or(|runtime| !runtime.blocks_unload(cx.time()))
    }

    /// Stops the idle agents of the project at `canonical_cwd` and forgets it, also while it is
    /// open in a window or pinned. The task resolves once its chats are on disk.
    pub fn unload_workspace(canonical_cwd: &Path, cx: &mut Cx<'_>) -> Task<Result<(), AgentError>> {
        if !cx.has_global::<Self>() {
            return Task::ready(Ok(()));
        }
        cx.update_global::<Self, _>(|registry, cx| {
            registry.remove_workspace(canonical_cwd, cx);
            registry
                .persistence
                .settle_task(canonical_cwd.to_path_buf(), cx)
        })
    }

    /// Whether the project at `canonical_cwd` is loaded, and then whether it is pinned for the
    /// Remote Companion.
    #[must_use]
    pub fn loaded_pin(canonical_cwd: &Path, cx: &ReadCx<'_>) -> Option<bool> {
        cx.try_global::<Self>()?
            .workspaces
            .get(canonical_cwd)
            .map(|runtime| runtime.pinned_for_remote)
    }

    /// Loads a project again after [`Self::unload_workspace`], also without a window: its planned
    /// messages are only sent while it is loaded.
    pub fn reload_workspace(canonical_cwd: PathBuf, pinned: bool, cx: &mut Cx<'_>) {
        if !cx.has_global::<Self>() {
            return;
        }
        cx.update_global::<Self, _>(|registry, _| {
            let runtime = registry.ensure_workspace_mut(&canonical_cwd, pinned);
            runtime.pinned_for_remote |= pinned;
        });
        Self::load_workspace_store_async(canonical_cwd, cx);
    }

    /// Saves the chats of a workspace in the background, closes its agents, and removes it.
    pub(super) fn remove_workspace(&mut self, canonical_cwd: &Path, cx: &mut Cx<'_>) {
        let Some(mut runtime) = self.workspaces.remove(canonical_cwd) else {
            return;
        };
        if runtime.load_state == StoreLoadState::Loaded
            && runtime.chat_store.load_error().is_none()
            && (runtime.flush_sessions_into_store()
                || runtime.chat_store.has_pending_archive_write())
        {
            let snapshot = runtime.chat_store.take_persist_snapshot();
            self.persistence
                .persist_async(canonical_cwd.to_path_buf(), snapshot, cx);
        }
        creso_agents::delegation::forget_project(&mut RunHost(cx), canonical_cwd);
        for session in &runtime.sessions {
            if session.hub_connected {
                self.close_hub_session(session.local_id);
            }
            self.session_index.remove(&session.local_id);
        }
    }
}
