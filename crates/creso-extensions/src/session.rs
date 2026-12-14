//! Long-lived extension processes that answer many requests (session protocol v1).
//!
//! A [`Session`] runs one extension executable for one owner and purpose. It negotiates the
//! protocol version and capabilities at start, numbers every request, enforces deadlines,
//! forwards cancellations and bounds what waits in either direction. It never restarts a process
//! and never repeats a request: after a crash or a protocol violation every waiting request
//! fails and the session stays stopped. [`SessionRegistry`] shares one session per window,
//! extension and purpose until its last owner lets go.
//!
//! Every method that waits blocks the calling thread; call them from a background executor.

mod launch;
mod pending;
mod prompts;
mod registry;

use std::collections::HashSet;
use std::process::{Child, ExitStatus};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::{Duration, Instant};

pub use creso_extension_api::session::Handle;
use creso_extension_api::session::{HostMessage, MAX_LINE};
use serde_json::Value;

use self::pending::{Outcome, Pending};
pub use self::prompts::{PROGRESS_INTERVAL, Progress, Prompt, PromptSink};
pub use self::registry::{SessionKey, SessionRegistry};
use crate::ExtensionError;
use crate::native_binary::{NativeBinary, Source};

/// Longest deadline a request may ask for.
pub const MAX_DEADLINE: Duration = Duration::from_secs(600);

/// The executable a session runs. Extracted on first start.
#[derive(Debug, Clone)]
pub struct SessionProgram {
    binary: Arc<NativeBinary>,
    environment: crate::environment::Environment,
    settings: Option<crate::addons::settings::LiveSettings>,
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
        }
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
    state: Mutex<State>,
    child: Mutex<Option<Child>>,
    grace: Duration,
    /// End reason that outlives the session, so the registry still sees a crash after the last
    /// owner left.
    outcome: Arc<OnceLock<SessionEnd>>,
    /// Receives refresh requests from the extension.
    refresh: Mutex<Option<RefreshSink>>,
    /// Receives dialogs and progress from the extension.
    prompts: Mutex<prompts::Prompts>,
    /// Extension id whose log records crashes and timeouts.
    log: Option<Arc<str>>,
}

/// Callback for [`creso_extension_api::session::ExtensionMessage::Refresh`]. Runs on the
/// session's reader thread, so it must return quickly.
#[derive(Clone)]
pub struct RefreshSink(Arc<dyn Fn(&str) + Send + Sync>);

impl RefreshSink {
    /// Wraps `notify`, which receives the view id.
    pub fn new(notify: impl Fn(&str) + Send + Sync + 'static) -> Self {
        Self(Arc::new(notify))
    }

    pub(crate) fn notify(&self, view: &str) {
        (self.0)(view);
    }
}

impl std::fmt::Debug for RefreshSink {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("RefreshSink")
    }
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
            SessionEnd::Violation(reason) => format!("The session broke the protocol: {reason}"),
        };
        crate::logs::record(id, crate::logs::LogKind::Crash, &text);
    }

    fn prompts(&self) -> MutexGuard<'_, prompts::Prompts> {
        self.prompts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn refresh_sink(&self) -> Option<RefreshSink> {
        self.refresh
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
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
    fn send(&self, message: &HostMessage) -> Result<(), ExtensionError> {
        let mut line = serde_json::to_vec(message).map_err(ExtensionError::Request)?;
        if line.len() > MAX_LINE {
            return Err(ExtensionError::Provider(
                "The request is larger than the extension session limit".into(),
            ));
        }
        line.push(b'\n');
        let outbox = self.outbox.as_ref().ok_or(ExtensionError::Stopped)?;
        outbox.try_send(line).map_err(|error| match error {
            TrySendError::Full(_) => ExtensionError::Busy,
            TrySendError::Disconnected(_) => ExtensionError::Stopped,
        })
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
        let state = self.shared.state();
        if let Some(reason) = state.ended {
            return Err(reason.error());
        }
        state.send(&HostMessage::SettingsChanged { settings })
    }

    /// Capabilities both sides agreed on.
    pub fn capabilities(&self) -> &[String] {
        &self.capabilities
    }

    /// Whether `capability` was negotiated.
    pub fn supports(&self, capability: &str) -> bool {
        self.capabilities.iter().any(|name| name == capability)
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
        *self
            .shared
            .refresh
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(sink);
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
        let state = self.shared.state();
        if let Some(reason) = state.ended {
            return Err(reason.error());
        }
        state.send(&HostMessage::Answer { answer })
    }

    /// Asks the extension to cancel request `id`, for example from a progress cancel button. The
    /// caller waiting for it receives [`ExtensionError::Cancelled`] once the extension stops.
    pub fn cancel_request(&self, id: u64) {
        let state = self.shared.state();
        if state.pending.is_waiting(id) {
            let _ = state.send(&HostMessage::Cancel { id });
        }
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
        let (id, answer) = state.pending.begin()?;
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

/// A request in flight. Dropping it before the answer cancels the request.
#[derive(Debug)]
pub struct PendingCall {
    id: u64,
    revision: Option<u64>,
    deadline: Instant,
    answer: Receiver<Outcome>,
    shared: Weak<Shared>,
    finished: bool,
}

impl PendingCall {
    /// Request id within the session.
    pub const fn id(&self) -> u64 {
        self.id
    }

    /// Resource version the request was built from, to recognize stale answers.
    pub const fn revision(&self) -> Option<u64> {
        self.revision
    }

    /// Waits until the answer arrives or the deadline passes.
    ///
    /// # Errors
    /// [`ExtensionError::Timeout`] after the deadline (the extension is told to cancel),
    /// [`ExtensionError::Provider`] for an error answer, [`ExtensionError::Cancelled`] when the
    /// extension cancelled, and the session's end reason when it stopped.
    pub fn wait(mut self) -> Result<Value, ExtensionError> {
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        match self.answer.recv_timeout(remaining) {
            Ok(outcome) => {
                self.finished = true;
                outcome
            }
            Err(RecvTimeoutError::Timeout) => {
                if let Some(id) = self.shared.upgrade().and_then(|shared| shared.log.clone()) {
                    crate::logs::record_error(&id, &ExtensionError::Timeout);
                }
                Err(ExtensionError::Timeout)
            }
            Err(RecvTimeoutError::Disconnected) => {
                self.finished = true;
                Err(ExtensionError::Stopped)
            }
        }
    }

    /// Stops waiting and tells the extension to cancel the request.
    pub fn cancel(self) {}
}

impl Drop for PendingCall {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        let Some(shared) = self.shared.upgrade() else {
            return;
        };
        let mut state = shared.state();
        if state.pending.abandon(self.id) {
            // A full queue means the extension is not reading; it will answer the request
            // eventually, and that late answer is ignored.
            let _ = state.send(&HostMessage::Cancel { id: self.id });
            // Its progress item goes now; a late answer no longer counts.
            let request = self.id;
            prompts::show(shared.prompts().accept(
                Prompt::Done { request },
                |_| false,
                Instant::now(),
            ));
        }
    }
}

/// A host resource known to the extension by an opaque [`Handle`].
#[derive(Debug)]
pub struct ResourceHandle {
    handle: Handle,
    shared: Weak<Shared>,
}

impl ResourceHandle {
    pub(crate) fn watch_end(&self) -> async_channel::Receiver<()> {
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
    }
}
