//! `killall cresoedit` ends the editor and the guard of the voice at once: they have the same name.

#![cfg(unix)]

use std::error::Error;
use std::io::{BufRead as _, BufReader, Read as _};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[test]
fn the_voice_ends_with_a_guard_that_is_ended_itself() -> Result<(), Box<dyn Error>> {
    for signal in ["-TERM", "-KILL"] {
        let mut guard = Command::new(env!("CARGO_BIN_EXE_cresoedit"))
            .args(["--voice", "/bin/sh", "-c", "echo runs; exec sleep 30"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        // Stays open, so that the end of the guard is all that the voice can notice.
        let editor = guard.stdin.take();
        // The voice writes to the same pipe, so it stays open for as long as one of the two runs.
        let mut output = BufReader::new(guard.stdout.take().ok_or("no output")?);
        let mut line = String::new();
        output.read_line(&mut line)?;
        assert_eq!(line, "runs\n", "{signal}: the voice did not start");
        let ended = Instant::now();
        let id = guard.id().to_string();
        assert!(Command::new("kill").args([signal, &id]).status()?.success());
        guard.wait()?;
        output.read_to_end(&mut Vec::new())?;
        assert!(
            ended.elapsed() < Duration::from_secs(20),
            "{signal}: the voice stayed"
        );
        drop(editor);
    }
    Ok(())
}
