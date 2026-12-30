//! The screen belongs to the user who is signed in and in front, and has a login window that
//! ends when they sign out.

use std::os::unix::fs::MetadataExt as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use tokio::time::Instant;

const SCREEN: &str = "/dev/console";
/// The system does not tell a program without a window that the user signs out.
const PAUSE: Duration = Duration::from_secs(30);

/// The time the user is signed in. The default never ends.
#[derive(Debug, Default)]
pub(crate) struct Session {
    is_open: bool,
}

impl Session {
    /// Never ends when the user does not sit at this computer, such as over SSH.
    pub(crate) fn open() -> Self {
        Self {
            is_open: has_screen(),
        }
    }

    #[expect(clippy::unused_self, reason = "other systems have one")]
    pub(crate) const fn file(&self) -> Option<PathBuf> {
        None
    }

    pub(crate) fn next_look(&self, now: Instant) -> Option<Instant> {
        self.is_open.then(|| now + PAUSE)
    }

    #[expect(clippy::unused_self, reason = "other systems have to remember")]
    pub(crate) const fn look(&self) {}

    pub(crate) fn is_over(&self) -> bool {
        self.is_open && !has_screen() && !has_login_window()
    }
}

fn has_screen() -> bool {
    std::fs::metadata(SCREEN).is_ok_and(|screen| screen.uid() == own_id())
}

/// Another user may just be in front: the login window of this one then goes on.
fn has_login_window() -> bool {
    let processes = Command::new("/bin/ps")
        .args(["-axo", "uid=,ucomm="])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    match processes {
        Ok(processes) if processes.status.success() => {
            names_login_window(&String::from_utf8_lossy(&processes.stdout), own_id())
        }
        // Says nothing.
        _ => true,
    }
}

fn names_login_window(processes: &str, user: u32) -> bool {
    let user = user.to_string();
    processes.lines().any(|line| {
        let mut words = line.split_whitespace();
        words.next() == Some(&user) && words.next() == Some("loginwindow")
    })
}

fn own_id() -> u32 {
    rustix::process::getuid().as_raw()
}

#[cfg(test)]
mod tests {
    use super::names_login_window;

    #[test]
    fn the_login_window_of_another_user_does_not_count() {
        let processes = "    0 launchd\n  501 loginwindow\n  502 zsh\n";
        assert!(names_login_window(processes, 501));
        assert!(!names_login_window(processes, 502));
    }
}
