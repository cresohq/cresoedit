//! Connects the session registry to the window and app services that own its UI.

use std::path::Path;

use creso_agents::LocalSessionId;
use creso_ui_agents::host::{AgentHost, QueueEdit};
use gpui_kit::App;

use super::{AgentRegistry, EphemeralResult, desktop};
use crate::agent_panel::SessionViewUi;
use crate::app_state::AppState;

pub(crate) fn install(cx: &mut App) {
    cx.set_global(AgentHost {
        config: |cx| cx.try_global::<AppState>().map(|app| &app.config),
        launch_environment: crate::environments::agent_launch_env,
        attach_mcp: crate::extension_mcp::attach,
        revoke_chat: crate::creso_mcp::revoke_chat,
        restore_cwd: |project, cwd, title, cx| {
            creso_ui_pilot::pilot::chat_cwd_restore(
                project,
                cwd,
                title,
                creso_ui_git::pull_requests::prepare_fix_worktree,
                cx,
            )
        },
        pilot_control: crate::pilot::remote::handle_control,
        routine_action: creso_ui_pilot::routines::remote_edit::handle,
        sync_remote_workspaces: crate::remote_bridge::sync_all_workspaces_if_needed,
        record_turn_activity: crate::local_history::record_turn_activity,
        chat_file_changes: crate::local_history::chat_file_changes,
        notify_desktop_agents_batch: desktop::notify_desktop_agents_batch,
        tick_desktop_clocks: desktop::tick_desktop_clocks,
        reconcile_window_selections: desktop::reconcile_window_selections,
        cli_notice: broadcast_status_notice,
        notify_all_windows,
        ephemeral_result: notify_window_commit_result,
        update_queue_edit,
        refresh_git: refresh_git_in_open_window,
        select_chat: select_chat_in_attached_windows,
        pin_timeline: pin_windows_timeline_to_bottom,
    });
}

fn update_queue_edit(
    cwd: &Path,
    chat_id: &str,
    prompt_id: u64,
    action: QueueEdit,
    cx: &mut App,
) -> bool {
    update_chat_ui_in_windows(cwd, chat_id, cx, |ui| match action {
        QueueEdit::Check { resume_queue } => {
            if let Some(edit) = ui.queue_edit.as_mut().filter(|edit| edit.id == prompt_id) {
                edit.resume_queue |= resume_queue;
                return true;
            }
            false
        }
        QueueEdit::Discard => ui.discard_queue_edit(prompt_id),
    })
}

fn notify_window_commit_result(
    owner_window_id: u64,
    local_id: LocalSessionId,
    result: EphemeralResult,
    cx: &mut App,
) {
    if !cx.has_global::<AppState>() {
        return;
    }
    let target = cx
        .global::<AppState>()
        .windows
        .iter()
        .find(|w| w.window_id.as_u64() == owner_window_id)
        .map(|w| (w.handle, w.workspace.clone()));
    let Some((handle, weak_ws)) = target else {
        return;
    };
    let _ = handle.update(cx, |_, _, cx| {
        if let Some(ws) = weak_ws.upgrade() {
            ws.update(cx, |this, cx| {
                this.handle_ephemeral_result(local_id, result, cx);
            });
        }
    });
}

fn update_chat_ui_in_windows(
    canonical_cwd: &Path,
    chat_id: &str,
    cx: &mut App,
    mut f: impl FnMut(&mut SessionViewUi) -> bool,
) -> bool {
    if !cx.has_global::<AppState>() || !cx.has_global::<AgentRegistry>() {
        return false;
    }
    let attached = cx
        .global::<AgentRegistry>()
        .workspaces
        .get(canonical_cwd)
        .map_or_default(|rt| rt.attached_windows.clone());
    if attached.is_empty() {
        return false;
    }
    let targets: Vec<_> = cx
        .global::<AppState>()
        .windows
        .iter()
        .filter(|w| attached.contains(&w.window_id.as_u64()))
        .map(|w| (w.handle, w.workspace.clone()))
        .collect();
    let mut any = false;
    for (handle, weak_ws) in targets {
        let hit = handle
            .update(cx, |_, _, cx| {
                weak_ws.upgrade().is_some_and(|ws| {
                    ws.update(cx, |this, cx| {
                        this.update_agent_state(cx, |agents| {
                            agents.ui_by_chat.get_mut(chat_id).is_some_and(&mut f)
                        })
                    })
                })
            })
            .unwrap_or(false);
        any |= hit;
    }
    any
}

