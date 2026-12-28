use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use super::super::{ExplorerPrompt, ExplorerPromptKind, SidebarUndoOp};
use super::batch::{delete_entries_batch, duplicate_entries_batch, import_entries_batch};
use super::delete_guard::{DeleteBaseline, deleted_message, unsaved_under};
use super::selection::drop_lands_in_dragged_entry;
use super::{CresoWorkspace, inline_prompt_placement};
use crate::actions::SidebarDuplicateSelected;
use crate::workspace::unsaved::plan::LeaveReason;
use creso_core::{Document, DocumentId, DropZone, OpenOutcome, PaneId};
use creso_kit::component::input::{InputEvent, InputState};
use creso_kit::{AppContext, Context, Window};
use creso_projects::{create_directory, create_file, move_entry_into_dir, rename_entry};
use tracing::error;

/// Computes the byte length of the filename stem (before the last `.` extension) so inline rename
/// pre-selects the stem cleanly like macOS Finder.
pub(super) fn rename_stem_byte_len(name: &str, is_dir: bool) -> usize {
    if is_dir {
        return name.len();
    }
    match name.rfind('.') {
        Some(idx) if idx > 0 => idx,
        _ => name.len(),
    }
}

/// What a sidebar move did: the entries moved (old and new path), and the error that stopped it.
#[derive(Default)]
struct SidebarMoveOutcome {
    moved: Vec<(PathBuf, PathBuf)>,
    error: Option<creso_projects::ProjectError>,
}

