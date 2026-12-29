//! Multi-window session tracking: per-window snapshots, closing windows, saving
//! `session.toml`, and the final save on quit.

use std::path::PathBuf;

use creso_core::{AppSession, WindowSession};
use creso_kit::{AnyWindowHandle, App, BorrowAppContext, Task, WeakEntity, WindowId};
use creso_ui_agents::editor::AppChats as _;
use tracing::{info, warn};

use super::placement::capture_window_geometry;
use super::{AppState, TrackedWindow};
use crate::workspace::CresoWorkspace;

/// Updates the tracked session snapshot for `window_id` and persists `session.toml` off the UI thread.
///
/// Compares before writing: every `update_global` counts as a change and rebuilds the views that
/// read `AppState` (AGENTS.md §3.2), and instant autosave syncs the snapshot on every keystroke.
/// Without `views`, file positions are neither compared nor replaced (see [`WindowSession`]).
pub(crate) fn update_window_snapshot(id: WindowId, next: WindowSession, views: bool, cx: &mut App) {
    let changed = cx.try_global::<AppState>().is_some_and(|state| {
        let tracked = state.windows.iter().find(|t| t.window_id == id);
        !state.quitting && tracked.is_some_and(|t| t.last_snapshot.differs_from(&next, views))
    });
    if changed {
        cx.update_global::<AppState, _>(|state, _| {
            if let Some(tracked) = state.windows.iter_mut().find(|t| t.window_id == id) {
                tracked.last_snapshot.replace_with(next, views);
            }
        });
        persist_current_session_async(cx);
    }
}

/// Records the final geometry and workspace snapshot right before a window closes.
pub(crate) fn record_window_closing(window_id: WindowId, snapshot: WindowSession, cx: &mut App) {
    if !cx.has_global::<AppState>() {
        return;
    }
    cx.update_global::<AppState, _>(|state, _| {
        if let Some(tracked) = state
            .windows
            .iter_mut()
            .find(|tracked| tracked.window_id == window_id)
        {
            tracked.last_snapshot = snapshot;
        }
    });
}

pub(super) fn handle_window_closed(window_id: WindowId, cx: &mut App) {
    crate::workspace_profiles::forget_window(window_id, cx);
    if !cx.has_global::<AppState>() {
        return;
    }
    let session_to_save = cx.update_global::<AppState, _>(|state, cx| {
        if state.quitting {
            return None;
        }
        let pos = state
            .windows
            .iter()
            .position(|tracked| tracked.window_id == window_id)?;
        let removed = state.windows.remove(pos);

        if state.windows.is_empty() {
            // Keep the last closed window so relaunching or clicking the Dock icon restores it.
            state.last_closed_snapshot = Some(removed.last_snapshot.clone());
            Some(AppSession {
                windows: vec![removed.last_snapshot],
                ..AppSession::default()
            })
        } else {
            Some(build_ordered_session(&state.windows, cx))
        }
    });

    if let Some(session) = session_to_save {
        send_session_write(session, cx);
    }
}

pub(super) fn handle_app_quit(cx: &mut App) -> Task<()> {
    let background = cx.background_executor().clone();
    if !cx.has_global::<AppState>() {
        return background.spawn(async {});
    }

    let tracked_handles: Vec<(WindowId, AnyWindowHandle, WeakEntity<CresoWorkspace>)> = cx
        .update_global::<AppState, _>(|state, _| {
            state.quitting = true;
            state
                .windows
                .iter()
                .map(|tracked| (tracked.window_id, tracked.handle, tracked.workspace.clone()))
                .collect()
        });
    let remote_stopped = crate::remote_bridge::RemoteService::shutdown(cx);
    let mcp_stopped = crate::creso_mcp::shutdown(cx);
    let targets = crate::agent_registry::AgentRegistry::target_shutdown(&cx.chats_ref());
    crate::agent_registry::AgentRegistry::shutdown_all(&mut cx.chats());

    let mut refreshed_windows: Vec<(WindowId, WindowSession)> =
        Vec::with_capacity(tracked_handles.len());
    let mut refreshed_projects: Vec<(PathBuf, creso_projects::ProjectSession)> = Vec::new();

    for (window_id, handle, weak_ws) in tracked_handles {
        let updated = handle.update(cx, |_, window, cx| {
            let geometry = capture_window_geometry(window, cx);
            let ws_state = weak_ws.upgrade().map(|entity| {
                entity.update(cx, |ws, cx| {
                    ws.back_up_unsaved(true, cx);
                    // Detach window-local resources; global AgentRegistry is already shut down above.
                    ws.shutdown_runtime_resources(cx);
                });
                let ws = entity.read(cx);
                let mut session = ws.snapshot_window_session(window, cx);
                session.geometry = Some(geometry.clone());
                let project_session = ws.active_project_session_parts(cx);
                (session, project_session)
            });
            (geometry, ws_state)
        });

        if let Ok((_geometry, Some((session, project_session)))) = updated {
            refreshed_windows.push((window_id, session));
            if let Some(parts) = project_session {
                refreshed_projects.push(parts);
            }
        }
    }

    let (window_count, final_saves) = cx.update_global::<AppState, _>(|state, cx| {
        for (window_id, snapshot) in refreshed_windows {
            if let Some(tracked) = state
                .windows
                .iter_mut()
                .find(|tracked| tracked.window_id == window_id)
            {
                tracked.last_snapshot = snapshot;
            }
        }
        for (root, session) in refreshed_projects {
            state.project_store.update_session(&root, session);
        }

        let session = if state.windows.is_empty() {
            state
                .last_closed_snapshot
                .clone()
                .map_or_default(|last| AppSession {
                    windows: vec![last],
                    ..AppSession::default()
                })
        } else {
            build_ordered_session(&state.windows, cx)
        };

        // The final saves queue behind the ordinary writes of the same files, so an older
        // write still running cannot finish last and overwrite them.
        let window_count = session.windows.len();
        let final_session = (window_count > 0).then_some(session);
        let final_saves = vec![
            state.session_writer.flush(final_session),
            state
                .project_writer
                .flush(Some(state.project_store.clone())),
            state.config_writer.flush(Some(state.config.clone())),
        ];
        (window_count, final_saves)
    });
    let profiles_saved = cx
        .try_global::<super::SharedAgentProfiles>()
        .map(super::SharedAgentProfiles::flushed);

    info!(window_count, "Saving CresoEdit session before quit");
    // Also covers a window that closed right before (the last window on Linux).
    let backups_flushed = crate::unsaved_backups::UnsavedBackups::flushed(cx);

    background.spawn(async move {
        // Ends the SSH masters of remote projects; nothing to do without one.
        creso_ssh::registry::close_all();
        for saved in final_saves {
            let _ = saved.recv().await;
        }
        if let Some(saved) = profiles_saved {
            let _ = saved.recv().await;
        }
        // Last: the quit gets little time, and the backups were mostly written before.
        let _ = backups_flushed.recv().await;
        for target in targets {
            let _ = target.recv().await;
        }
        if let Some(remote_stopped) = remote_stopped {
            let _ = remote_stopped.recv().await;
        }
        mcp_stopped.await;
    })
}

