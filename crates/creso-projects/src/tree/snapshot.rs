//! In-memory filesystem snapshots for sidebar Undo/Redo.

use std::fs;
use std::path::{Path, PathBuf};

use super::{
    canonicalize_root, entry_exists,
    links::{LinkKind, create_symlink},
    resolve_destination_entry, resolve_entry,
};
use crate::ProjectError;
use crate::error::SnapshotLimit;

/// Maximum total bytes captured in memory for a single sidebar undo snapshot (16 MiB).
const MAX_SNAPSHOT_BYTES: usize = 16 * 1024 * 1024;

/// In-memory snapshot of a file, symlink, or directory tree used to support sidebar Undo/Redo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FsSnapshot {
    /// Captured regular file content.
    File {
        /// Path of the regular file.
        path: PathBuf,
        /// Captured file bytes.
        bytes: Vec<u8>,
        /// Captured permissions (e.g. the Unix mode), applied again on restore.
        /// `None` keeps the default permissions of a newly created file.
        permissions: Option<fs::Permissions>,
    },
    /// Captured symbolic link and its raw link target.
    Symlink {
        /// Path of the symbolic link itself.
        path: PathBuf,
        /// Unresolved link target as stored on disk (`fs::read_link`).
        target: PathBuf,
        /// Whether the link was created for a file or a folder.
        kind: LinkKind,
    },
    /// Captured directory and its direct children.
    Dir {
        /// Path of the directory.
        path: PathBuf,
        /// Captured direct child snapshots.
        children: Vec<Self>,
        /// Captured permissions (e.g. the Unix mode), applied again after the children are
        /// restored. `None` keeps the default permissions of a newly created directory.
        permissions: Option<fs::Permissions>,
    },
}

impl FsSnapshot {
    /// Returns the root path of this snapshot.
    pub fn path(&self) -> &Path {
        match self {
            Self::File { path, .. } | Self::Symlink { path, .. } | Self::Dir { path, .. } => path,
        }
    }
}

/// Captures an in-memory snapshot of `target` (within `project_root`) up to a safe byte cap so
/// sidebar delete/create actions can be undone cleanly with `Cmd+Z`.
///
/// Symlinks (including dangling symlinks and symlinks to directories or outside targets) are
/// captured as [`FsSnapshot::Symlink`] without following their targets. Returns `Ok(None)` if
/// `target` does not exist or exceeds the in-memory snapshot limit.
///
/// # Errors
///
/// Returns [`ProjectError::OutsideProjectRoot`] if `target` lies outside `project_root`, or
/// [`ProjectError::Io`] on filesystem failure.
pub fn snapshot_entry(
    target: &Path,
    project_root: &Path,
) -> Result<Option<FsSnapshot>, ProjectError> {
    match capture_entry(target, project_root) {
        Err(ProjectError::SnapshotUnavailable { .. }) => Ok(None),
        other => other,
    }
}

/// Like [`snapshot_entry`], but reports why an existing entry cannot be captured instead of
/// returning `Ok(None)` for it. Returns `Ok(None)` only when `target` does not exist.
///
/// # Errors
///
/// Returns [`ProjectError::SnapshotUnavailable`] when `target` exists but cannot be kept in
/// memory (remote project, over the byte cap, unsupported file type), plus the errors of
/// [`snapshot_entry`].
pub fn capture_entry(
    target: &Path,
    project_root: &Path,
) -> Result<Option<FsSnapshot>, ProjectError> {
    let unavailable = |reason| ProjectError::SnapshotUnavailable {
        path: target.to_path_buf(),
        reason,
    };
    if creso_ssh::is_remote(project_root) {
        // Deleting on a host cannot be undone from a local snapshot.
        return Err(unavailable(SnapshotLimit::RemoteProject));
    }
    if !entry_exists(target) {
        return Ok(None);
    }
    let canonical_root = canonicalize_root(project_root);
    let resolved_target = resolve_entry(target, &canonical_root)?;
    let mut remaining = MAX_SNAPSHOT_BYTES;
    snapshot_recursive(&resolved_target, &mut remaining)?
        .map(Some)
        .map_err(unavailable)
}

