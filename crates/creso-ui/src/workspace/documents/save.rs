//! Document save, Save-As dialog, atomic background persistence, and editor-to-document sync,
//! plus the workspace side of PDF tabs (their view, saving, and events).

use std::path::{Path, PathBuf};

use creso_core::hex::HexSaveTarget;
use creso_core::{
    AppConfig, ConfigNotice, CoreError, DiskStamp, Document, DocumentId, DocumentTextSnapshot,
    ImageToolbarPosition, LoadedConfig, ReadOnlyPolicy, TextEncoding, compute_minimal_edit,
};
use creso_extensions::paged_api::SaveTarget;
use creso_workbook::SaveTarget as WorkbookSaveTarget;
use gpui_kit::{
    AnyElement, App, Context, Entity, Focusable as _, IntoElement as _, PromptLevel,
    StyleRefinement, Styled as _, Window,
};
use tracing::{error, info, warn};

mod targets;

use targets::{expected_disk_stamp, pdf_save_as_target};

use crate::workspace::git_worktree::CHANGED_ON_DISK_MESSAGE;
use crate::workspace::pdf_view::{PdfView, PdfViewEvent};
use crate::workspace::render_cx::RenderCx;
use crate::workspace::table_view::workbook;
use crate::workspace::{CresoWorkspace, hex_view};

