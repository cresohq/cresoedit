//! Crash-safe saving of the user's files (feature `files`), the way CresoEdit saves text files.
//!
//! An extension that writes a file itself, for example a custom editor answering
//! [`crate::editors::method::SAVE`], should not write into it directly: a crash or a full disk
//! would leave half a file. Use [`atomic_write`] for bytes in memory, [`atomic_write_with`] to
//! stream them, and [`atomic_create_with`] for a file that must not exist yet:
//!
//! ```
//! use creso_extension_api::files::{self, SaveError};
//!
//! # let dir = tempfile::tempdir()?;
//! # let path = dir.path().join("data.bin");
//! match files::atomic_write(&path, b"content") {
//!     Ok(()) => {}
//!     // Nothing was written: show the message, the edits stay in memory.
//!     Err(error @ (SaveError::ReadOnly { .. } | SaveError::Locked { .. })) => println!("{error}"),
//!     Err(error) => return Err(error.into()),
//! }
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! Content goes to a sibling temporary file first, which then replaces the
//! target by rename (on Windows with `ReplaceFile`, which keeps the old file's access list, named
//! streams, and creation time), or is copied into the target in place when a new file would lose
//! what the old one was (another hard link to it, an owner or extended attributes the new file
//! cannot get).

use std::borrow::Cow;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, BufWriter, ErrorKind, Seek as _, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub use create::atomic_create_with;
pub use error::SaveError;
pub use remote::is_remote;
pub use retry::retry_transient;

mod create;
mod error;
mod remote;
mod retry;
#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix::{adopt_metadata, link_count, sync_dir, write_access};
#[cfg(windows)]
mod windows;

#[cfg(test)]
mod tests;

/// Prefix of every temporary save file; CresoEdit's Explorer and file watchers skip names
/// containing it.
///
/// Temporary files do not repeat the target's name, so a target whose name is close to the file
/// system's 255-byte limit can still be saved.
pub const ATOMIC_SAVE_TEMP_MARKER: &str = ".creso-tmp-";

/// Whether the user may write to an existing regular file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WriteAccess {
    /// The file itself is writable.
    Writable,
    /// Permissions deny writing; replacing the file is still possible.
    ReadOnly,
    /// The file is locked (immutable flag): it cannot be changed or replaced.
    #[cfg(unix)]
    Locked,
}

/// What a save does with an existing file the user has no write permission for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ReadOnlyPolicy {
    /// Write nothing and return [`SaveError::ReadOnly`].
    #[default]
    Refuse,
    /// Replace the file anyway when its directory allows it (the user confirmed). The new file
    /// keeps the old permission bits, so it stays read-only.
    Overwrite,
}

/// Writes `bytes` to a sibling temporary file, syncs it, and atomically renames it into place
/// (see [`atomic_write_with`]).
///
/// # Errors
///
/// As [`atomic_write_with`].
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), SaveError> {
    atomic_write_with(path, |file| file.write_all(bytes))
}

/// [`atomic_write_with_policy`] that refuses read-only files.
///
/// # Errors
///
/// As [`atomic_write_with_policy`].
pub fn atomic_write_with(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> io::Result<()>,
) -> Result<(), SaveError> {
    atomic_write_with_policy(path, ReadOnlyPolicy::Refuse, write)
}

