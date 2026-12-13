//! Extension side of a session: handshake, ordered dispatch and cooperative cancellation.

use std::collections::{HashSet, VecDeque};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::{
    ExtensionMessage, Handle, HostMessage, MAX_LINE, MAX_MESSAGE, VERSION, negotiate, valid_name,
};

/// Host messages read ahead while a request runs. A full buffer stops reading stdin, so a busy
/// extension pushes back on the host instead of buffering without limit.
const READ_AHEAD: usize = 64;

/// One request, as handed to [`Service::call`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Incoming {
    /// Request id.
    pub id: u64,
    /// Operation name.
    pub method: String,
    /// Resource the request refers to.
    pub handle: Option<Handle>,
    /// Version of that resource the request was built from.
    pub revision: Option<u64>,
    /// Method-specific arguments.
    pub params: Value,
    /// When the host gives up on this request.
    pub deadline: Instant,
}

/// Answer to one request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// Success with a method-specific value.
    Value(Value),
    /// Failure shown to the user. Longer messages are shortened.
    Error(String),
    /// The work stopped because [`Context::is_cancelled`] returned `true`.
    Cancelled,
}

/// Behavior of a session extension.
pub trait Service {
    /// Called once after a successful handshake with the negotiated capabilities.
    fn start(&mut self, purpose: &str, capabilities: &[String]) {
        let _ = (purpose, capabilities);
    }

    /// Handles one request. Long work should check [`Context::is_cancelled`] regularly.
    fn call(&mut self, context: &mut Context<'_>, request: Incoming) -> Reply;

    /// The host no longer uses `handle`.
    fn release(&mut self, handle: Handle) {
        let _ = handle;
    }
}

/// Access to host messages that arrived while the current request runs.
#[derive(Debug)]
pub struct Context<'a> {
    current: u64,
    inbox: &'a mut Inbox,
}

impl Context<'_> {
    /// Whether the host cancelled the current request or asked the process to exit.
    pub fn is_cancelled(&mut self) -> bool {
        self.inbox.poll();
        self.inbox.shutdown || self.inbox.cancelled.contains(&self.current)
    }
}

#[derive(Debug)]
struct Inbox {
    receiver: Receiver<io::Result<HostMessage>>,
    queued: VecDeque<HostMessage>,
    /// Cancelled ids of the running request and of queued requests.
    cancelled: HashSet<u64>,
    current: Option<u64>,
    /// No more messages will arrive: shutdown, end of input or a read error.
    closed: bool,
    /// The host asked the process to exit; queued requests are dropped unanswered.
    shutdown: bool,
    error: Option<io::Error>,
}

impl Inbox {
    /// Moves everything that has arrived into the queue and records cancellations.
    fn poll(&mut self) {
        // Stop draining when the queue is full, so the read-ahead limit keeps pushing back.
        while !self.closed && self.queued.len() < READ_AHEAD {
            match self.receiver.try_recv() {
                Ok(message) => self.accept(message),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => self.closed = true,
            }
        }
    }

    /// Waits for the next message to dispatch.
    fn next(&mut self) -> Option<HostMessage> {
        loop {
            if let Some(message) = self.queued.pop_front() {
                return Some(message);
            }
            if self.closed {
                return None;
            }
            match self.receiver.recv() {
                Ok(message) => self.accept(message),
                Err(_) => self.closed = true,
            }
        }
    }

    fn accept(&mut self, message: io::Result<HostMessage>) {
        match message {
            Ok(HostMessage::Cancel { id }) => {
                // Only remember ids that can still be answered, so the set stays bounded.
                let known = self.current == Some(id)
                    || self.queued.iter().any(
                        |queued| matches!(queued, HostMessage::Request { id: other, .. } if *other == id),
                    );
                if known {
                    self.cancelled.insert(id);
                }
            }
            Ok(HostMessage::Shutdown) => {
                self.shutdown = true;
                self.closed = true;
                self.queued.clear();
            }
            Ok(message) => self.queued.push_back(message),
            Err(error) => {
                self.error = Some(error);
                self.closed = true;
            }
        }
    }
}

/// Serves a session on stdin and stdout. Call this from the extension's `main`.
///
/// `supported` lists the capabilities this extension implements. Returns after a shutdown
/// request or the end of stdin.
///
/// # Errors
/// Fails on I/O errors, malformed or oversized host messages and an incompatible host.
pub fn serve(supported: &[&str], service: impl Service) -> io::Result<()> {
    serve_io(io::stdin(), io::stdout().lock(), supported, service)
}

