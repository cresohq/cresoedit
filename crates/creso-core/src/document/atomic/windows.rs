//! Replacing a saved file on Windows with `ReplaceFile`.
//!
//! A rename would give the saved file its folder's inherited access list and drop its own
//! entries, named streams (such as the "downloaded from the internet" mark), and creation time.
//! `ReplaceFile` swaps the content in atomically and carries all of these over from the old file.
//! It is told to keep the old file under a backup name while it works, so whatever step fails,
//! the old file is still there to move back. The backup name is a file the save creates itself
//! first, so no other file is ever overwritten, moved, or removed.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use winsafe::co;

use crate::sharing;

/// `ERROR_ACCESS_DENIED`: what a save reports when the old or the new file could not be moved.
const ACCESS_DENIED: i32 = 5;

/// Errors of file systems without `ReplaceFile` support (some network shares and FAT drives):
/// `ERROR_INVALID_FUNCTION`, `ERROR_NOT_SUPPORTED`, `ERROR_INVALID_PARAMETER`,
/// `ERROR_CALL_NOT_IMPLEMENTED`. They are reported as [`cannot_keep_metadata`], so the caller
/// writes into the file instead of renaming, which would drop its permissions and streams.
const UNSUPPORTED: [u32; 4] = [1, 50, 87, 120];

/// How many backup names a save tries before it gives up.
const BACKUP_ATTEMPTS: u32 = 16;

/// Replaces `path` with the written file at `temp`, keeping `path`'s access list, named streams,
/// creation time, and attributes. `backup_name(attempt)` proposes names next to `path` for the
/// old file while the replacement runs; the first one that does not exist yet is created (and
/// so owned) by this save, and it is gone afterwards.
///
/// On failure `path` keeps its old content under its own name and `temp` is left for the caller
/// to remove. Where the file cannot be replaced with its metadata (a file system without
/// `ReplaceFile`, a name that is not Unicode) nothing changes and the caller has to write into the
/// file itself.
///
/// # Errors
///
/// The error of `ReplaceFile`; one where a file could not be removed or moved (it is in use or its
/// permissions deny it) is reported as access denied, and the caller may try again. When the old
/// file could not be moved back, the error has no system code, so nobody retries over it. [`io::ErrorKind::Unsupported`] when the
/// metadata cannot be kept, and an error when no free backup name was found.
pub(super) fn replace_keeping_metadata(
    temp: &Path,
    path: &Path,
    backup_name: impl Fn(u32) -> PathBuf,
) -> io::Result<()> {
    let (Some(target), Some(replacement)) = (extended(path), extended(temp)) else {
        // `ReplaceFile` takes Unicode text; only a rename reaches such a name.
        return Err(cannot_keep_metadata());
    };
    let backup = claim_backup(backup_name)?;
    let Some(kept) = extended(&backup) else {
        remove_own(&backup);
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "backup name is not Unicode",
        ));
    };
    match winsafe::ReplaceFile(&target, &replacement, Some(&kept), no_flags()) {
        Ok(()) => {
            remove_own(&backup);
            Ok(())
        }
        // Nothing was moved: `path` was gone before, and the backup is still this save's empty file.
        Err(co::ERROR::FILE_NOT_FOUND) => {
            remove_own(&backup);
            Err(io::ErrorKind::NotFound.into())
        }
        Err(error) => {
            restore(path, &backup)?;
            Err(error_for(error.raw()))
        }
    }
}

/// The error a save reports for a failed `ReplaceFile` with the system error `code`.
fn error_for(code: u32) -> io::Error {
    if UNSUPPORTED.contains(&code) {
        tracing::debug!(code, "ReplaceFile is not supported here");
        return cannot_keep_metadata();
    }
    let not_moved = [
        co::ERROR::UNABLE_TO_REMOVE_REPLACED,
        co::ERROR::UNABLE_TO_MOVE_REPLACEMENT,
        co::ERROR::UNABLE_TO_MOVE_REPLACEMENT_2,
    ];
    if not_moved.iter().any(|error| error.raw() == code) {
        return io::Error::from_raw_os_error(ACCESS_DENIED);
    }
    io::Error::from_raw_os_error(i32::try_from(code).unwrap_or(i32::MAX))
}

/// A replacement that would lose the file's own permissions, streams, or creation time.
fn cannot_keep_metadata() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "the file cannot be replaced here without losing its permissions and attributes; it was not changed",
    )
}

/// No `REPLACEFILE` flags: errors merging the old file's metadata fail the save instead of being
/// ignored, and write-through (unsupported on some systems) is left to the flush before it.
fn no_flags() -> co::REPLACEFILE {
    co::REPLACEFILE::default()
}

/// Creates the first free name `backup_name` proposes as an empty file of this save. A name
/// that exists belongs to someone else and is skipped.
fn claim_backup(backup_name: impl Fn(u32) -> PathBuf) -> io::Result<PathBuf> {
    for attempt in 0..BACKUP_ATTEMPTS {
        let backup = backup_name(attempt);
        match File::create_new(&backup) {
            Ok(_) => return Ok(backup),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "no free name for the backup of a saved file",
    ))
}

/// Removes the backup this save created.
fn remove_own(backup: &Path) {
    if let Err(err) = sharing::retry_transient(|| fs::remove_file(backup)) {
        tracing::warn!(path = %backup.display(), %err, "Could not remove the backup of a saved file");
    }
}

/// `path` as an absolute extended-length path (`\\?\C:\…`, `\\?\UNC\server\share\…`), which
/// is not limited to 260 characters, or `None` when it is not Unicode text.
fn extended(path: &Path) -> Option<String> {
    let absolute = std::path::absolute(path).ok()?;
    let text = absolute.to_str()?;
    Some(if text.starts_with(r"\\?\") {
        text.to_owned()
    } else if let Some(share) = text.strip_prefix(r"\\") {
        format!(r"\\?\UNC\{share}")
    } else {
        format!(r"\\?\{text}")
    })
}

/// Puts the old file back under its own name when a failed `ReplaceFile` left it only under the
/// backup name; removes the backup (this save's own file) next to a file that is still in place.
fn restore(path: &Path, backup: &Path) -> io::Result<()> {
    if !backup.exists() {
        return Ok(());
    }
    if path.exists() {
        remove_own(backup);
        return Ok(());
    }
    sharing::rename(backup, path).map_err(|err| {
        tracing::error!(path = %path.display(), backup = %backup.display(), %err, "The previous version of a saved file stays under its backup name");
        io::Error::new(
            err.kind(),
            format!("the previous version is now named {}: {err}", backup.display()),
        )
    })
}

#[cfg(test)]
mod tests;
