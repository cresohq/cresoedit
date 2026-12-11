//! Fast `.gitignore`-aware project file tree indexing, flattening, and safe filesystem operations.

mod explorer;
mod file_create;
mod import;
mod index;
mod snapshot;

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use creso_core::LanguageId;

pub use explorer::{
    ExplorerEntry, ExplorerListing, ExplorerRows, ExplorerTree, read_explorer_directory,
};
pub use file_create::create_file;
pub use import::{import_bytes_into_dir, import_entry_into_dir};
pub use index::{
    DEFAULT_MAX_INDEX_ENTRIES, ProjectFile, ProjectIndex, scan_project_files, scan_project_tree,
};
pub use snapshot::{FsSnapshot, restore_snapshot, snapshot_entry};

use crate::ProjectError;

/// A node in the hierarchical project file tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeNode {
    /// Absolute path on disk.
    pub path: PathBuf,
    /// Display basename.
    pub name: String,
    /// `true` if this node is a directory.
    pub is_dir: bool,
    /// Direct child nodes (always empty for files).
    pub children: Vec<Self>,
}

/// One directory segment inside a compacted folder chain (e.g., `a` and `b` in `a/b`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompactSegment {
    /// Display basename of this directory segment.
    pub name: String,
    /// Absolute path on disk of this directory segment.
    pub path: PathBuf,
}

/// Flattened, visible row ready for virtualized rendering in the sidebar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlatTreeRow {
    /// Absolute path of the file or leaf directory.
    pub path: PathBuf,
    /// Display name (joined with `/` for compacted single-child folder chains).
    pub name: String,
    /// Individual directory segments when this row is a directory (length > 1 when compacted).
    pub segments: Vec<CompactSegment>,
    /// Nesting depth (`0` for direct children of the project root).
    pub depth: usize,
    /// Whether this row represents a directory.
    pub is_dir: bool,
    /// Whether this directory row is currently expanded.
    pub is_expanded: bool,
    /// Detected source language (or [`LanguageId::PlainText`] for directories).
    pub language: LanguageId,
}

/// Flattens the visible portion of `root` according to `expanded_dirs`.
pub fn flatten_visible_rows<S: std::hash::BuildHasher>(
    root: &TreeNode,
    expanded_dirs: &HashSet<PathBuf, S>,
) -> Vec<FlatTreeRow> {
    let mut rows = Vec::new();
    for child in &root.children {
        push_visible_rows(child, 0, expanded_dirs, &mut rows);
    }
    rows
}

fn push_visible_rows<S: std::hash::BuildHasher>(
    node: &TreeNode,
    depth: usize,
    expanded_dirs: &HashSet<PathBuf, S>,
    rows: &mut Vec<FlatTreeRow>,
) {
    let mut node = node;
    let mut name = node.name.clone();
    let mut segments = if node.is_dir {
        vec![CompactSegment {
            name: node.name.clone(),
            path: node.path.clone(),
        }]
    } else {
        Vec::new()
    };
    while let [child] = node.children.as_slice() {
        if !child.is_dir {
            break;
        }
        name.push('/');
        name.push_str(&child.name);
        segments.push(CompactSegment {
            name: child.name.clone(),
            path: child.path.clone(),
        });
        node = child;
    }
    let is_expanded = node.is_dir && expanded_dirs.contains(&node.path);
    let language = if node.is_dir {
        LanguageId::PlainText
    } else {
        LanguageId::from_path(&node.path)
    };

    rows.push(FlatTreeRow {
        path: node.path.clone(),
        name,
        segments,
        depth,
        is_dir: node.is_dir,
        is_expanded,
        language,
    });

    if is_expanded {
        for child in &node.children {
            push_visible_rows(child, depth + 1, expanded_dirs, rows);
        }
    }
}

