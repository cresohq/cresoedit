//! Credential files only the user can read: folders with mode `0700`, files with mode `0600`,
//! replaced atomically. Every function touches the disk: call off the UI thread.

use std::fs;
use std::io::{self, Write as _};
use std::path::Path;

/// Reads the file at `path`, or `None` when it does not exist.
///
/// # Errors
/// Fails when the file exists but cannot be read.
pub fn read(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// Writes `bytes` to `folder/name`, replacing an earlier file atomically. Creates `folder` and
/// restricts it to the user.
///
/// # Errors
/// Fails when the folder or file cannot be written.
pub fn write(folder: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    create_private_dir(folder)?;
    // `NamedTempFile` creates the file with mode 0600 on Unix.
    let mut file = tempfile::NamedTempFile::new_in(folder)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(folder.join(name))
        .map_err(|error| error.error)?;
    Ok(())
}

/// Deletes the file at `path`. Succeeds when there is none.
///
/// # Errors
/// Fails when the file exists but cannot be deleted.
pub fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn create_private_dir(folder: &Path) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(folder, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::error::Error;

    use super::{read, remove, write};

    #[test]
    fn writes_reads_and_removes() -> Result<(), Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        let folder = dir.path().join("nested").join("credentials");
        let path = folder.join("token");
        assert_eq!(read(&path)?, None);
        write(&folder, "token", b"first")?;
        write(&folder, "token", b"second")?;
        assert_eq!(read(&path)?.as_deref(), Some("second"));
        remove(&path)?;
        remove(&path)?;
        assert_eq!(read(&path)?, None);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn restricts_folder_and_file_to_the_user() -> Result<(), Box<dyn Error>> {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir()?;
        let folder = dir.path().join("credentials");
        write(&folder, "token", b"value")?;
        let mode = |path: &std::path::Path| -> std::io::Result<u32> {
            Ok(std::fs::metadata(path)?.permissions().mode() & 0o777)
        };
        assert_eq!(mode(&folder)?, 0o700);
        assert_eq!(mode(&folder.join("token"))?, 0o600);
        Ok(())
    }
}
