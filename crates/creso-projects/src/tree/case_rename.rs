//! Detects renames that only change the letter case of an entry's name.
//!
//! On case-insensitive volumes (the macOS default, or such mounts on Linux), `README.md` resolves
//! to an existing `readme.md`, so a plain "target exists" check rejects a case-only rename even
//! though `fs::rename` performs it correctly.

use std::ffi::OsStr;
use std::fs;
use std::path::Path;

/// Returns `true` when moving `from` to `to` only changes the letter case of the final name and
/// both paths refer to the same directory entry on disk (a case-insensitive volume).
///
/// Both paths must share the same parent path. Symlinks are not followed, so a symlink is compared
/// as the link itself. A different file that happens to differ only in case (a case-sensitive
/// volume) and a hard link listed under the new name in the same folder are not the same entry.
pub(super) fn is_case_only_rename(from: &Path, to: &Path) -> bool {
    let Some(parent) = from.parent() else {
        return false;
    };
    if to.parent() != Some(parent) {
        return false;
    }
    let (Some(old), Some(new)) = (from.file_name(), to.file_name()) else {
        return false;
    };
    let (Some(old_str), Some(new_str)) = (old.to_str(), new.to_str()) else {
        return false;
    };
    differs_only_in_case(old_str, new_str) && same_entry(from, to) && !is_listed(parent, new)
}

/// Returns `true` when `old` and `new` are different strings that are equal ignoring case.
fn differs_only_in_case(old: &str, new: &str) -> bool {
    old != new && old.to_lowercase() == new.to_lowercase()
}

/// Returns `true` when `parent` lists an entry named exactly `name`. A case-insensitive volume
/// lists only the stored spelling, so the new spelling of a case-only rename is not listed.
/// Read errors count as listed, which keeps the rename rejected.
fn is_listed(parent: &Path, name: &OsStr) -> bool {
    let Ok(mut entries) = fs::read_dir(parent) else {
        return true;
    };
    entries.any(|entry| entry.map_or(true, |entry| entry.file_name() == name))
}

#[cfg(unix)]
fn same_entry(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;

    match (fs::symlink_metadata(a), fs::symlink_metadata(b)) {
        (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
        _ => false,
    }
}

#[cfg(windows)]
fn same_entry(a: &Path, b: &Path) -> bool {
    // Reject reparse points before comparing the resolved on-disk spelling.
    use std::os::windows::fs::MetadataExt as _;
    [a, b].iter().all(|path| {
        fs::symlink_metadata(path).is_ok_and(|meta| meta.file_attributes() & 0x400 == 0)
    }) && matches!((a.canonicalize(), b.canonicalize()), (Ok(old), Ok(new)) if old == new)
}

#[cfg(not(any(unix, windows)))]
const fn same_entry(_a: &Path, _b: &Path) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fs;

    use tempfile::tempdir;

    use super::{differs_only_in_case, is_case_only_rename};

    #[test]
    fn differs_only_in_case_needs_a_case_change() {
        assert!(differs_only_in_case("readme.md", "README.md"));
        assert!(differs_only_in_case("Ärger.txt", "ärger.txt"));
        assert!(!differs_only_in_case("readme.md", "readme.md"));
        assert!(!differs_only_in_case("readme.md", "notes.md"));
        assert!(!differs_only_in_case("readme.md", "README.txt"));
    }

    #[test]
    fn different_entries_are_not_a_case_only_rename() -> Result<(), Box<dyn Error>> {
        let temp = tempdir()?;
        let dir = temp.path();
        let a = dir.join("a.txt");
        let b = dir.join("b.txt");
        fs::write(&a, "a")?;
        fs::write(&b, "b")?;

        assert!(!is_case_only_rename(&a, &b));
        assert!(!is_case_only_rename(&a, &dir.join("missing.txt")));
        assert!(!is_case_only_rename(&a, &dir.join("sub").join("A.txt")));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn hard_link_differing_only_in_case_is_not_the_same_entry() -> Result<(), Box<dyn Error>> {
        let temp = tempdir()?;
        let dir = temp.path();
        let lower = dir.join("x.txt");
        fs::write(&lower, "x")?;
        let upper = dir.join("X.txt");
        if fs::symlink_metadata(&upper).is_ok() {
            // Case-insensitive volume: `X.txt` already is `x.txt`; nothing to check here.
            return Ok(());
        }
        fs::hard_link(&lower, &upper)?;
        // Same inode and a case-only name change, but two real names on a case-sensitive volume:
        // `rename` would silently do nothing, so the existing name must still be reported.
        assert!(!is_case_only_rename(&lower, &upper));
        Ok(())
    }
}