/// Validates a single filename segment (rejecting empty names, slashes, and `..`).
fn validate_entry_name(name: &str) -> Result<&str, ProjectError> {
    let trimmed = name.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return Err(ProjectError::InvalidEntryName(name.to_owned()));
    }
    let mut components = Path::new(trimmed).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(_)), None) => Ok(trimmed),
        _ => Err(ProjectError::InvalidEntryName(name.to_owned())),
    }
}

/// Returns `true` if a directory entry exists at `path`, including dangling symlinks.
fn entry_exists(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

fn canonicalize_root(project_root: &Path) -> PathBuf {
    project_root
        .canonicalize()
        .unwrap_or_else(|_| project_root.to_path_buf())
}

fn is_normal_final_component(path: &Path) -> bool {
    path.file_name().is_some()
        && matches!(path.components().next_back(), Some(Component::Normal(_)))
}

fn parent_dir_or_cwd(path: &Path) -> Option<&Path> {
    path.parent().map(|parent| {
        if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        }
    })
}

/// Resolves `path` strictly within `canonical_root` by canonicalizing only its parent directory
/// and keeping the final path component, so symlinks in the last component are not followed.
fn resolve_entry(path: &Path, canonical_root: &Path) -> Result<PathBuf, ProjectError> {
    if !is_normal_final_component(path) {
        return Err(ProjectError::OutsideProjectRoot(path.to_path_buf()));
    }
    let Some(name) = path.file_name() else {
        return Err(ProjectError::OutsideProjectRoot(path.to_path_buf()));
    };
    let Some(parent) = parent_dir_or_cwd(path) else {
        return Err(ProjectError::OutsideProjectRoot(path.to_path_buf()));
    };
    let canonical_parent = parent.canonicalize()?;
    let resolved = canonical_parent.join(name);
    if resolved == canonical_root || !resolved.starts_with(canonical_root) {
        return Err(ProjectError::OutsideProjectRoot(resolved));
    }
    Ok(resolved)
}

/// Resolves a destination path strictly within `canonical_root` without following a symlink in
/// the final component. Intermediate parent directories need not exist yet; the deepest existing
/// ancestor is canonicalized and remaining segments must be normal path components.
fn resolve_destination_entry(path: &Path, canonical_root: &Path) -> Result<PathBuf, ProjectError> {
    if !is_normal_final_component(path) {
        return Err(ProjectError::OutsideProjectRoot(path.to_path_buf()));
    }
    let Some(name) = path.file_name() else {
        return Err(ProjectError::OutsideProjectRoot(path.to_path_buf()));
    };
    let Some(parent) = parent_dir_or_cwd(path) else {
        return Err(ProjectError::OutsideProjectRoot(path.to_path_buf()));
    };

    if let Ok(canonical_parent) = parent.canonicalize() {
        let resolved = canonical_parent.join(name);
        if resolved == canonical_root || !resolved.starts_with(canonical_root) {
            return Err(ProjectError::OutsideProjectRoot(resolved));
        }
        return Ok(resolved);
    }

    let mut missing_segments = vec![name.to_os_string()];
    let mut cursor = parent;
    let canonical_ancestor = loop {
        if let Ok(canonical) = cursor.canonicalize() {
            break canonical;
        }
        if entry_exists(cursor) {
            return Err(ProjectError::InvalidDirectory(cursor.to_path_buf()));
        }
        if !is_normal_final_component(cursor) {
            return Err(ProjectError::OutsideProjectRoot(path.to_path_buf()));
        }
        let Some(seg) = cursor.file_name() else {
            return Err(ProjectError::OutsideProjectRoot(path.to_path_buf()));
        };
        missing_segments.push(seg.to_os_string());
        let Some(next_parent) = parent_dir_or_cwd(cursor) else {
            return Err(ProjectError::OutsideProjectRoot(path.to_path_buf()));
        };
        cursor = next_parent;
    };

    let mut resolved = canonical_ancestor;
    for seg in missing_segments.into_iter().rev() {
        resolved.push(seg);
    }
    if resolved == canonical_root || !resolved.starts_with(canonical_root) {
        return Err(ProjectError::OutsideProjectRoot(resolved));
    }
    Ok(resolved)
}

