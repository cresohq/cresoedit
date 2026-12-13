//! Safe project-relative path handling, text reads, and atomic writes.

use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Read as _, Write as _};
use std::path::{Component, Path, PathBuf};

use creso_core::{CoreError, ReadOnlyPolicy, atomic_write_with_policy};
use creso_projects::{is_atomic_save_temp_name, path_has_always_skipped_component};

/// Content of a project file as far as local history is concerned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DiskText {
    /// The file does not exist.
    Missing,
    /// UTF-8 text within the size limit.
    Text(String),
    /// Binary, not UTF-8, too large, a directory, a link, or unreadable.
    Untrackable,
}

impl DiskText {
    /// Whether this is exactly `content` (`None` meaning "file does not exist").
    pub(crate) fn matches(&self, content: Option<&str>) -> bool {
        match (self, content) {
            (Self::Missing, None) => true,
            (Self::Text(text), Some(content)) => text == content,
            _ => false,
        }
    }
}

/// Reads a file without following symlinks.
pub(crate) fn read_text(path: &Path, max_bytes: u64) -> DiskText {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return DiskText::Missing,
        Err(_) => return DiskText::Untrackable,
    };
    if !meta.is_file() || meta.len() > max_bytes {
        return DiskText::Untrackable;
    }
    let mut bytes = Vec::new();
    let read = fs::File::open(path).and_then(|file| {
        file.take(max_bytes.saturating_add(1))
            .read_to_end(&mut bytes)
    });
    match read {
        Ok(_) => text_from_bytes(bytes, max_bytes),
        Err(err) if err.kind() == io::ErrorKind::NotFound => DiskText::Missing,
        Err(_) => DiskText::Untrackable,
    }
}

pub(crate) fn text_from_bytes(bytes: Vec<u8>, max_bytes: u64) -> DiskText {
    let too_large = u64::try_from(bytes.len()).map_or(true, |len| len > max_bytes);
    if too_large || bytes.contains(&0) {
        return DiskText::Untrackable;
    }
    String::from_utf8(bytes).map_or(DiskText::Untrackable, DiskText::Text)
}

/// Converts an absolute or root-relative path into a normalized `a/b/c` key inside the project.
pub(crate) fn relative_key(roots: &[&Path], path: &Path) -> Option<String> {
    let relative = if path.is_absolute() {
        roots.iter().find_map(|root| path.strip_prefix(root).ok())?
    } else {
        path
    };
    let mut parts = Vec::new();
    for component in relative.components() {
        match component {
            Component::Normal(name) => parts.push(name.to_str()?),
            Component::CurDir => {}
            _ => return None,
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Whether changes to this project-relative key are never recorded.
pub(crate) fn is_untracked_key(key: &str) -> bool {
    let path = Path::new(key);
    path_has_always_skipped_component(path)
        || path
            .components()
            .any(|part| part.as_os_str().eq_ignore_ascii_case(".git"))
        || path.file_name().is_some_and(is_atomic_save_temp_name)
}

/// Resolves `key` under `root`, refusing links, special files, and Git metadata.
pub(crate) fn checked_path(root: &Path, key: &str) -> io::Result<PathBuf> {
    if is_untracked_key(key) {
        return Err(io::Error::other("Path is not tracked by local history"));
    }
    let mut full = root.to_path_buf();
    let mut parts = key.split('/').peekable();
    while let Some(part) = parts.next() {
        if part.is_empty() || part == "." || part == ".." {
            return Err(io::Error::other("Path is outside the project"));
        }
        full.push(part);
        let directory = parts.peek().is_some();
        match fs::symlink_metadata(&full) {
            Ok(meta) if (directory && meta.is_dir()) || (!directory && meta.is_file()) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            _ => {
                return Err(io::Error::other("Path contains a link or special file"));
            }
        }
    }
    Ok(full)
}

/// Refuses files with unsaved editor changes.
pub(crate) fn check_protected(path: &Path, protected: &BTreeSet<PathBuf>) -> io::Result<()> {
    let canonical = path.canonicalize().ok();
    let is_protected = protected.contains(path)
        || protected
            .iter()
            .any(|p| canonical.is_some() && p.canonicalize().ok() == canonical);
    if is_protected {
        return Err(io::Error::other("File has unsaved editor changes"));
    }
    Ok(())
}

/// Writes or deletes `path` so readers never observe a partially written file.
pub(crate) fn write_content(path: &Path, content: Option<&str>) -> io::Result<()> {
    let Some(content) = content else {
        return match fs::remove_file(path) {
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        };
    };
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("Missing parent folder"))?;
    fs::create_dir_all(parent)?;
    // The editor's own save: a short temporary name (so a file whose name is near the 255-byte
    // limit can be restored), the old file's permissions, extended attributes, owner, and other
    // hard links kept, and the directory synced. Restoring is an explicit request, so a
    // read-only file is replaced as before (and stays read-only). The save writes through a
    // symlink, so one that appeared after `checked_path` cancels it.
    atomic_write_with_policy(path, ReadOnlyPolicy::Overwrite, |file| {
        file.write_all(content.as_bytes())?;
        match fs::symlink_metadata(path) {
            Ok(meta) if meta.file_type().is_symlink() => {
                Err(io::Error::other("Path contains a link or special file"))
            }
            _ => Ok(()),
        }
    })
    .map_err(CoreError::into_io_error)
}

#[cfg(test)]
mod tests;
