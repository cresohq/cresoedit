use std::path::Path;

use super::CresoWorkspace;

use crate::app_state;
use creso_core::{Document, DocumentId, WindowSession};
use gpui_kit::{App, Context, Window};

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

    pub(crate) fn snapshot_window_session(&self, window: &Window, cx: &App) -> WindowSession {
        let project_path = self
            .explorer
            .tree
            .as_ref()
            .map(|idx| idx.root_path.clone())
            .or_else(|| self.pending_project_path.clone());
        let open_files =
            if self.tabs.documents().is_empty() && !self.pending_restore_files.is_empty() {
                self.pending_restore_files.clone()
            } else {
                self.open_file_paths()
            };
        let active_file = self
            .active_focused_document()
            .and_then(Document::path)
            .map(Path::to_path_buf)
            .or_else(|| {
                if self.tabs.documents().is_empty() {
                    self.pending_restore_active.clone()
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
        }
    }

    pub(super) fn sync_window_session(&self, window: &Window, cx: &mut Context<'_, Self>) {
        let snapshot = self.snapshot_window_session(window, cx);
        app_state::update_window_snapshot(self.window_id, snapshot, cx);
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
            (Some(project), None) => Some(project),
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
        if let Some(bar) = &self.title_bar {
            bar.update(cx, |bar, cx| bar.set_title(&title, cx));
        }
        self.sync_window_session(window, cx);
    }
}
