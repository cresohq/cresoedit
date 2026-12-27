use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use super::{Answer, Detected, GpuWhisper, PROGRAM_NAME, programs_of, read_answer};
use crate::segments::Segment;

const LIMIT: Duration = Duration::from_secs(20);

/// Runs `script` as the program.
fn whisper(script: &str, limit: Duration) -> io::Result<Option<GpuWhisper>> {
    let mut command = Command::new("sh");
    command.args(["-c", script]);
    GpuWhisper::run(command, limit)
}

#[test]
fn requests_and_answers_belong_together() -> Result<(), Box<dyn std::error::Error>> {
    // Two samples are four bytes. `head -c` would read ahead on macOS and swallow what follows.
    let script = r"
        bytes() { dd bs=1 count=$1 2>/dev/null; }
        echo 'ready A card'
        read -r request; bytes 4 >/dev/null
        [ $request = 'detect de 2' ] || exit 1
        echo 'language en 0.5 0.25'
        read -r request; [ $request = 'write de 5 2' ] || exit 1
        [ $(bytes 5) = Rust, ] || exit 1; bytes 4 >/dev/null
        printf 'segments 2\n0.1 7\n Größ0.9 0\n'
        cat >/dev/null
    "
    .replace("$request", "\"$request\"");
    let whisper = whisper(&script, LIMIT)?.ok_or("there is a card")?;
    let detected = Detected {
        code: String::from("en"),
        probability: 0.5,
        named: 0.25,
    };
    assert_eq!(whisper.detect(&[1, 2], Some("de"))?, detected);
    let segments = whisper.write_down(&[1, 2], "de", "Rust,")?;
    let texts: Vec<&str> = segments.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(texts, [" Größ", ""]);
    let started = Instant::now();
    drop(whisper);
    assert!(started.elapsed() < LIMIT);
    Ok(())
}

#[test]
fn a_computer_without_a_graphics_card_says_so() -> io::Result<()> {
    assert!(whisper("echo none", LIMIT)?.is_none());
    Ok(())
}

#[test]
fn a_program_that_does_not_work_is_no_reason_to_wait() -> Result<(), Box<dyn std::error::Error>> {
    assert!(whisper("exit 1", LIMIT).is_err());
    assert!(whisper("echo hello", LIMIT).is_err());
    let hanging = whisper("exec sleep 60", Duration::from_millis(50));
    assert_eq!(
        hanging.map(|_| ()).map_err(|err| err.kind()),
        Err(io::ErrorKind::TimedOut)
    );
    let crashing = whisper("echo ready x; read -r request; exit 1", LIMIT)?.ok_or("no card")?;
    assert!(crashing.write_down(&[1], "de", "").is_err());
    assert!(crashing.write_down(&[1], "de", "").is_err());
    Ok(())
}

#[test]
fn answers_that_make_no_sense_are_errors() {
    let read = |text: &str| read_answer(&mut text.as_bytes());
    let segment = Segment {
        text: String::from("a\nb"),
        no_speech_prob: 0.5,
    };
    assert_eq!(
        read("segments 1\n0.5 3\na\nb").ok(),
        Some(Answer::Segments(vec![segment]))
    );
    for text in [
        "",
        "error\n",
        "segments\n",
        "segments 1\n",
        "segments 1\n0.5 9\nshort",
        "segments 1\n0.5 99999999999\n",
        "language en x 0\n",
    ] {
        assert!(read(text).is_err(), "{text}");
    }
}

#[test]
fn the_program_is_next_to_the_app() {
    let found: Vec<PathBuf> = programs_of(Path::new("/opt/bin/cresoedit")).collect();
    assert_eq!(found, [Path::new("/opt/bin").join(PROGRAM_NAME)]);
}
