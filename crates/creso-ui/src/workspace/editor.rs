//! Editor entities, document synchronization, and editor interactions.

use crate::workspace::render_cx::RenderCx;
use std::cell::RefCell;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use creso_core::Rope;
use creso_core::{Document, DocumentId, LanguageId};
use creso_git::{FileBlame, GutterMark, compute_gutter_marks};
use gpui_kit::component::input::{
    EditorState, GutterDecorationCollection, InputEditsEvent, InputEvent, TextDecorationCollection,
};
use gpui_kit::{App, AppContext, Context, Entity, IntoElement as _, Subscription, Window, canvas};

use super::CresoWorkspace;
use super::editor_sync::LineFeedTracker;
use super::selection_occurrences::SelectionOccurrences;

/// Debounce window before running off-thread editor analysis (symbols, Git gutter/blame diffs,
/// and URL link scanning) after a keystroke so rapid typing stays zero-jank on the UI thread.
const EDITOR_ANALYSIS_DEBOUNCE: Duration = Duration::from_millis(100);

struct EditorAnalysisOutput {
    symbols: Vec<creso_projects::SymbolDef>,
    gutter_marks: Option<Vec<GutterMark>>,
    remapped_blame: Option<FileBlame>,
    url_ranges: Vec<Range<usize>>,
}

/// Completion state shared between a new editor and its slot.
pub(super) struct EditorCompletionHooks {
    pub(super) dismiss: crate::completion::CompletionDismissGuard,
    pub(super) snippet_session: crate::snippets::SnippetSessionHandle,
    pub(super) snippets: crate::snippets::SnippetLibraryHandle,
}

/// GPUI editor entity, cached Git HEAD snapshot, and live gutter collection for one document.
pub(crate) struct EditorSlot {
    pub(crate) state: Entity<EditorState>,
    pub(crate) find: Option<crate::file_find::FileFind>,
    /// Why a formatter is running for this editor, if one is.
    pub(super) formatting: Option<super::formatting::FormatTrigger>,
    /// Format-on-save problems already shown for this document.
    pub(super) save_format_notes: super::formatting::SaveFormatNotes,
    pub(super) git_gutter: GutterDecorationCollection,
    pub(crate) url_links: TextDecorationCollection,
    /// Bracket pair colorizer, attached only while the setting is on and the language has one.
    pub(crate) bracket_colors: std::cell::Cell<Option<Rc<crate::bracket_colors::BracketColorizer>>>,
    /// Overview beside the editor; does no work while the minimap is off or hidden.
    pub(crate) minimap: crate::minimap::Minimap,
    pub(super) selection_occurrences: SelectionOccurrences,
    pub(crate) head_text: Option<Arc<str>>,
    pub(crate) git_blame: Option<crate::git_blame::EditorBlameCache>,
    pub(crate) color_previews: Vec<creso_extensions::color_api::ColorMatch>,
    pub(crate) color_preview_task: Option<gpui_kit::Task<()>>,
    pub(super) analysis_task: Option<gpui_kit::Task<()>>,
    /// Symbols from the last background analysis, shared with the Outline panel.
    pub(crate) cached_symbols: Arc<[creso_projects::SymbolDef]>,
    pub(crate) revision: u64,
    pub(super) synced_revision: u64,
    pub(crate) last_url_link_modifier: bool,
    last_observed_selection: Option<Range<usize>>,
    pub(super) pending_change: PendingEditorChange,
    pub(super) line_feeds: LineFeedTracker,
    /// Effective soft-wrap state applied to the editor, cached so the status bar never rescans
    /// the document on render.
    pub(super) soft_wrap: std::cell::Cell<bool>,
    pub(super) completion_dismiss: crate::completion::CompletionDismissGuard,
    /// Placeholder session after a snippet was inserted (shared with the completion hook).
    pub(crate) snippet_session: crate::snippets::SnippetSessionHandle,
    _subscription: Subscription,
    _edits_subscription: Subscription,
    _selection_observe: Subscription,
    _completion_dismiss_observe: Subscription,
}

