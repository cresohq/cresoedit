//! Imports clipboard data and external files into an open project.

use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use tempfile::{Builder, NamedTempFile};

use super::{
    MAX_DUPLICATE_ATTEMPTS, copy_dir_contents, create_symlink, duplicate_path, entry_exists,
    is_normal_final_component, parent_dir_or_cwd, validate_entry_name,
};
use crate::ProjectError;

/// Copies a file, symlink, or directory into the project, adding a copy suffix on name collisions.
///
/// Symlinks (including symlinks to directories and dangling symlinks) are imported as symlinks
/// preserving their raw link target rather than following them.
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
    if creso_ssh::is_remote(project_root) {
        return Err(super::remote_ops::unsupported(
            "Copying files into the project",
        ));
    }
    let root = project_root.canonicalize()?;
    let target_dir = import_directory(target_dir, &root)?;
    let source = resolve_import_source(source)?;
    let meta = fs::symlink_metadata(&source)?;
    let is_symlink = meta.file_type().is_symlink();
    let is_dir = meta.is_dir();

    if is_dir {
        let canonical_source = source.canonicalize()?;
        if canonical_source == root || target_dir.starts_with(&canonical_source) {
            return Err(ProjectError::InvalidDirectory(canonical_source));
        }
    }

    let name = source
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| ProjectError::InvalidEntryName(source.display().to_string()))?;

    if is_symlink {
        return import_symlink(&source, &target_dir, name);
    }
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
    if creso_ssh::is_remote(project_root) {
        return Err(super::remote_ops::unsupported(
            "Pasting files into the project",
        ));
    }
    let name = validate_entry_name(name)?;
    let target_dir = import_directory(target_dir, &project_root.canonicalize()?)?;
    let mut temp = import_temp_file(&target_dir)?;
    temp.write_all(bytes)?;
    persist_import(temp, &target_dir, name)
}

fn resolve_import_source(source: &Path) -> Result<PathBuf, ProjectError> {
    if is_normal_final_component(source)
        && let (Some(name), Some(parent)) = (source.file_name(), parent_dir_or_cwd(source))
    {
        return Ok(parent.canonicalize()?.join(name));
    }
    Ok(source.canonicalize()?)
}

fn import_symlink(source: &Path, target_dir: &Path, name: &str) -> Result<PathBuf, ProjectError> {
    let link_target = fs::read_link(source)?;
    for path in import_candidates(target_dir, name, false) {
        if entry_exists(&path) {
            continue;
        }
        match create_symlink(&link_target, &path) {
            Ok(()) => return Ok(path),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err.into()),
        }
    }
    Err(ProjectError::AlreadyExists(target_dir.join(name)))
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
mod tests;
