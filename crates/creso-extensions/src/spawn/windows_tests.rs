//! Windows: extension processes run without a console and take their helpers with them.

use std::error::Error;
use std::io::Read as _;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use super::{end, spawn_retrying_busy, wait_exit};

/// A `cmd.exe` that starts a helper sharing its stdout, then keeps running itself. Both wait for
/// the end of standard input, so they run until the test closes it, however busy the machine is.
fn with_helper() -> Command {
    let mut command = Command::new("cmd.exe");
    command
        .args(["/D", "/C", "start /b findstr x >nul & findstr x >nul"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    command
}

#[test]
fn output_still_arrives_without_a_console() -> Result<(), Box<dyn Error>> {
    let mut command = Command::new("cmd.exe");
    command
        .args(["/D", "/C", "echo ready"])
        .stdout(Stdio::piped());
    let output = spawn_retrying_busy(&mut command)?.wait_with_output()?;
    assert!(output.status.success());
    assert_eq!(String::from_utf8(output.stdout)?.trim(), "ready");
    Ok(())
}

#[test]
fn ending_a_running_extension_ends_its_helpers() -> Result<(), Box<dyn Error>> {
    let mut child = spawn_retrying_busy(&mut with_helper())?;
    let mut stdout = child.stdout.take().ok_or("no stdout")?;
    // Held open until the end, so only ending the tree can stop the helper.
    let stdin = child.stdin.take().ok_or("no stdin")?;
    assert!(wait_exit(&mut child, Duration::from_millis(300))?.is_none());
    end(child, Duration::ZERO, false);
    // The pipe ends only once the helper holding it is gone as well.
    let (done_tx, done_rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut rest = Vec::new();
        let _ = done_tx.send(stdout.read_to_end(&mut rest).map(|_| rest));
    });
    let rest = done_rx.recv_timeout(Duration::from_secs(10))??;
    assert_eq!(rest, Vec::<u8>::new());
    drop(stdin);
    Ok(())
}
