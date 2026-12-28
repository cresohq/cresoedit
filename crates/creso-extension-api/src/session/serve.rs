//! Extension side of a session: handshake, ordered dispatch and cooperative cancellation.

mod inbox;
mod outbox;

use std::io::{self, BufRead, BufReader, Read, Write};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;

pub use self::inbox::Notifier;
use self::inbox::{Inbox, Input, READ_AHEAD, Refreshing, Step};
use self::outbox::Outbox;
pub use self::outbox::Responder;
use super::encoded::{Encoded, EncodedResult};
use crate::dialog::{Answer, Dialog};
use crate::extension::{EVENT_CAPABILITY, Effect, Event};
use crate::settings::Settings;

use super::{
    ExtensionMessage, Handle, HostMessage, MAX_LINE, MAX_MESSAGE, MAX_PROGRESS_RATE, VERSION,
    negotiate, valid_name, valid_progress,
};

/// Shortest time between two progress updates of one request.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(1000 / MAX_PROGRESS_RATE as u64);

/// One request, as handed to [`Service::call`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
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

impl Incoming {
    /// A request `id` for `method` with `params`, without handle or revision, due by
    /// `deadline`. For tests of a [`Service`].
    pub fn new(id: u64, method: impl Into<String>, params: Value, deadline: Instant) -> Self {
        Self {
            id,
            method: method.into(),
            handle: None,
            revision: None,
            params,
            deadline,
        }
    }
}

with!(Incoming {
    with_handle(handle: opt Handle),
    with_revision(revision: opt u64),
});

/// Answer to one request.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Reply {
    /// Success with a method-specific value.
    Value(Value),
    /// Success with a value already encoded as JSON. The same answer as [`Reply::Value`] on
    /// the wire, but much cheaper for large values; build it with [`Reply::encode`].
    Encoded(Encoded),
    /// Failure shown to the user. Longer messages are shortened.
    Error(String),
    /// The work stopped because [`Context::is_cancelled`] returned `true`.
    Cancelled,
    /// A [`Responder`] answers later (see [`Context::defer`]).
    Deferred,
}

impl Reply {
    /// Success with `value`, encoded without building a [`Value`] tree. An error reply when
    /// `value` cannot be represented as JSON.
    pub fn encode(value: &(impl Serialize + ?Sized)) -> Self {
        Encoded::new(value).map_or_else(|error| Self::Error(error.to_string()), Self::Encoded)
    }
}

impl From<Effect> for Reply {
    fn from(effect: Effect) -> Self {
        match effect {
            Effect::Error { message } => Self::Error(message),
            effect => Self::encode(&effect),
        }
    }
}

/// Behavior of a session extension.
pub trait Service {
    /// Called once after a successful handshake with the negotiated capabilities. Keep
    /// `notifier` to ask the host for renders from other threads, for example a file watcher.
    fn start(&mut self, purpose: &str, capabilities: &[String], notifier: Notifier) {
        let _ = (purpose, capabilities, notifier);
    }

    /// Handles one request. Long work should check [`Context::is_cancelled`] regularly.
    fn call(&mut self, context: &mut Context<'_>, request: Incoming) -> Reply;

    /// A command runs, a command's dialog was answered, or the sidebar needs documents. Serve
    /// with the capability [`crate::extension::EVENT_CAPABILITY`] to receive events. Return an
    /// [`Effect`] with `.into()`, or defer the answer like in [`Service::call`].
    fn event(&mut self, context: &mut Context<'_>, event: Event) -> Reply {
        let _ = (context, event);
        Reply::Error("The extension does not handle commands".into())
    }

    /// The host no longer uses `handle`.
    fn release(&mut self, handle: Handle) {
        let _ = handle;
    }

    /// The user changed a setting. `settings` holds all new values; later requests see them
    /// through [`Context::settings`] as well.
    fn settings_changed(&mut self, settings: &Settings) {
        let _ = settings;
    }

    /// The user answered a dialog shown with [`Context::show`] or [`Notifier::show`].
    fn answer(&mut self, answer: Answer) {
        let _ = answer;
    }
}

/// Access to host messages that arrived while the current request runs, and to the host's
/// dialogs and progress display.
pub struct Context<'a> {
    current: u64,
    inbox: &'a mut Inbox,
    settings: &'a Settings,
    output: &'a mut dyn Write,
    /// When the last progress update of this request was sent.
    last_progress: Option<Instant>,
}

impl std::fmt::Debug for Context<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Context")
            .field("current", &self.current)
            .finish_non_exhaustive()
    }
}