/// Streams content produced by `write` into a sibling temporary file, then puts it in place.
///
/// Nothing changes on disk when `write` fails, and the temporary file (with a short name
/// independent of the target's) is removed again if any step fails.
///
/// An existing file is replaced by rename: the new file gets its permission bits, extended
/// attributes (Finder tags, ACLs, security labels), and, where permitted, its owner and group,
/// and the directory is synced afterwards so the rename survives a power loss. When the file
/// has other hard links, or the new file cannot get its owner or extended attributes, the
/// content is copied into the existing file instead, which keeps all of that (not atomic). A
/// read-only file replaced with [`ReadOnlyPolicy::Overwrite`] cannot be written in place, so
/// its other hard links keep the old content.
///
/// On Windows the file is replaced with `ReplaceFile`, which carries its own access list, named
/// streams, and creation time over to the new file. Should that stop halfway, the old file is
/// moved back, so a failed save never loses it. A file that another program holds only for a
/// moment (a virus scanner, the search index) is tried again for about 1.5 seconds.
///
/// A symlink is written through: its target is replaced and the link itself stays a link. A new
/// file gets the default permissions.
///
/// # Errors
///
/// Returns [`SaveError::ReadOnly`] if the existing file is not writable and `policy` is
/// [`ReadOnlyPolicy::Refuse`], [`SaveError::Locked`] if it is locked against any change,
/// [`SaveError::DanglingSymlink`] if `path` is a symlink whose
/// target does not exist (nothing is written in both cases), or [`SaveError::Io`] if any
/// filesystem operation (or `write`) fails.
pub fn atomic_write_with_policy(
    path: &Path,
    policy: ReadOnlyPolicy,
    write: impl FnOnce(&mut BufWriter<File>) -> io::Result<()>,
) -> Result<(), SaveError> {
    let target = SaveTarget::resolve(path, policy)?;
    let parent = parent_dir(&target.path);
    let (temp, temp_path) = create_temp(parent, target.existing.is_some())?;
    let result = fill_temp(temp, write).and_then(|temp| target.commit(temp, &temp_path));
    if let Err(err) = result {
        let _ = retry_transient(|| fs::remove_file(&temp_path));
        return Err(save_error(err, path));
    }
    Ok(())
}

/// Turns an I/O error of a save into a [`SaveError`]. On Windows a file another program holds
/// open refuses the rename or the in-place write: that is reported as [`SaveError::Locked`].
/// Windows reports such a file as "access denied" as often as with a sharing violation, so an
/// access denial counts as a lock only when the file is really held; a denial by permissions
/// stays [`SaveError::Io`] with [`ErrorKind::PermissionDenied`].
fn save_error(err: io::Error, path: &Path) -> SaveError {
    /// `ERROR_ACCESS_DENIED`.
    const ACCESS_DENIED: i32 = 5;
    /// `ERROR_SHARING_VIOLATION` and `ERROR_LOCK_VIOLATION`.
    const IN_USE: [i32; 2] = [32, 33];
    let locked = cfg!(windows)
        && match err.raw_os_error() {
            Some(code) if IN_USE.contains(&code) => true,
            Some(ACCESS_DENIED) => held_by_another_program(path),
            _ => false,
        };
    if locked {
        return SaveError::Locked {
            path: path.to_path_buf(),
        };
    }
    SaveError::Io(err)
}

/// Whether another program holds `path` open without letting others delete it. Asking for
/// delete access (and sharing everything) fails with a sharing violation exactly then; it
/// changes nothing on disk.
#[cfg(windows)]
fn held_by_another_program(path: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt as _;
    const DELETE: u32 = 0x0001_0000;
    const SHARE_ALL: u32 = 0x7;
    const SHARING_VIOLATION: i32 = 32;
    OpenOptions::new()
        .access_mode(DELETE)
        .share_mode(SHARE_ALL)
        .open(path)
        .is_err_and(|err| err.raw_os_error() == Some(SHARING_VIOLATION))
}

/// Never true outside Windows: Unix lets files that others hold open be replaced.
#[cfg(not(windows))]
const fn held_by_another_program(_path: &Path) -> bool {
    false
}

/// A temporary file name that does not depend on the target's name, so a target whose name is
/// close to the file system's limit (255 bytes) can still be saved.
fn temp_file_name(attempt: u32) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!(
        "{ATOMIC_SAVE_TEMP_MARKER}{}-{}",
        std::process::id(),
        nanos.wrapping_add(u128::from(attempt))
    )
}

