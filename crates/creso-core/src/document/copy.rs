//! Byte-for-byte Save As for documents a viewer shows without a text buffer (raster images,
//! videos): their placeholder rope is never file contents, so the file itself is copied.

use std::fs::File;
use std::io;
use std::path::Path;

use super::atomic::{ReadOnlyPolicy, atomic_write_with_policy};
use crate::CoreError;

/// What [`copy_file_contents`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileCopy {
    /// The bytes of the source were written to the target.
    Copied,
    /// The target is the source file itself; nothing was written and the file is unchanged.
    SameFile,
}

/// Copies the bytes of `source` unchanged to `target`, atomically (see
/// [`atomic_write_with_policy`]). When `target` is `source` (also through a symlink or another
/// spelling of the path), nothing is written.
///
/// # Errors
///
/// Returns [`CoreError::Io`] if `source` cannot be opened or read, or either path is on an SSH
/// host, plus every error of [`atomic_write_with_policy`] for `target`. Nothing is written
/// when `source` cannot be opened.
pub fn copy_file_contents(
    source: &Path,
    target: &Path,
    read_only: ReadOnlyPolicy,
) -> Result<FileCopy, CoreError> {
    if creso_ssh::is_remote(source) || creso_ssh::is_remote(target) {
        return Err(CoreError::Io(io::Error::new(
            io::ErrorKind::Unsupported,
            "copying files on SSH hosts is not supported",
        )));
    }
    let source_canonical = source.canonicalize()?;
    let mut reader = File::open(&source_canonical)?;
    if is_same_file(&reader, &source_canonical, target) {
        return Ok(FileCopy::SameFile);
    }
    atomic_write_with_policy(target, read_only, |file| {
        io::copy(&mut reader, file).map(drop)
    })?;
    Ok(FileCopy::Copied)
}

/// Whether `target` names the file `source` (opened as `reader`): the same canonical path, or the
/// same file on disk (a hard link, or a case variant on a case-insensitive volume). Writing
/// such a target would truncate the file while it is being read.
fn is_same_file(reader: &File, source_canonical: &Path, target: &Path) -> bool {
    let Ok(target_canonical) = target.canonicalize() else {
        return false;
    };
    if target_canonical == source_canonical {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if let (Ok(source), Ok(target)) = (reader.metadata(), target_canonical.metadata()) {
            return source.dev() == target.dev() && source.ino() == target.ino();
        }
    }
    #[cfg(windows)]
    {
        use winapi_util::file::information;
        let target = File::open(&target_canonical).and_then(|file| information(&file));
        if let (Ok(source), Ok(target)) = (information(reader), target) {
            return source.volume_serial_number() == target.volume_serial_number()
                && source.file_index() == target.file_index();
        }
    }
    #[cfg(not(any(unix, windows)))]
    let _ = reader;
    false
}

#[cfg(test)]
mod tests;
