//! Unloads a project whose folder is about to be renamed, so its chats are complete on disk and
//! no agent runs in the folder.

use crate::words::ChatError;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::context::{Cx, ReadCx, Task};

use super::delegation::RunHost;
use super::{AgentRegistry, StoreLoadState, WorkspaceAgentRuntime, normalize_workspace_path};
use creso_chats_client::store::StoreError;
use creso_core::FolderMove;

impl WorkspaceAgentRuntime {
    /// Whether unloading would interrupt an agent or lose something not saved with the chats.
    /// Planned messages do not count: they are saved and continue after loading again.
    #[must_use]
    pub fn blocks_unload(&self, now: SystemTime) -> bool {
        self.load_state == StoreLoadState::Loading
            || !self.restoring_chats.is_empty()
            || self.has_active_work()
            || self.has_open_setup()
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
    pub(super) fn startable_path(cwd: &Path, cx: &ReadCx<'_>) -> Result<PathBuf, ChatError> {
        let canonical = normalize_workspace_path(cwd);
        if cx.is_moving(&canonical) {
            return Err(ChatError::ProjectMoving);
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
    pub fn unload_workspace(canonical_cwd: &Path, cx: &mut Cx<'_>) -> Task<Result<(), StoreError>> {
        if !cx.has_global::<Self>() {
            return Task::ready(Ok(()));
        }
        cx.update_global::<Self, _>(|registry, cx| {
            registry.remove_workspace(canonical_cwd, cx);
            registry.persistence.settle(canonical_cwd.to_path_buf(), cx)
        })
    }

    /// Resolves once the chats of the project at `canonical_cwd` are saved as they are now.
    pub(crate) fn chats_saved(
        canonical_cwd: &Path,
        cx: &ReadCx<'_>,
    ) -> Task<Result<(), StoreError>> {
        cx.try_global::<Self>().map_or_else(
            || Task::ready(Ok(())),
            |registry| registry.persistence.settle(canonical_cwd.to_path_buf(), cx),
        )
    }

    /// Notes that the folders of the unloaded `projects` are about to be renamed, and maybe
    /// `folders`, in which their chats may run. Nothing may be renamed after an error.
    pub fn begin_folder_move(
        projects: Vec<FolderMove>,
        folders: Vec<FolderMove>,
        cx: &ReadCx<'_>,
    ) -> Task<Result<(), StoreError>> {
        cx.try_global::<Self>().map_or_else(
            || Task::ready(Ok(())),
            |registry| registry.persistence.begin_move(projects, folders, cx),
        )
    }

    /// Takes the chats along to the folders that were renamed since [`Self::begin_folder_move`].
    /// Call it also when none was.
    pub fn finish_folder_move(cx: &ReadCx<'_>) -> Task<Result<(), StoreError>> {
        cx.try_global::<Self>().map_or_else(
            || Task::ready(Ok(())),
            |registry| registry.persistence.finish_move(cx),
        )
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
        self.save_all(canonical_cwd, cx);
        let Some(runtime) = self.workspaces.remove(canonical_cwd) else {
            return;
        };
        creso_agents::delegation::forget_project(&mut RunHost(cx), canonical_cwd);
        for session in &runtime.sessions {
            if session.hub_connected {
                self.close_hub_session(session.local_id);
            }
            self.session_index.remove(&session.local_id);
        }
    }
}