/// Creates a new temporary file in `dir` with [`temp_file_name`] (see [`create_temp_named`]).
fn create_temp(dir: &Path, existing: bool) -> io::Result<(File, PathBuf)> {
    create_temp_named(dir, existing, temp_file_name)
}

/// Creates a new temporary file in `dir` named by `name(attempt)`, trying the next name when one
/// is taken. It never opens an existing file or follows a symlink planted at that name
/// (`O_EXCL`).
///
/// While it replaces an `existing` file it is private (`0600`) until it takes over that file's
/// permissions, so a private file's new content is never readable by others. A new file is
/// created with the default permissions (umask, default ACLs): the saved file gets exactly
/// these, so the temporary file shows nobody more than the saved file will.
fn create_temp_named(
    dir: &Path,
    existing: bool,
    mut name: impl FnMut(u32) -> String,
) -> io::Result<(File, PathBuf)> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(unix)]
    if existing {
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    }
    #[cfg(not(unix))]
    let _ = existing;
    let mut attempt = 0;
    loop {
        let path = dir.join(name(attempt));
        match options.open(&path) {
            Ok(file) => return Ok((file, path)),
            Err(err) if err.kind() == ErrorKind::AlreadyExists && attempt < 8 => attempt += 1,
            Err(err) => return Err(err),
        }
    }
}

/// Runs `write` into the temporary file through a buffer and returns the file.
fn fill_temp(
    temp: File,
    write: impl FnOnce(&mut BufWriter<File>) -> io::Result<()>,
) -> io::Result<File> {
    let mut writer = BufWriter::with_capacity(256 * 1024, temp);
    write(&mut writer)?;
    writer.into_inner().map_err(io::IntoInnerError::into_error)
}

/// How the written temporary file reaches the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Commit {
    /// Rename the temporary file over the target (atomic).
    Replace,
    /// Copy the content into the existing file, keeping its inode (other hard links, owner,
    /// extended attributes).
    InPlace,
}

impl Commit {
    /// Chooses how to save over an existing file. `adopt` gives the temporary file the old
    /// file's metadata and reports whether all of it was kept; it does not run for a file with
    /// other hard links that can be written in place.
    fn plan(writable: bool, links: u64, adopt: impl FnOnce() -> bool) -> Self {
        if writable && links > 1 {
            return Self::InPlace;
        }
        if adopt() || !writable {
            Self::Replace
        } else {
            Self::InPlace
        }
    }
}

/// The file a save replaces.
struct SaveTarget<'a> {
    /// The file to write: `path` itself, or a symlink's resolved target.
    path: Cow<'a, Path>,
    /// The file that is there now, or `None` for a new file.
    existing: Option<Existing>,
}

/// What a save needs to know about the file it replaces.
struct Existing {
    /// The file's metadata (permissions, link count, owner).
    metadata: Metadata,
    /// Whether the user may write to the file itself (not just to its directory).
    writable: bool,
}

impl<'a> SaveTarget<'a> {
    /// Resolves `path` with one `lstat` (plus one permission check for an existing file);
    /// symlinks cost more.
    fn resolve(path: &'a Path, policy: ReadOnlyPolicy) -> Result<Self, SaveError> {
        let meta = match fs::symlink_metadata(path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == ErrorKind::NotFound => {
                return Ok(Self {
                    path: Cow::Borrowed(path),
                    existing: None,
                });
            }
            Err(err) => return Err(SaveError::Io(err)),
        };
        let (resolved, meta) = if meta.file_type().is_symlink() {
            let resolved = fs::canonicalize(path).map_err(|source| {
                if source.kind() == ErrorKind::NotFound {
                    SaveError::DanglingSymlink {
                        link: path.to_path_buf(),
                        source,
                    }
                } else {
                    SaveError::Io(source)
                }
            })?;
            let meta = fs::metadata(&resolved)?;
            (Cow::Owned(resolved), meta)
        } else {
            (Cow::Borrowed(path), meta)
        };
        // Only regular files are checked: replacing anything else is left to the rename.
        let access = if meta.is_file() {
            write_access(&resolved, &meta)
        } else {
            WriteAccess::Writable
        };
        match (access, policy) {
            #[cfg(unix)]
            (WriteAccess::Locked, _) => {
                return Err(SaveError::Locked {
                    path: path.to_path_buf(),
                });
            }
            (WriteAccess::ReadOnly, ReadOnlyPolicy::Refuse) => {
                return Err(SaveError::ReadOnly {
                    path: path.to_path_buf(),
                });
            }
            _ => {}
        }
        let writable = access == WriteAccess::Writable;
        Ok(Self {
            path: resolved,
            existing: Some(Existing {
                metadata: meta,
                writable,
            }),
        })
    }

