//! A connection another program of the same user logged in and keeps open.
//!
//! The editor asks for passwords and logs in; the program that runs the agents uses the same
//! login: the control socket (Unix), or the channel that repeats the typed answers (Windows).

use std::fmt;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, PoisonError};

use serde::{Deserialize, Serialize};

use super::Connection;
use crate::host_info::HostInfo;
use crate::quote::LoginShell;
use crate::registry;

/// What another program needs to use a [`Connection`]. It holds no password.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharedConnection {
    host: String,
    control_path: Option<PathBuf>,
    info: HostInfo,
    /// How commands ask for what was typed at the login; it names a channel that is a secret.
    prompts: Option<Vec<(String, String)>>,
}

impl fmt::Debug for SharedConnection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SharedConnection")
            .field("host", &self.host)
            .field("control_path", &self.control_path)
            .finish_non_exhaustive()
    }
}

/// Where a connection comes from.
#[derive(Debug, Default)]
pub(super) enum Owner {
    #[default]
    ThisProgram,
    /// Another program. Its environment for `ssh` where there is no control socket.
    #[cfg_attr(
        unix,
        expect(dead_code, reason = "only read where ssh cannot multiplex")
    )]
    Another(Option<Vec<(String, String)>>),
}

impl SharedConnection {
    /// The SSH destination.
    #[must_use]
    pub fn host(&self) -> &str {
        &self.host
    }

    /// Ends the login whose program left it (`Connection::leave`). It blocks for `ssh`.
    pub fn end(&self) {
        if let Some(control_path) = &self.control_path {
            super::end_master(control_path, &self.host);
            // A master that was killed leaves its socket.
            let _ = std::fs::remove_file(control_path);
        }
    }

    /// Whether the login still exists.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.control_path.as_ref().is_some_and(|path| path.exists())
    }

    /// Uses the connection in this program until [`keep`] is called without it.
    fn adopt(self) {
        let mut connection = Connection::new(&self.host, self.control_path, None);
        connection.shell = LoginShell::from_shell_path(&self.info.login_shell);
        *connection
            .info
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner) = self.info;
        connection.owner = Owner::Another(self.prompts);
        registry::insert(Arc::new(connection));
    }
}

impl Connection {
    /// What another program needs to use this connection as well.
    pub(crate) fn share(&self) -> SharedConnection {
        #[cfg(windows)]
        let prompts = self.prompts_env();
        #[cfg(unix)]
        let prompts = None;
        SharedConnection {
            host: self.host.clone(),
            control_path: self.control_path.clone(),
            info: self.info(),
            prompts,
        }
    }

    /// Leaves the login to the program it is shared with: the master goes on without this one.
    pub(crate) fn leave(&self) {
        if self.is_shared() || self.control_path.is_none() {
            self.close();
            return;
        }
        if !self.closed.swap(true, Ordering::AcqRel) {
            // Dropping the handle does not end the process.
            let mut master = self.master.lock().unwrap_or_else(PoisonError::into_inner);
            drop(master.take());
            registry::remove_if_same(&self.host, self);
        }
    }

    pub(super) const fn is_shared(&self) -> bool {
        matches!(self.owner, Owner::Another(_))
    }
}

/// Uses exactly `connections` of another program: new ones are added, and the ones that are not
/// in the list any more are given up. Connections of this program stay.
pub(crate) fn keep(connections: Vec<SharedConnection>) {
    for live in registry::all() {
        let kept = connections.iter().any(|shared| *shared == live.share());
        if live.is_shared() && !kept {
            live.close();
        }
    }
    for shared in connections {
        if registry::get(shared.host()).is_none_or(|live| live.share() != shared) {
            shared.adopt();
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::sync::Arc;

    use super::{Connection, SharedConnection, keep};
    use crate::registry;
    use crate::runner::Runner as _;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn another_program_uses_the_login_and_never_ends_it() -> TestResult {
        let dir = tempfile::tempdir()?;
        let socket = dir.path().join("socket");
        std::fs::write(&socket, "")?;
        let owner = Connection::new("shared.invalid", Some(socket.clone()), None);
        let sent = serde_json::to_string(&owner.share())?;
        // Nothing of the real login may run in this test.
        std::mem::forget(owner);
        let shared: SharedConnection = serde_json::from_str(&sent)?;

        keep(vec![shared.clone()]);
        let used = registry::get("shared.invalid").ok_or("not adopted")?;
        let command = format!("{:?}", used.command("true")?);
        assert!(command.contains(&socket.display().to_string()), "{command}");
        keep(vec![shared.clone()]);
        let same = registry::get("shared.invalid").ok_or("given up")?;
        assert!(Arc::ptr_eq(&used, &same), "an unchanged one is kept");

        keep(Vec::new());
        assert!(registry::get("shared.invalid").is_none());
        assert!(socket.exists(), "the login belongs to the other program");

        keep(vec![shared]);
        std::fs::remove_file(&socket)?;
        assert!(registry::get("shared.invalid").is_none(), "it was closed");
        keep(Vec::new());
        Ok(())
    }
}