/// Removes `paths` (in reverse order) for an Undo of their creation and returns the snapshots
/// that redo it, in the order they were removed.
///
/// Every existing entry is captured before anything is removed: if one cannot be captured,
/// nothing is removed. If a removal fails, whatever was already removed is restored (a folder
/// that was only partly removed gets its missing contents back). Remote projects are refused
/// with [`SnapshotLimit::RemoteProject`], since nothing on a host is captured locally. Missing
/// paths are skipped, and so are paths inside another path of the batch (the outer snapshot
/// already holds them).
///
/// # Errors
///
/// Returns [`ProjectError::SnapshotUnavailable`] when an entry cannot be captured, or the error
/// of the failed capture or removal.
pub fn delete_entries_with_snapshots(
    paths: &[PathBuf],
    project_root: &Path,
) -> Result<Vec<FsSnapshot>, ProjectError> {
    if creso_ssh::is_remote(project_root) {
        let path = paths.first().cloned().unwrap_or_default();
        return Err(ProjectError::SnapshotUnavailable {
            path,
            reason: SnapshotLimit::RemoteProject,
        });
    }
    let roots = outermost_paths(paths);
    let mut snapshots = Vec::with_capacity(roots.len());
    for path in roots.into_iter().rev() {
        if let Some(snapshot) = capture_entry(path, project_root)? {
            snapshots.push(snapshot);
        }
    }
    for (removed, snapshot) in snapshots.iter().enumerate() {
        if let Err(err) = super::delete_entry(snapshot.path(), project_root) {
            // The failed entry may be partly removed: put back what is missing, then the
            // entries removed before it.
            for restored in snapshots.iter().take(removed.saturating_add(1)).rev() {
                if let Err(restore_err) = restore_missing(restored, project_root) {
                    tracing::error!(
                        path = %restored.path().display(),
                        "could not restore entry after a failed Undo: {restore_err}"
                    );
                }
            }
            return Err(err);
        }
    }
    Ok(snapshots)
}

/// `paths` without duplicates and without paths nested inside another one, in their order.
fn outermost_paths(paths: &[PathBuf]) -> Vec<&PathBuf> {
    // Sorted by components, a path's descendants (and duplicates) directly follow it.
    let mut order: Vec<usize> = (0..paths.len()).collect();
    order.sort_by(|&a, &b| paths.get(a).cmp(&paths.get(b)));
    let mut keep = vec![false; paths.len()];
    let mut outer: Option<&PathBuf> = None;
    for index in order {
        let Some(path) = paths.get(index) else {
            continue;
        };
        if outer.is_some_and(|outer| path.starts_with(outer)) {
            continue;
        }
        outer = Some(path);
        if let Some(slot) = keep.get_mut(index) {
            *slot = true;
        }
    }
    paths
        .iter()
        .zip(keep)
        .filter_map(|(path, keep)| keep.then_some(path))
        .collect()
}

/// Captures `path`, or the reason it cannot be kept in memory.
fn snapshot_recursive(
    path: &Path,
    remaining: &mut usize,
) -> Result<Result<FsSnapshot, SnapshotLimit>, ProjectError> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() {
        let target = fs::read_link(path)?;
        let len = target.as_os_str().len();
        if len > *remaining {
            return Ok(Err(SnapshotLimit::TooLarge));
        }
        *remaining = remaining.saturating_sub(len);
        return Ok(Ok(FsSnapshot::Symlink {
            path: path.to_path_buf(),
            target,
            kind: LinkKind::of(&meta),
        }));
    }
    if meta.is_file() {
        let len = usize::try_from(meta.len()).unwrap_or(usize::MAX);
        if len > *remaining {
            return Ok(Err(SnapshotLimit::TooLarge));
        }
        let bytes = fs::read(path)?;
        if bytes.len() > *remaining {
            return Ok(Err(SnapshotLimit::TooLarge));
        }
        *remaining = remaining.saturating_sub(bytes.len());
        return Ok(Ok(FsSnapshot::File {
            path: path.to_path_buf(),
            bytes,
            permissions: Some(meta.permissions()),
        }));
    }
    if meta.is_dir() {
        let mut children = Vec::new();
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            match snapshot_recursive(&entry.path(), remaining)? {
                Ok(child) => children.push(child),
                Err(limit) => return Ok(Err(limit)),
            }
        }
        return Ok(Ok(FsSnapshot::Dir {
            path: path.to_path_buf(),
            children,
            permissions: Some(meta.permissions()),
        }));
    }
    Ok(Err(SnapshotLimit::UnsupportedType))
}

