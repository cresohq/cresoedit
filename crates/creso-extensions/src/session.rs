//! Long-lived extension processes that answer many requests (session protocol v1).
//!
//! A [`Session`] runs one extension executable for one purpose. It negotiates the
//! protocol version and capabilities at start, numbers every request, enforces deadlines,
//! forwards cancellations and bounds what waits in either direction. It never restarts a process
//! and never repeats a request: after a crash or a protocol violation every waiting request
//! fails and the session stays stopped. [`SessionRegistry`] shares one session per window,
//! extension and purpose until its last owner lets go. A package has one session per window
//! ([`SessionKey::package`]); agent targets run in processes of their own.
//!
//! Every method that waits blocks the calling thread; call them from a background executor.

mod call;
mod launch;
mod limits;
mod linger;
pub(crate) mod package;
mod pending;
mod prompts;
mod registry;
mod result_line;
mod sinks;

use std::collections::HashSet;
use std::process::{Child, ExitStatus};
use std::sync::mpsc::{SyncSender, TrySendError};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::{Duration, Instant};

pub use creso_extension_api::session::Handle;
use creso_extension_api::session::{HostMessage, MAX_LINE};
use serde_json::Value;

pub use self::call::{POLL_INTERVAL, PendingCall};
pub use self::limits::{
    FLOOD_LIMIT, LOG_INTERVAL, MAX_EFFECTS_PER_SECOND, MAX_REFRESHES_PER_SECOND, MAX_REPLY,
};
use self::pending::Pending;
pub use self::prompts::{PROGRESS_INTERVAL, Progress, Prompt, PromptSink};
pub use self::registry::{SessionKey, SessionRegistry};
pub use self::sinks::{Notification, NotifySink, RefreshSink};
use crate::ExtensionError;
use crate::addons::extension::compat::session::SessionProtocol;
use crate::native_binary::{NativeBinary, Source};

/// Longest deadline a request may ask for.
pub const MAX_DEADLINE: Duration = Duration::from_secs(600);

/// The executable a session runs. Extracted on first start.
#[derive(Debug, Clone)]
pub struct SessionProgram {
    binary: Arc<NativeBinary>,
    environment: crate::environment::Environment,
    settings: Option<crate::addons::settings::LiveSettings>,
    /// Capabilities a package session cannot start without.
    required: Vec<String>,
}

impl SessionProgram {
    /// A program from executable bytes, for tests and development builds.
    pub fn from_binary(bytes: impl Into<Arc<[u8]>>) -> Self {
        Self::new(Arc::new(NativeBinary::new(Source::Bytes(bytes.into()))))
    }

    pub(crate) fn new(binary: Arc<NativeBinary>) -> Self {
        Self {
            binary,
            environment: crate::environment::Environment::default(),
            settings: None,
            required: Vec::new(),
        }
    }

    /// Refuses to start a package session with an executable that lacks one of `capabilities`.
    #[must_use]
    pub fn requiring(mut self, capabilities: Vec<String>) -> Self {
        self.required = capabilities;
        self
    }

    /// Sends the current values of `settings` in the handshake of every session it starts.
    #[must_use]
    pub fn with_settings(
        mut self,
        settings: Option<crate::addons::settings::LiveSettings>,
    ) -> Self {
        self.settings = settings;
        self
    }

    /// Passes `environment` to the process instead of an empty environment.
    #[must_use]
    pub fn with_environment(mut self, environment: crate::environment::Environment) -> Self {
        self.environment = environment;
        self
    }
}

/// What the host asks for when a session starts, and its limits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionConfig {
    /// Why the session exists, for example `documents`. Sent to the extension.
    pub purpose: String,
    /// Capabilities the extension must support; the session fails to start otherwise.
    pub required: Vec<String>,
    /// Capabilities the host can use when present.
    pub optional: Vec<String>,
    /// Session protocol version the host speaks in `hello`, at most the current one. Choose
    /// the newest version the extension was built for. The extension answers with that version
    /// or an older supported one.
    pub api_version: u32,
    /// Time allowed for the start and handshake.
    pub handshake_timeout: Duration,
    /// Time between the shutdown request and killing the process.
    pub close_grace: Duration,
    /// Most requests waiting for an answer at once.
    pub max_pending: usize,
    /// Most encoded messages waiting to be written to the process. Keep it above
    /// `max_pending`, so a full queue means that the process stopped reading.
    pub queue: usize,
}