impl CresoWorkspace {
    pub(crate) fn handle_sidebar_files_drop(
        &self,
        target_pane: PaneId,
        zone: DropZone,
        paths: Vec<PathBuf>,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        let file_paths: Vec<PathBuf> = paths
            .into_iter()
            .filter(|path| !self.explorer_path_is_dir(path))
            .collect();
        if file_paths.is_empty() {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            let loaded_docs = cx
                .background_executor()
                .spawn(async move {
                    file_paths
                        .into_iter()
                        .map(|path| {
                            let res = Document::from_file(DocumentId::new(0), path.clone());
                            (path, res)
                        })
                        .collect::<Vec<_>>()
                })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                let mut current_target = target_pane;
                let mut current_zone = zone;
                let mut opened_any = false;

                for (path, result) in loaded_docs {
                    match result {
                        Ok(doc) => {
                            let doc_id = match ws.tabs.register_loaded_document(doc) {
                                OpenOutcome::Opened(id) => {
                                    ws.attach_editor_for_document(id, true, window, cx);
                                    id
                                }
                                OpenOutcome::FocusedExisting(id) => id,
                            };

                            // If this document is already open in another pane, move it so the same
                            // EditorState entity is never mounted twice simultaneously.
                            let existing_pane = ws.layout.all_pane_ids().into_iter().find(|&pid| {
                                ws.layout.pane(pid).is_some_and(|p| p.contains(doc_id))
                            });

                            let dest_pane = ws.layout.drop_document(
                                current_target,
                                doc_id,
                                current_zone,
                                existing_pane,
                            );
                            current_target = dest_pane;
                            current_zone = DropZone::Center;
                            ws.tabs.select_by_id(doc_id);
                            ws.set_single_tab_selection(dest_pane, doc_id);
                            opened_any = true;
                        }
                        // A PDF or other binary file opens in an extension editor (or shows the hint).
                        Err(err)
                            if crate::workspace::custom_editor::binary::open_binary_file(
                                ws,
                                &path,
                                &err,
                                crate::workspace::custom_editor::workspace::Load::OPEN,
                                window,
                                cx,
                            ) => {}
                        Err(err) => {
                            error!(?path, ?err, "Failed to open dropped sidebar file");
                            ws.set_error(tr!(
                                "explorer.crud.could_not_open",
                                path = path.display(),
                                err
                            ));
                        }
                    }
                }

                if opened_any {
                    ws.git.clear_active_diff();
                    ws.reveal_active_document_in_sidebar(cx);
                    ws.save_active_project_session(cx);
                    ws.focus_active_editor(window, cx);
                    ws.update_window_title(window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn import_external_paths_into_dir(
        &self,
        sources: Vec<PathBuf>,
        target_dir: PathBuf,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        if sources.is_empty() || drop_lands_in_dragged_entry(&sources, &target_dir) {
            return;
        }
        let Some(root) = self.explorer.tree.as_ref().map(|idx| idx.root_path.clone()) else {
            return;
        };

        let target_for_ui = target_dir.clone();
        cx.spawn_in(window, async move |this, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move { import_entries_batch(sources, &target_dir, &root) })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                if outcome.created.is_empty() && outcome.error.is_none() {
                    return;
                }
                let message = outcome.message(super::batch::CopyAction::Import);
                if !outcome.created.is_empty() {
                    ws.push_sidebar_undo(SidebarUndoOp::Created(outcome.created));
                    ws.explorer.expanded_dirs.insert(target_for_ui);
                    ws.refresh_active_project(window, cx);
                }
                match message {
                    Ok(info) => ws.set_info(info),
                    Err(error) => ws.set_error(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Moves dragged sidebar files or folders into `target_dir` off the UI thread, rebinding any
    /// open editor tabs to their new paths.
    pub(crate) fn move_sidebar_entries_into_dir(
        &self,
        sources: Vec<PathBuf>,
        target_dir: PathBuf,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        if sources.is_empty() {
            return;
        }
        let Some(root) = self.explorer.tree.as_ref().map(|idx| idx.root_path.clone()) else {
            return;
        };

        let target_for_ui = target_dir.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(
                    #[expect(
                        clippy::disallowed_methods,
                        reason = "runs on the background executor"
                    )]
                    async move {
                        let resolve_entry_path = |path: &Path| {
                            let Some(name) = path.file_name() else {
                                return path.to_path_buf();
                            };
                            let Some(parent) = path.parent() else {
                                return path.to_path_buf();
                            };
                            let parent = if parent.as_os_str().is_empty() {
                                Path::new(".")
                            } else {
                                parent
                            };
                            parent
                                .canonicalize()
                                .map_or_else(|_| path.to_path_buf(), |p| p.join(name))
                        };
                        let resolved_sources: Vec<PathBuf> = sources
                            .iter()
                            .map(PathBuf::as_path)
                            .map(resolve_entry_path)
                            .collect();
                        let canonical_target_dir = target_dir
                            .canonicalize()
                            .unwrap_or_else(|_| target_dir.clone());
                        let resolved_target_dir = resolve_entry_path(&target_dir);
                        // Symlinks in ancestor directories can hide a folder-into-itself drop from
                        // the UI check, while dragged symlinks themselves are moved as links.
                        if drop_lands_in_dragged_entry(&resolved_sources, &canonical_target_dir)
                            || drop_lands_in_dragged_entry(&resolved_sources, &resolved_target_dir)
                        {
                            return SidebarMoveOutcome::default();
                        }
                        let mut outcome = SidebarMoveOutcome::default();
                        for (src, resolved_src) in sources.into_iter().zip(resolved_sources) {
                            if !creso_projects::entry_exists(&src) {
                                continue;
                            }
                            match move_entry_into_dir(&src, &target_dir, &root) {
                                Ok(new_path) if new_path != resolved_src => {
                                    outcome.moved.push((resolved_src, new_path));
                                }
                                Ok(_) => {}
                                Err(err) => {
                                    // Keep what already moved so it is shown and can be undone.
                                    outcome.error = Some(err);
                                    break;
                                }
                            }
                        }
                        outcome
                    },
                )
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                let SidebarMoveOutcome { moved, error } = result;
                if !moved.is_empty() {
                    let count = moved.len();
                    for (old_path, new_path) in &moved {
                        ws.rebind_renamed_documents(old_path, new_path, window, cx);
                    }
                    ws.push_sidebar_undo(SidebarUndoOp::Moved(moved));
                    ws.explorer.expanded_dirs.insert(target_for_ui);
                    ws.refresh_active_project(window, cx);
                    ws.update_window_title(window, cx);
                    ws.set_info(tr_n!("explorer.crud.moved_items", count));
                    cx.notify();
                }
                if let Some(err) = error {
                    ws.set_error(tr!("explorer.crud.move_failed", err));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn explorer_prompt_target(
        &self,
        kind: ExplorerPromptKind,
        root_path: &Path,
    ) -> Option<PathBuf> {
        match kind {
            ExplorerPromptKind::NewFile | ExplorerPromptKind::NewDirectory => {
                Some(match self.explorer.focused_tree_path.as_ref() {
                    Some(sel) if self.explorer_path_is_dir(sel) => sel.clone(),
                    Some(sel) => sel.parent().map_or_else(|| sel.clone(), Path::to_path_buf),
                    None => root_path.to_path_buf(),
                })
            }
            ExplorerPromptKind::Rename => self.explorer.focused_tree_path.clone(),
        }
    }

    pub(in crate::workspace) fn explorer_path_is_dir(&self, path: &Path) -> bool {
        self.explorer
            .visible_rows
            .rows()
            .iter()
            .find_map(|row| {
                if row.path == path {
                    Some(row.is_dir)
                } else if row.segments.iter().any(|segment| segment.path == path) {
                    Some(true)
                } else {
                    None
                }
            })
            .unwrap_or_else(
                #[expect(
                    clippy::disallowed_methods,
                    reason = "legacy UI-thread I/O: fallback when the path has no Explorer row"
                )]
                || path.is_dir(),
            )
    }

    pub(crate) fn begin_explorer_prompt(
        &mut self,
        kind: ExplorerPromptKind,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(root_path) = self.explorer.tree.as_ref().map(|idx| idx.root_path.clone()) else {
            return;
        };
        let Some(target_path) = self.explorer_prompt_target(kind, &root_path) else {
            return;
        };

        // Creating under a folder should expand it so the inline row appears in place.
        if matches!(
            kind,
            ExplorerPromptKind::NewFile | ExplorerPromptKind::NewDirectory
        ) && target_path != root_path
        {
            self.explorer.expanded_dirs.insert(target_path.clone());
            self.update_explorer(cx);
        }

        let Some(placement) = inline_prompt_placement(
            self.explorer.visible_rows.rows(),
            &root_path,
            kind,
            &target_path,
        ) else {
            return;
        };

        let initial_value = if kind == ExplorerPromptKind::Rename {
            target_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_owned()
        } else {
            String::new()
        };
        let stem_len =
            rename_stem_byte_len(&initial_value, self.explorer_path_is_dir(&target_path));
        let placeholder = match kind {
            ExplorerPromptKind::NewFile => tr!("explorer.crud.e_g_src_handler_rs"),
            ExplorerPromptKind::NewDirectory => tr!("explorer.crud.e_g_components"),
            ExplorerPromptKind::Rename => tr!("explorer.crud.new_name"),
        };

        // Prefer `set_value` over `default_value` so the name is visible immediately and stem
        // selection is applied against the live buffer (Finder-style: stem selected, extension kept).
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
        if !initial_value.is_empty() {
            input.update(cx, |state, cx| {
                state.set_value(initial_value.as_str(), window, cx);
            });
        }

        // Ignore the Enter that opened rename if it also reaches the newly focused input.
        let commit_armed = Rc::new(Cell::new(kind != ExplorerPromptKind::Rename));
        let commit_armed_for_sub = Rc::clone(&commit_armed);
        let subscription = cx.subscribe_in(
            &input,
            window,
            move |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    if !commit_armed_for_sub.get() {
                        return;
                    }
                    this.commit_explorer_prompt(window, cx);
                }
            },
        );

        self.modal.pending_delete.clear();
        self.modal.explorer_prompt = Some(ExplorerPrompt {
            kind,
            target_path,
            input: input.clone(),
            _subscription: subscription,
        });

        self.scroll_explorer_to_prompt(placement.index, window);
        cx.notify();

        // Let the opening key event finish before focusing the inline input.
        let select_stem = kind == ExplorerPromptKind::Rename && stem_len > 0;
        cx.defer_in(window, move |_, window, cx| {
            commit_armed.set(true);
            input.update(cx, |state, cx| {
                if select_stem && state.value().len() >= stem_len {
                    state.set_selected_range(0..stem_len, cx);
                }
                state.focus(window, cx);
            });
        });
    }

    fn commit_explorer_prompt(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        let Some(prompt) = self.modal.explorer_prompt.take() else {
            return;
        };
        let Some(root) = self.explorer.root_path().map(Path::to_path_buf) else {
            return;
        };
        let name = prompt.input.read(cx).value().to_string();
        let kind = prompt.kind;
        let old_path = prompt.target_path.clone();
        let target_path = prompt.target_path;

        if kind == ExplorerPromptKind::Rename
            && old_path.file_name().and_then(|n| n.to_str()) == Some(name.trim())
        {
            self.explorer.focus_handle.focus(window, cx);
            cx.notify();
            return;
        }

        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    match kind {
                        ExplorerPromptKind::NewFile => create_file(&target_path, &name, &root),
                        ExplorerPromptKind::NewDirectory => create_directory(&target_path, &name),
                        ExplorerPromptKind::Rename => rename_entry(&target_path, &name),
                    }
                })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| match result {
                Ok(new_path) => {
                    if kind == ExplorerPromptKind::Rename {
                        ws.rebind_renamed_documents(&old_path, &new_path, window, cx);
                        ws.push_sidebar_undo(SidebarUndoOp::Moved(vec![(
                            old_path,
                            new_path.clone(),
                        )]));
                        ws.explorer.selected_tree_paths.clear();
                        ws.explorer.selected_tree_paths.insert(new_path.clone());
                        ws.explorer.selection_anchor = Some(new_path.clone());
                        ws.explorer.focused_tree_path = Some(new_path.clone());
                        ws.explorer.focus_handle.focus(window, cx);
                    } else if kind == ExplorerPromptKind::NewFile {
                        ws.push_sidebar_undo(SidebarUndoOp::Created(vec![new_path.clone()]));
                        ws.open_paths_async(vec![new_path.clone()], window, cx);
                    } else if kind == ExplorerPromptKind::NewDirectory {
                        ws.push_sidebar_undo(SidebarUndoOp::Created(vec![new_path.clone()]));
                        ws.explorer.expanded_dirs.insert(new_path.clone());
                    }
                    ws.refresh_active_project(window, cx);
                    if kind != ExplorerPromptKind::NewDirectory
                        && ws.modal.explorer_prompt.is_none()
                    {
                        ws.reveal_path_in_sidebar(&new_path, cx);
                    }
                    ws.update_window_title(window, cx);
                    ws.set_info(tr!("explorer.crud.file_operation_complete"));
                    cx.notify();
                }
                Err(err) => {
                    ws.set_error(tr!("explorer.crud.error", err));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(in crate::workspace) fn rebind_renamed_documents(
        &mut self,
        old_path: &Path,
        new_path: &Path,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let updates: Vec<(DocumentId, PathBuf)> = self
            .tabs
            .documents()
            .iter()
            .filter_map(|doc| {
                let doc_path = doc.path()?;
                if doc_path == old_path {
                    Some((doc.id(), new_path.to_path_buf()))
                } else if let Ok(rel) = doc_path.strip_prefix(old_path) {
                    Some((doc.id(), new_path.join(rel)))
                } else {
                    None
                }
            })
            .collect();

        for (doc_id, rebound) in updates {
            let Some(doc) = self.tabs.document_mut(doc_id) else {
                continue;
            };
            let previous_language = doc.language();
            doc.rebind_path(rebound.clone());
            crate::workspace::custom_editor::workspace::rebind(self, doc_id, rebound, cx);
            self.sync_editor_path_settings(doc_id, previous_language, window, cx);
        }
    }

    pub(in crate::workspace) fn request_delete_selected_entries(
        &mut self,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.explorer.selected_tree_paths.is_empty() {
            if let Some(focused) = self.explorer.focused_tree_path.clone() {
                self.modal.pending_delete = vec![focused];
            } else {
                return;
            }
        } else {
            let mut paths: Vec<PathBuf> =
                self.explorer.selected_tree_paths.iter().cloned().collect();
            paths.sort();
            self.modal.pending_delete = paths;
        }
        self.modal.explorer_prompt = None;
        if self.config.confirm_delete {
            cx.notify();
        } else {
            self.confirm_delete_entries(window, cx);
        }
    }

    /// Deletes the confirmed entries. Open tabs under them with unsaved edits are asked about
    /// first (Save & Delete, Discard & Delete, Cancel), also when `confirm_delete` is off.
    pub(crate) fn confirm_delete_entries(&mut self, window: &Window, cx: &Context<'_, Self>) {
        if self.modal.pending_delete.is_empty() {
            return;
        }
        let targets = std::mem::take(&mut self.modal.pending_delete);
        self.sync_editors_for_backup(cx);
        let previews = &self.markdown_previews;
        let unsaved = unsaved_under(&self.tabs, &targets, |id| previews.contains_key(&id));
        if unsaved.is_empty() {
            self.delete_entries_now(targets, window, cx);
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            let Ok(decision) = this.update_in(cx, |ws, window, cx| {
                ws.confirm_leaving_unsaved(LeaveReason::Delete, unsaved, window, cx)
            }) else {
                return;
            };
            if decision.await {
                let _ = this.update_in(cx, |ws, window, cx| {
                    ws.delete_entries_now(targets, window, cx);
                });
            }
        })
        .detach();
    }

    /// Deletes `targets` on the background executor, then closes the tabs under them. Tabs edited
    /// while the delete ran stay open with their unsaved text (their file is missing on disk).
    fn delete_entries_now(
        &mut self,
        targets: Vec<PathBuf>,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        let Some(root) = self.explorer.tree.as_ref().map(|idx| idx.root_path.clone()) else {
            return;
        };
        self.sync_editors_for_backup(cx);
        let baseline = DeleteBaseline::capture(&self.tabs, &targets);
        let count = targets.len();
        cx.spawn_in(window, async move |this, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move { delete_entries_batch(targets, &root) })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                let any_deleted = !outcome.deleted_paths.is_empty();
                let mut kept = 0;
                if any_deleted {
                    ws.sync_editors_for_backup(cx);
                    let tabs = baseline.tabs_after_delete(&ws.tabs, &outcome.deleted_paths);
                    kept = tabs.keep.len();
                    for doc_id in tabs.close {
                        ws.force_close_tab(doc_id, window, cx);
                    }
                    if !outcome.snapshots.is_empty() {
                        ws.push_sidebar_undo(SidebarUndoOp::Deleted(outcome.snapshots));
                    }
                }
                if any_deleted || outcome.error.is_none() {
                    ws.explorer.selected_tree_paths.clear();
                    ws.explorer.selection_anchor = None;
                    ws.explorer.focused_tree_path = None;
                    ws.refresh_active_project(window, cx);
                }
                if let Some(err) = outcome.error {
                    ws.set_error(tr!("explorer.crud.delete_failed", err));
                } else {
                    ws.set_info(deleted_message(count, kept));
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::workspace) fn on_sidebar_duplicate(
        &mut self,
        _: &SidebarDuplicateSelected,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let sources = self.collect_selected_sidebar_paths();
        if sources.is_empty() {
            return;
        }
        let Some(root) = self.explorer.tree.as_ref().map(|idx| idx.root_path.clone()) else {
            return;
        };

        cx.spawn_in(window, async move |this, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move { duplicate_entries_batch(sources, &root) })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| {
                let message = outcome.message(super::batch::CopyAction::Duplicate);
                let created_any = !outcome.created.is_empty();
                if created_any {
                    ws.push_sidebar_undo(SidebarUndoOp::Created(outcome.created));
                }
                if created_any || outcome.error.is_none() {
                    ws.refresh_active_project(window, cx);
                }
                match message {
                    Ok(info) => ws.set_info(info),
                    Err(error) => ws.set_error(error),
                }
                cx.notify();
            });
        })
        .detach();
    }
}
