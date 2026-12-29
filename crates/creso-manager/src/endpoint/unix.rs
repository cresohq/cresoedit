//! A Unix socket in the private folder of the user.

use std::fs::{Permissions, remove_file, set_permissions};
use std::io;
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;

use tokio::net::UnixListener;
use tracing::warn;

use super::Found;
use crate::place::Place;

pub(crate) type Stream = tokio::net::UnixStream;

#[derive(Debug)]
pub(crate) struct Endpoint {
    listener: UnixListener,
    path: PathBuf,
}

impl Endpoint {
    /// Listens in `place`. Only the holder of the manager's lock may call it: a socket found
    /// there was left behind by a manager that crashed.
    pub(crate) fn open(place: &Place) -> io::Result<Self> {
        let path = place.socket();
        match remove_file(&path) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
            _ => {}
        }
        let listener = UnixListener::bind(&path)?;
        set_permissions(&path, Permissions::from_mode(0o600))?;
        Ok(Self { listener, path })
    }

    pub(crate) async fn accept(&self) -> io::Result<Stream> {
        self.listener.accept().await.map(|(stream, _)| stream)
    }

    /// Stops listening. Whoever is still waiting to be accepted notices at once.
    pub(crate) fn close(self) {
        if let Err(err) = remove_file(&self.path)
            && err.kind() != io::ErrorKind::NotFound
        {
            warn!(%err, "Could not remove the socket of the chat manager");
        }
    }
}

pub(crate) async fn connect(place: &Place) -> io::Result<Found> {
    match Stream::connect(place.socket()).await {
        Ok(stream) => Ok(Found::Manager(stream)),
        Err(err) => match err.kind() {
            io::ErrorKind::NotFound
            | io::ErrorKind::ConnectionRefused
            | io::ErrorKind::ConnectionReset => Ok(Found::Nobody),
            io::ErrorKind::WouldBlock => Ok(Found::Busy),
            _ => Err(err),
        },
    }
}

/// Whether the program on the other side runs as the same user.
pub(crate) fn same_user(stream: &Stream) -> io::Result<bool> {
    Ok(stream.peer_cred()?.uid() == rustix::process::geteuid().as_raw())
}