impl CresoWorkspace {
    pub(in crate::workspace) fn save_document(
        &mut self,
        doc_id: DocumentId,
        close_after: bool,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.markdown_previews.contains_key(&doc_id) {
            return;
        }
        let Some(doc) = self.tabs.document(doc_id) else {
            return;
        };
        if doc.is_pdf() {
            self.save_pdf(doc_id, SaveTarget::InPlace, close_after, cx);
            return;
        }
        if doc.is_hex() {
            let target = HexSaveTarget::InPlace { overwrite: false };
            hex_view::save(self, doc_id, target, close_after, cx);
            return;
        }
        if doc.is_workbook() {
            let target = WorkbookSaveTarget::InPlace { overwrite: false };
            workbook::save(self, doc_id, target, close_after, cx);
            return;
        }
        // Raster images and videos have no text to write: saving would empty the file.
        if doc.is_viewer_only() {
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

    /// Last step of an explicit save (Cmd+S, Save & Close), after Format on save: trims trailing
    /// whitespace and fixes the final newline as one undo step when `.editorconfig` asks for it,
    /// then saves.
    ///
    /// Instant autosave skips these edits: they would remove the space just typed and come back
    /// right after an undo.
    pub(in crate::workspace) fn save_with_editorconfig_rules(
        &mut self,
        doc_id: DocumentId,
        close_after: bool,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        // A running transform saves when it finishes; remember a close request for it.
        if self
            .explorer
            .editorconfig
            .join_transform(doc_id, close_after)
        {
            return;
        }
        let editorconfig = &self.explorer.editorconfig;
        let transforms = editorconfig.save_transforms(self.config.editorconfig, doc_id);
        let editor = self.editors.get(&doc_id).map(|slot| slot.state.clone());
        // Documents that cannot be saved right now get the regular save and its message.
        let plain = self.extensions.has_document(doc_id)
            || self.markdown_previews.contains_key(&doc_id)
            || self.saves.running.contains(&doc_id);
        let (Some(transforms), Some(editor), false) = (transforms, editor, plain) else {
            self.save_document(doc_id, close_after, window, cx);
            return;
        };
        let snapshot = editor.read(cx).text().clone();
        self.explorer
            .editorconfig
            .begin_transform(doc_id, close_after);
        cx.spawn_in(window, async move |this, cx| {
            let (snapshot, edit) = cx
                .background_executor()
                .spawn(async move {
                    let source = snapshot.to_string();
                    let edit = compute_minimal_edit(&source, &transforms.apply(&source));
                    (snapshot, edit)
                })
                .await;
            let _ = this.update_in(cx, |ws, window, cx| {
                let close_after = ws.explorer.editorconfig.finish_transform(doc_id);
                let unchanged = ws.editors.get(&doc_id).is_some_and(|slot| {
                    slot.state == editor && slot.state.read(cx).text() == &snapshot
                });
                if !unchanged {
                    // Edited while computing: run the rules again on the current text.
                    ws.save_with_editorconfig_rules(doc_id, close_after, window, cx);
                    return;
                }
                if let Some(edit) = edit {
                    editor.update(cx, |editor, cx| {
                        crate::workspace::formatting::replace_preserving_selection(
                            editor, edit, window, cx,
                        );
                    });
                    // The editor's change event arrives after this update; make the save below
                    // adopt the edited text instead of writing the previous revision.
                    if let Some(slot) = ws.editors.get_mut(&doc_id) {
                        slot.revision = slot.revision.wrapping_add(1);
                    }
                }
                ws.save_document(doc_id, close_after, window, cx);
            });
        })
        .detach();
    }

    pub(in crate::workspace) fn prompt_save_as(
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
        // A video has no text buffer: Save As would write an empty file.
        let Some(doc) = self.tabs.document(doc_id).filter(|doc| !doc.is_video()) else {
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
                if ws.tabs.document(doc_id).is_some_and(Document::is_pdf) {
                    let target = pdf_save_as_target(target_path);
                    ws.save_pdf(doc_id, target, close_after, cx);
                    return;
                }
                if ws.tabs.document(doc_id).is_some_and(Document::is_hex) {
                    let target = HexSaveTarget::SaveAs(target_path);
                    hex_view::save(ws, doc_id, target, close_after, cx);
                    return;
                }
                if let Some(path) = ws
                    .tabs
                    .document(doc_id)
                    .filter(|doc| doc.is_workbook())
                    .and_then(|doc| doc.path().map(PathBuf::from))
                {
                    let target = workbook::save_as_target(target_path, &path);
                    workbook::save(ws, doc_id, target, close_after, cx);
                    return;
                }
                if ws.extensions.has_document(doc_id) && ws.saves.running.contains(&doc_id) {
                    ws.set_error("Wait for the current save to finish");
                    cx.notify();
                    return;
                }
                ws.persist_document_async(doc_id, target_path, close_after, window, cx);
            });
        })
        .detach();
    }

    pub(in crate::workspace) fn persist_document_async(
        &mut self,
        doc_id: DocumentId,
        target_path: PathBuf,
        close_after: bool,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.persist_document_in(doc_id, target_path, close_after, None, window, cx);
    }

    /// Writes the document to `target_path` in `encoding` (Save with Encoding) or, for `None`,
    /// in the encoding it was opened with. The tab takes the encoding once the write succeeded.
    pub(in crate::workspace) fn persist_document_in(
        &mut self,
        doc_id: DocumentId,
        target_path: PathBuf,
        close_after: bool,
        encoding: Option<TextEncoding>,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(doc) = self.tabs.document(doc_id) else {
            return;
        };
        if self.saves.running.contains(&doc_id) {
            self.set_error("Wait for the current save to finish.");
            cx.notify();
            return;
        }
        if let Some(error) = self.worktree_save_block(doc, &target_path, cx) {
            self.set_error(error);
            cx.notify();
            return;
        }
        // Save As keeps the line ending: the properties were resolved for the old path.
        let same_path = doc.path() == Some(target_path.as_path());
        let editorconfig = &self.explorer.editorconfig;
        if let Some(line_ending) = editorconfig.line_ending(self.config.editorconfig, doc_id)
            && same_path
            && let Some(doc) = self.tabs.document_mut(doc_id)
        {
            doc.set_line_ending(line_ending);
        }
        let Some(doc) = self.tabs.document(doc_id) else {
            return;
        };
        let snapshot = doc.text_snapshot();
        let line_ending = doc.line_ending();
        let requested_encoding = encoding;
        let encoding = encoding.unwrap_or_else(|| doc.encoding());
        let read_only = self.saves.read_only.policy(doc_id, &target_path);
        let path_for_io = target_path.clone();
        let config_path = AppConfig::default_config_path();
        let expected_stamp = expected_disk_stamp(doc, &target_path, &config_path);
        self.saves.running.insert(doc_id);

        cx.spawn_in(window, async move |this, cx| {
            let io_result = cx
                .background_executor()
                .spawn(
                    #[expect(
                        clippy::disallowed_methods,
                        reason = "runs on the background executor"
                    )]
                    async move {
                        creso_core::ensure_unchanged_on_disk(&path_for_io, expected_stamp)?;
                        snapshot.save_to(&path_for_io, line_ending, encoding, read_only)?;
                        let saved_stamp = DiskStamp::read(&path_for_io);
                        let reloaded_cfg =
                            (path_for_io == config_path).then(|| AppConfig::reload(&path_for_io));
                        // Resolved here so tab lookups compare stored paths on the UI thread.
                        let canonical = path_for_io.canonicalize().ok();
                        Ok::<_, CoreError>((snapshot, saved_stamp, reloaded_cfg, canonical))
                    },
                )
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                ws.saves.running.remove(&doc_id);
                match io_result {
                    Ok((snapshot, saved_stamp, reloaded_cfg, canonical)) => {
                        ws.complete_document_save(
                            doc_id,
                            &target_path,
                            snapshot,
                            (line_ending, encoding),
                            saved_stamp,
                            reloaded_cfg,
                            close_after,
                            window,
                            cx,
                        );
                        if let Some(doc) = ws.tabs.document_mut(doc_id)
                            && doc.path() == Some(target_path.as_path())
                        {
                            doc.set_canonical_path(canonical);
                        }
                    }
                    Err(CoreError::ReadOnly { .. }) => {
                        ws.ask_overwrite_read_only(
                            doc_id,
                            target_path,
                            close_after,
                            requested_encoding,
                            window,
                            cx,
                        );
                    }
                    Err(err) => ws.document_save_failed(doc_id, &target_path, &err, read_only, cx),
                }
            });
        })
        .detach();
    }

    /// Reports a failed save of `doc_id` to `target_path` (read-only files ask first instead).
    ///
    /// When another program wrote the file since the tab loaded or last saved it, the tab is
    /// marked as changed on disk: later saves are blocked up front, and the next disk reload
    /// clears the mark for a clean tab.
    fn document_save_failed(
        &mut self,
        doc_id: DocumentId,
        target_path: &Path,
        err: &CoreError,
        read_only: ReadOnlyPolicy,
        cx: &mut Context<'_, Self>,
    ) {
        if read_only == ReadOnlyPolicy::Overwrite {
            self.saves.read_only.overwrite_failed(doc_id);
        }
        self.saves.resave_needed.remove(&doc_id);
        self.take_save_format_note(doc_id);
        if matches!(err, CoreError::ChangedOnDisk { .. }) {
            self.git.worktree.stale_docs.insert(doc_id);
            self.set_error(CHANGED_ON_DISK_MESSAGE);
        } else {
            error!(path = %target_path.display(), ?err, "Atomic save failed");
            self.set_error(format!("Save failed: {err}"));
        }
        self.note_unsaved_change(doc_id, cx);
        cx.notify();
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Completes an async atomic save with its computed snapshot, format, disk stamp, and optional reloaded config"
    )]
    fn complete_document_save(
        &mut self,
        doc_id: DocumentId,
        target_path: &std::path::Path,
        snapshot: DocumentTextSnapshot,
        (line_ending, encoding): (creso_core::LineEnding, TextEncoding),
        saved_stamp: Option<DiskStamp>,
        reloaded_cfg: Option<Result<LoadedConfig, ConfigNotice>>,
        close_after: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let marked_before = self.dirty_indicator_shown(doc_id);
        let notice_before = self.status.notice.clone();
        if let Some(stamp) = saved_stamp {
            if self.explorer.recent_save_stamps.len() >= 64 {
                self.explorer.recent_save_stamps.clear();
            }
            self.explorer
                .recent_save_stamps
                .insert(target_path.to_path_buf(), stamp.into());
        }
        self.sync_editor_to_document(doc_id, cx);
        self.explorer
            .snippets
            .borrow_mut()
            .invalidate_for_paths([target_path]);
        let stale_cleared = self.git.worktree.stale_docs.remove(&doc_id);
        self.extensions.forget_document(doc_id);
        let display_name = target_path
            .file_name()
            .and_then(|n| n.to_str())
            .map_or_else(|| target_path.display().to_string(), ToOwned::to_owned);

        let encoding_changed = self
            .tabs
            .document(doc_id)
            .is_some_and(|doc| doc.encoding() != encoding);
        let previous_language = self.tabs.document_mut(doc_id).and_then(|doc| {
            let path_changed = doc.path() != Some(target_path);
            let previous_language = doc.language();
            if path_changed {
                doc.rebind_path(target_path.to_path_buf());
            }
            doc.mark_saved_snapshot(snapshot, line_ending, encoding);
            doc.set_disk_stamp(saved_stamp);
            path_changed.then_some(previous_language)
        });
        let path_changed = previous_language.is_some();
        if let Some(previous_language) = previous_language {
            self.sync_editor_path_settings(doc_id, previous_language, window, cx);
            self.refresh_color_previews(doc_id, window, cx);
            self.save_active_project_session(cx);
            // Save As gave an untitled tab a file to watch.
            crate::workspace::projectless_probe::ensure_started(self, window, cx);
        }
        let (config_reloaded, config_notice) = match reloaded_cfg {
            Some(Ok(loaded)) => {
                self.apply_config_live(loaded.config, window, cx);
                (true, loaded.notice)
            }
            Some(Err(notice)) => (false, Some(notice)),
            None => (false, None),
        };

        info!(path = %target_path.display(), "Saved document");
        let note = self.take_save_format_note(doc_id);
        self.set_format_info(crate::workspace::formatting::saved_message(
            &display_name,
            note.as_ref(),
        ));
        if let Some(notice) = config_notice {
            self.set_error(notice.message());
        }
        if self.git_repo_for_file_path(target_path).is_some() {
            self.refresh_git_async(window, cx);
        }
        crate::workspace::extensions::views::extension_views_saved(self, target_path, cx);

        self.saves.resave_needed.remove(&doc_id);
        let has_newer_edits = self.tabs.document(doc_id).is_some_and(Document::is_dirty);
        if has_newer_edits && self.config.autosave && !close_after {
            self.save_document(doc_id, false, window, cx);
            self.note_unsaved_change(doc_id, cx);
            return;
        }
        self.note_unsaved_change(doc_id, cx);

        if close_after && !has_newer_edits {
            self.force_close_tab(doc_id, window, cx);
        } else {
            if close_after {
                self.set_info("Saved the earlier revision. The tab still has unsaved changes.");
            }
            // Notify only for what the workspace or its synced views (status bar, sidebar) show.
            // Instant autosave saves after every keystroke; such a save leaves the unsaved dot
            // hidden and repeats the notice, and notifying would rebuild every editor pane.
            let close_prompt = self.modal.pending_close.take().is_some() || close_after;
            let redraw = marked_before != self.dirty_indicator_shown(doc_id)
                || notice_before != self.status.notice
                || path_changed
                || encoding_changed
                || config_reloaded
                || stale_cleared
                || close_prompt;
            self.update_window_title(window, cx);
            if redraw {
                cx.notify();
            }
        }
    }

    /// A save of `doc_id` to `path` found the file read-only: asks whether to overwrite it and
    /// saves again with the same `close_after` and `encoding` if so.
    pub(in crate::workspace) fn ask_overwrite_read_only(
        &mut self,
        doc_id: DocumentId,
        path: PathBuf,
        close_after: bool,
        encoding: Option<TextEncoding>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.saves.resave_needed.remove(&doc_id);
        self.note_unsaved_change(doc_id, cx);
        if !self.saves.read_only.begin_asking(doc_id, close_after) {
            // The open question answers for this save too.
            self.take_save_format_note(doc_id);
            return;
        }
        let detail = path.display().to_string();
        let answer = window.prompt(
            PromptLevel::Warning,
            super::read_only::QUESTION,
            Some(&detail),
            &["Cancel", "Overwrite"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let overwrite = matches!(answer.await, Ok(1));
            let _ = this.update_in(cx, |ws, window, cx| {
                if ws.tabs.document(doc_id).is_none() {
                    return;
                }
                let close_after = ws.saves.read_only.answer(doc_id, path.clone(), overwrite);
                if overwrite {
                    ws.persist_document_in(doc_id, path, close_after, encoding, window, cx);
                    return;
                }
                ws.take_save_format_note(doc_id);
                let name = path.file_name().map_or_else(
                    || path.display().to_string(),
                    |name| name.to_string_lossy().into_owned(),
                );
                ws.set_error(format!("Not saved: {name} is read-only."));
                // Autosave no longer covers the tab, so its unsaved dot shows.
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::workspace) fn sync_editor_to_document(&mut self, doc_id: DocumentId, cx: &App) {
        let Some(slot) = self.editors.get_mut(&doc_id) else {
            return;
        };
        if slot.synced_revision == slot.revision && !slot.pending_change.is_pending() {
            return;
        }
        slot.synced_revision = slot.revision;
        self.adopt_editor_text(doc_id, cx);
    }

    /// Creates the PDF tab's view (no process starts until it is drawn).
    pub(in crate::workspace) fn attach_pdf_view(
        &mut self,
        doc_id: DocumentId,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(path) = self
            .tabs
            .document(doc_id)
            .and_then(|doc| doc.path().map(PathBuf::from))
        else {
            return;
        };
        let at_bottom = self.config.image_toolbar_position == ImageToolbarPosition::Bottom;
        let view = self
            .extensions
            .pdf
            .ensure(doc_id, path, at_bottom, window, cx);
        if focus {
            let handle = view.read(cx).focus_handle(cx);
            handle.focus(window, cx);
        }
    }

    /// The PDF tab's own view, reused between frames unless it changed.
    pub(crate) fn render_pdf_document(&self, doc_id: DocumentId, _cx: &RenderCx<'_>) -> AnyElement {
        self.extensions.pdf.view(doc_id).map_or_else(
            || gpui_kit::div().into_any_element(),
            |view| {
                view.clone()
                    .cached(StyleRefinement::default().size_full())
                    .into_any_element()
            },
        )
    }

    /// The view of a PDF tab.
    pub(crate) fn pdf_view(&self, doc_id: DocumentId) -> Option<&Entity<PdfView>> {
        self.extensions.pdf.view(doc_id)
    }

    /// Hands the current PDF extension (or its absence) to every PDF tab.
    pub(in crate::workspace) fn sync_pdf_tool(&mut self, cx: &mut gpui_kit::App) {
        let tool = self.extensions.pdf_tool();
        self.extensions.pdf.set_tool(tool.as_ref(), cx);
        hex_view::sync_extension(self, cx);
    }

    /// Moves the PDF tabs' toolbar to the edge the image previews use.
    pub(in crate::workspace) fn sync_pdf_toolbar(&self, cx: &mut gpui_kit::App) {
        let at_bottom = self.config.image_toolbar_position == ImageToolbarPosition::Bottom;
        self.extensions.pdf.set_toolbar_at_bottom(at_bottom, cx);
    }

    /// Saves a PDF tab in place or as a copy.
    pub(in crate::workspace) fn save_pdf(
        &self,
        doc_id: DocumentId,
        target: SaveTarget,
        close_after: bool,
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(view) = self.extensions.pdf.view(doc_id) {
            view.update(cx, |view, cx| view.save(target, close_after, cx));
        }
    }

    pub(in crate::workspace) fn on_pdf_event(
        &mut self,
        doc_id: DocumentId,
        event: PdfViewEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        match event {
            PdfViewEvent::DirtyChanged(dirty) => {
                if let Some(doc) = self.tabs.document_mut(doc_id) {
                    doc.set_viewer_dirty(dirty);
                }
                if dirty {
                    self.pin_edited_preview(doc_id, cx);
                }
                self.update_window_title(window, cx);
                cx.notify();
            }
            PdfViewEvent::Saved {
                path,
                stamp,
                close_after,
            } => self.finish_viewer_save(doc_id, &path, stamp, close_after, window, cx),
            PdfViewEvent::SaveFailed(message) => {
                self.set_error(format!("Save failed: {message}"));
                cx.notify();
            }
            PdfViewEvent::OpenExtensions => {
                self.open_filtered_extensions("pdf viewer", window, cx);
            }
            PdfViewEvent::RequestSaveAs => self.prompt_save_as(doc_id, false, window, cx),
        }
    }

    /// Records a saved PDF or hex tab: its new path, clean state, and the save stamp.
    pub(in crate::workspace) fn finish_viewer_save(
        &mut self,
        doc_id: DocumentId,
        path: &std::path::Path,
        stamp: Option<(u64, std::time::SystemTime)>,
        close_after: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if let Some(stamp) = stamp {
            if self.explorer.recent_save_stamps.len() >= 64 {
                self.explorer.recent_save_stamps.clear();
            }
            self.explorer
                .recent_save_stamps
                .insert(path.to_path_buf(), stamp);
        }
        let mut path_changed = false;
        if let Some(doc) = self.tabs.document_mut(doc_id) {
            path_changed = doc.path() != Some(path);
            if path_changed {
                doc.rebind_path(path.to_path_buf());
            }
            doc.set_viewer_dirty(false);
        }
        let name = path.file_name().map_or_else(
            || path.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        );
        self.set_info(format!("Saved: {name}"));
        if path_changed {
            self.save_active_project_session(cx);
        }
        if self.git_repo_for_file_path(path).is_some() {
            self.refresh_git_async(window, cx);
        }
        if close_after {
            self.force_close_tab(doc_id, window, cx);
            return;
        }
        self.modal.pending_close = None;
        self.update_window_title(window, cx);
        cx.notify();
    }
}