    /// Puts the written temporary file at `temp_path` in place of the target.
    fn commit(&self, temp: File, temp_path: &Path) -> io::Result<()> {
        let path = self.path.as_ref();
        let commit = self.existing.as_ref().map_or(Commit::Replace, |existing| {
            let meta = &existing.metadata;
            Commit::plan(
                existing.writable && meta.is_file(),
                link_count(path, meta),
                || adopt_metadata(&temp, path, meta),
            )
        });
        match commit {
            Commit::Replace => {
                temp.sync_all()?;
                drop(temp);
                replace(temp_path, path, self.existing.as_ref())?;
                // Without this, the rename itself may be lost on power loss.
                let _ = sync_dir(parent_dir(path));
            }
            Commit::InPlace => {
                copy_into(temp, path)?;
                if let Err(err) = fs::remove_file(temp_path) {
                    tracing::warn!(path = %temp_path.display(), %err, "Could not remove a temporary save file");
                }
            }
        }
        Ok(())
    }
}

/// Overwrites the file at `path` with the content of `temp`, keeping its inode.
fn copy_into(mut temp: File, path: &Path) -> io::Result<()> {
    temp.seek(SeekFrom::Start(0))?;
    let mut target = retry_transient(|| OpenOptions::new().write(true).open(path))?;
    let len = io::copy(&mut temp, &mut target)?;
    target.set_len(len)?;
    target.sync_all()
}

/// Renames the temporary file over the target.
#[cfg(unix)]
fn replace(temp_path: &Path, path: &Path, _existing: Option<&Existing>) -> io::Result<()> {
    fs::rename(temp_path, path)
}

/// Replaces the target with the temporary file (`ReplaceFile` on Windows, see
/// [`windows::replace_keeping_metadata`]). Windows refuses to replace a read-only file, so the
/// read-only attribute is cleared on both files first and set on the saved file afterwards; it is
/// put back on the old file when the replacement fails.
#[cfg(not(unix))]
fn replace(temp_path: &Path, path: &Path, existing: Option<&Existing>) -> io::Result<()> {
    let old = existing
        .map(|existing| existing.metadata.permissions())
        .filter(fs::Permissions::readonly);
    if let Some(old) = &old {
        let mut writable = old.clone();
        #[expect(
            clippy::permissions_set_readonly_false,
            reason = "built only on Windows, where this clears just the read-only attribute"
        )]
        writable.set_readonly(false);
        fs::set_permissions(temp_path, writable.clone())?;
        fs::set_permissions(path, writable)?;
    }
    let result = replace_existing(temp_path, path, existing.is_some());
    match old {
        // The saved file after success, the old one after a failure.
        Some(old) => read_only_again(result, fs::set_permissions(path, old)),
        None => result,
    }
}

/// The outcome of a read-only save once the attribute was set again: a saved file that stays
/// writable is reported instead of passing as a clean save. A failed save keeps its own error.
#[cfg(not(unix))]
fn read_only_again(saved: io::Result<()>, restored: io::Result<()>) -> io::Result<()> {
    saved?;
    restored.map_err(|err| {
        io::Error::new(
            err.kind(),
            format!(
                "the file was saved, but its read-only attribute could not be set again: {err}"
            ),
        )
    })
}

