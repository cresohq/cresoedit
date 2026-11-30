//! Project lifecycle: open/switch, refresh, watcher wiring, and session persistence.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use creso_core::{Document, DocumentId};
use creso_projects::{DEFAULT_MAX_INDEX_ENTRIES, ProjectWatcher, scan_project_tree};
use gpui_kit::{Context, Window};
use tracing::{error, warn};

use super::CresoWorkspace;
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
    pub(crate) fn active_project_session_parts(
        &self,
        cx: &gpui_kit::App,
    ) -> Option<(
        PathBuf,
        Vec<PathBuf>,
        Vec<PathBuf>,
        creso_projects::ProjectSearchSession,
    )> {
        let root = self.project_index.as_ref()?.root_path.clone();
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
        let reveal_explorer = should_reveal_explorer_on_project_open(self.project_index.is_some());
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
        cx.spawn_in(window, async move |this, cx| {
            let (scan_result, existing_tabs) = cx
                .background_executor()
                .spawn(async move {
                    let scan =
                        scan_project_tree(&scan_root, DEFAULT_MAX_INDEX_ENTRIES, respect_gitignore);
                    let tabs = existing_file_paths(restored_files);
                    (scan, tabs)
                })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| match scan_result {
                Ok(index) => {
                    let file_count = index.files.len();
                    let truncated = index.truncated;
                    ws.pending_project_path = None;
                    ws.project_index = Some(index);
                    ws.expanded_dirs = restored_expanded;
                    ws.selected_tree_paths.clear();
                    ws.selection_anchor = None;
                    ws.focused_tree_path = None;
                    ws.sidebar_undo_stack.clear();
                    ws.sidebar_redo_stack.clear();
                    ws.explorer_prompt = None;
                    ws.pending_delete.clear();
                    ws.active_diff = None;
                    ws.pending_discard = None;
                    ws.restore_project_search_session(restored_search, window, cx);
                    ws.run_project_search_async(window, cx);
                    ws.start_project_watcher(&root_path, window, cx);
                    ws.discover_and_refresh_git(&root_path, window, cx);
                    ws.sync_workspace_chat_store(window, cx);
                    ws.set_info(if truncated {
                        format!("{project_name} ({file_count} files, truncated)")
                    } else {
                        format!("{project_name} ({file_count} files)")
                    });

                    if existing_tabs.is_empty() {
                        ws.pending_restore_files.clear();
                        ws.pending_restore_active = None;
                        ws.reveal_active_document_in_sidebar();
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
                    error!(path = %root_path.display(), ?err, "Failed to scan project tree");
                    ws.set_error(format!("Project scan failed: {err}"));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn refresh_active_project(&self, window: &Window, cx: &Context<'_, Self>) {
        let Some(root_path) = self.project_index.as_ref().map(|idx| idx.root_path.clone()) else {
            return;
        };
        let respect_gitignore = self.search_prefs.explorer_respect_gitignore;

        cx.spawn_in(window, async move |this, cx| {
            let scan_result = cx
                .background_executor()
                .spawn(async move {
                    scan_project_tree(&root_path, DEFAULT_MAX_INDEX_ENTRIES, respect_gitignore)
                })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                if let Ok(index) = scan_result {
                    ws.project_index = Some(index);
                    ws.refresh_git_async(window, cx);
                    cx.notify();
                }
            });
        })
        .detach();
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

    fn start_project_watcher(&mut self, root_path: &Path, window: &Window, cx: &Context<'_, Self>) {
        self.watcher = None;
        drop(self.watcher_task.take());

        let watcher = match ProjectWatcher::start(root_path) {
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

        let dirty_flag = watcher.dirty_flag();
        self.watcher = Some(watcher);

        let task = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(WATCHER_POLL_INTERVAL).await;
                if dirty_flag.swap(false, std::sync::atomic::Ordering::AcqRel) {
                    let still_alive = this.update_in(cx, |ws, window, cx| {
                        if ws.git_repo_is_busy(cx) {
                            // Keep the dirty bit so we rescan after the Git operation finishes
                            // instead of painting mid-checkout tree/buffer snapshots.
                            dirty_flag.store(true, std::sync::atomic::Ordering::Release);
                            return;
                        }
                        ws.reload_open_documents_from_disk(window, cx);
                        ws.refresh_active_project(window, cx);
                    });
                    if still_alive.is_err() {
                        break;
                    }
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
