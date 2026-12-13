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
    let host = remote.host();
    let same_host = |path| on_host(path, host);
    let op = match op {
        RemoteEntryOp::CreateFile(path) => EntryOp::CreateFile(same_host(path)?),
        RemoteEntryOp::CreateDir(path) => EntryOp::CreateDir(same_host(path)?),
        RemoteEntryOp::CreateDirAll(path) => EntryOp::CreateDirAll(same_host(path)?),
        RemoteEntryOp::Remove(path) => EntryOp::Remove(same_host(path)?),
        RemoteEntryOp::Rename { from, to } => EntryOp::Rename {
            from: same_host(from)?,
            to: same_host(to)?,
        },
        RemoteEntryOp::Copy { from, to } => EntryOp::Copy {
            from: same_host(from)?,
            to: same_host(to)?,
        },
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
fn on_host<'p>(path: &'p Path, host: &str) -> io::Result<&'p str> {
    crate::path::RemotePath::parse(path)
        .filter(|other| other.host() == host)
        .map(|other| other.path())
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