/// Display flags applied when an editor is built.
#[derive(Clone, Copy)]
pub(super) struct EditorDisplay {
    soft_wrap: bool,
    show_whitespace: bool,
    tab_size: gpui_kit::component::input::TabSize,
}

impl CresoWorkspace {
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
        let syntax_key = self.editor_syntax_key_for_doc(doc);
        // O(1): the editor, the document, and its saved revision share one copy of the text.
        let initial_rope = doc.rope().clone();
        let soft_wrap = self.effective_soft_wrap_for_doc(doc_id);

        let tab_size = self.editor_tab_size(doc_id);
        self.explorer.editorconfig.mark_applied(doc_id, tab_size);
        let dismiss_guard = Rc::new(RefCell::new(creso_core::CompletionDismissState::default()));
        let display = EditorDisplay {
            soft_wrap,
            show_whitespace: self.config.show_whitespace,
            tab_size,
        };
        let snippet_session = crate::snippets::SnippetSessionHandle::default();
        let state = Self::new_editor_state(
            doc_id,
            syntax_key,
            initial_rope.clone(),
            display,
            EditorCompletionHooks {
                dismiss: dismiss_guard.clone(),
                snippet_session: snippet_session.clone(),
                snippets: self.explorer.snippets.clone(),
            },
            window,
            cx,
        );

        let git_gutter = state.update(cx, |editor, cx| {
            editor.create_gutter_decorations_collection(Vec::new(), cx)
        });
        let url_links = state.update(cx, |editor, cx| {
            editor.create_decorations_collection(Vec::new(), cx)
        });

        let selection_occurrences = state.update(cx, SelectionOccurrences::new);

        let subscription = Self::subscribe_editor_changes(doc_id, &state, window, cx);
        let edits_subscription = Self::subscribe_editor_edits(doc_id, &state, cx);
        let selection_observe = Self::observe_editor_selection(doc_id, &state, cx);
        let completion_dismiss_observe =
            Self::observe_completion_dismiss(&state, dismiss_guard.clone(), cx);
        self.init_editor_indent_guides(doc_id, &state, window, cx);

        if focus_editor {
            state.update(cx, |editor, cx| editor.focus(window, cx));
        }

