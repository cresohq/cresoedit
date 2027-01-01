//! Starts the program of the client once more, as the manager.

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::{Arc, OnceLock};
use std::thread;

use tracing::warn;

/// First command-line argument of a process that is the manager.
pub const MANAGER_CLI_ARG: &str = "--chat-manager";
/// Second argument of a manager that a client just started and that is still tied to it.
const START_ARG: &str = "--start";
/// Second argument of a manager that an older one started to take its place.
#[cfg(unix)]
pub(crate) const SUCCEED_ARG: &str = "--succeed";

/// The program that is started as the manager.
#[derive(Debug, Clone)]
pub struct Launch {
    program: PathBuf,
    envs: Vec<(OsString, OsString)>,
}

impl Launch {
    /// The program that is running.
    ///
    /// # Errors
    /// When the system does not tell where it is.
    pub fn own() -> io::Result<Self> {
        let program = std::env::current_exe()?;
        // An update replaced the file: the program itself is still there under this name.
        #[cfg(target_os = "linux")]
        let program = if program.exists() {
            program
        } else {
            PathBuf::from("/proc/self/exe")
        };
        Ok(Self::program(program))
    }

    /// Another program, which must know [`MANAGER_CLI_ARG`].
    #[must_use]
    pub fn program(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            envs: Vec::new(),
        }
    }

    /// Sets an environment variable for the manager.
    #[must_use]
    pub fn env(mut self, name: impl AsRef<OsStr>, value: impl AsRef<OsStr>) -> Self {
        let pair = (name.as_ref().to_owned(), value.as_ref().to_owned());
        self.envs.push(pair);
        self
    }

    pub(crate) fn start(&self) -> io::Result<Started> {
        let mut command = Command::new(&self.program);
        command
            .args([MANAGER_CLI_ARG, START_ARG])
            .envs(self.envs.iter().map(|(name, value)| (name, value)))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        for token in creso_core::child_env::LAUNCH_TOKEN_VARS {
            command.env_remove(token);
        }
        // Not the folder of the client, which could then not be unmounted.
        #[cfg(unix)]
        command.current_dir("/");
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(
            &mut command,
            creso_core::child_env::CREATE_NO_WINDOW,
        );
        let mut child = command.spawn()?;
        let status = Arc::<OnceLock<ExitStatus>>::default();
        let seen = Arc::clone(&status);
        // Also removes it from the process table should the manager end before this program.
        thread::Builder::new()
            .name(String::from("creso-manager-wait"))
            .spawn(move || match child.wait() {
                Ok(status) => {
                    let _ = seen.set(status);
                }
                Err(err) => warn!(%err, "Could not wait for the chat manager"),
            })?;
        Ok(Started { status })
    }
}

/// A manager this process started.
#[derive(Debug)]
pub(crate) struct Started {
    status: Arc<OnceLock<ExitStatus>>,
}

impl Started {
    pub(crate) fn ended(&self) -> Option<ExitStatus> {
        self.status.get().copied()
    }
}

/// Whether this process was started to be the manager. Call it first in `main`, before any
/// thread is started, and then [`crate::serve`].
///
/// A manager that a client just started leaves the terminal and the session of the client here,
/// so that it goes on when they end. One from an `AppImage` becomes the `AppImage` itself: the
/// files it runs from belong to the client and disappear with it.
///
/// The manager blocks no signals, whichever thread of the client started it.
#[must_use]
pub fn manager_requested() -> bool {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_none_or(|flag| flag != MANAGER_CLI_ARG) {
        return false;
    }
    let stage = args.next().unwrap_or_default();
    #[cfg(unix)]
    crate::signals::unblock();
    #[cfg(unix)]
    if stage == SUCCEED_ARG {
        leave_session();
    }
    if stage == START_ARG {
        #[cfg(unix)]
        leave_session();
        #[cfg(target_os = "linux")]
        become_app_image();
    }
    true
}

#[cfg(unix)]
fn leave_session() {
    if let Err(err) = rustix::process::setsid() {
        warn!(%err, "The chat manager stays in the session of the program that started it");
    }
}

/// Whether an older manager started this process to take its place.
#[cfg(unix)]
pub(crate) fn succeeds() -> bool {
    let mut args = std::env::args_os().skip(1);
    args.next().is_some_and(|flag| flag == MANAGER_CLI_ARG)
        && args.next().is_some_and(|stage| stage == SUCCEED_ARG)
}

/// Continues as the `AppImage` this program was started from. Only comes back when there is none
/// or it cannot be started; the manager then runs from the files of the client.
#[cfg(target_os = "linux")]
fn become_app_image() {
    use std::os::unix::process::CommandExt as _;

    let Some(image) = crate::program::app_image() else {
        return;
    };
    let mut command = Command::new(&image);
    creso_core::child_env::sanitize(&mut command);
    let err = command.arg(MANAGER_CLI_ARG).exec();
    warn!(%err, image = %image.display(), "Could not start the chat manager from its AppImage");
}
