//! An older manager starts the program that takes its place, and goes on itself when that fails.
//!
//! The two talk through the input and output of the new process, so nobody else can take part and
//! nothing the old one hands over touches the disk:
//!
//! 1. The new one says its greeting: the program starts and knows how to do this.
//! 2. The old one saves everything, lets go of its lock, and hands over its state.
//! 3. The new one says that it listens. Until then the old process waits, and nobody else can
//!    start a manager, because it holds the lock for that.

use std::io::{self, BufRead as _, BufReader, Read as _, Write as _};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc as std_mpsc;
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tracing::warn;

use crate::greeting::Greeting;
use crate::server::Before;
use crate::start::{self, MANAGER_CLI_ARG, SUCCEED_ARG};

/// In front of what the new process says; an `AppImage` may print lines of its own.
const MARK: &str = "creso-manager ";
/// How long a new manager may take to listen, with loading what it needs. Clients wait longer.
pub(crate) const READY_LIMIT: Duration = Duration::from_secs(20);

/// What the new process says.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Line {
    Hello(Greeting),
    Ready,
}

/// A process that is to become the manager. Dropping it ends it.
#[derive(Debug)]
pub(crate) struct Successor {
    child: Option<Child>,
    input: Option<ChildStdin>,
    /// Closed when the process says nothing more.
    greeting: mpsc::Receiver<Greeting>,
    ready: std_mpsc::Receiver<()>,
}

impl Successor {
    pub(crate) fn start(program: &Path) -> io::Result<Self> {
        let mut command = Command::new(program);
        command
            .args([MANAGER_CLI_ARG, SUCCEED_ARG])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .current_dir("/");
        creso_core::child_env::sanitize(&mut command);
        let mut child = command.spawn()?;
        let (input, output) = (child.stdin.take(), child.stdout.take());
        let (greeting_sender, greeting) = mpsc::channel(1);
        let (ready_sender, ready) = std_mpsc::channel();
        // From here on it ends with an error, too.
        let successor = Self {
            child: Some(child),
            input,
            greeting,
            ready,
        };
        let output = output.ok_or_else(|| io::Error::other("no output"))?;
        thread::Builder::new()
            .name(String::from("creso-manager-next"))
            .spawn(move || {
                // Closes `greeting` when it ends without one.
                let mut greeting = Some(greeting_sender);
                for line in BufReader::new(output).lines().map_while(Result::ok) {
                    match line.strip_prefix(MARK).map(serde_json::from_str) {
                        Some(Ok(Line::Hello(said))) => {
                            if let Some(greeting) = greeting.take() {
                                // Nobody waits for it when the successor was given up.
                                let _ = greeting.try_send(said);
                            }
                        }
                        Some(Ok(Line::Ready)) => {
                            let _ = ready_sender.send(());
                        }
                        Some(Err(err)) => warn!(%err, "The next chat manager is not understood"),
                        None => {}
                    }
                }
            })?;
        Ok(successor)
    }

    /// Waits until the program introduced itself. `None` when it ended before that.
    pub(crate) async fn greeting(&mut self) -> Option<Greeting> {
        self.greeting.recv().await
    }

    /// Hands over `state` and waits until the new manager listens.
    ///
    /// # Errors
    /// When it does not. It is ended then.
    pub(crate) fn take_over(mut self, state: Vec<u8>) -> io::Result<()> {
        let mut input = self
            .input
            .take()
            .ok_or_else(|| io::Error::other("no input"))?;
        // On a thread of its own: a program that hangs reads nothing.
        thread::Builder::new()
            .name(String::from("creso-manager-state"))
            .spawn(move || {
                let sent =
                    writeln!(input, "{}", state.len()).and_then(|()| input.write_all(&state));
                if let Err(err) = sent {
                    warn!(%err, "Could not hand over to the next chat manager");
                }
            })?;
        match self.ready.recv_timeout(READY_LIMIT) {
            Ok(()) => {
                // It lives on.
                self.child = None;
                Ok(())
            }
            Err(std_mpsc::RecvTimeoutError::Timeout) => Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "it does not listen",
            )),
            Err(std_mpsc::RecvTimeoutError::Disconnected) => Err(io::Error::other("it ended")),
        }
    }
}

impl Drop for Successor {
    fn drop(&mut self) {
        if let Some(child) = &mut self.child {
            // It may have ended by itself.
            let _ = child.kill();
            if let Err(err) = child.wait() {
                warn!(%err, "Could not wait for the next chat manager");
            }
        }
    }
}

fn say(line: &Line) -> io::Result<()> {
    let line = serde_json::to_string(line)?;
    let mut out = io::stdout().lock();
    writeln!(out, "{MARK}{line}")?;
    out.flush()
}

/// The side of the new process: introduces itself and waits for the state of the old manager.
pub(crate) fn before(greeting: &Greeting) -> io::Result<Before> {
    if !start::succeeds() {
        return Ok(Before::Nobody);
    }
    say(&Line::Hello(greeting.clone()))?;
    let mut input = io::stdin().lock();
    let mut length = String::new();
    if input.read_line(&mut length)? == 0 {
        return Ok(Before::GoesOn);
    }
    let length: usize = length.trim().parse().map_err(io::Error::other)?;
    let mut state = Vec::new();
    input.read_to_end(&mut state)?;
    if state.len() != length {
        // The old one is gone. Everything else is on the disk.
        warn!("The state of the chat manager before this one is incomplete");
        state.clear();
    }
    Ok(Before::Ended(state))
}

/// Tells the old manager that this one listens.
pub(crate) fn listens() {
    if let Err(err) = say(&Line::Ready) {
        warn!(%err, "Could not tell the chat manager before this one");
    }
}
