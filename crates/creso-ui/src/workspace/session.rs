use std::path::{Path, PathBuf};

use super::CresoWorkspace;
use super::launch_files::launch_tabs;

pub(crate) mod editor_state;
pub(crate) use editor_state::RestoredTabs;

use crate::app_state;
use creso_core::{Document, DocumentId, WindowSession};
use creso_kit::{App, Context, Window};

impl CresoWorkspace {
    /// Returns the active [`Document`] inside the currently focused split pane.
    pub(crate) fn active_focused_document(&self) -> Option<&Document> {
        self.layout
            .active_document()
            .and_then(|id| self.tabs.document(id))
            .or_else(|| self.tabs.active_document())
    }

    /// Returns the active [`DocumentId`] inside the currently focused split pane.
    pub(crate) fn active_focused_doc_id(&self) -> Option<DocumentId> {
        self.layout
            .active_document()
            .or_else(|| self.tabs.active_document().map(Document::id))
    }

    /// This window's session with fresh file positions, for saving it now.
    pub(crate) fn snapshot_window_session(&self, window: &Window, cx: &App) -> WindowSession {
        let mut session = self.snapshot_window_layout(window, cx);
        if !self.tabs.documents().is_empty() {
            session.editor = editor_state::capture(self, cx);
        }
        session
    }

    /// This window's session without file positions: reads no editor, so it is cheap enough for
    /// every title update.
    fn snapshot_window_layout(&self, window: &Window, cx: &App) -> WindowSession {
        let project_path = self
            .explorer
            .tree
            .as_ref()
            .map(|idx| idx.root_path.clone())
            .or_else(|| self.pending_project_path.clone())
            .or_else(|| self.explorer.away.clone());
        let restoring = self.tabs.documents().is_empty() && !self.pending_restore.tabs.is_empty();
        let (open_files, editor) = if restoring {
            (
                self.pending_restore.tabs.files.clone(),
                self.pending_restore.tabs.editor.clone(),
            )
        } else {
            (self.open_file_paths(), editor_state::capture_layout(self))
        };
        let active_file = self
            .active_focused_document()
            .and_then(Document::path)
            .map(Path::to_path_buf)
            .or_else(|| {
                if self.tabs.documents().is_empty() {
                    self.pending_restore.tabs.active.clone()
                } else {
                    None
                }
            });
        let geometry = Some(app_state::capture_window_geometry(window, cx));
        WindowSession {
            project_path,
            open_files,
            active_file,
            geometry,
            editor,
            view: Some(self.navigation.saved_view()),
            overview: self.navigation.overview_open,
        }
    }

    /// Tracks this window's session; writes it only when tabs, panes, or geometry changed.
    pub(super) fn sync_window_session(&self, window: &Window, cx: &mut Context<'_, Self>) {
        let snapshot = self.snapshot_window_layout(window, cx);
        app_state::update_window_snapshot(self.window_id, snapshot, false, cx);
    }

    /// Like [`Self::sync_window_session`], but also saves where the caret and scroll of each
    /// file are. Runs at session save points, not on every edit.
    pub(super) fn save_window_session(&self, window: &Window, cx: &mut Context<'_, Self>) {
        let snapshot = self.snapshot_window_session(window, cx);
        app_state::update_window_snapshot(self.window_id, snapshot, true, cx);
    }

    pub(super) fn update_window_title(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let context = match (self.active_project_name(cx), self.active_focused_document()) {
            (Some(project), Some(doc)) => {
                let marker = if self.show_dirty_indicator(doc) {
                    "● "
                } else {
                    ""
                };
                Some(format!("{marker}{} — {project}", doc.display_name()))
            }
            (Some(project), None) => Some(super::away::title(self, cx).unwrap_or(project)),
            (None, Some(doc)) => {
                let marker = if self.show_dirty_indicator(doc) {
                    "● "
                } else {
                    ""
                };
                Some(format!("{marker}{}", doc.display_name()))
            }
            (None, None) => None,
        };
        let title = self.metadata.window_title(context.as_deref());
        window.set_window_title(&title);
        self.sync_window_session(window, cx);
    }

    /// The project folder of this window for a launch (`cresoedit <path>`, see
    /// [`crate::launch`]), also while it is still being opened.
    pub(crate) fn launch_project_root(&self) -> Option<PathBuf> {
        self.pending_project_path
            .clone()
            .or_else(|| self.explorer.root_path().map(Path::to_path_buf))
            .or_else(|| self.explorer.away.clone())
    }

    /// Whether this window has tabs, also while those of its last session are still opening. A
    /// launch must not open a project over them.
    pub(crate) fn has_open_tabs(&self) -> bool {
        !self.tabs.documents().is_empty() || self.pending_restore.is_restoring()
    }

    /// Opens `dir` as the project of this window. With `files`, these are its tabs and the last
    /// one is in front; without, the tabs of the project's last session come back.
    pub(crate) fn open_launch_project(
        &mut self,
        dir: &Path,
        files: Vec<PathBuf>,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        if files.is_empty() {
            self.open_project_async(dir, window, cx);
            return;
        }
        let active = files.last().cloned();
        self.forget_wanted();
        self.open_project_with_restore_async(dir, RestoredTabs::plain(files, active), window, cx);
    }

    /// Opens the `files` of a launch as tabs; the last one comes to the front. While the window
    /// still restores its last session, they open right after its saved tabs.
    pub(crate) fn open_launch_files(
        &mut self,
        files: Vec<PathBuf>,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        if let Some(files) = self.pending_restore.launch_files.offer(files) {
            self.open_paths_with_active_async(launch_tabs(files), window, cx);
        }
    }

    /// Ends the restore of the last session (its tabs are open, or there are none) and opens
    /// the launch files that waited for it. Does nothing once the window has restored.
    pub(super) fn finish_session_restore(&mut self, window: &Window, cx: &Context<'_, Self>) {
        let files = self.pending_restore.launch_files.finish();
        if !files.is_empty() {
            self.open_paths_with_active_async(launch_tabs(files), window, cx);
        }
    }
}