impl SessionConfig {
    /// Defaults for `purpose` with no capabilities.
    pub fn new(purpose: impl Into<String>) -> Self {
        Self {
            purpose: purpose.into(),
            required: Vec::new(),
            optional: Vec::new(),
            api_version: creso_extension_api::session::VERSION,
            handshake_timeout: Duration::from_secs(10),
            close_grace: Duration::from_secs(1),
            max_pending: 64,
            queue: 128,
        }
    }
}

/// Per-request options.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CallOptions {
    /// Time until the request is cancelled. At most [`MAX_DEADLINE`].
    pub deadline: Duration,
    /// Resource the request refers to; must be open in the same session.
    pub handle: Option<Handle>,
    /// Version of that resource the request was built from, echoed in [`PendingCall`].
    pub revision: Option<u64>,
}

impl CallOptions {
    /// A request without a resource that must finish within `deadline`.
    pub const fn within(deadline: Duration) -> Self {
        Self {
            deadline,
            handle: None,
            revision: None,
        }
    }
}

/// Why a session stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionEnd {
    /// The host closed it because its last owner left.
    Shutdown,
    /// The extension was disabled, updated or removed.
    Disabled,
    /// The process exited on its own, with its status when known.
    Exited(Option<ExitStatus>),
    /// The process broke the protocol and was killed.
    Violation(&'static str),
}

impl SessionEnd {
    /// Whether the session failed, as opposed to being closed by the host.
    pub const fn is_failure(self) -> bool {
        matches!(self, Self::Exited(_) | Self::Violation(_))
    }

    /// What the user reads when a limit stopped the session, or `None` for other endings.
    pub fn notice(self) -> Option<&'static str> {
        let Self::Violation(reason) = self else {
            return None;
        };
        limits::notice(reason)
    }

    const fn error(self) -> ExtensionError {
        match self {
            Self::Exited(Some(status)) => ExtensionError::Exit(status),
            Self::Violation(_) => ExtensionError::InvalidResponse,
            Self::Shutdown | Self::Disabled | Self::Exited(None) => ExtensionError::Stopped,
        }
    }
}

/// A running extension process. Dropping it asks the process to exit and reaps it.
#[derive(Debug)]
pub struct Session {
    shared: Arc<Shared>,
    capabilities: Vec<String>,
    process_id: u32,
}

#[derive(Debug)]
struct Shared {
    serial: u64,
    state: Mutex<State>,
    child: Mutex<Option<Child>>,
    grace: Duration,
    /// End reason that outlives the session, so the registry still sees a crash after the last
    /// owner left.
    outcome: Arc<OnceLock<SessionEnd>>,
    /// Receive refresh requests and notifications from the extension.
    sinks: sinks::Sinks,
    /// Receives dialogs and progress from the extension.
    prompts: Mutex<prompts::Prompts>,
    /// Extension id whose log records crashes and timeouts.
    log: Option<Arc<str>>,
}

#[derive(Debug)]
struct State {
    pending: Pending,
    outbox: Option<SyncSender<Vec<u8>>>,
    ended: Option<SessionEnd>,
    last_handle: u64,
    handles: HashSet<Handle>,
    /// Closing a sender wakes its tab without polling or keeping the session alive.
    watchers: std::collections::HashMap<Handle, async_channel::Sender<()>>,
    /// Releases that did not fit into the outbox; sent before the next request.
    unsent: Vec<Handle>,
    /// Wire shape negotiated in the handshake.
    protocol: SessionProtocol,
    /// A message did not fit into the outbox: the process stopped reading.
    overflowed: bool,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn child(&self) -> MutexGuard<'_, Option<Child>> {
        self.child.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Marks the session as ended and fails waiting requests. Returns the process to reap when
    /// this call ended the session.
    fn end(&self, reason: SessionEnd, graceful: bool) -> Option<Child> {
        {
            let mut state = self.state();
            if state.ended.is_some() {
                return None;
            }
            state.ended = Some(reason);
            let _ = self.outcome.set(reason);
            self.record_end(reason);
            if graceful {
                let _ = state.send(&HostMessage::Shutdown);
            }
            // Dropping the sender lets the writer finish the queue and close stdin.
            state.outbox = None;
            state.pending.fail_all(|| reason.error());
            state.handles.clear();
            state.watchers.clear();
            state.unsent.clear();
        }
        // The guard lives until the end of the statement, so the sink runs under the lock.
        prompts::show(
            self.prompts()
                .accept(Prompt::Ended, |_| false, Instant::now()),
        );
        self.child().take()
    }