fn broadcast_status_notice(success: bool, message: &str, cx: &mut App) {
    if !cx.has_global::<AppState>() {
        return;
    }
    let windows: Vec<_> = cx
        .global::<AppState>()
        .windows
        .iter()
        .map(|tracked| (tracked.handle, tracked.workspace.clone()))
        .collect();
    for (handle, weak_ws) in windows {
        let msg = message.to_owned();
        let _ = handle.update(cx, |_, _, cx| {
            if let Some(ws) = weak_ws.upgrade() {
                ws.update(cx, |this, cx| {
                    if success {
                        this.set_info(msg);
                    } else {
                        this.set_error(msg);
                    }
                    cx.notify();
                });
            }
        });
    }
}

fn notify_all_windows(cx: &mut App) {
    if !cx.has_global::<AppState>() {
        return;
    }
    let windows: Vec<_> = cx
        .global::<AppState>()
        .windows
        .iter()
        .map(|tracked| (tracked.handle, tracked.workspace.clone()))
        .collect();
    for (handle, weak_ws) in windows {
        let _ = handle.update(cx, |_, _, cx| {
            if let Some(ws) = weak_ws.upgrade() {
                ws.update(cx, |_, cx| cx.notify());
            }
        });
    }
}

fn refresh_git_in_open_window(canonical_cwd: &Path, cx: &mut App) -> bool {
    if !cx.has_global::<AppState>() || !cx.has_global::<AgentRegistry>() {
        return false;
    }
    let attached = cx
        .global::<AgentRegistry>()
        .workspaces
        .get(canonical_cwd)
        .map_or_default(|rt| rt.attached_windows.clone());
    if attached.is_empty() {
        return false;
    }
    let target = cx
        .global::<AppState>()
        .windows
        .iter()
        .find(|w| attached.contains(&w.window_id.as_u64()))
        .map(|w| (w.handle, w.workspace.clone()));
    let Some((handle, weak_ws)) = target else {
        return false;
    };
    let _ = handle.update(cx, |_, window, cx| {
        if let Some(ws) = weak_ws.upgrade() {
            ws.update(cx, |this, cx| {
                this.refresh_git_async(window, cx);
            });
        }
    });
    true
}

fn select_chat_in_attached_windows(canonical_cwd: &Path, chat_id: &str, cx: &mut App) {
    if !cx.has_global::<AppState>() || !cx.has_global::<AgentRegistry>() {
        return;
    }
    let attached = cx
        .global::<AgentRegistry>()
        .workspaces
        .get(canonical_cwd)
        .map_or_default(|rt| rt.attached_windows.clone());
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
    for (handle, weak_ws) in targets {
        let chat_id = chat_id.to_owned();
        let _ = handle.update(cx, |_, _, cx| {
            if let Some(ws) = weak_ws.upgrade() {
                ws.update(cx, |this, cx| {
                    this.update_agent_state(cx, |agents| agents.active_chat_id = Some(chat_id));
                    this.update_agent_state(cx, |agents| agents.show_archive_drawer = false);
                    this.agent_panel.update(
                        cx,
                        crate::agent_panel::AgentPanelView::close_archive_preview,
                    );
                    cx.notify();
                });
            }
        });
    }
}

fn pin_windows_timeline_to_bottom(canonical_cwd: &Path, chat_id: &str, cx: &mut App) {
    if !cx.has_global::<AppState>() || !cx.has_global::<AgentRegistry>() {
        return;
    }
    let attached = cx
        .global::<AgentRegistry>()
        .workspaces
        .get(canonical_cwd)
        .map_or_default(|rt| rt.attached_windows.clone());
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
    for (handle, weak_ws) in targets {
        let chat_id = chat_id.to_owned();
        let _ = handle.update(cx, |_, _, cx| {
            if let Some(ws) = weak_ws.upgrade() {
                ws.update(cx, |this, cx| {
                    if let Some(ui) = this.agent_state(cx).ui_by_chat.get(&chat_id) {
                        ui.pin_timeline_to_bottom();
                    }
                });
            }
        });
    }
}
