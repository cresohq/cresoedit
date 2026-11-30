//! Sidebar and Explorer interactions: selection, file operations, context menus, and history.

use std::cell::Cell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use creso_core::{Document, DocumentId, DropZone, OpenOutcome, PaneId, SidebarPosition};
use creso_projects::{
    FlatTreeRow, FsSnapshot, copy_entry_into_dir, create_directory, create_file, delete_entry,
    duplicate_entry, move_entry_exact, move_entry_into_dir, rename_entry, restore_snapshot,
    snapshot_entry,
};
use gpui_kit::component::input::{InputEvent, InputState, Redo, Undo};
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::{AppContext, ClickEvent, ClipboardItem, Context, Pixels, Point, Window};
use tracing::error;

use super::{
    CresoWorkspace, ExplorerPrompt, ExplorerPromptKind, MAX_SIDEBAR_UNDO_HISTORY, SidebarUndoOp,
};
use crate::actions::{
    SidebarCopySelected, SidebarDeleteSelected, SidebarDuplicateSelected, SidebarNewFile,
    SidebarNewFolder, SidebarPasteFiles, SidebarRenameSelected, SidebarRevealInFinder,
};
use crate::app_state;
use crate::git_panel::SidebarTab;

/// Where an inline explorer create/rename prompt appears in the visible tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct InlinePromptPlacement {
    /// Row index: replace this row (rename) or insert a prompt row before it (create).
    pub(crate) index: usize,
    /// Indent depth for an inserted create row.
    pub(crate) depth: usize,
    /// `true` = rename replaces `rows[index]`; `false` = create inserts before `rows[index]`.
    pub(crate) replaces_row: bool,
}

/// Computes the visible-tree placement for an explorer prompt.
pub(crate) fn inline_prompt_placement(
    rows: &[FlatTreeRow],
    root: &Path,
    kind: ExplorerPromptKind,
    target: &Path,
) -> InlinePromptPlacement {
    match kind {
        ExplorerPromptKind::Rename => {
            let index = rows
                .iter()
                .position(|row| {
                    row.path == target || row.segments.iter().any(|segment| segment.path == target)
                })
                .unwrap_or(0);
            let depth = rows.get(index).map_or(0, |row| row.depth);
            InlinePromptPlacement {
                index,
                depth,
                replaces_row: true,
            }
        }
        ExplorerPromptKind::NewFile | ExplorerPromptKind::NewDirectory => {
            if target == root {
                return InlinePromptPlacement {
                    index: 0,
                    depth: 0,
                    replaces_row: false,
                };
            }
            rows.iter()
                .position(|row| {
                    row.path == target || row.segments.iter().any(|segment| segment.path == target)
                })
                .map_or(
                    InlinePromptPlacement {
                        index: rows.len(),
                        depth: 0,
                        replaces_row: false,
                    },
                    |parent_idx| InlinePromptPlacement {
                        index: parent_idx.saturating_add(1),
                        depth: rows
                            .get(parent_idx)
                            .map_or(0, |row| row.depth.saturating_add(1)),
                        replaces_row: false,
                    },
                )
        }
    }
}

/// Computes the byte length of the filename stem (before the last `.` extension) so inline rename
/// pre-selects the stem cleanly like macOS Finder.
fn rename_stem_byte_len(name: &str, is_dir: bool) -> usize {
    if is_dir {
        return name.len();
    }
    match name.rfind('.') {
        Some(idx) if idx > 0 => idx,
        _ => name.len(),
    }
}

/// Resolves the destination directory for a sidebar drop onto `path`.
///
/// Directories receive drops into themselves; files receive drops into their parent folder
/// (so dragging onto a sibling does not fall through to the project root).
pub(crate) fn sidebar_drop_destination(path: &Path, is_dir: bool) -> PathBuf {
    if is_dir {
        return path.to_path_buf();
    }
    path.parent()
        .map_or_else(|| path.to_path_buf(), Path::to_path_buf)
}

/// Computes a range selection in Explorer order.
pub(super) fn select_sidebar_path_range(
    ordered: &[PathBuf],
    selection_anchor: Option<&Path>,
    focused_path: Option<&Path>,
    target: &Path,
) -> (HashSet<PathBuf>, Option<PathBuf>, PathBuf) {
    let anchor = selection_anchor.or(focused_path);
    let target_idx = ordered.iter().position(|path| path == target);
    let anchor_idx = anchor.and_then(|path| ordered.iter().position(|row| row == path));

    if let (Some(a), Some(t)) = (anchor_idx, target_idx) {
        let (lo, hi) = if a <= t { (a, t) } else { (t, a) };
        let selected = ordered
            .iter()
            .skip(lo)
            .take(hi.saturating_sub(lo).saturating_add(1))
            .cloned()
            .collect();
        (
            selected,
            selection_anchor.map(Path::to_path_buf),
            target.to_path_buf(),
        )
    } else {
        (
            HashSet::from([target.to_path_buf()]),
            Some(target.to_path_buf()),
            target.to_path_buf(),
        )
    }
}