        self.editors.insert(
            doc_id,
            EditorSlot {
                state,
                find: None,
                formatting: None,
                save_format_notes: super::formatting::SaveFormatNotes::default(),
                git_gutter,
                url_links,
                bracket_colors: std::cell::Cell::new(None),
                minimap: crate::minimap::Minimap::default(),
                selection_occurrences,
                head_text: None,
                git_blame: None,
                color_previews: Vec::new(),
                color_preview_task: None,
                analysis_task: None,
                cached_symbols: Arc::from([]),
                revision: 0,
                synced_revision: 0,
                last_url_link_modifier: false,
                last_observed_selection: None,
                pending_change: PendingEditorChange::default(),
                line_feeds: LineFeedTracker::default(),
                soft_wrap: std::cell::Cell::new(soft_wrap),
                completion_dismiss: dismiss_guard,
                snippet_session,
                _subscription: subscription,
                _edits_subscription: edits_subscription,
                _selection_observe: selection_observe,
                _completion_dismiss_observe: completion_dismiss_observe,
            },
        );
        self.sync_bracket_colors(doc_id, cx);
        self.apply_sticky_scroll(doc_id, cx);
        self.schedule_editor_analysis(doc_id, initial_rope, Duration::ZERO, window, cx);
        self.refresh_editor_gutter_async(doc_id, window, cx);
        self.refresh_editor_blame_async(doc_id, window, cx);
        self.refresh_color_previews(doc_id, window, cx);
        self.resolve_editorconfig(doc_id, window, cx);
    }

    fn subscribe_editor_changes(
        doc_id: DocumentId,
        state: &Entity<EditorState>,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) -> Subscription {
        cx.subscribe_in(
            state,
            window,
            move |this, editor_state, event: &InputEvent, window, cx| {
                if !matches!(event, InputEvent::Change) {
                    return;
                }
                let Some(slot) = this.editors.get_mut(&doc_id) else {
                    return;
                };
                if &slot.state == editor_state && slot.pending_change.schedule() {
                    let editor_state = editor_state.clone();
                    cx.defer_in(window, move |this, window, cx| {
                        this.sync_editor_change(doc_id, &editor_state, window, cx);
                    });
                }
            },
        )
    }

    /// Records which text every edit inserted so the next document sync can adopt the editor rope
    /// without scanning the whole buffer for carriage returns.
    fn subscribe_editor_edits(
        doc_id: DocumentId,
        state: &Entity<EditorState>,
        cx: &mut Context<'_, Self>,
    ) -> Subscription {
        cx.subscribe(
            state,
            move |this, editor_state, event: &InputEditsEvent, cx| {
                let Some(slot) = this.editors.get_mut(&doc_id) else {
                    return;
                };
                if slot.state != editor_state {
                    return;
                }
                if let Some(colorizer) = slot.bracket_colors.take() {
                    // An empty list (token-aware undo) does not say what changed: rescan all.
                    let first_line = event
                        .edits()
                        .iter()
                        .map(|(e, _)| e.start_position.row)
                        .min();
                    let text_len = event.edits().last().map_or_else(
                        || editor_state.read(cx).text().len(),
                        |(_, rope)| rope.len(),
                    );
                    colorizer.edited(first_line.unwrap_or(0), text_len);
                    slot.bracket_colors.set(Some(colorizer));
                }
                crate::snippets::apply_session_edits(&slot.snippet_session, event.edits());
                for (edit, rope_after) in event.edits() {
                    slot.line_feeds
                        .record_edit(rope_after, edit.start_byte, edit.new_end_byte);
                    crate::color_preview::shift_color_matches(
                        &mut slot.color_previews,
                        edit.start_byte,
                        edit.old_end_byte,
                        edit.new_end_byte,
                    );
                }
            },
        )
    }

    /// Adopts the editor rope into the document in O(1) (sharing its chunks) and refreshes the
    /// dirty flag. Returns the adopted editor rope for off-thread consumers.
    pub(super) fn adopt_editor_text(&mut self, doc_id: DocumentId, cx: &App) -> Option<Rope> {
        let slot = self.editors.get_mut(&doc_id)?;
        let rope = slot.state.read(cx).text().clone();
        let known_lf_only = slot.line_feeds.known_lf_only();
        let adopted = known_lf_only || !creso_core::rope_contains_cr(&rope);
        slot.line_feeds.finish_sync(adopted);
        if let Some(doc) = self.tabs.document_mut(doc_id) {
            doc.sync_rope(rope.clone(), adopted);
        }
        Some(rope)
    }

    fn observe_editor_selection(
        doc_id: DocumentId,
        state: &Entity<EditorState>,
        cx: &mut Context<'_, Self>,
    ) -> Subscription {
        // Keep selection-occurrence highlights in sync with caret movement. No workspace notify:
        // breadcrumbs and inline blame read the editor while their pane renders (so the pane
        // redraws from the editor's own notification), and the status bar observes the editor.
        cx.observe(state, move |this, editor_state, cx| {
            let current_selection = editor_state.read(cx).selected_range();
            let changed = this.editors.get_mut(&doc_id).is_some_and(|slot| {
                if slot.last_observed_selection.as_ref() == Some(&current_selection) {
                    false
                } else {
                    crate::snippets::end_session_outside(&slot.snippet_session, &current_selection);
                    slot.last_observed_selection = Some(current_selection);
                    true
                }
            });
            if changed {
                this.refresh_selection_occurrences(doc_id, cx);
            }
        })
    }

    fn sync_editor_change(
        &mut self,
        doc_id: DocumentId,
        editor_state: &Entity<EditorState>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(slot) = self.editors.get_mut(&doc_id) else {
            return;
        };
        if &slot.state != editor_state {
            return;
        }
        slot.pending_change.complete();
        slot.revision = slot.revision.wrapping_add(1);
        slot.synced_revision = slot.revision;
        let was_dirty = self.tabs.document(doc_id).is_some_and(Document::is_dirty);
        let was_marked = self.dirty_indicator_shown(doc_id);
        let Some(updated_text) = self.adopt_editor_text(doc_id, cx) else {
            return;
        };
        let is_dirty = self.tabs.document(doc_id).is_some_and(Document::is_dirty);
        let dirty_marker_changed = was_marked != self.dirty_indicator_shown(doc_id);
        let preview_pinned = is_dirty && self.pin_edited_preview(doc_id, cx);
        self.schedule_editor_analysis(doc_id, updated_text, EDITOR_ANALYSIS_DEBOUNCE, window, cx);
        self.refresh_selection_occurrences(doc_id, cx);
        let had_swatches = self.has_color_previews(doc_id);
        self.rescan_color_previews(doc_id, window, cx);
        self.schedule_autosave(doc_id, window, cx);
        // The title (and session snapshot) only depend on the dirty marker, not on the text.
        if was_dirty != is_dirty {
            self.update_window_title(window, cx);
        }
        // Panes redraw from their editor's own notification. Notify the workspace only for what
        // it renders itself: the tab's unsaved marker, a pinned preview tab, a Markdown preview of
        // this document, or swatches dropped because the buffer outgrew the preview limit.
        // Notifying on every keystroke would rebuild every pane and the status bar model. With
        // instant autosave the document turns dirty on every keystroke and clean again when the
        // save lands, but the marker stays hidden, so that alone is no reason to notify.
        let swatches_cleared = had_swatches && !self.has_color_previews(doc_id);
        let markdown_preview_synced = self.sync_markdown_previews_for_source(doc_id, cx);
        if dirty_marker_changed || preview_pinned || swatches_cleared || markdown_preview_synced {
            cx.notify();
        }
    }

    /// Turns a preview tab of `id` into a regular tab. Returns `true` if one was pinned.
    pub(super) fn pin_edited_preview(
        &mut self,
        id: DocumentId,
        cx: &mut Context<'_, Self>,
    ) -> bool {
        let pinned = self.layout.all_pane_ids().into_iter().any(|pid| {
            self.layout
                .pane_mut(pid)
                .is_some_and(|pane| pane.pin_preview(id))
        });
        if pinned {
            self.save_active_project_session(cx);
        }
        pinned
    }

    fn has_color_previews(&self, doc_id: DocumentId) -> bool {
        self.editors
            .get(&doc_id)
            .is_some_and(|slot| !slot.color_previews.is_empty())
    }

    /// Runs symbol extraction, Git gutter/blame diffs, and URL link scanning off the UI thread
    /// using one O(1) rope snapshot, discarding stale results if further edits land.
    ///
    /// The rope is only materialized into a string on the background executor, and only when at
    /// least one analysis is within its size limit, so large files cost nothing per keystroke.
    pub(crate) fn schedule_editor_analysis(
        &mut self,
        doc_id: DocumentId,
        text: Rope,
        delay: Duration,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        let Some(doc) = self.tabs.document(doc_id) else {
            return;
        };
        let path: PathBuf = doc
            .path()
            .map_or_else(|| PathBuf::from("<buffer>"), std::path::Path::to_path_buf);
        let display_name = doc.display_name();
        let language: LanguageId = doc.language();
        let extract_symbols = self.config.symbol_navigation;

        let Some(slot) = self.editors.get_mut(&doc_id) else {
            return;
        };
        let target_revision = slot.revision;
        let head_text = slot.head_text.clone();
        let blame_snapshot = slot
            .git_blame
            .as_ref()
            .map(crate::git_blame::EditorBlameCache::head_snapshot);

        slot.analysis_task = Some(cx.spawn_in(window, async move |this, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            let output = cx
                .background_executor()
                .spawn(async move {
                    let len = text.len();
                    let has_head = head_text.is_some() || blame_snapshot.is_some();
                    let text = if analysis_needs_text(len, extract_symbols, has_head) {
                        text.to_string()
                    } else {
                        String::new()
                    };
                    let symbols = if extract_symbols
                        && len <= creso_core::MAX_SYMBOL_NAVIGATION_BYTES
                    {
                        creso_projects::extract_file_symbols(&path, &display_name, language, &text)
                    } else {
                        Vec::new()
                    };
                    let gutter_marks = head_text.as_deref().map(|head| {
                        if len <= creso_core::MAX_GUTTER_DIFF_BYTES
                            && head.len() <= creso_core::MAX_GUTTER_DIFF_BYTES
                        {
                            compute_gutter_marks(head, &text)
                        } else {
                            Vec::new()
                        }
                    });
                    let remapped_blame = blame_snapshot.and_then(|(blame_head, head_blame)| {
                        (len <= creso_core::MAX_GUTTER_DIFF_BYTES
                            && blame_head.len() <= creso_core::MAX_GUTTER_DIFF_BYTES)
                            .then(|| head_blame.remap_to_text(&blame_head, &text))
                    });
                    let url_ranges = if len <= creso_core::MAX_URL_SCAN_BYTES {
                        creso_core::find_urls_capped(&text, creso_core::MAX_URL_DECORATIONS)
                            .into_iter()
                            .map(|url| url.range)
                            .collect()
                    } else {
                        Vec::new()
                    };
                    EditorAnalysisOutput {
                        symbols,
                        gutter_marks,
                        remapped_blame,
                        url_ranges,
                    }
                })
                .await;

            let _ = this.update(cx, |ws, cx| {
                let Some(slot) = ws.editors.get_mut(&doc_id) else {
                    return;
                };
                if slot.revision != target_revision {
                    return;
                }
                slot.analysis_task = None;
                // Keep the shared list when nothing changed, so the Outline skips its rebuild.
                if *slot.cached_symbols != *output.symbols {
                    slot.cached_symbols = output.symbols.into();
                }
                if let Some(remapped) = output.remapped_blame
                    && let Some(blame) = slot.git_blame.as_mut()
                {
                    blame.apply_remapped(remapped);
                }
                let url_decorations =
                    crate::editor_urls::url_decorations_from_ranges(output.url_ranges, cx);
                if let Some(slot) = ws.editors.get(&doc_id) {
                    slot.url_links.set(url_decorations, cx);
                    if let Some(marks) = output.gutter_marks {
                        Self::apply_editor_gutter_marks(slot, marks, cx);
                    }
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn new_editor_state(
        doc_id: DocumentId,
        syntax_key: &'static str,
        initial_text: Rope,
        display: EditorDisplay,
        hooks: EditorCompletionHooks,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> Entity<EditorState> {
        let workspace = cx.weak_entity();
        let provider = crate::completion::BufferWordProvider::for_document(
            hooks.dismiss,
            doc_id,
            workspace.clone(),
            hooks.snippets,
        );
        let nav_provider =
            crate::symbol_navigation::EditorNavigationProvider::new(doc_id, workspace.clone());
        let show_doc = crate::symbol_navigation::show_document_handler(workspace);
        cx.new(|cx| {
            let mut editor = EditorState::new(window, cx)
                .language(syntax_key)
                .line_number(true)
                .searchable(false)
                .soft_wrap(display.soft_wrap)
                .show_whitespaces(display.show_whitespace)
                .tab_size(display.tab_size)
                .smart_indent(true)
                .default_rope(initial_text);
            editor.lsp_mut().completion_provider = Some(provider);
            editor.lsp_mut().completion_insert_handler =
                Some(crate::snippets::insert_handler(hooks.snippet_session));
            editor.lsp_mut().definition_provider = Some(nav_provider.clone());
            editor.lsp_mut().hover_provider = Some(nav_provider);
            editor.lsp_mut().show_document = Some(show_doc);
            editor
        })
    }

    /// Refreshes underline decorations for every detected URL in the buffer.
    pub(crate) fn refresh_editor_url_links(&self, doc_id: DocumentId, cx: &mut Context<'_, Self>) {
        let Some(slot) = self.editors.get(&doc_id) else {
            return;
        };
        if slot.state.read(cx).text().len() > creso_core::MAX_URL_SCAN_BYTES {
            slot.url_links.clear(cx);
            return;
        }
        let text = slot.state.read(cx).value().to_string();
        let decorations = crate::editor_urls::url_text_decorations(&text, cx);
        slot.url_links.set(decorations, cx);
    }

    /// Hitboxes that switch to a pointing-hand cursor over URLs while Cmd/Ctrl is held.
    pub(crate) fn render_url_link_cursors(
        &self,
        doc_id: DocumentId,
        cx: &RenderCx<'_>,
    ) -> Option<gpui_kit::AnyElement> {
        let slot = self.editors.get(&doc_id)?;
        if slot.url_links.get_ranges(cx).is_empty() {
            return None;
        }
        let workspace = cx.weak_entity();
        Some(
            canvas(
                move |bounds, window, cx| {
                    let Some(entity) = workspace.upgrade() else {
                        return;
                    };
                    let Some(slot) = entity.read(cx).editors.get(&doc_id) else {
                        return;
                    };
                    let ranges = slot.url_links.get_ranges(cx);
                    let editor = slot.state.read(cx);
                    crate::editor_urls::paint_url_link_cursors(editor, &ranges, bounds, window, cx);
                },
                |_, (), _, _| {},
            )
            .into_any_element(),
        )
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
                    ed.text().len(),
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
                ed.text().len(),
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
        // Keep keyboard focus on the first-run wizard so ↑/↓ theme selection keeps working.
        if self.focus_onboarding_if_open(window, cx) {
            return;
        }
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
}

// History replay can queue a Change for every replacement. The deferred update
// sees the final text after the callbacks for that batch have been delivered.
#[derive(Default)]
pub(super) struct PendingEditorChange(bool);

impl PendingEditorChange {
    const fn schedule(&mut self) -> bool {
        !std::mem::replace(&mut self.0, true)
    }

    const fn complete(&mut self) {
        self.0 = false;
    }

    pub(super) const fn is_pending(&self) -> bool {
        self.0
    }
}

/// Returns `true` when at least one off-thread analysis (symbols, Git gutter/blame, URL links)
/// runs for a buffer of `len` bytes, i.e. when the rope must be materialized into a string.
const fn analysis_needs_text(len: usize, extract_symbols: bool, has_head: bool) -> bool {
    (extract_symbols && len <= creso_core::MAX_SYMBOL_NAVIGATION_BYTES)
        || len <= creso_core::MAX_URL_SCAN_BYTES
        || (has_head && len <= creso_core::MAX_GUTTER_DIFF_BYTES)
}

#[cfg(test)]
mod tests {
    use super::{PendingEditorChange, analysis_needs_text};

    #[test]
    fn schedules_one_document_update_for_a_batch_of_change_events() {
        let mut pending = PendingEditorChange::default();
        let updates = (0..500).filter(|_| pending.schedule()).count();
        assert_eq!(updates, 1);

        pending.complete();
        assert!(pending.schedule());
        assert!(!pending.schedule());
    }

    #[test]
    fn large_buffers_skip_materializing_text_for_analysis() {
        assert!(analysis_needs_text(64 * 1024, false, false));
        assert!(analysis_needs_text(
            creso_core::MAX_GUTTER_DIFF_BYTES,
            false,
            true
        ));
        assert!(!analysis_needs_text(
            creso_core::MAX_GUTTER_DIFF_BYTES,
            false,
            false
        ));
        assert!(!analysis_needs_text(30 * 1024 * 1024, true, true));
    }
}