impl Context<'_> {
    /// Effective values of the extension's declared settings when this request arrived.
    pub const fn settings(&self) -> &Settings {
        self.settings
    }

    /// Shows `dialog` now (see [`crate::dialog`]). The answer arrives later through
    /// [`Service::answer`], after the current request.
    ///
    /// # Errors
    /// Fails for an invalid dialog ([`io::ErrorKind::InvalidInput`]) and on I/O errors.
    pub fn show(&mut self, dialog: Dialog) -> io::Result<()> {
        self.show_dialog(dialog, None)
    }

    /// Shows `dialog` for the open document `handle` of a custom editor. The answer arrives as
    /// [`crate::editors::Input::Answer`] on that document, so its [`crate::editors::Effect`]
    /// updates the tab. Without such a document (the tab closed) it arrives through
    /// [`Service::answer`].
    ///
    /// # Errors
    /// Fails for an invalid dialog ([`io::ErrorKind::InvalidInput`]) and on I/O errors.
    pub fn show_for(&mut self, handle: Handle, dialog: Dialog) -> io::Result<()> {
        self.show_dialog(dialog, Some(handle))
    }

    fn show_dialog(&mut self, dialog: Dialog, handle: Option<Handle>) -> io::Result<()> {
        dialog
            .validate()
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
        write(self.output, &ExtensionMessage::Dialog { dialog, handle })
    }

    /// Reports progress of the current request: what happens, how far along it is in percent
    /// when known, and whether the user may cancel it ([`Context::is_cancelled`] then turns
    /// `true`). Updates faster than [`MAX_PROGRESS_RATE`] per second are skipped; returns
    /// whether this one was sent.
    ///
    /// # Errors
    /// Fails for an empty or overlong title or a percentage above 100
    /// ([`io::ErrorKind::InvalidInput`]) and on I/O errors.
    pub fn progress(
        &mut self,
        title: &str,
        percent: Option<u8>,
        cancellable: bool,
    ) -> io::Result<bool> {
        if !valid_progress(title, percent) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid progress title or percentage",
            ));
        }
        let now = Instant::now();
        if self
            .last_progress
            .is_some_and(|last| now.duration_since(last) < PROGRESS_INTERVAL)
        {
            return Ok(false);
        }
        self.last_progress = Some(now);
        write(
            self.output,
            &ExtensionMessage::Progress {
                id: self.current,
                title: title.to_owned(),
                percent,
                cancellable,
            },
        )?;
        Ok(true)
    }

    /// Lets another thread answer the current request, so the session serves the next one
    /// meanwhile. Return [`Reply::Deferred`] after handing the [`Responder`] over; any other
    /// reply answers at once and makes the responder useless. `None` when the request was
    /// deferred already.
    ///
    /// ```no_run
    /// # use creso_extension_api::session::{Context, Incoming, Reply};
    /// fn search(context: &mut Context<'_>, request: Incoming) -> Reply {
    ///     let Some(responder) = context.defer() else {
    ///         return Reply::Error("already deferred".into());
    ///     };
    ///     std::thread::spawn(move || {
    ///         let found = 42; // slow work with `request`, checking `responder.is_cancelled()`
    ///         responder.reply(Reply::Value(found.into()));
    ///     });
    ///     Reply::Deferred
    /// }
    /// ```
    pub fn defer(&mut self) -> Option<Responder> {
        self.inbox.defer()
    }

    /// Whether the host cancelled the current request or asked the process to exit.
    pub fn is_cancelled(&mut self) -> bool {
        self.inbox.poll();
        self.inbox.shutdown || self.inbox.cancelled.contains(&self.current)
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
    let outbox = Outbox::new(sender.clone());
    let refreshing = Refreshing::default();
    let notifier = Notifier::new(sender.clone(), outbox.clone(), refreshing.clone());
    std::thread::Builder::new()
        .name("creso-session-stdin".into())
        .spawn(move || read_host(input, &sender))?;
    let mut inbox = Inbox::new(receiver, outbox.clone(), refreshing);
    let start = |service: &mut _, purpose: &str, accepted: &[String]| {
        outbox.negotiated(accepted);
        Service::start(service, purpose, accepted, notifier);
    };
    let mut settings = handshake(&mut inbox, &mut output, supported, &mut service, start)?;
    while let Some(step) = inbox.next() {
        let message = match step {
            Step::Refresh(view) => {
                write(&mut output, &ExtensionMessage::Refresh { view })?;
                continue;
            }
            Step::Dialog(dialog) => {
                let dialog = *dialog;
                write(
                    &mut output,
                    &ExtensionMessage::Dialog {
                        dialog,
                        handle: None,
                    },
                )?;
                continue;
            }
            Step::Answer(id, reply) => {
                answer(&mut output, id, reply)?;
                continue;
            }
            Step::Line(line) => {
                output.write_all(&line)?;
                output.flush()?;
                continue;
            }
            Step::Host(message) => message,
        };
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
                    let mut context = Context {
                        current: id,
                        inbox: &mut inbox,
                        settings: &settings,
                        output: &mut output,
                        last_progress: None,
                    };
                    let reply = dispatch(&mut service, &mut context, request);
                    inbox.current = None;
                    // Cancelled after it was deferred: nobody waits for the responder.
                    if inbox.cancelled.remove(&id) && matches!(reply, Reply::Deferred) {
                        Reply::Cancelled
                    } else {
                        reply
                    }
                };
                if !matches!(reply, Reply::Deferred) {
                    inbox.undefer(id);
                } else if inbox.is_deferred(id) {
                    continue;
                }
                answer(&mut output, id, reply)?;
            }
            HostMessage::Release { handle } => service.release(handle),
            HostMessage::Answer { answer } => service.answer(answer),
            HostMessage::SettingsChanged { settings: changed } => {
                settings = changed;
                service.settings_changed(&settings);
            }
            HostMessage::Hello { .. } => return Err(invalid("unexpected second hello")),
            // `accept` consumes these before they reach the queue.
            HostMessage::Cancel { .. } | HostMessage::Shutdown => {}
        }
    }
    inbox.error.map_or(Ok(()), Err)
}

