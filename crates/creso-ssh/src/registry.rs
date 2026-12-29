//! The live connections of this process, shared by every window and crate.
//!
//! Remote paths only name a host; code that reads a file, runs Git, or starts a terminal looks
//! the connection up here. A missing entry means "not connected": callers report that error
//! instead of touching the local machine.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use crate::connection::{Connection, SharedConnection};
use crate::error::SshError;
use crate::path::RemotePath;

fn connections() -> &'static Mutex<HashMap<String, Arc<Connection>>> {
    static CONNECTIONS: OnceLock<Mutex<HashMap<String, Arc<Connection>>>> = OnceLock::new();
    CONNECTIONS.get_or_init(Mutex::default)
}

pub(crate) fn insert(connection: Arc<Connection>) {
    let replaced = connections()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(connection.host_name().to_owned(), connection);
    // Closed after the lock is released: closing unregisters, which takes the lock again.
    if let Some(old) = replaced {
        old.close();
    }
}

pub(crate) fn remove_if_same(host: &str, connection: &Connection) {
    let mut map = connections().lock().unwrap_or_else(PoisonError::into_inner);
    if map
        .get(host)
        .is_some_and(|live| std::ptr::eq(Arc::as_ptr(live), connection))
    {
        map.remove(host);
    }
}

/// The live connection to `host`, if any.
pub fn get(host: &str) -> Option<Arc<Connection>> {
    let live = connections()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(host)
        .cloned()?;
    if live.is_alive() { Some(live) } else { None }
}

/// The connection for a remote `path` and the path on the host.
///
/// # Errors
///
/// Returns [`SshError::NotConnected`] when `path` is remote but its host is not connected,
/// and [`SshError::Protocol`] when `path` is not remote at all.
pub fn resolve(path: &Path) -> Result<(Arc<Connection>, RemotePath<'_>), SshError> {
    let remote = RemotePath::parse(path)
        .ok_or_else(|| SshError::Protocol(format!("{} is not a remote path", path.display())))?;
    let connection = get(remote.host()).ok_or_else(|| SshError::NotConnected {
        host: remote.host().to_owned(),
    })?;
    Ok((connection, remote))
}

pub(crate) fn all() -> Vec<Arc<Connection>> {
    let connections = connections().lock().unwrap_or_else(PoisonError::into_inner);
    connections.values().cloned().collect()
}

/// Every open connection, for another program that uses them as well, sorted by host.
pub fn share_all() -> Vec<SharedConnection> {
    let live = all().into_iter().filter(|connection| connection.is_alive());
    let mut shared: Vec<_> = live.map(|connection| connection.share()).collect();
    shared.sort_unstable_by(|a, b| a.host().cmp(b.host()));
    shared
}

/// Uses exactly `connections`, which another program keeps open: the ones that are not in the
/// list any more are given up. Connections of this program stay.
pub fn keep_shared(connections: Vec<SharedConnection>) {
    crate::connection::keep(connections);
}

/// Closes every live connection, for example when the app quits.
pub fn close_all() {
    for connection in take_all() {
        connection.close();
    }
}

/// Leaves every connection of this program to the one that got them from [`share_all`], which
/// ends them. This program uses them no longer.
pub fn leave_all() {
    for connection in take_all() {
        connection.leave();
    }
}

fn take_all() -> Vec<Arc<Connection>> {
    let mut connections = connections().lock().unwrap_or_else(PoisonError::into_inner);
    connections
        .drain()
        .map(|(_, connection)| connection)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_hosts_are_not_connected() {
        let path = crate::path::encode("never-connected.invalid", "/srv");
        assert!(
            matches!(resolve(&path), Err(SshError::NotConnected { host }) if host == "never-connected.invalid")
        );
        assert!(matches!(
            resolve(Path::new("/local")),
            Err(SshError::Protocol(_))
        ));
        assert!(get("never-connected.invalid").is_none());
    }
}