/// [`serve`] on any byte streams, for tests and custom transports.
///
/// # Errors
/// Same as [`serve`].
pub fn serve_io(
    input: impl Read + Send + 'static,
    mut output: impl Write,
    supported: &[&str],
    mut service: impl Service,
) -> io::Result<()> {
    let (sender, receiver) = mpsc::sync_channel(READ_AHEAD);
    std::thread::Builder::new()
        .name("creso-session-stdin".into())
        .spawn(move || {
            let mut reader = BufReader::new(input);
            loop {
                let message = match read_message(&mut reader) {
                    Ok(Some(message)) => Ok(message),
                    Ok(None) => break,
                    Err(error) => Err(error),
                };
                let stop = message.is_err();
                if sender.send(message).is_err() || stop {
                    break;
                }
            }
        })?;
    let mut inbox = Inbox {
        receiver,
        queued: VecDeque::new(),
        cancelled: HashSet::new(),
        current: None,
        closed: false,
        shutdown: false,
        error: None,
    };
    handshake(&mut inbox, &mut output, supported, &mut service)?;
    while let Some(message) = inbox.next() {
        match message {
            HostMessage::Request {
                id,
                method,
                deadline_ms,
                handle,
                revision,
                params,
            } => {
                let now = Instant::now();
                // Never trust the host's number: a huge deadline must not overflow.
                let deadline = now
                    .checked_add(Duration::from_millis(deadline_ms))
                    .or_else(|| now.checked_add(Duration::from_hours(24)))
                    .unwrap_or(now);
                let reply = if inbox.cancelled.remove(&id) {
                    Reply::Cancelled
                } else {
                    inbox.current = Some(id);
                    let request = Incoming {
                        id,
                        method,
                        handle,
                        revision,
                        params,
                        deadline,
                    };
                    let reply = service.call(
                        &mut Context {
                            current: id,
                            inbox: &mut inbox,
                        },
                        request,
                    );
                    inbox.current = None;
                    inbox.cancelled.remove(&id);
                    reply
                };
                let message = answer(id, reply);
                if let Err(error) = write(&mut output, &message) {
                    if error.kind() != io::ErrorKind::InvalidData {
                        return Err(error);
                    }
                    // Too large for one line: report it instead of breaking the session.
                    let message = "The result is larger than the session limit".to_owned();
                    write(&mut output, &ExtensionMessage::Error { id, message })?;
                }
            }
            HostMessage::Release { handle } => service.release(handle),
            HostMessage::Hello { .. } => return Err(invalid("unexpected second hello")),
            // `accept` consumes these before they reach the queue.
            HostMessage::Cancel { .. } | HostMessage::Shutdown => {}
        }
    }
    inbox.error.map_or(Ok(()), Err)
}

/// Answers the host's hello and starts the service.
fn handshake(
    inbox: &mut Inbox,
    output: &mut impl Write,
    supported: &[&str],
    service: &mut impl Service,
) -> io::Result<()> {
    let Some(HostMessage::Hello {
        api_version,
        purpose,
        capabilities,
    }) = inbox.next()
    else {
        return Err(inbox
            .error
            .take()
            .unwrap_or_else(|| invalid("expected hello")));
    };
    let accepted = if api_version == VERSION && valid_name(&purpose) {
        negotiate(&capabilities, supported)
    } else {
        Vec::new()
    };
    write(
        output,
        &ExtensionMessage::Ready {
            api_version: VERSION,
            capabilities: accepted.clone(),
        },
    )?;
    if api_version != VERSION {
        return Err(invalid("incompatible host session API"));
    }
    service.start(&purpose, &accepted);
    Ok(())
}

fn answer(id: u64, reply: Reply) -> ExtensionMessage {
    match reply {
        Reply::Value(value) => ExtensionMessage::Result { id, value },
        Reply::Error(mut message) => {
            if message.trim().is_empty() {
                "The extension reported an error".clone_into(&mut message);
            }
            if message.len() > MAX_MESSAGE {
                let mut end = MAX_MESSAGE;
                while !message.is_char_boundary(end) {
                    end -= 1;
                }
                message.truncate(end);
            }
            ExtensionMessage::Error { id, message }
        }
        Reply::Cancelled => ExtensionMessage::Cancelled { id },
    }
}

fn read_message(reader: &mut impl BufRead) -> io::Result<Option<HostMessage>> {
    let mut line = Vec::new();
    let limit = u64::try_from(MAX_LINE)
        .unwrap_or(u64::MAX)
        .saturating_add(1);
    reader.take(limit).read_until(b'\n', &mut line)?;
    if line.is_empty() {
        return Ok(None);
    }
    if line.last() == Some(&b'\n') {
        line.pop();
    } else if line.len() > MAX_LINE {
        return Err(invalid("host message too large"));
    }
    Ok(Some(serde_json::from_slice(&line)?))
}

fn write(output: &mut impl Write, message: &ExtensionMessage) -> io::Result<()> {
    let mut line = serde_json::to_vec(message)?;
    if line.len() > MAX_LINE {
        return Err(invalid("extension message too large"));
    }
    line.push(b'\n');
    output.write_all(&line)?;
    output.flush()
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
