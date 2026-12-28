//! Everything the Explorer (the sidebar's Files tab) draws, pushed by the workspace.
//!
//! [`super::files_view::FilesView`] renders only from this model, so a workspace notification
//! that changes none of it (a status message, a Git refresh, typing in an editor) leaves the
//! Explorer alone. The rows are shared with the workspace and compared by pointer.

use std::cell::OnceCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use creso_core::Document;
use creso_kit::component::input::InputState;
use creso_kit::{Entity, FocusHandle, UniformListScrollHandle};
use creso_projects::FlatTreeRow;

use crate::file_icon_view::FileIcons;
use crate::workspace::{CresoWorkspace, ExplorerListing, ExplorerPromptKind};

/// The Explorer as last pushed by the workspace.
#[derive(Clone)]
pub(crate) struct ExplorerModel {
    /// The project root and its visible rows; `None` before a folder is opened.
    pub(super) project: Option<ExplorerProject>,
    pub(super) show_ignored: bool,
    /// Whether dragged entries slide from their rows into the card stack.
    pub(super) animate_drags: bool,
    pub(super) selected: HashSet<PathBuf>,
    /// The sorted selection a drag of a selected row carries, built on first use and shared by
    /// every selected row (and every clone of this model) until the selection changes.
    drag_selection: Rc<OnceCell<Arc<[PathBuf]>>>,
    pub(super) focused: Option<PathBuf>,
    /// The open editor's file, as the Explorer names it.
    pub(super) active: Option<PathBuf>,
    pub(super) prompt: Option<ExplorerPromptModel>,
    pub(super) pending_delete: Vec<PathBuf>,
    pub(super) icons: FileIcons,
    pub(super) focus_handle: FocusHandle,
    pub(super) scroll: UniformListScrollHandle,
}

#[derive(Clone)]
pub(super) struct ExplorerProject {
    pub(super) root: PathBuf,
    pub(super) listing: Arc<ExplorerListing>,
}

/// The inline input for creating or renaming an entry.
#[derive(Clone, PartialEq)]
pub(super) struct ExplorerPromptModel {
    pub(super) kind: ExplorerPromptKind,
    pub(super) target_path: PathBuf,
    pub(super) input: Entity<InputState>,
}

/// How an Explorer row is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TreeRowState {
    /// Accent when the row is selected and/or the open editor file.
    pub(super) accent: bool,
    /// True when the row is in the selection (drags / multi-ops).
    pub(super) selected: bool,
    pub(super) focused: bool,
}

impl PartialEq for ExplorerModel {
    fn eq(&self, other: &Self) -> bool {
        let same_project = match (&self.project, &other.project) {
            (Some(a), Some(b)) => a.root == b.root && Arc::ptr_eq(&a.listing, &b.listing),
            (None, None) => true,
            _ => false,
        };
        same_project
            && self.show_ignored == other.show_ignored
            && self.animate_drags == other.animate_drags
            && self.selected == other.selected
            && self.focused == other.focused
            && self.active == other.active
            && self.prompt == other.prompt
            && self.pending_delete == other.pending_delete
            && self.icons == other.icons
            && self.focus_handle == other.focus_handle
            && Rc::ptr_eq(&self.scroll.0, &other.scroll.0)
    }
}

impl ExplorerModel {
    pub(crate) fn from_workspace(ws: &CresoWorkspace) -> Self {
        let explorer = &ws.explorer;
        let project = explorer.tree.as_ref().map(|tree| ExplorerProject {
            root: tree.root_path.clone(),
            listing: explorer.visible_rows.listing().clone(),
        });
        let active = ws
            .active_focused_document()
            .and_then(Document::path)
            .and_then(|path| ws.resolve_sidebar_path(path));
        Self {
            project,
            show_ignored: !ws.config.explorer_respect_gitignore,
            animate_drags: ws.config.explorer_animate_drags,
            selected: explorer.selected_tree_paths.clone(),
            drag_selection: Rc::default(),
            focused: explorer.focused_tree_path.clone(),
            active,
            prompt: ws
                .modal
                .explorer_prompt
                .as_ref()
                .map(|prompt| ExplorerPromptModel {
                    kind: prompt.kind,
                    target_path: prompt.target_path.clone(),
                    input: prompt.input.clone(),
                }),
            pending_delete: ws.modal.pending_delete.clone(),
            icons: ws.file_icons(),
            focus_handle: explorer.focus_handle.clone(),
            scroll: explorer.scroll.clone(),
        }
    }

    pub(super) fn rows(&self) -> &[FlatTreeRow] {
        self.project
            .as_ref()
            .map_or(&[], |project| project.listing.rows.as_slice())
    }

    /// Why the expanded folder at `index` shows no children, if it does not.
    pub(super) fn status(&self, index: usize) -> Option<&str> {
        self.project
            .as_ref()?
            .listing
            .statuses
            .get(index)?
            .as_deref()
    }

    pub(super) fn row_state(&self, row: &FlatTreeRow) -> TreeRowState {
        row_state(
            row,
            &self.selected,
            self.focused.as_deref(),
            self.active.as_deref(),
        )
    }

    /// The paths a drag of `path` carries: the whole selection when it is part of it.
    pub(super) fn drag_paths(&self, path: &Path, is_selected: bool) -> Arc<[PathBuf]> {
        drag_paths(&self.selected, &self.drag_selection, path, is_selected)
    }

    pub(super) fn delete_prompt(&self) -> Option<String> {
        delete_prompt(&self.pending_delete)
    }
}

fn row_state(
    row: &FlatTreeRow,
    selection: &HashSet<PathBuf>,
    focused: Option<&Path>,
    active: Option<&Path>,
) -> TreeRowState {
    let matches_path =
        |path: &Path| row.path == path || row.segments.iter().any(|segment| segment.path == path);
    let selected = selection.contains(&row.path)
        || row
            .segments
            .iter()
            .any(|segment| selection.contains(&segment.path));
    let is_active_file = active.is_some_and(|path| path == row.path);
    TreeRowState {
        accent: super::explorer_row_has_accent(selected, is_active_file),
        selected,
        focused: focused.is_some_and(matches_path),
    }
}

/// The drag payload of one row. A selected row in a multi-selection shares the sorted selection
/// in `sorted`, so rendering many selected rows sorts and copies the selection once.
fn drag_paths(
    selection: &HashSet<PathBuf>,
    sorted: &OnceCell<Arc<[PathBuf]>>,
    path: &Path,
    is_selected: bool,
) -> Arc<[PathBuf]> {
    if is_selected && selection.len() > 1 {
        return Arc::clone(sorted.get_or_init(|| {
            let mut multi: Vec<PathBuf> = selection.iter().cloned().collect();
            multi.sort_unstable();
            multi.into()
        }));
    }
    Arc::from([path.to_path_buf()])
}

fn delete_prompt(pending: &[PathBuf]) -> Option<String> {
    match pending {
        [] => None,
        [path] => {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_else(|| tr!("explorer.explorer_model.item"));
            Some(tr!("explorer.explorer_model.permanently_delete", name))
        }
        paths => Some(tr!(
            "explorer.explorer_model.permanently_delete_items",
            count = paths.len()
        )),
    }
}

#[cfg(test)]
mod tests;
