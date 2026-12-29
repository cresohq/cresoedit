//! File operations addressed by remote paths (`ssh://host/…`).
//!
//! For crates that only know paths: each looks up the live connection in the registry and
//! fails with [`std::io::ErrorKind::NotConnected`] when the host is not connected.

use std::io;
use std::path::{Path, PathBuf};

use crate::fs::RemoteEntry;
use crate::path::encode;
use crate::registry;
use crate::search::{RemoteHit, SearchQuery};

/// Reads the remote file at `path`. Blocking: background threads only.
///
/// # Errors
///
/// Returns an I/O error when the host is not connected or the file cannot be read.
pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    let (connection, remote) = registry::resolve(path)?;
    Ok(crate::fs::read_file(connection.as_ref(), remote.path())?)
}

/// Saves `bytes` to the remote file at `path` (see [`crate::fs::write_file`]). Blocking.
///
/// # Errors
///
/// Returns an I/O error when the host is not connected, the connection drops, or the host
/// refuses the write. The previous file stays untouched in all these cases.
pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let (connection, remote) = registry::resolve(path)?;
    Ok(crate::fs::write_file(
        connection.as_ref(),
        remote.path(),
        bytes,
    )?)
}

/// Lists the remote folder at `path`. Blocking.
///
/// # Errors
///
/// Returns an I/O error when the host is not connected or the folder cannot be read.
pub fn list_dir(path: &Path) -> io::Result<Vec<RemoteEntry>> {
    let (connection, remote) = registry::resolve(path)?;
    Ok(crate::fs::list_dir(connection.as_ref(), remote.path())?)
}

/// Lists up to `max` files below the remote folder `root`, as remote paths. Blocking.
///
/// # Errors
///
/// Returns an I/O error when the host is not connected or the folder cannot be listed.
pub fn list_files(root: &Path, max: usize, respect_gitignore: bool) -> io::Result<Vec<PathBuf>> {
    let (connection, remote) = registry::resolve(root)?;
    // The listing runs its own command, outside `Runner::run`'s slot accounting.
    let _permit = connection.session_permit();
    let files = crate::fs::list_files(connection.as_ref(), remote.path(), max, respect_gitignore)?;
    let base = encode(remote.host(), remote.path());
    Ok(files
        .into_iter()
        .map(|relative| base.join(relative))
        .collect())
}

/// Searches the files below the remote folder `root`; hit paths are remote paths. Blocking.
///
/// # Errors
///
/// Returns an I/O error when the host is not connected or the search cannot run.
pub fn search(root: &Path, query: &SearchQuery) -> io::Result<Vec<(PathBuf, RemoteHit)>> {
    let (connection, remote) = registry::resolve(root)?;
    let hits = crate::search::search(connection.as_ref(), remote.path(), query)?;
    let base = encode(remote.host(), remote.path());
    Ok(hits
        .into_iter()
        .map(|hit| (base.join(&hit.path), hit))
        .collect())
}

/// Applies an Explorer change on the host; every path is a remote path on the same host.
/// Blocking.
///
/// # Errors
///
/// Returns [`std::io::ErrorKind::AlreadyExists`] when the destination exists,
/// [`std::io::ErrorKind::InvalidInput`] when the paths name different hosts, or another I/O
/// error when the host is not connected or refuses the change.
pub fn apply_entry_op(op: RemoteEntryOp<'_>) -> io::Result<()> {
    use crate::fs::entries::{EntryOp, apply, is_exists_error};
    let first = match &op {
        RemoteEntryOp::CreateFile(path)
        | RemoteEntryOp::CreateDir(path)
        | RemoteEntryOp::CreateDirAll(path)
        | RemoteEntryOp::Remove(path)
        | RemoteEntryOp::Rename { from: path, .. }
        | RemoteEntryOp::Copy { from: path, .. } => *path,
    };
    let (connection, remote) = registry::resolve(first)?;
    let destination;
    let op = match op {
        RemoteEntryOp::CreateFile(_) => EntryOp::CreateFile(remote.path()),
        RemoteEntryOp::CreateDir(_) => EntryOp::CreateDir(remote.path()),
        RemoteEntryOp::CreateDirAll(_) => EntryOp::CreateDirAll(remote.path()),
        RemoteEntryOp::Remove(_) => EntryOp::Remove(remote.path()),
        RemoteEntryOp::Rename { to, .. } => {
            destination = on_host(to, remote.host())?;
            EntryOp::Rename {
                from: remote.path(),
                to: destination.path(),
            }
        }
        RemoteEntryOp::Copy { to, .. } => {
            destination = on_host(to, remote.host())?;
            EntryOp::Copy {
                from: remote.path(),
                to: destination.path(),
            }
        }
    };
    apply(connection.as_ref(), &op).map_err(|err| {
        if is_exists_error(&err) {
            io::Error::new(io::ErrorKind::AlreadyExists, err.to_string())
        } else {
            err.into()
        }
    })
}

/// The path on `host` of the remote `path`, or an error when it names another host.
fn on_host<'p>(path: &'p Path, host: &str) -> io::Result<crate::path::RemotePath<'p>> {
    crate::path::RemotePath::parse(path)
        .filter(|other| other.host() == host)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{} is not on {host}", path.display()),
            )
        })
}

/// Whether an entry exists at the remote `path`. Blocking.
///
/// # Errors
///
/// Returns an I/O error when the host is not connected.
pub fn exists(path: &Path) -> io::Result<bool> {
    let (connection, remote) = registry::resolve(path)?;
    Ok(crate::fs::entries::exists(
        connection.as_ref(),
        remote.path(),
    )?)
}

/// Whether the remote `path` exists and is in the remote folder `root` once every link is
/// followed. Blocking.
///
/// # Errors
///
/// Returns an I/O error when the host is not connected, `root` cannot be opened, or the paths
/// name different hosts.
pub fn is_inside(root: &Path, path: &Path) -> io::Result<bool> {
    let (connection, remote_root) = registry::resolve(root)?;
    let path = on_host(path, remote_root.host())?;
    Ok(crate::fs::entries::is_inside(
        connection.as_ref(),
        remote_root.path(),
        path.path(),
    )?)
}

/// An Explorer change addressed by remote paths (see [`crate::fs::entries::EntryOp`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteEntryOp<'a> {
    /// Create an empty file and missing parent folders.
    CreateFile(&'a Path),
    /// Create one folder.
    CreateDir(&'a Path),
    /// Create a folder and its missing parents.
    CreateDirAll(&'a Path),
    /// Rename or move an entry.
    Rename {
        /// Source.
        from: &'a Path,
        /// Destination.
        to: &'a Path,
    },
    /// Copy an entry.
    Copy {
        /// Source.
        from: &'a Path,
        /// Destination.
        to: &'a Path,
    },
    /// Delete an entry recursively.
    Remove(&'a Path),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_other_hosts_and_local_destinations() {
        assert!(on_host(Path::new("ssh://other/dest"), "devbox").is_err());
        assert!(on_host(Path::new("dest"), "devbox").is_err());
        let path = Path::new("ssh://devbox/src").join("main.rs");
        assert_eq!(
            on_host(&path, "devbox")
                .as_ref()
                .map(crate::path::RemotePath::path)
                .ok(),
            Some("/src/main.rs")
        );
        assert!(read(&path).is_err());
    }
}