    /// Records a crash or protocol violation in the extension's log. A failed start is
    /// recorded by [`Session::start`] with its cause.
    fn record_end(&self, reason: SessionEnd) {
        let Some(id) = self.log.as_deref() else {
            return;
        };
        let text = match reason {
            SessionEnd::Exited(Some(status)) => format!("The session exited with {status}"),
            SessionEnd::Exited(None) => "The session stopped".to_owned(),
            SessionEnd::Violation("start failed") | SessionEnd::Shutdown | SessionEnd::Disabled => {
                return;
            }
            SessionEnd::Violation(reason) => limits::notice(reason).map_or_else(
                || format!("The session broke the protocol: {reason}"),
                |notice| format!("The session was stopped: {notice}"),
            ),
        };
        crate::logs::record(id, crate::logs::LogKind::Crash, &text);
    }

    /// Stops the session when a message did not fit into the outgoing queue: the process stopped
    /// reading, so it is hung or flooding. Does not wait for the process.
    fn enforce_queue(&self) {
        if !self.state().overflowed {
            return;
        }
        if let Some(child) = self.end(SessionEnd::Violation(limits::QUEUE_OVERFLOW), false) {
            reap_in_background(child, self.grace);
        }
    }

    /// Writes a soft limit violation to the extension's log.
    fn record(&self, text: &str) {
        if let Some(id) = self.log.as_deref() {
            tracing::warn!(target: "creso_extensions::session", extension = %id, "{text}");
            crate::logs::record(id, crate::logs::LogKind::Error, text);
        }
    }

    fn prompts(&self) -> MutexGuard<'_, prompts::Prompts> {
        self.prompts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Exit status after the process closed stdout, waiting briefly for it to exit.
    fn exit_status(&self) -> Option<ExitStatus> {
        self.child().as_mut().and_then(|child| {
            crate::spawn::wait_exit(child, Duration::from_millis(200))
                .ok()
                .flatten()
        })
    }
}

impl State {
    fn send(&mut self, message: &HostMessage) -> Result<(), ExtensionError> {
        let mut line =
            serde_json::to_vec(&self.protocol.host(message)).map_err(ExtensionError::Request)?;
        if line.len() > MAX_LINE {
            return Err(ExtensionError::Provider(
                "The request is larger than the extension session limit".into(),
            ));
        }
        line.push(b'\n');
        let outbox = self.outbox.as_ref().ok_or(ExtensionError::Stopped)?;
        let sent = outbox.try_send(line);
        match sent {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => {
                self.overflowed = true;
                Err(ExtensionError::Busy)
            }
            Err(TrySendError::Disconnected(_)) => Err(ExtensionError::Stopped),
        }
    }

    fn flush_releases(&mut self) {
        while let Some(&handle) = self.unsent.last() {
            if self.send(&HostMessage::Release { handle }).is_err() {
                return;
            }
            self.unsent.pop();
        }
    }
}

/// Asks the process to exit within `grace` (when `graceful`), then kills and reaps it with the
/// helpers it started.
fn reap(child: Child, grace: Duration, graceful: bool) {
    crate::spawn::end(child, grace, graceful);
}

fn reap_in_background(child: Child, grace: Duration) {
    let slot = Arc::new(Mutex::new(Some(child)));
    let background = Arc::clone(&slot);
    let spawned = std::thread::Builder::new()
        .name("creso-session-reaper".into())
        .spawn(move || {
            let child = background
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            if let Some(child) = child {
                reap(child, grace, true);
            }
        });
    if spawned.is_err() {
        let child = slot.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(child) = child {
            reap(child, Duration::ZERO, false);
        }
    }
}

impl Session {
    /// Starts `program`, negotiates `config` and returns the running session.
    ///
    /// # Errors
    /// Fails when the process cannot start, times out, answers with another protocol version,
    /// lacks a required capability or breaks the protocol. The process is reaped in every case.
    pub fn start(program: &SessionProgram, config: &SessionConfig) -> Result<Self, ExtensionError> {
        let settings = program.settings.as_ref().map_or_else(
            Default::default,
            crate::addons::settings::LiveSettings::resolve,
        );
        launch::launch(&program.binary, &program.environment, config, settings)
            .inspect_err(|error| program.binary.record_error(error))
    }

