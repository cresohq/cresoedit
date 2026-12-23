//! Folders next to the install folder that a setup run could not remove: `CresoEdit.setup-new-*`
//! (an unpacked version that was never swapped in), `setup-old-*` (a replaced version), and
//! `setup-failed-*` (a new version a rollback moved aside).
//!
//! Callers hold the setup lock, so no running setup uses any of them. A program can still run from
//! one, or a virus scanner read it: such a folder waits for a later run.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::files::{
    IN_USE_ATTEMPTS, IN_USE_PAUSE, is_in_use, plain_relative, remove_empty_folders,
    try_remove_listed, walk, warn_left,
};
use crate::{APP_FOLDER, Locations, MANIFEST_NAME, Manifest, Shell};

#[cfg(test)]
mod tests;

/// Deletes this run's staging folder. Everything in it came from the package.
pub(crate) fn discard_staging(staging: &Path) {
    let delete = || {
        let left = try_remove_listed(staging, &walk(staging).unwrap_or_default());
        remove_empty_folders(staging);
        left
    };
    warn_left(retry_in_use(delete, || std::thread::sleep(IN_USE_PAUSE)));
}

/// Calls `delete` until nothing is left or only files that are not in use, at most
/// [`IN_USE_ATTEMPTS`] more times with a `pause` before each. Returns what the last call left.
fn retry_in_use(
    mut delete: impl FnMut() -> Vec<(PathBuf, io::Error)>,
    mut pause: impl FnMut(),
) -> Vec<(PathBuf, io::Error)> {
    let mut left = delete();
    for _ in 0..IN_USE_ATTEMPTS {
        if !left.iter().any(|(_, err)| is_in_use(err)) {
            break;
        }
        pause();
        left = delete();
    }
    left
}

/// Deletes the files a record names, the record itself last and only once the others are gone, so
/// that a later run still knows what is setup's own. Returns the files that stay.
pub(crate) fn remove_recorded(dir: &Path, files: &[String]) -> Vec<PathBuf> {
    warn_left(try_remove_recorded(dir, files))
}

fn try_remove_recorded(dir: &Path, files: &[String]) -> Vec<(PathBuf, io::Error)> {
    let (record, others): (Vec<String>, Vec<String>) = files
        .iter()
        .cloned()
        .partition(|name| name.eq_ignore_ascii_case(MANIFEST_NAME));
    let failed = try_remove_listed(dir, &others);
    if failed.is_empty() {
        try_remove_listed(dir, &record)
    } else {
        failed
    }
}

/// Removes the staging folders of earlier runs. Setup alone writes there, so everything goes.
pub(crate) fn remove_staging(locations: &Locations, shell: &dyn Shell) {
    for dir in siblings(locations, "new") {
        let Ok(files) = walk(&dir) else { continue };
        if in_use(&dir, &files, shell) {
            continue;
        }
        try_remove_listed(&dir, &files);
        remove_empty_folders(&dir);
    }
}

/// Removes what earlier runs left of replaced and failed versions, except `current`, the backup
/// this run has dealt with. Only for after a successful install: until then such a folder may
/// hold the only working version. Files its install record does not name are the user's and stay.
pub(crate) fn remove_replaced(locations: &Locations, shell: &dyn Shell, current: Option<&Path>) {
    let old = siblings(locations, "old");
    let failed = siblings(locations, "failed");
    for dir in old.into_iter().chain(failed) {
        if current == Some(dir.as_path()) {
            continue;
        }
        let Ok(Some(record)) = Manifest::read(&dir) else {
            continue;
        };
        if !in_use(&dir, &record.files, shell) {
            // What stays now is tried again by the next run; nothing for the user to do.
            try_remove_recorded(&dir, &record.files);
        }
    }
}

fn in_use(dir: &Path, files: &[String], shell: &dyn Shell) -> bool {
    files
        .iter()
        .filter_map(|name| plain_relative(name))
        .any(|name| shell.in_use(&dir.join(name)))
}

/// The real folders next to the install folder that setup named `CresoEdit.setup-<kind>-…`.
fn siblings(locations: &Locations, kind: &str) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(locations.parent()) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| {
            entry
                .file_type()
                .is_ok_and(|kind| kind.is_dir() && !kind.is_symlink())
                && entry
                    .file_name()
                    .to_str()
                    .is_some_and(|name| is_setup_folder(name, kind))
        })
        .map(|entry| entry.path())
        .collect()
}

/// Whether `name` is `CresoEdit.setup-<kind>-<process>-<time>`, as `unique_sibling` builds it.
fn is_setup_folder(name: &str, kind: &str) -> bool {
    let number = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    name.strip_prefix(APP_FOLDER)
        .and_then(|rest| rest.strip_prefix(".setup-"))
        .and_then(|rest| rest.strip_prefix(kind))
        .and_then(|rest| rest.strip_prefix("-"))
        .and_then(|rest| rest.split_once('-'))
        .is_some_and(|(process, time)| number(process) && number(time))
}
