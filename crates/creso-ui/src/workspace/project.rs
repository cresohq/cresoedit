//! Project lifecycle: open/switch, refresh, watcher wiring, and session persistence.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use creso_core::{Document, DocumentId, SplitTree};
use creso_projects::{
    ChangedPaths, DEFAULT_MAX_INDEX_ENTRIES, ExplorerEntry, ExplorerTree, ProjectError,
    ProjectSearchSession, ProjectWatcher, open_paths_outside_root, read_explorer_directory,
    scan_project_files,
};
use gpui_kit::{App, Context, UniformListScrollHandle, Window};
use tracing::{error, warn};

use super::{CresoWorkspace, TabBarUiState, explorer::ExplorerState};
use crate::app_state;
use crate::git_panel::SidebarTab;

const WATCHER_POLL_INTERVAL: Duration = Duration::from_millis(800);

/// Maximum number of changed paths applied incrementally to [`creso_projects::SymbolIndex`]
/// before falling back to a full background project walk.
const MAX_INCREMENTAL_SYMBOL_UPDATES: usize = 64;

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

/// Open editor tabs after a workspace switch: always the restored set alone.
///
/// Previous tabs are never merged in — each project owns its own tab list.
const fn tabs_for_workspace_switch(
    _previous_open: &[PathBuf],
    restored: Vec<PathBuf>,
) -> Vec<PathBuf> {
    restored
}

/// Replace in-memory editor tabs when the project root changes (or when opening
/// the first project). Re-opening the same root keeps the current tabs/edits.
fn should_replace_editor_tabs_on_project_open(
    previous_root: Option<&Path>,
    next_root: &Path,
) -> bool {
    previous_root.is_none_or(|prev| prev != next_root)
}

