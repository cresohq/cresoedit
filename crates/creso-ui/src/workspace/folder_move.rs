//! What a window does while the folder of its project is renamed (see [`crate::project_rename`]):
//! it lets go of the folder, moves its open tabs to the new path, and opens the project again.

use std::path::Path;

use creso_core::FolderMove;
use creso_kit::{App, Context, Window};

use super::CresoWorkspace;
use crate::app_state;

/// Whether something in this window works in `folder` or is about to open it.
pub(crate) fn is_busy(ws: &CresoWorkspace, folder: &Path, cx: &App) -> bool {
    let opens_it = ws
        .pending_project_path
        .as_deref()
        .is_some_and(|project| project.starts_with(folder));
    let saves_in_it = ws.saves.running.iter().any(|id| {
        ws.tabs
            .document(*id)
            .and_then(|doc| doc.path())
            .is_some_and(|path| path.starts_with(folder))
    });
    let shows_it = ws
        .explorer
        .root_path()
        .is_some_and(|root| root.starts_with(folder));
    opens_it
        || saves_in_it
        || (shows_it
            && (ws.has_running_saves()
                || ws.git.worktree.root.is_some()
                || ws.git.queue.is_busy()
                || ws.navigation.opening.is_some()
                || ws.modal.tasks.read(cx).is_working()))
}

/// Saves the project's session and stops everything that watches or records the folder.
pub(crate) fn suspend_project(ws: &mut CresoWorkspace, cx: &mut Context<'_, CresoWorkspace>) {
    ws.sync_editors_for_backup(cx);
    ws.save_active_project_session(cx);
    ws.with_chat(cx, |chat, cx| chat.detach_workspace_agents(cx));
    ws.explorer.watcher = None;
    drop(ws.explorer.watcher_task.take());
    ws.explorer.history_recording = None;
}

/// Points this window's tabs, terminals, and (when `moved` affects its project) Explorer to
/// the new path. Open tabs keep their unsaved edits.
pub(crate) fn follow_folder_move(
    ws: &mut CresoWorkspace,
    moved: &FolderMove,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    // The files did not change, so a later change by another program must still be noticed.
    let stamps: Vec<_> = ws
        .tabs
        .documents()
        .iter()
        .filter(|doc| doc.path().is_some_and(|path| moved.affects(path)))
        .map(|doc| (doc.id(), doc.disk_stamp()))
        .collect();
    ws.rebind_renamed_documents(moved.from(), moved.to(), window, cx);
    for (id, stamp) in stamps {
        if let Some(doc) = ws.tabs.document_mut(id) {
            doc.set_disk_stamp(stamp);
        }
    }
    if let Some(project) = &mut ws.unsaved.project {
        moved.apply(project);
    }
    if let Some(tree) = &mut ws.explorer.tree {
        moved.apply(&mut tree.root_path);
    }
    ws.explorer.expanded_dirs = std::mem::take(&mut ws.explorer.expanded_dirs)
        .into_iter()
        .map(|dir| moved.rebase(&dir).unwrap_or(dir))
        .collect();
    ws.terminal
        .update(cx, |terminal, _| terminal.follow_folder_move(moved));
    ws.with_chat(cx, |chat, cx| chat.follow_folder_move(moved, cx));
    ws.navigation.follow_folder_move(moved);
    cx.notify();
}

/// Opens the project again after [`suspend_project`]. The tabs stay as they are.
pub(crate) fn resume_project(
    ws: &mut CresoWorkspace,
    root: &Path,
    window: &Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    ws.open_project_async(root, window, cx);
    app_state::update_window_snapshot(
        ws.window_id,
        ws.snapshot_window_session(window, cx),
        true,
        cx,
    );
}

/// Saves the tabs whose save waited for the rename, to wherever they are now.
pub(crate) fn save_held_documents(
    ws: &mut CresoWorkspace,
    window: &Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    for id in std::mem::take(&mut ws.saves.held) {
        ws.save_document(id, false, window, cx);
    }
}