/// Passes the host's messages on until the input ends, fails or nobody reads them any more.
fn read_host(input: impl Read, sender: &mpsc::SyncSender<Input>) {
    let mut reader = BufReader::new(input);
    loop {
        let input = match read_message(&mut reader) {
            Ok(Some(message)) => Input::Host(Ok(message)),
            // An explicit end, because live notifiers keep the channel open.
            Ok(None) => Input::End,
            Err(error) => Input::Host(Err(error)),
        };
        let stop = !matches!(input, Input::Host(Ok(_)));
        if sender.send(input).is_err() || stop {
            break;
        }
    }
}

/// Hands events to [`Service::event`] and everything else to [`Service::call`].
fn dispatch(service: &mut impl Service, context: &mut Context<'_>, request: Incoming) -> Reply {
    if request.method != EVENT_CAPABILITY {
        return service.call(context, request);
    }
    match serde_json::from_value(request.params) {
        Ok(event) => service.event(context, event),
        Err(error) => Reply::Error(format!("The extension does not know this event: {error}")),
    }
}

/// Answers the host's hello, starts the service and returns the initial setting values.
fn handshake<S: Service>(
    inbox: &mut Inbox,
    output: &mut impl Write,
    supported: &[&str],
    service: &mut S,
    start: impl FnOnce(&mut S, &str, &[String]),
) -> io::Result<Settings> {
    let Some(HostMessage::Hello {
        api_version,
        purpose,
        capabilities,
        settings,
    }) = inbox.next_host()
    else {
        return Err(inbox
            .error
            .take()
            .unwrap_or_else(|| invalid("expected hello")));
    };
    // A newer host keeps an adapter for this version and switches to it after `ready`. The
    // shape of `hello` and `ready` never changes.
    let compatible = api_version >= VERSION;
    let accepted = if compatible && valid_name(&purpose) {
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
    if !compatible {
        return Err(invalid("incompatible host session API"));
    }
    start(service, &purpose, &accepted);
    Ok(settings)
}

/// Writes the answer to request `id`. One that is too large for a line becomes an error
/// instead of breaking the session.
fn answer(output: &mut impl Write, id: u64, reply: Reply) -> io::Result<()> {
    match write_answer(output, id, reply) {
        Err(error) if error.kind() == io::ErrorKind::InvalidData => {
            let message = "The result is larger than the session limit".to_owned();
            write(output, &ExtensionMessage::Error { id, message })
        }
        result => result,
    }
}

fn write_answer(output: &mut impl Write, id: u64, reply: Reply) -> io::Result<()> {
    let message = match reply {
        Reply::Encoded(value) => {
            let value = value.raw();
            return write(output, &EncodedResult { id, value });
        }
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
        Reply::Deferred => ExtensionMessage::Error {
            id,
            message: "The extension did not answer".into(),
        },
    };
    write(output, &message)
}

/// The next message, skipping kinds a newer host added after this SDK was built.
fn read_message(reader: &mut impl BufRead) -> io::Result<Option<HostMessage>> {
    let limit = u64::try_from(MAX_LINE)
        .unwrap_or(u64::MAX)
        .saturating_add(1);
    loop {
        let mut line = Vec::new();
        reader.take(limit).read_until(b'\n', &mut line)?;
        if line.is_empty() {
            return Ok(None);
        }
        if line.last() == Some(&b'\n') {
            line.pop();
        } else if line.len() > MAX_LINE {
            return Err(invalid("host message too large"));
        }
        match serde_json::from_slice(&line) {
            Ok(message) => return Ok(Some(message)),
            Err(_) if is_unknown_kind(&line) => {}
            Err(error) => return Err(error.into()),
        }
    }
}

/// Message kinds of [`HostMessage`].
pub(super) const HOST_MESSAGES: [&str; 7] = [
    "hello",
    "request",
    "cancel",
    "settings_changed",
    "answer",
    "release",
    "shutdown",
];

/// Whether `line` is a message of a kind this SDK does not know.
fn is_unknown_kind(line: &[u8]) -> bool {
    #[derive(serde::Deserialize)]
    struct Probe {
        r#type: String,
    }
    serde_json::from_slice::<Probe>(line)
        .is_ok_and(|probe| !HOST_MESSAGES.contains(&probe.r#type.as_str()))
}

fn write(output: &mut (impl Write + ?Sized), message: &impl Serialize) -> io::Result<()> {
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
