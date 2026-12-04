//! Fast `.gitignore`-aware project file tree indexing, flattening, and safe filesystem operations.

mod explorer;
mod import;
mod index;

use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

use creso_core::LanguageId;

pub use explorer::{
    ExplorerEntry, ExplorerListing, ExplorerRows, ExplorerTree, read_explorer_directory,
};
pub use import::{import_bytes_into_dir, import_entry_into_dir};
pub use index::{
    DEFAULT_MAX_INDEX_ENTRIES, ProjectFile, ProjectIndex, scan_project_files, scan_project_tree,
};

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

/// Creates a new empty file inside `parent_dir`.
///
/// # Errors
///
/// Returns [`ProjectError`] if `name` is invalid, the file already exists, or I/O fails.
pub fn create_file(parent_dir: &Path, name: &str) -> Result<PathBuf, ProjectError> {
    let clean = validate_entry_name(name)?;
    let target = parent_dir.join(clean);
    if target.exists() {
        return Err(ProjectError::AlreadyExists(target));
    }
    fs::File::create(&target)?;
    Ok(target)
}

/// Creates a new directory inside `parent_dir`.
///
/// # Errors
///
/// Returns [`ProjectError`] if `name` is invalid, the directory already exists, or I/O fails.
pub fn create_directory(parent_dir: &Path, name: &str) -> Result<PathBuf, ProjectError> {
    let clean = validate_entry_name(name)?;
    let target = parent_dir.join(clean);
    if target.exists() {
        return Err(ProjectError::AlreadyExists(target));
    }
    fs::create_dir(&target)?;
    Ok(target)
}

/// Renames an existing file or directory within the same parent folder.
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
    if target.exists() {
        return Err(ProjectError::AlreadyExists(target));
    }
    fs::rename(from, &target)?;
    Ok(target)
}

/// Deletes a file or directory strictly inside `project_root`.
///
/// Refuses to delete `project_root` itself or any path resolving outside it.
///
/// # Errors
///
/// Returns [`ProjectError::OutsideProjectRoot`] if the safety check fails, or [`ProjectError::Io`].
pub fn delete_entry(target: &Path, project_root: &Path) -> Result<(), ProjectError> {
    let canonical_root = project_root
        .canonicalize()
        .unwrap_or_else(|_| project_root.to_path_buf());
    let canonical_target = target.canonicalize()?;

    if canonical_target == canonical_root || !canonical_target.starts_with(&canonical_root) {
        return Err(ProjectError::OutsideProjectRoot(canonical_target));
    }

    if canonical_target.is_dir() {
        fs::remove_dir_all(&canonical_target)?;
    } else {
        fs::remove_file(&canonical_target)?;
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

/// Duplicates a file or directory into the same parent folder using a non-colliding sibling name
/// (e.g., `main.rs` -> `main copy.rs`, `main copy 2.rs`), strictly within `project_root`.
///
/// # Errors
///
/// Returns [`ProjectError::OutsideProjectRoot`] if `source` is `project_root` or resolves outside
/// it, [`ProjectError::AlreadyExists`] if no free sibling name can be allocated, or
/// [`ProjectError::Io`] on filesystem failure.
pub fn duplicate_entry(source: &Path, project_root: &Path) -> Result<PathBuf, ProjectError> {
    let canonical_root = project_root
        .canonicalize()
        .unwrap_or_else(|_| project_root.to_path_buf());
    let canonical_source = source.canonicalize()?;

    if canonical_source == canonical_root || !canonical_source.starts_with(&canonical_root) {
        return Err(ProjectError::OutsideProjectRoot(canonical_source));
    }

    let parent = canonical_source
        .parent()
        .ok_or_else(|| ProjectError::InvalidDirectory(canonical_source.clone()))?;
    let source_name = canonical_source
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| ProjectError::InvalidEntryName(canonical_source.display().to_string()))?;
    let is_dir = canonical_source.is_dir();

    let target = next_duplicate_path(parent, source_name, is_dir)?;
    if is_dir {
        copy_dir_recursive(&canonical_source, &target)?;
    } else {
        fs::copy(&canonical_source, &target)?;
    }
    Ok(target)
}

/// Copies a file or directory `source` into `target_dir` inside `project_root`,
/// allocating a unique filename (`name copy`, `name copy 2`, …) if a collision exists.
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
    let canonical_root = project_root
        .canonicalize()
        .unwrap_or_else(|_| project_root.to_path_buf());
    let canonical_source = source.canonicalize()?;
    let canonical_target_dir = target_dir.canonicalize()?;

    if canonical_source == canonical_root || !canonical_source.starts_with(&canonical_root) {
        return Err(ProjectError::OutsideProjectRoot(canonical_source));
    }
    if !canonical_target_dir.starts_with(&canonical_root) {
        return Err(ProjectError::OutsideProjectRoot(canonical_target_dir));
    }
    if !canonical_target_dir.is_dir() {
        return Err(ProjectError::InvalidDirectory(canonical_target_dir));
    }
    if canonical_source.is_dir() && canonical_target_dir.starts_with(&canonical_source) {
        return Err(ProjectError::InvalidDirectory(canonical_target_dir));
    }

    let source_name = canonical_source
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| ProjectError::InvalidEntryName(canonical_source.display().to_string()))?;
    let is_dir = canonical_source.is_dir();

    let direct_target = canonical_target_dir.join(source_name);
    let target = if direct_target.exists() {
        next_duplicate_path(&canonical_target_dir, source_name, is_dir)?
    } else {
        direct_target
    };

    if is_dir {
        copy_dir_recursive(&canonical_source, &target)?;
    } else {
        fs::copy(&canonical_source, &target)?;
    }
    Ok(target)
}