/// Restores a previously captured [`FsSnapshot`] back to disk strictly inside `project_root`.
///
/// # Errors
///
/// Returns [`ProjectError::OutsideProjectRoot`] if any snapshot path escapes `project_root`
/// (including through an ancestor symlink), [`ProjectError::InvalidDirectory`] if an ancestor
/// is a dangling symlink, [`ProjectError::AlreadyExists`] if the root path already exists, or
/// [`ProjectError::Io`].
pub fn restore_snapshot(snapshot: &FsSnapshot, project_root: &Path) -> Result<(), ProjectError> {
    if creso_ssh::is_remote(project_root) {
        return Err(super::remote_ops::unsupported("Restoring deleted files"));
    }
    let canonical_root = canonicalize_root(project_root);
    let resolved = resolve_snapshot_paths(snapshot, &canonical_root)?;
    if entry_exists(resolved.path()) {
        return Err(ProjectError::AlreadyExists(resolved.path().to_path_buf()));
    }
    restore_recursive(&resolved, &canonical_root)
}

enum ResolvedSnapshot<'a> {
    File {
        path: PathBuf,
        bytes: &'a [u8],
        permissions: Option<&'a fs::Permissions>,
    },
    Symlink {
        path: PathBuf,
        target: &'a Path,
        kind: LinkKind,
    },
    Dir {
        path: PathBuf,
        children: Vec<Self>,
        permissions: Option<&'a fs::Permissions>,
    },
}

impl ResolvedSnapshot<'_> {
    fn path(&self) -> &Path {
        match self {
            Self::File { path, .. } | Self::Symlink { path, .. } | Self::Dir { path, .. } => path,
        }
    }
}

fn resolve_snapshot_paths<'a>(
    snapshot: &'a FsSnapshot,
    canonical_root: &Path,
) -> Result<ResolvedSnapshot<'a>, ProjectError> {
    let resolved_path = resolve_destination_entry(snapshot.path(), canonical_root)?;
    match snapshot {
        FsSnapshot::File {
            bytes, permissions, ..
        } => Ok(ResolvedSnapshot::File {
            path: resolved_path,
            bytes,
            permissions: permissions.as_ref(),
        }),
        FsSnapshot::Symlink { target, kind, .. } => Ok(ResolvedSnapshot::Symlink {
            path: resolved_path,
            target,
            kind: *kind,
        }),
        FsSnapshot::Dir {
            children,
            permissions,
            ..
        } => {
            let mut resolved_children = Vec::with_capacity(children.len());
            for child in children {
                resolved_children.push(resolve_snapshot_paths(child, canonical_root)?);
            }
            Ok(ResolvedSnapshot::Dir {
                path: resolved_path,
                children: resolved_children,
                permissions: permissions.as_ref(),
            })
        }
    }
}

/// Like [`restore_snapshot`], but fills in only what is missing below an entry that may still
/// partly exist, without overwriting anything.
fn restore_missing(snapshot: &FsSnapshot, project_root: &Path) -> Result<(), ProjectError> {
    let canonical_root = canonicalize_root(project_root);
    let resolved = resolve_snapshot_paths(snapshot, &canonical_root)?;
    restore_missing_recursive(&resolved, &canonical_root)
}

fn restore_missing_recursive(
    snapshot: &ResolvedSnapshot<'_>,
    canonical_root: &Path,
) -> Result<(), ProjectError> {
    match snapshot {
        ResolvedSnapshot::Dir {
            path,
            children,
            permissions,
        } if entry_exists(path) => {
            for child in children {
                restore_missing_recursive(child, canonical_root)?;
            }
            if let Some(permissions) = permissions {
                fs::set_permissions(path, (*permissions).clone())?;
            }
            Ok(())
        }
        _ if entry_exists(snapshot.path()) => Ok(()),
        _ => restore_recursive(snapshot, canonical_root),
    }
}

fn restore_recursive(
    snapshot: &ResolvedSnapshot<'_>,
    canonical_root: &Path,
) -> Result<(), ProjectError> {
    let path = resolve_destination_entry(snapshot.path(), canonical_root)?;
    match snapshot {
        ResolvedSnapshot::File {
            bytes, permissions, ..
        } => {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&path, bytes)?;
            if let Some(permissions) = permissions {
                fs::set_permissions(&path, (*permissions).clone())?;
            }
        }
        ResolvedSnapshot::Symlink { target, kind, .. } => {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            create_symlink(target, &path, *kind)?;
        }
        ResolvedSnapshot::Dir {
            children,
            permissions,
            ..
        } => {
            fs::create_dir_all(&path)?;
            for child in children {
                restore_recursive(child, canonical_root)?;
            }
            // Applied after the children so a read-only directory can still be filled.
            if let Some(permissions) = permissions {
                fs::set_permissions(&path, (*permissions).clone())?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
