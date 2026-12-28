//! Reloads open tabs whose file another program changed.
//!
//! The files are read on the background executor. Until the result arrives, the user can edit and
//! save the same tabs, so it is checked against each tab again before it is applied.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::SystemTime;

use creso_core::{CoreError, Document, DocumentId, DocumentTextSnapshot, ReloadSpec};
use creso_kit::{Context, Window};
use creso_projects::ChangedPaths;

use super::reload_filter::filter_open_documents_for_reload;
use crate::workspace::CresoWorkspace;
use crate::workspace::git_worktree::accept_open_doc_reload;

/// An open tab whose file may have changed.
pub(crate) struct OpenTab {
    id: DocumentId,
    path: PathBuf,
    /// Keeps the encoding the tab was read in unless the bytes clearly changed it, and a viewer
    /// tab stays one.
    spec: ReloadSpec,
    /// The tab's saved text when the reload started.
    saved: DocumentTextSnapshot,
}

impl OpenTab {
    /// `None` for a tab without a file.
    fn of(doc: &Document) -> Option<Self> {
        Some(Self {
            id: doc.id(),
            path: doc.path()?.to_path_buf(),
            spec: doc.reload_spec(),
            saved: doc.saved_snapshot(),
        })
    }
}

/// The file of an open tab as it is on disk now.
pub(crate) struct DiskVersion {
    tab: OpenTab,
    loaded: Result<Document, CoreError>,
}

type SaveStamps = HashMap<PathBuf, (u64, SystemTime)>;

/// Reads the open files `changed_paths` names again and updates their tabs.
pub(in crate::workspace) fn reload_open_documents(
    ws: &CresoWorkspace,
    changed_paths: &ChangedPaths,
    project_dirty: bool,
    external_dirty: bool,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) {
    if ws.git_repo_is_busy(cx) {
        return;
    }
    let tabs = changed_tabs(ws, changed_paths, project_dirty, external_dirty);
    read_and_show(ws, tabs, window, cx);
}

/// Reads the files of `tabs` in the background and shows them.
fn read_and_show(
    ws: &CresoWorkspace,
    tabs: Vec<OpenTab>,
    window: &Window,
    cx: &Context<'_, CresoWorkspace>,
) {
    if tabs.is_empty() {
        return;
    }
    let epoch = ws.git.worktree.reload_epoch;
    let recent_saves = ws.explorer.recent_save_stamps.clone();
    cx.spawn_in(window, async move |this, cx| {
        let versions = cx
            .background_executor()
            .spawn(async move { read_changed(tabs, &recent_saves) })
            .await;
        if versions.is_empty() {
            return;
        }
        let _ = this.update_in(cx, |ws, window, cx| {
            if accept_open_doc_reload(epoch, ws.git.worktree.reload_epoch, ws.git_repo_is_busy(cx))
            {
                show_disk_versions(ws, versions, window, cx);
            }
        });
    })
    .detach();
}

/// The open tabs that show one of the changed files.
pub(crate) fn changed_tabs(
    ws: &CresoWorkspace,
    changed_paths: &ChangedPaths,
    project_dirty: bool,
    external_dirty: bool,
) -> Vec<OpenTab> {
    let open_files: Vec<(DocumentId, PathBuf)> = ws
        .tabs
        .documents()
        .iter()
        .filter_map(|doc| doc.path().map(|path| (doc.id(), path.to_path_buf())))
        .collect();
    filter_open_documents_for_reload(
        open_files,
        ws.explorer.root_path(),
        changed_paths,
        project_dirty,
        external_dirty,
    )
    .into_iter()
    .filter_map(|(id, _)| OpenTab::of(ws.tabs.document(id)?))
    .collect()
}

/// Reads the files of `tabs`, except those that still are what this window saved last.
#[expect(clippy::disallowed_methods, reason = "runs on the background executor")]
pub(crate) fn read_changed(tabs: Vec<OpenTab>, recent_saves: &SaveStamps) -> Vec<DiskVersion> {
    tabs.into_iter()
        .filter_map(|tab| {
            if let Some(&saved_stamp) = recent_saves.get(&tab.path)
                && let Ok(meta) = std::fs::metadata(&tab.path)
                && let Ok(modified) = meta.modified()
                && (meta.len(), modified) == saved_stamp
            {
                return None;
            }
            let loaded = Document::reload(tab.id, tab.path.clone(), tab.spec);
            Some(DiskVersion { tab, loaded })
        })
        .collect()
}

/// Shows `versions` in their tabs.
///
/// A tab that was saved or reloaded meanwhile may already show something newer than the version
/// read for it, so its file is read again. While a save runs, that save checks the file itself.
pub(crate) fn show_disk_versions(
    ws: &mut CresoWorkspace,
    versions: Vec<DiskVersion>,
    window: &mut Window,
    cx: &mut Context<'_, CresoWorkspace>,
) {
    let mut read_again = Vec::new();
    for DiskVersion { tab, loaded } in versions {
        if ws.saves.running.contains(&tab.id) {
            continue;
        }
        if let Some(doc) = ws.tabs.document(tab.id)
            && doc.saved_snapshot() != tab.saved
        {
            read_again.extend(OpenTab::of(doc));
            continue;
        }
        ws.reload_worktree_document(tab.id, &tab.path, loaded, window, cx);
    }
    read_and_show(ws, read_again, window, cx);
    ws.update_window_title(window, cx);
    cx.notify();
}
