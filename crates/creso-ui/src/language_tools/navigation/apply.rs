//! Applying a confirmed rename: every open file is checked again before anything changes, then
//! open files get their edits as one undo step each (nothing is saved), and files that are not
//! open are rewritten on disk off the UI thread when they still have the previewed content.

use std::ops::Range;
use std::path::Path;

use creso_core::{CoreError, DiskStamp};

use super::rename_plan::{self, PlanError, PlannedFile, RenamePlan, Target, content_hash};
use super::text::{self, FileText};

/// Largest file a rename rewrites on disk.
const MAX_REWRITE_BYTES: usize = 32 * 1024 * 1024;

/// What one planned file looks like when the user applies the rename.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Now {
    /// Open in an editor.
    Editor {
        /// The revision of the tool that renamed, if it follows the file.
        tool: Option<u64>,
        /// Hash of the editor's text.
        hash: u64,
        editable: bool,
    },
    /// Not open.
    Closed,
}

/// Checks every file against what it was when the preview was built.
///
/// # Errors
/// The first file that changed; the whole rename is rejected then.
pub(crate) fn check(plan: &RenamePlan, now: impl Fn(&PlannedFile) -> Now) -> Result<(), PlanError> {
    for file in &plan.files {
        match (&file.target, now(file)) {
            (
                Target::Editor { revision, hash, .. },
                Now::Editor {
                    tool,
                    hash: current,
                    editable,
                },
            ) => {
                if current != *hash {
                    return Err(PlanError::Stale);
                }
                if let Some(revision) = revision
                    && tool != Some(*revision)
                {
                    return Err(PlanError::Stale);
                }
                if !editable {
                    return Err(PlanError::ReadOnly(file.label.clone()));
                }
            }
            (Target::Editor { .. }, Now::Closed) => return Err(PlanError::Stale),
            (Target::Disk { .. }, Now::Editor { .. }) => {
                return Err(PlanError::OpenedSince(file.label.clone()));
            }
            (Target::Disk { .. }, Now::Closed) => {}
        }
    }
    Ok(())
}

/// A file on disk to rewrite.
#[derive(Debug, Clone)]
pub(crate) struct DiskWrite {
    pub(crate) path: std::path::PathBuf,
    pub(crate) label: String,
    pub(crate) hash: u64,
    pub(crate) stamp: Option<DiskStamp>,
    pub(crate) edits: Vec<(Range<usize>, String)>,
}

/// Rewrites `write.path` with its edits when it still has the previewed content: local files
/// atomically with the normal save's conflict check, `ssh://` files through their host.
/// Blocks.
///
/// # Errors
/// Why the file was left unchanged.
pub(crate) fn rewrite(write: &DiskWrite) -> Result<(), String> {
    let remote = creso_ssh::is_remote(&write.path);
    if !remote {
        creso_core::ensure_unchanged_on_disk(&write.path, write.stamp).map_err(|_| {
            tr!("language_tools.apply.changed_on_disk_since_the_preview").to_owned()
        })?;
    }
    let current = text::read_file(&write.path, MAX_REWRITE_BYTES);
    let Some(content) = current.text() else {
        return Err(rename_plan::unreadable_reason(&current).to_owned());
    };
    let updated = rewritten(content, write.hash, &write.edits)?;
    if remote {
        creso_ssh::ops::write(&write.path, updated.as_bytes()).map_err(|error| error.to_string())
    } else {
        creso_core::atomic_write(&write.path, updated.as_bytes()).map_err(|error| match error {
            CoreError::ReadOnly { .. } => {
                tr!("language_tools.apply.the_file_is_read_only").to_owned()
            }
            other => other.to_string(),
        })
    }
}

/// `content` with `edits` applied when it still hashes to `hash`.
///
/// # Errors
/// The content changed, or the edits do not fit.
pub(crate) fn rewritten(
    content: &str,
    hash: u64,
    edits: &[(Range<usize>, String)],
) -> Result<String, String> {
    if content_hash([content]) != hash {
        return Err(tr!("language_tools.apply.changed_on_disk_since_the_preview").to_owned());
    }
    rename_plan::apply_to(content, edits)
        .ok_or_else(|| tr!("language_tools.apply.the_edits_do_not_fit").to_owned())
}

/// The status message after a rename: what changed, and the files that could not be written.
pub(crate) fn report(plan: &RenamePlan, failures: &[(String, String)]) -> (String, bool) {
    let failed = |file: &PlannedFile| failures.iter().any(|(label, _)| *label == file.label);
    let written: Vec<&PlannedFile> = plan.files.iter().filter(|file| !failed(file)).collect();
    let files = written.len();
    let edits: usize = written.iter().map(|file| file.edits.len()).sum();
    let files = tr_n!("language_tools.shared.files", files);
    let changed = tr_n!("language_tools.apply.renamed", edits, files);
    if failures.is_empty() {
        let open = plan
            .files
            .iter()
            .any(|file| matches!(file.target, Target::Editor { .. }));
        let text = if open {
            tr!(
                "language_tools.apply.changed_open_files_are_not_saved",
                changed
            )
        } else {
            tr!("language_tools.apply.changed", changed)
        };
        return (text, false);
    }
    let failed: Vec<String> = failures
        .iter()
        .map(|(file, why)| format!("{file} ({why})"))
        .collect();
    (
        tr!(
            "language_tools.apply.could_not_write",
            changed,
            failed = failed.join(", ")
        ),
        true,
    )
}

/// Disk writes of a checked plan.
pub(crate) fn disk_writes(plan: &RenamePlan) -> Vec<DiskWrite> {
    plan.files
        .iter()
        .filter_map(|file| match file.target {
            Target::Disk { hash, stamp } => Some(DiskWrite {
                path: file.path.clone(),
                label: file.label.clone(),
                hash,
                stamp,
                edits: file.edits.clone(),
            }),
            Target::Editor { .. } => None,
        })
        .collect()
}

/// Reads a closed file for the preview with its stamp. Blocks.
pub(crate) fn read_for_preview(path: &Path) -> (FileText, Option<DiskStamp>) {
    let stamp = (!creso_ssh::is_remote(path))
        .then(|| DiskStamp::read(path))
        .flatten();
    (text::read_file(path, MAX_REWRITE_BYTES), stamp)
}
