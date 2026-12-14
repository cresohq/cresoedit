//! One running extension process with piped stdin/stdout and a drained stderr.

use std::io::{self, BufReader, Write as _};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::Duration;

use creso_extension_api::paged::{MAX_RESPONSE_LINE, PagedRequest, PagedResponse};

use super::lines::{self, Line};
use crate::ExtensionError;
use crate::native_binary::NativeBinary;

/// stderr bytes kept for the debug log.
const STDERR_HEAD: usize = 4096;

type LineResult = Result<Vec<u8>, ExtensionError>;

/// A running process. Requests go out one at a time; responses arrive from a reader thread.
#[derive(Debug)]
pub(super) struct Process {
    child: Child,
    stdin: Option<ChildStdin>,
    responses: Receiver<LineResult>,
}

impl Process {
    /// Starts the extension's executable with a cleared environment.
    pub(super) fn start(binary: &NativeBinary) -> Result<Self, ExtensionError> {
        let mut command = binary.command()?;
        Self::configure(&mut command);
        let log = binary.log_id().map(str::to_owned);
        Self::from_child(binary.spawn(&mut command)?, log)
    }

    /// Starts `executable` with a cleared environment.
    #[cfg(all(test, unix))]
    pub(super) fn spawn(executable: &std::path::Path) -> Result<Self, ExtensionError> {
        let mut command = Command::new(executable);
        Self::configure(&mut command);
        Self::from_child(crate::spawn::spawn_retrying_busy(&mut command)?, None)
    }

    fn configure(command: &mut Command) {
        command
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
    }

    fn from_child(mut child: Child, log: Option<String>) -> Result<Self, ExtensionError> {
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().ok_or(ExtensionError::InvalidResponse)?;
        if let Some(stderr) = child.stderr.take() {
            std::thread::Builder::new()
                .name("paged-extension-stderr".into())
                .spawn(move || {
                    if let Some(id) = log {
                        crate::logs::drain_stderr(&id, stderr);
                        return;
                    }
                    let head = lines::drain_keeping_head(stderr, STDERR_HEAD);
                    if !head.is_empty() {
                        tracing::debug!(
                            target: "creso_extensions::paged",
                            stderr = %String::from_utf8_lossy(&head),
                            "paged-document extension wrote to stderr"
                        );
                    }
                })?;
        }
        let (sender, responses) = mpsc::channel();
        std::thread::Builder::new()
            .name("paged-extension-stdout".into())
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                loop {
                    let line = match lines::read_line(&mut reader, MAX_RESPONSE_LINE) {
                        Ok(Some(Line::Complete(line))) => Ok(line),
                        Ok(Some(Line::TooLong)) => Err(ExtensionError::ResponseTooLarge),
                        Ok(None) => break,
                        Err(error) => Err(ExtensionError::Io(error)),
                    };
                    let stop = line.is_err();
                    if sender.send(line).is_err() || stop {
                        break;
                    }
                }
            })?;
        Ok(Self {
            child,
            stdin,
            responses,
        })
    }

    /// Sends `request` and waits up to `timeout` for the response with the same id.
    pub(super) fn call(
        &mut self,
        request: &PagedRequest,
        timeout: Duration,
    ) -> Result<PagedResponse, ExtensionError> {
        self.send(request)?;
        let line = match self.responses.recv_timeout(timeout) {
            Ok(line) => line?,
            Err(RecvTimeoutError::Timeout) => return Err(ExtensionError::Timeout),
            Err(RecvTimeoutError::Disconnected) => return Err(self.exit_error()),
        };
        let response: PagedResponse = serde_json::from_slice(&line)?;
        if response.id() != request.id() {
            return Err(ExtensionError::InvalidResponse);
        }
        Ok(response)
    }

    /// Writes one request line.
    pub(super) fn send(&mut self, request: &PagedRequest) -> Result<(), ExtensionError> {
        let stdin = self.stdin.as_mut().ok_or(ExtensionError::InvalidResponse)?;
        let mut line = serde_json::to_vec(request).map_err(ExtensionError::Request)?;
        line.push(b'\n');
        match stdin.write_all(&line).and_then(|()| stdin.flush()) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Err(self.exit_error()),
            Err(error) => Err(error.into()),
        }
    }

    fn exit_error(&mut self) -> ExtensionError {
        match crate::spawn::wait_exit(&mut self.child, Duration::from_millis(200)) {
            Ok(Some(status)) => ExtensionError::Exit(status),
            _ => ExtensionError::InvalidResponse,
        }
    }

    /// Sends `close`, waits up to `grace` for the exit, then kills the process.
    pub(super) fn close(mut self, request: &PagedRequest, grace: Duration) {
        let _ = self.send(request);
        self.stdin = None;
        if !matches!(crate::spawn::wait_exit(&mut self.child, grace), Ok(Some(_))) {
            crate::spawn::kill_group(&mut self.child);
            let _ = self.child.wait();
        }
    }

    /// Closes stdin and kills without waiting; returns the child for reaping elsewhere.
    pub(super) fn abandon(mut self) -> Child {
        self.stdin = None;
        crate::spawn::kill_group(&mut self.child);
        self.child
    }
}
