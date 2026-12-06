//! Autosave eligibility and Workspace hooks for disk-backed and extension documents.

use creso_core::{Document, DocumentId};
use gpui_kit::{Context, Window};

use crate::actions::ToggleAutosave;

use super::CresoWorkspace;

/// Whether instant autosave can persist this document without a save dialog.
///
/// Extension providers (e.g. Joplin) have no filesystem path but still support
/// programmatic save, so they must follow the IDE autosave setting.
pub(crate) const fn document_is_autosaveable(has_path: bool, is_extension_document: bool) -> bool {
    has_path || is_extension_document
}

impl CresoWorkspace {
    /// Returns whether the unsaved indicator dot should be shown for `doc`.
    ///
    /// Suppressed for disk-backed and extension documents while instant autosave is enabled so
    /// the dot does not flicker on every keystroke while the background save is in flight.
    pub(crate) fn show_dirty_indicator(&self, doc: &Document) -> bool {
        doc.is_dirty() && !self.autosave_covers(doc)
    }

    /// Whether Instant autosave saves `doc` by itself. PDF tabs are saved only with ⌘S or
    /// Save As….
    pub(super) fn autosave_covers(&self, doc: &Document) -> bool {
        self.config.autosave
            && !doc.is_pdf()
            && document_is_autosaveable(
                doc.path().is_some(),
                self.extensions.has_document(doc.id()),
            )
    }

    /// Whether the tab of `doc_id` shows the unsaved indicator dot (see
    /// [`Self::show_dirty_indicator`]). `false` for unknown documents.
    pub(super) fn dirty_indicator_shown(&self, doc_id: DocumentId) -> bool {
        self.tabs
            .document(doc_id)
            .is_some_and(|doc| self.show_dirty_indicator(doc))
    }

    /// The label of `doc` in a pane's open-tabs menu, with the unsaved dot the tab shows.
    pub(crate) fn open_tabs_menu_label(&self, doc: &Document) -> String {
        let dot = if self.show_dirty_indicator(doc) {
            " •"
        } else {
            ""
        };
        format!("{}{dot}", doc.display_name())
    }

    pub(super) fn schedule_autosave(
        &mut self,
        doc_id: DocumentId,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        if !self.config.autosave {
            return;
        }
        let Some(doc) = self.tabs.document(doc_id) else {
            return;
        };
        // Disk files and extension docs (e.g. Joplin) follow Instant autosave; untitled needs Save As.
        if !doc.is_dirty() || !self.autosave_covers(doc) {
            return;
        }

        // Instant autosave: persist immediately on every edit, coalescing concurrent writes
        // through `saving_docs` / `resave_needed` so no keystrokes are ever dropped or raced.
        if self.saving_docs.contains(&doc_id) {
            self.resave_needed.insert(doc_id);
        } else {
            self.save_document(doc_id, false, window, cx);
        }
    }

    pub(crate) fn toggle_autosave(&mut self, cx: &mut Context<'_, Self>) {
        self.config.autosave = !self.config.autosave;
        if self.config.autosave {
            self.config.autosave_delay_ms = 0;
        }
        self.persist_config_async(cx);
        self.set_info(if self.config.autosave {
            "Autosave: Immediate"
        } else {
            "Autosave: Off"
        });
        cx.notify();
    }

    pub(super) fn on_toggle_autosave(
        &mut self,
        _: &ToggleAutosave,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.toggle_autosave(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::document_is_autosaveable;

    #[test]
    fn autosave_covers_paths_and_extension_documents() {
        assert!(document_is_autosaveable(true, false));
        assert!(document_is_autosaveable(false, true));
        assert!(document_is_autosaveable(true, true));
        assert!(!document_is_autosaveable(false, false));
    }

    #[test]
    fn dirty_indicator_suppressed_when_autosave_covers_document() {
        // Mirrors `show_dirty_indicator`: dirty && !(autosave && autosaveable).
        let cases = [
            (true, false, false, true, true),
            (true, true, false, true, false),
            (true, true, true, false, false),
            (true, true, false, false, true),
            (false, true, false, true, false),
        ];
        for (is_dirty, autosave, has_path, is_extension, expect_dot) in cases {
            let covers = autosave && document_is_autosaveable(has_path, is_extension);
            assert_eq!(is_dirty && !covers, expect_dot);
        }
    }
}
