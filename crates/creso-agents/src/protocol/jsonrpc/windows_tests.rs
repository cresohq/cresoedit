//! Ending an agent on Windows also ends the processes it started.

use std::error::Error;
use std::os::windows::process::CommandExt as _;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// A helper the agent started (here `ping`, holding its output file open) ends with it.
#[test]
fn ending_an_agent_ends_the_programs_it_started() -> Result<(), Box<dyn Error>> {
    let dir = tempfile::tempdir()?;
    let output = dir.path().join("helper output.txt");
    let line = format!(
        "/d /s /c \"ping -n 60 127.0.0.1 > \"{}\"\"",
        output.display()
    );
    let mut agent = Command::new("cmd.exe")
        .raw_arg(line)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let start = Instant::now();
    while !output.exists() && start.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(output.exists(), "the helper did not start");
    // `ping` runs as a child of `cmd`: give it a moment to have started.
    std::thread::sleep(Duration::from_millis(500));
    super::kill_process_tree(&mut agent);
    let _ = agent.wait();
    // Only a running helper still holds the file open.
    let start = Instant::now();
    let mut removed = std::fs::remove_file(&output);
    while removed.is_err() && start.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(100));
        removed = std::fs::remove_file(&output);
    }
    assert!(removed.is_ok(), "the helper still runs: {removed:?}");
    Ok(())
}
