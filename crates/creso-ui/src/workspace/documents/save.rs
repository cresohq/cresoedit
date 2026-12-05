//! Document save, Save-As dialog, atomic background persistence, and editor-to-document sync.

use std::path::PathBuf;

use creso_core::{AppConfig, Document, DocumentId, DocumentTextSnapshot, compute_minimal_edit};
use gpui_kit::{App, Context, Window};
use tracing::{error, info, warn};

use crate::workspace::CresoWorkspace;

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
            || self.saving_docs.contains(&doc_id);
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

    pub(in crate::workspace) fn persist_document_async(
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
        let path_for_io = target_path.clone();
        let config_path = AppConfig::default_config_path();
        self.saving_docs.insert(doc_id);

        cx.spawn_in(window, async move |this, cx| {
            let io_result = cx
                .background_executor()
                .spawn(
                    #[expect(
                        clippy::disallowed_methods,
                        reason = "runs on the background executor"
                    )]
                    async move {
                        snapshot.save_to(&path_for_io, line_ending)?;
                        let saved_stamp = std::fs::metadata(&path_for_io)
                            .ok()
                            .and_then(|meta| Some((meta.len(), meta.modified().ok()?)));
                        let reloaded_cfg = (path_for_io == config_path)
                            .then(|| AppConfig::load(&path_for_io).ok())
                            .flatten();
                        Ok::<_, creso_core::CoreError>((snapshot, saved_stamp, reloaded_cfg))
                    },
                )
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                ws.saving_docs.remove(&doc_id);
                match io_result {
                    Ok((snapshot, saved_stamp, reloaded_cfg)) => {
                        ws.complete_document_save(
                            doc_id,
                            &target_path,
                            snapshot,
                            line_ending,
                            saved_stamp,
                            reloaded_cfg,
                            close_after,
                            window,
                            cx,
                        );
                    }
                    Err(err) => {
                        ws.resave_needed.remove(&doc_id);
                        ws.take_save_format_note(doc_id);
                        error!(path = %target_path.display(), ?err, "Atomic save failed");
                        ws.set_error(format!("Save failed: {err}"));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Completes an async atomic save with its computed snapshot, disk stamp, and optional reloaded config"
    )]
    fn complete_document_save(
        &mut self,
        doc_id: DocumentId,
        target_path: &std::path::Path,
        snapshot: DocumentTextSnapshot,
        line_ending: creso_core::LineEnding,
        saved_stamp: Option<(u64, std::time::SystemTime)>,
        reloaded_cfg: Option<AppConfig>,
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
                .insert(target_path.to_path_buf(), stamp);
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

        let previous_language = self.tabs.document_mut(doc_id).and_then(|doc| {
            let path_changed = doc.path() != Some(target_path);
            let previous_language = doc.language();
            if path_changed {
                doc.rebind_path(target_path.to_path_buf());
            }
            doc.mark_saved_snapshot(snapshot, line_ending);
            path_changed.then_some(previous_language)
        });
        let path_changed = previous_language.is_some();
        if let Some(previous_language) = previous_language {
            self.sync_editor_path_settings(doc_id, previous_language, window, cx);
            self.refresh_color_previews(doc_id, window, cx);
            self.save_active_project_session(cx);
        }
        let config_reloaded = reloaded_cfg.is_some();
        if let Some(cfg) = reloaded_cfg {
            self.apply_config_live(cfg, window, cx);
        }

        info!(path = %target_path.display(), "Saved document");
        let note = self.take_save_format_note(doc_id);
        self.set_info(crate::workspace::formatting::saved_message(
            &display_name,
            note.as_ref(),
        ));
        if self.git_repo_for_file_path(target_path).is_some() {
            self.refresh_git_async(window, cx);
        }

        self.resave_needed.remove(&doc_id);
        let has_newer_edits = self.tabs.document(doc_id).is_some_and(Document::is_dirty);
        if has_newer_edits && self.config.autosave && !close_after {
            self.save_document(doc_id, false, window, cx);
            return;
        }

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
                || config_reloaded
                || stale_cleared
                || close_prompt;
            self.update_window_title(window, cx);
            if redraw {
                cx.notify();
            }
        }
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
}