fn create_symlink(target: &Path, link: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link)
    }
    #[cfg(not(unix))]
    {
        let _ = (target, link);
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "symlinks are not supported on this platform",
        ))
    }
}

fn copy_symlink(source: &Path, target: &Path) -> Result<(), ProjectError> {
    let link_target = fs::read_link(source)?;
    create_symlink(&link_target, target)?;
    Ok(())
}

/// Creates a new directory inside `parent_dir`.
///
/// # Errors
///
/// Returns [`ProjectError`] if `name` is invalid, the directory already exists, or I/O fails.
pub fn create_directory(parent_dir: &Path, name: &str) -> Result<PathBuf, ProjectError> {
    let clean = validate_entry_name(name)?;
    let target = parent_dir.join(clean);
    match fs::create_dir(&target) {
        Ok(()) => Ok(target),
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
            Err(ProjectError::AlreadyExists(target))
        }
        Err(err) => Err(err.into()),
    }
}

/// Renames an existing file, symlink, or directory within the same parent folder.
///
/// # Errors
///
/// Returns [`ProjectError`] if `new_name` is invalid, target exists, or rename fails.
pub fn rename_entry(from: &Path, new_name: &str) -> Result<PathBuf, ProjectError> {
    let clean = validate_entry_name(new_name)?;
    let parent = from
        .parent()
        .ok_or_else(|| ProjectError::InvalidDirectory(from.to_path_buf()))?;
    let target = parent.join(clean);
    if entry_exists(&target) {
        return Err(ProjectError::AlreadyExists(target));
    }
    fs::rename(from, &target)?;
    Ok(target)
}

/// Deletes a file, symlink, or directory strictly inside `project_root`.
///
/// Symlinks are removed without following their target (including symlinks to directories,
/// symlinks pointing outside `project_root`, and dangling symlinks). Refuses to delete
/// `project_root` itself or any path resolving outside it.
///
/// # Errors
///
/// Returns [`ProjectError::OutsideProjectRoot`] if the safety check fails, or [`ProjectError::Io`].
pub fn delete_entry(target: &Path, project_root: &Path) -> Result<(), ProjectError> {
    let canonical_root = canonicalize_root(project_root);
    let resolved_target = resolve_entry(target, &canonical_root)?;
    let meta = fs::symlink_metadata(&resolved_target)?;

    if meta.is_dir() {
        fs::remove_dir_all(&resolved_target)?;
    } else {
        fs::remove_file(&resolved_target)?;
    }
    Ok(())
}

/// Computes a forward-slash normalized path relative to `project_root` (or falls back to the
/// normalized full path if `path` lies outside `project_root`).
pub fn relative_display_path(path: &Path, project_root: &Path) -> String {
    if let Ok(rel) = path.strip_prefix(project_root) {
        return rel.to_string_lossy().replace('\\', "/");
    }

    let canonical_root = project_root
        .canonicalize()
        .unwrap_or_else(|_| project_root.to_path_buf());
    let canonical_path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());

    canonical_path
        .strip_prefix(&canonical_root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Maximum collision-avoidance suffix attempts when duplicating an entry.
const MAX_DUPLICATE_ATTEMPTS: usize = 10_000;

/// Duplicates a file, symlink, or directory into the same parent folder using a non-colliding
/// sibling name (e.g., `main.rs` -> `main copy.rs`, `main copy 2.rs`), strictly within
/// `project_root`.
///
/// Symlinks are duplicated as symlinks preserving their raw link target rather than copying the
/// target entry.
///
/// # Errors
///
/// Returns [`ProjectError::OutsideProjectRoot`] if `source` is `project_root` or resolves outside
/// it, [`ProjectError::AlreadyExists`] if no free sibling name can be allocated, or
/// [`ProjectError::Io`] on filesystem failure.
pub fn duplicate_entry(source: &Path, project_root: &Path) -> Result<PathBuf, ProjectError> {
    let canonical_root = canonicalize_root(project_root);
    let resolved_source = resolve_entry(source, &canonical_root)?;
    let meta = fs::symlink_metadata(&resolved_source)?;

    let parent = resolved_source
        .parent()
        .ok_or_else(|| ProjectError::InvalidDirectory(resolved_source.clone()))?;
    let source_name = resolved_source
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| ProjectError::InvalidEntryName(resolved_source.display().to_string()))?;
    let is_symlink = meta.file_type().is_symlink();
    let is_dir = meta.is_dir();

    let target = next_duplicate_path(parent, source_name, is_dir)?;
    if is_symlink {
        copy_symlink(&resolved_source, &target)?;
    } else if is_dir {
        copy_dir_recursive(&resolved_source, &target)?;
    } else {
        fs::copy(&resolved_source, &target)?;
    }
    Ok(target)
}

