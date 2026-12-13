//! Crash-safe creation of a file that must not exist yet.

use std::fs::{self, File};
use std::io::{self, BufWriter, ErrorKind};
use std::path::Path;

use super::{create_temp, fill_temp, parent_dir, sync_dir};
use crate::CoreError;

/// Streams content produced by `write` into a sibling temporary file and moves it to `path`
/// only if nothing is there, not even a file another process created in the meantime.
///
/// Like [`super::atomic_write_with`], the temporary file has a short name independent of the
/// target's and is removed again if any step fails, the new file gets the default permissions,
/// and the directory is synced afterwards so the new entry survives a power loss.
///
/// # Errors
///
/// Returns [`CoreError::Io`] with [`ErrorKind::AlreadyExists`] if anything (also a symlink,
/// dangling or not) exists at `path`; nothing is written then. Returns [`CoreError::Io`] if
/// any other filesystem operation (or `write`) fails.
pub fn atomic_create_with(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> io::Result<()>,
) -> Result<(), CoreError> {
    if fs::symlink_metadata(path).is_ok() {
        return Err(CoreError::Io(already_exists()));
    }
    let parent = parent_dir(path);
    let (temp, temp_path) = create_temp(parent, false)?;
    let result = fill_temp(temp, write).and_then(|temp| {
        temp.sync_all()?;
        drop(temp);
        rename_noreplace(&temp_path, path)?;
        // Without this, the new entry itself may be lost on power loss.
        let _ = sync_dir(parent);
        Ok(())
    });
    if let Err(err) = result {
        let _ = fs::remove_file(&temp_path);
        return Err(CoreError::Io(err));
    }
    Ok(())
}

fn already_exists() -> io::Error {
    io::Error::new(ErrorKind::AlreadyExists, "File already exists")
}

/// Renames `from` to `to` unless something exists at `to`. Atomic where the kernel and file
/// system support it; elsewhere a hard link creates the new name (failing if it is taken) and
/// the old name is removed.
fn rename_noreplace(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
    {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        use rustix::io::Errno;

        match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
            Ok(()) => return Ok(()),
            // The kernel or the file system does not support it (Linux reports `EINVAL`,
            // macOS `ENOTSUP`): fall back to a hard link.
            Err(Errno::NOSYS | Errno::INVAL | Errno::NOTSUP) => {}
            Err(err) => return Err(err.into()),
        }
    }
    fs::hard_link(from, to)?;
    if let Err(err) = fs::remove_file(from) {
        tracing::warn!(path = %from.display(), %err, "Could not remove a temporary save file");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::fs;
    use std::io::{ErrorKind, Write as _};

    use tempfile::tempdir;

    use super::{atomic_create_with, rename_noreplace};
    use crate::CoreError;
    use crate::document::atomic::tests::temp_siblings;

    fn is_already_exists(result: Result<(), CoreError>) -> bool {
        matches!(result, Err(CoreError::Io(err)) if err.kind() == ErrorKind::AlreadyExists)
    }

    #[test]
    fn creates_a_new_file_with_a_250_byte_name() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let path = dir.path().join(format!("{}.txt", "n".repeat(246)));

        atomic_create_with(&path, |file| file.write_all(b"fresh"))?;

        assert_eq!(fs::read_to_string(&path)?, "fresh");
        assert_eq!(temp_siblings(dir.path())?, Vec::<String>::new());
        Ok(())
    }

    #[test]
    fn an_existing_file_is_left_alone() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let path = dir.path().join("taken.txt");
        fs::write(&path, "theirs")?;

        let result = atomic_create_with(&path, |file| file.write_all(b"mine"));

        assert!(is_already_exists(result));
        assert_eq!(fs::read_to_string(&path)?, "theirs");
        assert_eq!(temp_siblings(dir.path())?, Vec::<String>::new());
        Ok(())
    }

    #[test]
    fn a_file_created_during_the_write_is_not_replaced() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let path = dir.path().join("raced.txt");

        let result = atomic_create_with(&path, |file| {
            fs::write(&path, "theirs")?;
            file.write_all(b"mine")
        });

        assert!(is_already_exists(result));
        assert_eq!(fs::read_to_string(&path)?, "theirs");
        assert_eq!(temp_siblings(dir.path())?, Vec::<String>::new());
        Ok(())
    }

    #[test]
    fn a_failed_write_creates_nothing() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let path = dir.path().join("never.txt");

        let result = atomic_create_with(&path, |_| Err(std::io::Error::other("disk full")));

        assert!(matches!(result, Err(CoreError::Io(_))));
        assert!(fs::symlink_metadata(&path).is_err());
        assert_eq!(temp_siblings(dir.path())?, Vec::<String>::new());
        Ok(())
    }

    #[test]
    fn the_rename_refuses_a_taken_name() -> Result<(), Box<dyn Error>> {
        let dir = tempdir()?;
        let from = dir.path().join("from");
        let to = dir.path().join("to");
        fs::write(&from, "new")?;
        fs::write(&to, "old")?;

        let err = rename_noreplace(&from, &to).err().map(|err| err.kind());

        assert_eq!(err, Some(ErrorKind::AlreadyExists));
        assert_eq!(fs::read_to_string(&to)?, "old");
        fs::remove_file(&to)?;
        rename_noreplace(&from, &to)?;
        assert_eq!(fs::read_to_string(&to)?, "new");
        assert!(fs::symlink_metadata(&from).is_err());
        Ok(())
    }
}
