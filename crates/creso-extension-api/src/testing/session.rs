//! One running extension process and its messages.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::TestError;
use crate::dialog::Answer;
use crate::session::{
    ExtensionMessage, Handle, HostMessage, MAX_LINE, MAX_NOTIFY, PURPOSE, VERSION, reply_limit,
};
use crate::settings::Settings;

/// Time allowed for the handshake, as in CresoEdit.
const HANDSHAKE: Duration = Duration::from_secs(10);
/// Longest wait of [`TestSession::call`] and [`TestSession::wait_for`].
const DEADLINE: Duration = Duration::from_secs(60);
/// How long a process may take to exit before it is killed.
const GRACE: Duration = Duration::from_secs(2);

/// A running extension process. Dropping it asks the process to exit and kills it when it does
/// not.
///
/// Requests run one at a time: a second thread waits until the first has its answer.
#[derive(Debug)]
pub struct TestSession {
    capabilities: Vec<String>,
    exchange: Mutex<Exchange>,
}

/// A message and its size in bytes.
type Line = (usize, ExtensionMessage);

#[derive(Debug)]
struct Exchange {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<Result<Line, TestError>>,
    last_id: u64,
    last_handle: u64,
    /// Messages that answer no request, in the order they arrived.
    unasked: Vec<ExtensionMessage>,
}

impl TestSession {
    /// Starts `program` and asks for `capabilities`, for example
    /// [`crate::editors::CAPABILITY`].
    ///
    /// # Errors
    /// Fails when the program does not start or its handshake is not valid.
    pub fn start(
        program: impl AsRef<Path>,
        capabilities: &[&str],
        settings: Settings,
    ) -> Result<Self, TestError> {
        let mut child = Command::new(program.as_ref())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let stdin = child.stdin.take();
        let (send, lines) = mpsc::channel();
        if let Some(stdout) = child.stdout.take() {
            thread::spawn(move || {
                let mut stdout = BufReader::new(stdout);
                while let Some(message) = read_message(&mut stdout) {
                    let broken = message.is_err();
                    if send.send(message).is_err() || broken {
                        return;
                    }
                }
            });
        }
        let mut session = Self {
            capabilities: Vec::new(),
            exchange: Mutex::new(Exchange {
                child,
                stdin,
                lines,
                last_id: 0,
                last_handle: 0,
                unasked: Vec::new(),
            }),
        };
        let requested: Vec<String> = capabilities.iter().map(|name| (*name).to_owned()).collect();
        let accepted = session.exchange().shake_hands(&requested, settings)?;
        session.capabilities = accepted;
        Ok(session)
    }

    fn exchange(&self) -> MutexGuard<'_, Exchange> {
        self.exchange.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The capabilities the extension accepted.
    pub fn capabilities(&self) -> &[String] {
        &self.capabilities
    }

    /// A handle no other resource of this session has.
    pub fn new_handle(&self) -> Handle {
        let mut exchange = self.exchange();
        exchange.last_handle += 1;
        Handle(exchange.last_handle)
    }

    /// Sends a request and waits up to a minute for its answer. CresoEdit waits less for most
    /// methods: use [`Self::call_within`] to test that.
    ///
    /// # Errors
    /// Fails when the extension answers with an error or too late, when it ends, and when the
    /// answer is not a `T` or larger than [`reply_limit`].
    pub fn call<T: DeserializeOwned>(
        &self,
        method: &str,
        handle: Option<Handle>,
        params: &(impl Serialize + ?Sized),
    ) -> Result<T, TestError> {
        self.call_within(DEADLINE, method, handle, params)
    }

    /// [`Self::call`] with the time the extension has.
    ///
    /// # Errors
    /// As [`Self::call`].
    pub fn call_within<T: DeserializeOwned>(
        &self,
        deadline: Duration,
        method: &str,
        handle: Option<Handle>,
        params: &(impl Serialize + ?Sized),
    ) -> Result<T, TestError> {
        let params = serde_json::to_value(params)?;
        let value = self.exchange().call(deadline, method, handle, params)?;
        Ok(serde_json::from_value(value)?)
    }

    /// Sends a message that expects no answer, for example [`HostMessage::settings_changed`].
    ///
    /// # Errors
    /// Fails when the process has ended or the message is too large.
    pub fn send(&self, message: &HostMessage) -> Result<(), TestError> {
        self.exchange().send(message)
    }

    /// Answers a dialog the extension showed.
    ///
    /// # Errors
    /// As [`Self::send`].
    pub fn answer(&self, answer: Answer) -> Result<(), TestError> {
        self.send(&HostMessage::answer(answer))
    }

    /// Takes the messages that answered no request so far: dialogs, notifications, progress,
    /// and requests to draw a view again.
    pub fn take_unasked(&self) -> Vec<ExtensionMessage> {
        let mut exchange = self.exchange();
        while let Ok(Ok((_, message))) = exchange.lines.try_recv() {
            exchange.unasked.push(message);
        }
        std::mem::take(&mut exchange.unasked)
    }

    /// Waits up to a minute for a message that answers no request and matches `wanted`, and
    /// takes it. Other messages stay for [`Self::take_unasked`].
    ///
    /// # Errors
    /// Fails when none arrives in time or the process ends.
    pub fn wait_for(
        &self,
        wanted: impl Fn(&ExtensionMessage) -> bool,
    ) -> Result<ExtensionMessage, TestError> {
        let mut exchange = self.exchange();
        if let Some(index) = exchange.unasked.iter().position(&wanted) {
            return Ok(exchange.unasked.remove(index));
        }
        let end = Instant::now() + DEADLINE;
        loop {
            let (_, message) = exchange.receive(end)?;
            if wanted(&message) {
                return Ok(message);
            }
            exchange.unasked.push(message);
        }
    }

