//! Document, pane, preview-tab, and save/open flows.

use std::path::PathBuf;
use std::time::Duration;

use creso_core::{
    AppConfig, Document, DocumentId, DropZone, LanguageId, OpenOutcome, PaneId, atomic_write,
};
use gpui_kit::component::input::Position;
use gpui_kit::{App, Context, Window};
use tracing::{error, info, warn};

use super::{CresoWorkspace, ImageViewMode};

/// Where to place the caret when opening a file, and optionally how many characters to select.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PreviewCaret {
    pub position: Position,
    /// Select this many UTF-8 characters starting at [`Self::position`] (0 = caret only).
    pub select_chars: u32,
}

impl From<Position> for PreviewCaret {
    fn from(position: Position) -> Self {
        Self {
            position,
            select_chars: 0,
        }
    }
}

impl CresoWorkspace {
    pub(crate) fn open_file_at_location(
        &mut self,
        path: PathBuf,
        line_number: usize,
        column: usize,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        self.open_file_at_location_selecting(path, line_number, column, 0, window, cx);
    }

    /// Opens `path` at the 1-based line/column and selects `select_chars` characters.
    pub(crate) fn open_file_at_location_selecting(
        &mut self,
        path: PathBuf,
        line_number: usize,
        column: usize,
        select_chars: u32,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        let line = u32::try_from(line_number.saturating_sub(1)).unwrap_or(0);
        let column = u32::try_from(column.saturating_sub(1)).unwrap_or(0);
        self.preview_file(
            path,
            true,
            Some(PreviewCaret {
                position: Position::new(line, column),
                select_chars,
            }),
            window,
            cx,
        );
    }

