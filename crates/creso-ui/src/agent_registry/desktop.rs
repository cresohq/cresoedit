//! Targeted desktop notifications for agent sessions and elapsed time.

use std::{collections::HashSet, path::Path, time::Duration};

use gpui_kit::{App, BorrowAppContext};

use super::AgentRegistry;
use crate::app_state::{AppState, SharedAgentProfiles};

#[derive(Clone, Copy)]
enum DesktopUpdate {
    Session,
    Stream,
    EditedFiles,
    TurnEnded,
}

impl AgentRegistry {
    pub(crate) fn notify_workspace_windows(cwd: &Path, cx: &mut App) {
        Self::notify_desktop_agents(cwd, DesktopUpdate::Session, cx);
    }

    pub(super) fn notify_workspace_agent_surface(
        cwd: &Path,
        edited_files_changed: bool,
        cx: &mut App,
    ) {
        let update = if edited_files_changed {
            DesktopUpdate::EditedFiles
        } else {
            DesktopUpdate::Stream
        };
        Self::notify_desktop_agents(cwd, update, cx);
    }

    pub(super) fn notify_workspace_windows_after_turn(cwd: &Path, cx: &mut App) {
        Self::notify_desktop_agents(cwd, DesktopUpdate::TurnEnded, cx);
    }

    fn notify_desktop_agents(cwd: &Path, update: DesktopUpdate, cx: &mut App) {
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

                if matches!(update, DesktopUpdate::Session) {
                    panel.update(cx, |panel, cx| panel.reconcile_visible_chats(cx));
                }
                if panel.read(cx).is_visible() {
                    cx.notify(panel.entity_id());
                }
                let badge = panel.read(cx).status_badge(cx);
                let refresh_badge = workspace.read(cx).agent_badge != badge;
                let refresh_stats = !matches!(update, DesktopUpdate::Stream);
                if refresh_badge || refresh_stats {
                    let _ = window.update(cx, |_, window, cx| {
                        workspace.update(cx, |workspace, cx| {
                            if refresh_badge {
                                workspace.agent_badge = badge;
                                cx.notify();
                            }
                            match update {
                                DesktopUpdate::Session | DesktopUpdate::EditedFiles => workspace
                                    .refresh_active_chat_changed_files_stats(false, window, cx),
                                DesktopUpdate::TurnEnded => {
                                    workspace.bump_chat_changed_files_stats(window, cx);
                                }
                                DesktopUpdate::Stream => {}
                            }
                        });
                    });
                }
            }
        });
    }

    /// Starts a timer only while a desktop workspace has a live turn.
    pub(crate) fn ensure_working_timer_running(cx: &mut App) {
        let Some(registry) = cx.try_global::<Self>() else {
            return;
        };
        if registry.timer_task.is_some()
            || !registry
                .workspaces
                .values()
                .any(|runtime| runtime.is_window_open() && runtime.has_active_work())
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
        let Some(registry) = cx.try_global::<Self>() else {
            return false;
        };
        if !registry
            .workspaces
            .values()
            .any(|runtime| runtime.is_window_open() && runtime.has_active_work())
        {
            cx.update_global::<Self, _>(|registry, _| registry.timer_task = None);
            return false;
        }
        let panels: Vec<_> = registry
            .desktop_panels
            .values()
            .filter_map(gpui_kit::WeakEntity::upgrade)
            .filter(|panel| panel.read(cx).shows_live_elapsed(cx))
            .collect();
        for panel in panels {
            cx.notify(panel.entity_id());
        }
        true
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
