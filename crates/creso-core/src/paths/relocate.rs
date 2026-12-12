//! One-time move of files that older versions kept in the config directory.
//!
//! On Linux, CresoEdit used to keep the window session, the Pilot store, the paired Remote
//! Companion devices, and installed add-ons in `$XDG_CONFIG_HOME/cresoedit`. They now live in the
//! state and data directories (see [`super::app_state_dir`] and [`super::app_data_dir`]), so
//! `~/.config/cresoedit` only holds settings. [`relocate_legacy_files`] moves what is still in
//! the old place on startup. On other platforms the old and new paths are the same, and nothing
//! moves.
//!
//! A move never loses data: it renames when it can, and otherwise copies to a temporary sibling,
//! renames that into place, and only then removes the original. When the target already exists,
//! both are kept and the original is left alone.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use tracing::{info, warn};

use super::{
    ADDONS_DIR_NAME, PILOT_DIR_NAME, REMOTE_DEVICES_FILE_NAME, SESSION_FILE_NAME, app_data_dir,
    app_state_dir, app_support_dir,
};

/// What [`relocate`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relocation {
    /// The source was moved to the target.
    Moved,
    /// There was nothing to move (no source, or source and target are the same path).
    NothingToMove,
    /// Both exist; the source was left where it is.
    TargetExists,
}

/// One file or folder that moved out of the config directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyMove {
    /// Where older versions kept it.
    pub from: PathBuf,
    /// Where it lives now.
    pub to: PathBuf,
    /// Whether it holds Pilot worktrees whose Git links must follow the move.
    pub holds_worktrees: bool,
}

/// The moves for the given config, data, and state directories (each already ending in
/// `cresoedit`).
#[must_use]
pub fn legacy_moves_in(config: &Path, data: &Path, state: &Path) -> Vec<LegacyMove> {
    let entry = |name: &str, base: &Path, holds_worktrees: bool| LegacyMove {
        from: config.join(name),
        to: base.join(name),
        holds_worktrees,
    };
    vec![
        entry(SESSION_FILE_NAME, state, false),
        entry(PILOT_DIR_NAME, state, true),
        entry(REMOTE_DEVICES_FILE_NAME, state, false),
        entry(ADDONS_DIR_NAME, data, false),
    ]
}

/// Moves files older versions kept in the config directory to their current place.
///
/// Runs once per start before anything reads them; it does nothing once they have moved.
/// Failures are logged and leave the old files in place.
pub fn relocate_legacy_files() {
    let moves = legacy_moves_in(&app_support_dir(), &app_data_dir(), &app_state_dir());
    for entry in moves {
        match relocate(&entry.from, &entry.to) {
            Ok(Relocation::Moved) => {
                info!(from = %entry.from.display(), to = %entry.to.display(), "Moved to its new location");
                if entry.holds_worktrees {
                    repair_worktree_links_below(&entry.from, &entry.to);
                }
            }
            Ok(Relocation::NothingToMove) => {}
            Ok(Relocation::TargetExists) => warn!(
                from = %entry.from.display(),
                to = %entry.to.display(),
                "Both the old and the new location exist; using the new one and leaving the old one alone"
            ),
            Err(err) => warn!(
                ?err,
                from = %entry.from.display(),
                to = %entry.to.display(),
                "Could not move to the new location; it stays in the old one"
            ),
        }
    }
}

/// Moves the file or folder `from` to `to`, unless `to` already exists.
///
/// Tries a rename first. When that fails (for example across file systems), copies `from` to a
/// temporary sibling of `to`, renames the copy into place, and then removes `from`. If copying
/// fails, the partial copy is removed and `from` is untouched. If only the final removal fails,
/// the move still counts: the data is complete at `to`.
///
/// # Errors
///
/// Returns I/O errors from creating the target's parent, copying, or renaming the copy.
pub fn relocate(from: &Path, to: &Path) -> io::Result<Relocation> {
    if from == to {
        return Ok(Relocation::NothingToMove);
    }
    match fs::symlink_metadata(from) {
        Ok(_) => {}
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Relocation::NothingToMove),
        Err(err) => return Err(err),
    }
    if fs::symlink_metadata(to).is_ok() {
        return Ok(Relocation::TargetExists);
    }
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    if fs::rename(from, to).is_ok() {
        return Ok(Relocation::Moved);
    }
    copy_then_remove(from, to)?;
    Ok(Relocation::Moved)
}

