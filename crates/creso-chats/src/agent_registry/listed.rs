//! Projects an overview lists with their chats, without any window showing them.

use std::path::Path;

use super::{AgentRegistry, StoreLoadState, normalize_workspace_path};
use crate::context::Cx;

impl AgentRegistry {
    /// An overview of `viewer` lists the chats of the project at `cwd`: they are loaded and stay
    /// loaded. That does not open the project, so paired devices see no more of it than before.
    pub fn list_project(cwd: &Path, viewer: u64, cx: &mut Cx<'_>) {
        if !cx.has_global::<Self>() {
            return;
        }
        let canonical = normalize_workspace_path(cwd);
        let needs_load = cx.update_global::<Self, _>(|registry, _| {
            let runtime = registry.ensure_workspace_mut(&canonical, false);
            runtime.listed_by.insert(viewer);
            runtime.load_state == StoreLoadState::Unloaded
        });
        if needs_load {
            Self::load_workspace_store_async(canonical, cx);
        }
        Self::ensure_timer_running(cx);
    }

    /// The overview of `viewer` does not list the chats of the project at `cwd` any more. They
    /// are put away unless something else needs them.
    pub fn unlist_project(cwd: &Path, viewer: u64, cx: &mut Cx<'_>) {
        if !cx.has_global::<Self>() {
            return;
        }
        let canonical = normalize_workspace_path(cwd);
        cx.update_global::<Self, _>(|registry, _| {
            if let Some(runtime) = registry.workspaces.get_mut(&canonical) {
                runtime.listed_by.remove(&viewer);
            }
        });
        Self::evict_if_unused(&canonical, cx);
    }
}