impl CresoWorkspace {
    pub(crate) fn set_sidebar_position(
        &mut self,
        position: SidebarPosition,
        cx: &mut Context<'_, Self>,
    ) {
        self.config.sidebar_position = position;
        self.persist_config_async(cx);
        self.set_info(match position {
            SidebarPosition::Right => "Sidebar position: Right",
            SidebarPosition::Left => "Sidebar position: Left",
        });
        cx.notify();
    }
    pub(crate) fn toggle_sidebar_position(&mut self, cx: &mut Context<'_, Self>) {
        let next = self.config.toggle_sidebar_position();
        self.persist_config_async(cx);
        self.set_info(match next {
            SidebarPosition::Right => "Sidebar position: Right",
            SidebarPosition::Left => "Sidebar position: Left",
        });
        cx.notify();
    }

    pub(crate) fn toggle_sidebar(&mut self, cx: &mut Context<'_, Self>) {
        self.config.sidebar_visible = !self.config.sidebar_visible;
        self.persist_config_async(cx);
        cx.notify();
    }
    pub(crate) fn handle_sidebar_files_drop(
        target_pane: PaneId,
        zone: DropZone,
        paths: Vec<PathBuf>,
        window: &Window,
        cx: &Context<'_, Self>,
    ) {
        let file_paths: Vec<PathBuf> = paths.into_iter().filter(|p| p.is_file()).collect();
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
                            opened_any = true;
                        }
                        Err(err) => {
                            error!(?path, ?err, "Failed to open dropped sidebar file");
                            ws.set_error(format!("Could not open {}: {err}", path.display()));
                        }
                    }
                }

                if opened_any {
                    ws.active_diff = None;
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

    // --- Sidebar click, multi-select, keyboard navigation & inline rename ---

    pub(crate) fn handle_sidebar_row_click(
        &mut self,
        path: &Path,
        is_dir: bool,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let mods = event.modifiers();
        let is_double_click = event.click_count() >= 2;
        self.sidebar_focus_handle.focus(window, cx);
        self.explorer_prompt = None;

        if mods.shift {
            self.select_sidebar_range_to(path);
            cx.notify();
            return;
        }

        if mods.platform {
            if self.selected_tree_paths.contains(path) {
                self.selected_tree_paths.remove(path);
            } else {
                self.selected_tree_paths.insert(path.to_path_buf());
            }
            self.focused_tree_path = Some(path.to_path_buf());
            if self.selection_anchor.is_none() {
                self.selection_anchor = Some(path.to_path_buf());
            }
            cx.notify();
            return;
        }

        self.selected_tree_paths.clear();
        self.selected_tree_paths.insert(path.to_path_buf());
        self.selection_anchor = Some(path.to_path_buf());
        self.focused_tree_path = Some(path.to_path_buf());

        if is_dir {
            self.toggle_directory(path, cx);
        } else {
            self.active_diff = None;
            // Single click keeps keyboard focus on sidebar so pressing `Enter` immediately enters
            // inline rename mode; double-click focuses the code editor for typing.
            self.preview_file(path.to_path_buf(), is_double_click, None, window, cx);
        }
        cx.notify();
    }

    /// Selects a specific directory segment inside a compacted folder row (`a/b/c`), allowing
    /// file/folder creation, rename, and drag-and-drop into intermediate folders.
    pub(crate) fn handle_sidebar_compact_segment_click(
        &mut self,
        segment_path: &Path,
        leaf_path: &Path,
        is_last: bool,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.sidebar_focus_handle.focus(window, cx);
        self.explorer_prompt = None;
        self.selected_tree_paths.clear();
        self.selected_tree_paths.insert(segment_path.to_path_buf());
        self.selection_anchor = Some(segment_path.to_path_buf());
        self.focused_tree_path = Some(segment_path.to_path_buf());

        if is_last || event.click_count() >= 2 {
            self.toggle_directory(leaf_path, cx);
        } else {
            cx.notify();
        }
    }

    /// Expands all parent folders of the currently active document in the sidebar file tree and
    /// scrolls the tree so the file is visible.
    pub(super) fn reveal_active_document_in_sidebar(&mut self, cx: &Context<'_, Self>) {
        let Some(path) = self
            .active_focused_document()
            .and_then(Document::path)
            .map(Path::to_path_buf)
        else {
            return;
        };
        self.reveal_path_in_sidebar(&path, cx);
    }

    /// Points the file-tree selection at the active editor document so a dismissed preview tab
    /// does not keep a second sidebar highlight beside the open file.
    pub(super) fn sync_sidebar_selection_to_active_document(&mut self) {
        let Some(path) = self
            .active_focused_document()
            .and_then(Document::path)
            .map(Path::to_path_buf)
        else {
            return;
        };
        let Some(resolved) = self.resolve_sidebar_path(&path) else {
            return;
        };
        self.selected_tree_paths.clear();
        self.selected_tree_paths.insert(resolved.clone());
        self.selection_anchor = Some(resolved.clone());
        self.focused_tree_path = Some(resolved);
    }

    fn resolve_sidebar_path(&self, path: &Path) -> Option<PathBuf> {
        let index = self.project_tree.as_ref()?;
        let root = &index.root_path;
        if path.starts_with(root) {
            return Some(path.to_path_buf());
        }
        let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        canonical.starts_with(root).then_some(canonical)
    }

    fn reveal_path_in_sidebar(&mut self, path: &Path, cx: &Context<'_, Self>) {
        let Some(resolved) = self.resolve_sidebar_path(path) else {
            return;
        };
        if let Some(index) = self.explorer.scroll_to_path(&resolved) {
            self.scroll_explorer_to_row(index);
            return;
        }
        let Some(index) = &self.project_tree else {
            return;
        };
        let root = &index.root_path;

        let mut cursor = resolved.parent();
        while let Some(dir) = cursor {
            if dir == root || !dir.starts_with(root) {
                break;
            }
            self.expanded_dirs.insert(dir.to_path_buf());
            cursor = dir.parent();
        }

        self.reveal_explorer_path(resolved, cx);
    }

    fn push_sidebar_undo(&mut self, op: SidebarUndoOp) {
        self.sidebar_undo_stack.push(op);
        if self.sidebar_undo_stack.len() > MAX_SIDEBAR_UNDO_HISTORY {
            self.sidebar_undo_stack.remove(0);
        }
        self.sidebar_redo_stack.clear();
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
        let Some(root) = self.project_tree.as_ref().map(|idx| idx.root_path.clone()) else {
            return;
        };

        let target_for_ui = target_dir.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let mut moved = Vec::new();
                    for src in sources {
                        if src.exists() {
                            let canonical_src = src.canonicalize().unwrap_or_else(|_| src.clone());
                            let new_path = move_entry_into_dir(&src, &target_dir, &root)?;
                            if new_path != canonical_src {
                                moved.push((canonical_src, new_path));
                            }
                        }
                    }
                    Ok::<Vec<(PathBuf, PathBuf)>, creso_projects::ProjectError>(moved)
                })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| match result {
                Ok(moved) if !moved.is_empty() => {
                    let count = moved.len();
                    for (old_path, new_path) in &moved {
                        ws.rebind_renamed_documents(old_path, new_path, window, cx);
                    }
                    ws.push_sidebar_undo(SidebarUndoOp::Moved(moved));
                    ws.expanded_dirs.insert(target_for_ui);
                    ws.refresh_active_project(window, cx);
                    ws.update_window_title(window, cx);
                    ws.set_info(if count == 1 {
                        String::from("Moved 1 item")
                    } else {
                        format!("Moved {count} items")
                    });
                    cx.notify();
                }
                Ok(_) => {}
                Err(err) => {
                    ws.set_error(format!("Move failed: {err}"));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn on_sidebar_undo(
        &mut self,
        _: &Undo,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.apply_sidebar_history(true, window, cx);
    }

    pub(crate) fn on_sidebar_redo(
        &mut self,
        _: &Redo,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.apply_sidebar_history(false, window, cx);
    }

    fn apply_sidebar_history(&mut self, is_undo: bool, window: &Window, cx: &Context<'_, Self>) {
        let Some(root) = self.project_tree.as_ref().map(|idx| idx.root_path.clone()) else {
            return;
        };
        let op = if is_undo {
            self.sidebar_undo_stack.pop()
        } else {
            self.sidebar_redo_stack.pop()
        };
        let Some(op) = op else {
            return;
        };

        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { execute_sidebar_history_op(op, &root) })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| match result {
                Ok(outcome) => {
                    for (from, to) in outcome.rebinds {
                        ws.rebind_renamed_documents(&from, &to, window, cx);
                    }
                    if is_undo {
                        ws.sidebar_redo_stack.push(outcome.inverse);
                    } else {
                        ws.sidebar_undo_stack.push(outcome.inverse);
                    }
                    ws.refresh_active_project(window, cx);
                    ws.update_window_title(window, cx);
                    ws.set_info(if is_undo {
                        format!("Undid {}", outcome.message)
                    } else {
                        format!("Redid {}", outcome.message)
                    });
                    cx.notify();
                }
                Err(err) => {
                    ws.set_error(format!(
                        "{} failed: {err}",
                        if is_undo { "Undo" } else { "Redo" }
                    ));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn select_sidebar_range_to(&mut self, target: &Path) {
        let ordered: Vec<_> = self
            .explorer
            .rows()
            .iter()
            .map(|row| row.path.clone())
            .collect();
        let (selected, anchor, focused) = select_sidebar_path_range(
            &ordered,
            self.selection_anchor.as_deref(),
            self.focused_tree_path.as_deref(),
            target,
        );
        self.selected_tree_paths = selected;
        self.selection_anchor = anchor;
        self.focused_tree_path = Some(focused);
    }

    pub(super) fn move_sidebar_selection(
        &mut self,
        delta: isize,
        extend: bool,
        cx: &mut Context<'_, Self>,
    ) {
        let rows = self.explorer.rows();
        if rows.is_empty() {
            return;
        }
        let current_idx = self
            .focused_tree_path
            .as_deref()
            .and_then(|path| self.explorer.scroll_to_path(path))
            .unwrap_or(0);

        let next_idx = if delta < 0 {
            current_idx.saturating_sub(delta.unsigned_abs())
        } else {
            (current_idx + delta.unsigned_abs()).min(rows.len().saturating_sub(1))
        };

        let Some(next_path) = rows.get(next_idx).map(|r| r.path.clone()) else {
            return;
        };

        if extend {
            if self.selection_anchor.is_none() {
                self.selection_anchor = rows.get(current_idx).map(|r| r.path.clone());
            }
            self.select_sidebar_range_to(&next_path);
        } else {
            self.selected_tree_paths.clear();
            self.selected_tree_paths.insert(next_path.clone());
            self.selection_anchor = Some(next_path.clone());
            self.focused_tree_path = Some(next_path);
        }
        self.scroll_explorer_to_row(next_idx);
        cx.notify();
    }

    pub(crate) fn toggle_directory(&mut self, dir: &Path, cx: &mut Context<'_, Self>) {
        let Some(row) = self.explorer.rows().iter().find(|row| row.path == dir) else {
            return;
        };
        let opening = !row.is_expanded;
        for segment in &row.segments {
            if opening {
                self.expanded_dirs.insert(segment.path.clone());
            } else {
                self.expanded_dirs.remove(&segment.path);
            }
        }
        if opening {
            self.retry_explorer_directory(dir);
        }
        self.update_explorer(cx);
        self.save_active_project_session(cx);
        cx.notify();
    }

    pub(crate) fn toggle_project_pin(root_path: &Path, cx: &mut Context<'_, Self>) {
        if app_state::toggle_project_pin(root_path, cx) {
            cx.notify();
        }
    }

    pub(crate) fn remove_saved_project(&mut self, root_path: &Path, cx: &mut Context<'_, Self>) {
        if app_state::remove_saved_project(root_path, cx) {
            self.set_info("Removed project from Project Manager");
            cx.notify();
        }
    }

    // --- Explorer inline file operations ---

    fn explorer_prompt_target(
        &self,
        kind: ExplorerPromptKind,
        root_path: &Path,
    ) -> Option<PathBuf> {
        match kind {
            ExplorerPromptKind::NewFile | ExplorerPromptKind::NewDirectory => {
                Some(match self.focused_tree_path.as_ref() {
                    Some(sel) if sel.is_dir() => sel.clone(),
                    Some(sel) => sel.parent().map_or_else(|| sel.clone(), Path::to_path_buf),
                    None => root_path.to_path_buf(),
                })
            }
            ExplorerPromptKind::Rename => self.focused_tree_path.clone(),
        }
    }

    fn explorer_path_is_dir(&self, path: &Path) -> bool {
        self.explorer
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
            .unwrap_or_else(|| path.is_dir())
    }

    pub(crate) fn begin_explorer_prompt(
        &mut self,
        kind: ExplorerPromptKind,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(root_path) = self.project_tree.as_ref().map(|idx| idx.root_path.clone()) else {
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
            self.expanded_dirs.insert(target_path.clone());
            self.update_explorer(cx);
        }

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
            ExplorerPromptKind::NewFile => "e.g. handler.rs",
            ExplorerPromptKind::NewDirectory => "e.g. components",
            ExplorerPromptKind::Rename => "New name",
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

        self.pending_delete.clear();
        self.explorer_prompt = Some(ExplorerPrompt {
            kind,
            target_path: target_path.clone(),
            input: input.clone(),
            _subscription: subscription,
        });

        let placement =
            inline_prompt_placement(self.explorer.rows(), &root_path, kind, &target_path);
        self.scroll_explorer_to_row(placement.index);
        cx.notify();

        // Focus after the inline prompt row is mounted so keystrokes reach the input.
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
        let Some(prompt) = self.explorer_prompt.take() else {
            return;
        };
        let name = prompt.input.read(cx).value().to_string();
        let kind = prompt.kind;
        let old_path = prompt.target_path.clone();
        let target_path = prompt.target_path;

        if kind == ExplorerPromptKind::Rename
            && old_path.file_name().and_then(|n| n.to_str()) == Some(name.trim())
        {
            self.sidebar_focus_handle.focus(window, cx);
            cx.notify();
            return;
        }

        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    match kind {
                        ExplorerPromptKind::NewFile => create_file(&target_path, &name),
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
                        ws.selected_tree_paths.clear();
                        ws.selected_tree_paths.insert(new_path.clone());
                        ws.selection_anchor = Some(new_path.clone());
                        ws.focused_tree_path = Some(new_path.clone());
                        ws.sidebar_focus_handle.focus(window, cx);
                    } else if kind == ExplorerPromptKind::NewFile {
                        ws.push_sidebar_undo(SidebarUndoOp::Created(vec![new_path.clone()]));
                        ws.open_paths_async(vec![new_path], window, cx);
                    } else if kind == ExplorerPromptKind::NewDirectory {
                        ws.push_sidebar_undo(SidebarUndoOp::Created(vec![new_path.clone()]));
                        ws.expanded_dirs.insert(new_path);
                    }
                    ws.refresh_active_project(window, cx);
                    ws.update_window_title(window, cx);
                    ws.set_info("File operation complete");
                    cx.notify();
                }
                Err(err) => {
                    ws.set_error(format!("Error: {err}"));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn rebind_renamed_documents(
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
            doc.rebind_path(rebound);
            self.sync_editor_path_settings(doc_id, previous_language, window, cx);
        }
    }

    fn request_delete_selected_entries(&mut self, window: &Window, cx: &mut Context<'_, Self>) {
        if self.selected_tree_paths.is_empty() {
            if let Some(focused) = self.focused_tree_path.clone() {
                self.pending_delete = vec![focused];
            } else {
                return;
            }
        } else {
            let mut paths: Vec<PathBuf> = self.selected_tree_paths.iter().cloned().collect();
            paths.sort();
            self.pending_delete = paths;
        }
        self.explorer_prompt = None;
        if self.config.confirm_delete {
            cx.notify();
        } else {
            self.confirm_delete_entries(window, cx);
        }
    }

    pub(crate) fn confirm_delete_entries(&mut self, window: &Window, cx: &Context<'_, Self>) {
        if self.pending_delete.is_empty() {
            return;
        }
        let targets = std::mem::take(&mut self.pending_delete);
        let Some(root) = self.project_tree.as_ref().map(|idx| idx.root_path.clone()) else {
            return;
        };

        let count = targets.len();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let mut snapshots = Vec::new();
                    let mut deleted_paths = Vec::new();
                    for target in targets {
                        if target.exists() {
                            if let Ok(Some(snap)) = snapshot_entry(&target, &root) {
                                snapshots.push(snap);
                            }
                            delete_entry(&target, &root)?;
                            deleted_paths.push(target);
                        }
                    }
                    Ok::<(Vec<FsSnapshot>, Vec<PathBuf>), creso_projects::ProjectError>((
                        snapshots,
                        deleted_paths,
                    ))
                })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| match result {
                Ok((snapshots, deleted_paths)) => {
                    let mut close_ids = Vec::new();
                    for path in &deleted_paths {
                        close_ids.extend(ws.tabs.documents_under_path(path));
                    }
                    close_ids.sort_by_key(|id| id.raw());
                    close_ids.dedup();
                    for doc_id in close_ids {
                        ws.force_close_tab(doc_id, window, cx);
                    }
                    if !snapshots.is_empty() {
                        ws.push_sidebar_undo(SidebarUndoOp::Deleted(snapshots));
                    }
                    ws.selected_tree_paths.clear();
                    ws.selection_anchor = None;
                    ws.focused_tree_path = None;
                    ws.refresh_active_project(window, cx);
                    ws.set_info(if count == 1 {
                        String::from("Item deleted")
                    } else {
                        format!("Deleted {count} items")
                    });
                    cx.notify();
                }
                Err(err) => {
                    ws.set_error(format!("Delete failed: {err}"));
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub(crate) fn focus_file_explorer(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.config.sidebar_visible = true;
        self.sidebar_tab = SidebarTab::Files;
        if self.project_tree.is_some() {
            self.sidebar_focus_handle.focus(window, cx);
        }
        cx.notify();
    }
    pub(crate) fn open_sidebar_context_menu(
        &mut self,
        path: &Path,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.sidebar_focus_handle.focus(window, cx);
        if !self.selected_tree_paths.contains(path) {
            self.selected_tree_paths.clear();
            self.selected_tree_paths.insert(path.to_path_buf());
            self.selection_anchor = Some(path.to_path_buf());
        }
        self.focused_tree_path = Some(path.to_path_buf());
        cx.notify();

        let count = self.selected_tree_paths.len().max(1);
        let copy_label = if count > 1 {
            format!("Copy ({count} items)")
        } else {
            String::from("Copy")
        };
        let duplicate_label = if count > 1 {
            format!("Duplicate ({count} items)")
        } else {
            String::from("Duplicate")
        };
        let delete_label = if count > 1 {
            format!("Delete ({count} items)")
        } else {
            String::from("Delete")
        };

        let mut menu = NativeMenu::new();
        if count == 1 && path.is_dir() {
            menu = menu
                .menu("New File", Box::new(SidebarNewFile))
                .menu("New Folder", Box::new(SidebarNewFolder))
                .separator();
        }
        menu = menu.menu(copy_label, Box::new(SidebarCopySelected));
        if !self.file_clipboard.is_empty() {
            let paste_label = if self.file_clipboard.len() > 1 {
                format!("Paste ({} items)", self.file_clipboard.len())
            } else {
                String::from("Paste")
            };
            menu = menu.menu(paste_label, Box::new(SidebarPasteFiles));
        }
        menu = menu.menu(duplicate_label, Box::new(SidebarDuplicateSelected));
        if count == 1 {
            menu = menu
                .separator()
                .menu("Rename", Box::new(SidebarRenameSelected));
        }
        menu = menu
            .separator()
            .menu("Reveal in Finder", Box::new(SidebarRevealInFinder))
            .separator()
            .menu(delete_label, Box::new(SidebarDeleteSelected));
        menu.show(position, window, cx);
    }

    fn collect_selected_sidebar_paths(&self) -> Vec<PathBuf> {
        if self.selected_tree_paths.is_empty() {
            return self.focused_tree_path.iter().cloned().collect();
        }
        let mut paths: Vec<PathBuf> = self.selected_tree_paths.iter().cloned().collect();
        paths.sort();
        paths
    }

    pub(super) fn on_sidebar_copy(
        &mut self,
        _: &SidebarCopySelected,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let paths = self.collect_selected_sidebar_paths();
        if paths.is_empty() {
            return;
        }
        let joined = paths
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join("\n");
        cx.write_to_clipboard(ClipboardItem::new_string(joined));
        let count = paths.len();
        self.file_clipboard = paths;
        self.set_info(if count == 1 {
            String::from("Copied 1 item (right-click to paste or press ⌘V)")
        } else {
            format!("Copied {count} items (right-click to paste or press ⌘V)")
        });
        cx.notify();
    }

    pub(super) fn on_sidebar_paste(
        &mut self,
        _: &SidebarPasteFiles,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.file_clipboard.is_empty() {
            return;
        }
        let Some(root) = self.project_tree.as_ref().map(|idx| idx.root_path.clone()) else {
            return;
        };
        let target_dir = self.focused_tree_path.as_ref().map_or_else(
            || root.clone(),
            |sel| {
                if sel.is_dir() {
                    sel.clone()
                } else {
                    sel.parent().map_or_else(|| root.clone(), Path::to_path_buf)
                }
            },
        );
        let sources = self.file_clipboard.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let mut created = Vec::new();
                    for src in sources {
                        if src.exists() {
                            created.push(copy_entry_into_dir(&src, &target_dir, &root)?);
                        }
                    }
                    Ok::<Vec<PathBuf>, creso_projects::ProjectError>(created)
                })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| match result {
                Ok(created) => {
                    let count = created.len();
                    if !created.is_empty() {
                        ws.push_sidebar_undo(SidebarUndoOp::Created(created));
                    }
                    ws.refresh_active_project(window, cx);
                    ws.set_info(if count == 1 {
                        String::from("Pasted 1 item")
                    } else {
                        format!("Pasted {count} items")
                    });
                    cx.notify();
                }
                Err(err) => {
                    ws.set_error(format!("Paste failed: {err}"));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn on_sidebar_duplicate(
        &mut self,
        _: &SidebarDuplicateSelected,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let sources = self.collect_selected_sidebar_paths();
        if sources.is_empty() {
            return;
        }
        let Some(root) = self.project_tree.as_ref().map(|idx| idx.root_path.clone()) else {
            return;
        };

        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let mut created = Vec::new();
                    for src in sources {
                        if src.exists() {
                            created.push(duplicate_entry(&src, &root)?);
                        }
                    }
                    Ok::<Vec<PathBuf>, creso_projects::ProjectError>(created)
                })
                .await;

            let _ = this.update_in(cx, |ws, window, cx| match result {
                Ok(created) => {
                    let count = created.len();
                    if !created.is_empty() {
                        ws.push_sidebar_undo(SidebarUndoOp::Created(created));
                    }
                    ws.refresh_active_project(window, cx);
                    ws.set_info(if count == 1 {
                        String::from("Duplicated 1 item")
                    } else {
                        format!("Duplicated {count} items")
                    });
                    cx.notify();
                }
                Err(err) => {
                    ws.set_error(format!("Duplicate failed: {err}"));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn on_sidebar_rename(
        &mut self,
        _: &SidebarRenameSelected,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.explorer_prompt.is_none() && self.focused_tree_path.is_some() {
            self.begin_explorer_prompt(ExplorerPromptKind::Rename, window, cx);
        }
    }

    pub(super) fn on_sidebar_delete(
        &mut self,
        _: &SidebarDeleteSelected,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        self.request_delete_selected_entries(window, cx);
    }

    pub(super) fn on_sidebar_reveal_in_finder(
        &mut self,
        _: &SidebarRevealInFinder,
        _window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let Some(path) = self.focused_tree_path.clone() else {
            return;
        };
        cx.reveal_path(&path);
    }
}

pub(super) struct SidebarHistoryOutcome {
    inverse: SidebarUndoOp,
    rebinds: Vec<(PathBuf, PathBuf)>,
    message: String,
}

/// Executes the inverse of a recorded sidebar filesystem operation off the UI thread.
fn execute_sidebar_history_op(
    op: SidebarUndoOp,
    root: &Path,
) -> Result<SidebarHistoryOutcome, creso_projects::ProjectError> {
    match op {
        SidebarUndoOp::Moved(pairs) => {
            let mut rebinds = Vec::new();
            let mut inverse_pairs = Vec::new();
            for (old_path, new_path) in pairs.into_iter().rev() {
                move_entry_exact(&new_path, &old_path, root)?;
                rebinds.push((new_path.clone(), old_path.clone()));
                inverse_pairs.push((new_path, old_path));
            }
            inverse_pairs.reverse();
            let message = if rebinds.len() == 1 {
                String::from("move/rename")
            } else {
                format!("move of {} items", rebinds.len())
            };
            Ok(SidebarHistoryOutcome {
                inverse: SidebarUndoOp::Moved(inverse_pairs),
                rebinds,
                message,
            })
        }
        SidebarUndoOp::Created(paths) => {
            let mut snapshots = Vec::new();
            for path in paths.into_iter().rev() {
                if path.exists() {
                    if let Ok(Some(snap)) = snapshot_entry(&path, root) {
                        snapshots.push(snap);
                    }
                    delete_entry(&path, root)?;
                }
            }
            let message = if snapshots.len() == 1 {
                String::from("creation")
            } else {
                format!("creation of {} items", snapshots.len())
            };
            Ok(SidebarHistoryOutcome {
                inverse: SidebarUndoOp::Deleted(snapshots),
                rebinds: Vec::new(),
                message,
            })
        }
        SidebarUndoOp::Deleted(snapshots) => {
            let mut restored_paths = Vec::new();
            for snap in snapshots.into_iter().rev() {
                let target = snap.path().to_path_buf();
                restore_snapshot(&snap, root)?;
                restored_paths.push(target);
            }
            let message = if restored_paths.len() == 1 {
                String::from("deletion")
            } else {
                format!("deletion of {} items", restored_paths.len())
            };
            Ok(SidebarHistoryOutcome {
                inverse: SidebarUndoOp::Created(restored_paths),
                rebinds: Vec::new(),
                message,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::path::{Path, PathBuf};

    use creso_core::LanguageId;
    use creso_projects::FlatTreeRow;

    use super::{
        inline_prompt_placement, rename_stem_byte_len, select_sidebar_path_range,
        sidebar_drop_destination,
    };
    use crate::workspace::ExplorerPromptKind;

    fn row(path: &str, depth: usize, is_dir: bool) -> FlatTreeRow {
        FlatTreeRow {
            path: PathBuf::from(path),
            name: Path::new(path)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or(path)
                .to_owned(),
            segments: Vec::new(),
            depth,
            is_dir,
            is_expanded: is_dir,
            language: LanguageId::PlainText,
        }
    }

    #[test]
    fn create_prompt_inserts_under_parent_and_at_root() {
        let rows = vec![
            row("/proj/src", 0, true),
            row("/proj/src/main.rs", 1, false),
            row("/proj/README.md", 0, false),
        ];
        let root = Path::new("/proj");
        assert_eq!(
            inline_prompt_placement(&rows, root, ExplorerPromptKind::NewFile, Path::new("/proj")),
            super::InlinePromptPlacement {
                index: 0,
                depth: 0,
                replaces_row: false,
            }
        );
        assert_eq!(
            inline_prompt_placement(
                &rows,
                root,
                ExplorerPromptKind::NewDirectory,
                Path::new("/proj/src")
            ),
            super::InlinePromptPlacement {
                index: 1,
                depth: 1,
                replaces_row: false,
            }
        );
    }

    #[test]
    fn rename_prompt_replaces_matching_row() {
        let rows = vec![
            row("/proj/src", 0, true),
            row("/proj/src/main.rs", 1, false),
        ];
        assert_eq!(
            inline_prompt_placement(
                &rows,
                Path::new("/proj"),
                ExplorerPromptKind::Rename,
                Path::new("/proj/src/main.rs")
            ),
            super::InlinePromptPlacement {
                index: 1,
                depth: 1,
                replaces_row: true,
            }
        );
    }

    #[test]
    fn rename_selects_stem_and_keeps_extension() {
        assert_eq!(rename_stem_byte_len("handler.rs", false), "handler".len());
        assert_eq!(
            rename_stem_byte_len("archive.tar.gz", false),
            "archive.tar".len()
        );
        assert_eq!(
            rename_stem_byte_len(".gitignore", false),
            ".gitignore".len()
        );
        assert_eq!(rename_stem_byte_len("Makefile", false), "Makefile".len());
        assert_eq!(rename_stem_byte_len("my.folder", true), "my.folder".len());
    }

    #[test]
    fn drop_onto_file_targets_parent_directory() {
        let file = PathBuf::from("/proj/src/main.rs");
        let dir = PathBuf::from("/proj/src");
        assert_eq!(
            sidebar_drop_destination(&file, false),
            PathBuf::from("/proj/src")
        );
        assert_eq!(sidebar_drop_destination(&dir, true), dir);
    }

    #[test]
    fn range_selects_forward_and_backward() {
        let ordered = vec![
            PathBuf::from("a"),
            PathBuf::from("b"),
            PathBuf::from("c"),
            PathBuf::from("d"),
        ];
        let (selected, anchor, focus) = select_sidebar_path_range(
            &ordered,
            Some(Path::new("b")),
            Some(Path::new("b")),
            Path::new("d"),
        );
        assert_eq!(anchor, Some(PathBuf::from("b")));
        assert_eq!(focus, PathBuf::from("d"));
        assert_eq!(selected.len(), 3);
        assert!(selected.contains(Path::new("b")));
        assert!(selected.contains(Path::new("c")));
        assert!(selected.contains(Path::new("d")));

        let (selected, _, _) = select_sidebar_path_range(
            &ordered,
            Some(Path::new("d")),
            Some(Path::new("d")),
            Path::new("b"),
        );
        assert_eq!(selected.len(), 3);
    }

    #[test]
    fn missing_anchor_falls_back_to_target_and_sets_anchor() {
        let ordered = vec![PathBuf::from("a"), PathBuf::from("b")];
        let (selected, anchor, focus) =
            select_sidebar_path_range(&ordered, None, None, Path::new("b"));
        assert_eq!(selected, HashSet::from([PathBuf::from("b")]));
        assert_eq!(anchor, Some(PathBuf::from("b")));
        assert_eq!(focus, PathBuf::from("b"));
    }

    #[test]
    fn focused_path_can_supply_the_range_anchor_without_setting_selection_anchor() {
        let ordered = vec![PathBuf::from("a"), PathBuf::from("b"), PathBuf::from("c")];
        let (selected, anchor, focus) =
            select_sidebar_path_range(&ordered, None, Some(Path::new("a")), Path::new("c"));
        assert_eq!(selected.len(), 3);
        assert_eq!(anchor, None);
        assert_eq!(focus, PathBuf::from("c"));
    }
}