fn build_ordered_session(windows: &[TrackedWindow], cx: &App) -> AppSession {
    let tracked_ids: Vec<WindowId> = windows.iter().map(|tracked| tracked.window_id).collect();
    let stack: Vec<WindowId> = cx
        .window_stack()
        .unwrap_or_default()
        .into_iter()
        .map(|handle| handle.window_id())
        .collect();
    let ordered = restore_order(&tracked_ids, &stack)
        .into_iter()
        .filter_map(|idx| windows.get(idx))
        .map(|tracked| tracked.last_snapshot.clone())
        .collect();

    AppSession {
        windows: ordered,
        ..AppSession::default()
    }
}

/// Indices into `tracked` in the order the windows should be restored: back to front, so the
/// window that was active ends up on top.
///
/// `stack_front_to_back` is the window stack as the OS reports it. Tracked windows missing from
/// it (minimized or on another space) come first, behind all stacked windows.
fn restore_order<T: PartialEq>(tracked: &[T], stack_front_to_back: &[T]) -> Vec<usize> {
    let mut used = vec![false; tracked.len()];
    let mut stacked = Vec::with_capacity(tracked.len());
    for id in stack_front_to_back.iter().rev() {
        let found = tracked
            .iter()
            .enumerate()
            .find(|(idx, candidate)| !used.get(*idx).copied().unwrap_or(true) && *candidate == id);
        if let Some((idx, _)) = found {
            if let Some(flag) = used.get_mut(idx) {
                *flag = true;
            }
            stacked.push(idx);
        }
    }

    let mut ordered: Vec<usize> = (0..tracked.len())
        .rev()
        .filter(|idx| !used.get(*idx).copied().unwrap_or(true))
        .collect();
    ordered.extend(stacked);
    ordered
}

fn send_session_write(session: AppSession, cx: &App) {
    if !cx.has_global::<AppState>() {
        return;
    }
    if let Err(err) = cx.global::<AppState>().session_writer.send(session) {
        warn!(?err, "Session writer stopped");
    }
}

/// Schedules an asynchronous write of the current multi-window session to `session.toml`.
pub(super) fn persist_current_session_async(cx: &App) {
    if !cx.has_global::<AppState>() {
        return;
    }
    let state = cx.global::<AppState>();
    if state.quitting || state.windows.is_empty() {
        return;
    }
    let session = build_ordered_session(&state.windows, cx);
    send_session_write(session, cx);
}

#[cfg(test)]
mod tests {
    use super::restore_order;

    #[test]
    fn restores_back_to_front_so_the_active_window_ends_on_top() {
        // Tracked in open order 1, 2, 3; window 2 is frontmost, then 3, then 1.
        assert_eq!(restore_order(&[1, 2, 3], &[2, 3, 1]), vec![0, 2, 1]);
    }

    #[test]
    fn windows_missing_from_the_stack_come_first() {
        // Windows 1 and 3 are minimized; they keep reverse tracking order behind window 2.
        assert_eq!(restore_order(&[1, 2, 3], &[2]), vec![2, 0, 1]);
        assert_eq!(restore_order(&[1, 2, 3], &[]), vec![2, 1, 0]);
    }

    #[test]
    fn ignores_untracked_and_duplicate_stack_entries() {
        assert_eq!(restore_order(&[1, 2], &[9, 2, 2, 1]), vec![0, 1]);
        assert_eq!(restore_order::<u32>(&[], &[1, 2]), Vec::<usize>::new());
    }
}
