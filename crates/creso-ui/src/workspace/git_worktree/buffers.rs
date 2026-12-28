use std::collections::HashSet;
use std::io::ErrorKind;
use std::path::Path;

use creso_core::{CoreError, Document, DocumentId};

pub(super) fn affected_path<'a>(
    doc: &'a Document,
    root: &Path,
    paths: Option<&[String]>,
) -> Option<&'a Path> {
    let path = doc.path()?;
    let relative = path.strip_prefix(root).ok()?;
    paths
        .is_none_or(|paths| paths.iter().any(|entry| relative.starts_with(entry)))
        .then_some(path)
}

pub(super) fn protected_buffer(doc: &Document, saving_docs: &HashSet<DocumentId>) -> bool {
    doc.is_dirty() || saving_docs.contains(&doc.id())
}

/// Shown when a save would overwrite a change another program made to the file.
pub(crate) const CHANGED_ON_DISK_MESSAGE: creso_i18n::Key =
    tr_key!("git.buffers.this_file_changed_on_disk_save");

pub(super) fn save_block(
    path: Option<&Path>,
    target: &Path,
    active_root: Option<&Path>,
    stale: bool,
) -> Option<&'static str> {
    if active_root.is_some_and(|root| target.starts_with(root)) {
        Some(tr!("git.buffers.wait_for_the_git_operation_to"))
    } else if stale && path == Some(target) {
        Some(CHANGED_ON_DISK_MESSAGE.text())
    } else {
        None
    }
}

/// Whether a filesystem-watcher disk reload should apply to open editors.
///
/// Reloads started before a Git worktree operation (branch switch, discard, …) or while one is
/// still running must be ignored — otherwise mid-checkout snapshots can close tabs or paint the
/// previous branch's contents after the intentional worktree reload has already finished.
pub(crate) const fn accept_open_doc_reload(
    started_epoch: u64,
    current_epoch: u64,
    git_busy: bool,
) -> bool {
    !git_busy && started_epoch == current_epoch
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Reload {
    Ignore,
    /// The file was rewritten with the text the tab's unsaved edits started from.
    Unchanged,
    Updated {
        text_changed: bool,
    },
    Close,
    Preserve,
}

pub(super) fn reconcile_reload(
    doc: &mut Document,
    path: &Path,
    loaded: Result<Document, CoreError>,
) -> Reload {
    if doc.path() != Some(path) {
        return Reload::Ignore;
    }
    if doc.is_dirty() {
        return match loaded {
            Ok(loaded) if has_saved_text(doc, &loaded) => {
                doc.set_disk_stamp(loaded.disk_stamp());
                Reload::Unchanged
            }
            _ => Reload::Preserve,
        };
    }
    match loaded {
        Ok(mut loaded) => {
            let text_changed = doc.rope() != loaded.rope();
            loaded.set_id(doc.id());
            loaded.set_language(doc.language());
            *doc = loaded;
            Reload::Updated { text_changed }
        }
        Err(CoreError::Io(error)) if error.kind() == ErrorKind::NotFound => Reload::Close,
        Err(err) => {
            tracing::debug!(path = %path.display(), %err, "Kept the text of a file that cannot be read");
            Reload::Preserve
        }
    }
}

/// Whether `loaded` is the text the unsaved edits of `doc` started from.
fn has_saved_text(doc: &Document, loaded: &Document) -> bool {
    doc.can_edit_text()
        && loaded.can_edit_text()
        && !loaded.is_dirty()
        && doc.has_saved_format(loaded.line_ending(), loaded.encoding())
        && doc.saved_snapshot() == loaded.saved_snapshot()
}

#[cfg(test)]
mod tests;
