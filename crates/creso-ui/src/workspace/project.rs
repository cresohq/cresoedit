//! Project lifecycle: open/switch, refresh, watcher wiring, and session persistence.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use creso_core::{Document, DocumentId};
use creso_projects::{
    DEFAULT_MAX_INDEX_ENTRIES, ExplorerTree, ProjectError, ProjectWatcher, read_explorer_directory,
    scan_project_files,
};
use gpui_kit::{App, Context, UniformListScrollHandle, Window};
use tracing::{error, warn};

use super::{CresoWorkspace, explorer::ExplorerState};
use crate::app_state;
use crate::git_panel::SidebarTab;

const WATCHER_POLL_INTERVAL: Duration = Duration::from_millis(800);

fn choose_restored_files(entry_files: Vec<PathBuf>, override_files: Vec<PathBuf>) -> Vec<PathBuf> {
    if override_files.is_empty() {
        entry_files
    } else {
        override_files
    }
}

fn existing_file_paths(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    paths.into_iter().filter(|p| p.is_file()).collect()
}

/// Whether opening a project should reveal the file explorer.
///
/// Only when the window had no active project — switching projects keeps the
/// user's current sidebar visibility.
const fn should_reveal_explorer_on_project_open(had_active_project: bool) -> bool {
    !had_active_project
}

impl CresoWorkspace {
    pub(crate) fn active_project_name(&self, cx: &App) -> Option<String> {
        let root = self.project_tree.as_ref()?.root_path.as_path();
        if let Some(saved) = app_state::project_store(cx).get(root) {
            return Some(saved.name.clone());
        }
        root.file_name()
            .and_then(|n| n.to_str())
            .map(ToOwned::to_owned)
    }

    pub(super) fn open_file_paths(&self) -> Vec<PathBuf> {
        let mut paths = Vec::new();
        for pane_id in self.layout.all_pane_ids() {
            if let Some(pane) = self.layout.pane(pane_id) {
                for doc_id in &pane.tabs {
                    if let Some(path) = self
                        .tabs
                        .document(*doc_id)
                        .and_then(Document::path)
                        .map(Path::to_path_buf)
                        && !paths.contains(&path)
                    {
                        paths.push(path);
                    }
                }
            }
        }
        paths
    }

    pub(crate) fn active_project_session_parts(
        &self,
        cx: &App,
    ) -> Option<(
        PathBuf,
        Vec<PathBuf>,
        Vec<PathBuf>,
        creso_projects::ProjectSearchSession,
    )> {
        let root = self.project_tree.as_ref()?.root_path.clone();
        let open_files = self.open_file_paths();
        let expanded: Vec<PathBuf> = self.expanded_dirs.iter().cloned().collect();
        let search = self.current_project_search_session(cx);
        Some((root, open_files, expanded, search))
    }

    pub(super) fn save_active_project_session(&self, cx: &mut Context<'_, Self>) {
        if let Some((root, open_files, expanded, search)) = self.active_project_session_parts(cx) {
            app_state::update_project_session(&root, open_files, expanded, search, cx);
        }
    }

    /// Opens or switches to a project folder, indexing it off the UI thread and discovering Git.
    pub(crate) fn open_project_async(
        &mut self,
        dir: &Path,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let reveal_explorer = should_reveal_explorer_on_project_open(self.project_tree.is_some());
        self.open_project_with_restore_async(dir, Vec::new(), None, window, cx);
        if reveal_explorer {
            self.config.sidebar_visible = true;
            self.sidebar_tab = SidebarTab::Files;
        }
    }

