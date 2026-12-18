//! Multi-entry Explorer file operations that keep partial progress when one entry fails.
//!
//! Every function here is blocking and runs on the background executor only.

use std::path::{Path, PathBuf};

use creso_projects::{
    FsSnapshot, ProjectError, delete_entry, duplicate_entry, entry_exists, import_entry_into_dir,
    snapshot_entry,
};

/// What a sidebar delete did: snapshots and paths of deleted entries, and any error that stopped it.
#[derive(Default)]
pub(super) struct SidebarDeleteOutcome {
    pub(super) snapshots: Vec<FsSnapshot>,
    pub(super) deleted_paths: Vec<PathBuf>,
    pub(super) error: Option<ProjectError>,
}

/// Deletes `targets` under `root` in order, keeping snapshots and paths for every entry that was
/// actually removed so partial failures still support Undo and tab cleanup.
pub(super) fn delete_entries_batch(targets: Vec<PathBuf>, root: &Path) -> SidebarDeleteOutcome {
    let mut outcome = SidebarDeleteOutcome::default();
    for target in targets {
        if !entry_exists(&target) {
            continue;
        }
        let snap = snapshot_entry(&target, root).ok().flatten();
        if let Err(err) = delete_entry(&target, root) {
            outcome.error = Some(err);
            break;
        }
        if let Some(snap) = snap {
            outcome.snapshots.push(snap);
        }
        outcome.deleted_paths.push(target);
    }
    outcome
}

/// What a sidebar Duplicate or import did: the entries it created, and the error that stopped it.
#[derive(Debug, Default)]
pub(super) struct SidebarCopyOutcome {
    pub(super) created: Vec<PathBuf>,
    pub(super) error: Option<ProjectError>,
}

impl SidebarCopyOutcome {
    /// Copies each existing source with `copy` in order and stops at the first error, keeping the
    /// entries created before it so the caller can still register them for Undo.
    fn run(
        sources: Vec<PathBuf>,
        mut copy: impl FnMut(&Path) -> Result<PathBuf, ProjectError>,
    ) -> Self {
        let mut outcome = Self::default();
        for source in sources {
            if !entry_exists(&source) {
                continue;
            }
            match copy(&source) {
                Ok(created) => outcome.created.push(created),
                Err(err) => {
                    outcome.error = Some(err);
                    break;
                }
            }
        }
        outcome
    }

    /// Status line for this outcome, using `verb` ("Duplicated", "Imported") for the success and
    /// partial cases and `action` ("Duplicate", "Import") when nothing was created.
    pub(super) fn message(&self, verb: &str, action: &str) -> Result<String, String> {
        let count = self.created.len();
        let items = if count == 1 { "item" } else { "items" };
        match &self.error {
            None => Ok(format!("{verb} {count} {items}")),
            Some(err) if count > 0 => Err(format!("{verb} {count} {items} before an error: {err}")),
            Some(err) => Err(format!("{action} failed: {err}")),
        }
    }
}

/// Duplicates `sources` next to themselves under `root`, keeping the copies made before an error.
pub(super) fn duplicate_entries_batch(sources: Vec<PathBuf>, root: &Path) -> SidebarCopyOutcome {
    SidebarCopyOutcome::run(sources, |source| duplicate_entry(source, root))
}

/// Copies external `sources` into `target_dir` under `root`, keeping the copies made before an
/// error.
pub(super) fn import_entries_batch(
    sources: Vec<PathBuf>,
    target_dir: &Path,
    root: &Path,
) -> SidebarCopyOutcome {
    SidebarCopyOutcome::run(sources, |source| {
        import_entry_into_dir(source, target_dir, root)
    })
}

#[cfg(test)]
mod tests;
