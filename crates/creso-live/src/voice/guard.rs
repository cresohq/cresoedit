//! `cresoedit --voice <program> …`: runs the voice and ends it with the editor.
//!
//! The voice program knows nothing about CresoEdit and would keep its memory after a crash of the
//! editor. This small process in between notices that its input closed, whatever the reason, and
//! ends the voice. The voice also ends when this process itself is killed, for example by
//! `killall cresoedit`, because both have the same name.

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
    #[cfg(windows)]
    let command = voice_command(program.as_ref(), args);
    #[cfg(not(any(target_os = "linux", windows)))]
    let command = watched_voice_command(program.as_ref(), args);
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
        .env_remove("GGML_BACKEND_PATH")
        .stdin(Stdio::null());
    Ok(command)
}

/// Becomes the voice, and leaves a process behind that ends it once the input closes.
///
/// The voice keeps the process ID of the shell, which is `$$` in the process left behind too.
#[cfg(all(unix, any(test, not(target_os = "linux"))))]
const WATCHED_VOICE: &str = r#"
exec 3<&0 </dev/null
{ read -r closed <&3; kill -9 $$; } >/dev/null 2>&1 &
exec 3<&-
exec "$@"
"#;

/// The voice, tied to the guard on systems that cannot end a process together with its parent.
///
/// Only the guard holds the other end of the input, so it closes however the guard ends.
#[cfg(all(unix, any(test, not(target_os = "linux"))))]
fn watched_voice_command(
    program: &Path,
    args: impl Iterator<Item = OsString>,
) -> io::Result<Command> {
    let voice = voice_command(program, args)?;
    let mut command = Command::new("/bin/sh");
    command
        .args(["-c", WATCHED_VOICE, "sh"])
        .arg(voice.get_program())
        .args(voice.get_args())
        .stdin(Stdio::piped());
    if let Some(folder) = voice.get_current_dir() {
        command.current_dir(folder);
    }
    for (name, value) in voice.get_envs() {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
    Ok(command)
}

/// What the voice program prints when it is asked for a device that does not exist.
pub(super) fn device_list(program: &Path) -> io::Result<String> {
    let args = ["--model", "-", "--codec", "-", "--device", "?"].map(OsString::from);
    let mut command = voice_command(program, args.into_iter())?;
    command.stdout(Stdio::null()).stderr(Stdio::piped());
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
mod tests;
