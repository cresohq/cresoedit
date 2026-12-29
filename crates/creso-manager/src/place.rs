//! Where the programs of one user meet: a folder that only this user can open.

use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

const MANAGER_LOCK: &str = "manager.lock";
const START_LOCK: &str = "start.lock";
const PROGRAMS: &str = "programs";
#[cfg(unix)]
const SOCKET: &str = "manager.sock";
#[cfg(windows)]
const PIPE: &str = "manager.pipe";
/// Longest path of a socket. macOS allows 104 bytes with the closing NUL, Linux 108.
#[cfg(unix)]
const MAX_SOCKET_PATH: usize = 100;

/// The folder with the locks and the socket of one manager.
///
/// It is on the disk and not in `$XDG_RUNTIME_DIR`: that one is missing outside a login session
/// and deleted at its end, and the manager would no longer be found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    folder: PathBuf,
}

impl Place {
    /// The place all programs of this user share.
    #[must_use]
    pub fn of_user() -> Self {
        Self::in_folder(&creso_core::paths::manager_dir())
    }

    /// A place of its own, for tests and separate profiles.
    #[must_use]
    pub fn in_folder(folder: &Path) -> Self {
        Self {
            folder: folder.to_owned(),
        }
    }

    /// Creates the folder, or makes sure that it belongs to this user and is closed to others.
    pub(crate) fn prepare(&self) -> io::Result<()> {
        if let Some(parent) = self.folder.parent() {
            std::fs::create_dir_all(parent)?;
        }
        make_private(&self.folder)?;
        #[cfg(unix)]
        if let Some(folder) = self.short_folder() {
            make_private(&folder)?;
        }
        Ok(())
    }

    /// The lock of the running manager, or `None` while another process holds it.
    pub(crate) fn lock_manager(&self) -> io::Result<Option<File>> {
        try_lock(&self.folder.join(MANAGER_LOCK))
    }

    /// The lock of the client that starts a manager, or `None` while another process holds it.
    pub(crate) fn lock_start(&self) -> io::Result<Option<File>> {
        try_lock(&self.folder.join(START_LOCK))
    }

    /// The record of the programs the manager started.
    pub(crate) fn programs(&self) -> PathBuf {
        self.folder.join(PROGRAMS)
    }

    #[cfg(unix)]
    pub(crate) fn socket(&self) -> PathBuf {
        self.short_folder()
            .unwrap_or_else(|| self.folder.clone())
            .join(SOCKET)
    }

    /// A folder for the socket alone when the path of the real one is too long for it. Its name
    /// follows from the real one, so every program finds it.
    #[cfg(unix)]
    fn short_folder(&self) -> Option<PathBuf> {
        use std::os::unix::ffi::OsStrExt as _;

        use sha2::{Digest as _, Sha256};

        let folder = self.folder.as_os_str().as_bytes();
        if folder.len() + 1 + SOCKET.len() <= MAX_SOCKET_PATH {
            return None;
        }
        let uid = rustix::process::getuid().as_raw();
        let digest = Sha256::digest(folder);
        let short = digest.first_chunk().copied().map_or(0, u64::from_be_bytes);
        Some(PathBuf::from(format!(
            "/tmp/creso-manager-{uid}-{short:016x}"
        )))
    }

    /// Holds the name of the running manager's pipe.
    #[cfg(windows)]
    pub(crate) fn pipe_file(&self) -> PathBuf {
        self.folder.join(PIPE)
    }

    /// The folder itself.
    #[must_use]
    pub fn folder(&self) -> &Path {
        &self.folder
    }
}

fn try_lock(path: &Path) -> io::Result<Option<File>> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(err)) => Err(err),
    }
}

#[cfg(unix)]
fn make_private(folder: &Path) -> io::Result<()> {
    use std::fs::{DirBuilder, Permissions, set_permissions, symlink_metadata};
    use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, PermissionsExt as _};

    match DirBuilder::new().mode(0o700).create(folder) {
        Err(err) if err.kind() != io::ErrorKind::AlreadyExists => return Err(err),
        _ => {}
    }
    // Not through a link: in /tmp another user could have put one there.
    let found = symlink_metadata(folder)?;
    if !found.is_dir() || found.uid() != rustix::process::getuid().as_raw() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("{} is not a private folder of this user", folder.display()),
        ));
    }
    if found.permissions().mode() & 0o077 != 0 {
        set_permissions(folder, Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// The folder is in the user's profile, which Windows closes to other users.
#[cfg(windows)]
fn make_private(folder: &Path) -> io::Result<()> {
    std::fs::create_dir_all(folder)
}

#[cfg(all(test, unix))]
mod tests {
    use std::error::Error;
    use std::fs;
    use std::os::unix::fs::PermissionsExt as _;

    use super::{MAX_SOCKET_PATH, Place};

    #[test]
    fn the_folder_is_closed_to_others() -> Result<(), Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        let folder = dir.path().join("state").join("manager");
        let place = Place::in_folder(&folder);
        place.prepare()?;
        let mode = || fs::metadata(&folder).map(|found| found.permissions().mode() & 0o777);
        assert_eq!(mode()?, 0o700);
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o755))?;
        place.prepare()?;
        assert_eq!(mode()?, 0o700, "an open folder is closed again");
        Ok(())
    }

    #[test]
    fn a_link_in_its_place_is_refused() -> Result<(), Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        let link = dir.path().join("manager");
        std::os::unix::fs::symlink(dir.path(), &link)?;
        let refused = Place::in_folder(&link).prepare().err();
        assert_eq!(
            refused.map(|err| err.kind()),
            Some(std::io::ErrorKind::PermissionDenied)
        );
        Ok(())
    }

    #[test]
    fn a_long_path_gets_a_short_socket() {
        let long = std::path::Path::new("/home").join("x".repeat(200));
        let (one, other) = (long.join("a"), long.join("b"));
        let socket = Place::in_folder(&one).socket();
        assert!(socket.as_os_str().len() <= MAX_SOCKET_PATH, "{socket:?}");
        assert_eq!(socket, Place::in_folder(&one).socket());
        assert_ne!(socket, Place::in_folder(&other).socket());
    }

    #[test]
    fn a_lock_has_one_holder() -> Result<(), Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        let place = Place::in_folder(dir.path());
        let held = place.lock_manager()?;
        assert!(held.is_some());
        assert!(place.lock_manager()?.is_none());
        assert!(place.lock_start()?.is_some(), "the other lock is free");
        drop(held);
        assert!(place.lock_manager()?.is_some());
        Ok(())
    }
}
