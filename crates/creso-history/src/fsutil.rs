//! Safe project-relative path handling, text reads, and atomic writes.

use std::collections::BTreeSet;
use std::fs::{self, Permissions};
use std::io::{self, Read as _, Write as _};
use std::path::{Component, Path, PathBuf};

use creso_projects::{
    ATOMIC_SAVE_TEMP_MARKER, is_atomic_save_temp_name, path_has_always_skipped_component,
};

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
    // Same marker as `creso_core::atomic_write` so the Explorer never flashes the sibling; a
    // short name so a file whose name is near the 255-byte limit can still be restored. The
    // file is created exclusively and private (`0600`) until it gets the final permissions.
    let mut temp = tempfile::Builder::new()
        .prefix(ATOMIC_SAVE_TEMP_MARKER)
        .tempfile_in(parent)?;
    temp.write_all(content.as_bytes())?;
    match fs::metadata(path) {
        Ok(meta) => temp.as_file().set_permissions(meta.permissions())?,
        Err(_) => set_new_file_permissions(temp.as_file())?,
    }
    temp.persist(path).map_err(|err| err.error)?;
    Ok(())
}

/// Temporary files are private (`0600`); restored files get the usual `0644`.
#[cfg(unix)]
fn set_new_file_permissions(file: &fs::File) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    file.set_permissions(Permissions::from_mode(0o644))
}

#[cfg(not(unix))]
fn set_new_file_permissions(_file: &fs::File) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::fs;
    use std::io;
    use std::path::Path;

    use super::{DiskText, check_protected, checked_path, read_text, relative_key, write_content};

    #[test]
    fn normalizes_keys_inside_the_project_only() {
        let root = Path::new("/repo");
        assert_eq!(
            relative_key(&[root], Path::new("/repo/src/a.rs")).as_deref(),
            Some("src/a.rs")
        );
        assert_eq!(
            relative_key(&[root], Path::new("./src/a.rs")).as_deref(),
            Some("src/a.rs")
        );
        assert_eq!(relative_key(&[root], Path::new("/other/a.rs")), None);
        assert_eq!(relative_key(&[root], Path::new("../a.rs")), None);
        assert_eq!(relative_key(&[root], Path::new("/repo")), None);
    }

    #[test]
    fn reads_text_and_rejects_binary_or_large_files() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let text = dir.path().join("a.txt");
        let binary = dir.path().join("b.bin");
        fs::write(&text, "hello\n")?;
        fs::write(&binary, [0u8, 1, 2])?;
        assert_eq!(read_text(&text, 100), DiskText::Text("hello\n".into()));
        assert_eq!(read_text(&text, 3), DiskText::Untrackable);
        assert_eq!(read_text(&binary, 100), DiskText::Untrackable);
        assert_eq!(read_text(&dir.path().join("none"), 100), DiskText::Missing);
        assert_eq!(read_text(dir.path(), 100), DiskText::Untrackable);
        Ok(())
    }

    #[test]
    fn writes_atomically_and_guards_paths() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().canonicalize()?;
        let target = checked_path(&root, "new/dir/file.txt")?;
        write_content(&target, Some("x\n"))?;
        assert_eq!(fs::read_to_string(&target)?, "x\n");
        check_protected(&target, &BTreeSet::new())?;
        assert!(check_protected(&target, &BTreeSet::from([target.clone()])).is_err());
        write_content(&target, None)?;
        assert!(!target.exists());
        assert!(checked_path(&root, "../escape").is_err());
        assert!(checked_path(&root, ".git/config").is_err());
        assert!(checked_path(&root, "node_modules/x.js").is_err());
        Ok(())
    }

    #[test]
    fn writes_a_file_whose_name_is_near_the_length_limit() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let name = format!("{}.txt", "n".repeat(246));
        assert_eq!(name.len(), 250);
        let target = dir.path().join(&name);
        write_content(&target, Some("new\n"))?;
        write_content(&target, Some("again\n"))?;
        assert_eq!(fs::read_to_string(&target)?, "again\n");
        let names = fs::read_dir(dir.path())?
            .map(|entry| entry.map(|entry| entry.file_name()))
            .collect::<io::Result<Vec<_>>>()?;
        assert_eq!(names, [std::ffi::OsString::from(name)]);
        Ok(())
    }
}