    pub(super) fn open_project_with_restore_async(
        &mut self,
        dir: &Path,
        override_files: Vec<PathBuf>,
        override_active: Option<PathBuf>,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.save_active_project_session(cx);

        let entry = match app_state::add_or_open_project(dir, cx) {
            Ok(entry) => entry,
            Err(err) => {
                self.set_error(format!("Could not open project: {err}"));
                cx.notify();
                return;
            }
        };

        let root_path = entry.root_path.clone();
        self.pending_project_path = Some(root_path.clone());
        let restored_expanded: HashSet<PathBuf> = entry.expanded_dirs.into_iter().collect();
        let restored_files = choose_restored_files(entry.open_files, override_files);
        let restored_search = entry.search;
        let project_name = entry.name;

        self.set_info(format!("Opening “{project_name}”…"));
        cx.notify();

        let scan_root = root_path.clone();
        let respect_gitignore = self.search_prefs.explorer_respect_gitignore;
        self.project_open_task = Some(cx.spawn_in(window, async move |this, cx| {
            let (listing, existing_tabs, watcher) = cx
                .background_executor()
                .spawn(async move {
                    let watcher = ProjectWatcher::start(&scan_root);
                    let listing = read_explorer_directory(&scan_root, respect_gitignore);
                    let tabs = existing_file_paths(restored_files);
                    (listing, tabs, watcher)
                })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                ws.project_open_task.take();
                match listing {
                    Ok(entries) => {
                        ws.pending_project_path = None;
                        ws.project_tree = Some(ExplorerTree::new(root_path.clone(), entries));
                        ws.explorer = ExplorerState::default();
                        ws.sidebar_scroll = UniformListScrollHandle::new();
                        ws.expanded_dirs = restored_expanded;
                        ws.quick_open_files.clear();
                        ws.quick_open_index_task.take();
                        ws.selected_tree_paths.clear();
                        ws.selection_anchor = None;
                        ws.focused_tree_path = None;
                        ws.sidebar_undo_stack.clear();
                        ws.sidebar_redo_stack.clear();
                        ws.explorer_prompt = None;
                        ws.pending_delete.clear();
                        ws.active_diff = None;
                        ws.pending_discard = None;
                        ws.set_info(format!("Opened “{project_name}”"));
                        ws.update_explorer(cx);
                        if respect_gitignore != ws.search_prefs.explorer_respect_gitignore {
                            ws.refresh_explorer(None, cx);
                        }
                        ws.queue_quick_open_index(cx);
                        ws.restore_project_search_session(restored_search, window, cx);
                        ws.run_project_search_async(window, cx);
                        ws.install_project_watcher(watcher, &root_path, window, cx);
                        ws.discover_and_refresh_git(&root_path, window, cx);
                        ws.sync_workspace_chat_store(window, cx);

                        if existing_tabs.is_empty() {
                            ws.pending_restore_files.clear();
                            ws.pending_restore_active = None;
                            ws.reveal_active_document_in_sidebar(cx);
                        } else {
                            ws.open_paths_with_active_async(
                                existing_tabs,
                                override_active,
                                true,
                                window,
                                cx,
                            );
                        }
                        ws.update_window_title(window, cx);
                        cx.notify();
                    }
                    Err(err) => {
                        ws.pending_project_path = None;
                        ws.pending_restore_files.clear();
                        ws.pending_restore_active = None;
                        error!(path = %root_path.display(), ?err, "Failed to list project folder");
                        ws.set_error(format!("Could not list project folder: {err}"));
                        cx.notify();
                    }
                }
            });
        }));
    }

    pub(crate) fn refresh_active_project(&mut self, window: &Window, cx: &Context<'_, Self>) {
        self.refresh_explorer(None, cx);
        self.queue_quick_open_index(cx);
        self.refresh_git_async(window, cx);
    }

    pub(crate) fn refresh_explorer_ignore_rules(&mut self, cx: &Context<'_, Self>) {
        self.refresh_explorer(None, cx);
        self.quick_open_index_task.take();
        self.queue_quick_open_index(cx);
    }

    fn queue_quick_open_index(&mut self, cx: &Context<'_, Self>) {
        let Some(root) = self
            .project_tree
            .as_ref()
            .map(|tree| tree.root_path.clone())
        else {
            return;
        };
        self.quick_open_index_dirty = self.quick_open_index_task.is_some();
        if self.quick_open_index_dirty {
            return;
        }
        let respect_gitignore = self.search_prefs.explorer_respect_gitignore;
        self.quick_open_index_task = Some(cx.spawn(async move |this, cx| {
            let files = cx
                .background_executor()
                .spawn(async move {
                    scan_project_files(&root, DEFAULT_MAX_INDEX_ENTRIES, respect_gitignore)
                })
                .await;
            let _ = this.update(cx, |ws, cx| {
                ws.quick_open_index_task.take();
                ws.quick_open_files = files;
                if ws.quick_open_index_dirty {
                    ws.queue_quick_open_index(cx);
                }
                cx.notify();
            });
        }));
    }

    fn reload_open_documents_from_disk(&self, window: &Window, cx: &Context<'_, Self>) {
        if self.git_repo_is_busy(cx) {
            return;
        }
        let open_files: Vec<(DocumentId, PathBuf)> = self
            .tabs
            .documents()
            .iter()
            .filter_map(|doc| doc.path().map(|path| (doc.id(), path.to_path_buf())))
            .collect();
        if open_files.is_empty() {
            return;
        }

        let epoch = self.git_worktree.reload_epoch;
        cx.spawn_in(window, async move |this, cx| {
            let reloaded = cx
                .background_executor()
                .spawn(async move {
                    open_files
                        .into_iter()
                        .map(|(id, path)| {
                            let loaded = Document::from_file(id, path.clone());
                            (id, path, loaded)
                        })
                        .collect::<Vec<_>>()
                })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                if !super::git_worktree::accept_open_doc_reload(
                    epoch,
                    ws.git_worktree.reload_epoch,
                    ws.git_repo_is_busy(cx),
                ) {
                    return;
                }
                for (id, path, loaded) in reloaded {
                    ws.reload_worktree_document(id, &path, loaded, window, cx);
                }
                ws.update_window_title(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn install_project_watcher(
        &mut self,
        watcher: Result<ProjectWatcher, ProjectError>,
        root_path: &Path,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        self.watcher = None;
        drop(self.watcher_task.take());

        let watcher = match watcher {
            Ok(watcher) => watcher,
            Err(err) => {
                warn!(path = %root_path.display(), ?err, "Failed to start filesystem watcher");
                self.set_error(crate::user_error::user_message(
                    crate::user_error::ErrorDomain::Project,
                    format!("file watcher unavailable ({err})"),
                ));
                return;
            }
        };

        self.watcher = Some(watcher);
        let task = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(WATCHER_POLL_INTERVAL).await;
                let still_alive = this.update_in(cx, |ws, window, cx| {
                    if ws.git_repo_is_busy(cx) {
                        return;
                    }
                    let Some(watcher) = &ws.watcher else {
                        return;
                    };
                    let dirty = watcher.take_dirty();
                    let changes = watcher.take_explorer_changes();
                    if dirty {
                        ws.reload_open_documents_from_disk(window, cx);
                        ws.refresh_git_async(window, cx);
                    }
                    if changes.affects_quick_open() {
                        ws.queue_quick_open_index(cx);
                    }
                    if !changes.is_empty() {
                        ws.refresh_explorer(Some(&changes), cx);
                        cx.notify();
                    }
                });
                if still_alive.is_err() {
                    break;
                }
            }
        });
        self.watcher_task = Some(task);
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::{
        choose_restored_files, existing_file_paths, should_reveal_explorer_on_project_open,
    };

    #[test]
    fn reveal_explorer_when_opening_first_project() {
        assert!(should_reveal_explorer_on_project_open(false));
    }

    #[test]
    fn keep_sidebar_state_when_switching_projects() {
        assert!(!should_reveal_explorer_on_project_open(true));
    }

    #[test]
    fn restore_files_prefer_override_when_present() {
        let entry_files = vec![PathBuf::from("entry-a.rs"), PathBuf::from("entry-b.rs")];
        let override_files = vec![PathBuf::from("override.rs")];
        assert_eq!(
            choose_restored_files(entry_files, override_files.clone()),
            override_files
        );
    }

    #[test]
    fn restore_files_fall_back_to_entry_when_override_empty() {
        let entry_files = vec![PathBuf::from("entry-a.rs"), PathBuf::from("entry-b.rs")];
        assert_eq!(
            choose_restored_files(entry_files.clone(), Vec::new()),
            entry_files
        );
    }

    #[test]
    fn existing_file_paths_filters_out_missing_and_directories()
    -> Result<(), Box<dyn std::error::Error>> {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let base = std::env::temp_dir().join(format!("creso-ui-project-tests-{nonce}"));
        fs::create_dir_all(&base)?;

        let file_path = base.join("open-me.txt");
        fs::write(&file_path, "ok")?;
        let dir_path = base.join("folder");
        fs::create_dir_all(&dir_path)?;
        let missing_path = base.join("missing.txt");

        let selected = existing_file_paths(vec![
            file_path.clone(),
            dir_path,
            missing_path,
            base.join("also-missing.txt"),
        ]);
        assert_eq!(selected, vec![file_path]);

        fs::remove_dir_all(base)?;
        Ok(())
    }
}
