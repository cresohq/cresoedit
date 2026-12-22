//! Messages waiting for the serve loop: host messages, refresh notices, dialogs, answers to
//! deferred requests and cancellations.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::Serialize;

use super::super::{Handle, HostMessage, MAX_NAME, valid_name};
use super::Reply;
use super::outbox::{self, Outbox, Outgoing, Responder};
use crate::dialog::Dialog;

/// Host messages read ahead while a request runs. A full buffer stops reading stdin, so a busy
/// extension pushes back on the host instead of buffering without limit.
pub(super) const READ_AHEAD: usize = 64;
/// Distinct views with an unsent refresh request.
const MAX_REFRESHES: usize = 32;
/// Dialogs from other threads waiting to be written; the oldest is dropped beyond this.
const MAX_DIALOGS: usize = 8;

/// Everything that can wake the serve loop.
#[derive(Debug)]
pub(super) enum Input {
    Host(io::Result<HostMessage>),
    /// The host closed stdin.
    End,
    Refresh(String),
    Dialog(Box<Dialog>),
    /// Something waits in the [`Outbox`].
    Wake,
}

/// What the loop does next.
#[derive(Debug)]
pub(super) enum Step {
    Host(HostMessage),
    Refresh(String),
    Dialog(Box<Dialog>),
    /// The answer to a deferred request.
    Answer(u64, Reply),
    /// An encoded message.
    Line(Vec<u8>),
}

/// Views whose refresh request is queued and not written yet, shared by the notifiers and the
/// loop. Another request for such a view is already covered, whenever it arrives.
#[derive(Debug, Clone, Default)]
pub(super) struct Refreshing(Arc<Mutex<HashSet<String>>>);

impl Refreshing {
    fn views(&self) -> MutexGuard<'_, HashSet<String>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Tells the host something without a request: a view to render again, a dialog, or new
/// results. Cheap to clone and usable from any thread.
#[derive(Debug, Clone)]
pub struct Notifier {
    sender: SyncSender<Input>,
    outbox: Outbox,
    refreshing: Refreshing,
}

impl Notifier {
    pub(super) const fn new(
        sender: SyncSender<Input>,
        outbox: Outbox,
        refreshing: Refreshing,
    ) -> Self {
        Self {
            sender,
            outbox,
            refreshing,
        }
    }

    /// Whether the handshake agreed on `capability`.
    pub fn supports(&self, capability: &str) -> bool {
        self.outbox.supports(capability)
    }

    /// Sends a notification ([`super::super::ExtensionMessage::Notify`]). `method` is also the
    /// name of the capability that allows it. Returns `false` when the host does not support
    /// it, the message is larger than [`super::super::MAX_NOTIFY`] or could not be queued.
    ///
    /// Prefer the typed methods, such as [`Self::publish`] for language tools.
    pub fn notify(
        &self,
        method: &str,
        handle: Option<Handle>,
        revision: Option<u64>,
        params: &(impl Serialize + ?Sized),
    ) -> bool {
        outbox::notify(&self.outbox, method, handle, revision, params)
    }

    /// Requests a new render of `view` (its manifest id). The host renders only visible views
    /// and limits how often. A request that still waits to be sent covers later ones for the
    /// same view. Returns `false` when the request could not be queued.
    pub fn refresh(&self, view: &str) -> bool {
        if !valid_name(view) || view.len() > MAX_NAME {
            return false;
        }
        // Held while queueing, so the loop cannot take the view out in between.
        let mut views = self.refreshing.views();
        if views.contains(view) {
            return true;
        }
        let queued = self
            .sender
            .try_send(Input::Refresh(view.to_owned()))
            .is_ok();
        if queued {
            views.insert(view.to_owned());
        }
        queued
    }

