//! Which open tabs a watcher tick reloads from disk.

use std::path::{Path, PathBuf};

use creso_core::DocumentId;
use creso_projects::ChangedPaths;

/// Selects only those open documents whose on-disk file may actually have changed since the
/// previous watcher poll, avoiding re-reading every open tab on every unrelated workspace edit.
pub(super) fn filter_open_documents_for_reload(
    open_files: Vec<(DocumentId, PathBuf)>,
    project_root: Option<&Path>,
    changed_paths: &ChangedPaths,
    project_dirty: bool,
    external_dirty: bool,
) -> Vec<(DocumentId, PathBuf)> {
    let full_project_reload =
        changed_paths.needs_rescan() || (project_dirty && changed_paths.is_empty());
    open_files
        .into_iter()
        .filter(|(_, path)| {
            let inside_project = project_root.is_some_and(|root| path.starts_with(root));
            if inside_project {
                full_project_reload || changed_paths.affects_path(path)
            } else {
                external_dirty || changed_paths.affects_path(path)
            }
        })
        .collect()
}
