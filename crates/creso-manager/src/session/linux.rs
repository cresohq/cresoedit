//! systemd keeps a file for every user who is signed in and changes it when that ends.

use std::cell::Cell;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use tokio::time::Instant;

const USERS: &str = "/run/systemd/users";

/// The time the user sits at this computer. The default never ends.
///
/// Someone who is not signed in at its screen, such as over SSH, in a container, or in a job of
/// the system, ends nothing: closing a connection is no signing out. They may sign in at the
/// screen later.
#[derive(Debug, Default)]
pub(crate) struct Session {
    file: Option<PathBuf>,
    /// The user sat here when they were last seen signed in.
    here: Cell<bool>,
    over: Cell<bool>,
}

impl Session {
    pub(crate) fn open() -> Self {
        let user = rustix::process::getuid().as_raw().to_string();
        Self::of(&Path::new(USERS).join(user))
    }

    fn of(file: &Path) -> Self {
        Self {
            file: Some(file.to_owned()),
            here: Cell::new(state(file) == State::SignedIn { here: true }),
            over: Cell::new(false),
        }
    }

    /// The file that changes when it ends.
    pub(crate) fn file(&self) -> Option<PathBuf> {
        self.file.clone()
    }

    /// The file is watched instead.
    #[expect(clippy::unused_self, reason = "other systems have to look")]
    pub(crate) const fn next_look(&self, _now: Instant) -> Option<Instant> {
        None
    }

    /// Has to see every change of the file, also while the end does not matter yet.
    pub(crate) fn look(&self) {
        let state = self.file.as_deref().map(state);
        if let Some(State::SignedIn { here }) = state {
            self.here.set(here);
        }
        self.over
            .set(state == Some(State::SignedOut) && self.here.get());
    }

    pub(crate) const fn is_over(&self) -> bool {
        self.over.get()
    }
}

#[derive(Debug, PartialEq, Eq)]
enum State {
    SignedIn {
        /// On a screen of this computer, not only over the network.
        here: bool,
    },
    SignedOut,
    /// The file cannot be read, which says nothing about the user.
    Unknown,
}

/// `closing` stands there as long as a program of the user goes on, which this one does.
fn state(file: &Path) -> State {
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(err) if err.kind() == ErrorKind::NotFound => return State::SignedOut,
        Err(err) => {
            tracing::warn!(%err, "Could not read whether the user is still signed in");
            return State::Unknown;
        }
    };
    let value = |name: &str| {
        let mut lines = text.lines();
        lines.find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
    };
    if value("STATE").is_some_and(|state| matches!(state, "active" | "online")) {
        State::SignedIn {
            here: value("SEATS").is_some_and(|seats| !seats.trim().is_empty()),
        }
    } else {
        State::SignedOut
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::Session;

    fn is_over(session: &Session) -> bool {
        session.look();
        session.is_over()
    }

    #[test]
    fn it_ends_when_the_user_signs_out() -> std::io::Result<()> {
        let folder = tempfile::tempdir()?;
        let file = folder.path().join("1000");
        assert!(!is_over(&Session::of(&file)), "nobody was signed in");
        fs::write(&file, "NAME=a\nSTATE=active\nSTOPPING=no\nSEATS=seat0\n")?;
        let session = Session::of(&file);
        assert!(!is_over(&session));
        // Another user is in front.
        fs::write(&file, "NAME=a\nSTATE=online\nSEATS=seat0\n")?;
        assert!(!is_over(&session));
        fs::write(&file, "NAME=a\nSTATE=closing\n")?;
        assert!(is_over(&session));
        fs::remove_file(&file)?;
        assert!(is_over(&session));
        // Something that cannot be read ends nothing.
        fs::create_dir(&file)?;
        assert!(!is_over(&session));
        Ok(())
    }

    #[test]
    fn it_does_not_end_with_the_last_connection_over_ssh() -> std::io::Result<()> {
        let folder = tempfile::tempdir()?;
        let file = folder.path().join("1000");
        for seats in ["", "SEATS=\n"] {
            fs::write(&file, format!("NAME=a\nSTATE=active\n{seats}"))?;
            let session = Session::of(&file);
            for state in ["closing", "lingering"] {
                fs::write(&file, format!("NAME=a\nSTATE={state}\n"))?;
                assert!(!is_over(&session), "{seats:?} {state}");
            }
            fs::remove_file(&file)?;
            assert!(!is_over(&session), "{seats:?}");
        }
        Ok(())
    }

    /// Only the screen counts, also when the user came to it later or left it first.
    #[test]
    fn the_screen_and_ssh_can_change_places() -> std::io::Result<()> {
        const HERE: &str = "STATE=active\nSEATS=seat0\n";
        const AWAY: &str = "STATE=active\nSEATS=\n";
        const OUT: &str = "STATE=closing\nSEATS=\n";
        let folder = tempfile::tempdir()?;
        let file = folder.path().join("1000");
        for (states, over) in [
            ([AWAY, HERE, OUT], true),
            ([OUT, HERE, OUT], true),
            ([HERE, AWAY, OUT], false),
        ] {
            fs::write(&file, states[0])?;
            let session = Session::of(&file);
            for state in states {
                fs::write(&file, state)?;
                session.look();
            }
            assert_eq!(session.is_over(), over, "{states:?}");
        }
        Ok(())
    }
}
