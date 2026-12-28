//! `cresoedit --voice <program> …`: runs the voice and ends it with the editor.
//!
//! The voice program knows nothing about CresoEdit and would keep its memory after a crash of the
//! editor. This small process in between notices that its input closed, whatever the reason, and
//! ends the voice. On Linux and Windows the voice also ends when this process itself is killed.

#[cfg(windows)]
mod job;

use std::ffi::OsString;
use std::io::{self, Read, Write as _};
use std::path::{Path, absolute};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

/// Command-line flag that makes the `cresoedit` binary run the voice.
pub const VOICE_CLI_ARG: &str = "--voice";

const POLL: Duration = Duration::from_millis(200);
/// How long the voice program may take to list its devices. Broken graphics drivers can hang.
const LIST_TIMEOUT: Duration = Duration::from_secs(10);

/// Runs the voice when the process was started with [`VOICE_CLI_ARG`] as its first argument.
///
/// Returns `Some(exit_code)` in that case, so `main` ends without starting the editor.
#[must_use]
pub fn run_voice_guard_if_requested() -> Option<u8> {
    let mut args = std::env::args_os().skip(1);
    let flag = args.next()?;
    #[cfg(target_os = "linux")]
    if flag == tied::VOICE_PROGRAM_CLI_ARG {
        // Only comes back when the voice could not be started.
        return Some(failed(&tied::become_voice(args)));
    }
    if flag != VOICE_CLI_ARG {
        return None;
    }
    let program = args.next()?;
    #[cfg(target_os = "linux")]
    let command = Ok(tied::voice_command(&program, args));
    #[cfg(not(target_os = "linux"))]
    let command = voice_command(program.as_ref(), args);
    let ended = command.and_then(|command| guard(command, io::stdin()));
    Some(ended.map_or_else(|err| failed(&err), |()| 0))
}

/// Names the cause on the error output and returns the exit code.
fn failed(err: &io::Error) -> u8 {
    let _ = writeln!(io::stderr(), "CresoEdit voice: {err}");
    1
}

/// The voice, run from its own folder.
///
/// The program loads its libraries from there, but also looks for them in the current folder.
/// That can be a project somebody else wrote, whose files must not run.
fn voice_command(program: &Path, args: impl Iterator<Item = OsString>) -> io::Result<Command> {
    let program = absolute(program)?;
    let folder = program.parent().ok_or(io::ErrorKind::NotFound)?;
    let mut command = Command::new(&program);
    command
        .args(args)
        .current_dir(folder)
        .env_remove("GGML_BACKEND_PATH");
    Ok(command)
}

/// What the voice program prints when it is asked for a device that does not exist.
pub(super) fn device_list(program: &Path) -> io::Result<String> {
    let args = ["--model", "-", "--codec", "-", "--device", "?"].map(OsString::from);
    let mut command = voice_command(program, args.into_iter())?;
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    creso_core::child_env::hide_console(&mut command);
    output_within(command, LIST_TIMEOUT)
}

/// The errors a program prints until it ends, which it must do within `limit`.
fn output_within(mut command: Command, limit: Duration) -> io::Result<String> {
    let mut child = command.spawn()?;
    let mut errors = child.stderr.take().ok_or(io::ErrorKind::BrokenPipe)?;
    let (sender, output) = mpsc::channel();
    // Read while it runs, because a full pipe would stop it.
    let reader = thread::Builder::new().spawn(move || {
        let mut output = Vec::new();
        let _ = sender.send(errors.read_to_end(&mut output).map(|_| output));
    });
    let output = output.recv_timeout(limit);
    let _ = child.kill();
    // A hanging driver can also hold up its end.
    thread::Builder::new().spawn(move || child.wait())?;
    reader?;
    let output = output.map_err(|_| io::ErrorKind::TimedOut)??;
    Ok(String::from_utf8_lossy(&output).into_owned())
}

fn guard(mut command: Command, mut input: impl Read + Send + 'static) -> io::Result<()> {
    command.stdin(Stdio::null());
    creso_core::child_env::hide_console(&mut command);
    let mut child = command.spawn()?;
    // Without it, the voice still ends with the editor, just not when this process is killed.
    #[cfg(windows)]
    let _job = job::end_with_this_process(&child)
        .inspect_err(|err| tracing::warn!(%err, "Could not tie the voice to its guard"));
    let closed = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&closed);
    let watcher = thread::Builder::new().spawn(move || {
        let _ = io::copy(&mut input, &mut io::sink());
        seen.store(true, Ordering::Release);
    });
    while watcher.is_ok() && !closed.load(Ordering::Acquire) {
        if child.try_wait()?.is_some() {
            return Err(io::Error::other("the voice ended"));
        }
        thread::sleep(POLL);
    }
    child.kill()?;
    child.wait()?;
    Ok(())
}

