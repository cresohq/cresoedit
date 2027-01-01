//! Project lifecycle: open/switch, refresh, watcher wiring, and session persistence.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use creso_core::{Document, SplitTree};
use creso_kit::{App, Context, Window};
use creso_projects::{
    ChangedPaths, ExplorerEntry, ExplorerTree, ProjectError, ProjectSearchSession, ProjectSession,
    ProjectWatcher, read_explorer_directory,
};
use tracing::{error, warn};

pub(crate) mod disk_reload;
mod reload_filter;

use super::session::RestoredTabs;
use super::{CresoWorkspace, TabBarUiState, quick_open_index};
use crate::app_state;
use crate::git_panel::SidebarTab;
use crate::launch::new_files;

pub(super) const WATCHER_POLL_INTERVAL: Duration = Duration::from_millis(800);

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

/// The `paths` that can open as tabs: existing files, and the `new` files of a launch.
/// Only called from background executor tasks or worker threads.
fn existing_file_paths(paths: Vec<PathBuf>, new: &HashSet<PathBuf>) -> Vec<PathBuf> {
    paths
        .into_iter()
        .filter(|path| new_files::is_openable(path, new))
        .collect()
}

/// Replace in-memory editor tabs when the project root changes (or when opening
/// the first project). Re-opening the same root keeps the current tabs/edits.
fn should_replace_editor_tabs_on_project_open(
    previous_root: Option<&Path>,
    next_root: &Path,
) -> bool {
    previous_root.is_none_or(|prev| prev != next_root)
}

/// Whether opening a project should reveal the file explorer.
///
/// Only when the window had no active project — switching projects keeps the
/// user's current sidebar visibility.
const fn should_reveal_explorer_on_project_open(had_active_project: bool) -> bool {
    !had_active_project
}

/// Only this project's tabs, never those the window still has of the one before. The window's own
/// session wins over the project's when it names tabs.
fn tabs_to_restore(
    project_files: Vec<PathBuf>,
    project_editor: creso_core::EditorSession,
    window: RestoredTabs,
) -> RestoredTabs {
    let editor = if window.files.is_empty() {
        project_editor
    } else {
        window.editor
    };
    RestoredTabs {
        files: choose_restored_files(project_files, window.files),
        active: window.active,
        editor,
    }
}

impl CresoWorkspace {
    /// Whether this window shows a project of another computer.
    pub(crate) const fn is_away(&self) -> bool {
        self.explorer.away.is_some()
    }

    /// Says that this window has no files, if that is so. Returns whether it is.
    pub(crate) fn refuses_files(&mut self, cx: &mut Context<'_, Self>) -> bool {
        super::away::refuse_files(self, cx)
    }

    pub(crate) fn active_project_name(&self, cx: &App) -> Option<String> {
        if self.is_away() {
            return super::away::name(self, cx);
        }
        let root = self.explorer.tree.as_ref()?.root_path.as_path();
        if let Some(saved) = app_state::project_store(cx).get(root) {
            return Some(saved.name.clone());
        }
        root.file_name()
            .and_then(|n| n.to_str())
            .map(ToOwned::to_owned)
    }

    pub(crate) fn open_file_paths(&self) -> Vec<PathBuf> {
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
        let waiting = self.extensions.custom_editors.awaiting_editor_paths();
        for path in waiting {
            if !paths.iter().any(|open| open == path) {
                paths.push(path.to_path_buf());
            }
        }
        paths
    }

    /// The active project's root and session, with fresh file positions.
    pub(crate) fn active_project_session_parts(
        &self,
        cx: &App,
    ) -> Option<(PathBuf, ProjectSession)> {
        let root = self.explorer.tree.as_ref()?.root_path.clone();
        let loading = &self.pending_restore.tabs;
        let mut open_files = self.open_file_paths();
        let editor = if loading.is_empty() {
            super::session::editor_state::capture_for_project(self, cx)
        } else {
            // The saved tabs are not open yet: they stay saved, and what opened meanwhile too.
            open_files.retain(|file| !loading.files.contains(file));
            open_files.splice(0..0, loading.files.iter().cloned());
            loading.editor.clone()
        };
        let session = ProjectSession {
            open_files,
            expanded_dirs: self.explorer.expanded_dirs.iter().cloned().collect(),
            search: self.current_project_search_session(cx),
            editor,
        };
        Some((root, session))
    }

    pub(crate) fn save_active_project_session(&self, cx: &mut Context<'_, Self>) {
        if let Some((root, session)) = self.active_project_session_parts(cx) {
            app_state::update_project_session(&root, session, cx);
        }
    }

