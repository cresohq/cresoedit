//! Targeted desktop notifications for agent sessions and elapsed time.

use std::{collections::HashSet, path::Path, time::Duration};

use gpui_kit::{App, BorrowAppContext};

use super::AgentRegistry;
use crate::app_state::{AppState, SharedAgentProfiles};

/// Coalesced desktop UI updates accumulated for one workspace across a batch of agent events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct DesktopUpdateBatch {
    reconcile_chats: bool,
    refresh_changed_files: bool,
    bump_changed_files: bool,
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
    pub(crate) fn notify_workspace_windows(cwd: &Path, cx: &mut App) {
        Self::notify_desktop_agents_batch(cwd, DesktopUpdateBatch::session(), cx);
    }

    pub(super) fn notify_desktop_agents_batch(
        cwd: &Path,
        update: DesktopUpdateBatch,
        cx: &mut App,
    ) {
        let (Some(registry), Some(app)) = (cx.try_global::<Self>(), cx.try_global::<AppState>())
        else {
            return;
        };
        let Some(runtime) = registry.workspaces.get(cwd) else {
            return;
        };
        let targets: Vec<_> = app
            .windows
            .iter()
            .filter_map(|window| {
                let id = window.window_id.as_u64();
                if !runtime.attached_windows.contains(&id) {
                    return None;
                }
                let panel = registry.desktop_panels.get(&id)?;
                Some((window.handle, window.workspace.clone(), panel.clone()))
            })
            .collect();
        if targets.is_empty() {
            return;
        }
        let cwd = cwd.to_path_buf();
        // Producers can publish changes from within a workspace or panel action.
        cx.defer(move |cx| {
            for (window, workspace, panel) in targets {
                let (Some(workspace), Some(panel)) = (workspace.upgrade(), panel.upgrade()) else {
                    continue;
                };
                if !panel.read(cx).is_attached_to(&cwd) {
                    continue;
                }

                if update.reconcile_chats {
                    panel.update(cx, |panel, cx| panel.reconcile_visible_chats(cx));
                }
                if panel.read(cx).is_visible() {
                    cx.notify(panel.entity_id());
                }
                let badge = panel.read(cx).status_badge(cx);
                let refresh_badge = workspace.read(cx).agent_badge != badge;
                let refresh_stats = update.refresh_changed_files || update.bump_changed_files;
                if refresh_badge || refresh_stats {
                    let _ = window.update(cx, |_, window, cx| {
                        workspace.update(cx, |workspace, cx| {
                            if refresh_badge {
                                workspace.agent_badge = badge;
                                cx.notify();
                            }
                            if update.bump_changed_files {
                                workspace.bump_chat_changed_files_stats(window, cx);
                            } else if update.refresh_changed_files {
                                workspace
                                    .refresh_active_chat_changed_files_stats(false, window, cx);
                            }
                        });
                    });
                }
            }
        });
    }

    /// Starts a timer while a desktop workspace has a live turn or planned messages.
    pub(crate) fn ensure_working_timer_running(cx: &mut App) {
        let Some(registry) = cx.try_global::<Self>() else {
            return;
        };
        if registry.timer_task.is_some()
            || !registry.workspaces.values().any(|runtime| {
                runtime.is_window_open()
                    && (runtime.has_active_work() || runtime.has_scheduled_prompts())
            })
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
        let needs_timer = registry.workspaces.values().any(|runtime| {
            runtime.is_window_open()
                && (runtime.has_active_work() || runtime.has_scheduled_prompts())
        });
        if !needs_timer {
            cx.update_global::<Self, _>(|registry, _| registry.timer_task = None);
            return false;
        }
        let panels: Vec<_> = registry
            .desktop_panels
            .values()
            .filter_map(gpui_kit::WeakEntity::upgrade)
            .filter(|panel| {
                let panel = panel.read(cx);
                panel.shows_live_elapsed(cx) || panel.shows_scheduled_prompts(cx)
            })
            .collect();
        for panel in panels {
            cx.notify(panel.entity_id());
        }
        true
    }

    fn drain_due_scheduled_prompts(cx: &mut App) {
        if !cx.has_global::<Self>() {
            return;
        }
        let jobs = cx.update_global::<Self, _>(|registry, _| {
            let mut jobs = Vec::new();
            let now = std::time::SystemTime::now();
            for (cwd, runtime) in &mut registry.workspaces {
                if !runtime.is_window_open() {
                    continue;
                }
                for session in &mut runtime.sessions {
                    let is_busy = session.run_state.is_busy();
                    for item in session.scheduled_prompts.take_due(now) {
                        jobs.push((
                            cwd.clone(),
                            session.local_id,
                            item.text,
                            item.attachments,
                            is_busy,
                        ));
                    }
                }
            }
            jobs
        });
        if jobs.is_empty() {
            return;
        }
        for (cwd, local_id, prompt, attachments, is_busy) in jobs {
            if is_busy {
                Self::with_session_mut(&cwd, local_id, true, cx, |session| {
                    session.prompt_queue.enqueue(prompt, attachments);
                });
            } else if !Self::dispatch_prompt_now(&cwd, local_id, &prompt, &attachments, cx) {
                Self::with_session_mut(&cwd, local_id, true, cx, |session| {
                    session.prompt_queue.enqueue(prompt, attachments);
                });
            } else {
                Self::notify_workspace_windows(&cwd, cx);
            }
        }
    }

    pub(super) fn reconcile_attached_window_selections(canonical_cwd: &Path, cx: &mut App) {
        if !cx.has_global::<AppState>() || !cx.has_global::<Self>() {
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
        let targets: Vec<_> = cx
            .global::<AppState>()
            .windows
            .iter()
            .filter(|w| attached.contains(&w.window_id.as_u64()))
            .map(|w| (w.handle, w.workspace.clone()))
            .collect();
        // Same deferral as [`Self::notify_workspace_windows`]: avoid nested
        // `CresoWorkspace` updates if this runs during an existing lease.
        cx.defer(move |cx| {
            for (handle, weak_ws) in targets {
                let visible = visible_chat_ids.clone();
                let _ = handle.update(cx, |_, window, cx| {
                    if let Some(ws) = weak_ws.upgrade() {
                        ws.update(cx, |this, cx| {
                            this.reconcile_active_chat_selection(&visible, window, cx);
                        });
                    }
                });
            }
        });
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
