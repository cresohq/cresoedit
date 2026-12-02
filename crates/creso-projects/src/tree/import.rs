//! Imports clipboard data and external files into an open project.

use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use tempfile::{Builder, NamedTempFile};

use super::{MAX_DUPLICATE_ATTEMPTS, copy_dir_contents, duplicate_path, validate_entry_name};
use crate::ProjectError;

/// Copies a file or directory into the project, adding a copy suffix on name collisions.
///
/// # Errors
///
/// Returns an error if the destination resolves outside the project, a directory
/// would be copied into itself, or a filesystem operation fails.
pub fn import_entry_into_dir(
    source: &Path,
    target_dir: &Path,
    project_root: &Path,
) -> Result<PathBuf, ProjectError> {
    let root = project_root.canonicalize()?;
    let target_dir = import_directory(target_dir, &root)?;
    let source = source.canonicalize()?;
    let is_dir = source.is_dir();
    if source == root || (is_dir && target_dir.starts_with(&source)) {
        return Err(ProjectError::InvalidDirectory(source));
    }
    let name = source
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| ProjectError::InvalidEntryName(source.display().to_string()))?;

    if is_dir {
        return import_directory_contents(&source, &target_dir, name);
    }

    let temp = import_temp_file(&target_dir)?;
    fs::copy(&source, temp.path())?;
    persist_import(temp, &target_dir, name)
}

/// Writes bytes as a new project file, adding a copy suffix on name collisions.
///
/// # Errors
///
/// Returns an error if the name is invalid, the destination resolves outside the
/// project, or a filesystem operation fails.
pub fn import_bytes_into_dir(
    bytes: &[u8],
    name: &str,
    target_dir: &Path,
    project_root: &Path,
) -> Result<PathBuf, ProjectError> {
    let name = validate_entry_name(name)?;
    let target_dir = import_directory(target_dir, &project_root.canonicalize()?)?;
    let mut temp = import_temp_file(&target_dir)?;
    temp.write_all(bytes)?;
    persist_import(temp, &target_dir, name)
}

fn import_directory(target_dir: &Path, root: &Path) -> Result<PathBuf, ProjectError> {
    let dir = target_dir.canonicalize()?;
    if !dir.starts_with(root) {
        return Err(ProjectError::OutsideProjectRoot(dir));
    }
    if !dir.is_dir() {
        return Err(ProjectError::InvalidDirectory(dir));
    }
    Ok(dir)
}

fn import_temp_file(dir: &Path) -> io::Result<NamedTempFile> {
    Builder::new().prefix(".creso-tmp-").tempfile_in(dir)
}

fn persist_import(
    mut temp: NamedTempFile,
    dir: &Path,
    name: &str,
) -> Result<PathBuf, ProjectError> {
    for path in import_candidates(dir, name, false) {
        match temp.persist_noclobber(&path) {
            Ok(_) => return Ok(path),
            Err(err) if err.error.kind() == io::ErrorKind::AlreadyExists => temp = err.file,
            Err(err) => return Err(err.error.into()),
        }
    }
    Err(ProjectError::AlreadyExists(dir.join(name)))
}

fn import_directory_contents(
    source: &Path,
    target_dir: &Path,
    name: &str,
) -> Result<PathBuf, ProjectError> {
    for path in import_candidates(target_dir, name, true) {
        match fs::create_dir(&path) {
            Ok(()) => {
                if let Err(err) = copy_dir_contents(source, &path) {
                    fs::remove_dir_all(&path)?;
                    return Err(err);
                }
                return Ok(path);
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err.into()),
        }
    }
    Err(ProjectError::AlreadyExists(target_dir.join(name)))
}

fn import_candidates<'a>(
    dir: &'a Path,
    name: &'a str,
    is_dir: bool,
) -> impl Iterator<Item = PathBuf> + 'a {
    std::iter::once(dir.join(name)).chain(
        (1..=MAX_DUPLICATE_ATTEMPTS).map(move |attempt| duplicate_path(dir, name, is_dir, attempt)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_bytes_create_unique_files_and_stay_inside_the_project()
    -> Result<(), Box<dyn std::error::Error>> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("repo").join("screens");
        fs::create_dir_all(&root)?;
        let first = import_bytes_into_dir(b"first", "Screenshot.png", &root, &root)?;
        let second = import_bytes_into_dir(b"second", "Screenshot.png", &root, &root)?;

        assert_eq!(first, root.canonicalize()?.join("Screenshot.png"));
        assert_eq!(second, root.canonicalize()?.join("Screenshot copy.png"));
        assert_eq!(fs::read(first)?, b"first");
        assert_eq!(fs::read(second)?, b"second");
        assert_eq!(fs::read_dir(&root)?.count(), 2);
        assert!(import_bytes_into_dir(b"third", "../outside.png", &root, &root).is_err());
        assert!(import_bytes_into_dir(b"third", "outside.png", temp.path(), &root).is_err());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn importing_a_file_cannot_follow_a_dangling_destination_symlink()
    -> Result<(), Box<dyn std::error::Error>> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().join("repo");
        fs::create_dir(&root)?;
        let outside_target = temp.path().join("outside.txt");
        let source = temp.path().join("notes.txt");
        fs::write(&source, "copied from Finder")?;
        std::os::unix::fs::symlink(&outside_target, root.join("notes.txt"))?;

        let copied = import_entry_into_dir(&source, &root, &root)?;
        assert_eq!(copied, root.canonicalize()?.join("notes copy.txt"));
        assert_eq!(fs::read_to_string(copied)?, "copied from Finder");
        assert!(!outside_target.exists());
        Ok(())
    }
}
