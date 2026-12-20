//! Windows: extension processes run without a console and take their helpers with them.

use std::error::Error;
use std::io::Read as _;
use std::os::windows::process::CommandExt as _;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use super::{end, spawn_retrying_busy, wait_exit};

/// A `cmd.exe` that starts a helper sharing its stdout, then keeps running itself. Both wait for
/// the end of standard input, so they run until the test closes it, however busy the machine is.
///
/// `findstr` is named by its full path: `cargo test --workspace` puts every link folder of the
/// Whisper build in front of `PATH`, and `cmd` does not look past its first 8191 characters.
fn with_helper() -> Command {
    let system_root = std::env::var("SystemRoot").unwrap_or_else(|_| String::from(r"C:\Windows"));
    let findstr = format!(r#""{system_root}\System32\findstr.exe" x >nul"#);
    let mut command = Command::new("cmd.exe");
    // `cmd` reads its command line as is: Rust's quoting (`\"`) would break the quoted path.
    command
        .args(["/D", "/C"])
        .raw_arg(format!("start /b \"\" {findstr} & {findstr}"))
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
    let early = wait_exit(&mut child, Duration::from_millis(300))?;
    assert!(early.is_none(), "the extension ended on its own: {early:?}");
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