    /// Asks the host to show `dialog` (see [`crate::dialog`]). Returns `false` when the dialog
    /// is invalid or could not be queued.
    pub fn show(&self, dialog: Dialog) -> bool {
        dialog.validate().is_ok()
            && self
                .sender
                .try_send(Input::Dialog(Box::new(dialog)))
                .is_ok()
    }
}

#[derive(Debug)]
pub(super) struct Inbox {
    pub(super) receiver: Receiver<Input>,
    queued: VecDeque<HostMessage>,
    /// Refreshes that arrived while a request ran; written after it.
    refreshes: Vec<String>,
    refreshing: Refreshing,
    /// Dialogs from other threads; written before the next host message.
    dialogs: VecDeque<Box<Dialog>>,
    /// Cancelled ids of the running request and of queued requests.
    pub(super) cancelled: HashSet<u64>,
    pub(super) current: Option<u64>,
    outbox: Outbox,
    /// Requests that are answered later, with the flag their [`Responder`] reads.
    deferred: HashMap<u64, Arc<AtomicBool>>,
    /// Deferred requests the host cancelled; answered before anything else.
    dropped: Vec<u64>,
    /// No more messages will arrive: shutdown, end of input or a read error.
    closed: bool,
    /// The host asked the process to exit; queued requests are dropped unanswered.
    pub(super) shutdown: bool,
    pub(super) error: Option<io::Error>,
}

impl Inbox {
    pub(super) fn new(receiver: Receiver<Input>, outbox: Outbox, refreshing: Refreshing) -> Self {
        Self {
            receiver,
            queued: VecDeque::new(),
            refreshes: Vec::new(),
            refreshing,
            dialogs: VecDeque::new(),
            cancelled: HashSet::new(),
            current: None,
            outbox,
            deferred: HashMap::new(),
            dropped: Vec::new(),
            closed: false,
            shutdown: false,
            error: None,
        }
    }

    /// Lets the current request be answered later. `None` between requests and when it was
    /// deferred already.
    pub(super) fn defer(&mut self) -> Option<Responder> {
        let id = self.current?;
        if self.deferred.contains_key(&id) {
            return None;
        }
        let flag = Arc::new(AtomicBool::new(self.cancelled.contains(&id)));
        self.deferred.insert(id, Arc::clone(&flag));
        Some(Responder::new(id, self.outbox.clone(), flag))
    }

    /// Whether `id` waits for its [`Responder`].
    pub(super) fn is_deferred(&self, id: u64) -> bool {
        self.deferred.contains_key(&id)
    }

    /// Stops waiting for the responder of `id`; its answer is ignored.
    pub(super) fn undefer(&mut self, id: u64) {
        if let Some(flag) = self.deferred.remove(&id) {
            flag.store(true, Ordering::Release);
        }
    }

    /// Tells every responder that nobody waits any longer.
    fn abandon_deferred(&mut self) {
        for (_, flag) in self.deferred.drain() {
            flag.store(true, Ordering::Release);
        }
        self.dropped.clear();
    }

    /// The next message from another thread. Skips what belongs to an answered request.
    fn next_outgoing(&mut self) -> Option<Step> {
        if let Some(id) = self.dropped.pop() {
            return Some(Step::Answer(id, Reply::Cancelled));
        }
        while let Some(item) = self.outbox.next() {
            match item {
                Outgoing::Answer { id, reply } => {
                    if self.deferred.remove(&id).is_some() {
                        return Some(Step::Answer(id, reply));
                    }
                }
                Outgoing::Progress { id, line } => {
                    if self.deferred.contains_key(&id) {
                        return Some(Step::Line(line));
                    }
                }
                Outgoing::Line(line) => return Some(Step::Line(line)),
            }
        }
        None
    }

    /// The next view to refresh. Requests from now on are queued again.
    fn next_refresh(&mut self) -> Option<String> {
        let view = self.refreshes.pop()?;
        self.refreshing.views().remove(&view);
        Some(view)
    }

    /// Moves everything that has arrived into the queue and records cancellations.
    pub(super) fn poll(&mut self) {
        // Stop draining when the queue is full, so the read-ahead limit keeps pushing back.
        while !self.closed && self.queued.len() < READ_AHEAD {
            match self.receiver.try_recv() {
                Ok(input) => self.accept(input),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => self.closed = true,
            }
        }
    }

    /// Waits for the next step.
    pub(super) fn next(&mut self) -> Option<Step> {
        loop {
            if !self.shutdown
                && let Some(step) = self.next_outgoing()
            {
                return Some(step);
            }
            if let Some(view) = self.next_refresh() {
                return Some(Step::Refresh(view));
            }
            if let Some(dialog) = self.dialogs.pop_front() {
                return Some(Step::Dialog(dialog));
            }
            if let Some(message) = self.queued.pop_front() {
                return Some(Step::Host(message));
            }
            if self.closed {
                return self.after_end();
            }
            match self.receiver.recv() {
                Ok(input) => self.accept(input),
                Err(_) => self.closed = true,
            }
        }
    }