    /// Kills the process, as after a crash. Later requests fail with [`TestError::Stopped`].
    pub fn kill(&self) {
        self.exchange().kill();
    }

    /// Whether the process still runs.
    pub fn is_running(&self) -> bool {
        matches!(self.exchange().child.try_wait(), Ok(None))
    }
}

impl Drop for TestSession {
    fn drop(&mut self) {
        self.exchange().shut_down();
    }
}

impl Exchange {
    fn shake_hands(
        &mut self,
        requested: &[String],
        settings: Settings,
    ) -> Result<Vec<String>, TestError> {
        self.send(&HostMessage::hello(
            VERSION,
            PURPOSE,
            requested.to_owned(),
            settings,
        ))?;
        let ExtensionMessage::Ready {
            api_version,
            capabilities,
        } = self.receive(Instant::now() + HANDSHAKE)?.1
        else {
            return Err(TestError::protocol("the first message is not `ready`"));
        };
        if api_version == 0 || api_version > VERSION {
            return Err(TestError::protocol(format!(
                "`ready` names version {api_version}, the host has {VERSION}"
            )));
        }
        for (index, name) in capabilities.iter().enumerate() {
            if !requested.contains(name) || capabilities.iter().take(index).any(|it| it == name) {
                return Err(TestError::protocol(format!(
                    "`ready` names {name}, which was not asked for or is there twice"
                )));
            }
        }
        Ok(capabilities)
    }

    fn call(
        &mut self,
        deadline: Duration,
        method: &str,
        handle: Option<Handle>,
        params: Value,
    ) -> Result<Value, TestError> {
        self.last_id += 1;
        let id = self.last_id;
        let end = Instant::now() + deadline;
        let deadline = u64::try_from(deadline.as_millis()).unwrap_or(u64::MAX);
        self.send(&HostMessage::request(id, method, deadline, params).with_resource(handle, None))?;
        loop {
            let (size, message) = self.receive(end)?;
            match (message.id(), message) {
                // The late answer to a request that ran out of time.
                (Some(answered), _) if answered < id => {}
                (Some(answered), _) if answered != id => {
                    return Err(TestError::protocol(format!(
                        "an answer to request {answered}, which is not open"
                    )));
                }
                (_, ExtensionMessage::Result { .. }) if size > reply_limit(method) => {
                    return Err(TestError::protocol(format!(
                        "the answer to {method} has {size} bytes, {} are allowed",
                        reply_limit(method)
                    )));
                }
                (_, ExtensionMessage::Result { value, .. }) => return Ok(value),
                (_, ExtensionMessage::Error { message, .. }) => {
                    return Err(TestError::Extension(message));
                }
                (_, ExtensionMessage::Cancelled { .. }) => return Err(TestError::Cancelled),
                (_, unasked) => self.unasked.push(unasked),
            }
        }
    }

    fn send(&mut self, message: &HostMessage) -> Result<(), TestError> {
        let mut line = serde_json::to_vec(message)?;
        if line.len() > MAX_LINE {
            return Err(TestError::protocol("a request larger than `MAX_LINE`"));
        }
        line.push(b'\n');
        let stdin = self.stdin.as_mut().ok_or(TestError::Stopped)?;
        // The process no longer reads: it ended.
        stdin
            .write_all(&line)
            .and_then(|()| stdin.flush())
            .map_err(|_| TestError::Stopped)
    }

    fn receive(&self, end: Instant) -> Result<Line, TestError> {
        match self
            .lines
            .recv_timeout(end.saturating_duration_since(Instant::now()))
        {
            Ok(Ok((size, ExtensionMessage::Notify { .. }))) if size > MAX_NOTIFY => Err(
                TestError::protocol("a notification larger than `MAX_NOTIFY`"),
            ),
            Ok(message) => message,
            Err(RecvTimeoutError::Timeout) => Err(TestError::Timeout),
            Err(RecvTimeoutError::Disconnected) => Err(TestError::Stopped),
        }
    }

    fn kill(&mut self) {
        self.stdin = None;
        // Both fail only for a process that has ended already.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    fn shut_down(&mut self) {
        // A process that ended by itself cannot be asked any more.
        let _ = self.send(&HostMessage::Shutdown);
        self.stdin = None;
        let end = Instant::now() + GRACE;
        while matches!(self.child.try_wait(), Ok(None)) && Instant::now() < end {
            thread::sleep(Duration::from_millis(2));
        }
        self.kill();
    }
}

/// The next message, or `None` when the process closed its output.
fn read_message(stdout: &mut BufReader<ChildStdout>) -> Option<Result<Line, TestError>> {
    let mut line = Vec::new();
    let limit = MAX_LINE as u64 + 1;
    match stdout.by_ref().take(limit).read_until(b'\n', &mut line) {
        Ok(0) => return None,
        Ok(_) => {}
        Err(error) => return Some(Err(error.into())),
    }
    if line.last() == Some(&b'\n') {
        line.pop();
    } else if line.len() as u64 == limit {
        return Some(Err(TestError::protocol("a message larger than `MAX_LINE`")));
    }
    let message = serde_json::from_slice(&line).map_err(TestError::from);
    Some(message.map(|message| (line.len(), message)))
}
