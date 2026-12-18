//! Targeted desktop notifications for agent sessions and elapsed time.

use std::{collections::HashSet, path::Path, time::Duration};

use gpui_kit::{App, BorrowAppContext};

use super::AgentRegistry;
use super::runtime::WorkspaceAgentRuntime;
use crate::host::AgentHost;
use creso_ui_shared::agent_profiles::SharedAgentProfiles;

/// Coalesced desktop UI updates accumulated for one workspace across a batch of agent events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DesktopUpdateBatch {
    pub reconcile_chats: bool,
    pub refresh_changed_files: bool,
    pub bump_changed_files: bool,
}

impl DesktopUpdateBatch {
    pub(super) const fn stream() -> Self {
        Self {
            reconcile_chats: false,
            refresh_changed_files: false,
            bump_changed_files: false,
        }
    }

    pub(super) const fn edited_files() -> Self {
        Self {
            reconcile_chats: false,
            refresh_changed_files: true,
            bump_changed_files: false,
        }
    }

    pub(super) const fn session() -> Self {
        Self {
            reconcile_chats: true,
            refresh_changed_files: true,
            bump_changed_files: false,
        }
    }

    pub(super) const fn turn_ended() -> Self {
        Self {
            reconcile_chats: false,
            refresh_changed_files: false,
            bump_changed_files: true,
        }
    }

    #[must_use]
    pub(super) const fn merge(self, other: Self) -> Self {
        Self {
            reconcile_chats: self.reconcile_chats || other.reconcile_chats,
            refresh_changed_files: self.refresh_changed_files || other.refresh_changed_files,
            bump_changed_files: self.bump_changed_files || other.bump_changed_files,
        }
    }
}

impl AgentRegistry {
    /// Window IDs attached to this canonical workspace.
    pub fn desktop_attached_windows(&self, cwd: &Path) -> Option<&HashSet<u64>> {
        self.workspaces
            .get(cwd)
            .map(|runtime| &runtime.attached_windows)
    }

    pub fn notify_workspace_windows(cwd: &Path, cx: &mut App) {
        Self::notify_desktop_agents_batch(cwd, DesktopUpdateBatch::session(), cx);
    }

    pub(super) fn notify_desktop_agents_batch(
        cwd: &Path,
        update: DesktopUpdateBatch,
        cx: &mut App,
    ) {
        let Some(host) = AgentHost::get(cx) else {
            return;
        };
        (host.notify_desktop_agents_batch)(cwd, update, cx);
    }

    /// Starts a timer while a desktop workspace has a live turn or any workspace has planned
    /// messages.
    pub fn ensure_working_timer_running(cx: &mut App) {
        let Some(registry) = cx.try_global::<Self>() else {
            return;
        };
        if registry.timer_task.is_some()
            || !registry
                .workspaces
                .values()
                .any(WorkspaceAgentRuntime::needs_registry_timer)
        {
            return;
        }
        let task = cx.spawn(async move |cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let keep_going = cx.update(Self::tick_desktop_elapsed);
                if !keep_going {
                    break;
                }
            }
        });
        cx.update_global::<Self, _>(|registry, _| registry.timer_task = Some(task));
    }

    fn tick_desktop_elapsed(cx: &mut App) -> bool {
        Self::drain_due_scheduled_prompts(cx);
        let Some(registry) = cx.try_global::<Self>() else {
            return false;
        };
        let needs_timer = registry
            .workspaces
            .values()
            .any(WorkspaceAgentRuntime::needs_registry_timer);
        if !needs_timer {
            cx.update_global::<Self, _>(|registry, _| registry.timer_task = None);
            return false;
        }
        if let Some(host) = AgentHost::get(cx) {
            (host.tick_desktop_clocks)(cx);
        }
        true
    }

    pub(super) fn reconcile_attached_window_selections(canonical_cwd: &Path, cx: &mut App) {
        let Some(host) = AgentHost::get(cx) else {
            return;
        };
        if !cx.has_global::<Self>() {
            return;
        }
        let profiles = cx
            .try_global::<SharedAgentProfiles>()
            .map_or_default(|g| g.config.clone());
        let (attached, visible_chat_ids): (HashSet<u64>, Vec<String>) = {
            let Some(rt) = cx.global::<Self>().workspaces.get(canonical_cwd) else {
                return;
            };
            let ids = rt
                .visible_sessions(&profiles)
                .map(|s| s.chat_id.clone())
                .collect();
            (rt.attached_windows.clone(), ids)
        };
        if attached.is_empty() {
            return;
        }
        (host.reconcile_window_selections)(canonical_cwd, &attached, visible_chat_ids, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::DesktopUpdateBatch;

    #[test]
    fn coalesced_desktop_updates_preserve_all_flags() {
        let stream = DesktopUpdateBatch::stream();
        assert!(!stream.reconcile_chats);
        assert!(!stream.refresh_changed_files);
        assert!(!stream.bump_changed_files);

        let edited = stream.merge(DesktopUpdateBatch::edited_files());
        assert!(!edited.reconcile_chats);
        assert!(edited.refresh_changed_files);
        assert!(!edited.bump_changed_files);

        let combined = DesktopUpdateBatch::session().merge(DesktopUpdateBatch::turn_ended());
        assert!(combined.reconcile_chats);
        assert!(combined.refresh_changed_files);
        assert!(combined.bump_changed_files);
    }
}