    /// Drops every in-memory editor tab/split so a project switch cannot keep another
    /// workspace's files open. Call only after the previous project session was saved.
    ///
    /// Does not rewrite the project session — the caller restores the target project's
    /// tabs next, and open/close paths persist from there.
    pub(super) fn unload_workspace_editor_tabs(&mut self) {
        let open_ids: Vec<_> = self.tabs.documents().iter().map(Document::id).collect();
        for doc_id in open_ids {
            self.extensions.forget_document(doc_id);
            self.git.worktree.stale_docs.remove(doc_id);
            self.saves.forget(doc_id);
        }
        self.modal.pending_close = None;
        self.tab_bar = TabBarUiState::default();
        self.git.clear_active_diff();
        self.editors.clear();
        self.image_viewers.clear();
        self.extensions.videos.clear();
        self.extensions.custom_editors.clear();
        self.markdown_previews.clear();
        self.tabs.clear();
        self.layout = SplitTree::new();
    }

    /// Opens the Agent Dock (if hidden) and shows the chat archive list.
    pub(crate) fn open_chat_archive(&mut self, cx: &mut Context<'_, Self>) {
        // The archive is in the list that the overview covers.
        self.set_overview_open(false, cx);
        self.with_chat(cx, |chat, cx| {
            chat.make_chat_visible(cx);
            chat.open_archive(cx);
        });
        cx.notify();
    }

    /// Opens or switches to a project folder, indexing it off the UI thread and discovering Git.
    pub(crate) fn open_project_async(
        &mut self,
        dir: &Path,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.stop_opening();
        self.open_chosen_project(dir, window, cx);
    }

    /// Opens a project and keeps what is wanted of it.
    pub(super) fn open_chosen_project(
        &mut self,
        dir: &Path,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let reveal_explorer = !creso_chats_client::away::is_away(dir)
            && should_reveal_explorer_on_project_open(self.shown_project().is_some());
        self.open_project_with_restore_async(dir, RestoredTabs::default(), window, cx);
        if reveal_explorer {
            self.config.sidebar_visible = true;
            self.sidebar_tab = SidebarTab::Files;
        }
    }