/// Selects only those open documents whose on-disk file may actually have changed since the
/// previous watcher poll, avoiding re-reading every open tab on every unrelated workspace edit.
fn filter_open_documents_for_reload(
    open_files: Vec<(DocumentId, PathBuf)>,
    project_root: Option<&Path>,
    changed_paths: &ChangedPaths,
    project_dirty: bool,
    external_dirty: bool,
) -> Vec<(DocumentId, PathBuf)> {
    let full_project_reload =
        changed_paths.needs_rescan() || (project_dirty && changed_paths.is_empty());
    open_files
        .into_iter()
        .filter(|(_, path)| {
            let inside_project = project_root.is_some_and(|root| path.starts_with(root));
            if inside_project {
                full_project_reload || changed_paths.affects_path(path)
            } else {
                external_dirty || changed_paths.affects_path(path)
            }
        })
        .collect()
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

    /// Drops every in-memory editor tab/split so a project switch cannot keep another
    /// workspace's files open. Call only after the previous project session was saved.
    ///
    /// Does not rewrite the project session — the caller restores the target project's
    /// tabs next, and open/close paths persist from there.
    fn unload_workspace_editor_tabs(&mut self) {
        let open_ids: Vec<_> = self.tabs.documents().iter().map(Document::id).collect();
        for doc_id in open_ids {
            self.extensions.forget_document(doc_id);
            self.git_worktree.stale_docs.remove(&doc_id);
            self.saving_docs.remove(&doc_id);
            self.resave_needed.remove(&doc_id);
        }
        self.pending_close = None;
        self.tab_bar = TabBarUiState::default();
        self.active_diff = None;
        self.editors.clear();
        self.image_viewers.clear();
        self.markdown_previews.clear();
        self.tabs.clear();
        self.layout = SplitTree::new();
    }

    fn restore_workspace_editor_tabs(
        &mut self,
        existing_tabs: Vec<PathBuf>,
        override_active: Option<PathBuf>,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        self.unload_workspace_editor_tabs();
        if existing_tabs.is_empty() {
            self.pending_restore_files.clear();
            self.pending_restore_active = None;
            self.reveal_active_document_in_sidebar(cx);
            return;
        }
        self.open_paths_with_active_async(existing_tabs, override_active, true, window, cx);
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
        let previous_root = self
            .project_tree
            .as_ref()
            .map(|tree| tree.root_path.clone());
        let previous_open = self.open_file_paths();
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
        let replace_editor_tabs =
            should_replace_editor_tabs_on_project_open(previous_root.as_deref(), &root_path);
        self.pending_project_path = Some(root_path.clone());
        let restored_expanded: HashSet<PathBuf> = entry.expanded_dirs.into_iter().collect();
        // Per-workspace isolation: restore only this project's tabs (never merge with the
        // previous project's still-open documents).
        let restored_files = tabs_for_workspace_switch(
            &previous_open,
            choose_restored_files(entry.open_files, override_files),
        );
        let restored_search = entry.search;
        let project_name = entry.name;

        self.set_info(format!("Opening “{project_name}”…"));
        cx.notify();

        let scan_root = root_path.clone();
        let respect_gitignore = self.config.explorer_respect_gitignore;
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
                    Ok(entries) => ws.finish_open_project(
                        &root_path,
                        entries,
                        restored_expanded,
                        restored_search,
                        &project_name,
                        watcher,
                        respect_gitignore,
                        replace_editor_tabs,
                        existing_tabs,
                        override_active,
                        window,
                        cx,
                    ),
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

    #[expect(
        clippy::too_many_arguments,
        reason = "single completion path for async project open"
    )]
    fn finish_open_project(
        &mut self,
        root_path: &Path,
        entries: Vec<ExplorerEntry>,
        restored_expanded: HashSet<PathBuf>,
        restored_search: ProjectSearchSession,
        project_name: &str,
        watcher: Result<ProjectWatcher, ProjectError>,
        respect_gitignore: bool,
        replace_editor_tabs: bool,
        existing_tabs: Vec<PathBuf>,
        override_active: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.pending_project_path = None;
        self.project_tree = Some(ExplorerTree::new(root_path.to_path_buf(), entries));
        self.explorer = ExplorerState::default();
        self.sidebar_scroll = UniformListScrollHandle::new();
        self.expanded_dirs = restored_expanded;
        self.quick_open_files.clear();
        self.quick_open_index_task.take();
        self.symbols = crate::symbol_navigation::SymbolIndexState::default();
        self.selected_tree_paths.clear();
        self.selection_anchor = None;
        self.focused_tree_path = None;
        self.sidebar_undo_stack.clear();
        self.sidebar_redo_stack.clear();
        self.explorer_prompt = None;
        self.pending_delete.clear();
        self.active_diff = None;
        self.pending_discard = None;
        self.set_info(format!("Opened “{project_name}”"));
        self.update_explorer(cx);
        if respect_gitignore != self.config.explorer_respect_gitignore {
            self.refresh_explorer(None, cx);
        }
        self.queue_quick_open_index(cx);
        self.queue_symbol_index(cx);
        self.restore_project_search_session(restored_search, window, cx);
        self.run_project_search_async(window, cx);
        self.install_project_watcher(watcher, root_path, window, cx);
        self.discover_and_refresh_git(root_path, window, cx);
        self.sync_workspace_chat_store(window, cx);
        if replace_editor_tabs {
            self.restore_workspace_editor_tabs(existing_tabs, override_active, window, cx);
        } else {
            self.pending_restore_files.clear();
            self.pending_restore_active = None;
            self.reveal_active_document_in_sidebar(cx);
        }
        self.update_window_title(window, cx);
        cx.notify();
    }

    pub(crate) fn refresh_active_project(&mut self, window: &Window, cx: &Context<'_, Self>) {
        self.refresh_explorer(None, cx);
        self.queue_quick_open_index(cx);
        self.queue_symbol_index(cx);
        self.refresh_git_async(window, cx);
    }

    pub(crate) fn refresh_explorer_ignore_rules(&mut self, cx: &Context<'_, Self>) {
        self.refresh_explorer(None, cx);
        self.quick_open_index_task.take();
        self.queue_quick_open_index(cx);
        self.queue_symbol_index(cx);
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
        let respect_gitignore = self.config.explorer_respect_gitignore;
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

    pub(crate) fn queue_symbol_index(&mut self, cx: &Context<'_, Self>) {
        let Some(root) = self
            .project_tree
            .as_ref()
            .map(|tree| tree.root_path.clone())
        else {
            return;
        };
        self.symbols.pending_paths.clear();
        if self.symbols.task.is_some() {
            self.symbols.dirty = true;
            return;
        }
        self.symbols.dirty = false;
        let shared = std::sync::Arc::clone(&self.symbols.index);
        self.symbols.task = Some(cx.spawn(async move |this, cx| {
            let index = cx
                .background_executor()
                .spawn(async move { creso_projects::SymbolIndex::build_for_project(&root) })
                .await;
            let _ = this.update(cx, |ws, cx| {
                ws.symbols.task.take();
                if let Ok(mut guard) = shared.write() {
                    *guard = index;
                }
                ws.flush_pending_symbol_updates(cx);
                cx.notify();
            });
        }));
    }

    /// Applies incremental symbol index updates for a bounded set of changed file paths, falling
    /// back to a full project rebuild on rescans, root mismatches, or large multi-file bursts.
    pub(crate) fn queue_symbol_index_changes(
        &mut self,
        changed: &ChangedPaths,
        cx: &Context<'_, Self>,
    ) {
        let Some(root) = self
            .project_tree
            .as_ref()
            .map(|tree| tree.root_path.clone())
        else {
            return;
        };
        let index_matches_root = self
            .symbols
            .index
            .read()
            .is_ok_and(|guard| guard.root() == root.as_path());
        if !index_matches_root
            || changed.needs_rescan()
            || changed.paths().len() > MAX_INCREMENTAL_SYMBOL_UPDATES
        {
            self.queue_symbol_index(cx);
            return;
        }
        if changed.paths().is_empty() {
            return;
        }
        self.symbols
            .pending_paths
            .extend(changed.paths().iter().cloned());
        if self.symbols.pending_paths.len() > MAX_INCREMENTAL_SYMBOL_UPDATES {
            self.queue_symbol_index(cx);
            return;
        }
        if self.symbols.task.is_some() {
            return;
        }
        self.start_incremental_symbol_update(cx);
    }

    fn flush_pending_symbol_updates(&mut self, cx: &Context<'_, Self>) {
        if self.symbols.dirty {
            self.symbols.dirty = false;
            self.queue_symbol_index(cx);
        } else if !self.symbols.pending_paths.is_empty() {
            self.start_incremental_symbol_update(cx);
        }
    }

    fn start_incremental_symbol_update(&mut self, cx: &Context<'_, Self>) {
        let paths: Vec<PathBuf> = self.symbols.pending_paths.drain().collect();
        if paths.is_empty() {
            return;
        }
        let shared = std::sync::Arc::clone(&self.symbols.index);
        self.symbols.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .spawn(async move {
                    if let Ok(mut guard) = shared.write() {
                        guard.update_files(&paths);
                    }
                })
                .await;
            let _ = this.update(cx, |ws, cx| {
                ws.symbols.task.take();
                ws.flush_pending_symbol_updates(cx);
            });
        }));
    }

    fn reload_open_documents_from_disk(
        &self,
        changed_paths: &ChangedPaths,
        project_dirty: bool,
        external_dirty: bool,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        if self.git_repo_is_busy(cx) {
            return;
        }
        let open_files: Vec<(DocumentId, PathBuf)> = self
            .tabs
            .documents()
            .iter()
            .filter_map(|doc| doc.path().map(|path| (doc.id(), path.to_path_buf())))
            .collect();
        let project_root = self
            .project_tree
            .as_ref()
            .map(|tree| tree.root_path.as_path());
        let open_files = filter_open_documents_for_reload(
            open_files,
            project_root,
            changed_paths,
            project_dirty,
            external_dirty,
        );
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
        self.external_open_probe.clear();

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
                    let changed_paths = watcher.take_changed_paths();
                    // Open tabs outside the project tree are not covered by the recursive
                    // project watch — probe mtime/size for those few paths only.
                    let external_dirty = ws.poll_external_open_documents();
                    let docs_dirty = dirty || external_dirty;
                    // `git init` / `git clone` touch `.git` (skipped by the dirty flag).
                    // Only rediscover when we still have no repo — never while one is live
                    // or a discovery is already in flight (that cleared `git_repo` briefly).
                    let needs_git_rediscovery = ws.git_discover_epoch == 0
                        && changes.needs_git_rediscovery(ws.git_repo.is_some());
                    if docs_dirty {
                        ws.reload_open_documents_from_disk(
                            &changed_paths,
                            dirty,
                            external_dirty,
                            window,
                            cx,
                        );
                        ws.refresh_active_diff_async(window, cx);
                    }
                    if needs_git_rediscovery {
                        if let Some(root) =
                            ws.project_tree.as_ref().map(|tree| tree.root_path.clone())
                        {
                            ws.discover_and_refresh_git(&root, window, cx);
                        }
                    } else if dirty {
                        // Explorer/index/git refresh stay tied to in-project FS events.
                        ws.refresh_git_async(window, cx);
                    }
                    if changes.affects_quick_open() {
                        ws.queue_quick_open_index(cx);
                    }
                    if !changed_paths.is_empty() {
                        ws.queue_symbol_index_changes(&changed_paths, cx);
                    } else if dirty || changes.affects_quick_open() {
                        ws.queue_symbol_index(cx);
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

    /// Syncs and polls mtime/size for open tabs that live outside the project root.
    fn poll_external_open_documents(&mut self) -> bool {
        let Some(root) = self
            .project_tree
            .as_ref()
            .map(|tree| tree.root_path.clone())
        else {
            self.external_open_probe.clear();
            return false;
        };
        let outside = open_paths_outside_root(
            &root,
            self.tabs.documents().iter().filter_map(|doc| doc.path()),
        );
        self.external_open_probe.set_paths(outside);
        self.external_open_probe.poll_changed()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::{
        choose_restored_files, existing_file_paths, should_replace_editor_tabs_on_project_open,
        should_reveal_explorer_on_project_open, tabs_for_workspace_switch,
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
    fn workspace_switch_replaces_tabs_instead_of_merging() {
        let previous = vec![
            PathBuf::from("/proj-a/main.rs"),
            PathBuf::from("/proj-a/lib.rs"),
        ];
        let restored = vec![PathBuf::from("/proj-b/index.ts")];
        assert_eq!(
            tabs_for_workspace_switch(&previous, restored.clone()),
            restored
        );
        assert_eq!(
            tabs_for_workspace_switch(&previous, Vec::new()),
            Vec::<PathBuf>::new()
        );
    }

    #[test]
    fn replace_editor_tabs_only_when_project_root_changes() {
        let root_a = PathBuf::from("/proj-a");
        let root_b = PathBuf::from("/proj-b");
        assert!(should_replace_editor_tabs_on_project_open(None, &root_a));
        assert!(should_replace_editor_tabs_on_project_open(
            Some(root_a.as_path()),
            &root_b
        ));
        assert!(!should_replace_editor_tabs_on_project_open(
            Some(root_a.as_path()),
            &root_a
        ));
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

    #[test]
    fn targeted_disk_reload_only_reads_changed_open_documents() {
        use super::filter_open_documents_for_reload;
        use creso_core::DocumentId;
        use creso_projects::ChangedPaths;

        let root = PathBuf::from("/repo");
        let a = (DocumentId::new(1), PathBuf::from("/repo/src/a.rs"));
        let b = (DocumentId::new(2), PathBuf::from("/repo/src/b.rs"));
        let external = (DocumentId::new(3), PathBuf::from("/other/notes.md"));
        let all = vec![a.clone(), b.clone(), external.clone()];

        // When only `/repo/src/a.rs` changed, do not reload `b.rs` or `external`.
        let only_a = ChangedPaths::from_paths([PathBuf::from("/repo/src/a.rs")]);
        assert_eq!(
            filter_open_documents_for_reload(all.clone(), Some(&root), &only_a, true, false),
            vec![a.clone()]
        );

        // When an unrelated project file changed, reload nothing.
        let unrelated = ChangedPaths::from_paths([PathBuf::from("/repo/src/unrelated.rs")]);
        assert_eq!(
            filter_open_documents_for_reload(all.clone(), Some(&root), &unrelated, true, false),
            Vec::new()
        );

        // External dirty reloads only files outside project root.
        let empty = ChangedPaths::default();
        assert_eq!(
            filter_open_documents_for_reload(all.clone(), Some(&root), &empty, false, true),
            vec![external]
        );

        // Project dirty with empty concrete paths (fallback) reloads in-project tabs only.
        assert_eq!(
            filter_open_documents_for_reload(all, Some(&root), &empty, true, false),
            vec![a, b]
        );
    }
}
