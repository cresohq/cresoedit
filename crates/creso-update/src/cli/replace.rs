//! Puts a new `cresocli` in the place of the old one, which may be running.
//!
//! Windows neither replaces nor deletes the file of a running program, but renames it. So the old
//! one goes to `.cresocli.exe.old` first and is deleted once nothing runs it any more: by the next
//! update, or when the next chat starts.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use creso_core::sharing::rename;
use tracing::{debug, warn};

use crate::apply::sibling;

/// How many old programs may still run, for example one per open terminal.
const MAX_OLD: usize = 20;

/// Replaces `program` with the file `new` in the same file system. On an error, the old program is
/// still in place.
pub(super) fn replace(new: &Path, program: &Path) -> io::Result<()> {
    if cfg!(windows) {
        replace_running(new, program)
    } else {
        fs::rename(new, program)
    }
}

fn replace_running(new: &Path, program: &Path) -> io::Result<()> {
    let old = move_aside(program)?;
    rename(new, program).inspect_err(|_| {
        if let Err(err) = rename(&old, program) {
            warn!(%err, old = %old.display(), "Could not put the old cresocli back");
        }
    })?;
    clean_replaced(program);
    Ok(())
}

/// Renames `program`, so that its place is free, and returns its new path.
pub(super) fn move_aside(program: &Path) -> io::Result<PathBuf> {
    clean_replaced(program);
    let old = old_paths(program)
        .find(|old| fs::symlink_metadata(old).is_err())
        .ok_or(io::ErrorKind::ResourceBusy)?;
    rename(program, &old)?;
    Ok(old)
}

/// Deletes what earlier updates of `program` moved aside. A file that still runs stays for the next
/// time. Only Windows ever has any.
pub fn clean_replaced(program: &Path) {
    for old in old_paths(program) {
        match fs::remove_file(&old) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => {
                debug!(%err, old = %old.display(), "An old cresocli still runs");
            }
            _ => {}
        }
    }
}

/// The names for old programs next to `program`.
fn old_paths(program: &Path) -> impl Iterator<Item = PathBuf> + use<'_> {
    (0..MAX_OLD).filter_map(|number| {
        let suffix = match number {
            0 => String::from(".old"),
            number => format!(".old{number}"),
        };
        sibling(program, &suffix).ok()
    })
}

#[cfg(test)]
mod tests;
