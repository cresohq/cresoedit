use std::error::Error;
use std::time::Instant;

use super::*;
use crate::test_support::write_script;

#[test]
fn install_log_keeps_streaming_after_invalid_utf8() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    // Keeps the status check after the command on a local binary instead of the user's PATH.
    let binary = temp.path().join("fake-agent");
    write_script(&binary, "#!/bin/sh\necho 1.0.0\n")?;
    let (tx, events) = async_channel::unbounded();
    spawn_streaming_task(
        ProviderId::Antigravity,
        TaskCommand::Shell(String::from(
            r"printf 'out \377\nout after\n'; printf '\376\nerr after\n' >&2",
        )),
        Vec::new(),
        Some(binary),
        ("Installed", "Install failed"),
        None,
        tx,
    )?;

    let deadline = Instant::now() + Duration::from_secs(10);
    let mut lines = Vec::new();
    loop {
        match events.try_recv() {
            Ok(CliTaskEvent::LogLine { line, .. }) => lines.push(line),
            Ok(CliTaskEvent::Finished { success, .. }) => {
                assert!(success);
                break;
            }
            Err(async_channel::TryRecvError::Empty) if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(10));
            }
            Err(err) => return Err(format!("{err}, saw {lines:?}").into()),
        }
    }
    // stdout and stderr are read on separate threads, so only the order within each holds.
    let stdout: Vec<&str> = lines
        .iter()
        .filter(|l| l.starts_with("out"))
        .map(String::as_str)
        .collect();
    let stderr: Vec<&str> = lines
        .iter()
        .filter(|l| !l.starts_with("out") && !l.starts_with('$'))
        .map(String::as_str)
        .collect();
    assert_eq!(stdout, ["out \u{fffd}", "out after"]);
    assert_eq!(stderr, ["\u{fffd}", "err after"]);
    Ok(())
}

#[test]
fn a_standalone_install_reports_its_version_or_its_error() -> Result<(), Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let binary = temp.path().join("fake-agent");
    write_script(&binary, "#!/bin/sh\necho 1.0.0\n")?;
    let provider = ProviderId::Antigravity;
    let run = |outcome: Result<(), String>| {
        let (tx, events) = async_channel::unbounded();
        let labels = ("Installed", "Install failed");
        task_runner::spawn_standalone_install(
            provider,
            Some(binary.clone()),
            labels,
            tx,
            move |log| {
                let line = String::from("Downloading");
                let _ = log.send_blocking(CliTaskEvent::LogLine { provider, line });
                outcome
            },
        );
        // The channel closes when the task is over.
        let mut seen = Vec::new();
        while let Ok(event) = events.recv_blocking() {
            seen.push(match event {
                CliTaskEvent::LogLine { line, .. } => line,
                CliTaskEvent::Finished {
                    success, message, ..
                } => format!("{success}: {message}"),
            });
        }
        seen
    };

    let installed = format!("true: Installed {} (1.0.0)", provider.display_name());
    assert_eq!(run(Ok(())), ["Downloading", installed.as_str()]);
    assert_eq!(
        run(Err(String::from("disk full"))),
        [
            "Downloading",
            "disk full",
            "false: Install failed: disk full"
        ]
    );
    Ok(())
}
