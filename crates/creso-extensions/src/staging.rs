//! Temporary files that are renamed over a destination once complete.

use std::io;
use std::path::Path;

use tempfile::NamedTempFile;

/// Creates a temporary file in `dir` that is meant to become a user file by renaming it.
///
/// Unlike a plain [`NamedTempFile`] (always `0o600`), the file gets the mode an ordinary new
/// file would get under the current umask, so the published file is as readable as any other
/// file the editor creates.
///
/// # Errors
/// Fails when the file cannot be created.
pub(crate) fn staged_file_in(dir: &Path, prefix: &str, suffix: &str) -> io::Result<NamedTempFile> {
    let mut builder = tempfile::Builder::new();
    builder.prefix(prefix).suffix(suffix);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        // The same mode `File::create` asks for; the kernel applies the umask.
        builder.permissions(std::fs::Permissions::from_mode(0o666));
    }
    builder.tempfile_in(dir)
}

#[cfg(all(test, unix))]
mod tests {
    use std::error::Error;
    use std::fs;
    use std::os::unix::fs::PermissionsExt as _;

    use super::staged_file_in;

    #[test]
    fn staged_files_get_the_mode_of_an_ordinary_new_file() -> Result<(), Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        let ordinary = dir.path().join("ordinary");
        fs::write(&ordinary, b"x")?;
        let staged = staged_file_in(dir.path(), ".creso-test-", ".tmp")?;
        assert_eq!(
            staged.as_file().metadata()?.permissions().mode() & 0o777,
            fs::metadata(&ordinary)?.permissions().mode() & 0o777
        );
        Ok(())
    }
}
