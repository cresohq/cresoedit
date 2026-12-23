//! File work setup does inside folders it owns. Nothing here deletes a folder with its contents:
//! files go one by one, by name, and a folder only goes once it is empty. Links and junctions are
//! never followed.

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

#[cfg(test)]
mod tests;

/// `bin/cresoedit.exe` as a path below the install folder; `None` for a name that could leave it
/// (`..`, a drive, a root, a backslash, an empty name). Install records are checked with this too,
/// so an edited record cannot point setup outside the folder.
pub(crate) fn plain_relative(name: &str) -> Option<PathBuf> {
    if name.is_empty() || name.contains(['\\', ':']) {
        return None;
    }
    let path = Path::new(name);
    path.components()
        .all(|component| matches!(component, Component::Normal(_)))
        .then(|| path.to_path_buf())
}

/// Deleting or renaming fails with "access denied" or "in use" while a file is open or running.
pub(crate) fn is_in_use(err: &io::Error) -> bool {
    err.kind() == io::ErrorKind::PermissionDenied || matches!(err.raw_os_error(), Some(5 | 32 | 33))
}

/// How often setup retries while a file is in use, and how long it waits in between (3 seconds in
/// all). Virus scanners open freshly written programs for a moment.
pub(crate) const IN_USE_ATTEMPTS: u32 = 15;
pub(crate) const IN_USE_PAUSE: std::time::Duration = std::time::Duration::from_millis(200);

/// Every file below `dir`, relative and with `/` separators, sorted. Links and junctions count as
/// files (they are listed, not entered).
pub(crate) fn walk(dir: &Path) -> io::Result<Vec<String>> {
    let mut found = Vec::new();
    walk_into(dir, "", &mut found)?;
    found.sort();
    Ok(found)
}

fn walk_into(dir: &Path, prefix: &str, found: &mut Vec<String>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let relative = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        let kind = entry.file_type()?;
        if kind.is_dir() && !kind.is_symlink() {
            walk_into(&entry.path(), &relative, found)?;
        } else {
            found.push(relative);
        }
    }
    Ok(())
}

/// Deletes the listed files below `dir`, then the folders on their way that are empty now, and
/// `dir` itself if it is empty. Other folders stay, even empty ones. Returns the files that could
/// not be deleted; names that could leave `dir` are skipped.
pub(crate) fn remove_listed(dir: &Path, files: &[String]) -> Vec<PathBuf> {
    warn_left(try_remove_listed(dir, files))
}

/// Warns about files that could not be deleted and returns their paths.
pub(crate) fn warn_left(left: Vec<(PathBuf, io::Error)>) -> Vec<PathBuf> {
    left.into_iter()
        .map(|(path, err)| {
            tracing::warn!("could not delete {}: {err}", path.display());
            path
        })
        .collect()
}

/// [`remove_listed`] with the reason for each file that stays, and without a warning about it.
pub(crate) fn try_remove_listed(dir: &Path, files: &[String]) -> Vec<(PathBuf, io::Error)> {
    let mut failed = Vec::new();
    let mut folders = BTreeSet::new();
    for name in files {
        let Some(relative) = plain_relative(name) else {
            continue;
        };
        if passes_a_link(dir, &relative) {
            tracing::warn!("not deleting {name}: a folder on its way is a link");
            continue;
        }
        folders.extend(
            relative
                .ancestors()
                .skip(1)
                .filter(|folder| !folder.as_os_str().is_empty())
                .map(Path::to_path_buf),
        );
        let path = dir.join(relative);
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => failed.push((path, err)),
        }
    }
    // Deepest first; `remove_dir` fails, as wanted, on a folder with anything left in it.
    let mut folders: Vec<PathBuf> = folders.into_iter().collect();
    folders.sort_by_key(|folder| std::cmp::Reverse(folder.components().count()));
    for folder in folders {
        let _ = fs::remove_dir(dir.join(folder));
    }
    let _ = fs::remove_dir(dir);
    failed
}

/// Empty real folders below `dir` (not `dir` itself), relative with `/` separators. Upgrades
/// carry them over like the user's files.
pub(crate) fn empty_folders(dir: &Path) -> io::Result<Vec<String>> {
    let mut found = Vec::new();
    empty_folders_into(dir, "", &mut found)?;
    found.sort();
    Ok(found)
}

fn empty_folders_into(dir: &Path, prefix: &str, found: &mut Vec<String>) -> io::Result<()> {
    let mut entries = fs::read_dir(dir)?.peekable();
    if entries.peek().is_none() && !prefix.is_empty() {
        found.push(prefix.to_owned());
        return Ok(());
    }
    for entry in entries {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() && !kind.is_symlink() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let relative = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            empty_folders_into(&entry.path(), &relative, found)?;
        }
    }
    Ok(())
}

/// Whether a folder between `dir` and `relative` is a link or junction (or not a folder), so the
/// name would reach outside `dir`.
fn passes_a_link(dir: &Path, relative: &Path) -> bool {
    let mut current = dir.to_path_buf();
    let Some(parent) = relative.parent() else {
        return false;
    };
    parent.components().any(|component| {
        current.push(component);
        fs::symlink_metadata(&current)
            .is_ok_and(|meta| meta.file_type().is_symlink() || !meta.is_dir())
    })
}

/// Removes `dir` and the folders below it that hold nothing. A folder with any file stays.
pub(crate) fn remove_empty_folders(dir: &Path) {
    let Ok(meta) = fs::symlink_metadata(dir) else {
        return;
    };
    if !meta.is_dir() || meta.file_type().is_symlink() {
        return;
    }
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            if entry
                .file_type()
                .is_ok_and(|kind| kind.is_dir() && !kind.is_symlink())
            {
                remove_empty_folders(&entry.path());
            }
        }
    }
    // Fails, as wanted, when something is still inside.
    let _ = fs::remove_dir(dir);
}

/// Moves `relative` from `from` into `to` (creating folders). Does not replace an existing file.
pub(crate) fn move_file(from: &Path, to: &Path, relative: &str) -> io::Result<bool> {
    let Some(path) = plain_relative(relative) else {
        return Ok(false);
    };
    let target = to.join(&path);
    if passes_a_link(from, &path)
        || passes_a_link(to, &path)
        || fs::symlink_metadata(&target).is_ok()
    {
        return Ok(false);
    }
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::rename(from.join(&path), &target)?;
    Ok(true)
}

/// Creates the empty folder `relative` in `to` and removes it from `from`.
pub(crate) fn move_empty_folder(from: &Path, to: &Path, relative: &str) -> io::Result<()> {
    let Some(path) = plain_relative(relative) else {
        return Ok(());
    };
    if passes_a_link(to, &path.join("x")) {
        return Ok(());
    }
    fs::create_dir_all(to.join(&path))?;
    fs::remove_dir(from.join(&path))
}

/// Whether `dir` is missing or a real folder without any file (empty subfolders are allowed, as
/// an uninstall that kept and later lost a user file leaves them).
pub(crate) fn is_missing_or_empty(dir: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(dir) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(err) => Err(err),
        Ok(meta) if meta.is_dir() && !meta.file_type().is_symlink() => Ok(walk(dir)?.is_empty()),
        Ok(_) => Ok(false),
    }
}
