//! In-memory filesystem snapshots for sidebar Undo/Redo.

use std::fs;
use std::path::{Path, PathBuf};

use super::{
    canonicalize_root, create_symlink, entry_exists, resolve_destination_entry, resolve_entry,
};
use crate::ProjectError;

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
    if creso_ssh::is_remote(project_root) {
        // Deleting on a host cannot be undone from a local snapshot.
        return Ok(None);
    }
    if !entry_exists(target) {
        return Ok(None);
    }
    let canonical_root = canonicalize_root(project_root);
    let resolved_target = resolve_entry(target, &canonical_root)?;
    let mut remaining = MAX_SNAPSHOT_BYTES;
    snapshot_recursive(&resolved_target, &mut remaining)
}

fn snapshot_recursive(
    path: &Path,
    remaining: &mut usize,
) -> Result<Option<FsSnapshot>, ProjectError> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() {
        let target = fs::read_link(path)?;
        let len = target.as_os_str().len();
        if len > *remaining {
            return Ok(None);
        }
        *remaining = remaining.saturating_sub(len);
        return Ok(Some(FsSnapshot::Symlink {
            path: path.to_path_buf(),
            target,
        }));
    }
    if meta.is_file() {
        let len = usize::try_from(meta.len()).unwrap_or(usize::MAX);
        if len > *remaining {
            return Ok(None);
        }
        let bytes = fs::read(path)?;
        *remaining = remaining.saturating_sub(bytes.len());
        return Ok(Some(FsSnapshot::File {
            path: path.to_path_buf(),
            bytes,
            permissions: Some(meta.permissions()),
        }));
    }
    if meta.is_dir() {
        let mut children = Vec::new();
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let Some(child) = snapshot_recursive(&entry.path(), remaining)? else {
                return Ok(None);
            };
            children.push(child);
        }
        return Ok(Some(FsSnapshot::Dir {
            path: path.to_path_buf(),
            children,
            permissions: Some(meta.permissions()),
        }));
    }
    Ok(None)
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
        FsSnapshot::Symlink { target, .. } => Ok(ResolvedSnapshot::Symlink {
            path: resolved_path,
            target,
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
        ResolvedSnapshot::Symlink { target, .. } => {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            create_symlink(target, &path)?;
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