    /// Sends new setting values to the process (`settings_changed`), in order with requests.
    ///
    /// # Errors
    /// Fails when the session stopped or its outgoing queue is full.
    pub fn send_settings(
        &self,
        settings: creso_extension_api::settings::Settings,
    ) -> Result<(), ExtensionError> {
        let sent = {
            let mut state = self.shared.state();
            if let Some(reason) = state.ended {
                return Err(reason.error());
            }
            state.send(&HostMessage::SettingsChanged { settings })
        };
        self.after_send(sent)
    }

    /// Ends the session when `sent` failed because its queue is full.
    fn after_send<T>(&self, sent: Result<T, ExtensionError>) -> Result<T, ExtensionError> {
        if matches!(sent, Err(ExtensionError::Busy)) {
            self.shared.enforce_queue();
        }
        sent
    }

    /// Capabilities both sides agreed on.
    pub fn capabilities(&self) -> &[String] {
        &self.capabilities
    }

    /// Whether `capability` was negotiated.
    pub fn supports(&self, capability: &str) -> bool {
        self.capabilities.iter().any(|name| name == capability)
    }

    /// Number of this session, unique in the process of the host.
    pub fn serial(&self) -> u64 {
        self.shared.serial
    }

    /// Operating system id of the process, for diagnostics.
    pub const fn process_id(&self) -> u32 {
        self.process_id
    }

    /// Why the session stopped, or `None` while it runs.
    pub fn end_reason(&self) -> Option<SessionEnd> {
        self.shared.state().ended
    }

    /// Routes the extension's refresh requests to `sink`, replacing an earlier one.
    pub fn on_refresh(&self, sink: RefreshSink) {
        self.shared.sinks.set_refresh(sink);
    }

    /// Routes the extension's notifications to `sink`, replacing an earlier one.
    pub fn on_notify(&self, sink: NotifySink) {
        self.shared.sinks.set_notify(sink);
    }

    /// Routes the extension's dialogs and progress to `sink`, tagged with `key`.
    pub(super) fn on_prompt(&self, key: SessionKey, sink: PromptSink) {
        self.shared.prompts().connect(key, sink);
    }

    /// Sends the user's answer to a dialog the extension showed.
    ///
    /// # Errors
    /// Fails when the session stopped or its outgoing queue is full.
    pub fn answer(
        &self,
        answer: creso_extension_api::dialog::Answer,
    ) -> Result<(), ExtensionError> {
        let sent = {
            let mut state = self.shared.state();
            if let Some(reason) = state.ended {
                return Err(reason.error());
            }
            state.send(&HostMessage::Answer { answer })
        };
        self.after_send(sent)
    }

    /// Asks the extension to cancel request `id`, for example from a progress cancel button. The
    /// caller waiting for it receives [`ExtensionError::Cancelled`] once the extension stops.
    pub fn cancel_request(&self, id: u64) {
        let sent = {
            let mut state = self.shared.state();
            if state.pending.is_waiting(id) {
                state.send(&HostMessage::Cancel { id })
            } else {
                Ok(())
            }
        };
        let _ = self.after_send(sent);
    }

    pub(super) fn outcome(&self) -> Arc<OnceLock<SessionEnd>> {
        Arc::clone(&self.shared.outcome)
    }

    /// Whether the process still serves requests.
    pub fn is_running(&self) -> bool {
        self.end_reason().is_none()
    }

    /// Requests waiting for an answer.
    pub fn waiting(&self) -> usize {
        self.shared.state().pending.waiting()
    }

    /// Sends a request without waiting for the answer.
    ///
    /// # Errors
    /// Fails for invalid methods or deadlines, unknown handles, too many waiting requests or a
    /// full outgoing queue ([`ExtensionError::Busy`]) and a stopped session.
    pub fn call(
        &self,
        method: &str,
        params: Value,
        options: CallOptions,
    ) -> Result<PendingCall, ExtensionError> {
        let call = self.call_unchecked(method, params, options);
        self.after_send(call)
    }