/// Moves a file or directory `source` into `target_dir` strictly inside `project_root`.
///
/// Returns `Ok(canonical_source)` unchanged when `source` is already a direct child of
/// `target_dir`.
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
    let canonical_root = project_root
        .canonicalize()
        .unwrap_or_else(|_| project_root.to_path_buf());
    let canonical_source = source.canonicalize()?;
    let canonical_target_dir = target_dir.canonicalize()?;

    if canonical_source == canonical_root || !canonical_source.starts_with(&canonical_root) {
        return Err(ProjectError::OutsideProjectRoot(canonical_source));
    }
    if !canonical_target_dir.starts_with(&canonical_root) {
        return Err(ProjectError::OutsideProjectRoot(canonical_target_dir));
    }
    if !canonical_target_dir.is_dir() {
        return Err(ProjectError::InvalidDirectory(canonical_target_dir));
    }
    if canonical_source.is_dir() && canonical_target_dir.starts_with(&canonical_source) {
        return Err(ProjectError::InvalidDirectory(canonical_target_dir));
    }
    if canonical_source.parent() == Some(canonical_target_dir.as_path()) {
        return Ok(canonical_source);
    }

    let source_name = canonical_source
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| ProjectError::InvalidEntryName(canonical_source.display().to_string()))?;
    let target = canonical_target_dir.join(source_name);
    if target.exists() {
        return Err(ProjectError::AlreadyExists(target));
    }
    fs::rename(&canonical_source, &target)?;
    Ok(target)
}

fn next_duplicate_path(
    parent: &Path,
    source_name: &str,
    is_dir: bool,
) -> Result<PathBuf, ProjectError> {
    (1..=MAX_DUPLICATE_ATTEMPTS)
        .map(|attempt| duplicate_path(parent, source_name, is_dir, attempt))
        .find(|candidate| !candidate.exists())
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

/// Maximum total bytes captured in memory for a single sidebar undo snapshot (16 MiB).
const MAX_SNAPSHOT_BYTES: usize = 16 * 1024 * 1024;

/// In-memory snapshot of a file or directory tree used to support sidebar Undo/Redo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FsSnapshot {
    /// Captured regular file content.
    File { path: PathBuf, bytes: Vec<u8> },
    /// Captured directory and its direct children.
    Dir { path: PathBuf, children: Vec<Self> },
}