    pub(crate) fn preview_file(
        &mut self,
        path: PathBuf,
        focus_editor: bool,
        caret: Option<PreviewCaret>,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        // Opening a file from the sidebar / quick-open / search should leave the
        // AI Agents fullscreen workspace so the editor is visible again.
        self.agent_fullscreen_open = false;
        self.git.active_diff = None;
        // Cancel any in-flight browse so a stale load cannot re-open a dropped preview.
        self.preview_request = self.preview_request.wrapping_add(1);

        // Already open: focus immediately and drop the inactive preview without a disk round-trip.
        // Otherwise the sidebar briefly shows both the clicked file and the still-active preview.
        if let Some(existing_id) = self.tabs.document_id_for_path(&path) {
            self.focus_existing_document(existing_id, focus_editor, caret, window, cx);
            return;
        }

        let request = self.preview_request;
        cx.spawn_in(window, async move |this, cx| {
            let loaded = cx
                .background_executor()
                .spawn(async move { Document::from_file(DocumentId::new(0), path) })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                if request != ws.preview_request {
                    return;
                }
                match loaded {
                    Ok(doc) => {
                        let as_preview = ws.config.preview_tabs;
                        let id = ws.register_doc_in_focused_pane(
                            doc,
                            focus_editor,
                            as_preview,
                            window,
                            cx,
                        );
                        ws.apply_preview_cursor(id, caret, focus_editor, window, cx);
                        ws.update_window_title(window, cx);
                    }
                    Err(err) => ws.set_error(format!("Could not open file: {err}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn focus_existing_document(
        &mut self,
        doc_id: DocumentId,
        focus_editor: bool,
        caret: Option<PreviewCaret>,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        self.modal.pending_close = None;
        if let Some(existing_pane) = self
            .layout
            .all_pane_ids()
            .into_iter()
            .find(|&pid| self.layout.pane(pid).is_some_and(|p| p.contains(doc_id)))
        {
            self.layout.set_focused_pane(existing_pane);
            // show_preview on a permanent tab dismisses any inactive browse tab.
            if let Some(old) = self
                .layout
                .pane_mut(existing_pane)
                .and_then(|pane| pane.show_preview(doc_id))
                && !self.layout.is_doc_open_anywhere(old)
            {
                self.tabs.close_by_id(old);
                self.editors.remove(&old);
                self.image_viewers.remove(&old);
            }
            self.sync_sidebar_selection_to_active_document();
        } else {
            self.layout.open_in_focused(doc_id);
        }
        self.tabs.select_by_id(doc_id);
        // Opening from Explorer/quick-open must reset tab multi-select so the
        // newly focused tab is the shift-click anchor (not a stale previous tab).
        self.set_single_tab_selection(self.layout.focused_pane(), doc_id);
        self.scroll_active_tab_into_view(self.layout.focused_pane());
        self.reveal_active_document_in_sidebar(cx);

        let should_focus = focus_editor || caret.is_some();
        cx.spawn_in(window, async move |this, cx| {
            let _ = this.update_in(cx, |ws, window, cx| {
                if should_focus {
                    ws.apply_preview_cursor(doc_id, caret, focus_editor, window, cx);
                }
                ws.update_window_title(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn apply_preview_cursor(
        &self,
        id: DocumentId,
        caret: Option<PreviewCaret>,
        focus_editor: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(caret) = caret
            && let Some(slot) = self.editors.get(&id)
        {
            let editor = slot.state.clone();
            let needs_post_layout_clear = editor.update(cx, |ed, cx| {
                crate::file_find::select_chars_centered(
                    ed,
                    caret.position,
                    caret.select_chars,
                    window,
                    cx,
                )
            });
            // Fresh editors have no last_layout yet, so the
            // surround override must survive until layout_cursors
            // paints the centered reveal — then restore default.
            if needs_post_layout_clear {
                cx.spawn_in(window, async move |_, cx| {
                    for _ in 0..3 {
                        cx.background_executor()
                            .timer(Duration::from_millis(32))
                            .await;
                    }
                    let _ = editor.update_in(cx, |ed, window, cx| {
                        ed.set_cursor_surrounding_lines(None, window, cx);
                    });
                })
                .detach();
            }
        }
        if focus_editor {
            self.focus_active_editor(window, cx);
        }
    }

    // --- Multi-pane SplitView & Drag-and-Drop operations ---

    pub(crate) fn focus_pane(
        &mut self,
        pane_id: PaneId,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.layout.set_focused_pane(pane_id) {
            if let Some(doc_id) = self.layout.active_document() {
                self.tabs.select_by_id(doc_id);
            }
            self.sync_sidebar_selection_to_active_document();
            self.reveal_active_document_in_sidebar(cx);
            self.focus_active_editor(window, cx);
            self.update_window_title(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn select_tab_in_pane(
        &mut self,
        pane_id: PaneId,
        doc_id: DocumentId,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.set_single_tab_selection(pane_id, doc_id);
        self.activate_tab_in_pane(pane_id, doc_id, window, cx);
    }

    /// Activates a tab without changing the multi-select set (used by shift+click).
    pub(crate) fn activate_tab_in_pane(
        &mut self,
        pane_id: PaneId,
        doc_id: DocumentId,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.layout.set_focused_pane(pane_id);
        if let Some(pane) = self.layout.pane_mut(pane_id) {
            pane.select_doc(doc_id);
        }
        self.drop_inactive_preview_in_pane(pane_id);
        self.tabs.select_by_id(doc_id);
        self.modal.pending_close = None;
        self.git.active_diff = None;
        // Keep Explorer accent aligned with the open tab so a previous selection
        // cannot leave a second file marked beside the active one.
        self.sync_sidebar_selection_to_active_document();
        self.reveal_active_document_in_sidebar(cx);
        self.scroll_active_tab_into_view(pane_id);
        self.focus_active_editor(window, cx);
        self.update_window_title(window, cx);
        cx.notify();
    }

    pub(crate) fn toggle_split_editor(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.layout.pane_count() > 1 {
            let focused = self.layout.focused_pane();
            self.close_pane(focused, window, cx);
            self.set_info("Split pane closed");
            return;
        }

        let focused = self.layout.focused_pane();
        let active_id = self.active_focused_doc_id();
        let other_doc = self
            .tabs
            .documents()
            .iter()
            .find(|doc| Some(doc.id()) != active_id)
            .map(Document::id);

        if let Some(doc_id) = other_doc {
            self.layout
                .drop_document(focused, doc_id, DropZone::Right, Some(focused));
            self.git.active_diff = None;
            self.focus_active_editor(window, cx);
            self.set_info("Split view opened (drag files or tabs to split)");
        } else {
            self.set_info("Drag a sidebar file or another tab to an edge to split the editor");
        }
        cx.notify();
    }

    pub(crate) fn close_pane(
        &mut self,
        pane_id: PaneId,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.layout.pane_count() <= 1 {
            return;
        }
        let pane_docs: Vec<DocumentId> =
            self.layout.pane(pane_id).map_or_default(|p| p.tabs.clone());

        let preview = self.layout.pane(pane_id).and_then(|p| p.preview);
        if self.layout.close_pane(pane_id) {
            if let Some(id) = preview {
                self.tabs.close_by_id(id);
                self.editors.remove(&id);
                self.image_viewers.remove(&id);
            }
            // Re-home any tabs from the closed pane into the now-focused pane so nothing is lost.
            let target = self.layout.focused_pane();
            for doc_id in pane_docs {
                if !self.layout.is_doc_open_anywhere(doc_id) {
                    self.layout.open_in_pane(target, doc_id);
                }
            }
            if let Some(active) = self.layout.active_document() {
                self.tabs.select_by_id(active);
            }
            self.focus_active_editor(window, cx);
            self.update_window_title(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn handle_tab_drop(
        &mut self,
        target_pane: PaneId,
        zone: DropZone,
        source_pane: PaneId,
        doc_id: DocumentId,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.git.active_diff = None;
        self.layout
            .drop_document(target_pane, doc_id, zone, Some(source_pane));
        self.tabs.select_by_id(doc_id);
        self.set_single_tab_selection(self.layout.focused_pane(), doc_id);
        self.focus_active_editor(window, cx);
        self.update_window_title(window, cx);
        cx.notify();
    }

    // --- Modals (Spotlight Quick Open, Branch Switcher, Settings) ---

    pub(crate) fn activate_open_tab(
        &mut self,
        doc_id: DocumentId,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.tabs.document(doc_id).is_none() {
            return;
        }
        self.agent_fullscreen_open = false;
        self.git.active_diff = None;
        self.modal.pending_close = None;
        if let Some(existing_pane) = self
            .layout
            .all_pane_ids()
            .into_iter()
            .find(|&pid| self.layout.pane(pid).is_some_and(|p| p.contains(doc_id)))
        {
            self.layout.set_focused_pane(existing_pane);
            if let Some(pane) = self.layout.pane_mut(existing_pane) {
                pane.select_doc(doc_id);
            }
            self.drop_inactive_preview_in_pane(existing_pane);
        } else {
            self.layout.open_in_focused(doc_id);
        }
        self.tabs.select_by_id(doc_id);
        self.set_single_tab_selection(self.layout.focused_pane(), doc_id);
        self.sync_sidebar_selection_to_active_document();
        self.reveal_active_document_in_sidebar(cx);
        self.scroll_active_tab_into_view(self.layout.focused_pane());
        self.focus_active_editor(window, cx);
        self.update_window_title(window, cx);
        cx.notify();
    }
    pub(super) fn register_doc_in_focused_pane(
        &mut self,
        doc: Document,
        focus_editor: bool,
        preview: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> DocumentId {
        // GPUI caches decoded images by path; drop any stale asset before the first paint.
        if doc.is_image()
            && let Some(path) = doc.path().map(PathBuf::from)
        {
            super::image_viewer::invalidate_path_image_cache(&path, cx);
        }
        let id = match self.tabs.register_loaded_document(doc) {
            OpenOutcome::Opened(id) => {
                self.attach_editor_for_document(id, focus_editor, window, cx);
                if preview {
                    if let Some(old) = self
                        .layout
                        .pane_mut(self.layout.focused_pane())
                        .and_then(|pane| pane.show_preview(id))
                    {
                        self.tabs.close_by_id(old);
                        self.editors.remove(&old);
                        self.image_viewers.remove(&old);
                    }
                } else {
                    self.layout.open_in_focused(id);
                    self.save_active_project_session(cx);
                }
                id
            }
            OpenOutcome::FocusedExisting(id) => {
                // If already open in a pane, focus that pane; otherwise open in focused pane.
                if let Some(existing_pane) = self
                    .layout
                    .all_pane_ids()
                    .into_iter()
                    .find(|&pid| self.layout.pane(pid).is_some_and(|p| p.contains(id)))
                {
                    self.layout.set_focused_pane(existing_pane);
                    if let Some(old) = self
                        .layout
                        .pane_mut(existing_pane)
                        .and_then(|pane| pane.show_preview(id))
                    {
                        // Switching back to a permanent tab dismissed the browse preview.
                        if !self.layout.is_doc_open_anywhere(old) {
                            self.tabs.close_by_id(old);
                            self.editors.remove(&old);
                            self.image_viewers.remove(&old);
                        }
                        self.sync_sidebar_selection_to_active_document();
                    }
                    if !preview
                        && self
                            .layout
                            .pane_mut(existing_pane)
                            .is_some_and(|pane| pane.pin_preview(id))
                    {
                        self.save_active_project_session(cx);
                    }
                } else {
                    self.layout.open_in_focused(id);
                }
                if focus_editor {
                    self.focus_active_editor(window, cx);
                }
                id
            }
        };
        // Keep tab multi-select / shift-click anchor on the document that just
        // became active (preview and permanent open share this path).
        self.tabs.select_by_id(id);
        self.set_single_tab_selection(self.layout.focused_pane(), id);
        self.sync_sidebar_selection_to_active_document();
        self.reveal_active_document_in_sidebar(cx);
        let focused = self.layout.focused_pane();
        self.scroll_active_tab_into_view(focused);
        id
    }

    pub(super) fn pin_edited_preview(&mut self, id: DocumentId, cx: &mut Context<'_, Self>) {
        if self.layout.all_pane_ids().into_iter().any(|pid| {
            self.layout
                .pane_mut(pid)
                .is_some_and(|pane| pane.pin_preview(id))
        }) {
            self.save_active_project_session(cx);
        }
    }

    pub(super) fn drop_inactive_preview_in_pane(&mut self, pane_id: PaneId) {
        let Some(preview_id) = self
            .layout
            .pane_mut(pane_id)
            .and_then(creso_core::EditorPane::take_inactive_preview)
        else {
            return;
        };
        if !self.layout.is_doc_open_anywhere(preview_id) {
            self.tabs.close_by_id(preview_id);
            self.editors.remove(&preview_id);
            self.image_viewers.remove(&preview_id);
        }
        // Dropping a browse tab should also clear its sidebar selection so ops
        // target the permanent file still open in the editor.
        self.sync_sidebar_selection_to_active_document();
    }

    pub(crate) fn set_image_view_mode(
        &mut self,
        doc_id: DocumentId,
        mode: ImageViewMode,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.image_viewers.entry(doc_id).or_default().mode = mode;
        if mode == ImageViewMode::Code {
            if self.editors.contains_key(&doc_id) {
                self.focus_active_editor(window, cx);
            } else {
                self.attach_editor_for_document(doc_id, true, window, cx);
            }
        } else {
            self.focus_handle.focus(window, cx);
        }
        cx.notify();
    }

    pub(crate) fn zoom_image_in(&mut self, doc_id: DocumentId, cx: &mut Context<'_, Self>) {
        self.image_viewers.entry(doc_id).or_default().zoom_in();
        cx.notify();
    }

    pub(crate) fn zoom_image_out(&mut self, doc_id: DocumentId, cx: &mut Context<'_, Self>) {
        self.image_viewers.entry(doc_id).or_default().zoom_out();
        cx.notify();
    }

    pub(crate) fn adjust_image_zoom(
        &mut self,
        doc_id: DocumentId,
        delta: f32,
        cx: &mut Context<'_, Self>,
    ) {
        self.image_viewers
            .entry(doc_id)
            .or_default()
            .adjust_zoom(delta);
        cx.notify();
    }

    pub(crate) fn reset_image_zoom(&mut self, doc_id: DocumentId, cx: &mut Context<'_, Self>) {
        self.image_viewers.entry(doc_id).or_default().reset_zoom();
        cx.notify();
    }

    pub(crate) fn create_new_tab(
        &mut self,
        language: LanguageId,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let doc_id = self.tabs.new_untitled(language);
        self.modal.pending_close = None;
        self.git.active_diff = None;
        self.attach_editor_for_document(doc_id, true, window, cx);
        self.layout.open_in_focused(doc_id);
        self.tabs.select_by_id(doc_id);
        self.set_single_tab_selection(self.layout.focused_pane(), doc_id);
        self.set_info(format!("New file ({})", language.display_name()));
        self.update_window_title(window, cx);
        cx.notify();
    }

    pub(crate) fn open_demo_tabs(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let demos = [
            ("demo.rs", LanguageId::Rust),
            ("workspace.ts", LanguageId::TypeScript),
            ("ProjectRepository.php", LanguageId::Php),
        ];

        for (name, language) in demos {
            let doc_id = self
                .tabs
                .open_scratch(name, language, language.sample_snippet());
            self.attach_editor_for_document(doc_id, true, window, cx);
            self.layout.open_in_focused(doc_id);
        }

        if let Some(first_id) = self.tabs.documents().first().map(Document::id) {
            self.tabs.select_by_id(first_id);
            let focused = self.layout.focused_pane();
            if let Some(pane) = self.layout.pane_mut(focused) {
                pane.select_doc(first_id);
            }
        }
        self.modal.pending_close = None;
        self.git.active_diff = None;
        self.focus_active_editor(window, cx);
        self.set_info("Opened demo tabs (Rust · TypeScript · PHP) — press ⌘T to find a file");
        self.update_window_title(window, cx);
        cx.notify();
    }

    pub(crate) fn open_paths_async(
        &self,
        paths: Vec<PathBuf>,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        self.open_paths_with_active_async(paths, None, false, window, cx);
    }

    pub(super) fn open_paths_with_active_async(
        &self,
        paths: Vec<PathBuf>,
        active_file: Option<PathBuf>,
        restore_agent_focus: bool,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        let _ = self;
        cx.spawn_in(window, async move |this, cx| {
            let loaded_docs = cx
                .background_executor()
                .spawn(async move {
                    paths
                        .into_iter()
                        .map(|path| {
                            let res = Document::from_file(DocumentId::new(0), path.clone());
                            (path, res)
                        })
                        .collect::<Vec<_>>()
                })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                let mut active_doc_id = None;
                for (path, result) in loaded_docs {
                    match result {
                        Ok(doc) => {
                            let is_target_active = active_file
                                .as_deref()
                                .is_some_and(|target| target == path.as_path());
                            let id = ws.register_doc_in_focused_pane(doc, true, false, window, cx);
                            if is_target_active {
                                active_doc_id = Some(id);
                            }
                        }
                        Err(err) => {
                            error!(?path, ?err, "Failed to load file");
                            ws.set_error(format!("Could not open {}: {err}", path.display()));
                        }
                    }
                }
                if let Some(doc_id) = active_doc_id {
                    ws.activate_open_tab(doc_id, window, cx);
                }
                ws.pending_restore_files.clear();
                ws.pending_restore_active = None;
                ws.modal.pending_close = None;
                if restore_agent_focus {
                    ws.focus_agent_prompt_if_visible(window, cx);
                }
                ws.update_window_title(window, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn save_document(
        &mut self,
        doc_id: DocumentId,
        close_after: bool,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.markdown_previews.contains_key(&doc_id) {
            return;
        }
        if self
            .tabs
            .document(doc_id)
            .is_some_and(|doc| doc.is_image() && !doc.is_svg())
        {
            let _ = close_after;
            return;
        }

        self.sync_editor_to_document(doc_id, cx);
        if self.extensions.has_document(doc_id) {
            self.save_extension_document(doc_id, close_after, window, cx);
            return;
        }
        let Some(doc) = self.tabs.document(doc_id) else {
            return;
        };

        if let Some(target_path) = doc.path().map(PathBuf::from) {
            self.persist_document_async(doc_id, target_path, close_after, window, cx);
        } else {
            self.prompt_save_as(doc_id, close_after, window, cx);
        }
    }

    pub(super) fn prompt_save_as(
        &mut self,
        doc_id: DocumentId,
        close_after: bool,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        if self.markdown_previews.contains_key(&doc_id) {
            return;
        }
        self.sync_editor_to_document(doc_id, cx);
        let Some(doc) = self.tabs.document(doc_id) else {
            return;
        };
        let suggested_name = doc.display_name();
        let initial_dir = doc
            .path()
            .and_then(|p| p.parent())
            .map(PathBuf::from)
            .or_else(|| self.explorer.tree.as_ref().map(|idx| idx.root_path.clone()))
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."));

        let receiver = cx.prompt_for_new_path(&initial_dir, Some(&suggested_name));

        cx.spawn_in(window, async move |this, cx| {
            let target_path = match receiver.await {
                Ok(Ok(Some(path))) => path,
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(err)) => {
                    warn!(?err, "Native save dialog returned an error");
                    let _ = this.update(cx, |ws, cx| {
                        ws.set_error(format!("Save dialog failed: {err}"));
                        cx.notify();
                    });
                    return;
                }
            };

            let _ = this.update_in(cx, |ws, window, cx| {
                if ws.extensions.has_document(doc_id) && ws.saving_docs.contains(&doc_id) {
                    ws.set_error("Wait for the current save to finish");
                    cx.notify();
                    return;
                }
                ws.persist_document_async(doc_id, target_path, close_after, window, cx);
            });
        })
        .detach();
    }

    pub(super) fn persist_document_async(
        &mut self,
        doc_id: DocumentId,
        target_path: PathBuf,
        close_after: bool,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(doc) = self.tabs.document(doc_id) else {
            return;
        };
        if self.saving_docs.contains(&doc_id) {
            self.set_error("Wait for the current save to finish.");
            cx.notify();
            return;
        }
        if let Some(error) = self.worktree_save_block(doc, &target_path, cx) {
            self.set_error(error);
            cx.notify();
            return;
        }
        let normalized_text = doc.text();
        let line_ending = doc.line_ending();
        let encoded_bytes = line_ending.encode(&normalized_text).into_bytes();
        let path_for_io = target_path.clone();
        let config_path = AppConfig::default_config_path();
        self.saving_docs.insert(doc_id);

        cx.spawn_in(window, async move |this, cx| {
            let io_result = cx
                .background_executor()
                .spawn(async move {
                    atomic_write(&path_for_io, &encoded_bytes)?;
                    let reloaded_cfg = if path_for_io == config_path {
                        AppConfig::load(&path_for_io).ok()
                    } else {
                        None
                    };
                    Ok::<Option<AppConfig>, creso_core::CoreError>(reloaded_cfg)
                })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                ws.saving_docs.remove(&doc_id);
                match io_result {
                    Ok(reloaded_cfg) => {
                        ws.sync_editor_to_document(doc_id, cx);
                        ws.git.worktree.stale_docs.remove(&doc_id);
                        ws.extensions.forget_document(doc_id);
                        let display_name = target_path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .map_or_else(|| target_path.display().to_string(), ToOwned::to_owned);

                        let previous_language = ws.tabs.document_mut(doc_id).and_then(|doc| {
                            let path_changed = doc.path() != Some(target_path.as_path());
                            let previous_language = doc.language();
                            if path_changed {
                                doc.rebind_path(target_path.clone());
                            }
                            doc.mark_saved_snapshot(normalized_text, line_ending);
                            path_changed.then_some(previous_language)
                        });
                        if let Some(previous_language) = previous_language {
                            ws.sync_editor_path_settings(doc_id, previous_language, window, cx);
                        }
                        if let Some(cfg) = reloaded_cfg {
                            ws.apply_config_live(cfg, window, cx);
                        }

                        info!(path = %target_path.display(), "Saved document");
                        ws.set_info(format!("Saved: {display_name}"));
                        ws.save_active_project_session(cx);
                        ws.refresh_git_async(window, cx);

                        ws.resave_needed.remove(&doc_id);
                        let has_newer_edits = ws.tabs.document(doc_id).is_some_and(Document::is_dirty);
                        if has_newer_edits && ws.config.autosave && !close_after {
                            ws.save_document(doc_id, false, window, cx);
                            return;
                        }

                        if close_after && !has_newer_edits {
                            ws.force_close_tab(doc_id, window, cx);
                        } else {
                            if close_after {
                                ws.set_info("Saved the earlier revision. The tab still has unsaved changes.");
                            }
                            ws.modal.pending_close = None;
                            ws.update_window_title(window, cx);
                            cx.notify();
                        }
                    }
                    Err(err) => {
                        ws.resave_needed.remove(&doc_id);
                        error!(path = %target_path.display(), ?err, "Atomic save failed");
                        ws.set_error(format!("Save failed: {err}"));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn sync_editor_to_document(&mut self, doc_id: DocumentId, cx: &App) {
        if let Some(slot) = self.editors.get(&doc_id) {
            let current = slot.state.read(cx).value().to_string();
            if let Some(doc) = self.tabs.document_mut(doc_id) {
                doc.sync_content(&current);
            }
        }
    }

    pub(crate) fn request_close_tab_in_pane(
        &mut self,
        pane_id: PaneId,
        doc_id: DocumentId,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.sync_editor_to_document(doc_id, cx);
        let other_pane_holds_doc =
            self.layout.all_pane_ids().into_iter().any(|pid| {
                pid != pane_id && self.layout.pane(pid).is_some_and(|p| p.contains(doc_id))
            });

        if other_pane_holds_doc {
            self.layout.close_doc_in_pane(pane_id, doc_id);
            self.forget_closed_tab_selection(doc_id);
            if let Some(active) = self.layout.active_document() {
                self.tabs.select_by_id(active);
            }
            self.focus_active_editor(window, cx);
            self.update_window_title(window, cx);
            cx.notify();
            if self.modal.pending_close.is_none() {
                self.drain_pending_close_queue(window, cx);
            }
            return;
        }

        let is_dirty = self.tabs.document(doc_id).is_some_and(Document::is_dirty);
        if is_dirty {
            // Instant autosave: save-then-close for disk/extension docs instead of prompting.
            // Disk persist cannot upgrade an in-flight write with close_after; keep the dialog there.
            let autosave_close = self.config.autosave
                && self.tabs.document(doc_id).is_some_and(|doc| {
                    super::autosave::document_is_autosaveable(
                        doc.path().is_some(),
                        self.extensions.has_document(doc_id),
                    )
                });
            let disk_save_in_flight =
                self.saving_docs.contains(&doc_id) && !self.extensions.has_document(doc_id);
            if autosave_close && !disk_save_in_flight {
                self.save_document(doc_id, true, window, cx);
                return;
            }
            self.layout.set_focused_pane(pane_id);
            if let Some(pane) = self.layout.pane_mut(pane_id) {
                pane.select_doc(doc_id);
            }
            self.tabs.select_by_id(doc_id);
            self.git.active_diff = None;
            self.modal.pending_close = Some(doc_id);
            cx.notify();
            return;
        }

        self.force_close_tab(doc_id, window, cx);
    }

    pub(super) fn force_close_tab(
        &mut self,
        doc_id: DocumentId,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(path) = self
            .tabs
            .document(doc_id)
            .filter(|doc| doc.is_image())
            .and_then(|doc| doc.path().map(PathBuf::from))
        {
            super::image_viewer::invalidate_path_image_cache(&path, cx);
        }
        let is_markdown_preview = self.markdown_previews.contains_key(&doc_id);
        self.close_markdown_preview_for_tab(doc_id);
        self.layout.remove_doc_everywhere(doc_id);
        if let Some(closed_doc) = self.tabs.close_by_id(doc_id)
            && !is_markdown_preview
        {
            self.tabs.record_closed_tab(&closed_doc);
        }
        self.extensions.forget_document(doc_id);
        self.editors.remove(&doc_id);
        self.image_viewers.remove(&doc_id);
        self.git.worktree.stale_docs.remove(&doc_id);
        self.saving_docs.remove(&doc_id);
        self.resave_needed.remove(&doc_id);
        self.forget_closed_tab_selection(doc_id);
        if self.modal.pending_close == Some(doc_id) {
            self.modal.pending_close = None;
        }
        if let Some(active) = self.layout.active_document() {
            self.tabs.select_by_id(active);
        }
        self.save_active_project_session(cx);
        self.focus_active_editor(window, cx);
        self.update_window_title(window, cx);
        cx.notify();
        if self.modal.pending_close.is_none() {
            self.drain_pending_close_queue(window, cx);
        }
    }

    /// Reopens the most recently closed file or non-empty untitled tab (`Cmd+Shift+W`).
    pub(crate) fn reopen_closed_tab(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        while let Some(entry) = self.tabs.pop_closed_tab() {
            if let Some(path) = entry.path {
                if !path.exists() {
                    continue;
                }
                self.open_paths_async(vec![path], window, cx);
                return;
            }

            if let Some(content) = entry.content {
                let id = self
                    .tabs
                    .open_scratch(entry.title, entry.language, &content);
                self.attach_editor_for_document(id, true, window, cx);
                self.layout.open_in_focused(id);
                let focused = self.layout.focused_pane();
                self.set_single_tab_selection(focused, id);
                self.scroll_active_tab_into_view(focused);
                self.git.active_diff = None;
                self.agent_fullscreen_open = false;
                self.update_window_title(window, cx);
                cx.notify();
                return;
            }
        }
    }
}
