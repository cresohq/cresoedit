//! Document, pane, preview-tab, and save/open flows.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use creso_core::{
    AppConfig, Document, DocumentId, DropZone, LanguageId, OpenOutcome, PaneId, atomic_write,
};
use gpui_kit::component::input::{EditorState, InputEvent, Position};
use gpui_kit::{App, AppContext, Context, Entity, Subscription, Window};
use tracing::{error, info, warn};

use super::{CresoWorkspace, EditorSlot, ImageViewMode, ImageViewerState};

impl CresoWorkspace {
    pub(crate) fn open_file_at_location(
        &mut self,
        path: PathBuf,
        line_number: usize,
        column: usize,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        let line = u32::try_from(line_number.saturating_sub(1)).unwrap_or(0);
        let column = u32::try_from(column.saturating_sub(1)).unwrap_or(0);
        self.preview_file(path, true, Some(Position::new(line, column)), window, cx);
    }

    pub(crate) fn preview_file(
        &mut self,
        path: PathBuf,
        focus_editor: bool,
        position: Option<Position>,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        self.active_diff = None;
        self.preview_request = self.preview_request.wrapping_add(1);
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
                        if let Some(position) = position
                            && let Some(slot) = ws.editors.get(&id)
                        {
                            let editor = slot.state.clone();
                            let needs_post_layout_clear = editor.update(cx, |ed, cx| {
                                crate::file_find::set_cursor_position_centered(
                                    ed, position, window, cx,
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
                        ws.update_window_title(window, cx);
                    }
                    Err(err) => ws.set_error(format!("Could not open file: {err}")),
                }
                cx.notify();
            });
        })
        .detach();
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
            self.reveal_active_document_in_sidebar();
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
        self.layout.set_focused_pane(pane_id);
        if let Some(pane) = self.layout.pane_mut(pane_id) {
            pane.select_doc(doc_id);
        }
        self.drop_inactive_preview_in_pane(pane_id);
        self.tabs.select_by_id(doc_id);
        self.pending_close = None;
        self.active_diff = None;
        self.reveal_active_document_in_sidebar();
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
            self.active_diff = None;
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
        self.active_diff = None;
        self.layout
            .drop_document(target_pane, doc_id, zone, Some(source_pane));
        self.tabs.select_by_id(doc_id);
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
        self.active_diff = None;
        self.pending_close = None;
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
        self.reveal_active_document_in_sidebar();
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
                    if let Some(pane) = self.layout.pane_mut(existing_pane) {
                        pane.select_doc(id);
                        if !preview && pane.pin_preview(id) {
                            self.save_active_project_session(cx);
                        }
                    }
                    self.drop_inactive_preview_in_pane(existing_pane);
                } else {
                    self.layout.open_in_focused(id);
                }
                self.tabs.select_by_id(id);
                if focus_editor {
                    self.focus_active_editor(window, cx);
                }
                id
            }
        };
        self.reveal_active_document_in_sidebar();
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
    }

    pub(crate) fn image_viewer(&self, doc_id: DocumentId) -> ImageViewerState {
        self.image_viewers.get(&doc_id).copied().unwrap_or_default()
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

    pub(super) fn attach_editor_for_document(
        &mut self,
        doc_id: DocumentId,
        focus_editor: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(doc) = self.tabs.document(doc_id) else {
            return;
        };
        if doc.is_image() && !doc.is_svg() {
            self.image_viewers.entry(doc_id).or_default();
            if focus_editor {
                self.focus_handle.focus(window, cx);
            }
            return;
        }
        if doc.is_svg() {
            self.image_viewers.entry(doc_id).or_default();
        }
        let syntax_key = self.editor_syntax_key(doc.language());
        let initial_text = doc.text();
        let soft_wrap = self.config.effective_soft_wrap(doc.path(), doc.language());

        let dismiss_guard = Rc::new(RefCell::new(creso_core::CompletionDismissState::default()));
        let state = Self::new_editor_state(
            doc_id,
            syntax_key,
            initial_text,
            soft_wrap,
            dismiss_guard.clone(),
            window,
            cx,
        );

        let git_gutter = state.update(cx, |editor, cx| {
            editor.create_gutter_decorations_collection(Vec::new(), cx)
        });
        let url_links = state.update(cx, |editor, cx| {
            let decorations = crate::editor_urls::url_text_decorations(editor.value().as_ref(), cx);
            editor.create_decorations_collection(decorations, cx)
        });

        let subscription = cx.subscribe_in(
            &state,
            window,
            move |this, editor_state, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    let updated = editor_state.read(cx).value().to_string();
                    if let Some(doc) = this.tabs.document_mut(doc_id) {
                        doc.sync_content(&updated);
                        if doc.is_dirty() {
                            this.pin_edited_preview(doc_id, cx);
                        }
                    }
                    this.recompute_editor_gutter_in_memory(doc_id, cx);
                    if let Some(slot) = this.editors.get_mut(&doc_id) {
                        slot.revision = slot.revision.wrapping_add(1);
                    }
                    this.refresh_editor_url_links(doc_id, cx);
                    this.refresh_color_previews(doc_id, window, cx);
                    this.schedule_autosave(doc_id, window, cx);
                    this.update_window_title(window, cx);
                    cx.notify();
                }
            },
        );

        // Keep the status-bar color chip in sync when the caret moves without editing.
        let color_observe = cx.observe(&state, |_, _, cx| {
            cx.notify();
        });
        let completion_dismiss_observe =
            Self::observe_completion_dismiss(&state, dismiss_guard.clone(), cx);

        if focus_editor {
            state.update(cx, |editor, cx| editor.focus(window, cx));
        }

        self.editors.insert(
            doc_id,
            EditorSlot {
                state,
                find: None,
                formatting: false,
                git_gutter,
                url_links,
                head_text: None,
                color_previews: Vec::new(),
                color_preview_task: None,
                revision: 0,
                completion_dismiss: dismiss_guard,
                _subscription: subscription,
                _color_observe: color_observe,
                _completion_dismiss_observe: completion_dismiss_observe,
            },
        );
        self.refresh_editor_gutter_async(doc_id, window, cx);
        self.refresh_color_previews(doc_id, window, cx);
    }

    pub(super) fn new_editor_state(
        doc_id: DocumentId,
        syntax_key: &'static str,
        initial_text: String,
        soft_wrap: bool,
        dismiss_guard: crate::completion::CompletionDismissGuard,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Entity<EditorState> {
        let workspace = cx.weak_entity();
        let provider =
            crate::completion::BufferWordProvider::with_open_tabs(dismiss_guard, move |app| {
                let Some(entity) = workspace.upgrade() else {
                    return Vec::new();
                };
                crate::completion::BufferWordProvider::collect_tab_texts(
                    &entity.read(app).tabs,
                    Some(doc_id),
                )
            });
        let url_provider = crate::editor_urls::BufferUrlProvider::shared();
        cx.new(|cx| {
            let mut editor = EditorState::new(window, cx)
                .language(syntax_key)
                .line_number(true)
                .searchable(false)
                .soft_wrap(soft_wrap)
                .smart_indent(true)
                .default_value(initial_text);
            editor.lsp_mut().completion_provider = Some(provider);
            editor.lsp_mut().definition_provider = Some(url_provider.clone());
            editor.lsp_mut().hover_provider = Some(url_provider);
            editor
        })
    }

    /// Refreshes underline decorations for every detected URL in the buffer.
    pub(crate) fn refresh_editor_url_links(&self, doc_id: DocumentId, cx: &mut Context<'_, Self>) {
        let Some(slot) = self.editors.get(&doc_id) else {
            return;
        };
        let text = slot.state.read(cx).value().to_string();
        let decorations = crate::editor_urls::url_text_decorations(&text, cx);
        slot.url_links.set(decorations, cx);
    }

    /// Opens a buffer URL under the caret when the user Cmd/Ctrl-clicks.
    pub(crate) fn try_open_editor_url_on_modifier_click(
        &self,
        doc_id: DocumentId,
        event: &gpui_kit::MouseDownEvent,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        if event.button != gpui_kit::MouseButton::Left
            || event.click_count != 1
            || !event.modifiers.secondary(cx)
            || event.modifiers.alt
            || !self.editors.contains_key(&doc_id)
        {
            return;
        }
        // After the editor places the caret for this click.
        let workspace = cx.weak_entity();
        window.defer(cx, move |_, cx| {
            _ = workspace.update(cx, |this, cx| {
                let Some(slot) = this.editors.get(&doc_id) else {
                    return;
                };
                let Some(url) = crate::editor_urls::url_under_editor_cursor(slot.state.read(cx))
                else {
                    return;
                };
                tracing::debug!(%url, "opening editor URL");
                cx.open_url(&url);
            });
        });
    }

    /// Closes the completion menu again if it reopens at a caret the user just dismissed.
    pub(super) fn observe_completion_dismiss(
        state: &Entity<EditorState>,
        dismiss_guard: crate::completion::CompletionDismissGuard,
        cx: &mut Context<'_, Self>,
    ) -> Subscription {
        cx.observe(state, move |_, editor, cx| {
            let (open, cursor, text_len) = {
                let ed = editor.read(cx);
                (
                    ed.completion_menu_state().open,
                    ed.cursor(),
                    ed.value().len(),
                )
            };
            if crate::completion::note_completion_menu(&dismiss_guard, open, cursor, text_len)
                == creso_core::CompletionDismissAction::ForceClose
            {
                let _ = Self::force_close_completion_menu(&editor, &dismiss_guard, cx);
            }
        })
    }

    /// Hides the completion popover and remembers the caret so auto-complete stays down.
    ///
    /// Returns `true` when a visible menu was closed. Uses an empty
    /// [`EditorState::present_completion_items`] write so the overlay sync always
    /// bumps its revision — needed when the engine flag and the UI popover desync.
    pub(super) fn force_close_completion_menu(
        editor: &Entity<EditorState>,
        dismiss_guard: &crate::completion::CompletionDismissGuard,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let (open, cursor, text_len) = {
            let ed = editor.read(cx);
            (
                ed.completion_menu_state().open,
                ed.cursor(),
                ed.value().len(),
            )
        };
        if !open {
            return false;
        }
        dismiss_guard
            .borrow_mut()
            .mark_dismissed_at(cursor, text_len);
        editor.update(cx, |editor, cx| {
            let cursor = editor.cursor();
            editor.present_completion_items(cursor, "", Vec::new(), cx);
            editor.dismiss_completion_overlay(cx);
        });
        true
    }

    /// Dismisses the completion menu for `doc_id` when it is open.
    pub(crate) fn dismiss_editor_completions(
        &self,
        doc_id: DocumentId,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let Some(slot) = self.editors.get(&doc_id) else {
            return false;
        };
        let state = slot.state.clone();
        let guard = slot.completion_dismiss.clone();
        Self::force_close_completion_menu(&state, &guard, cx)
    }

    /// Dismisses completions on the focused/active editor, if any.
    pub(super) fn dismiss_active_editor_completions(&self, cx: &mut Context<'_, Self>) -> bool {
        let Some(doc_id) = self.active_focused_doc_id() else {
            return false;
        };
        self.dismiss_editor_completions(doc_id, cx)
    }

    pub(crate) fn focus_active_editor(&self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if let Some(doc_id) = self.active_focused_doc_id()
            && let Some(slot) = self.editors.get(&doc_id)
        {
            slot.state.update(cx, |editor, cx| editor.focus(window, cx));
        } else {
            // Keep workspace focus active when all tabs are closed so global shortcuts (`Cmd+T`,
            // `Cmd+N`, `Cmd+Y`, `Cmd+B`) continue working without clicking in the window.
            self.focus_handle.focus(window, cx);
        }
    }

    pub(crate) fn create_new_tab(
        &mut self,
        language: LanguageId,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let doc_id = self.tabs.new_untitled(language);
        self.pending_close = None;
        self.active_diff = None;
        self.attach_editor_for_document(doc_id, true, window, cx);
        self.layout.open_in_focused(doc_id);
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
        self.pending_close = None;
        self.active_diff = None;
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
                ws.pending_close = None;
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
            .or_else(|| self.project_index.as_ref().map(|idx| idx.root_path.clone()))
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
                        ws.git_worktree.stale_docs.remove(&doc_id);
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
                            ws.pending_close = None;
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
            if let Some(active) = self.layout.active_document() {
                self.tabs.select_by_id(active);
            }
            self.focus_active_editor(window, cx);
            self.update_window_title(window, cx);
            cx.notify();
            return;
        }

        let is_dirty = self.tabs.document(doc_id).is_some_and(Document::is_dirty);
        if is_dirty {
            self.layout.set_focused_pane(pane_id);
            if let Some(pane) = self.layout.pane_mut(pane_id) {
                pane.select_doc(doc_id);
            }
            self.tabs.select_by_id(doc_id);
            self.active_diff = None;
            self.pending_close = Some(doc_id);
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
        self.close_markdown_preview_for_tab(doc_id);
        self.layout.remove_doc_everywhere(doc_id);
        self.tabs.close_by_id(doc_id);
        self.extensions.forget_document(doc_id);
        self.editors.remove(&doc_id);
        self.image_viewers.remove(&doc_id);
        self.git_worktree.stale_docs.remove(&doc_id);
        self.saving_docs.remove(&doc_id);
        self.resave_needed.remove(&doc_id);
        if self.pending_close == Some(doc_id) {
            self.pending_close = None;
        }
        if let Some(active) = self.layout.active_document() {
            self.tabs.select_by_id(active);
        }
        self.save_active_project_session(cx);
        self.focus_active_editor(window, cx);
        self.update_window_title(window, cx);
        cx.notify();
    }
}
