//! Desktop workspace updates requested by the agent registry.
use creso_ui_agents::editor::AppChats as _;
use std::{collections::HashSet, path::Path};

use creso_chats::agent_registry::desktop::{ChangedFilesUpdate, DesktopUpdateBatch};
use creso_chats_client::copy::Applied;
use creso_kit::App;
use creso_ui_agents::editor::{desktop_panel, desktop_panels};

use super::AgentRegistry;
use crate::app_state::{AppState, notify_open_windows, open_windows_with_ids};
use creso_ui_chat::AgentPanelView;

/// The copy of the chats changed: draws what shows it.
pub(crate) fn chats_applied(applied: &Applied, cx: &mut App) {
    if applied.accounts {
        notify_open_windows(cx);
    }
}

pub(crate) fn notify_desktop_agents_batch(cwd: &Path, update: DesktopUpdateBatch, cx: &mut App) {
    let (Some(registry), Some(app)) = (
        cx.chat_state::<AgentRegistry>(),
        cx.try_global::<AppState>(),
    ) else {
        return;
    };
    let Some(attached) = registry.desktop_attached_windows(cwd) else {
        return;
    };
    let targets: Vec<_> = app
        .windows
        .iter()
        .filter_map(|window| {
            let id = window.window_id.as_u64();
            if !attached.contains(&id) {
                return None;
            }
            let panel = desktop_panel(id, cx)?;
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
            let Ok(panel) = panel.downcast::<AgentPanelView>() else {
                continue;
            };
            if !panel.read(cx).is_attached_to(&cwd) {
                continue;
            }

            if update.reconcile_chats {
                panel.update(cx, |panel, cx| panel.reconcile_visible_chats(cx));
            }
            if update.archive_changed {
                AgentPanelView::refresh_chat_search(&panel, cx);
                // The archived chat may have been scrolled: do not keep what it was drawn from.
                let _ = window.update(cx, |_, window, _| window.drop_scroll_layers());
                crate::memory::release_soon(cx);
            }
            if panel.read(cx).is_visible() {
                cx.notify(panel.entity_id());
            }
            let badge = panel.read(cx).status_badge(cx);
            let refresh_badge = workspace.read(cx).status.badge != badge;
            let refresh_stats = update.changed_files != ChangedFilesUpdate::Keep;
            if refresh_badge || refresh_stats {
                let _ = window.update(cx, |_, window, cx| {
                    workspace.update(cx, |workspace, cx| {
                        if refresh_badge {
                            workspace.status.badge = badge;
                            cx.notify();
                        }
                        match update.changed_files {
                            ChangedFilesUpdate::Keep => {}
                            ChangedFilesUpdate::Refresh => {
                                workspace.with_chat(cx, |chat, cx| {
                                    chat.refresh_active_chat_changed_files_stats(false, window, cx);
                                });
                            }
                            ChangedFilesUpdate::Bump => {
                                workspace.with_chat(cx, |chat, cx| {
                                    chat.bump_chat_changed_files_stats(window, cx);
                                });
                            }
                        }
                    });
                });
            }
        }
    });
}

pub(crate) fn tick_desktop_clocks(cx: &mut App) {
    // Only the panels' clocks: notifying a panel would rebuild its chat timeline every second.
    let clocks: Vec<_> = desktop_panels(cx)
        .filter_map(creso_kit::AnyWeakEntity::upgrade)
        .filter_map(|panel| {
            let panel = panel.downcast::<AgentPanelView>().ok()?;
            let panel = panel.read(cx);
            (panel.shows_live_elapsed(cx) || panel.shows_scheduled_prompts(cx))
                .then(|| panel.clock_id())
        })
        .collect();
    for clock in clocks {
        cx.notify(clock);
    }
}

pub(crate) fn reconcile_window_selections(
    cwd: &Path,
    attached: &HashSet<u64>,
    visible_chat_ids: Vec<String>,
    cx: &mut App,
) {
    let targets = open_windows_with_ids(cx, attached);
    let cwd = cwd.to_path_buf();
    // Same deferral as the desktop notification callback: avoid nested
    // `CresoWorkspace` updates if this runs during an existing lease.
    cx.defer(move |cx| {
        for target in targets {
            target.update(cx, |ws, window, cx| {
                ws.with_chat(cx, |chat, cx| {
                    chat.reconcile_active_chat_selection(&visible_chat_ids, window, cx);
                });
                // A search started while the store loaded saw none of its chats.
                ws.with_chat(cx, |chat, cx| {
                    chat.refresh_chat_search_if_attached(&cwd, cx);
                });
            });
        }
    });
}