impl FsSnapshot {
    /// Returns the root path of this snapshot.
    pub fn path(&self) -> &Path {
        match self {
            Self::File { path, .. } | Self::Dir { path, .. } => path,
        }
    }
}

/// Captures an in-memory snapshot of `target` (within `project_root`) up to a safe byte cap so
/// sidebar delete/create actions can be undone cleanly with `Cmd+Z`.
///
/// Returns `Ok(None)` if `target` does not exist or exceeds the in-memory snapshot limit.
///
/// # Errors
///
/// Returns [`ProjectError::OutsideProjectRoot`] if `target` lies outside `project_root`, or
/// [`ProjectError::Io`] on filesystem failure.
pub fn snapshot_entry(
    target: &Path,
    project_root: &Path,
) -> Result<Option<FsSnapshot>, ProjectError> {
    if !target.exists() {
        return Ok(None);
    }
    let canonical_root = project_root
        .canonicalize()
        .unwrap_or_else(|_| project_root.to_path_buf());
    let canonical_target = target.canonicalize()?;
    if canonical_target == canonical_root || !canonical_target.starts_with(&canonical_root) {
        return Err(ProjectError::OutsideProjectRoot(canonical_target));
    }
    let mut remaining = MAX_SNAPSHOT_BYTES;
    snapshot_recursive(&canonical_target, &mut remaining)
}

fn snapshot_recursive(
    path: &Path,
    remaining: &mut usize,
) -> Result<Option<FsSnapshot>, ProjectError> {
    let meta = fs::symlink_metadata(path)?;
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
        }));
    }
    Ok(None)
}

/// Restores a previously captured [`FsSnapshot`] back to disk strictly inside `project_root`.
///
/// # Errors
///
/// Returns [`ProjectError::OutsideProjectRoot`] if any snapshot path escapes `project_root`,
/// [`ProjectError::AlreadyExists`] if the root path already exists, or [`ProjectError::Io`].
pub fn restore_snapshot(snapshot: &FsSnapshot, project_root: &Path) -> Result<(), ProjectError> {
    let canonical_root = project_root
        .canonicalize()
        .unwrap_or_else(|_| project_root.to_path_buf());
    let target = snapshot.path();
    if !target.starts_with(&canonical_root) || target == canonical_root {
        return Err(ProjectError::OutsideProjectRoot(target.to_path_buf()));
    }
    if target.exists() {
        return Err(ProjectError::AlreadyExists(target.to_path_buf()));
    }
    restore_recursive(snapshot)
}

fn restore_recursive(snapshot: &FsSnapshot) -> Result<(), ProjectError> {
    match snapshot {
        FsSnapshot::File { path, bytes } => {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(path, bytes)?;
        }
        FsSnapshot::Dir { path, children } => {
            fs::create_dir_all(path)?;
            for child in children {
                restore_recursive(child)?;
            }
        }
    }
    Ok(())
}

/// Moves `from` to exact destination path `to` strictly within `project_root` (used by sidebar
/// Undo/Redo for renames and moves).
///
/// # Errors
///
/// Returns [`ProjectError::OutsideProjectRoot`], [`ProjectError::AlreadyExists`], or
/// [`ProjectError::Io`].
pub fn move_entry_exact(from: &Path, to: &Path, project_root: &Path) -> Result<(), ProjectError> {
    let canonical_root = project_root
        .canonicalize()
        .unwrap_or_else(|_| project_root.to_path_buf());
    let canonical_from = from.canonicalize()?;
    if canonical_from == canonical_root || !canonical_from.starts_with(&canonical_root) {
        return Err(ProjectError::OutsideProjectRoot(canonical_from));
    }
    if !to.starts_with(&canonical_root) || to == canonical_root {
        return Err(ProjectError::OutsideProjectRoot(to.to_path_buf()));
    }
    if to.exists() {
        return Err(ProjectError::AlreadyExists(to.to_path_buf()));
    }
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::rename(&canonical_from, to)?;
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
        if file_type.is_dir() {
            copy_dir_recursive(&src_path, &dst_path)?;
        } else if file_type.is_file() {
            fs::copy(&src_path, &dst_path)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
