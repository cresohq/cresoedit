//! Messages that other threads send to the host: answers to deferred requests, their progress
//! and notifications.

use std::collections::{HashSet, VecDeque};
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use serde::Serialize;

use super::super::{ExtensionMessage, Handle, MAX_LINE, valid_name, valid_progress};
use super::inbox::Input;
use super::{PROGRESS_INTERVAL, Reply};

/// Notifications and progress updates waiting to be written.
const MAX_LINES: usize = 256;

/// Something another thread wants written.
#[derive(Debug)]
pub(super) enum Outgoing {
    /// The answer to a deferred request.
    Answer { id: u64, reply: Reply },
    /// Progress of a deferred request, encoded.
    Progress { id: u64, line: Vec<u8> },
    /// Any other message, encoded.
    Line(Vec<u8>),
}

#[derive(Debug, Default)]
struct Shared {
    queue: Mutex<Queue>,
    capabilities: Mutex<HashSet<String>>,
}

#[derive(Debug, Default)]
struct Queue {
    items: VecDeque<Outgoing>,
    /// Items other than answers. Answers are bounded by the requests the host allows.
    lines: usize,
}

/// Queue of [`Outgoing`] messages. Cheap to clone.
///
/// Sending never blocks, so a service may also answer from the thread that serves requests.
#[derive(Debug, Clone)]
pub(super) struct Outbox {
    shared: Arc<Shared>,
    wake: SyncSender<Input>,
}

impl Outbox {
    pub(super) fn new(wake: SyncSender<Input>) -> Self {
        Self {
            shared: Arc::default(),
            wake,
        }
    }

    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.shared
            .queue
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Remembers what the handshake agreed on.
    pub(super) fn negotiated(&self, capabilities: &[String]) {
        self.shared
            .capabilities
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend(capabilities.iter().cloned());
    }

    pub(super) fn supports(&self, capability: &str) -> bool {
        self.shared
            .capabilities
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(capability)
    }

    /// Queues `item`. Returns `false` when too many lines wait or the session ended.
    pub(super) fn send(&self, item: Outgoing) -> bool {
        {
            let mut queue = self.queue();
            if !matches!(item, Outgoing::Answer { .. }) {
                if queue.lines >= MAX_LINES {
                    return false;
                }
                queue.lines += 1;
            }
            queue.items.push_back(item);
        }
        // With a full channel the serve loop has other work and looks here before it waits.
        !matches!(
            self.wake.try_send(Input::Wake),
            Err(TrySendError::Disconnected(_))
        )
    }

    pub(super) fn next(&self) -> Option<Outgoing> {
        let mut queue = self.queue();
        let item = queue.items.pop_front()?;
        if !matches!(item, Outgoing::Answer { .. }) {
            queue.lines = queue.lines.saturating_sub(1);
        }
        Some(item)
    }
}

/// `message` as one line. `None` when it does not fit into `limit` bytes.
fn encode(message: &impl Serialize, limit: usize) -> Option<Vec<u8>> {
    let mut line = serde_json::to_vec(message).ok()?;
    if line.len() > limit {
        return None;
    }
    line.push(b'\n');
    Some(line)
}

/// The wire shape of [`ExtensionMessage::Notify`], written without a JSON tree.
#[derive(Serialize)]
#[serde(tag = "type", rename = "notify")]
struct NotifyLine<'a, T: ?Sized> {
    method: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    handle: Option<Handle>,
    #[serde(skip_serializing_if = "Option::is_none")]
    revision: Option<u64>,
    params: &'a T,
}

/// Queues a notification; see [`super::Notifier::notify`].
pub(super) fn notify(
    outbox: &Outbox,
    method: &str,
    handle: Option<Handle>,
    revision: Option<u64>,
    params: &(impl Serialize + ?Sized),
) -> bool {
    if !valid_name(method) || !outbox.supports(method) {
        return false;
    }
    let message = NotifyLine {
        method,
        handle,
        revision,
        params,
    };
    encode(&message, super::super::MAX_NOTIFY).is_some_and(|line| outbox.send(Outgoing::Line(line)))
}

/// Answers one request later, from any thread. Made by [`super::Context::defer`].
///
/// While the answer is outstanding, the session serves other requests, for example a hover
/// during a long search. Every deferred request needs an answer: dropping the responder
/// answers with an error.
#[derive(Debug)]
pub struct Responder {
    id: u64,
    outbox: Outbox,
    cancelled: Arc<AtomicBool>,
    last_progress: Option<Instant>,
    answered: bool,
}

impl Responder {
    pub(super) const fn new(id: u64, outbox: Outbox, cancelled: Arc<AtomicBool>) -> Self {
        Self {
            id,
            outbox,
            cancelled,
            last_progress: None,
            answered: false,
        }
    }

    /// Request id.
    pub const fn id(&self) -> u64 {
        self.id
    }

    /// Whether the answer is no longer needed: the host cancelled the request or the session
    /// ends. The host already has its answer then, so the work can stop.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    /// Answers the request. Ignored after a cancellation.
    pub fn reply(mut self, reply: Reply) {
        self.answered = true;
        self.outbox.send(Outgoing::Answer { id: self.id, reply });
    }

    /// Reports progress of the request, like [`super::Context::progress`].
    ///
    /// # Errors
    /// Fails for an empty or overlong title or a percentage above 100
    /// ([`io::ErrorKind::InvalidInput`]).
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
        if self.is_cancelled()
            || self
                .last_progress
                .is_some_and(|last| now.duration_since(last) < PROGRESS_INTERVAL)
        {
            return Ok(false);
        }
        self.last_progress = Some(now);
        let message = ExtensionMessage::Progress {
            id: self.id,
            title: title.to_owned(),
            percent,
            cancellable,
        };
        Ok(encode(&message, MAX_LINE)
            .is_some_and(|line| self.outbox.send(Outgoing::Progress { id: self.id, line })))
    }
}

impl Drop for Responder {
    fn drop(&mut self) {
        if !self.answered {
            let reply = Reply::Error("The extension did not answer".into());
            self.outbox.send(Outgoing::Answer { id: self.id, reply });
        }
    }
}
