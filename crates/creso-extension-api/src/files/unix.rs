//! Unix file metadata for saving: write permission, hard links, owner, and extended attributes.

use std::ffi::OsStr;
use std::fs::{File, Metadata};
use std::io::ErrorKind;
use std::os::unix::fs::{MetadataExt as _, fchown};
use std::path::Path;

use rustix::fs::{Access, access, fsync};
use rustix::io::Errno;

use super::WriteAccess;
use xattr::FileExt as _;

/// Extended attributes the system manages itself: it sets them on new files, and no user may
/// set them (macOS System Integrity Protection). Copying them is neither needed nor possible.
const SYSTEM_MANAGED_XATTRS: &[&str] = &[
    "com.apple.provenance",
    "com.apple.macl",
    "com.apple.rootless",
];

/// Whether the user may write to the regular file at `path`.
pub(super) fn write_access(path: &Path, _meta: &Metadata) -> WriteAccess {
    match access(path, Access::WRITE_OK) {
        // Permission bits or an ACL deny writing.
        Err(Errno::ACCESS) => WriteAccess::ReadOnly,
        // An immutable flag (locked in Finder, `chattr +i`): not even a rename replaces it.
        Err(Errno::PERM) => WriteAccess::Locked,
        // Anything else is reported by the save itself.
        Ok(()) | Err(_) => WriteAccess::Writable,
    }
}

/// Flushes the directory entry changes of `dir` (a rename into it) to disk. A plain `fsync`:
/// on macOS, `File::sync_all` would flush the whole drive cache a second time per save.
pub(super) fn sync_dir(dir: &Path) -> std::io::Result<()> {
    fsync(File::open(dir)?)?;
    Ok(())
}

/// The number of hard links to a file.
pub(super) fn link_count(_path: &Path, meta: &Metadata) -> u64 {
    meta.nlink()
}

/// Gives the temporary file `temp` the owner, group, extended attributes, and permissions of
/// `original` (described by `meta`). Returns `false` when any of them could not be kept.
pub(super) fn adopt_metadata(temp: &File, original: &Path, meta: &Metadata) -> bool {
    // Owner first: `chown` may clear set-user-ID bits that the permissions set again.
    let owner_kept = keep_owner(temp, meta);
    let xattrs_kept = copy_xattrs(temp, original);
    let mode_kept = temp.set_permissions(meta.permissions()).is_ok();
    owner_kept && xattrs_kept && mode_kept
}

/// Gives `temp` the owner and group in `meta` where they differ. Fails without the right to
/// (another user's file, a group the user is not in).
fn keep_owner(temp: &File, meta: &Metadata) -> bool {
    let Ok(current) = temp.metadata() else {
        return false;
    };
    let uid = (current.uid() != meta.uid()).then_some(meta.uid());
    let gid = (current.gid() != meta.gid()).then_some(meta.gid());
    if uid.is_none() && gid.is_none() {
        return true;
    }
    fchown(temp, uid, gid).is_ok()
}

/// Copies the extended attributes of `original` to `temp`. Returns `false` when one could not
/// be read or written; a file system without extended attributes has none to lose.
fn copy_xattrs(temp: &File, original: &Path) -> bool {
    let names = match xattr::list(original) {
        Ok(names) => names,
        Err(err) => return is_unsupported(&err),
    };
    let mut kept = true;
    for name in names {
        if is_system_managed(&name) {
            continue;
        }
        let value = match xattr::get(original, &name) {
            Ok(Some(value)) => value,
            Ok(None) => continue,
            Err(_) => {
                kept = false;
                continue;
            }
        };
        // New files may already carry the attribute (a security label of the directory).
        if temp.get_xattr(&name).ok().flatten().as_ref() == Some(&value) {
            continue;
        }
        if temp.set_xattr(&name, &value).is_err() {
            kept = false;
        }
    }
    kept
}

/// Whether `name` is an attribute the system manages (see [`SYSTEM_MANAGED_XATTRS`]).
fn is_system_managed(name: &OsStr) -> bool {
    SYSTEM_MANAGED_XATTRS.iter().any(|managed| name == *managed)
}

/// Whether `err` says the file system does not support extended attributes.
fn is_unsupported(err: &std::io::Error) -> bool {
    err.kind() == ErrorKind::Unsupported || err.raw_os_error() == Some(Errno::NOTSUP.raw_os_error())
}