/// Copies a file, symlink, or directory `source` into `target_dir` inside `project_root`,
/// allocating a unique filename (`name copy`, `name copy 2`, …) if a collision exists.
///
/// Symlinks are copied as symlinks preserving their raw link target rather than copying the
/// target entry.
///
/// # Errors
///
/// Returns [`ProjectError::OutsideProjectRoot`] if `source` or `target_dir` resolves outside
/// `project_root`, [`ProjectError::InvalidDirectory`] if `target_dir` is not a directory or would
/// copy a directory into itself, or [`ProjectError::Io`] on filesystem failure.
pub fn copy_entry_into_dir(
    source: &Path,
    target_dir: &Path,
    project_root: &Path,
) -> Result<PathBuf, ProjectError> {
    let canonical_root = canonicalize_root(project_root);
    let resolved_source = resolve_entry(source, &canonical_root)?;
    let meta = fs::symlink_metadata(&resolved_source)?;
    let canonical_target_dir = target_dir.canonicalize()?;

    if !canonical_target_dir.starts_with(&canonical_root) {
        return Err(ProjectError::OutsideProjectRoot(canonical_target_dir));
    }
    if !canonical_target_dir.is_dir() {
        return Err(ProjectError::InvalidDirectory(canonical_target_dir));
    }
    let is_symlink = meta.file_type().is_symlink();
    let is_dir = meta.is_dir();
    if is_dir && canonical_target_dir.starts_with(&resolved_source) {
        return Err(ProjectError::InvalidDirectory(canonical_target_dir));
    }

    let source_name = resolved_source
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| ProjectError::InvalidEntryName(resolved_source.display().to_string()))?;

    let direct_target = canonical_target_dir.join(source_name);
    let target = if entry_exists(&direct_target) {
        next_duplicate_path(&canonical_target_dir, source_name, is_dir)?
    } else {
        direct_target
    };

    if is_symlink {
        copy_symlink(&resolved_source, &target)?;
    } else if is_dir {
        copy_dir_recursive(&resolved_source, &target)?;
    } else {
        fs::copy(&resolved_source, &target)?;
    }
    Ok(target)
}

