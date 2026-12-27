use std::error::Error;
use std::io::{self, BufRead as _, BufReader, Read};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use super::super::{guard, output_within, voice_command};
use super::end_with_this_process;

const SOON: Duration = Duration::from_secs(20);

/// Input that stays open for a while, as while the editor runs.
struct OpenFor(Duration);

impl Read for OpenFor {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        std::thread::sleep(self.0);
        Ok(0)
    }
}

/// Runs for a minute.
fn voice() -> Command {
    let mut voice = Command::new("ping");
    voice.args(["-n", "60", "127.0.0.1"]);
    voice
}

#[test]
fn the_voice_ends_with_the_editor() {
    let started = Instant::now();
    assert!(guard(voice(), OpenFor(Duration::from_millis(50))).is_ok());
    assert!(started.elapsed() < SOON);
}

#[test]
fn the_guard_ends_with_the_voice() {
    let forever = OpenFor(Duration::from_secs(30));
    assert!(guard(Command::new("hostname"), forever).is_err());
    assert!(guard(Command::new("no-such-voice"), io::empty()).is_err());
}

#[test]
#[ignore = "the process that a_killed_guard_takes_the_voice_along kills"]
fn guard_to_kill() -> io::Result<()> {
    guard(voice(), OpenFor(Duration::from_secs(60)))
}

#[test]
fn a_killed_guard_takes_the_voice_along() -> Result<(), Box<dyn Error>> {
    let name = "voice::guard::job::tests::guard_to_kill";
    let mut guard = Command::new(std::env::current_exe()?)
        .args(["--ignored", "--exact", name, "--nocapture"])
        .stdout(Stdio::piped())
        .spawn()?;
    // The voice writes to the same pipe, so it stays open for as long as one of the two runs.
    let mut output = BufReader::new(guard.stdout.take().ok_or("no output")?);
    // Not always UTF-8: `ping` speaks the language of Windows.
    let mut line = Vec::new();
    while !line.windows(9).any(|part| part == b"127.0.0.1") {
        line.clear();
        if output.read_until(b'\n', &mut line)? == 0 {
            return Err("the voice did not start".into());
        }
    }
    let killed = Instant::now();
    guard.kill()?;
    guard.wait()?;
    output.read_to_end(&mut Vec::new())?;
    assert!(killed.elapsed() < SOON);
    Ok(())
}

#[test]
fn the_voice_goes_before_other_programs() -> Result<(), Box<dyn Error>> {
    let mut child = voice().stdout(Stdio::null()).spawn()?;
    let job = end_with_this_process(&child)?;
    let ask = format!("(Get-Process -Id {}).PriorityClass", child.id());
    let answer = Command::new("powershell.exe")
        .args(["-NoProfile", "-Command", &ask])
        .output();
    // Ends the voice.
    drop(job);
    child.wait()?;
    assert_eq!(String::from_utf8(answer?.stdout)?.trim(), "AboveNormal");
    Ok(())
}

#[test]
fn a_program_that_hangs_is_not_waited_for() {
    let mut hanging = voice();
    hanging.stdout(Stdio::null()).stderr(Stdio::piped());
    let started = Instant::now();
    let output = output_within(hanging, Duration::from_millis(50));
    assert_eq!(
        output.map_err(|err| err.kind()),
        Err(io::ErrorKind::TimedOut)
    );
    assert!(started.elapsed() < SOON);
}

#[test]
fn the_voice_never_runs_in_the_current_folder() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let program = folder.path().join("voice.exe");
    std::fs::copy(std::env::var("COMSPEC")?, &program)?;
    let args = ["/d", "/c", "cd"].map(Into::into);
    let output = voice_command(&program, args.into_iter())?.output()?;
    let seen = String::from_utf8(output.stdout)?;
    assert_eq!(
        Path::new(seen.trim_end()).canonicalize()?,
        folder.path().canonicalize()?
    );
    Ok(())
}