/// Ties the voice to the guard, so that it cannot outlive one that is killed.
///
/// The kernel can end a process together with its parent, but only the process itself can ask for
/// that, and the wish survives becoming another program. So the guard starts `cresoedit` once
/// more, which asks and then becomes the voice.
#[cfg(target_os = "linux")]
mod tied {
    use std::ffi::OsString;
    use std::io;
    use std::os::unix::process::CommandExt as _;
    use std::process::Command;

    use rustix::process::{Signal, getppid, set_parent_process_death_signal};

    pub(super) const VOICE_PROGRAM_CLI_ARG: &str = "--voice-program";

    /// Starts this binary as the voice of the current process.
    pub(super) fn voice_command(
        program: &OsString,
        args: impl Iterator<Item = OsString>,
    ) -> Command {
        // Not its path: an update may have replaced the file meanwhile.
        let mut command = Command::new("/proc/self/exe");
        command
            .arg(VOICE_PROGRAM_CLI_ARG)
            .arg(std::process::id().to_string())
            .arg(program)
            .args(args);
        command
    }

    /// Becomes the voice: `args` are the guard's process ID, the program, and its arguments.
    pub(super) fn become_voice(mut args: impl Iterator<Item = OsString>) -> io::Error {
        let (Some(guard), Some(program)) = (args.next(), args.next()) else {
            return io::ErrorKind::InvalidInput.into();
        };
        if let Err(err) = set_parent_process_death_signal(Some(Signal::KILL)) {
            return err.into();
        }
        // The guard may have ended before the request.
        let parent = getppid().map(|pid| pid.as_raw_nonzero().to_string());
        if parent.map(OsString::from) != Some(guard) {
            return io::ErrorKind::NotFound.into();
        }
        match super::voice_command(program.as_ref(), args) {
            Ok(mut command) => command.exec(),
            Err(err) => err,
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::error::Error;
    use std::io;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    use super::{guard, output_within, voice_command};

    /// Input that stays open for a while, as while the editor runs.
    struct OpenFor(Duration);

    impl io::Read for OpenFor {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            std::thread::sleep(self.0);
            Ok(0)
        }
    }

    #[test]
    fn the_voice_ends_with_the_editor() {
        let started = Instant::now();
        let mut voice = Command::new("sleep");
        voice.arg("60");
        assert!(guard(voice, OpenFor(Duration::from_millis(50))).is_ok());
        assert!(started.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn the_guard_ends_with_the_voice() {
        let forever = OpenFor(Duration::from_secs(30));
        assert!(guard(Command::new("true"), forever).is_err());
        assert!(guard(Command::new("/no/such/voice"), io::empty()).is_err());
    }

    #[test]
    fn a_program_that_hangs_is_not_waited_for() -> io::Result<()> {
        let shell = |script: &str| {
            let mut command = Command::new("sh");
            command.args(["-c", script]).stderr(Stdio::piped());
            command
        };
        let limit = Duration::from_secs(20);
        assert_eq!(output_within(shell("echo CPU >&2"), limit)?, "CPU\n");
        let much = output_within(shell("head -c 200000 /dev/zero >&2"), limit)?;
        assert_eq!(much.len(), 200_000);
        let started = Instant::now();
        let hanging = output_within(shell("exec sleep 60"), Duration::from_millis(50));
        assert_eq!(
            hanging.map_err(|err| err.kind()),
            Err(io::ErrorKind::TimedOut)
        );
        assert!(started.elapsed() < limit);
        Ok(())
    }

    #[test]
    fn the_voice_never_runs_in_the_current_folder() -> Result<(), Box<dyn Error>> {
        let folder = tempfile::tempdir()?;
        let folder = folder.path().canonicalize()?;
        let program = folder.join("voice");
        std::os::unix::fs::symlink("/bin/sh", &program)?;
        // The same program, named from the current folder.
        let up: PathBuf = std::env::current_dir()?
            .components()
            .skip(1)
            .map(|_| "..")
            .collect();
        let relative = up.join(program.strip_prefix("/")?);
        assert!(relative.is_relative());
        for program in [program, relative] {
            let args = ["-c", "pwd -P"].map(Into::into);
            let output = voice_command(&program, args.into_iter())?.output()?;
            let seen = String::from_utf8(output.stdout)?;
            assert_eq!(Path::new(seen.trim_end()), folder);
        }
        Ok(())
    }
}
