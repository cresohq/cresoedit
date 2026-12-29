use std::error::Error;
use std::io::{self, BufRead as _, BufReader, Read as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::{guard, output_within, voice_command, watched_voice_command};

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

/// Says that it runs, then stays for a minute.
const VOICE: [&str; 2] = ["-c", "echo runs; exec sleep 30"];

#[test]
#[ignore = "the process that a_killed_guard_takes_the_voice_along kills"]
fn guard_to_kill() -> io::Result<()> {
    let voice = watched_voice_command(Path::new("/bin/sh"), VOICE.map(Into::into).into_iter())?;
    guard(voice, OpenFor(Duration::from_secs(60)))
}

#[test]
fn a_killed_guard_takes_the_voice_along() -> Result<(), Box<dyn Error>> {
    let name = "voice::guard::tests::guard_to_kill";
    let mut guard = Command::new(std::env::current_exe()?)
        .args(["--ignored", "--exact", name, "--nocapture"])
        .stdout(Stdio::piped())
        .spawn()?;
    // The voice writes to the same pipe, so it stays open for as long as one of the two runs.
    let mut output = BufReader::new(guard.stdout.take().ok_or("no output")?);
    let mut line = String::new();
    // The test runner may have written the start of the line.
    while !line.ends_with("runs\n") {
        line.clear();
        if output.read_line(&mut line)? == 0 {
            return Err("the voice did not start".into());
        }
    }
    let killed = Instant::now();
    guard.kill()?;
    guard.wait()?;
    output.read_to_end(&mut Vec::new())?;
    assert!(killed.elapsed() < Duration::from_secs(20));
    Ok(())
}

#[test]
fn a_watched_voice_still_ends_with_the_editor_and_by_itself() -> io::Result<()> {
    let shell = |script: &str| {
        let args = ["-c", script].map(Into::into);
        watched_voice_command(Path::new("/bin/sh"), args.into_iter())
    };
    let started = Instant::now();
    guard(shell("exec sleep 60")?, OpenFor(Duration::from_millis(50)))?;
    assert!(guard(shell("exit 0")?, OpenFor(Duration::from_secs(30))).is_err());
    assert!(started.elapsed() < Duration::from_secs(20));
    Ok(())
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
        let commands = [
            voice_command(&program, args.clone().into_iter())?,
            watched_voice_command(&program, args.into_iter())?,
        ];
        for mut command in commands {
            let mut voice = command.stdout(Stdio::piped()).spawn()?;
            // A watched voice ends once its input closes.
            let input = voice.stdin.take();
            let output = voice.wait_with_output()?;
            drop(input);
            let seen = String::from_utf8(output.stdout)?;
            assert_eq!(Path::new(seen.trim_end()), folder);
        }
    }
    Ok(())
}