    fn call_unchecked(
        &self,
        method: &str,
        params: Value,
        options: CallOptions,
    ) -> Result<PendingCall, ExtensionError> {
        if !creso_extension_api::session::valid_name(method)
            || options.deadline.is_zero()
            || options.deadline > MAX_DEADLINE
        {
            return Err(ExtensionError::Provider("Invalid extension request".into()));
        }
        let mut state = self.shared.state();
        if let Some(reason) = state.ended {
            return Err(reason.error());
        }
        if options
            .handle
            .is_some_and(|handle| !state.handles.contains(&handle))
        {
            return Err(ExtensionError::Provider(
                "The resource is no longer open".into(),
            ));
        }
        state.flush_releases();
        let (id, answer) = state.pending.begin(limits::reply_limit(method))?;
        let message = HostMessage::Request {
            id,
            method: method.to_owned(),
            deadline_ms: u64::try_from(options.deadline.as_millis()).unwrap_or(u64::MAX),
            handle: options.handle,
            revision: options.revision,
            params,
        };
        if let Err(error) = state.send(&message) {
            state.pending.unsend(id);
            return Err(error);
        }
        Ok(PendingCall {
            id,
            revision: options.revision,
            deadline: Instant::now() + options.deadline,
            answer,
            shared: Arc::downgrade(&self.shared),
            finished: false,
        })
    }

    /// Sends a request and waits for its answer.
    ///
    /// # Errors
    /// See [`Self::call`] and [`PendingCall::wait`].
    pub fn request(
        &self,
        method: &str,
        params: Value,
        options: CallOptions,
    ) -> Result<Value, ExtensionError> {
        self.call(method, params, options)?.wait()
    }

    /// Issues a new opaque handle for a host resource. Dropping it tells the extension.
    ///
    /// # Errors
    /// Fails when the session stopped.
    pub fn open_handle(&self) -> Result<ResourceHandle, ExtensionError> {
        let mut state = self.shared.state();
        if let Some(reason) = state.ended {
            return Err(reason.error());
        }
        state.last_handle += 1;
        let handle = Handle(state.last_handle);
        state.handles.insert(handle);
        Ok(ResourceHandle {
            handle,
            shared: Arc::downgrade(&self.shared),
        })
    }

    /// Asks the process to exit, waits up to the grace period, then kills and reaps it.
    /// Waiting requests fail with [`ExtensionError::Stopped`].
    pub fn shutdown(&self) {
        if let Some(child) = self.shared.end(SessionEnd::Shutdown, true) {
            reap(child, self.shared.grace, true);
        }
    }

    /// Like [`Self::shutdown`], but reaps the process on a background thread.
    pub fn close(&self) {
        self.end_in_background(SessionEnd::Shutdown);
    }

    /// Stops the session because the extension was disabled, updated or removed. Does not wait.
    pub fn disable(&self) {
        self.end_in_background(SessionEnd::Disabled);
    }

    fn end_in_background(&self, reason: SessionEnd) {
        if let Some(child) = self.shared.end(reason, true) {
            reap_in_background(child, self.shared.grace);
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.end_in_background(SessionEnd::Shutdown);
    }
}

/// A host resource known to the extension by an opaque [`Handle`].
#[derive(Debug)]
pub struct ResourceHandle {
    handle: Handle,
    shared: Weak<Shared>,
}

impl ResourceHandle {
    /// Closes when this session exits or the handle is released.
    pub fn watch_end(&self) -> async_channel::Receiver<()> {
        let (sender, receiver) = async_channel::bounded(1);
        if let Some(shared) = self.shared.upgrade() {
            let mut state = shared.state();
            if state.ended.is_none() {
                state.watchers.insert(self.handle, sender);
            }
        }
        receiver
    }

    /// The handle to put into [`CallOptions::handle`].
    pub const fn handle(&self) -> Handle {
        self.handle
    }
}

impl Drop for ResourceHandle {
    fn drop(&mut self) {
        let Some(shared) = self.shared.upgrade() else {
            return;
        };
        let mut state = shared.state();
        state.watchers.remove(&self.handle);
        if state.handles.remove(&self.handle)
            && state
                .send(&HostMessage::Release {
                    handle: self.handle,
                })
                .is_err()
            && state.ended.is_none()
        {
            state.unsent.push(self.handle);
        }
        drop(state);
        shared.enforce_queue();
    }
}
