//! One-shot input for CLI logins that ask for a browser authorization code.

use std::io::{self, Write as _};
use std::process::{Child, ExitStatus};
use std::thread;
use std::time::Duration;

use async_channel::{Receiver, Sender};
use wait_timeout::ChildExt as _;

/// How the caller completes a running account login.
#[derive(Debug)]
pub enum AccountLogin {
    /// The CLI handles sign-in in the browser.
    Browser,
    /// Send the authorization code or callback URL once. Drop the sender to close stdin.
    Code(Sender<String>),
}

pub(super) fn wait_for_login(
    child: &mut Child,
    input: &Receiver<String>,
) -> io::Result<ExitStatus> {
    let stdin = child.stdin.take();
    let writer_input = input.clone();
    let writer = thread::Builder::new()
        .name(String::from("creso-cli-login-input"))
        .spawn(move || -> io::Result<()> {
            if let (Some(mut stdin), Ok(code)) = (stdin, writer_input.recv_blocking()) {
                writeln!(stdin, "{code}")?;
            }
            Ok(())
        });

    let result = writer.as_ref().map_or_else(
        |_| Ok(None),
        |_| child.wait_timeout(Duration::from_mins(10)),
    );
    if !matches!(result, Ok(Some(_))) {
        let _ = child.kill();
        let _ = child.wait();
    }
    input.close();
    writer?
        .join()
        .map_err(|_| io::Error::other("Could not send sign-in input"))??;
    result?.ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "Sign-in timed out"))
}
