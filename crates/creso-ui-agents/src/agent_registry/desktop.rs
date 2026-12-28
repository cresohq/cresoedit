//! Targeted desktop notifications for agent sessions and elapsed time.

use std::{collections::HashSet, path::Path, time::Duration};

use creso_kit::{App, BorrowAppContext};

use super::AgentRegistry;
use super::runtime::WorkspaceAgentRuntime;
use crate::host::AgentHost;
use creso_ui_shared::agent_profiles::SharedAgentProfiles;

/// What the windows do with the active chat's changed-files stats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangedFilesUpdate {
    /// Leave them.
    Keep,
    /// Read them again when the edited files changed.
    Refresh,
    /// A turn ended: read them again in any case.
    Bump,
}

impl ChangedFilesUpdate {
    /// The stronger of two updates, so a coalesced batch never loses a bump.
    #[must_use]
    const fn max(self, other: Self) -> Self {
        match (self, other) {
            (Self::Bump, _) | (_, Self::Bump) => Self::Bump,
            (Self::Refresh, _) | (_, Self::Refresh) => Self::Refresh,
            (Self::Keep, Self::Keep) => Self::Keep,
        }
    }
}

/// Coalesced desktop UI updates accumulated for one workspace across a batch of agent events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DesktopUpdateBatch {
    pub reconcile_chats: bool,
    pub changed_files: ChangedFilesUpdate,
    /// Chats moved into or out of the archive, or left it for good: an open chat search reruns.
    pub archive_changed: bool,
}

impl DesktopUpdateBatch {
    pub(super) const fn stream() -> Self {
        Self {
            reconcile_chats: false,
            changed_files: ChangedFilesUpdate::Keep,
            archive_changed: false,
        }
    }

    pub(super) const fn edited_files() -> Self {
        Self {
            changed_files: ChangedFilesUpdate::Refresh,
            ..Self::stream()
        }
    }

    pub(super) const fn session() -> Self {
        Self {
            reconcile_chats: true,
            changed_files: ChangedFilesUpdate::Refresh,
            archive_changed: false,
        }
    }

    pub(super) const fn turn_ended() -> Self {
        Self {
            changed_files: ChangedFilesUpdate::Bump,
            ..Self::stream()
        }
    }

    /// A chat was archived, restored, or deleted from the archive.
    pub(super) const fn archive() -> Self {
        Self {
            archive_changed: true,
            ..Self::session()
        }
    }

    #[must_use]
    pub(super) const fn merge(self, other: Self) -> Self {
        Self {
            reconcile_chats: self.reconcile_chats || other.reconcile_chats,
            changed_files: self.changed_files.max(other.changed_files),
            archive_changed: self.archive_changed || other.archive_changed,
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

    /// Like [`Self::notify_workspace_windows`], and also reruns an open chat search in those
    /// windows, for a change of which chats are archived.
    pub fn notify_archive_changed(cwd: &Path, cx: &mut App) {
        Self::notify_desktop_agents_batch(cwd, DesktopUpdateBatch::archive(), cx);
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
    use super::{ChangedFilesUpdate, DesktopUpdateBatch};

    #[test]
    fn coalesced_desktop_updates_preserve_all_flags() {
        let stream = DesktopUpdateBatch::stream();
        assert!(!stream.reconcile_chats);
        assert_eq!(stream.changed_files, ChangedFilesUpdate::Keep);
        assert!(!stream.archive_changed);

        let edited = stream.merge(DesktopUpdateBatch::edited_files());
        assert!(!edited.reconcile_chats);
        assert_eq!(edited.changed_files, ChangedFilesUpdate::Refresh);

        let combined = DesktopUpdateBatch::session().merge(DesktopUpdateBatch::turn_ended());
        assert!(combined.reconcile_chats);
        assert_eq!(combined.changed_files, ChangedFilesUpdate::Bump);
        assert!(!combined.archive_changed);
        let reversed = DesktopUpdateBatch::turn_ended().merge(DesktopUpdateBatch::session());
        assert_eq!(reversed, combined);

        let archive = DesktopUpdateBatch::archive();
        assert!(archive.reconcile_chats && archive.archive_changed);
        assert!(stream.merge(archive).archive_changed);
        assert!(archive.merge(stream).archive_changed);
    }
}
