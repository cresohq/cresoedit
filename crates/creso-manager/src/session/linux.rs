//! systemd keeps a file for every user who is signed in and changes it when that ends.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use tokio::time::Instant;

const USERS: &str = "/run/systemd/users";

/// The time the user is signed in. The default never ends.
#[derive(Debug, Default)]
pub(crate) struct Session(Option<PathBuf>);

impl Session {
    /// Never ends when nobody is signed in now, such as in a container or a job of the system.
    pub(crate) fn open() -> Self {
        let user = rustix::process::getuid().as_raw().to_string();
        Self::of(&Path::new(USERS).join(user))
    }

    fn of(file: &Path) -> Self {
        Self((state(file) == State::SignedIn).then(|| file.to_owned()))
    }

    /// The file that changes when it ends.
    pub(crate) fn file(&self) -> Option<PathBuf> {
        self.0.clone()
    }

    /// The file is watched instead.
    #[expect(clippy::unused_self, reason = "other systems have to look")]
    pub(crate) const fn next_look(&self, _now: Instant) -> Option<Instant> {
        None
    }

    pub(crate) fn is_over(&self) -> bool {
        self.0
            .as_ref()
            .is_some_and(|file| state(file) == State::SignedOut)
    }
}

#[derive(Debug, PartialEq, Eq)]
enum State {
    SignedIn,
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
    let state = text.lines().find_map(|line| line.strip_prefix("STATE="));
    if state.is_some_and(|state| matches!(state, "active" | "online")) {
        State::SignedIn
    } else {
        State::SignedOut
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::Session;

    #[test]
    fn it_ends_when_the_user_signs_out() -> std::io::Result<()> {
        let folder = tempfile::tempdir()?;
        let file = folder.path().join("1000");
        assert!(!Session::of(&file).is_over(), "nobody was signed in");
        fs::write(&file, "NAME=a\nSTATE=active\nSTOPPING=no\n")?;
        let session = Session::of(&file);
        assert!(!session.is_over());
        // Another user is in front.
        fs::write(&file, "NAME=a\nSTATE=online\n")?;
        assert!(!session.is_over());
        fs::write(&file, "NAME=a\nSTATE=closing\n")?;
        assert!(session.is_over());
        fs::remove_file(&file)?;
        assert!(session.is_over());
        // Something that cannot be read ends nothing.
        fs::create_dir(&file)?;
        assert!(!session.is_over());
        Ok(())
    }
}