    pub(super) fn open_project_with_restore_async(
        &mut self,
        dir: &Path,
        restore: RestoredTabs,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        if creso_ui_shared::moving_folder::is_moving(dir, cx) {
            self.set_error(tr!("agents.shared.project_folder_is_being_renamed"));
            self.finish_session_restore(window, cx);
            cx.notify();
            return;
        }
        let Some(restore) =
            super::remote_project::connect_before_open(self, dir, restore, window, cx)
        else {
            return;
        };
        // After connecting, so an SSH project that connects first asks only once.
        let Some(restore) = self.ask_before_project_switch(dir, restore, window, cx) else {
            return;
        };
        if creso_chats_client::away::is_away(dir) {
            self.enter_away_soon(dir, window, cx);
            return;
        }
        let previous_root = self.explorer.root_path().map(Path::to_path_buf);
        self.save_active_project_session(cx);

        let (entry, is_new) = match app_state::add_or_open_project_with_status(dir, cx) {
            Ok(added) => added,
            Err(err) => {
                self.forget_wanted();
                self.set_error(tr!("workspace.project.could_not_open_project", err));
                self.finish_session_restore(window, cx);
                cx.notify();
                return;
            }
        };
        if is_new {
            crate::import_chats::maybe_auto_import_new_project(
                self,
                entry.root_path.clone(),
                window,
                cx,
            );
        }

        let root_path = entry.root_path.clone();
        self.want_at(dir, &root_path);
        let replace_editor_tabs =
            should_replace_editor_tabs_on_project_open(previous_root.as_deref(), &root_path);
        self.pending_project_path = Some(root_path.clone());
        let restored_expanded: HashSet<PathBuf> = entry.expanded_dirs.into_iter().collect();
        let mut tabs = tabs_to_restore(entry.open_files, entry.editor, restore);
        let restored_search = entry.search;
        let project_name = entry.name;

        self.set_routine_info(tr!("workspace.project.opening", project_name));
        cx.notify();

        let scan_root = root_path.clone();
        let respect_gitignore = self.config.explorer_respect_gitignore;
        let new = new_files::among(&tabs.files, cx);
        self.navigation.opening = Some(cx.spawn_in(window, async move |this, cx| {
            let (listing, existing_tabs, watcher) = cx
                .background_executor()
                .spawn(async move {
                    let watcher = ProjectWatcher::start(&scan_root);
                    let listing = read_explorer_directory(&scan_root, respect_gitignore);
                    tabs.files = existing_file_paths(tabs.files, &new);
                    (listing, tabs, watcher)
                })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                ws.navigation.opening.take();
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
                        window,
                        cx,
                    ),
                    Err(err) => {
                        ws.forget_wanted();
                        ws.pending_project_path = None;
                        ws.pending_restore.tabs.clear();
                        error!(path = %root_path.display(), ?err, "Failed to list project folder");
                        ws.set_error(tr!("workspace.project.could_not_list_project_folder", err));
                        ws.finish_session_restore(window, cx);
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
        existing_tabs: RestoredTabs,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.pending_project_path = None;
        if replace_editor_tabs {
            self.leave_previews();
            self.pending_restore.tabs.clear();
        }
        self.clear_project_state();
        self.explorer.tree = Some(ExplorerTree::new(root_path.to_path_buf(), entries));
        self.explorer.expanded_dirs = restored_expanded;
        self.leave_away(window, cx);
        self.modal.reset_for_project(root_path, cx);
        super::extensions::settings_sync::apply(self, cx);
        self.set_routine_info(tr!("workspace.project.opened", project_name));
        self.update_explorer(cx);
        if respect_gitignore != self.config.explorer_respect_gitignore {
            self.refresh_explorer(None, cx);
        }
        quick_open_index::rebuild(self, cx);
        self.queue_symbol_index(cx);
        self.restore_project_search_session(restored_search, window, cx);
        self.run_project_search_async(window, cx);
        self.install_project_watcher(watcher, root_path, window, cx);
        super::remote_project::sync_remote_project(self, root_path, cx);
        self.discover_and_refresh_git(root_path, window, cx);
        self.with_chat(cx, |chat, cx| chat.show_project_chats(window, cx));
        if let Some(target) = self.modal.open_archive_for_project.take()
            && crate::import_chats::same_project_path(root_path, &target)
        {
            self.open_chat_archive(cx);
        }
        if replace_editor_tabs {
            self.restore_workspace_editor_tabs(root_path, existing_tabs, window, cx);
        } else {
            self.pending_restore.tabs.clear();
            self.reveal_active_document_in_sidebar(cx);
        }
        self.update_window_title(window, cx);
        crate::workspace_profiles::apply_assigned(self, root_path, window, cx);
        self.show_wanted(window, cx);
        // After the profile, which may hide the terminal: shows this project's tabs.
        self.sync_terminal_grid_size(window, cx);
        cx.notify();
    }

    pub(crate) fn refresh_active_project(&mut self, window: &Window, cx: &Context<'_, Self>) {
        self.refresh_explorer(None, cx);
        quick_open_index::rebuild(self, cx);
        self.queue_symbol_index(cx);
        self.refresh_git_async(window, cx);
    }

    pub(crate) fn refresh_explorer_ignore_rules(&mut self, cx: &Context<'_, Self>) {
        self.refresh_explorer(None, cx);
        self.explorer.quick_open_index_task.take();
        quick_open_index::rebuild(self, cx);
        self.queue_symbol_index(cx);
    }

    pub(crate) fn queue_symbol_index(&mut self, cx: &Context<'_, Self>) {
        if !self.config.symbol_navigation {
            return;
        }
        let Some(root) = self.explorer.root_path().map(Path::to_path_buf) else {
            return;
        };
        self.symbols.pending_paths.clear();
        if self.symbols.task.is_some() {
            self.symbols.dirty = true;
            return;
        }
        self.symbols.dirty = false;
        let respect_gitignore = self.config.explorer_respect_gitignore;
        let shared = std::sync::Arc::clone(&self.symbols.index);
        self.symbols.task = Some(cx.spawn(async move |this, cx| {
            let index = cx
                .background_executor()
                .spawn(async move {
                    creso_projects::SymbolIndex::build_for_project(&root, respect_gitignore)
                })
                .await;
            let _ = this.update(cx, |ws, cx| {
                ws.symbols.task.take();
                if let Ok(mut guard) = shared.write() {
                    let previous = std::mem::replace(&mut *guard, index);
                    // Freeing the index of a large project takes longer than a frame.
                    cx.background_executor()
                        .spawn(async move { drop(previous) })
                        .detach();
                }
                ws.flush_pending_symbol_updates(cx);
                crate::memory::release_soon(cx);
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
        if !self.config.symbol_navigation {
            return;
        }
        let Some(root) = self.explorer.root_path().map(Path::to_path_buf) else {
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
        if !self.config.symbol_navigation {
            self.symbols.pending_paths.clear();
            return;
        }
        let paths: Vec<PathBuf> = self.symbols.pending_paths.drain().collect();
        if paths.is_empty() {
            return;
        }
        let shared = std::sync::Arc::clone(&self.symbols.index);
        self.symbols.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .spawn(async move {
                    // Read the disk under a read lock so Go to Definition and Quick Open stay
                    // responsive while a renamed folder is walked; write only to apply.
                    let changes = shared.read().ok().map(|index| index.scan_changes(&paths));
                    if let Some(changes) = changes
                        && let Ok(mut guard) = shared.write()
                    {
                        guard.apply_changes(changes);
                    }
                })
                .await;
            let _ = this.update(cx, |ws, cx| {
                ws.symbols.task.take();
                ws.flush_pending_symbol_updates(cx);
            });
        }));
    }

    fn install_project_watcher(
        &mut self,
        watcher: Result<ProjectWatcher, ProjectError>,
        root_path: &Path,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        self.explorer.watcher = None;
        drop(self.explorer.watcher_task.take());
        // The project loop below probes tabs outside the project from now on.
        drop(self.explorer.projectless_probe_task.take());
        self.explorer.history_recording = None;
        self.explorer.external_open_probe.reset();
        self.explorer.canonical_paths.clear();
        self.explorer.editorconfig.forget_files();

        let watcher = match watcher {
            Ok(watcher) => watcher,
            Err(ProjectError::RemoteWatchUnavailable(reason)) => {
                self.set_info(tr!(
                    "workspace.project.outside_changes_are_not_watched",
                    reason
                ));
                return;
            }
            Err(err) => {
                warn!(path = %root_path.display(), ?err, "Failed to start filesystem watcher");
                self.set_error(crate::user_error::user_message(
                    crate::user_error::ErrorDomain::Project,
                    tr!("workspace.project.file_watcher_unavailable", err),
                ));
                return;
            }
        };

        self.explorer.watcher = Some(watcher);
        self.sync_local_history_recording(false, cx);
        let task = cx.spawn_in(window, async move |this, cx| {
            // Survives ticks skipped while Git is busy so external edits are never dropped.
            let mut pending_external = false;
            loop {
                cx.background_executor().timer(WATCHER_POLL_INTERVAL).await;
                // Tabs outside the project watch: `stat` off the UI thread (mounts can block).
                let Ok(job) = this.update(cx, |ws, _| ws.prepare_external_open_probe()) else {
                    break;
                };
                if let Some(job) = job {
                    let changed = cx.background_executor().spawn(async { job.run() }).await;
                    pending_external |= !changed.is_empty();
                }
                let external_dirty = pending_external;
                let consumed = this.update_in(cx, |ws, window, cx| {
                    if ws.git_repo_is_busy(cx) {
                        return false;
                    }
                    let Some(watcher) = &ws.explorer.watcher else {
                        return false;
                    };
                    let dirty = watcher.take_dirty();
                    let changes = watcher.take_explorer_changes();
                    let changed_paths = watcher.take_changed_paths();
                    ws.git.file_changes.add_watched(&changed_paths);
                    let docs_dirty = dirty || external_dirty;
                    // `git init` / `git clone` touch `.git` (skipped by the dirty flag). Only
                    // rediscover with no repo and no discovery in flight (it clears `git_repo`).
                    let needs_git_rediscovery = ws.git.discover_epoch == 0
                        && changes.needs_git_rediscovery(ws.git.repo.is_some());
                    if docs_dirty {
                        disk_reload::reload_open_documents(
                            ws,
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
                            ws.explorer.tree.as_ref().map(|tree| tree.root_path.clone())
                        {
                            ws.discover_and_refresh_git(&root, window, cx);
                        }
                    } else if dirty {
                        // Explorer/index/git refresh stay tied to in-project FS events.
                        super::git_ops::refresh_after_file_change(ws, window, cx);
                    }
                    quick_open_index::apply_changes(ws, &changes, cx);
                    ws.editorconfig_paths_changed(&changed_paths, window, cx);
                    if !changed_paths.is_empty() {
                        ws.explorer
                            .snippets
                            .borrow_mut()
                            .note_changes(&changed_paths);
                        ws.queue_symbol_index_changes(&changed_paths, cx);
                    } else if dirty || changes.affects_quick_open() {
                        ws.queue_symbol_index(cx);
                    }
                    if !changes.is_empty() {
                        ws.redraw_if_files_changed(cx, |ws, cx| {
                            ws.refresh_explorer(Some(&changes), cx);
                        });
                    }
                    true
                });
                match consumed {
                    Err(_) => break,
                    Ok(true) => pending_external = false,
                    Ok(false) => {}
                }
            }
        });
        self.explorer.watcher_task = Some(task);
    }

    /// Syncs tracked out-of-project tab paths; returns a background `stat` job if any exist.
    pub(super) fn prepare_external_open_probe(
        &mut self,
    ) -> Option<super::external_probe::ProbeJob> {
        let root = self
            .explorer
            .tree
            .as_ref()
            .map(|tree| tree.root_path.as_path());
        let open = self.tabs.documents().iter().filter_map(Document::path);
        self.explorer.external_open_probe.prepare(root, open)
    }
}

#[cfg(test)]
mod tests;
