use super::CresoWorkspace;
use crate::git_panel::SidebarTab;
use creso_core::Document;
use creso_kit::{ClickEvent, Context, Window};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

/// Clears every expanded Explorer folder path. Returns `true` when anything was collapsed.
pub(crate) fn clear_expanded_explorer_dirs(expanded_dirs: &mut HashSet<PathBuf>) -> bool {
    if expanded_dirs.is_empty() {
        return false;
    }
    expanded_dirs.clear();
    true
}

/// Whether a click on a compact-folder segment (`a/b/c`) should toggle expand/collapse.
///
/// The leaf segment always toggles (same as a normal folder row). Intermediate segments
/// stay select-only while the chain is collapsed (so New File / rename can target them),
/// but toggle once the row is expanded so clicking the first folder can collapse it again.
pub(crate) const fn compact_segment_click_should_toggle(
    is_last: bool,
    is_double_click: bool,
    row_is_expanded: bool,
) -> bool {
    is_last || is_double_click || row_is_expanded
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

/// Whether dropping `sources` into `target_dir` would put a dragged folder into itself: the
/// target is one of the dragged entries or lies inside one. Such a drop moves nothing (dropping a
/// selection onto one of its own folders), instead of moving the other entries into it.
pub(crate) fn drop_lands_in_dragged_entry(sources: &[PathBuf], target_dir: &Path) -> bool {
    sources.iter().any(|source| target_dir.starts_with(source))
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
        self.explorer.focus_handle.focus(window, cx);
        self.modal.explorer_prompt = None;

        if mods.shift {
            self.select_sidebar_range_to(path);
            cx.notify();
            return;
        }

        if crate::actions::is_command_click(mods) {
            if self.explorer.selected_tree_paths.contains(path) {
                self.explorer.selected_tree_paths.remove(path);
            } else {
                self.explorer.selected_tree_paths.insert(path.to_path_buf());
            }
            self.explorer.focused_tree_path = Some(path.to_path_buf());
            if self.explorer.selection_anchor.is_none() {
                self.explorer.selection_anchor = Some(path.to_path_buf());
            }
            cx.notify();
            return;
        }

        self.explorer.selected_tree_paths.clear();
        self.explorer.selected_tree_paths.insert(path.to_path_buf());
        self.explorer.selection_anchor = Some(path.to_path_buf());
        self.explorer.focused_tree_path = Some(path.to_path_buf());

        if is_dir {
            self.toggle_directory(path, cx);
        } else {
            self.git.clear_active_diff();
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
        self.explorer.focus_handle.focus(window, cx);
        self.modal.explorer_prompt = None;
        self.explorer.selected_tree_paths.clear();
        self.explorer
            .selected_tree_paths
            .insert(segment_path.to_path_buf());
        self.explorer.selection_anchor = Some(segment_path.to_path_buf());
        self.explorer.focused_tree_path = Some(segment_path.to_path_buf());

        let row_is_expanded = self
            .explorer
            .visible_rows
            .rows()
            .iter()
            .find(|row| row.path == leaf_path)
            .is_some_and(|row| row.is_expanded);
        if compact_segment_click_should_toggle(is_last, event.click_count() >= 2, row_is_expanded) {
            self.toggle_directory(leaf_path, cx);
        } else {
            cx.notify();
        }
    }

    /// Expands all parent folders of the currently active document in the sidebar file tree and
    /// scrolls the tree so the file is centered when it was off-screen.
    pub(in crate::workspace) fn reveal_active_document_in_sidebar(
        &mut self,
        cx: &Context<'_, Self>,
    ) {
        let Some(path) = self
            .active_focused_document()
            .and_then(Document::path)
            .map(Path::to_path_buf)
        else {
            return;
        };
        self.reveal_path_in_sidebar(&path, cx);
    }

    /// Points the file-tree selection at the active editor document so ops (rename/delete)
    /// after dismissing a preview tab still target the open file.
    pub(in crate::workspace) fn sync_sidebar_selection_to_active_document(&mut self) {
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
        self.explorer.selected_tree_paths.clear();
        self.explorer.selected_tree_paths.insert(resolved.clone());
        self.explorer.selection_anchor = Some(resolved.clone());
        self.explorer.focused_tree_path = Some(resolved);
    }

    pub(crate) fn resolve_sidebar_path(&self, path: &Path) -> Option<PathBuf> {
        let index = self.explorer.tree.as_ref()?;
        let root = &index.root_path;
        if path.starts_with(root) {
            return Some(path.to_path_buf());
        }
        let canonical = self
            .explorer
            .canonical_paths
            .canonicalize(path)
            .unwrap_or_else(|| path.to_path_buf());
        if canonical.starts_with(root) {
            return Some(canonical);
        }
        let canonical_root = self.explorer.canonical_paths.canonicalize(root)?;
        let rel = canonical.strip_prefix(&canonical_root).ok()?;
        Some(root.join(rel))
    }

    pub(in crate::workspace) fn reveal_path_in_sidebar(
        &mut self,
        path: &Path,
        cx: &Context<'_, Self>,
    ) {
        let Some(resolved) = self.resolve_sidebar_path(path) else {
            return;
        };
        if let Some(index) = self.explorer.visible_rows.scroll_to_path(&resolved) {
            self.reveal_explorer_row(index);
            return;
        }
        let Some(index) = &self.explorer.tree else {
            return;
        };
        let root = &index.root_path;

        let mut cursor = resolved.parent();
        while let Some(dir) = cursor {
            if dir == root || !dir.starts_with(root) {
                break;
            }
            self.explorer.expanded_dirs.insert(dir.to_path_buf());
            cursor = dir.parent();
        }

        self.reveal_explorer_path(resolved, cx);
    }

    fn select_sidebar_range_to(&mut self, target: &Path) {
        let ordered: Vec<_> = self
            .explorer
            .visible_rows
            .rows()
            .iter()
            .map(|row| row.path.clone())
            .collect();
        let (selected, anchor, focused) = select_sidebar_path_range(
            &ordered,
            self.explorer.selection_anchor.as_deref(),
            self.explorer.focused_tree_path.as_deref(),
            target,
        );
        self.explorer.selected_tree_paths = selected;
        self.explorer.selection_anchor = anchor;
        self.explorer.focused_tree_path = Some(focused);
    }

    pub(in crate::workspace) fn move_sidebar_selection(
        &mut self,
        delta: isize,
        extend: bool,
        cx: &mut Context<'_, Self>,
    ) {
        let rows = self.explorer.visible_rows.rows();
        if rows.is_empty() {
            return;
        }
        let current_idx = self
            .explorer
            .focused_tree_path
            .as_deref()
            .and_then(|path| self.explorer.visible_rows.scroll_to_path(path))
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
            if self.explorer.selection_anchor.is_none() {
                self.explorer.selection_anchor = rows.get(current_idx).map(|r| r.path.clone());
            }
            self.select_sidebar_range_to(&next_path);
        } else {
            self.explorer.selected_tree_paths.clear();
            self.explorer.selected_tree_paths.insert(next_path.clone());
            self.explorer.selection_anchor = Some(next_path.clone());
            self.explorer.focused_tree_path = Some(next_path);
        }
        self.scroll_explorer_to_row(next_idx);
        cx.notify();
    }

    pub(crate) fn toggle_directory(&mut self, dir: &Path, cx: &mut Context<'_, Self>) {
        let Some(row) =
            self.explorer.visible_rows.rows().iter().find(|row| {
                row.path == dir || row.segments.iter().any(|segment| segment.path == dir)
            })
        else {
            return;
        };
        let leaf_path = row.path.clone();
        let opening = !row.is_expanded;
        let segments: Vec<PathBuf> = row
            .segments
            .iter()
            .map(|segment| segment.path.clone())
            .collect();
        for segment in segments {
            if opening {
                self.explorer.expanded_dirs.insert(segment);
            } else {
                self.explorer.expanded_dirs.remove(&segment);
            }
        }
        if opening {
            self.retry_explorer_directory(&leaf_path);
        }
        self.update_explorer(cx);
        self.save_active_project_session(cx);
        cx.notify();
    }

    /// Collapses every expanded folder in the Explorer tree for the open project.
    pub(crate) fn collapse_all_explorer_folders(
        &mut self,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        if self.explorer.tree.is_none() {
            return;
        }
        self.config.sidebar_visible = true;
        self.sidebar_tab = SidebarTab::Files;
        if !clear_expanded_explorer_dirs(&mut self.explorer.expanded_dirs) {
            self.explorer.focus_handle.focus(window, cx);
            cx.notify();
            return;
        }
        self.update_explorer(cx);
        self.save_active_project_session(cx);
        self.explorer.focus_handle.focus(window, cx);
        cx.notify();
    }

    pub(crate) fn focus_file_explorer(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        self.config.sidebar_visible = true;
        self.sidebar_tab = SidebarTab::Files;
        if self.explorer.tree.is_some() {
            self.explorer.focus_handle.focus(window, cx);
        }
        cx.notify();
    }
    pub(in crate::workspace) fn collect_selected_sidebar_paths(&self) -> Vec<PathBuf> {
        if self.explorer.selected_tree_paths.is_empty() {
            return self.explorer.focused_tree_path.iter().cloned().collect();
        }
        let mut paths: Vec<PathBuf> = self.explorer.selected_tree_paths.iter().cloned().collect();
        paths.sort();
        paths
    }
}
