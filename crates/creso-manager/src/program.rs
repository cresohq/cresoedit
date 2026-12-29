//! The file this program was started from, and whether another one took its place.

use std::io;
#[cfg(unix)]
use std::path::Path;
use std::path::PathBuf;

/// Where the program is: after an update, the new one is there.
///
/// # Errors
/// When the system does not tell.
pub fn own() -> io::Result<PathBuf> {
    #[cfg(target_os = "linux")]
    if let Some(image) = app_image() {
        return Ok(image);
    }
    let program = std::env::current_exe()?;
    // How Linux marks a file that was replaced or deleted.
    #[cfg(target_os = "linux")]
    let program = program
        .to_str()
        .and_then(|path| path.strip_suffix(" (deleted)"))
        .map_or_else(|| program.clone(), PathBuf::from);
    Ok(program)
}

/// The `AppImage` this program was started from.
#[cfg(target_os = "linux")]
pub(crate) fn app_image() -> Option<PathBuf> {
    let var = |name| std::env::var_os(name).map(PathBuf::from);
    let (image, mounted) = (var("APPIMAGE")?, var("APPDIR")?);
    // A terminal that is an AppImage passes its own variables on to every program in it.
    let program = std::env::current_exe().ok()?;
    program.starts_with(&mounted).then_some(image)
}

/// Tells one file from another that took its name.
#[cfg(unix)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FileId {
    device: u64,
    number: u64,
    size: u64,
    changed: (i64, i64),
}

#[cfg(unix)]
impl FileId {
    /// `None` when there is no such file at the moment.
    pub(crate) fn of(path: &Path) -> Option<Self> {
        use std::os::unix::fs::MetadataExt as _;

        let found = std::fs::metadata(path).ok()?;
        found.is_file().then(|| Self {
            device: found.dev(),
            number: found.ino(),
            size: found.size(),
            changed: (found.mtime(), found.mtime_nsec()),
        })
    }

    /// The program at `path`, as it was started by this process.
    pub(crate) fn running(path: &Path) -> Option<Self> {
        // The file may have been replaced since then.
        #[cfg(target_os = "linux")]
        if app_image().is_none() {
            return Self::of(Path::new("/proc/self/exe"));
        }
        Self::of(path)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs;

    use super::FileId;

    #[test]
    fn a_replaced_file_is_another_one() -> std::io::Result<()> {
        let folder = tempfile::tempdir()?;
        let program = folder.path().join("program");
        assert_eq!(FileId::of(&program), None);
        fs::write(&program, "old")?;
        let old = FileId::of(&program);
        assert!(old.is_some() && old == FileId::of(&program));
        let next = folder.path().join("next");
        fs::write(&next, "new")?;
        fs::rename(&next, &program)?;
        assert_ne!(FileId::of(&program), old);
        Ok(())
    }
}