/// The fallback of [`relocate`] when a rename fails: copy to a temporary sibling of `to`, rename
/// it into place, then remove `from`. `from` stays untouched unless the copy is complete.
fn copy_then_remove(from: &Path, to: &Path) -> io::Result<()> {
    let partial = partial_path(to);
    if fs::symlink_metadata(&partial).is_ok() {
        remove_any(&partial)?;
    }
    if let Err(err) = copy_any(from, &partial).and_then(|()| fs::rename(&partial, to)) {
        if let Err(cleanup) = remove_any(&partial)
            && cleanup.kind() != io::ErrorKind::NotFound
        {
            warn!(?cleanup, path = %partial.display(), "Could not remove a partial copy");
        }
        return Err(err);
    }
    if let Err(err) = remove_any(from) {
        warn!(?err, path = %from.display(), "Copied to the new location but could not remove the old copy");
    }
    Ok(())
}

/// Temporary sibling of `to` that a copy is written to before it is renamed into place.
fn partial_path(to: &Path) -> PathBuf {
    let mut name = OsString::from(".");
    name.push(to.file_name().unwrap_or_default());
    name.push(".partial");
    to.with_file_name(name)
}

fn copy_any(from: &Path, to: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(from)?;
    if meta.file_type().is_symlink() {
        copy_symlink(from, to)
    } else if meta.is_dir() {
        fs::create_dir(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            copy_any(&entry.path(), &to.join(entry.file_name()))?;
        }
        fs::set_permissions(to, meta.permissions())
    } else {
        fs::copy(from, to).map(|_| ())
    }
}

#[cfg(unix)]
fn copy_symlink(from: &Path, to: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(fs::read_link(from)?, to)
}

#[cfg(not(unix))]
fn copy_symlink(from: &Path, to: &Path) -> io::Result<()> {
    fs::copy(from, to).map(|_| ())
}

fn remove_any(path: &Path) -> io::Result<()> {
    if fs::symlink_metadata(path)?.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

/// Points Git at the linked worktrees three levels below `root` (`<project>/worktrees/<issue>`
/// in the Pilot store) after `old_root` was moved there.
pub fn repair_worktree_links_below(old_root: &Path, root: &Path) {
    for project in subdirs(root) {
        for kind in subdirs(&project) {
            for worktree in subdirs(&kind) {
                let old = worktree
                    .strip_prefix(root)
                    .map_or_else(|_| worktree.clone(), |rest| old_root.join(rest));
                if let Err(err) = repair_worktree_link(&old, &worktree) {
                    warn!(?err, path = %worktree.display(), "Could not update the Git worktree link; run `git worktree repair` there");
                }
            }
        }
    }
}

fn subdirs(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir).map_or_default(|entries| {
        entries
            .filter_map(Result::ok)
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .map(|entry| entry.path())
            .collect()
    })
}

/// Rewrites the links between a linked worktree that moved from `old` to `worktree` and its
/// repository, like `git worktree repair`. Returns whether a link was written.
///
/// A linked worktree's `.git` file names its admin folder in the main repository
/// (`gitdir: <repo>/.git/worktrees/<name>`), whose `gitdir` file names the worktree's `.git`.
/// The back link always goes stale; the `.git` file only when Git wrote it relative
/// (`worktree.useRelativePaths`). Both are written as absolute paths.
///
/// # Errors
///
/// Returns I/O errors from reading the worktree's `.git` file or writing the links.
pub fn repair_worktree_link(old: &Path, worktree: &Path) -> io::Result<bool> {
    let dot_git = worktree.join(".git");
    if !fs::symlink_metadata(&dot_git).is_ok_and(|meta| meta.is_file()) {
        return Ok(false);
    }
    let content = fs::read_to_string(&dot_git)?;
    let Some(admin) = content
        .lines()
        .find_map(|line| line.strip_prefix("gitdir:"))
        .map(|path| PathBuf::from(path.trim()))
    else {
        return Ok(false);
    };
    let relative = !admin.is_absolute();
    let admin = if relative {
        normalize(&old.join(admin))
    } else {
        admin
    };
    let back_link = admin.join("gitdir");
    if !back_link.is_file() {
        return Ok(false);
    }
    let mut written = if relative {
        fs::write(&dot_git, format!("gitdir: {}\n", admin.display()))?;
        true
    } else {
        false
    };
    let expected = format!("{}\n", dot_git.display());
    if fs::read_to_string(&back_link)? != expected {
        fs::write(&back_link, expected)?;
        written = true;
    }
    Ok(written)
}

/// Resolves `.` and `..` without touching the disk (the old folder no longer exists).
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests;
