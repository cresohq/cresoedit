//! `cresoedit --voice <program> …`: runs the voice and ends it with the editor.
//!
//! The voice program knows nothing about CresoEdit and would keep its memory after a crash of the
//! editor. This small process in between notices that its input closed, whatever the reason, and
//! ends the voice.

use std::ffi::OsString;
use std::io::{self, Read};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

/// Command-line flag that makes the `cresoedit` binary run the voice.
pub const VOICE_CLI_ARG: &str = "--voice";

const POLL: Duration = Duration::from_millis(200);

/// Runs the voice when the process was started with [`VOICE_CLI_ARG`] as its first argument.
///
/// Returns `Some(exit_code)` in that case, so `main` ends without starting the editor.
#[must_use]
pub fn run_voice_guard_if_requested() -> Option<u8> {
    let mut args = std::env::args_os().skip(1);
    if args.next()? != VOICE_CLI_ARG {
        return None;
    }
    let program = args.next()?;
    Some(u8::from(guard(&program, args, io::stdin()).is_err()))
}

fn guard(
    program: &OsString,
    args: impl Iterator<Item = OsString>,
    mut input: impl Read + Send + 'static,
) -> io::Result<()> {
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::null());
    creso_core::child_env::hide_console(&mut command);
    let mut child = command.spawn()?;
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

#[cfg(all(test, unix))]
mod tests {
    use std::io;
    use std::time::{Duration, Instant};

    use super::guard;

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
        let result = guard(
            &"sleep".into(),
            ["60".into()].into_iter(),
            OpenFor(Duration::from_millis(50)),
        );
        assert!(result.is_ok());
        assert!(started.elapsed() < Duration::from_secs(20));
    }

    #[test]
    fn the_guard_ends_with_the_voice() {
        let forever = OpenFor(Duration::from_secs(30));
        assert!(guard(&"true".into(), std::iter::empty(), forever).is_err());
        assert!(guard(&"/no/such/voice".into(), std::iter::empty(), io::empty()).is_err());
    }
}
