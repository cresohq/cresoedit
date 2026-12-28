//! Outside-change polling for a window without a project.
//!
//! Tabs are reloaded after another program changes their file by the project watcher loop
//! (`project.rs`), which only exists once a project is open. A window that only opened files
//! (`cresoedit file.txt`, File > Open, drag and drop) runs this light loop instead: every poll
//! interval it stats the open tabs off the UI thread and reloads the ones that changed, so a
//! dirty tab is marked as changed on disk and its next save is refused.
//!
//! Free when unused (AGENTS.md §3.3): the loop starts with the first tab that has a path and ends
//! on the first tick without one.

use std::collections::HashSet;
use std::path::PathBuf;

use creso_kit::{Context, Window};
use creso_projects::ChangedPaths;

use super::CresoWorkspace;
use super::project::WATCHER_POLL_INTERVAL;
use super::project::disk_reload::reload_open_documents;

/// Whether a window needs the projectless poll started: no project, no poll running yet, and at
/// least one tab with a file on disk (checked last: it walks the tabs).
fn should_start(
    has_project: bool,
    poll_running: bool,
    has_path_tab: impl FnOnce() -> bool,
) -> bool {
    !has_project && !poll_running && has_path_tab()
}

/// Starts the outside-change poll when the window has no project and a tab with a path.
/// Cheap to call after every tab open: a few field reads while the poll already runs.
pub(super) fn ensure_started(
    ws: &mut CresoWorkspace,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) {
    let poll_running =
        ws.explorer.watcher_task.is_some() || ws.explorer.projectless_probe_task.is_some();
    if !should_start(ws.explorer.tree.is_some(), poll_running, || {
        ws.tabs.documents().iter().any(|doc| doc.path().is_some())
    }) {
        return;
    }
    let task = cx.spawn_in(window, async move |this, cx| {
        // Survives ticks skipped while Git is busy so outside edits are never dropped.
        let mut pending: HashSet<PathBuf> = HashSet::new();
        loop {
            let Ok(job) = this.update(cx, |ws, _| {
                let job = ws.prepare_external_open_probe();
                if job.is_none() {
                    // No tab with a path is left: the next one starts the poll again.
                    if let Some(task) = ws.explorer.projectless_probe_task.take() {
                        task.detach();
                    }
                }
                job
            }) else {
                break;
            };
            let Some(job) = job else {
                break;
            };
            // `stat` off the UI thread: network mounts and sleeping drives can block.
            pending.extend(cx.background_executor().spawn(async { job.run() }).await);
            if !pending.is_empty() {
                let consumed = this.update_in(cx, |ws, window, cx| {
                    if ws.git_repo_is_busy(cx) {
                        return false;
                    }
                    let changed = ChangedPaths::from_paths(pending.iter().cloned());
                    reload_open_documents(ws, &changed, false, false, window, cx);
                    true
                });
                match consumed {
                    Err(_) => break,
                    Ok(true) => pending.clear(),
                    Ok(false) => {}
                }
            }
            // Probe first, wait after: the first probe records the files just opened right
            // away, so a change made a moment later is not taken as their starting state.
            cx.background_executor().timer(WATCHER_POLL_INTERVAL).await;
        }
    });
    ws.explorer.projectless_probe_task = Some(task);
}

/// Hooks for the headless scenarios `outside_change` and `autosave`.
#[cfg(test)]
pub(crate) mod hooks {
    use creso_core::DocumentId;
    use creso_kit::{Context, Window};
    use creso_projects::ChangedPaths;

    use crate::workspace::CresoWorkspace;
    use crate::workspace::project::disk_reload::{self, DiskVersion};

    /// Reads every open file the way a reload does, without showing the result yet.
    pub(crate) fn read_open_files(ws: &CresoWorkspace) -> Vec<DiskVersion> {
        let every_file = ChangedPaths::from_paths(ws.open_file_paths());
        let tabs = disk_reload::changed_tabs(ws, &every_file, false, false);
        disk_reload::read_changed(tabs, &ws.explorer.recent_save_stamps)
    }

    pub(crate) fn show_disk_versions(
        ws: &mut CresoWorkspace,
        versions: Vec<DiskVersion>,
        window: &mut Window,
        cx: &mut Context<'_, CresoWorkspace>,
    ) {
        disk_reload::show_disk_versions(ws, versions, window, cx);
    }

    pub(crate) fn close_prompt(ws: &CresoWorkspace) -> Option<DocumentId> {
        ws.modal.pending_close
    }

    pub(crate) const fn polls_outside_changes(ws: &CresoWorkspace) -> bool {
        ws.explorer.projectless_probe_task.is_some()
    }

    pub(crate) fn marked_changed_on_disk(ws: &CresoWorkspace, id: DocumentId) -> bool {
        ws.git.worktree.stale_docs.contains(id)
    }

    pub(crate) fn status_message(ws: &CresoWorkspace) -> Option<String> {
        ws.status
            .notice
            .as_ref()
            .map(|notice| notice.message.clone())
    }

    pub(crate) fn save_tab(
        ws: &mut CresoWorkspace,
        id: DocumentId,
        window: &Window,
        cx: &mut Context<'_, CresoWorkspace>,
    ) {
        ws.save_document(id, false, window, cx);
    }

    pub(crate) fn close_tab_discarding(
        ws: &mut CresoWorkspace,
        id: DocumentId,
        window: &mut Window,
        cx: &mut Context<'_, CresoWorkspace>,
    ) {
        ws.force_close_tab(id, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::should_start;

    #[test]
    fn starts_only_without_project_and_with_a_file_tab() {
        assert!(should_start(false, false, || true));
        // A window without file tabs runs no poll.
        assert!(!should_start(false, false, || false));
        // An open project has its own watcher loop; a running poll is not started twice. Neither
        // walks the tabs.
        let mut walked = false;
        assert!(!should_start(true, false, || {
            walked = true;
            true
        }));
        assert!(!should_start(false, true, || {
            walked = true;
            true
        }));
        assert!(!walked);
    }
}