/// Moves a file, symlink, or directory `source` into `target_dir` strictly inside `project_root`.
///
/// Symlinks are moved as symlinks without following their target. Returns `Ok(resolved_source)`
/// unchanged when `source` is already a direct child of `target_dir`.
///
/// # Errors
///
/// Returns [`ProjectError::OutsideProjectRoot`] if either path resolves outside `project_root`,
/// [`ProjectError::InvalidDirectory`] if `target_dir` is not a directory or is inside `source`,
/// [`ProjectError::AlreadyExists`] if a sibling with the same name already exists in `target_dir`,
/// or [`ProjectError::Io`] on filesystem failure.
pub fn move_entry_into_dir(
    source: &Path,
    target_dir: &Path,
    project_root: &Path,
) -> Result<PathBuf, ProjectError> {
    let canonical_root = canonicalize_root(project_root);
    let resolved_source = resolve_entry(source, &canonical_root)?;
    let meta = fs::symlink_metadata(&resolved_source)?;
    let canonical_target_dir = target_dir.canonicalize()?;

    if !canonical_target_dir.starts_with(&canonical_root) {
        return Err(ProjectError::OutsideProjectRoot(canonical_target_dir));
    }
    if !canonical_target_dir.is_dir() {
        return Err(ProjectError::InvalidDirectory(canonical_target_dir));
    }
    if meta.is_dir() && canonical_target_dir.starts_with(&resolved_source) {
        return Err(ProjectError::InvalidDirectory(canonical_target_dir));
    }
    if resolved_source.parent() == Some(canonical_target_dir.as_path()) {
        return Ok(resolved_source);
    }

    let source_name = resolved_source
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| ProjectError::InvalidEntryName(resolved_source.display().to_string()))?;
    let target = canonical_target_dir.join(source_name);
    if entry_exists(&target) {
        return Err(ProjectError::AlreadyExists(target));
    }
    fs::rename(&resolved_source, &target)?;
    Ok(target)
}

fn next_duplicate_path(
    parent: &Path,
    source_name: &str,
    is_dir: bool,
) -> Result<PathBuf, ProjectError> {
    (1..=MAX_DUPLICATE_ATTEMPTS)
        .map(|attempt| duplicate_path(parent, source_name, is_dir, attempt))
        .find(|candidate| !entry_exists(candidate))
        .ok_or_else(|| ProjectError::AlreadyExists(parent.join(source_name)))
}

fn duplicate_path(parent: &Path, source_name: &str, is_dir: bool, attempt: usize) -> PathBuf {
    let (stem, ext) = if is_dir {
        (source_name, None)
    } else {
        let name_path = Path::new(source_name);
        let stem = name_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(source_name);
        let ext = name_path.extension().and_then(|e| e.to_str());
        (stem, ext)
    };
    let suffix = if attempt == 1 {
        String::from(" copy")
    } else {
        format!(" copy {attempt}")
    };
    let candidate = ext.map_or_else(
        || format!("{stem}{suffix}"),
        |extension| format!("{stem}{suffix}.{extension}"),
    );
    parent.join(candidate)
}

/// Moves `from` to exact destination path `to` strictly within `project_root` (used by sidebar
/// Undo/Redo for renames and moves).
///
/// Symlinks are moved as symlinks without following their target.
///
/// # Errors
///
/// Returns [`ProjectError::OutsideProjectRoot`], [`ProjectError::InvalidDirectory`],
/// [`ProjectError::AlreadyExists`], or [`ProjectError::Io`].
pub fn move_entry_exact(from: &Path, to: &Path, project_root: &Path) -> Result<(), ProjectError> {
    let canonical_root = canonicalize_root(project_root);
    let resolved_from = resolve_entry(from, &canonical_root)?;
    let meta = fs::symlink_metadata(&resolved_from)?;
    let resolved_to = resolve_destination_entry(to, &canonical_root)?;

    if meta.is_dir() && resolved_to.starts_with(&resolved_from) {
        return Err(ProjectError::InvalidDirectory(resolved_to));
    }
    if entry_exists(&resolved_to) {
        return Err(ProjectError::AlreadyExists(resolved_to));
    }
    if let Some(parent) = resolved_to.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::rename(&resolved_from, &resolved_to)?;
    Ok(())
}

fn copy_dir_recursive(source: &Path, target: &Path) -> Result<(), ProjectError> {
    fs::create_dir(target)?;
    copy_dir_contents(source, target)
}

fn copy_dir_contents(source: &Path, target: &Path) -> Result<(), ProjectError> {
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let src_path = entry.path();
        let dst_path = target.join(entry.file_name());
        if file_type.is_symlink() {
            copy_symlink(&src_path, &dst_path)?;
        } else if file_type.is_dir() {
            copy_dir_recursive(&src_path, &dst_path)?;
        } else if file_type.is_file() {
            fs::copy(&src_path, &dst_path)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