    /// After stdin ended, refreshes and dialogs already queued behind the end are still sent.
    /// After a shutdown nothing is sent. Deferred requests are not waited for.
    fn after_end(&mut self) -> Option<Step> {
        self.abandon_deferred();
        if self.shutdown {
            return None;
        }
        while let Ok(input) = self.receiver.try_recv() {
            if matches!(input, Input::Refresh(_) | Input::Dialog(_)) {
                self.accept(input);
            }
        }
        if let Some(view) = self.next_refresh() {
            return Some(Step::Refresh(view));
        }
        self.dialogs.pop_front().map(Step::Dialog)
    }

    /// Waits for the next host message, keeping refreshes for later.
    pub(super) fn next_host(&mut self) -> Option<HostMessage> {
        loop {
            if let Some(message) = self.queued.pop_front() {
                return Some(message);
            }
            if self.closed {
                return None;
            }
            match self.receiver.recv() {
                Ok(input) => self.accept(input),
                Err(_) => self.closed = true,
            }
        }
    }

    fn accept(&mut self, input: Input) {
        match input {
            Input::Host(Ok(HostMessage::Cancel { id })) => {
                if self.current != Some(id) && self.deferred.contains_key(&id) {
                    // Answered here, so an extension that ignores cancellations still frees
                    // the request.
                    self.undefer(id);
                    self.dropped.push(id);
                    return;
                }
                // Only remember ids that can still be answered, so the set stays bounded.
                let known = self.current == Some(id)
                    || self.queued.iter().any(|queued| {
                        matches!(queued, HostMessage::Request { id: other, .. } if *other == id)
                    });
                if known {
                    self.cancelled.insert(id);
                }
            }
            Input::Host(Ok(HostMessage::Shutdown)) => {
                self.shutdown = true;
                self.closed = true;
                self.queued.clear();
                self.refreshes.clear();
                self.dialogs.clear();
                self.abandon_deferred();
            }
            Input::Host(Ok(message)) => self.queued.push_back(message),
            Input::Host(Err(error)) => {
                self.error = Some(error);
                self.closed = true;
            }
            Input::End => self.closed = true,
            Input::Wake => {}
            Input::Dialog(dialog) => {
                if self.dialogs.len() >= MAX_DIALOGS {
                    self.dialogs.pop_front();
                }
                self.dialogs.push_back(dialog);
            }
            Input::Refresh(view) => {
                if self.refreshes.len() < MAX_REFRESHES {
                    self.refreshes.push(view);
                } else {
                    self.refreshing.views().remove(&view);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::sync_channel;

    use super::{Inbox, Input, MAX_REFRESHES, Notifier, READ_AHEAD, Refreshing, Step};
    use crate::session::serve::outbox::Outbox;

    fn queue() -> (Notifier, Inbox) {
        let (sender, receiver) = sync_channel(READ_AHEAD);
        let outbox = Outbox::new(sender.clone());
        let refreshing = Refreshing::default();
        (
            Notifier::new(sender, outbox.clone(), refreshing.clone()),
            Inbox::new(receiver, outbox, refreshing),
        )
    }

    fn is_refresh(step: Option<Step>, expected: &str) -> bool {
        matches!(step, Some(Step::Refresh(view)) if view == expected)
    }

    /// The host's end of input arrives after the requests, as in every running session.
    #[test]
    fn a_waiting_refresh_covers_later_ones_until_it_is_sent() {
        let (notifier, mut inbox) = queue();
        assert!(notifier.refresh("files"));
        assert!(notifier.refresh("files"));
        assert!(notifier.refresh("status"));
        assert!(is_refresh(inbox.next(), "files"));
        // Sent, so this one asks for another render.
        assert!(notifier.refresh("files"));
        assert!(notifier.sender.send(Input::End).is_ok());
        assert!(is_refresh(inbox.next(), "status"));
        assert!(is_refresh(inbox.next(), "files"));
        assert!(inbox.next().is_none());
    }

    #[test]
    fn a_refresh_dropped_by_a_full_queue_can_be_requested_again() {
        let (notifier, mut inbox) = queue();
        for index in 0..=MAX_REFRESHES {
            assert!(notifier.refresh(&format!("view-{index}")));
        }
        inbox.poll();
        while inbox.next_refresh().is_some() {}
        let dropped = format!("view-{MAX_REFRESHES}");
        assert!(notifier.refresh(&dropped));
        assert!(is_refresh(inbox.next(), &dropped));
    }
}