/// Puts the temporary file in place of `path`: an existing file is replaced keeping its
/// metadata, a new name is a rename. Where Windows cannot replace a file with its metadata (some
/// network shares, WSL folders), the content is written into the existing file instead: not
/// atomic, but its permissions and streams stay.
#[cfg(windows)]
fn replace_existing(temp_path: &Path, path: &Path, existing: bool) -> io::Result<()> {
    if !existing {
        return rename(temp_path, path);
    }
    let dir = parent_dir(path);
    let replaced = retry_transient(|| {
        windows::replace_keeping_metadata(temp_path, path, |attempt| {
            dir.join(format!("{}-old", temp_file_name(attempt)))
        })
    });
    match replaced {
        Err(err) if err.kind() == ErrorKind::Unsupported => write_in_place(temp_path, path),
        // Deleted since the save began: it is a new file now.
        Err(err) if err.kind() == ErrorKind::NotFound && !path.exists() => rename(temp_path, path),
        result => result,
    }
}

/// Writes the temporary file's content into the existing file at `path` and removes it.
#[cfg(windows)]
fn write_in_place(temp_path: &Path, path: &Path) -> io::Result<()> {
    copy_into(retry_transient(|| File::open(temp_path))?, path)?;
    if let Err(err) = fs::remove_file(temp_path) {
        tracing::warn!(path = %temp_path.display(), %err, "Could not remove a temporary save file");
    }
    Ok(())
}

/// Renames the temporary file into place.
#[cfg(not(any(unix, windows)))]
fn replace_existing(temp_path: &Path, path: &Path, _existing: bool) -> io::Result<()> {
    fs::rename(temp_path, path)
}

/// The folder of `path`; the current one for a bare file name.
fn parent_dir(path: &Path) -> &Path {
    path.parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

/// Renames a file, retrying Windows sharing errors.
#[cfg(windows)]
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    retry_transient(|| fs::rename(from, to))
}

/// Flushes the directory entry changes of `dir` (a rename into it) to disk.
#[cfg(not(unix))]
fn sync_dir(dir: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        OpenOptions::new()
            .write(true)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(dir)?
            .sync_all()
    }
    #[cfg(not(windows))]
    File::open(dir)?.sync_all()
}

/// Whether the user may write to the regular file at `path`.
#[cfg(not(unix))]
fn write_access(_path: &Path, meta: &Metadata) -> WriteAccess {
    if meta.permissions().readonly() {
        WriteAccess::ReadOnly
    } else {
        WriteAccess::Writable
    }
}

/// The number of hard links to the file at `path`, or 1 when Windows does not say. The handle
/// asks only for its attributes, which works even while another program holds the file open
/// without sharing it.
#[cfg(windows)]
fn link_count(path: &Path, _meta: &Metadata) -> u64 {
    use std::os::windows::fs::OpenOptionsExt as _;
    /// `FILE_READ_ATTRIBUTES`.
    const READ_ATTRIBUTES: u32 = 0x80;
    /// `FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE`.
    const SHARE_ALL: u32 = 0x7;
    OpenOptions::new()
        .access_mode(READ_ATTRIBUTES)
        .share_mode(SHARE_ALL)
        .open(path)
        .and_then(|file| winapi_util::file::information(&file))
        .map_or(1, |info| info.number_of_links())
}

/// The number of hard links to a file (always 1 where the platform does not say).
#[cfg(not(any(unix, windows)))]
const fn link_count(_path: &Path, _meta: &Metadata) -> u64 {
    1
}

/// Gives the temporary file the permissions (on Windows: the read-only attribute) of the file it
/// replaces. The old file's own access list, named streams, and creation time move over when it
/// is replaced (`ReplaceFile`, see [`replace`]).
#[cfg(not(unix))]
fn adopt_metadata(temp: &File, _original: &Path, meta: &Metadata) -> bool {
    temp.set_permissions(meta.permissions()).is_ok()
}
